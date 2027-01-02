//! Projects (milestone M2: data model, rules and API). A project groups tasks and may belong to a client; an archived
//! project takes no new tasks. Staff only: a client user gets `forbidden` from every function here. Each change writes its
//! activity row in the same transaction. The HTTP handlers in `http::projects` are thin adapters over these functions.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{PgConnection, PgPool};
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    actor::Actor,
    domain::{
        access::{self, Permission},
        activity::{self, Changes, Entry, logged_text},
        clients,
        common::{Clearable, Page, UserKind, search_pattern},
        validation,
    },
    error::{AppError, unique_violation},
};

/// Characters of a description that a list row carries (M2 security review: a list must not grow with the text). A single
/// read answers the whole description.
pub const LIST_DESCRIPTION_CHARS: i32 = 500;

/// A project as the API shows it. `open_tasks` counts the tasks that are neither done nor canceled. In a list row the
/// description is cut to 500 characters and `description_truncated` says so; a single read answers the whole text, so
/// its flag is false.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ProjectDto {
    pub id: Uuid,
    pub key: String,
    pub name: String,
    pub description: String,
    pub description_truncated: bool,
    pub client_id: Option<Uuid>,
    pub client_name: Option<String>,
    /// The person in charge: who an agent hands a ticket of the project to (docs/agents.md).
    pub lead_id: Option<Uuid>,
    pub lead_name: Option<String>,
    pub is_archived: bool,
    pub open_tasks: i64,
    pub created_at: DateTime<Utc>,
}

/// Body of `POST /projects`. A project without a client is internal. Unknown fields are refused.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct CreateProject {
    pub key: String,
    pub name: String,
    #[ts(optional = nullable)]
    pub description: Option<String>,
    #[ts(optional = nullable)]
    pub client_id: Option<Uuid>,
    /// The person in charge: an active person of the team, never an agent.
    #[ts(optional = nullable)]
    pub lead_id: Option<Uuid>,
}

/// Body of `PATCH /projects/{key}`. The key never changes. `client_id` and `lead_id` are cleared with `null`. Unknown fields are refused.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct UpdateProject {
    #[ts(optional = nullable)]
    pub name: Option<String>,
    #[ts(optional = nullable)]
    pub description: Option<String>,
    #[serde(default)]
    #[ts(optional, type = "string | null")]
    pub client_id: Clearable<Uuid>,
    #[serde(default)]
    #[ts(optional, type = "string | null")]
    pub lead_id: Clearable<Uuid>,
    #[ts(optional = nullable)]
    pub is_archived: Option<bool>,
}

/// A page of [`ProjectDto`]. Exported to `app/src/types/api` by `scripts/gen-types.sh`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ProjectList {
    pub items: Vec<ProjectDto>,
    pub total: i64,
}

/// Filters of `GET /projects`. They combine with AND.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectFilter {
    /// Free text, matched against the name and the key without regard to case.
    pub q: Option<String>,
    pub client_id: Option<Uuid>,
    /// `Some(true)` lists the archived projects only, `Some(false)` the others.
    pub archived: Option<bool>,
}

/// A project to insert, already checked by the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewProject {
    pub key: String,
    pub name: String,
    pub description: String,
    pub client_id: Option<Uuid>,
    pub lead_id: Option<Uuid>,
    pub created_by: Option<Uuid>,
}

const KEY_MESSAGE: &str = "Use 2 to 10 letters or digits, starting with a letter, for example WEB.";

/// Whether `key` has the shape of a project key: 2 to 10 characters, an uppercase letter first, then uppercase letters
/// and digits (the CHECK of `0003_work.sql`).
pub fn is_key(key: &str) -> bool {
    (2..=10).contains(&key.len())
        && key.as_bytes()[0].is_ascii_uppercase()
        && key
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
}

/// The key of a project from a request body. It is trimmed and uppercased, then checked; a key that breaks the rule is a
/// validation error on `key`.
pub fn normalise_key(raw: &str) -> Result<String, AppError> {
    let key = raw.trim().to_ascii_uppercase();
    if is_key(&key) {
        Ok(key)
    } else {
        Err(AppError::field("key", KEY_MESSAGE))
    }
}

/// The key of a project from a path. The same rule applies, but a key that breaks it names no project: `not_found`.
pub fn path_key(raw: &str) -> Result<String, AppError> {
    let key = raw.trim().to_ascii_uppercase();
    if is_key(&key) {
        Ok(key)
    } else {
        Err(AppError::NotFound)
    }
}

#[derive(sqlx::FromRow)]
struct ProjectRow {
    id: Uuid,
    key: String,
    name: String,
    description: String,
    description_truncated: bool,
    client_id: Option<Uuid>,
    client_name: Option<String>,
    lead_id: Option<Uuid>,
    lead_name: Option<String>,
    is_archived: bool,
    open_tasks: i64,
    created_at: DateTime<Utc>,
}

impl From<ProjectRow> for ProjectDto {
    fn from(row: ProjectRow) -> Self {
        Self {
            id: row.id,
            key: row.key,
            name: row.name,
            description: row.description,
            description_truncated: row.description_truncated,
            client_id: row.client_id,
            client_name: row.client_name,
            lead_id: row.lead_id,
            lead_name: row.lead_name,
            is_archived: row.is_archived,
            open_tasks: row.open_tasks,
            created_at: row.created_at,
        }
    }
}

/// Reads a project by key. `None` when no project has it.
pub async fn find(conn: &mut PgConnection, key: &str) -> Result<Option<ProjectDto>, AppError> {
    let row = sqlx::query_as::<_, ProjectRow>(
        "SELECT p.id, p.key, p.name, p.description, false AS description_truncated, p.client_id, c.name AS client_name, \
                p.lead_id, l.name AS lead_name, p.is_archived, \
                (SELECT count(*) FROM tasks t WHERE t.project_id = p.id AND t.status NOT IN ('done', 'canceled')) AS open_tasks, \
                p.created_at \
         FROM projects p LEFT JOIN clients c ON c.id = p.client_id LEFT JOIN users l ON l.id = p.lead_id \
         WHERE p.key = $1",
    )
    .bind(key)
    .fetch_optional(conn)
    .await?;
    Ok(row.map(ProjectDto::from))
}

/// Inserts a project and returns its id. A key that is taken is a `conflict`. This writes no activity row: the caller
/// records `project.created`.
pub async fn insert(
    conn: &mut PgConnection,
    new: &NewProject,
    now: DateTime<Utc>,
) -> Result<Uuid, AppError> {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO projects (id, key, name, description, client_id, lead_id, is_archived, next_task_number, created_by, \
                               created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, false, 1, $7, $8, $8)",
    )
    .bind(id)
    .bind(&new.key)
    .bind(&new.name)
    .bind(&new.description)
    .bind(new.client_id)
    .bind(new.lead_id)
    .bind(new.created_by)
    .bind(now)
    .execute(conn)
    .await
    .map_err(|err| unique_violation(err, "A project with this key already exists."))?;
    Ok(id)
}

/// The person in charge of a project must be an active person of the team. An agent is none: it hands its tickets to them.
/// They are handed tickets of it, so they see the project and may work tickets.
async fn ensure_lead(
    conn: &mut PgConnection,
    user_id: Uuid,
    client_id: Option<Uuid>,
    project_id: Option<Uuid>,
) -> Result<(), AppError> {
    let person: Option<bool> =
        sqlx::query_scalar("SELECT agent_autonomy IS NULL FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_optional(&mut *conn)
            .await?;
    if person == Some(true)
        && access::can_work(
            conn,
            user_id,
            Permission::TicketsWork,
            client_id,
            project_id,
        )
        .await?
    {
        Ok(())
    } else {
        Err(AppError::field(
            "lead_id",
            "Choose an active person of the team who sees this project and works tickets. An agent cannot be in charge of a project.",
        ))
    }
}

/// The project `key` as an account of the team may name it in a request: one it does not see is the same as one that does not exist,
/// a validation error on `project`.
pub async fn ensure_named(
    conn: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<(), AppError> {
    let sql = format!(
        "SELECT EXISTS (SELECT 1 FROM projects p WHERE p.key = $1 AND {})",
        access::sees(actor, "p.client_id", "p.id")
    );
    let seen: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .bind(key)
        .fetch_one(conn)
        .await?;
    if seen {
        Ok(())
    } else {
        Err(AppError::field("project", "Choose an existing project."))
    }
}

/// The client of a project that `actor` creates or changes: it exists, and the whole client is in the scope of `actor`. A client that
/// is not seen is the same as one that does not exist.
async fn ensure_client(
    conn: &mut PgConnection,
    actor: &Actor,
    client_id: Uuid,
) -> Result<(), AppError> {
    if clients::find(&mut *conn, client_id).await?.is_some()
        && access::actor_sees(conn, actor, Some(client_id), None).await?
    {
        Ok(())
    } else {
        Err(AppError::field("client_id", "Choose an existing client."))
    }
}

/// Lists the projects of the caller's scope, ordered by key, one page at a time. Staff only: a client user gets `forbidden`.
pub async fn list(
    db: &PgPool,
    actor: &Actor,
    filter: ProjectFilter,
    page: Page,
) -> Result<ProjectList, AppError> {
    actor.require_staff()?;
    let search = search_pattern(filter.q.as_deref())?;
    let sees = access::sees(actor, "p.client_id", "p.id");
    let total: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT count(*) FROM projects p \
         WHERE ($1::text IS NULL OR p.name ILIKE $1 OR p.key ILIKE $1) \
           AND ($2::uuid IS NULL OR p.client_id = $2) \
           AND ($3::bool IS NULL OR p.is_archived = $3) AND {sees}"
    )))
    .bind(search.as_deref())
    .bind(filter.client_id)
    .bind(filter.archived)
    .fetch_one(db)
    .await?;
    let rows = sqlx::query_as::<_, ProjectRow>(sqlx::AssertSqlSafe(format!(
        "SELECT p.id, p.key, p.name, LEFT(p.description, $6) AS description, \
                length(p.description) > $6 AS description_truncated, p.client_id, c.name AS client_name, \
                p.lead_id, l.name AS lead_name, p.is_archived, \
                (SELECT count(*) FROM tasks t WHERE t.project_id = p.id AND t.status NOT IN ('done', 'canceled')) AS open_tasks, \
                p.created_at \
         FROM projects p LEFT JOIN clients c ON c.id = p.client_id LEFT JOIN users l ON l.id = p.lead_id \
         WHERE ($1::text IS NULL OR p.name ILIKE $1 OR p.key ILIKE $1) \
           AND ($2::uuid IS NULL OR p.client_id = $2) \
           AND ($3::bool IS NULL OR p.is_archived = $3) AND {sees} \
         ORDER BY p.key \
         LIMIT $4 OFFSET $5"
    )))
    .bind(search.as_deref())
    .bind(filter.client_id)
    .bind(filter.archived)
    .bind(page.limit)
    .bind(page.offset)
    .bind(LIST_DESCRIPTION_CHARS)
    .fetch_all(db)
    .await?;
    Ok(ProjectList {
        items: rows.into_iter().map(ProjectDto::from).collect(),
        total,
    })
}

/// Reads one project of the caller's scope by its key. Staff only.
pub async fn read(db: &PgPool, actor: &Actor, raw_key: &str) -> Result<ProjectDto, AppError> {
    actor.require_staff()?;
    let key = path_key(raw_key)?;
    let mut conn = db.acquire().await?;
    let project = find(&mut conn, &key).await?.ok_or(AppError::NotFound)?;
    ensure_seen(&mut conn, actor, &project).await?;
    Ok(project)
}

/// A project outside the scope of the caller is `not_found`, so its existence does not leak.
async fn ensure_seen(
    conn: &mut PgConnection,
    actor: &Actor,
    project: &ProjectDto,
) -> Result<(), AppError> {
    if access::actor_sees(conn, actor, project.client_id, Some(project.id)).await? {
        Ok(())
    } else {
        Err(AppError::NotFound)
    }
}

/// Creates a project. Whoever manages the projects. A client, when given, must exist and be in the caller's scope; an internal project
/// needs the whole scope, because no smaller one would hold it.
pub async fn create(
    db: &PgPool,
    actor: &Actor,
    input: CreateProject,
    now: DateTime<Utc>,
) -> Result<ProjectDto, AppError> {
    actor.require(Permission::ProjectsManage)?;
    let key = normalise_key(&input.key)?;
    let name = validation::name(&input.name)?;
    let description = validation::project_description(input.description.as_deref().unwrap_or(""))?;

    let mut tx = db.begin().await?;
    match input.client_id {
        Some(client_id) => ensure_client(&mut tx, actor, client_id).await?,
        None if !actor.scope_all => {
            return Err(AppError::field(
                "client_id",
                "Choose the client of this project.",
            ));
        }
        None => {}
    }
    if let Some(lead_id) = input.lead_id {
        ensure_lead(&mut tx, lead_id, input.client_id, None).await?;
    }
    let id = insert(
        &mut tx,
        &NewProject {
            key: key.clone(),
            name,
            description,
            client_id: input.client_id,
            lead_id: input.lead_id,
            created_by: Some(actor.user_id),
        },
        now,
    )
    .await?;
    activity::record(
        &mut tx,
        Entry {
            actor_id: Some(actor.user_id),
            via: actor.via,
            client_label: actor.client_label.as_deref(),
            entity_type: "project",
            entity_id: Some(id),
            action: "project.created",
            data: json!({ "key": key.as_str() }),
        },
        now,
    )
    .await?;
    let project = find(&mut tx, &key).await?.ok_or_else(|| {
        AppError::Internal("a project created in this transaction is missing".to_owned())
    })?;
    tx.commit().await?;
    Ok(project)
}

/// Edits a project: its name, description, client (`null` makes it internal), person in charge, and whether it is archived. Whoever manages the projects.
/// Only the fields that really change are written, and then `project.updated` records each one with its old and new value.
pub async fn update(
    db: &PgPool,
    actor: &Actor,
    raw_key: &str,
    input: UpdateProject,
    now: DateTime<Utc>,
) -> Result<ProjectDto, AppError> {
    actor.require(Permission::ProjectsManage)?;
    let key = path_key(raw_key)?;
    let name = input.name.as_deref().map(validation::name).transpose()?;
    let description = input
        .description
        .as_deref()
        .map(validation::project_description)
        .transpose()?;

    let mut tx = db.begin().await?;
    // The row is locked before it is read, so two edits cannot overwrite each other.
    let locked: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM projects WHERE key = $1 FOR NO KEY UPDATE")
            .bind(&key)
            .fetch_optional(&mut *tx)
            .await?;
    if locked.is_none() {
        return Err(AppError::NotFound);
    }
    let current = find(&mut tx, &key).await?.ok_or(AppError::NotFound)?;
    ensure_seen(&mut tx, actor, &current).await?;
    let next_client = input.client_id.apply(current.client_id);
    if next_client != current.client_id {
        match next_client {
            Some(client_id) => ensure_client(&mut tx, actor, client_id).await?,
            // Without its client the project would leave the scope of whoever sees it through the client.
            None if !access::actor_sees(&mut tx, actor, None, Some(current.id)).await? => {
                return Err(AppError::field(
                    "client_id",
                    "Choose the client of this project.",
                ));
            }
            None => {}
        }
    }

    if let Clearable::Set(lead_id) = input.lead_id
        && Some(lead_id) != current.lead_id
    {
        ensure_lead(&mut tx, lead_id, next_client, Some(current.id)).await?;
    }

    let next_name = name.unwrap_or_else(|| current.name.clone());
    let next_description = description.unwrap_or_else(|| current.description.clone());
    let next_lead = input.lead_id.apply(current.lead_id);
    let next_archived = input.is_archived.unwrap_or(current.is_archived);

    let mut changes = Changes::default();
    if next_name != current.name {
        changes.record("name", json!(current.name), json!(next_name));
    }
    if next_description != current.description {
        changes.record(
            "description",
            json!(logged_text(&current.description)),
            json!(logged_text(&next_description)),
        );
    }
    if next_client != current.client_id {
        changes.record("client_id", json!(current.client_id), json!(next_client));
    }
    if next_lead != current.lead_id {
        changes.record("lead_id", json!(current.lead_id), json!(next_lead));
    }
    if next_archived != current.is_archived {
        changes.record(
            "is_archived",
            json!(current.is_archived),
            json!(next_archived),
        );
    }
    // Tickets keep their project, and a ticket's project must belong to the ticket's client. So a project that tickets of
    // another client name cannot change its client (or lose it) until those tickets are moved (milestone M3, security review).
    if next_client != current.client_id {
        let used_elsewhere: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM tickets WHERE project_id = $1 AND client_id IS DISTINCT FROM $2)",
        )
        .bind(current.id)
        .bind(next_client)
        .fetch_one(&mut *tx)
        .await?;
        if used_elsewhere {
            return Err(AppError::Conflict(
                "Tickets of another client use this project, so its client cannot change while they do.".to_owned(),
            ));
        }
    }
    if !changes.is_empty() {
        sqlx::query(
            "UPDATE projects SET name = $2, description = $3, client_id = $4, lead_id = $5, is_archived = $6, updated_at = $7 \
             WHERE id = $1",
        )
        .bind(current.id)
        .bind(&next_name)
        .bind(&next_description)
        .bind(next_client)
        .bind(next_lead)
        .bind(next_archived)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        activity::record(
            &mut tx,
            Entry {
                actor_id: Some(actor.user_id),
                via: actor.via,
                client_label: actor.client_label.as_deref(),
                entity_type: "project",
                entity_id: Some(current.id),
                action: "project.updated",
                data: changes.into_data(),
            },
            now,
        )
        .await?;
    }
    let project = find(&mut tx, &key)
        .await?
        .ok_or_else(|| AppError::Internal("an updated project is missing".to_owned()))?;
    tx.commit().await?;
    Ok(project)
}

/// A project as the client portal lists it: the key a ticket names and the name a person reads (`GET /portal/projects`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::FromRow)]
#[ts(export)]
pub struct PortalProjectDto {
    pub key: String,
    pub name: String,
}

/// A page of [`PortalProjectDto`]: the active projects of the caller's client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PortalProjectList {
    pub items: Vec<PortalProjectDto>,
    pub total: i64,
}

/// The active projects of the client of the caller, by name (M3-B, `GET /portal/projects`). Only client users have a portal:
/// staff get `forbidden`. An archived project takes no new ticket, so it is left out, and so are the projects of other clients
/// and the internal ones.
pub async fn portal_list(
    db: &PgPool,
    actor: &Actor,
    page: Page,
) -> Result<PortalProjectList, AppError> {
    if actor.kind != UserKind::Client {
        return Err(AppError::Forbidden);
    }
    let client = actor.client_id.ok_or(AppError::Forbidden)?;
    let total: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM projects WHERE client_id = $1 AND NOT is_archived",
    )
    .bind(client)
    .fetch_one(db)
    .await?;
    let items = sqlx::query_as::<_, PortalProjectDto>(
        "SELECT key, name FROM projects WHERE client_id = $1 AND NOT is_archived \
         ORDER BY lower(name), key LIMIT $2 OFFSET $3",
    )
    .bind(client)
    .bind(page.limit)
    .bind(page.offset)
    .fetch_all(db)
    .await?;
    Ok(PortalProjectList { items, total })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_two_to_ten_uppercase_letters_or_digits_from_a_letter() {
        assert_eq!(normalise_key(" web ").expect("valid"), "WEB");
        assert_eq!(normalise_key("INT2").expect("valid"), "INT2");
        assert_eq!(normalise_key("ABCDEFGHIJ").expect("valid"), "ABCDEFGHIJ");
        for bad in ["A", "ABCDEFGHIJK", "1AB", "W-B", "WE B", "WÉB", ""] {
            assert!(normalise_key(bad).is_err(), "{bad:?} must be refused");
        }
    }

    #[test]
    fn a_path_key_that_breaks_the_rule_names_no_project() {
        assert_eq!(path_key("web").expect("valid"), "WEB");
        assert!(matches!(path_key("x"), Err(AppError::NotFound)));
        assert!(matches!(path_key("we-b"), Err(AppError::NotFound)));
    }
}
