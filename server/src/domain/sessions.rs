//! Web and desktop sessions (milestone M1, rules: Sessions). A session lasts 30 days from its last use. On use, once
//! more than an hour has passed since the last one, it is refreshed and pushed to 30 days from now, but never past 90
//! days after it was opened (the absolute cap). Logging out or changing the password revokes it.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool};
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    actor::{Actor, Credential},
    auth::tokens::{self, TokenKind},
    domain::{
        common::{Page, SessionVia, Via},
        users::AuthUser,
    },
    error::AppError,
};

/// Days a session lasts after its last use.
pub const SESSION_DAYS: i64 = 30;

/// Days after the opening of a session at most, however often it is used.
pub const ABSOLUTE_DAYS: i64 = 90;

/// Sessions are refreshed at most once per this span.
const SLIDE_AFTER: Duration = Duration::hours(1);

/// Longest user agent kept, in characters. A longer header is cut.
const USER_AGENT_MAX_CHARS: usize = 512;

/// The new state of a session after a sliding refresh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slide {
    pub last_seen_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

/// The refresh of a session used at `now`, or `None` when it was used less than an hour ago. The new expiry is 30 days
/// from `now`, capped at 90 days after `created_at`.
pub fn slide(
    created_at: DateTime<Utc>,
    last_seen_at: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Option<Slide> {
    if now - last_seen_at <= SLIDE_AFTER {
        return None;
    }
    let sliding = now + Duration::days(SESSION_DAYS);
    let cap = created_at + Duration::days(ABSOLUTE_DAYS);
    Some(Slide {
        last_seen_at: now,
        expires_at: sliding.min(cap),
    })
}

/// One session as the settings page shows it. `current` marks the session that made the request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SessionDto {
    pub id: Uuid,
    pub via: SessionVia,
    pub user_agent: Option<String>,
    pub created_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub current: bool,
}

/// A page of [`SessionDto`]. Exported to `app/src/types/api` by `scripts/gen-types.sh`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SessionList {
    pub items: Vec<SessionDto>,
    pub total: i64,
}

/// Opens a session for `user_id` and returns its token, which is shown to the client once. Only its hash is stored.
pub async fn open(
    conn: &mut PgConnection,
    user_id: Uuid,
    via: SessionVia,
    user_agent: Option<&str>,
    now: DateTime<Utc>,
) -> Result<String, AppError> {
    let token = tokens::generate(TokenKind::Session);
    let user_agent: Option<String> =
        user_agent.map(|agent| agent.chars().take(USER_AGENT_MAX_CHARS).collect());
    sqlx::query(
        "INSERT INTO sessions (id, user_id, token_hash, via, user_agent, created_at, last_seen_at, expires_at, revoked_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $6, $7, NULL)",
    )
    .bind(Uuid::now_v7())
    .bind(user_id)
    .bind(tokens::hash(&token))
    .bind(via)
    .bind(user_agent)
    .bind(now)
    .bind(now + Duration::days(SESSION_DAYS))
    .execute(conn)
    .await?;
    Ok(token)
}

/// Revokes every session of `user_id` that is still open.
pub async fn revoke_all_for_user(
    conn: &mut PgConnection,
    user_id: Uuid,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    sqlx::query("UPDATE sessions SET revoked_at = $2 WHERE user_id = $1 AND revoked_at IS NULL")
        .bind(user_id)
        .bind(now)
        .execute(conn)
        .await?;
    Ok(())
}

/// Revokes every open session of `user_id` except `keep`, the one that made the password change.
pub async fn revoke_others(
    conn: &mut PgConnection,
    user_id: Uuid,
    keep: Uuid,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    sqlx::query(
        "UPDATE sessions SET revoked_at = $3 WHERE user_id = $1 AND id <> $2 AND revoked_at IS NULL",
    )
    .bind(user_id)
    .bind(keep)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
struct SessionAuthRow {
    session_id: Uuid,
    via: SessionVia,
    created_at: DateTime<Utc>,
    last_seen_at: DateTime<Utc>,
    expires_at: DateTime<Utc>,
    revoked_at: Option<DateTime<Utc>>,
    #[sqlx(flatten)]
    user: AuthUser,
}

/// The actor of a session token, if the session is open and its account may act. An open session is refreshed in
/// place when it is due (see [`slide`]).
pub async fn authenticate(db: &PgPool, token: &str, now: DateTime<Utc>) -> Result<Actor, AppError> {
    let row = sqlx::query_as::<_, SessionAuthRow>(
        "SELECT s.id AS session_id, s.via, s.created_at, s.last_seen_at, s.expires_at, s.revoked_at, \
                u.id AS user_id, u.kind, u.role, u.client_id, u.locale, u.timezone, \
                u.is_active AS user_active, c.is_active AS client_active, u.scope_all, \
                (SELECT pr.permissions FROM profiles pr WHERE pr.id = u.profile_id) AS permissions \
         FROM sessions s \
         JOIN users u ON u.id = s.user_id \
         LEFT JOIN clients c ON c.id = u.client_id \
         WHERE s.token_hash = $1",
    )
    .bind(tokens::hash(token))
    .fetch_optional(db)
    .await?
    .ok_or(AppError::Unauthorized)?;

    if row.revoked_at.is_some() || row.expires_at <= now || !row.user.may_act() {
        return Err(AppError::Unauthorized);
    }
    if let Some(slide) = slide(row.created_at, row.last_seen_at, now) {
        sqlx::query("UPDATE sessions SET last_seen_at = $2, expires_at = $3 WHERE id = $1")
            .bind(row.session_id)
            .bind(slide.last_seen_at)
            .bind(slide.expires_at)
            .execute(db)
            .await?;
    }
    let session_id = row.session_id;
    row.user
        .into_actor(Via::from(row.via), Credential::Session(session_id))
}

/// The open sessions of the caller, most recently used first. Only a session may list sessions.
pub async fn list(
    db: &PgPool,
    actor: &Actor,
    page: Page,
    now: DateTime<Utc>,
) -> Result<SessionList, AppError> {
    let current = actor.require_session()?;
    let total: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM sessions WHERE user_id = $1 AND revoked_at IS NULL AND expires_at > $2",
    )
    .bind(actor.user_id)
    .bind(now)
    .fetch_one(db)
    .await?;
    let rows = sqlx::query_as::<_, SessionRow>(
        "SELECT id, via, user_agent, created_at, last_seen_at, expires_at FROM sessions \
         WHERE user_id = $1 AND revoked_at IS NULL AND expires_at > $2 \
         ORDER BY last_seen_at DESC, id DESC \
         LIMIT $3 OFFSET $4",
    )
    .bind(actor.user_id)
    .bind(now)
    .bind(page.limit)
    .bind(page.offset)
    .fetch_all(db)
    .await?;
    Ok(SessionList {
        items: rows
            .into_iter()
            .map(|row| SessionDto {
                current: row.id == current,
                id: row.id,
                via: row.via,
                user_agent: row.user_agent,
                created_at: row.created_at,
                last_seen_at: row.last_seen_at,
                expires_at: row.expires_at,
            })
            .collect(),
        total,
    })
}

#[derive(sqlx::FromRow)]
struct SessionRow {
    id: Uuid,
    via: SessionVia,
    user_agent: Option<String>,
    created_at: DateTime<Utc>,
    last_seen_at: DateTime<Utc>,
    expires_at: DateTime<Utc>,
}

/// Revokes one of the caller's sessions. A session of someone else, or an unknown id, is `not_found`. Revoking a
/// session that is already revoked succeeds, so the call can be repeated.
pub async fn revoke(
    db: &PgPool,
    actor: &Actor,
    id: Uuid,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    actor.require_session()?;
    let changed = sqlx::query(
        "UPDATE sessions SET revoked_at = $3 WHERE id = $1 AND user_id = $2 AND revoked_at IS NULL",
    )
    .bind(id)
    .bind(actor.user_id)
    .bind(now)
    .execute(db)
    .await?
    .rows_affected();
    if changed == 0 {
        let owned: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM sessions WHERE id = $1 AND user_id = $2)",
        )
        .bind(id)
        .bind(actor.user_id)
        .fetch_one(db)
        .await?;
        if !owned {
            return Err(AppError::NotFound);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instant(hours: i64) -> DateTime<Utc> {
        DateTime::<Utc>::from_timestamp(1_800_000_000, 0).expect("a valid instant")
            + Duration::hours(hours)
    }

    #[test]
    fn a_recently_used_session_is_not_refreshed() {
        let created = instant(0);

        assert_eq!(slide(created, instant(0), instant(1)), None);
        assert_eq!(slide(created, instant(0), instant(0)), None);
    }

    #[test]
    fn a_session_used_after_an_hour_is_pushed_thirty_days_out() {
        let created = instant(0);
        let now = instant(2);

        let slid = slide(created, instant(0), now).expect("the session is due");

        assert_eq!(slid.last_seen_at, now);
        assert_eq!(slid.expires_at, now + Duration::days(SESSION_DAYS));
    }

    #[test]
    fn the_absolute_cap_stops_the_sliding_at_ninety_days() {
        let created = instant(0);
        // Opened 89 days ago and last used a day ago: thirty days from now would be past the cap.
        let now = created + Duration::days(89);
        let last_seen = now - Duration::days(1);

        let slid = slide(created, last_seen, now).expect("the session is due");

        assert_eq!(slid.expires_at, created + Duration::days(ABSOLUTE_DAYS));
        assert!(slid.expires_at < now + Duration::days(SESSION_DAYS));
    }

    #[test]
    fn a_clock_behind_the_last_use_refreshes_nothing() {
        assert_eq!(slide(instant(0), instant(5), instant(4)), None);
    }
}
