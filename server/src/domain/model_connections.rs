//! Model connections (milestone M6-S, docs/milestones/M6-assistant.md, "Model connections and the administration panel").
//! A connection is a provider, a label and an API key. The key is sealed at rest (`crate::secrets`) and never answered again.
//! Only an administrator with a session may read or change a connection: members, client users, personal tokens and other
//! bearers are refused. Every change writes its activity row in the same transaction, and no row, answer or log line holds a
//! key. The HTTP handlers in `http::model_connections` are thin adapters over these functions.

use std::fmt;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{AssertSqlSafe, PgConnection, PgPool};
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    actor::Actor,
    assistant::providers::{ANTHROPIC_BASE, GEMINI_BASE, META_BASE, ModelList, ProviderClient},
    auth::limiter::LoginLimiter,
    config::{AssistantLimits, allowed_origin},
    domain::{
        activity::{self, Entry},
        common::{Clearable, Page},
        validation,
    },
    error::{AppError, unique_violation},
    secrets::{ApiKey, Cipher, Sealed, field_aad},
};

/// The table and the field of a sealed key: part of the associated data of its ciphertext (`secrets::field_aad`).
const TABLE: &str = "model_connections";
const KEY_FIELD: &str = "api_key";

/// Tests of a connection that one administrator may start in one minute (milestone M6-S, "Testing a connection").
pub const TESTS_PER_MINUTE: usize = 10;

/// Refusal of a connection that the assistant uses.
const IN_USE_MESSAGE: &str = "The assistant uses this connection. Choose another connection, or switch the assistant off, first.";

/// Refusal of a label that another connection has.
const LABEL_TAKEN_MESSAGE: &str = "A connection with this label already exists.";

/// The context of the connection functions besides the database and the actor: the master key and the operator's limits.
/// `cipher` is `None` only in a server without a master key, which `serve` never runs.
#[derive(Debug, Clone, Copy)]
pub struct Context<'a> {
    pub cipher: Option<&'a Cipher>,
    pub limits: &'a AssistantLimits,
}

/// A model provider. It fixes the connection's address, its headers and its request shapes (`assistant::providers`). Gemini is
/// Google's, through its OpenAI-compatible Chat Completions API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum ModelProvider {
    Meta,
    Anthropic,
    Gemini,
}

impl ModelProvider {
    /// The provider's own address, used unless the server allows a connection to carry its own.
    pub const fn fixed_base(self) -> &'static str {
        match self {
            Self::Meta => META_BASE,
            Self::Anthropic => ANTHROPIC_BASE,
            Self::Gemini => GEMINI_BASE,
        }
    }

    /// True for a model whose prompts and answers the provider may use to train its models. Meta marks them with the
    /// `-contributor` suffix of the ID; Claude models do not train on API content (milestone M6, Training tiers). On Gemini's free
    /// tier Google uses what it receives to improve its products, and the tier belongs to the key's project, not to the model ID, so
    /// the server cannot tell a free key from a paid one: every Gemini model is marked (milestone M6, "Gemini").
    pub fn trains_on_content(self, model: &str) -> bool {
        match self {
            Self::Meta => model.ends_with("-contributor"),
            Self::Anthropic => false,
            Self::Gemini => true,
        }
    }
}

/// What a connection test found, as the provider's model list answered it (milestone M6-S, "Testing a connection").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum TestResult {
    Ok,
    InvalidKey,
    RateLimited,
    Unreachable,
    Error,
}

/// One connection as the administration panel shows it. The key itself is never part of it: `key_hint` is its last four
/// characters and `key_set_at` is when it was set. `key_readable` is false when the master key cannot open the stored key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ModelConnectionDto {
    pub id: Uuid,
    pub label: String,
    pub provider: ModelProvider,
    pub key_hint: String,
    pub key_set_at: DateTime<Utc>,
    pub key_readable: bool,
    /// The address of the connection, when it has one (the operator lists it in `TASKEL_ASSISTANT_CUSTOM_ORIGINS`).
    pub base_url: Option<String>,
    /// True when the assistant uses this connection.
    pub in_use: bool,
    pub last_test_result: Option<TestResult>,
    pub last_tested_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A page of [`ModelConnectionDto`]. Exported to `app/src/types/api` by `scripts/gen-types.sh`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ModelConnectionList {
    pub items: Vec<ModelConnectionDto>,
    pub total: i64,
}

/// Body of `POST /admin/model-connections`. Unknown fields are refused. Its `Debug` output shows no key.
#[derive(Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct CreateModelConnection {
    pub label: String,
    pub provider: ModelProvider,
    /// The key. It is read straight into its wiping type, sealed on arrival and never answered again (milestone M5-0S, item 5).
    #[ts(type = "string")]
    pub api_key: ApiKey,
    #[ts(optional = nullable)]
    pub base_url: Option<String>,
}

impl fmt::Debug for CreateModelConnection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CreateModelConnection")
            .field("label", &self.label)
            .field("provider", &self.provider)
            .field("api_key", &"<redacted>")
            .field("base_url", &self.base_url)
            .finish()
    }
}

/// Body of `PATCH /admin/model-connections/{id}`. An absent field is kept; `base_url: null` removes the address. Its `Debug`
/// output shows no key.
#[derive(Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct UpdateModelConnection {
    #[ts(optional = nullable)]
    pub label: Option<String>,
    /// A new key, read straight into its wiping type (milestone M5-0S, item 5).
    #[ts(type = "string | null", optional)]
    pub api_key: Option<ApiKey>,
    #[serde(default)]
    #[ts(optional, type = "string | null")]
    pub base_url: Clearable<String>,
}

impl fmt::Debug for UpdateModelConnection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UpdateModelConnection")
            .field("label", &self.label)
            .field("api_key", &self.api_key.as_ref().map(|_| "<redacted>"))
            .field("base_url", &self.base_url)
            .finish()
    }
}

/// A model that the key can use, with the mark the panel shows beside a model that trains on the content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ModelOption {
    pub id: String,
    pub trains_on_content: bool,
}

/// Answer of `POST /admin/model-connections/{id}/test`: the classification, and the models when the key was accepted. The
/// provider's own answer is never returned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ConnectionTest {
    pub result: TestResult,
    /// The first page of the models the key can use, in the provider's order. Present when the result is `ok`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub models: Option<Vec<ModelOption>>,
}

/// One connection row with the sealed key. The sealed key never leaves this module.
#[derive(sqlx::FromRow)]
pub struct ConnectionRow {
    pub id: Uuid,
    pub label: String,
    pub provider: ModelProvider,
    api_key_ciphertext: Vec<u8>,
    api_key_nonce: Vec<u8>,
    key_hint: String,
    key_set_at: DateTime<Utc>,
    base_url: Option<String>,
    last_test_result: Option<TestResult>,
    last_tested_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    in_use: bool,
}

impl ConnectionRow {
    /// The plain key, opened for one call. `None` when the master key cannot open it. The caller drops it at once.
    pub fn api_key(&self, cipher: Option<&Cipher>) -> Option<ApiKey> {
        cipher.and_then(|cipher| {
            cipher
                .open(
                    &field_aad(TABLE, self.id, KEY_FIELD),
                    &self.api_key_nonce,
                    &self.api_key_ciphertext,
                )
                .ok()
        })
    }

    /// The address a call of this connection goes to (see [`effective_base`]).
    pub fn base_url(&self) -> Option<&str> {
        self.base_url.as_deref()
    }

    fn into_dto(self, cipher: Option<&Cipher>) -> ModelConnectionDto {
        let key_readable = self.api_key(cipher).is_some();
        ModelConnectionDto {
            id: self.id,
            label: self.label,
            provider: self.provider,
            key_hint: self.key_hint,
            key_set_at: self.key_set_at,
            key_readable,
            base_url: self.base_url,
            in_use: self.in_use,
            last_test_result: self.last_test_result,
            last_tested_at: self.last_tested_at,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

/// The columns of a connection with whether the assistant uses it. The SQL holds only constants and bind parameters.
const CONNECTION_SELECT: &str = "SELECT c.id, c.label, c.provider, c.api_key_ciphertext, c.api_key_nonce, c.key_hint, \
     c.key_set_at, c.base_url, c.last_test_result, c.last_tested_at, c.created_at, c.updated_at, \
     EXISTS (SELECT 1 FROM assistant_settings s WHERE s.connection_id = c.id) AS in_use \
     FROM model_connections c";

/// Reads one connection. `None` when it does not exist.
async fn find(conn: &mut PgConnection, id: Uuid) -> Result<Option<ConnectionRow>, AppError> {
    let sql = format!("{CONNECTION_SELECT} WHERE c.id = $1");
    Ok(sqlx::query_as::<_, ConnectionRow>(AssertSqlSafe(sql))
        .bind(id)
        .fetch_optional(conn)
        .await?)
}

/// Reads one connection and locks its row, for a change of it or a removal.
async fn find_locked(conn: &mut PgConnection, id: Uuid) -> Result<Option<ConnectionRow>, AppError> {
    let sql = format!("{CONNECTION_SELECT} WHERE c.id = $1 FOR NO KEY UPDATE");
    Ok(sqlx::query_as::<_, ConnectionRow>(AssertSqlSafe(sql))
        .bind(id)
        .fetch_optional(conn)
        .await?)
}

/// The master key, or an internal error: `serve` loads one before it starts, so this never fails in a running server.
fn master_key<'a>(keys: Context<'a>) -> Result<&'a Cipher, AppError> {
    keys.cipher
        .ok_or_else(|| AppError::Internal("the master key is not loaded".to_owned()))
}

/// Seals a key for the connection `id`.
fn seal_key(cipher: &Cipher, id: Uuid, key: &ApiKey) -> Result<Sealed, AppError> {
    cipher
        .seal(&field_aad(TABLE, id, KEY_FIELD), key.as_str().as_bytes())
        .map_err(|_| AppError::Internal("a provider key cannot be sealed".to_owned()))
}

/// The address a connection may carry, as the operator allows it (milestone M6-S, "A custom address", changed by the M6 security
/// review). The address must be an origin the operator listed in `TASKEL_ASSISTANT_CUSTOM_ORIGINS`: `https`, or `http` on a loopback IP
/// address, with no path, query, fragment or credentials. There is no other switch: with no origin listed no connection carries an
/// address of its own. The result is the origin as it is stored.
pub fn custom_base(limits: &AssistantLimits, raw: &str) -> Result<String, AppError> {
    let origin = allowed_origin(raw).ok_or_else(|| {
        AppError::field(
            "base_url",
            "Use an address of the form https://host, or http://127.0.0.1 for a server on this computer, with no path.",
        )
    })?;
    if !limits.custom_origins.contains(&origin) {
        return Err(AppError::field(
            "base_url",
            "This server does not allow that address. The operator lists the addresses that a connection may use.",
        ));
    }
    Ok(origin)
}

/// Whether the operator still lists the address a connection carries, or the connection carries none (milestone M6, security
/// review). The stored address is checked again at every call, not only when it is saved, so an origin the operator took off the
/// list is never called.
pub fn address_listed(limits: &AssistantLimits, stored: Option<&str>) -> bool {
    stored.is_none_or(|base| limits.custom_origins.iter().any(|origin| origin == base))
}

/// The address a call of a connection goes to: the provider's fixed address when the connection has none of its own, its own address
/// while the operator lists it, and nothing (`None`) when the connection carries an address the operator no longer lists. Then no
/// call goes out and no key is sent (milestone M6, security review).
pub fn effective_base(
    limits: &AssistantLimits,
    provider: ModelProvider,
    stored: Option<&str>,
) -> Option<String> {
    if !address_listed(limits, stored) {
        return None;
    }
    Some(stored.map_or_else(|| provider.fixed_base().to_owned(), str::to_owned))
}

/// Lists the connections, newest last, one page. Administrators with a session only.
pub async fn list(
    db: &PgPool,
    keys: Context<'_>,
    actor: &Actor,
    page: Page,
) -> Result<ModelConnectionList, AppError> {
    actor.require_admin_session()?;
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM model_connections")
        .fetch_one(db)
        .await?;
    let sql = format!("{CONNECTION_SELECT} ORDER BY c.created_at, c.id LIMIT $1 OFFSET $2");
    let rows = sqlx::query_as::<_, ConnectionRow>(AssertSqlSafe(sql))
        .bind(page.limit)
        .bind(page.offset)
        .fetch_all(db)
        .await?;
    Ok(ModelConnectionList {
        items: rows
            .into_iter()
            .map(|row| row.into_dto(keys.cipher))
            .collect(),
        total,
    })
}

/// Adds a connection with its key. Validation runs before the key is sealed or the database is touched.
pub async fn create(
    db: &PgPool,
    keys: Context<'_>,
    actor: &Actor,
    input: CreateModelConnection,
    now: DateTime<Utc>,
) -> Result<ModelConnectionDto, AppError> {
    actor.require_admin_session()?;
    let label = validation::connection_label(&input.label)?;
    let key = ApiKey::new(validation::api_key(input.api_key.as_str())?);
    let base = match input.base_url.as_deref().map(str::trim) {
        Some(raw) if !raw.is_empty() => Some(custom_base(keys.limits, raw)?),
        _ => None,
    };
    let cipher = master_key(keys)?;
    let id = Uuid::now_v7();
    let sealed = seal_key(cipher, id, &key)?;

    let mut tx = db.begin().await?;
    sqlx::query(
        "INSERT INTO model_connections \
         (id, label, provider, api_key_ciphertext, api_key_nonce, key_hint, key_set_at, base_url, \
          created_by, updated_by, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $9, $7, $7)",
    )
    .bind(id)
    .bind(&label)
    .bind(input.provider)
    .bind(sealed.ciphertext.as_slice())
    .bind(sealed.nonce.as_slice())
    .bind(key.hint())
    .bind(now)
    .bind(base.as_deref())
    .bind(actor.user_id)
    .execute(&mut *tx)
    .await
    .map_err(|err| unique_violation(err, LABEL_TAKEN_MESSAGE))?;
    activity::record(
        &mut tx,
        Entry {
            actor_id: Some(actor.user_id),
            via: actor.via,
            client_label: actor.client_label.as_deref(),
            entity_type: "model_connection",
            entity_id: Some(id),
            action: "model_connection.created",
            data: json!({ "provider": input.provider, "label": label }),
        },
        now,
    )
    .await?;
    let row = find(&mut tx, id).await?.ok_or_else(|| {
        AppError::Internal("a connection created in this transaction is missing".to_owned())
    })?;
    tx.commit().await?;
    Ok(row.into_dto(keys.cipher))
}

/// Changes a connection: its label, its key (the new one is sealed under a new nonce, and the hint and the date move with it) and
/// its address. Only the fields that really change are written, and only then is `model_connection.updated` recorded.
pub async fn update(
    db: &PgPool,
    keys: Context<'_>,
    actor: &Actor,
    id: Uuid,
    input: UpdateModelConnection,
    now: DateTime<Utc>,
) -> Result<ModelConnectionDto, AppError> {
    actor.require_admin_session()?;
    let label = input
        .label
        .as_deref()
        .map(validation::connection_label)
        .transpose()?;
    let new_key = input
        .api_key
        .as_ref()
        .map(|key| validation::api_key(key.as_str()))
        .transpose()?
        .map(ApiKey::new);

    let mut tx = db.begin().await?;
    let current = find_locked(&mut tx, id).await?.ok_or(AppError::NotFound)?;
    let mut changed: Vec<&str> = Vec::new();

    let next_label = match label {
        Some(label) if label != current.label => {
            changed.push("label");
            label
        }
        _ => current.label.clone(),
    };
    let (ciphertext, nonce, hint, key_set_at) = match &new_key {
        Some(key) => {
            changed.push("api_key");
            let sealed = seal_key(master_key(keys)?, id, key)?;
            (sealed.ciphertext, sealed.nonce.to_vec(), key.hint(), now)
        }
        None => (
            current.api_key_ciphertext.clone(),
            current.api_key_nonce.clone(),
            current.key_hint.clone(),
            current.key_set_at,
        ),
    };
    let next_base = match input.base_url {
        Clearable::Keep => current.base_url.clone(),
        Clearable::Clear => None,
        Clearable::Set(raw) => Some(custom_base(keys.limits, &raw)?),
    };
    if next_base != current.base_url {
        changed.push("base_url");
    }

    if changed.is_empty() {
        return Ok(current.into_dto(keys.cipher));
    }
    sqlx::query(
        "UPDATE model_connections SET label = $2, api_key_ciphertext = $3, api_key_nonce = $4, key_hint = $5, \
         key_set_at = $6, base_url = $7, updated_by = $8, updated_at = $9 WHERE id = $1",
    )
    .bind(id)
    .bind(&next_label)
    .bind(ciphertext.as_slice())
    .bind(nonce.as_slice())
    .bind(&hint)
    .bind(key_set_at)
    .bind(next_base.as_deref())
    .bind(actor.user_id)
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(|err| unique_violation(err, LABEL_TAKEN_MESSAGE))?;
    activity::record(
        &mut tx,
        Entry {
            actor_id: Some(actor.user_id),
            via: actor.via,
            client_label: actor.client_label.as_deref(),
            entity_type: "model_connection",
            entity_id: Some(id),
            action: "model_connection.updated",
            data: json!({ "fields": changed }),
        },
        now,
    )
    .await?;
    let row = find(&mut tx, id)
        .await?
        .ok_or_else(|| AppError::Internal("an updated connection is missing".to_owned()))?;
    tx.commit().await?;
    Ok(row.into_dto(keys.cipher))
}

/// Removes a connection. The assistant must not use it: that is `conflict` until another connection is chosen or the assistant is
/// switched off (milestone M6-S).
pub async fn remove(
    db: &PgPool,
    actor: &Actor,
    id: Uuid,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    actor.require_admin_session()?;
    let mut tx = db.begin().await?;
    let current = find_locked(&mut tx, id).await?.ok_or(AppError::NotFound)?;
    if current.in_use {
        return Err(AppError::Conflict(IN_USE_MESSAGE.to_owned()));
    }
    // The foreign key of the settings refuses the delete too (`on delete restrict`), for a choice made in the meantime.
    sqlx::query("DELETE FROM model_connections WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(|err| match err.as_database_error() {
            Some(database) if database.is_foreign_key_violation() => {
                AppError::Conflict(IN_USE_MESSAGE.to_owned())
            }
            _ => AppError::from(err),
        })?;
    activity::record(
        &mut tx,
        Entry {
            actor_id: Some(actor.user_id),
            via: actor.via,
            client_label: actor.client_label.as_deref(),
            entity_type: "model_connection",
            entity_id: Some(id),
            action: "model_connection.removed",
            data: json!({ "provider": current.provider, "label": current.label }),
        },
        now,
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Tests a connection: one request for the provider's model list, with the ten-second limit, classified (milestone M6-S,
/// "Testing a connection"). It starts at most [`TESTS_PER_MINUTE`] tests per administrator per minute, counted when a test
/// starts. The result is stored with its time, and the test is recorded in the activity log. The database is not held while the
/// provider answers.
pub async fn test(
    db: &PgPool,
    keys: Context<'_>,
    providers: &ProviderClient,
    tests: &LoginLimiter,
    actor: &Actor,
    id: Uuid,
    now: DateTime<Utc>,
) -> Result<ConnectionTest, AppError> {
    actor.require_admin_session()?;
    tests
        .begin_attempt(&actor.user_id.to_string(), now)
        .map_err(|retry_after_secs| AppError::RateLimited { retry_after_secs })?;
    let row = {
        let mut conn = db.acquire().await?;
        find(&mut conn, id).await?
    }
    .ok_or(AppError::NotFound)?;

    let base = effective_base(keys.limits, row.provider, row.base_url());
    let (result, models) = match (row.api_key(keys.cipher), base) {
        // A key the master key cannot open is an error for the test; the administrator replaces the key.
        (None, _) => (TestResult::Error, None),
        // An address the operator no longer lists is never called, and the key is never sent to it (milestone M6, security review).
        (Some(_), None) => (TestResult::Error, None),
        (Some(key), Some(base)) => match providers.list_models(row.provider, &base, &key).await {
            ModelList::Models(ids) => (
                TestResult::Ok,
                Some(
                    ids.into_iter()
                        .map(|id| ModelOption {
                            trains_on_content: row.provider.trains_on_content(&id),
                            id,
                        })
                        .collect(),
                ),
            ),
            ModelList::InvalidKey => (TestResult::InvalidKey, None),
            ModelList::RateLimited => (TestResult::RateLimited, None),
            ModelList::Unreachable => (TestResult::Unreachable, None),
            ModelList::Error => (TestResult::Error, None),
        },
    };

    let mut tx = db.begin().await?;
    sqlx::query(
        "UPDATE model_connections SET last_test_result = $2, last_tested_at = $3 WHERE id = $1",
    )
    .bind(id)
    .bind(result)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    activity::record(
        &mut tx,
        Entry {
            actor_id: Some(actor.user_id),
            via: actor.via,
            client_label: actor.client_label.as_deref(),
            entity_type: "model_connection",
            entity_id: Some(id),
            action: "model_connection.tested",
            data: json!({ "result": result }),
        },
        now,
    )
    .await?;
    tx.commit().await?;
    Ok(ConnectionTest { result, models })
}

/// Reads one connection for the assistant's settings: the id, label, provider, sealed key and address. Used by the settings of
/// `domain::assistant`, which also needs the connection a session opens with.
pub async fn load(conn: &mut PgConnection, id: Uuid) -> Result<Option<ConnectionRow>, AppError> {
    find(conn, id).await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The limits of a server that lists two origins for the connections' own addresses.
    fn limits() -> AssistantLimits {
        AssistantLimits {
            custom_origins: vec![
                "https://models.example.com".to_owned(),
                "http://127.0.0.1:8799".to_owned(),
            ],
            ..AssistantLimits::default()
        }
    }

    fn field_of(err: AppError) -> String {
        match err {
            AppError::Validation(fields) => fields.keys().cloned().collect::<Vec<_>>().join(","),
            other => format!("{other:?}"),
        }
    }

    #[test]
    fn a_custom_address_needs_a_listed_origin_and_no_origin_is_listed_by_default() {
        let refused = custom_base(&AssistantLimits::default(), "https://models.example.com")
            .expect_err("no origin is listed");
        assert_eq!(field_of(refused), "base_url");
    }

    #[test]
    fn a_custom_address_is_a_listed_origin_and_nothing_else() {
        let open = limits();
        assert_eq!(
            custom_base(&open, " https://models.example.com/ ").expect("a listed origin"),
            "https://models.example.com"
        );
        assert_eq!(
            custom_base(&open, "http://127.0.0.1:8799").expect("a listed loopback origin"),
            "http://127.0.0.1:8799"
        );

        for refused in [
            "https://other.example.com",
            "https://10.0.0.5",
            "https://[::1]:8799",
            "http://127.0.0.1:9",
            "http://127.0.0.2:8799",
            "http://models.example.com",
            "http://192.168.10.5:8799",
            "http://localhost:8799",
            "https://localhost",
            "ftp://127.0.0.1:8799",
            "https://models.example.com/v1",
            "https://models.example.com?x=1",
            "https://user:secret@models.example.com",
            "not a url",
            "",
        ] {
            assert_eq!(
                field_of(custom_base(&open, refused).expect_err(refused)),
                "base_url",
                "{refused}"
            );
        }
    }

    #[test]
    fn a_call_goes_to_a_listed_address_or_the_fixed_one_and_never_to_an_unlisted_one() {
        let stored = Some("https://models.example.com");
        assert_eq!(
            effective_base(&limits(), ModelProvider::Meta, stored).as_deref(),
            Some("https://models.example.com"),
            "a stored address the operator lists is used"
        );
        assert_eq!(
            effective_base(
                &limits(),
                ModelProvider::Meta,
                Some("https://removed.example.com")
            ),
            None,
            "an address the operator took off the list is refused, and no key is sent to it"
        );
        assert_eq!(
            effective_base(&AssistantLimits::default(), ModelProvider::Meta, stored),
            None,
            "with no origin listed, a stored address is refused too"
        );
        assert_eq!(
            effective_base(&limits(), ModelProvider::Anthropic, None).as_deref(),
            Some(ANTHROPIC_BASE),
            "a connection without an address of its own uses the fixed one"
        );
        assert_eq!(
            effective_base(&AssistantLimits::default(), ModelProvider::Meta, None).as_deref(),
            Some(META_BASE)
        );
    }

    #[test]
    fn the_contributor_ids_of_meta_and_every_gemini_model_train_on_the_content() {
        assert!(ModelProvider::Meta.trains_on_content("muse-spark-1.3-contributor"));
        assert!(!ModelProvider::Meta.trains_on_content("muse-ember-1.0"));
        assert!(!ModelProvider::Anthropic.trains_on_content("claude-opus-5-5"));
        for model in [
            "gemini-3.8-flash",
            "gemini-3.6-flash",
            "gemini-3.5-flash-lite",
            "gemini-3.1-flash-lite",
        ] {
            assert!(
                ModelProvider::Gemini.trains_on_content(model),
                "the free tier trains on the content, and the server cannot see the tier: {model}"
            );
        }
    }

    #[test]
    fn a_gemini_connection_without_an_address_uses_googles_fixed_one() {
        assert_eq!(
            effective_base(&AssistantLimits::default(), ModelProvider::Gemini, None).as_deref(),
            Some("https://generativelanguage.googleapis.com")
        );
    }

    #[test]
    fn the_debug_output_of_a_request_with_a_key_shows_no_key() {
        const KEY: &str = "sk-visible-secret-value";
        let created = CreateModelConnection {
            label: "Main".to_owned(),
            provider: ModelProvider::Meta,
            api_key: ApiKey::new(KEY.to_owned()),
            base_url: None,
        };
        let updated = UpdateModelConnection {
            label: None,
            api_key: Some(ApiKey::new(KEY.to_owned())),
            base_url: Clearable::Keep,
        };

        let shown = format!("{created:?} {updated:?}");

        assert!(!shown.contains(KEY), "{shown}");
        assert!(shown.contains("<redacted>"), "{shown}");
        assert!(
            shown.contains("label: \"Main\""),
            "the other fields still show: {shown}"
        );
    }
}
