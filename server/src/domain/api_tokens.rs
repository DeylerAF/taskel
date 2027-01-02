//! Personal access tokens (milestone M1, rules: Personal tokens; milestone M2 adds the MCP channel). Staff only. Every token
//! expires: 1 to 365 days, 90 by default. The token is shown once, when it is created; afterwards only its last four
//! characters are kept for display. A token acts through REST with the `api` via, or through the MCP endpoint with `mcp`.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{PgConnection, PgPool};
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    actor::{Actor, Credential},
    auth::tokens::{self, TokenKind},
    domain::{
        activity::{self, Entry},
        common::{Page, UserKind, Via},
        users::{self, AuthUser},
        validation,
    },
    error::AppError,
};

/// A personal token as the settings page shows it. The token itself is never part of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ApiTokenDto {
    pub id: Uuid,
    pub name: String,
    pub token_hint: String,
    pub last_used_at: Option<DateTime<Utc>>,
    pub expires_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

/// A page of [`ApiTokenDto`]. Revoked tokens are not listed. Exported to `app/src/types/api` by `scripts/gen-types.sh`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ApiTokenList {
    pub items: Vec<ApiTokenDto>,
    pub total: i64,
}

/// Body of `POST /auth/tokens`. Unknown fields are refused.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct CreateToken {
    pub name: String,
    #[ts(optional = nullable)]
    pub expires_in_days: Option<i64>,
}

/// Answer of `POST /auth/tokens`: the token, shown this once, and its list entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CreatedToken {
    pub token: String,
    pub item: ApiTokenDto,
}

/// A personal token is used again at most once per this span, so reads do not write on every request.
const LAST_USED_EVERY: Duration = Duration::minutes(1);

#[derive(sqlx::FromRow)]
struct TokenAuthRow {
    token_id: Uuid,
    expires_at: Option<DateTime<Utc>>,
    revoked_at: Option<DateTime<Utc>>,
    last_used_at: Option<DateTime<Utc>>,
    #[sqlx(flatten)]
    user: AuthUser,
}

/// The actor of a personal token, if the token is open and its account may act. `via` is the channel the caller came
/// through: `Via::Api` for REST, `Via::Mcp` for the MCP endpoint. An unknown, revoked, expired or inactive token is
/// `unauthorized`; a live token of a client account is `forbidden`, because personal tokens are for staff.
pub async fn authenticate(
    db: &PgPool,
    token: &str,
    via: Via,
    now: DateTime<Utc>,
) -> Result<Actor, AppError> {
    let row = sqlx::query_as::<_, TokenAuthRow>(
        "SELECT t.id AS token_id, t.expires_at, t.revoked_at, t.last_used_at, \
                u.id AS user_id, u.kind, u.role, u.client_id, u.locale, u.timezone, \
                u.is_active AS user_active, c.is_active AS client_active, u.scope_all, \
                (SELECT pr.permissions FROM profiles pr WHERE pr.id = u.profile_id) AS permissions \
         FROM api_tokens t \
         JOIN users u ON u.id = t.user_id \
         LEFT JOIN clients c ON c.id = u.client_id \
         WHERE t.token_hash = $1",
    )
    .bind(tokens::hash(token))
    .fetch_optional(db)
    .await?
    .ok_or(AppError::Unauthorized)?;

    if row.revoked_at.is_some()
        || row.expires_at.is_some_and(|expires| expires <= now)
        || !row.user.may_act()
    {
        return Err(AppError::Unauthorized);
    }
    if row.user.kind != UserKind::Staff {
        return Err(AppError::Forbidden);
    }
    if row
        .last_used_at
        .is_none_or(|used| now - used >= LAST_USED_EVERY)
    {
        sqlx::query("UPDATE api_tokens SET last_used_at = $2 WHERE id = $1")
            .bind(row.token_id)
            .bind(now)
            .execute(db)
            .await?;
    }
    let token_id = row.token_id;
    row.user
        .into_actor(via, Credential::PersonalToken(token_id))
}

#[derive(sqlx::FromRow)]
struct TokenRow {
    id: Uuid,
    name: String,
    token_hint: String,
    last_used_at: Option<DateTime<Utc>>,
    expires_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
}

impl From<TokenRow> for ApiTokenDto {
    fn from(row: TokenRow) -> Self {
        Self {
            id: row.id,
            name: row.name,
            token_hint: row.token_hint,
            last_used_at: row.last_used_at,
            expires_at: row.expires_at,
            created_at: row.created_at,
        }
    }
}

/// The caller's personal tokens that are not revoked, newest first. Staff in a session only.
pub async fn list(db: &PgPool, actor: &Actor, page: Page) -> Result<ApiTokenList, AppError> {
    actor.require_session()?;
    actor.require_staff()?;
    let total: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM api_tokens WHERE user_id = $1 AND revoked_at IS NULL",
    )
    .bind(actor.user_id)
    .fetch_one(db)
    .await?;
    let rows = sqlx::query_as::<_, TokenRow>(
        "SELECT id, name, token_hint, last_used_at, expires_at, created_at FROM api_tokens \
         WHERE user_id = $1 AND revoked_at IS NULL \
         ORDER BY created_at DESC, id DESC \
         LIMIT $2 OFFSET $3",
    )
    .bind(actor.user_id)
    .bind(page.limit)
    .bind(page.offset)
    .fetch_all(db)
    .await?;
    Ok(ApiTokenList {
        items: rows.into_iter().map(ApiTokenDto::from).collect(),
        total,
    })
}

/// Who asks for a token, as its activity row records it. A signed-in person asks as itself; the operator has no actor.
pub(crate) struct Asker<'a> {
    pub(crate) actor_id: Option<Uuid>,
    pub(crate) via: Via,
    pub(crate) client_label: Option<&'a str>,
}

/// Writes a personal token of `user_id` and its `token.created` row on `conn`, and returns the token once. The caller
/// chooses the transaction. The name and the length of the token are checked here.
pub(crate) async fn issue(
    conn: &mut PgConnection,
    user_id: Uuid,
    input: CreateToken,
    asker: Asker<'_>,
    now: DateTime<Utc>,
) -> Result<CreatedToken, AppError> {
    let name = validation::token_name(&input.name)?;
    let days = validation::token_days(input.expires_in_days)?;

    let token = tokens::generate(TokenKind::Personal);
    let id = Uuid::now_v7();
    let expires_at = now + Duration::days(days);
    sqlx::query(
        "INSERT INTO api_tokens (id, user_id, name, token_hash, token_hint, last_used_at, expires_at, revoked_at, created_at) \
         VALUES ($1, $2, $3, $4, $5, NULL, $6, NULL, $7)",
    )
    .bind(id)
    .bind(user_id)
    .bind(&name)
    .bind(tokens::hash(&token))
    .bind(tokens::hint(&token))
    .bind(expires_at)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    activity::record(
        &mut *conn,
        Entry {
            actor_id: asker.actor_id,
            via: asker.via,
            client_label: asker.client_label,
            entity_type: "token",
            entity_id: Some(id),
            action: "token.created",
            data: json!({ "name": name, "expires_in_days": days }),
        },
        now,
    )
    .await?;

    Ok(CreatedToken {
        item: ApiTokenDto {
            id,
            name,
            token_hint: tokens::hint(&token),
            last_used_at: None,
            expires_at: Some(expires_at),
            created_at: now,
        },
        token,
    })
}

/// Creates a personal token for the caller and returns it once. Staff in a session only.
pub async fn create(
    db: &PgPool,
    actor: &Actor,
    input: CreateToken,
    now: DateTime<Utc>,
) -> Result<CreatedToken, AppError> {
    actor.require_session()?;
    actor.require_staff()?;
    let mut tx = db.begin().await?;
    let created = issue(
        &mut tx,
        actor.user_id,
        input,
        Asker {
            actor_id: Some(actor.user_id),
            via: actor.via,
            client_label: actor.client_label.as_deref(),
        },
        now,
    )
    .await?;
    tx.commit().await?;
    Ok(created)
}

/// Creates a personal token for the staff account with `email`, for the operator's `create-token` command. The token is
/// shown once. Its activity row names the system as the channel and no signed-in actor. Only an active staff account may
/// hold a personal token.
pub async fn issue_for_operator(
    db: &PgPool,
    email: &str,
    input: CreateToken,
    now: DateTime<Utc>,
) -> Result<CreatedToken, AppError> {
    let email = validation::email(email)?;
    let mut tx = db.begin().await?;
    let account = users::find_row_by_email(&mut tx, &email)
        .await?
        .ok_or_else(|| AppError::field("email", "No account has this address."))?;
    if account.kind != UserKind::Staff || !account.is_active {
        return Err(AppError::field(
            "email",
            "Only an active staff account can hold a personal token.",
        ));
    }
    let created = issue(
        &mut tx,
        account.id,
        input,
        Asker {
            actor_id: None,
            via: Via::System,
            client_label: None,
        },
        now,
    )
    .await?;
    tx.commit().await?;
    Ok(created)
}

/// Revokes one of the caller's tokens. Another person's token, or an unknown id, is `not_found`. Revoking a token that
/// is already revoked succeeds.
pub async fn revoke(
    db: &PgPool,
    actor: &Actor,
    id: Uuid,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    actor.require_session()?;
    actor.require_staff()?;
    let mut tx = db.begin().await?;
    let revoked_at: Option<Option<DateTime<Utc>>> =
        sqlx::query_scalar("SELECT revoked_at FROM api_tokens WHERE id = $1 AND user_id = $2")
            .bind(id)
            .bind(actor.user_id)
            .fetch_optional(&mut *tx)
            .await?;
    match revoked_at {
        None => return Err(AppError::NotFound),
        Some(Some(_)) => {}
        Some(None) => {
            sqlx::query("UPDATE api_tokens SET revoked_at = $3 WHERE id = $1 AND user_id = $2")
                .bind(id)
                .bind(actor.user_id)
                .bind(now)
                .execute(&mut *tx)
                .await?;
            activity::record(
                &mut tx,
                Entry {
                    actor_id: Some(actor.user_id),
                    via: actor.via,
                    client_label: actor.client_label.as_deref(),
                    entity_type: "token",
                    entity_id: Some(id),
                    action: "token.revoked",
                    data: json!({}),
                },
                now,
            )
            .await?;
        }
    }
    tx.commit().await?;
    Ok(())
}
