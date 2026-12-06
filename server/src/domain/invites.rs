//! Invitation and reset links (milestone M1, rules: Invites). A link carries a `qdi_` token that rides in the URL
//! fragment, so no server ever receives it. Only the hash is stored. An invitation lasts 7 days, a reset 24 hours, and
//! issuing a new one cancels the earlier unused ones, so only the newest link works.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool};
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    auth::{
        passwords,
        tokens::{self, TokenKind},
    },
    domain::{
        activity::{self, Entry},
        auth::{self, LoginResponse},
        common::{InvitePurpose, SessionVia, Via},
        sessions, users, validation,
    },
    error::AppError,
};

/// Lifetime of an invitation (a first password) in days.
const INVITE_DAYS: i64 = 7;

/// Lifetime of a reset link in hours.
const RESET_HOURS: i64 = 24;

/// A link that was just issued. Its URL is shown once and never stored.
#[derive(Debug, Clone, PartialEq)]
pub struct Issued {
    pub purpose: InvitePurpose,
    pub expires_at: DateTime<Utc>,
    pub url: String,
}

/// Issues the link that lets `user_id` set a password. A user without a password gets an invitation, any other user a
/// reset. The earlier unused links of the user are removed first. `web_url` has no trailing slash (see `Config`).
///
/// Call it inside a transaction. The account row is locked first, so two issues for one account run one after the other:
/// the second one sees the link of the first and removes it, and only the newest link works.
pub async fn issue(
    conn: &mut PgConnection,
    user_id: Uuid,
    created_by: Option<Uuid>,
    web_url: &str,
    now: DateTime<Utc>,
) -> Result<Issued, AppError> {
    users::lock_row(&mut *conn, user_id).await?;
    // A link is issued only for an account that can sign in: an active user whose client, if any, is active too.
    let (has_password, can_sign_in): (bool, bool) = sqlx::query_as(
        "SELECT u.password_hash IS NOT NULL, u.is_active AND c.is_active IS NOT FALSE \
         FROM users u LEFT JOIN clients c ON c.id = u.client_id WHERE u.id = $1",
    )
    .bind(user_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(AppError::NotFound)?;
    if !can_sign_in {
        return Err(AppError::Conflict(
            "This account cannot sign in, so no link can be issued.".to_owned(),
        ));
    }

    let purpose = users::purpose_for(has_password);
    let lifetime = match purpose {
        InvitePurpose::Invite => Duration::days(INVITE_DAYS),
        InvitePurpose::Reset => Duration::hours(RESET_HOURS),
    };
    let expires_at = now + lifetime;
    let token = tokens::generate(TokenKind::Invite);

    sqlx::query("DELETE FROM invites WHERE user_id = $1 AND used_at IS NULL")
        .bind(user_id)
        .execute(&mut *conn)
        .await?;
    sqlx::query(
        "INSERT INTO invites (id, user_id, token_hash, purpose, expires_at, used_at, created_by, created_at) \
         VALUES ($1, $2, $3, $4, $5, NULL, $6, $7)",
    )
    .bind(Uuid::now_v7())
    .bind(user_id)
    .bind(tokens::hash(&token))
    .bind(purpose)
    .bind(expires_at)
    .bind(created_by)
    .bind(now)
    .execute(&mut *conn)
    .await?;

    Ok(Issued {
        purpose,
        expires_at,
        url: format!("{web_url}/invite/#token={token}"),
    })
}

/// What the invitation page shows before the person sets a password.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct InviteInfo {
    pub email: String,
    pub name: String,
    pub purpose: InvitePurpose,
    /// The client of a client user; `None` for staff.
    pub client_name: Option<String>,
}

/// Body of `POST /auth/invites/lookup`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct LookupInvite {
    pub token: String,
}

/// Body of `POST /auth/invites/accept`. `client` says how the session is opened and defaults to `web`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct AcceptInvite {
    pub token: String,
    pub password: String,
    #[ts(optional = nullable)]
    pub client: Option<SessionVia>,
}

#[derive(sqlx::FromRow)]
struct InviteRow {
    invite_id: Uuid,
    user_id: Uuid,
    purpose: InvitePurpose,
    expires_at: DateTime<Utc>,
    used_at: Option<DateTime<Utc>>,
    email: String,
    name: String,
    user_active: bool,
    client_active: Option<bool>,
    client_name: Option<String>,
}

impl InviteRow {
    /// Unused, not expired, and the account can still sign in.
    fn is_live(&self, now: DateTime<Utc>) -> bool {
        self.used_at.is_none()
            && self.expires_at > now
            && self.user_active
            && self.client_active != Some(false)
    }
}

/// The live invitation of `token`. Anything else (malformed, unknown, used, expired, superseded, or for an account that
/// cannot sign in) is `not_found`, so the answer does not tell the holder which of them it was.
async fn find_live(
    conn: &mut PgConnection,
    token: &str,
    now: DateTime<Utc>,
) -> Result<InviteRow, AppError> {
    if tokens::kind_of(token) != Some(TokenKind::Invite) {
        return Err(AppError::NotFound);
    }
    let row = sqlx::query_as::<_, InviteRow>(
        "SELECT i.id AS invite_id, i.user_id, i.purpose, i.expires_at, i.used_at, \
                u.email::text AS email, u.name, u.is_active AS user_active, \
                c.is_active AS client_active, c.name AS client_name \
         FROM invites i \
         JOIN users u ON u.id = i.user_id \
         LEFT JOIN clients c ON c.id = u.client_id \
         WHERE i.token_hash = $1",
    )
    .bind(tokens::hash(token))
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(AppError::NotFound)?;
    if !row.is_live(now) {
        return Err(AppError::NotFound);
    }
    Ok(row)
}

/// Describes the invitation of `token` for the page that asks for a password.
pub async fn lookup(db: &PgPool, token: &str, now: DateTime<Utc>) -> Result<InviteInfo, AppError> {
    let mut conn = db.acquire().await?;
    let row = find_live(&mut conn, token, now).await?;
    Ok(InviteInfo {
        email: row.email,
        name: row.name,
        purpose: row.purpose,
        client_name: row.client_name,
    })
}

/// Accepts the invitation of `input.token`: sets the password, uses the link up, ends every session and personal token
/// the account still has, and signs the person in. A link is the answer to a forgotten or compromised password, so
/// nothing the old password issued may stay valid. A password that is too short or equal to the e-mail address is
/// refused before the link is used, so the person can correct it with the same link.
pub async fn accept(
    db: &PgPool,
    input: AcceptInvite,
    user_agent: Option<&str>,
    now: DateTime<Utc>,
) -> Result<LoginResponse, AppError> {
    let invite = {
        let mut conn = db.acquire().await?;
        find_live(&mut conn, &input.token, now).await?
    };
    validation::new_password("password", &input.password, &invite.email)?;
    let hash = passwords::hash_blocking(input.password).await?;
    let via = input.client.unwrap_or(SessionVia::Web);

    let mut tx = db.begin().await?;
    // The account row comes before the link, the order `issue` uses too. The other order could deadlock: an accept that
    // holds the link would wait for the account, while a re-issue that holds the account would wait for the link.
    users::lock_row(&mut tx, invite.user_id).await?;
    // The conditional update makes two accepts of one link race safely: only one of them claims the link.
    let claimed: Option<Uuid> = sqlx::query_scalar(
        "UPDATE invites SET used_at = $2 \
         WHERE id = $1 AND used_at IS NULL AND expires_at > $2 \
         RETURNING id",
    )
    .bind(invite.invite_id)
    .bind(now)
    .fetch_optional(&mut *tx)
    .await?;
    if claimed.is_none() {
        return Err(AppError::NotFound);
    }

    users::set_password_hash(&mut tx, invite.user_id, &hash, now).await?;
    users::touch_last_login(&mut tx, invite.user_id, now).await?;
    auth::revoke_user_credentials(&mut tx, invite.user_id, now).await?;
    let token = sessions::open(&mut tx, invite.user_id, via, user_agent, now).await?;
    for action in ["auth.password_changed", "auth.login"] {
        activity::record(
            &mut tx,
            Entry {
                actor_id: Some(invite.user_id),
                via: Via::from(via),
                client_label: None,
                entity_type: "user",
                entity_id: Some(invite.user_id),
                action,
                data: serde_json::json!({}),
            },
            now,
        )
        .await?;
    }
    let user = users::find_dto(&mut tx, invite.user_id)
        .await?
        .ok_or_else(|| {
            AppError::Internal("an invited user vanished during acceptance".to_owned())
        })?;
    tx.commit().await?;
    Ok(LoginResponse { token, user })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_is_live_only_until_it_is_used_or_expires() {
        let now = DateTime::<Utc>::from_timestamp(1_800_000_000, 0).expect("a valid instant");
        let mut row = InviteRow {
            invite_id: Uuid::nil(),
            user_id: Uuid::nil(),
            purpose: InvitePurpose::Invite,
            expires_at: now + Duration::minutes(1),
            used_at: None,
            email: "ana@acme.test".to_owned(),
            name: "Ana".to_owned(),
            user_active: true,
            client_active: Some(true),
            client_name: Some("Acme".to_owned()),
        };

        assert!(row.is_live(now));
        row.expires_at = now;
        assert!(!row.is_live(now), "expiry is exclusive");
        row.expires_at = now + Duration::minutes(1);
        row.used_at = Some(now);
        assert!(!row.is_live(now));
        row.used_at = None;
        row.client_active = Some(false);
        assert!(!row.is_live(now));
    }
}
