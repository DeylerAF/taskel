//! Client organisations (SPEC section 1; milestone M1: data model and permission table). Staff read the clients of
//! their scope, and whoever manages the clients changes them. A client user never lists clients: its own client arrives in `/auth/me`. Every change writes its activity
//! row in the same transaction. The HTTP handlers in `http::clients` are thin adapters over these functions.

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
        activity::{self, Entry},
        auth,
        common::{Page, search_pattern},
        validation,
    },
    error::{AppError, unique_violation},
};

/// A client organisation as the API shows it. `user_count` counts every user of the client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ClientDto {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    pub is_active: bool,
    pub ai_enabled: bool,
    pub user_count: i64,
    pub created_at: DateTime<Utc>,
}

/// Body of `POST /clients`. A missing or blank `slug` is derived from the name. Unknown fields are refused.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct CreateClient {
    pub name: String,
    #[ts(optional = nullable)]
    pub slug: Option<String>,
}

/// Body of `PATCH /clients/{id}`. Every field is optional, and the slug never changes. Unknown fields are refused.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct UpdateClient {
    #[ts(optional = nullable)]
    pub name: Option<String>,
    #[ts(optional = nullable)]
    pub is_active: Option<bool>,
    #[ts(optional = nullable)]
    pub ai_enabled: Option<bool>,
}

/// A page of [`ClientDto`]. Exported to `app/src/types/api` by `scripts/gen-types.sh`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ClientList {
    pub items: Vec<ClientDto>,
    pub total: i64,
}

/// Filters of `GET /clients`. They combine with AND.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClientFilter {
    /// Free text, matched against the name and the slug without regard to case.
    pub q: Option<String>,
    pub active: Option<bool>,
}

#[derive(sqlx::FromRow)]
struct ClientRow {
    id: Uuid,
    name: String,
    slug: String,
    is_active: bool,
    ai_enabled: bool,
    user_count: i64,
    created_at: DateTime<Utc>,
}

impl From<ClientRow> for ClientDto {
    fn from(row: ClientRow) -> Self {
        Self {
            id: row.id,
            name: row.name,
            slug: row.slug,
            is_active: row.is_active,
            ai_enabled: row.ai_enabled,
            user_count: row.user_count,
            created_at: row.created_at,
        }
    }
}

/// Reads one client. `None` when it does not exist.
pub async fn find(conn: &mut PgConnection, id: Uuid) -> Result<Option<ClientDto>, AppError> {
    let row = sqlx::query_as::<_, ClientRow>(
        "SELECT c.id, c.name, c.slug::text AS slug, c.is_active, c.ai_enabled, c.created_at, \
                (SELECT count(*) FROM users u WHERE u.client_id = c.id) AS user_count \
         FROM clients c WHERE c.id = $1",
    )
    .bind(id)
    .fetch_optional(conn)
    .await?;
    Ok(row.map(ClientDto::from))
}

/// Inserts a client with the given name and slug (already checked by the caller) and returns its id. A slug that is
/// taken is a `conflict`. This writes no activity row: the caller records `client.created`.
pub async fn insert(
    conn: &mut PgConnection,
    name: &str,
    slug: &str,
    ai_enabled: bool,
    now: DateTime<Utc>,
) -> Result<Uuid, AppError> {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO clients (id, name, slug, is_active, ai_enabled, created_at, updated_at) \
         VALUES ($1, $2, $3, true, $4, $5, $5)",
    )
    .bind(id)
    .bind(name)
    .bind(slug)
    .bind(ai_enabled)
    .bind(now)
    .execute(conn)
    .await
    .map_err(|err| unique_violation(err, "A client with this slug already exists."))?;
    Ok(id)
}

/// The caller must see the client: a client user its own, a person of the team the ones of its scope, by themselves or through a
/// project. Another client is `not_found`, so its existence does not leak.
pub async fn ensure_visible(
    conn: &mut PgConnection,
    actor: &Actor,
    client_id: Uuid,
) -> Result<(), AppError> {
    let sql = format!("SELECT {}", access::sees_client(actor, "$1::uuid"));
    let visible: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .bind(client_id)
        .fetch_one(conn)
        .await?;
    if visible {
        Ok(())
    } else {
        Err(AppError::NotFound)
    }
}

/// The caller must have the whole client in its scope, as the changes of a client and of its accounts need. A client that the
/// caller may not know is `not_found`; one it knows only through a project is `forbidden`.
pub async fn ensure_whole(
    conn: &mut PgConnection,
    actor: &Actor,
    client_id: Uuid,
) -> Result<(), AppError> {
    ensure_visible(&mut *conn, actor, client_id).await?;
    if access::actor_sees(conn, actor, Some(client_id), None).await? {
        Ok(())
    } else {
        Err(AppError::Forbidden)
    }
}

/// Lists the clients of the caller's scope, ordered by name. Staff only: a client user gets `forbidden`.
pub async fn list(
    db: &PgPool,
    actor: &Actor,
    filter: ClientFilter,
    page: Page,
) -> Result<ClientList, AppError> {
    actor.require_staff()?;
    let search = search_pattern(filter.q.as_deref())?;
    let sees = access::sees_client(actor, "c.id");
    let total: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT count(*) FROM clients c \
         WHERE ($1::text IS NULL OR c.name ILIKE $1 OR c.slug::text ILIKE $1) \
           AND ($2::bool IS NULL OR c.is_active = $2) AND {sees}"
    )))
    .bind(search.as_deref())
    .bind(filter.active)
    .fetch_one(db)
    .await?;
    let rows = sqlx::query_as::<_, ClientRow>(sqlx::AssertSqlSafe(format!(
        "SELECT c.id, c.name, c.slug::text AS slug, c.is_active, c.ai_enabled, c.created_at, \
                (SELECT count(*) FROM users u WHERE u.client_id = c.id) AS user_count \
         FROM clients c \
         WHERE ($1::text IS NULL OR c.name ILIKE $1 OR c.slug::text ILIKE $1) \
           AND ($2::bool IS NULL OR c.is_active = $2) AND {sees} \
         ORDER BY c.name, c.id \
         LIMIT $3 OFFSET $4"
    )))
    .bind(search.as_deref())
    .bind(filter.active)
    .bind(page.limit)
    .bind(page.offset)
    .fetch_all(db)
    .await?;
    Ok(ClientList {
        items: rows.into_iter().map(ClientDto::from).collect(),
        total,
    })
}

/// Reads one client. Staff read the clients of their scope. A client user reads its own client through `/auth/me`, so for its own
/// client it gets `forbidden`; another client is `not_found`.
pub async fn read(db: &PgPool, actor: &Actor, id: Uuid) -> Result<ClientDto, AppError> {
    let mut conn = db.acquire().await?;
    let client = find(&mut conn, id).await?.ok_or(AppError::NotFound)?;
    ensure_visible(&mut conn, actor, id).await?;
    actor.require_staff()?;
    Ok(client)
}

/// Creates a client. Whoever manages the clients and sees the whole company: a new client is in no other scope. The slug is the one given, or else it is derived from the name.
pub async fn create(
    db: &PgPool,
    actor: &Actor,
    input: CreateClient,
    now: DateTime<Utc>,
) -> Result<ClientDto, AppError> {
    actor.require(Permission::ClientsManage)?;
    if !actor.scope_all {
        return Err(AppError::Forbidden);
    }
    let name = validation::name(&input.name)?;
    let slug = match input.slug.as_deref().map(str::trim) {
        Some(given) if !given.is_empty() => validation::slug(given)?,
        _ => validation::slug_from_name(&name)?,
    };

    let mut tx = db.begin().await?;
    let id = insert(&mut tx, &name, &slug, false, now).await?;
    activity::record(
        &mut tx,
        Entry {
            actor_id: Some(actor.user_id),
            via: actor.via,
            client_label: actor.client_label.as_deref(),
            entity_type: "client",
            entity_id: Some(id),
            action: "client.created",
            data: json!({ "slug": slug }),
        },
        now,
    )
    .await?;
    let client = find(&mut tx, id).await?.ok_or_else(|| {
        AppError::Internal("a client created in this transaction is missing".to_owned())
    })?;
    tx.commit().await?;
    Ok(client)
}

/// Edits a client: its name, whether it is active and whether its ticket text may go to an AI model. Whoever manages the clients.
/// Deactivating a client revokes the sessions and personal tokens of its users in the same transaction. Only the fields
/// that really change are written, and only then is `client.updated` recorded.
pub async fn update(
    db: &PgPool,
    actor: &Actor,
    id: Uuid,
    input: UpdateClient,
    now: DateTime<Utc>,
) -> Result<ClientDto, AppError> {
    let mut tx = db.begin().await?;
    let current = find(&mut tx, id).await?.ok_or(AppError::NotFound)?;
    ensure_visible(&mut tx, actor, id).await?;
    actor.require(Permission::ClientsManage)?;
    ensure_whole(&mut tx, actor, id).await?;

    let name = input.name.as_deref().map(validation::name).transpose()?;
    let next_name = name.unwrap_or_else(|| current.name.clone());
    let next_active = input.is_active.unwrap_or(current.is_active);
    let next_ai = input.ai_enabled.unwrap_or(current.ai_enabled);

    let mut changed = Vec::new();
    if next_name != current.name {
        changed.push("name");
    }
    if next_active != current.is_active {
        changed.push("is_active");
    }
    if next_ai != current.ai_enabled {
        changed.push("ai_enabled");
    }
    if !changed.is_empty() {
        sqlx::query(
            "UPDATE clients SET name = $2, is_active = $3, ai_enabled = $4, updated_at = $5 WHERE id = $1",
        )
        .bind(id)
        .bind(&next_name)
        .bind(next_active)
        .bind(next_ai)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        if current.is_active && !next_active {
            auth::revoke_client_credentials(&mut tx, id, now).await?;
        }
        activity::record(
            &mut tx,
            Entry {
                actor_id: Some(actor.user_id),
                via: actor.via,
                client_label: actor.client_label.as_deref(),
                entity_type: "client",
                entity_id: Some(id),
                action: "client.updated",
                data: json!({ "fields": changed }),
            },
            now,
        )
        .await?;
    }
    let client = find(&mut tx, id)
        .await?
        .ok_or_else(|| AppError::Internal("an updated client is missing".to_owned()))?;
    tx.commit().await?;
    Ok(client)
}
