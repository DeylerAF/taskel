//! Webhooks (docs/webhooks.md): how Taskel tells another application that something changed. An administrator names an address
//! and its events; [`queue`] writes one delivery for each webhook that wants a change, inside the transaction of that change;
//! `crate::webhooks` sends them. Only an administrator with a session may read or change a webhook. The signing secret is
//! answered once, when the webhook is created, and is sealed at rest.
//!
//! A payload holds keys, ids, statuses and the names of the changed fields. It never holds text that a person wrote: the
//! receiver reads the ticket or the task with its own token, under the rules of that token.

use base64::{Engine as _, engine::general_purpose::STANDARD};
use chrono::{DateTime, Duration, Utc};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sqlx::{AssertSqlSafe, PgConnection, PgPool};
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    actor::Actor,
    domain::{
        access::Permission,
        activity::{self, Entry},
        common::{Clearable, Page, UserKind},
        validation,
    },
    error::{AppError, unique_violation},
    public_address::is_public,
    secrets::{ApiKey, Cipher, field_aad},
};

/// The table and the field of a sealed secret: part of the associated data of its ciphertext (`secrets::field_aad`).
const TABLE: &str = "webhooks";
const SECRET_FIELD: &str = "secret";

/// The start of every signing secret, as Standard Webhooks writes it. The rest is the key in base64.
pub const SECRET_PREFIX: &str = "whsec_";

/// Random bytes of a signing secret.
const SECRET_BYTES: usize = 32;

/// Longest address of a webhook, in characters.
const URL_MAX_CHARS: usize = 500;

/// The waits before the second attempt and the ones after it. After the last one fails, the delivery is `failed`: about 28 hours
/// after the change. A person can send it again.
const RETRY_WAITS: [Duration; 7] = [
    Duration::seconds(5),
    Duration::minutes(5),
    Duration::minutes(30),
    Duration::hours(2),
    Duration::hours(5),
    Duration::hours(10),
    Duration::hours(10),
];

/// How long a claimed delivery is left to the attempt that claimed it. A server that stops in the middle of an attempt leaves the
/// delivery pending, and it is due again after this time. It is longer than an attempt may take (`crate::webhooks::ATTEMPT_TIMEOUT`).
const CLAIM_TIME: Duration = Duration::minutes(1);

/// Deliveries of one webhook in one claim, so that a receiver that does not answer cannot take the place of the others.
const CLAIM_PER_WEBHOOK: i64 = 4;

/// Deliveries in one claim.
const CLAIM_MAX: i64 = 16;

/// Days that a finished delivery is kept.
const KEEP_DAYS: i64 = 30;

const LABEL_TAKEN_MESSAGE: &str = "A webhook with this label already exists.";

/// What a webhook can report. The names are the `type` of the payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum WebhookEvent {
    #[serde(rename = "ticket.created")]
    TicketCreated,
    /// A public message that the client can read. Internal notes and drafts are not reported.
    #[serde(rename = "ticket.commented")]
    TicketCommented,
    #[serde(rename = "ticket.status_changed")]
    TicketStatusChanged,
    #[serde(rename = "ticket.assigned")]
    TicketAssigned,
    /// The client says that the version it tried works (docs/solutions.md).
    #[serde(rename = "ticket.solution_accepted")]
    TicketSolutionAccepted,
    /// The client says that the version it tried is still wrong.
    #[serde(rename = "ticket.solution_rejected")]
    TicketSolutionRejected,
    /// A person authorized the release of an accepted version that waited for it.
    #[serde(rename = "ticket.release_authorized")]
    TicketReleaseAuthorized,
    #[serde(rename = "task.created")]
    TaskCreated,
    #[serde(rename = "task.updated")]
    TaskUpdated,
    #[serde(rename = "task.commented")]
    TaskCommented,
}

impl WebhookEvent {
    /// Every event, in the order the API answers them.
    pub const ALL: [Self; 10] = [
        Self::TicketCreated,
        Self::TicketCommented,
        Self::TicketStatusChanged,
        Self::TicketAssigned,
        Self::TicketSolutionAccepted,
        Self::TicketSolutionRejected,
        Self::TicketReleaseAuthorized,
        Self::TaskCreated,
        Self::TaskUpdated,
        Self::TaskCommented,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TicketCreated => "ticket.created",
            Self::TicketCommented => "ticket.commented",
            Self::TicketStatusChanged => "ticket.status_changed",
            Self::TicketAssigned => "ticket.assigned",
            Self::TicketSolutionAccepted => "ticket.solution_accepted",
            Self::TicketSolutionRejected => "ticket.solution_rejected",
            Self::TicketReleaseAuthorized => "ticket.release_authorized",
            Self::TaskCreated => "task.created",
            Self::TaskUpdated => "task.updated",
            Self::TaskCommented => "task.commented",
        }
    }
}

/// Where a delivery is: waiting for its next attempt, accepted by the receiver, or given up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum DeliveryState {
    Pending,
    Delivered,
    Failed,
}

/// Why an attempt failed. The receiver's answer is never kept, only its HTTP status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum DeliveryError {
    /// The receiver answered with a status other than 2xx. A redirect is one: it is not followed.
    Status,
    Timeout,
    Unreachable,
    /// The address is not public, and the operator does not list it.
    AddressRefused,
    /// The master key cannot open the stored secret. The webhook has to be created again.
    SecretUnreadable,
}

/// One webhook as the administration panel shows it. It never holds the secret.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct WebhookDto {
    pub id: Uuid,
    pub label: String,
    pub url: String,
    pub events: Vec<WebhookEvent>,
    pub for_ai: bool,
    pub account_id: Option<Uuid>,
    pub account_name: Option<String>,
    pub enabled: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A page of [`WebhookDto`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct WebhookList {
    pub items: Vec<WebhookDto>,
    pub total: i64,
}

/// Answer of `POST /admin/webhooks`: the webhook and its secret, which no other answer holds.
#[derive(Serialize, TS)]
#[ts(export)]
pub struct CreatedWebhook {
    pub webhook: WebhookDto,
    pub secret: String,
}

/// Body of `POST /admin/webhooks`. Unknown fields are refused.
#[derive(Debug, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct CreateWebhook {
    pub label: String,
    pub url: String,
    pub events: Vec<WebhookEvent>,
    /// True when an AI reads what this webhook leads to: the tickets of clients without AI consent are left out.
    pub for_ai: bool,
    /// The staff account the application acts as. What that account does is not sent back to it.
    #[ts(optional = nullable)]
    pub account_id: Option<Uuid>,
}

/// Body of `PATCH /admin/webhooks/{id}`. An absent field is kept; `account_id: null` removes the account.
#[derive(Debug, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct UpdateWebhook {
    #[ts(optional = nullable)]
    pub label: Option<String>,
    #[ts(optional = nullable)]
    pub url: Option<String>,
    #[ts(optional = nullable)]
    pub events: Option<Vec<WebhookEvent>>,
    #[ts(optional = nullable)]
    pub for_ai: Option<bool>,
    #[serde(default)]
    #[ts(optional, type = "string | null")]
    pub account_id: Clearable<Uuid>,
    #[ts(optional = nullable)]
    pub enabled: Option<bool>,
}

/// One delivery as the panel shows it. `subject` is the key of its ticket or task.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, sqlx::FromRow)]
#[ts(export)]
pub struct WebhookDeliveryDto {
    pub id: Uuid,
    pub event: String,
    pub subject: String,
    pub state: DeliveryState,
    pub attempts: i32,
    /// When the next attempt is due, while the delivery is pending.
    pub next_at: Option<DateTime<Utc>>,
    pub last_status: Option<i32>,
    pub last_error: Option<DeliveryError>,
    pub last_attempt_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

/// A page of [`WebhookDeliveryDto`], newest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct WebhookDeliveryList {
    pub items: Vec<WebhookDeliveryDto>,
    pub total: i64,
}

#[derive(sqlx::FromRow)]
struct WebhookRow {
    id: Uuid,
    label: String,
    url: String,
    events: Vec<String>,
    for_ai: bool,
    account_id: Option<Uuid>,
    account_name: Option<String>,
    enabled: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl WebhookRow {
    fn into_dto(self) -> WebhookDto {
        WebhookDto {
            id: self.id,
            label: self.label,
            url: self.url,
            events: WebhookEvent::ALL
                .into_iter()
                .filter(|event| self.events.iter().any(|name| name == event.as_str()))
                .collect(),
            for_ai: self.for_ai,
            account_id: self.account_id,
            account_name: self.account_name,
            enabled: self.enabled,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

const WEBHOOK_SELECT: &str = "SELECT w.id, w.label, w.url, w.events, w.for_ai, w.account_id, \
     (SELECT u.name FROM users u WHERE u.id = w.account_id) AS account_name, w.enabled, w.created_at, w.updated_at \
     FROM webhooks w";

async fn find(
    conn: &mut PgConnection,
    id: Uuid,
    lock: bool,
) -> Result<Option<WebhookRow>, AppError> {
    let tail = if lock { " FOR NO KEY UPDATE" } else { "" };
    let sql = format!("{WEBHOOK_SELECT} WHERE w.id = $1{tail}");
    Ok(sqlx::query_as::<_, WebhookRow>(AssertSqlSafe(sql))
        .bind(id)
        .fetch_optional(conn)
        .await?)
}

/// Checks the address of a webhook and answers it as it is stored. It is `https` with no credentials and no fragment, and a
/// literal address in it is public. An origin of `private_origins` (`TASKEL_WEBHOOK_PRIVATE_ORIGINS`) may also be `http`, or
/// inside a private network. The names of the other addresses are checked at each attempt, when they are resolved.
pub fn address(private_origins: &[String], raw: &str) -> Result<String, AppError> {
    validation::no_control_characters("url", raw)?;
    let raw = raw.trim();
    let refused = |message: &str| AppError::field("url", message);
    if raw.chars().count() > URL_MAX_CHARS {
        return Err(refused("Use an address of at most 500 characters."));
    }
    let url = Url::parse(raw).map_err(|_| refused("Use an address such as https://host/path."))?;
    if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
        return Err(refused(
            "Use an address without a user, a password or a fragment.",
        ));
    }
    if !address_allowed(private_origins, &url) {
        return Err(refused(
            "Use a public https address. The operator lists the private ones that a webhook may use.",
        ));
    }
    // The parsed form may be longer than the text (percent-encoding), and the table keeps 500 characters.
    if url.as_str().len() > URL_MAX_CHARS {
        return Err(refused("Use an address of at most 500 characters."));
    }
    Ok(url.into())
}

/// Whether the operator lists the origin of `url`.
pub fn is_private_origin(private_origins: &[String], url: &Url) -> bool {
    let origin = url.origin().ascii_serialization();
    private_origins.contains(&origin)
}

/// The rule of [`address`] on where a call may go, checked when a webhook is saved and again before each attempt.
pub fn address_allowed(private_origins: &[String], url: &Url) -> bool {
    if is_private_origin(private_origins, url) {
        return true;
    }
    let literal = url.host_str().and_then(|host| {
        host.trim_start_matches('[')
            .trim_end_matches(']')
            .parse()
            .ok()
    });
    url.scheme() == "https" && url.host_str().is_some() && literal.is_none_or(is_public)
}

/// The names of the chosen events, once each and in a fixed order. At least one is needed.
fn event_names(events: &[WebhookEvent]) -> Result<Vec<&'static str>, AppError> {
    if events.is_empty() {
        return Err(AppError::field("events", "Choose at least one event."));
    }
    Ok(WebhookEvent::ALL
        .into_iter()
        .filter(|event| events.contains(event))
        .map(WebhookEvent::as_str)
        .collect())
}

/// The account of a webhook is a staff account.
async fn check_account(conn: &mut PgConnection, account: Uuid) -> Result<(), AppError> {
    let staff: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users WHERE id = $1 AND kind = $2)")
            .bind(account)
            .bind(UserKind::Staff)
            .fetch_one(conn)
            .await?;
    if staff {
        Ok(())
    } else {
        Err(AppError::field("account_id", "Choose a staff account."))
    }
}

/// Writes the activity row of a change of a webhook. The row never holds the address, which may carry a secret of the receiver.
async fn record(
    conn: &mut PgConnection,
    actor: &Actor,
    id: Uuid,
    action: &str,
    data: Value,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    activity::record(
        conn,
        Entry {
            actor_id: Some(actor.user_id),
            via: actor.via,
            client_label: actor.client_label.as_deref(),
            entity_type: "webhook",
            entity_id: Some(id),
            action,
            data,
        },
        now,
    )
    .await
}

/// Lists the webhooks, oldest first, one page. Administrators with a session only.
pub async fn list(db: &PgPool, actor: &Actor, page: Page) -> Result<WebhookList, AppError> {
    actor.require_in_session(Permission::IntegrationsManage)?;
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM webhooks")
        .fetch_one(db)
        .await?;
    let sql = format!("{WEBHOOK_SELECT} ORDER BY w.created_at, w.id LIMIT $1 OFFSET $2");
    let rows = sqlx::query_as::<_, WebhookRow>(AssertSqlSafe(sql))
        .bind(page.limit)
        .bind(page.offset)
        .fetch_all(db)
        .await?;
    Ok(WebhookList {
        items: rows.into_iter().map(WebhookRow::into_dto).collect(),
        total,
    })
}

/// Adds a webhook with a new random secret, and answers the secret this one time.
pub async fn create(
    db: &PgPool,
    cipher: Option<&Cipher>,
    private_origins: &[String],
    actor: &Actor,
    input: CreateWebhook,
    now: DateTime<Utc>,
) -> Result<CreatedWebhook, AppError> {
    actor.require_in_session(Permission::IntegrationsManage)?;
    let label = validation::connection_label(&input.label)?;
    let url = address(private_origins, &input.url)?;
    let events = event_names(&input.events)?;
    let cipher =
        cipher.ok_or_else(|| AppError::Internal("the master key is not loaded".to_owned()))?;
    let id = Uuid::now_v7();
    let mut bytes = [0_u8; SECRET_BYTES];
    rand::fill(&mut bytes);
    let secret = format!("{SECRET_PREFIX}{}", STANDARD.encode(bytes));
    let sealed = cipher
        .seal(&field_aad(TABLE, id, SECRET_FIELD), secret.as_bytes())
        .map_err(|_| AppError::Internal("a webhook secret cannot be sealed".to_owned()))?;

    let mut tx = db.begin().await?;
    if let Some(account) = input.account_id {
        check_account(&mut tx, account).await?;
    }
    sqlx::query(
        "INSERT INTO webhooks (id, label, url, secret_ciphertext, secret_nonce, events, for_ai, account_id, \
          created_by, updated_by, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $9, $10, $10)",
    )
    .bind(id)
    .bind(&label)
    .bind(&url)
    .bind(sealed.ciphertext.as_slice())
    .bind(sealed.nonce.as_slice())
    .bind(&events)
    .bind(input.for_ai)
    .bind(input.account_id)
    .bind(actor.user_id)
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(|err| unique_violation(err, LABEL_TAKEN_MESSAGE))?;
    record(
        &mut tx,
        actor,
        id,
        "webhook.created",
        json!({ "label": label, "events": events }),
        now,
    )
    .await?;
    let row = find(&mut tx, id, false).await?.ok_or_else(|| {
        AppError::Internal("a webhook created in this transaction is missing".to_owned())
    })?;
    tx.commit().await?;
    Ok(CreatedWebhook {
        webhook: row.into_dto(),
        secret,
    })
}

/// Changes a webhook. Only the fields that really change are written, and only then is `webhook.updated` recorded. A webhook that
/// is switched off reports no new change, and the deliveries it still has wait until it is switched on again.
pub async fn update(
    db: &PgPool,
    private_origins: &[String],
    actor: &Actor,
    id: Uuid,
    input: UpdateWebhook,
    now: DateTime<Utc>,
) -> Result<WebhookDto, AppError> {
    actor.require_in_session(Permission::IntegrationsManage)?;
    let label = input
        .label
        .as_deref()
        .map(validation::connection_label)
        .transpose()?;
    let url = input
        .url
        .as_deref()
        .map(|raw| address(private_origins, raw))
        .transpose()?;
    let events = input.events.as_deref().map(event_names).transpose()?;

    let mut tx = db.begin().await?;
    let current = find(&mut tx, id, true).await?.ok_or(AppError::NotFound)?;
    let account_id = match input.account_id {
        Clearable::Keep => current.account_id,
        Clearable::Clear => None,
        Clearable::Set(account) => {
            check_account(&mut tx, account).await?;
            Some(account)
        }
    };
    let next_label = label.unwrap_or_else(|| current.label.clone());
    let next_url = url.unwrap_or_else(|| current.url.clone());
    let next_events: Vec<String> = events.map_or_else(
        || current.events.clone(),
        |names| names.into_iter().map(str::to_owned).collect(),
    );
    let for_ai = input.for_ai.unwrap_or(current.for_ai);
    let enabled = input.enabled.unwrap_or(current.enabled);

    let changed: Vec<&str> = [
        ("label", next_label != current.label),
        ("url", next_url != current.url),
        ("events", next_events != current.events),
        ("for_ai", for_ai != current.for_ai),
        ("account_id", account_id != current.account_id),
        ("enabled", enabled != current.enabled),
    ]
    .into_iter()
    .filter_map(|(field, differs)| differs.then_some(field))
    .collect();
    if changed.is_empty() {
        return Ok(current.into_dto());
    }
    sqlx::query(
        "UPDATE webhooks SET label = $2, url = $3, events = $4, for_ai = $5, account_id = $6, enabled = $7, \
         updated_by = $8, updated_at = $9 WHERE id = $1",
    )
    .bind(id)
    .bind(&next_label)
    .bind(&next_url)
    .bind(&next_events)
    .bind(for_ai)
    .bind(account_id)
    .bind(enabled)
    .bind(actor.user_id)
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(|err| unique_violation(err, LABEL_TAKEN_MESSAGE))?;
    record(
        &mut tx,
        actor,
        id,
        "webhook.updated",
        json!({ "label": next_label, "fields": changed }),
        now,
    )
    .await?;
    let row = find(&mut tx, id, false)
        .await?
        .ok_or_else(|| AppError::Internal("an updated webhook is missing".to_owned()))?;
    tx.commit().await?;
    Ok(row.into_dto())
}

/// Removes a webhook and its deliveries, the ones that wait included.
pub async fn remove(
    db: &PgPool,
    actor: &Actor,
    id: Uuid,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    actor.require_in_session(Permission::IntegrationsManage)?;
    let mut tx = db.begin().await?;
    let label: String = sqlx::query_scalar("DELETE FROM webhooks WHERE id = $1 RETURNING label")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(AppError::NotFound)?;
    record(
        &mut tx,
        actor,
        id,
        "webhook.removed",
        json!({ "label": label }),
        now,
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

const DELIVERY_SELECT: &str = "SELECT d.id, d.event, \
     COALESCE(d.payload #>> '{ticket,key}', d.payload #>> '{task,key}', '') AS subject, d.state, d.attempts, \
     CASE WHEN d.state = 'pending' THEN d.next_at END AS next_at, d.last_status, d.last_error, d.last_attempt_at, d.created_at \
     FROM webhook_deliveries d";

/// Lists the deliveries of a webhook, newest first, one page.
pub async fn deliveries(
    db: &PgPool,
    actor: &Actor,
    id: Uuid,
    page: Page,
) -> Result<WebhookDeliveryList, AppError> {
    actor.require_in_session(Permission::IntegrationsManage)?;
    let mut conn = db.acquire().await?;
    find(&mut conn, id, false)
        .await?
        .ok_or(AppError::NotFound)?;
    let total: i64 =
        sqlx::query_scalar("SELECT count(*) FROM webhook_deliveries WHERE webhook_id = $1")
            .bind(id)
            .fetch_one(&mut *conn)
            .await?;
    let sql = format!(
        "{DELIVERY_SELECT} WHERE d.webhook_id = $1 ORDER BY d.created_at DESC, d.id DESC LIMIT $2 OFFSET $3"
    );
    let items = sqlx::query_as::<_, WebhookDeliveryDto>(AssertSqlSafe(sql))
        .bind(id)
        .bind(page.limit)
        .bind(page.offset)
        .fetch_all(&mut *conn)
        .await?;
    Ok(WebhookDeliveryList { items, total })
}

/// Sends a finished delivery again, with the same id and all its attempts. One that still waits is `conflict`.
pub async fn resend(
    db: &PgPool,
    actor: &Actor,
    id: Uuid,
    delivery: Uuid,
    now: DateTime<Utc>,
) -> Result<WebhookDeliveryDto, AppError> {
    actor.require_in_session(Permission::IntegrationsManage)?;
    let mut tx = db.begin().await?;
    let state: DeliveryState = sqlx::query_scalar(
        "SELECT state FROM webhook_deliveries WHERE id = $1 AND webhook_id = $2 FOR NO KEY UPDATE",
    )
    .bind(delivery)
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(AppError::NotFound)?;
    if state == DeliveryState::Pending {
        return Err(AppError::Conflict(
            "This delivery is already waiting to be sent.".to_owned(),
        ));
    }
    sqlx::query(
        "UPDATE webhook_deliveries SET state = 'pending', attempts = 0, next_at = $2 WHERE id = $1",
    )
    .bind(delivery)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    record(
        &mut tx,
        actor,
        id,
        "webhook.delivery_resent",
        json!({ "delivery": delivery }),
        now,
    )
    .await?;
    let sql = format!("{DELIVERY_SELECT} WHERE d.id = $1");
    let row = sqlx::query_as::<_, WebhookDeliveryDto>(AssertSqlSafe(sql))
        .bind(delivery)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(row)
}

/// The events of one activity row, each with what its payload says of the change. An action that no webhook reports gives none.
/// Text that a person wrote is left out here: a changed title or description is only a name in `fields`.
fn events_of(action: &str, data: &Value) -> Vec<(WebhookEvent, Map<String, Value>)> {
    let changes = &data["changes"];
    let from_to = |field: &str| {
        changes
            .get(field)
            .map(|change| json!({ "from": change["old"], "to": change["new"] }))
    };
    // The version is a commit or a release, never a sentence (`ticket_solutions`), so it may go in a payload.
    let answered = || {
        let mut entries = vec![
            ("message_id", data["message_id"].clone()),
            ("version", data["version"].clone()),
        ];
        if let Some(release) = data.get("release") {
            entries.push(("release", release.clone()));
        }
        entries
    };
    let mut found = Vec::new();
    let mut push = |event, entries: Vec<(&str, Value)>| {
        let detail = entries
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value))
            .collect();
        found.push((event, detail));
    };
    match action {
        "ticket.created" => push(WebhookEvent::TicketCreated, vec![]),
        "ticket.message_added" if data["visibility"] == "public" => push(
            WebhookEvent::TicketCommented,
            vec![("message_id", data["message_id"].clone())],
        ),
        "ticket.draft_sent" => push(
            WebhookEvent::TicketCommented,
            vec![("message_id", data["message_id"].clone())],
        ),
        "ticket.updated" => {
            if let Some(status) = from_to("status") {
                push(WebhookEvent::TicketStatusChanged, vec![("status", status)]);
            }
            if let Some(assignee) = from_to("assignee_id") {
                push(
                    WebhookEvent::TicketAssigned,
                    vec![("assignee_id", assignee)],
                );
            }
        }
        "ticket.solution_accepted" => push(WebhookEvent::TicketSolutionAccepted, answered()),
        "ticket.solution_rejected" => push(WebhookEvent::TicketSolutionRejected, answered()),
        "ticket.release_authorized" => push(WebhookEvent::TicketReleaseAuthorized, answered()),
        "task.created" => push(WebhookEvent::TaskCreated, vec![]),
        "task.updated" => {
            let fields: Vec<&String> = changes
                .as_object()
                .map(|fields| fields.keys().collect())
                .unwrap_or_default();
            let mut detail = vec![("fields", json!(fields))];
            for field in ["status", "assignee_id"] {
                if let Some(change) = from_to(field) {
                    detail.push((field, change));
                }
            }
            push(WebhookEvent::TaskUpdated, detail);
        }
        "task.commented" => push(
            WebhookEvent::TaskCommented,
            vec![("comment_id", data["comment_id"].clone())],
        ),
        _ => {}
    }
    found
}

/// What a payload says of its ticket or task, read in the transaction of the change.
#[derive(sqlx::FromRow)]
struct Subject {
    key: String,
    project: Option<String>,
    client_id: Option<Uuid>,
    project_id: Option<Uuid>,
    ai_consent: bool,
}

/// Writes one delivery for each webhook that wants the change of `entry`. `activity::record` calls it for every row, so no change
/// can be logged and not reported. A webhook for an AI gets nothing of a ticket whose client has no AI consent, and no webhook gets
/// what its own account did, nor what is outside the scope of that account (docs/permissions.md).
pub async fn queue(
    conn: &mut PgConnection,
    entry: &Entry<'_>,
    at: DateTime<Utc>,
) -> Result<(), AppError> {
    let events = events_of(entry.action, &entry.data);
    let Some(entity) = entry.entity_id.filter(|_| !events.is_empty()) else {
        return Ok(());
    };
    let names: Vec<&str> = events.iter().map(|(event, _)| event.as_str()).collect();
    // The lock keeps the webhook until the commit: one removed in the meantime would otherwise refuse the row that names it, and
    // the person's change would fail with it.
    let hooks: Vec<(Uuid, Vec<String>, bool)> = sqlx::query_as(
        "SELECT id, events, for_ai FROM webhooks \
         WHERE enabled AND events && $1::text[] AND account_id IS DISTINCT FROM $2 \
         ORDER BY id FOR KEY SHARE",
    )
    .bind(&names)
    .bind(entry.actor_id)
    .fetch_all(&mut *conn)
    .await?;
    if hooks.is_empty() {
        return Ok(());
    }

    let (subject_name, sql) = if entry.entity_type == "ticket" {
        (
            "ticket",
            "SELECT 'TK-' || t.number AS key, p.key AS project, t.client_id, t.project_id, \
                    c.ai_enabled AS ai_consent \
             FROM tickets t JOIN clients c ON c.id = t.client_id LEFT JOIN projects p ON p.id = t.project_id \
             WHERE t.id = $1",
        )
    } else {
        (
            "task",
            "SELECT p.key || '-' || k.number AS key, p.key AS project, p.client_id, k.project_id, true AS ai_consent \
             FROM tasks k JOIN projects p ON p.id = k.project_id WHERE k.id = $1",
        )
    };
    let Some(subject) = sqlx::query_as::<_, Subject>(sql)
        .bind(entity)
        .fetch_optional(&mut *conn)
        .await?
    else {
        return Ok(());
    };
    let inside: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM webhooks WHERE id = ANY($1) AND (account_id IS NULL OR staff_sees(account_id, $2, $3))",
    )
    .bind(hooks.iter().map(|(id, ..)| *id).collect::<Vec<_>>())
    .bind(subject.client_id)
    .bind(subject.project_id)
    .fetch_all(&mut *conn)
    .await?;
    let actor_kind: Option<UserKind> = match entry.actor_id {
        Some(actor) => {
            sqlx::query_scalar("SELECT kind FROM users WHERE id = $1")
                .bind(actor)
                .fetch_optional(&mut *conn)
                .await?
        }
        None => None,
    };

    for (event, detail) in events {
        let mut payload = json!({
            "type": event.as_str(),
            "timestamp": at,
            "actor": { "id": entry.actor_id, "kind": actor_kind },
            "change": detail,
        });
        payload[subject_name] = json!({ "key": subject.key, "project": subject.project });
        for (hook, wanted, for_ai) in &hooks {
            if !wanted.iter().any(|name| name == event.as_str())
                || (*for_ai && !subject.ai_consent)
                || !inside.contains(hook)
            {
                continue;
            }
            sqlx::query(
                "INSERT INTO webhook_deliveries (id, webhook_id, event, payload, next_at, created_at) \
                 VALUES ($1, $2, $3, $4, $5, $5)",
            )
            .bind(Uuid::now_v7())
            .bind(hook)
            .bind(event.as_str())
            .bind(&payload)
            .bind(at)
            .execute(&mut *conn)
            .await?;
        }
    }
    Ok(())
}

/// One delivery to send now: its address, its payload, and its secret, still sealed.
#[derive(sqlx::FromRow)]
pub struct Due {
    pub id: Uuid,
    webhook_id: Uuid,
    pub attempts: i32,
    pub url: String,
    pub payload: Value,
    secret_ciphertext: Vec<u8>,
    secret_nonce: Vec<u8>,
}

impl Due {
    /// The signing secret, opened for one attempt. `None` when the master key cannot open it.
    pub fn secret(&self, cipher: Option<&Cipher>) -> Option<ApiKey> {
        cipher?
            .open(
                &field_aad(TABLE, self.webhook_id, SECRET_FIELD),
                &self.secret_nonce,
                &self.secret_ciphertext,
            )
            .ok()
    }
}

/// Takes the deliveries that are due, counts the attempt that begins, and keeps each one from another claim for [`CLAIM_TIME`].
pub async fn claim(db: &PgPool, now: DateTime<Utc>) -> Result<Vec<Due>, AppError> {
    Ok(sqlx::query_as::<_, Due>(
        "WITH due AS ( \
           SELECT d.id, d.next_at, row_number() OVER (PARTITION BY d.webhook_id ORDER BY d.next_at, d.id) AS place \
           FROM webhook_deliveries d JOIN webhooks w ON w.id = d.webhook_id \
           WHERE d.state = 'pending' AND d.next_at <= $1 AND w.enabled), \
         chosen AS (SELECT id FROM due WHERE place <= $3 ORDER BY next_at, id LIMIT $4) \
         UPDATE webhook_deliveries d SET attempts = d.attempts + 1, next_at = $2, last_attempt_at = $1 \
         FROM webhooks w \
         WHERE d.id IN (SELECT id FROM chosen) AND w.id = d.webhook_id AND d.state = 'pending' AND d.next_at <= $1 \
         RETURNING d.id, d.webhook_id, d.attempts, w.url, d.payload, w.secret_ciphertext, w.secret_nonce",
    )
    .bind(now)
    .bind(now + CLAIM_TIME)
    .bind(CLAIM_PER_WEBHOOK)
    .bind(CLAIM_MAX)
    .fetch_all(db)
    .await?)
}

/// How an attempt ended: the HTTP status, when the receiver answered, and why it failed, when it did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outcome {
    pub status: Option<u16>,
    pub error: Option<DeliveryError>,
}

/// When a delivery is tried again after its attempt number `attempts` failed, or `None` when that was the last one.
fn retry_at(attempts: i32, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let done = usize::try_from(attempts).ok()?.checked_sub(1)?;
    RETRY_WAITS.get(done).map(|wait| now + *wait)
}

/// Writes how an attempt ended. A delivery removed with its webhook in the meantime is left alone.
pub async fn settle(
    db: &PgPool,
    delivery: &Due,
    outcome: Outcome,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    let retry = retry_at(delivery.attempts, now);
    let state = match (outcome.error, retry) {
        (None, _) => DeliveryState::Delivered,
        (Some(_), Some(_)) => DeliveryState::Pending,
        (Some(_), None) => DeliveryState::Failed,
    };
    sqlx::query(
        "UPDATE webhook_deliveries SET state = $2, next_at = COALESCE($3, next_at), last_status = $4, last_error = $5 \
         WHERE id = $1 AND state = 'pending' AND attempts = $6",
    )
    .bind(delivery.id)
    .bind(state)
    .bind(retry)
    .bind(outcome.status.map(i32::from))
    .bind(outcome.error)
    .bind(delivery.attempts)
    .execute(db)
    .await?;
    Ok(())
}

/// Deletes the finished deliveries that are older than [`KEEP_DAYS`] days, and answers how many.
pub async fn prune(db: &PgPool, now: DateTime<Utc>) -> Result<u64, AppError> {
    Ok(
        sqlx::query("DELETE FROM webhook_deliveries WHERE state <> 'pending' AND created_at < $1")
            .bind(now - Duration::days(KEEP_DAYS))
            .execute(db)
            .await?
            .rows_affected(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_public_https_address_is_taken_and_a_private_one_needs_the_operator() {
        let listed = vec!["http://127.0.0.1:9000".to_owned()];
        for good in ["https://hooks.example.com/a?b=c", "https://8.8.8.8/x"] {
            assert!(address(&[], good).is_ok(), "{good}");
        }
        assert!(address(&listed, "http://127.0.0.1:9000/hooks/x").is_ok());
        for bad in [
            "http://hooks.example.com/",
            "http://127.0.0.1:9000/hooks/x",
            "https://127.0.0.1/",
            "https://2130706433/",
            "https://10.0.0.5/",
            "https://100.64.1.1/",
            "https://169.254.169.254/latest",
            "https://[::1]/",
            "https://user:pass@hooks.example.com/",
            "https://hooks.example.com/#x",
            "ftp://hooks.example.com/",
            "not an address",
            "",
        ] {
            assert!(address(&[], bad).is_err(), "{bad}");
        }
        assert!(
            address(&listed, "http://127.0.0.1:9001/").is_err(),
            "another port is another origin"
        );
    }

    #[test]
    fn an_internal_note_and_a_draft_are_not_reported() {
        let note = json!({ "visibility": "internal", "message_id": "m" });
        assert!(events_of("ticket.message_added", &note).is_empty());
        assert!(events_of("ticket.draft_created", &json!({})).is_empty());
        let public = json!({ "visibility": "public", "message_id": "m" });
        assert_eq!(events_of("ticket.message_added", &public).len(), 1);
    }

    #[test]
    fn a_changed_text_is_a_field_name_and_never_its_text() {
        let data = json!({ "changes": {
            "title": { "old": "secret before", "new": "secret after" },
            "status": { "old": "todo", "new": "done" },
        }});
        let events = events_of("task.updated", &data);
        assert_eq!(events.len(), 1);
        let detail = Value::Object(events[0].1.clone());
        assert!(!detail.to_string().contains("secret"), "{detail}");
        assert_eq!(detail["status"], json!({ "from": "todo", "to": "done" }));
        assert!(
            events_of("ticket.updated", &json!({ "changes": { "title": {} } })).is_empty(),
            "a ticket's text is not an event"
        );
    }

    #[test]
    fn the_waits_grow_and_end() {
        let now = Utc::now();
        assert_eq!(retry_at(1, now), Some(now + Duration::seconds(5)));
        assert_eq!(retry_at(7, now), Some(now + Duration::hours(10)));
        assert_eq!(retry_at(8, now), None);
    }
}
