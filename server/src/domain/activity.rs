//! The activity log (milestone M1, rules: Activity). Every identity mutation writes one row here, inside the transaction
//! of the change it records, so a change without its row cannot be committed. `data` never holds a secret: no token,
//! no password, no invitation link. Reading the log is for staff.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{AssertSqlSafe, PgConnection, PgPool};
use ts_rs::TS;
use uuid::Uuid;

use serde_json::{Map, Value, json};

use crate::{
    actor::Actor,
    domain::{
        access::{self, Permission},
        common::{Page, Via},
        tasks::{self, TaskKey},
        tickets,
        validation::{no_control_characters, without_control_characters},
        webhooks,
    },
    error::AppError,
};

/// Longest text of a change that the log keeps, in characters. The log shows what changed, not the whole text.
const LOGGED_TEXT_CHARS: usize = 200;

/// Longest client label the log keeps, in characters. A label is the name of the MCP client or its `User-Agent`; a client
/// chooses it, so the log cuts it like any other text a client sends (M2 security review).
pub const CLIENT_LABEL_CHARS: usize = 200;

/// The text of a changed field as the log keeps it: without its control characters, and its first 200 characters.
pub fn logged_text(text: &str) -> String {
    without_control_characters(text)
        .chars()
        .take(LOGGED_TEXT_CHARS)
        .collect()
}

/// The client label as the log keeps it: without its control characters, and its first [`CLIENT_LABEL_CHARS`] characters.
fn logged_client_label(label: &str) -> String {
    without_control_characters(label)
        .chars()
        .take(CLIENT_LABEL_CHARS)
        .collect()
}

/// The `data` of an update: every changed field with its old and new value, as in
/// `{"changes": {"status": {"old": "todo", "new": "done"}}}`. A field that did not change is not recorded.
#[derive(Debug, Default)]
pub struct Changes(Map<String, Value>);

impl Changes {
    /// Records that `field` went from `old` to `new`.
    pub fn record(&mut self, field: &str, old: Value, new: Value) {
        self.0
            .insert(field.to_owned(), json!({ "old": old, "new": new }));
    }

    /// True when no field changed, so there is nothing to log.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The `data` of the activity row.
    pub fn into_data(self) -> Value {
        json!({ "changes": self.0 })
    }
}

/// One row to write. `actor_id` is `None` for events without a signed-in actor, such as a failed login.
pub struct Entry<'a> {
    pub actor_id: Option<Uuid>,
    pub via: Via,
    pub client_label: Option<&'a str>,
    pub entity_type: &'a str,
    pub entity_id: Option<Uuid>,
    pub action: &'a str,
    pub data: serde_json::Value,
}

/// Writes `entry` at `at` on `conn`, which is normally the transaction of the change being recorded, and the deliveries of the
/// webhooks that report it (`webhooks::queue`), so that both commit with the change or not at all.
pub async fn record(
    conn: &mut PgConnection,
    entry: Entry<'_>,
    at: DateTime<Utc>,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO activity (id, at, actor_id, via, client_label, entity_type, entity_id, action, data) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(Uuid::now_v7())
    .bind(at)
    .bind(entry.actor_id)
    .bind(entry.via)
    .bind(entry.client_label.map(logged_client_label))
    .bind(entry.entity_type)
    .bind(entry.entity_id)
    .bind(entry.action)
    .bind(&entry.data)
    .execute(&mut *conn)
    .await?;
    webhooks::queue(conn, &entry, at).await
}

/// Filters of the activity list. Every field is optional and they combine with AND.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filter {
    pub entity_type: Option<String>,
    pub entity_id: Option<Uuid>,
    pub actor_id: Option<Uuid>,
    /// The channel the request came through: `web`, `desktop`, `api`, `mcp`, `assistant` or `system`.
    pub via: Option<Via>,
    /// A task key such as `WEB-12`: the rows of that task and the rows of its time entries (M2). A ticket key such as `TK-1001`:
    /// the rows of that ticket, its messages and files included (milestone M4-0S, item 5).
    pub entity_key: Option<String>,
}

/// One row of the activity log as the staff app shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ActivityDto {
    pub id: Uuid,
    pub at: DateTime<Utc>,
    pub actor_id: Option<Uuid>,
    pub actor_name: Option<String>,
    pub via: Via,
    pub client_label: Option<String>,
    pub entity_type: String,
    pub entity_id: Option<Uuid>,
    pub action: String,
    #[ts(type = "Record<string, unknown>")]
    pub data: serde_json::Value,
}

/// A page of [`ActivityDto`]. Exported to `app/src/types/api` by `scripts/gen-types.sh`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ActivityList {
    pub items: Vec<ActivityDto>,
    pub total: i64,
}

#[derive(sqlx::FromRow)]
struct ActivityRow {
    id: Uuid,
    at: DateTime<Utc>,
    actor_id: Option<Uuid>,
    actor_name: Option<String>,
    via: Via,
    client_label: Option<String>,
    entity_type: String,
    entity_id: Option<Uuid>,
    action: String,
    data: serde_json::Value,
}

/// The filters of the list, `$1` to `$8`.
const ACTIVITY_FILTERS: &str = "($1::text IS NULL OR a.entity_type = $1) \
     AND ($2::uuid IS NULL OR a.entity_id = $2) \
     AND ($3::uuid IS NULL OR a.actor_id = $3) \
     AND ($4::text IS NULL OR a.via = $4) \
     AND ($5::uuid IS NULL OR ((a.entity_type = 'task' AND a.entity_id = $5) \
          OR (a.entity_type = 'time_entry' \
              AND a.entity_id IN (SELECT te.id FROM time_entries te WHERE te.task_id = $5)))) \
     AND ($7::uuid IS NULL OR (a.entity_type = 'ticket' AND a.entity_id = $7)) \
     AND NOT ($6::bool AND a.entity_type = 'ticket' AND EXISTS (SELECT 1 FROM tickets t \
          JOIN clients c ON c.id = t.client_id WHERE t.id = a.entity_id AND NOT c.ai_enabled)) \
     AND NOT ($8::bool AND a.entity_type IN ('model_connection', 'assistant', 'webhook', 'agent'))";

/// The SQL condition of the rows `a` that the profile and the scope of the caller leave it (docs/permissions.md). The profiles are for
/// whoever manages the team, and the time of other people for whoever may read it. A caller whose scope is not the whole company
/// gets its own rows of the tokens, the rows of the team's accounts, and of everything else the rows of what it sees; a kind of row
/// that this does not name is left out.
fn seen_rows(actor: &Actor) -> String {
    let mut conditions = Vec::new();
    if !actor.can(Permission::TeamManage) {
        conditions.push("a.entity_type <> 'profile'".to_owned());
    }
    if !actor.can(Permission::ReportsView) && !actor.can(Permission::TimeManage) {
        conditions.push(format!(
            "(a.entity_type <> 'time_entry' OR EXISTS (SELECT 1 FROM time_entries te \
              WHERE te.id = a.entity_id AND te.user_id = '{}'))",
            actor.user_id
        ));
    }
    if !actor.scope_all {
        let ticket = access::sees(actor, "t.client_id", "t.project_id");
        let project = access::sees(actor, "p.client_id", "p.id");
        let client = access::sees_client(actor, "a.entity_id");
        let account = access::sees_client(actor, "x.client_id");
        conditions.push(format!(
            "CASE a.entity_type \
               WHEN 'ticket' THEN EXISTS (SELECT 1 FROM tickets t WHERE t.id = a.entity_id AND {ticket}) \
               WHEN 'project' THEN EXISTS (SELECT 1 FROM projects p WHERE p.id = a.entity_id AND {project}) \
               WHEN 'task' THEN EXISTS (SELECT 1 FROM tasks k JOIN projects p ON p.id = k.project_id \
                 WHERE k.id = a.entity_id AND {project}) \
               WHEN 'time_entry' THEN EXISTS (SELECT 1 FROM time_entries te JOIN tasks k ON k.id = te.task_id \
                 JOIN projects p ON p.id = k.project_id WHERE te.id = a.entity_id AND {project}) \
               WHEN 'client' THEN {client} \
               WHEN 'user' THEN EXISTS (SELECT 1 FROM users x WHERE x.id = a.entity_id \
                 AND (x.client_id IS NULL OR {account})) \
               WHEN 'token' THEN a.actor_id = '{me}' \
               ELSE false END",
            me = actor.user_id
        ));
    }
    if conditions.is_empty() {
        "true".to_owned()
    } else {
        conditions.join(" AND ")
    }
}

/// The data of a row without what it says of a person's access, unless the caller manages the team: the scope names clients.
fn without_access(mut data: Value, reads_access: bool) -> Value {
    if !reads_access && let Some(fields) = data.as_object_mut() {
        fields.remove("access");
    }
    data
}

/// Newest first, one page. Staff only, each what its profile and its scope leave it ([`seen_rows`]). A key (a task key or a ticket key) that names nothing matches no row.
/// A call with a
/// personal token (an AI-facing call) gets no rows of a ticket whose client has no AI consent (milestone M3-C, security review).
pub async fn list(
    db: &PgPool,
    actor: &Actor,
    filter: Filter,
    page: Page,
) -> Result<ActivityList, AppError> {
    actor.require_staff()?;
    // The type is text that reaches the query, so a control character is refused on it (milestone M6-0S, item 5).
    if let Some(entity_type) = filter.entity_type.as_deref() {
        no_control_characters("entity_type", entity_type)?;
    }
    // A key names a ticket (`TK-1001`, whose rows hold its messages and files) or a task (`WEB-12`). A key that names neither
    // matches no row (milestone M4-0S, item 5).
    let (task, ticket) = match filter.entity_key.as_deref() {
        None => (None, None),
        Some(raw) => {
            let mut conn = db.acquire().await?;
            if let Some(number) = tickets::number_of_key(raw) {
                let id: Option<Uuid> = sqlx::query_scalar(AssertSqlSafe(format!(
                    "SELECT t.id FROM tickets t WHERE t.number = $1 AND {}",
                    access::sees(actor, "t.client_id", "t.project_id")
                )))
                .bind(number)
                .fetch_optional(&mut *conn)
                .await?;
                match id {
                    Some(id) => (None, Some(id)),
                    None => {
                        return Ok(ActivityList {
                            items: Vec::new(),
                            total: 0,
                        });
                    }
                }
            } else {
                let key = TaskKey::parse(raw).ok_or_else(|| {
                    AppError::field(
                        "entity_key",
                        "Use a task key such as WEB-12 or a ticket key such as TK-1001.",
                    )
                })?;
                match tasks::find_id(&mut conn, actor, &key).await? {
                    Some(id) => (Some(id), None),
                    None => {
                        return Ok(ActivityList {
                            items: Vec::new(),
                            total: 0,
                        });
                    }
                }
            }
        }
    };
    // The task filter takes the task's own rows and the rows of its time entries. Time rows carry the entry's id, so
    // the entries of the task are found through `time_entries.task_id`, and deleted entries stay in the log.
    // A personal token is an AI-facing caller: the rows of tickets without the client's AI consent are left out for it
    // (`$6`; milestone M3-C, security review).
    let ai_facing = tickets::ai_facing(actor);
    // The rows of the assistant's settings, of its connections and of the webhooks belong to the administration panel: a session of whoever
    // manages the integrations reads them, and nothing else does, a personal token included (milestone M6-S, "Activity of the settings"; milestone M6,
    // security review).
    let settings_hidden = actor
        .require_in_session(Permission::IntegrationsManage)
        .is_err();
    let seen = seen_rows(actor);
    let total: i64 = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT count(*) FROM activity a WHERE {ACTIVITY_FILTERS} AND {seen}"
    )))
    .bind(filter.entity_type.as_deref())
    .bind(filter.entity_id)
    .bind(filter.actor_id)
    .bind(filter.via)
    .bind(task)
    .bind(ai_facing)
    .bind(ticket)
    .bind(settings_hidden)
    .fetch_one(db)
    .await?;
    let rows = sqlx::query_as::<_, ActivityRow>(AssertSqlSafe(format!(
        "SELECT a.id, a.at, a.actor_id, u.name AS actor_name, a.via, a.client_label, \
                a.entity_type, a.entity_id, a.action, a.data \
         FROM activity a LEFT JOIN users u ON u.id = a.actor_id \
         WHERE {ACTIVITY_FILTERS} AND {seen} \
         ORDER BY a.at DESC, a.id DESC \
         LIMIT $9 OFFSET $10"
    )))
    .bind(filter.entity_type.as_deref())
    .bind(filter.entity_id)
    .bind(filter.actor_id)
    .bind(filter.via)
    .bind(task)
    .bind(ai_facing)
    .bind(ticket)
    .bind(settings_hidden)
    .bind(page.limit)
    .bind(page.offset)
    .fetch_all(db)
    .await?;
    let reads_access = actor.can(Permission::TeamManage);
    Ok(ActivityList {
        items: rows
            .into_iter()
            .map(|row| ActivityDto {
                id: row.id,
                at: row.at,
                actor_id: row.actor_id,
                actor_name: row.actor_name,
                via: row.via,
                client_label: row.client_label,
                entity_type: row.entity_type,
                entity_id: row.entity_id,
                action: row.action,
                data: without_access(row.data, reads_access),
            })
            .collect(),
        total,
    })
}
