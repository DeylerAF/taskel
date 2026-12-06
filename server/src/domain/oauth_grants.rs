//! The connected applications of a person (milestone M5-B, `docs/milestones/M5-oauth.md`): the grants that the person approved, the
//! list that Settings shows, the disconnect, and the revocation that a deactivation, a password reset or the token endpoint makes.
//! A grant is revoked by setting its `revoked_at`, and every token of it is retired in the same change, so no token of a revoked grant
//! works again. The rules of a token (its checks, rotation and reuse) are in `domain::oauth_tokens`.

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{PgConnection, PgPool};
use ts_rs::TS;
use uuid::Uuid;

use crate::{actor::Actor, domain::common::Page, error::AppError};

/// The condition of a live grant, written on the grant's alias `g` with the instant as `$2` (milestone M7-0S, item 2). A grant is live
/// while it is not revoked and not past its end, and either one of its tokens still works or its authorization code still waits for
/// the exchange. Any other grant is dead: it does not count toward the limit of connected applications, and an approval of the same
/// client by the same person removes it.
pub const LIVE_GRANT: &str = "g.revoked_at IS NULL AND g.expires_at > $2 AND ( \
     EXISTS (SELECT 1 FROM oauth_tokens t WHERE t.grant_id = g.id AND t.retired_at IS NULL AND t.expires_at > $2) \
     OR EXISTS (SELECT 1 FROM oauth_codes c WHERE c.grant_id = g.id AND c.used_at IS NULL AND c.expires_at > $2))";

/// A connected application as the settings page shows it. The name is what the application said of itself: the page marks it as
/// not verified, and the host is the fact to go by.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct OAuthGrantDto {
    pub id: Uuid,
    /// The host of the client's address: the first fact of the application.
    pub client_host: String,
    /// The name the application gave itself. It is not verified.
    pub client_name: Option<String>,
    /// The scopes the person approved: `mcp`, and `offline_access` when it was asked for.
    pub scopes: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub last_used_at: Option<DateTime<Utc>>,
    /// When the grant ends: 90 days after its consent at the latest.
    pub expires_at: DateTime<Utc>,
    /// Whether a token of the grant still works. `false` means the application must be approved again: its refresh token and its
    /// access token have ended, so the server refuses it (milestone M5, review finding 8). Such a grant does not count toward the
    /// limit of connected applications; approving the application again removes it (milestone M7-0S, item 2).
    pub connected: bool,
}

/// A page of [`OAuthGrantDto`]: the live grants of the caller, newest first, with the total they make.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct OAuthGrantList {
    pub items: Vec<OAuthGrantDto>,
    pub total: i64,
}

#[derive(sqlx::FromRow)]
struct GrantRow {
    id: Uuid,
    client_host: String,
    client_name: Option<String>,
    scopes: Vec<String>,
    created_at: DateTime<Utc>,
    last_used_at: Option<DateTime<Utc>>,
    expires_at: DateTime<Utc>,
    connected: bool,
}

impl From<GrantRow> for OAuthGrantDto {
    fn from(row: GrantRow) -> Self {
        Self {
            id: row.id,
            client_host: row.client_host,
            client_name: row.client_name,
            scopes: row.scopes,
            created_at: row.created_at,
            last_used_at: row.last_used_at,
            expires_at: row.expires_at,
            connected: row.connected,
        }
    }
}

/// The caller's grants that are not revoked and not past their end, dead ones included (`connected` tells them apart). Staff in a
/// session only.
pub async fn list(
    db: &PgPool,
    actor: &Actor,
    page: Page,
    now: DateTime<Utc>,
) -> Result<OAuthGrantList, AppError> {
    actor.require_session()?;
    actor.require_staff()?;
    let total: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM oauth_grants WHERE user_id = $1 AND revoked_at IS NULL AND expires_at > $2",
    )
    .bind(actor.user_id)
    .bind(now)
    .fetch_one(db)
    .await?;
    // A grant is connected while one of its tokens still works: an access token of an hour, or a refresh token. Retired tokens do not
    // count, because the server refuses them.
    let rows = sqlx::query_as::<_, GrantRow>(
        "SELECT g.id, g.client_host, g.client_name, g.scopes, g.created_at, g.last_used_at, g.expires_at, \
                EXISTS (SELECT 1 FROM oauth_tokens t \
                        WHERE t.grant_id = g.id AND t.retired_at IS NULL AND t.expires_at > $2) AS connected \
         FROM oauth_grants g \
         WHERE g.user_id = $1 AND g.revoked_at IS NULL AND g.expires_at > $2 \
         ORDER BY g.created_at DESC, g.id DESC \
         LIMIT $3 OFFSET $4",
    )
    .bind(actor.user_id)
    .bind(now)
    .bind(page.limit)
    .bind(page.offset)
    .fetch_all(db)
    .await?;
    Ok(OAuthGrantList {
        items: rows.into_iter().map(OAuthGrantDto::from).collect(),
        total,
    })
}

/// Disconnects one of the caller's applications: its grant is revoked and its tokens stop working at once. A grant that belongs to
/// another person is `not_found`, as is an unknown id. Staff in a session only.
pub async fn disconnect(
    db: &PgPool,
    actor: &Actor,
    grant_id: Uuid,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    actor.require_session()?;
    actor.require_staff()?;
    let mut tx = db.begin().await?;
    let revoked_at: Option<Option<DateTime<Utc>>> = sqlx::query_scalar(
        "SELECT revoked_at FROM oauth_grants WHERE id = $1 AND user_id = $2 FOR UPDATE",
    )
    .bind(grant_id)
    .bind(actor.user_id)
    .fetch_optional(&mut *tx)
    .await?;
    match revoked_at {
        None => return Err(AppError::NotFound),
        Some(Some(_)) => {}
        Some(None) => revoke_grant(&mut tx, grant_id, now).await?,
    }
    tx.commit().await?;
    Ok(())
}

/// Revokes one grant and retires its tokens, on `conn`. A grant that is revoked already keeps the time of its first revocation.
pub async fn revoke_grant(
    conn: &mut PgConnection,
    grant_id: Uuid,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    sqlx::query("UPDATE oauth_grants SET revoked_at = COALESCE(revoked_at, $2) WHERE id = $1")
        .bind(grant_id)
        .bind(now)
        .execute(&mut *conn)
        .await?;
    sqlx::query(
        "UPDATE oauth_tokens SET retired_at = $2 WHERE grant_id = $1 AND retired_at IS NULL",
    )
    .bind(grant_id)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Revokes every grant of `user_id`, on `conn`: the grants of a deactivated person, and of a person whose password was reset. It is
/// called in the transaction of that change, so the grants stop with it (milestone M5, revocation).
pub async fn revoke_for_user(
    conn: &mut PgConnection,
    user_id: Uuid,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    sqlx::query(
        "UPDATE oauth_tokens SET retired_at = $2 \
         WHERE retired_at IS NULL AND grant_id IN (SELECT id FROM oauth_grants WHERE user_id = $1)",
    )
    .bind(user_id)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    sqlx::query("UPDATE oauth_grants SET revoked_at = COALESCE(revoked_at, $2) WHERE user_id = $1")
        .bind(user_id)
        .bind(now)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Revokes every grant of the users of `client_id`, on `conn`: called when the client is deactivated, in the same transaction.
pub async fn revoke_for_client(
    conn: &mut PgConnection,
    client_id: Uuid,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    sqlx::query(
        "UPDATE oauth_tokens SET retired_at = $2 \
         WHERE retired_at IS NULL AND grant_id IN ( \
             SELECT g.id FROM oauth_grants g JOIN users u ON u.id = g.user_id WHERE u.client_id = $1)",
    )
    .bind(client_id)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "UPDATE oauth_grants SET revoked_at = COALESCE(revoked_at, $2) \
         WHERE user_id IN (SELECT id FROM users WHERE client_id = $1)",
    )
    .bind(client_id)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    Ok(())
}
