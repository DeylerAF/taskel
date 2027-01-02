//! Profiles (docs/permissions.md): named sets of permissions that the people of the team hold. Five come with Taskel and never
//! change; whoever manages the team makes others. Nobody writes into a profile a permission they do not have, nor changes the
//! profile they hold themselves. Every change needs a session and writes its activity row in the same transaction.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    actor::Actor,
    domain::{
        access::{Permission, normalised},
        activity::{self, Changes, Entry},
        validation,
    },
    error::{AppError, unique_violation},
};

/// A profile as the API shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::FromRow)]
#[ts(export)]
pub struct ProfileDto {
    pub id: Uuid,
    /// `admin`, `support`, `developer`, `reader` or `member` for the ones that come with Taskel, which the app names in its language.
    pub builtin: Option<String>,
    pub name: String,
    pub permissions: Vec<Permission>,
    /// The people who hold it, agents left out.
    pub people: i64,
}

/// Every profile: the ones that come with Taskel first, then the others by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ProfileList {
    pub items: Vec<ProfileDto>,
    pub total: i64,
}

/// Body of `POST /profiles`. Unknown fields are refused.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct CreateProfile {
    pub name: String,
    pub permissions: Vec<Permission>,
}

/// Body of `PATCH /profiles/{id}`. An absent field is kept. Unknown fields are refused.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct UpdateProfile {
    #[ts(optional = nullable)]
    pub name: Option<String>,
    #[ts(optional = nullable)]
    pub permissions: Option<Vec<Permission>>,
}

const TAKEN_MESSAGE: &str = "A profile with this name already exists.";

/// Most profiles the team may make. The list is answered whole.
const MAX_PROFILES: i64 = 100;

const SELECT: &str = "SELECT p.id, p.builtin, p.name::text AS name, p.permissions, \
     (SELECT count(*) FROM users u WHERE u.profile_id = p.id AND u.agent_autonomy IS NULL) AS people FROM profiles p";

async fn find(conn: &mut PgConnection, id: Uuid) -> Result<ProfileDto, AppError> {
    sqlx::query_as::<_, ProfileDto>(sqlx::AssertSqlSafe(format!("{SELECT} WHERE p.id = $1")))
        .bind(id)
        .fetch_optional(conn)
        .await?
        .ok_or(AppError::NotFound)
}

/// Every profile. Whoever manages the team reads them.
pub async fn list(db: &PgPool, actor: &Actor) -> Result<ProfileList, AppError> {
    actor.require(Permission::TeamManage)?;
    let items = sqlx::query_as::<_, ProfileDto>(sqlx::AssertSqlSafe(format!(
        "{SELECT} ORDER BY p.builtin IS NULL, CASE WHEN p.builtin IS NULL THEN NULL ELSE p.id END, p.name"
    )))
    .fetch_all(db)
    .await?;
    let total = i64::try_from(items.len()).unwrap_or(i64::MAX);
    Ok(ProfileList { items, total })
}

/// Makes a profile.
pub async fn create(
    db: &PgPool,
    actor: &Actor,
    input: CreateProfile,
    now: DateTime<Utc>,
) -> Result<ProfileDto, AppError> {
    actor.require_in_session(Permission::TeamManage)?;
    let name = validation::name(&input.name)?;
    let permissions = normalised(&input.permissions);
    actor.require_all(&permissions)?;
    let mut tx = db.begin().await?;
    let made: i64 = sqlx::query_scalar("SELECT count(*) FROM profiles WHERE builtin IS NULL")
        .fetch_one(&mut *tx)
        .await?;
    if made >= MAX_PROFILES {
        return Err(AppError::Conflict(format!(
            "There are already {MAX_PROFILES} profiles. Delete one that nobody uses first."
        )));
    }
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO profiles (id, name, permissions, created_at, updated_at) VALUES ($1, $2, $3, $4, $4)",
    )
    .bind(id)
    .bind(&name)
    .bind(&permissions)
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(|err| unique_violation(err, TAKEN_MESSAGE))?;
    let data = json!({ "name": name, "permissions": permissions });
    record(&mut tx, actor, id, "profile.created", data, now).await?;
    let profile = find(&mut tx, id).await?;
    tx.commit().await?;
    Ok(profile)
}

/// The profile of `id`, locked, that `actor` may change: one the team made, with nothing the actor does not have, and not the one the
/// actor holds.
async fn lock_changeable(
    conn: &mut PgConnection,
    actor: &Actor,
    id: Uuid,
) -> Result<(String, Vec<Permission>), AppError> {
    let (builtin, name, permissions): (Option<String>, String, Vec<Permission>) = sqlx::query_as(
        "SELECT builtin, name::text, permissions FROM profiles WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(AppError::NotFound)?;
    if builtin.is_some() {
        return Err(AppError::Conflict(
            "This profile comes with Taskel and does not change. Make a copy of it.".to_owned(),
        ));
    }
    actor.require_all(&permissions)?;
    let own: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users WHERE id = $1 AND profile_id = $2)")
            .bind(actor.user_id)
            .bind(id)
            .fetch_one(conn)
            .await?;
    if own {
        return Err(AppError::Conflict(
            "You have this profile, so somebody else has to change it.".to_owned(),
        ));
    }
    Ok((name, permissions))
}

/// Changes a profile. It counts at once for everybody who holds it.
pub async fn update(
    db: &PgPool,
    actor: &Actor,
    id: Uuid,
    input: UpdateProfile,
    now: DateTime<Utc>,
) -> Result<ProfileDto, AppError> {
    actor.require_in_session(Permission::TeamManage)?;
    let name = input.name.as_deref().map(validation::name).transpose()?;
    let permissions = input.permissions.as_deref().map(normalised);
    let mut tx = db.begin().await?;
    let (current_name, current_permissions) = lock_changeable(&mut tx, actor, id).await?;
    let next_name = name.unwrap_or_else(|| current_name.clone());
    let next_permissions = permissions.unwrap_or_else(|| current_permissions.clone());
    actor.require_all(&next_permissions)?;
    if next_permissions.iter().any(|one| one.needs_whole_scope()) {
        let limited: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM users WHERE profile_id = $1 AND NOT scope_all)",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        if limited {
            return Err(AppError::Conflict(
                "Somebody with this profile sees only some clients or projects, and these permissions reach the whole company."
                    .to_owned(),
            ));
        }
    }
    let mut changes = Changes::default();
    if next_name != current_name {
        changes.record("name", json!(current_name), json!(next_name));
    }
    if next_permissions != current_permissions {
        changes.record(
            "permissions",
            json!(current_permissions),
            json!(next_permissions),
        );
    }
    if !changes.is_empty() {
        sqlx::query(
            "UPDATE profiles SET name = $2, permissions = $3, updated_at = $4 WHERE id = $1",
        )
        .bind(id)
        .bind(&next_name)
        .bind(&next_permissions)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|err| unique_violation(err, TAKEN_MESSAGE))?;
        let mut data = changes.into_data();
        data["name"] = json!(next_name);
        record(&mut tx, actor, id, "profile.updated", data, now).await?;
    }
    let profile = find(&mut tx, id).await?;
    tx.commit().await?;
    Ok(profile)
}

/// Deletes a profile that nobody holds.
pub async fn delete(
    db: &PgPool,
    actor: &Actor,
    id: Uuid,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    actor.require_in_session(Permission::TeamManage)?;
    let mut tx = db.begin().await?;
    let (name, _) = lock_changeable(&mut tx, actor, id).await?;
    let held: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users WHERE profile_id = $1)")
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
    if held {
        return Err(AppError::Conflict(
            "Somebody has this profile. Give them another one first.".to_owned(),
        ));
    }
    sqlx::query("DELETE FROM profiles WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let data = json!({ "name": name });
    record(&mut tx, actor, id, "profile.deleted", data, now).await?;
    tx.commit().await?;
    Ok(())
}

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
            entity_type: "profile",
            entity_id: Some(id),
            action,
            data,
        },
        now,
    )
    .await
}
