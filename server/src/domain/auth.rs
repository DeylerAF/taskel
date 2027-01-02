//! Sign-in and the caller's own account (milestone M1, rules: Login, Passwords, Sessions, Credentials). The HTTP handlers
//! in `http::auth` are thin adapters over these functions. Sessions, personal tokens and invitations have their own
//! modules; this one dispatches a bearer token to them and revokes credentials when accounts are deactivated.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{PgConnection, PgPool};
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    actor::{Actor, Credential},
    auth::{
        limiter::LoginLimiter,
        passwords,
        tokens::{self, TokenKind},
    },
    domain::{
        access::Permission,
        activity::{self, Entry},
        api_tokens,
        clients::{self, ClientDto},
        common::{Locale, SessionVia, Via},
        oauth_grants, oauth_tokens, sessions,
        users::{self, UserDto},
        validation,
    },
    error::AppError,
};

/// Body of `POST /auth/login`. `client` is the app the person signs in from. Unknown fields are refused.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
    pub client: SessionVia,
}

/// Answer of a sign-in: the session token (shown once) and the account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct LoginResponse {
    pub token: String,
    pub user: UserDto,
}

/// Answer of `GET /auth/me`. `client` is the caller's own client, and `None` for staff.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct MeDto {
    pub user: UserDto,
    pub client: Option<ClientDto>,
    /// What the profile of a person of the team allows (docs/permissions.md). Empty for a client user.
    pub permissions: Vec<Permission>,
    /// False for a person of the team who sees only some clients or projects.
    pub scope_all: bool,
}

/// Body of `PATCH /auth/me`. Every field is optional. Unknown fields are refused.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct UpdateMe {
    #[ts(optional = nullable)]
    pub name: Option<String>,
    #[ts(optional = nullable)]
    pub locale: Option<Locale>,
    #[ts(optional = nullable)]
    pub timezone: Option<String>,
}

/// Body of `POST /auth/password`. Unknown fields are refused.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct ChangePassword {
    pub current_password: String,
    pub new_password: String,
}

/// Signs in with an e-mail address and a password.
///
/// Every failure gives the same `unauthorized` answer (unknown address, wrong password, no password yet, inactive account
/// or client). Each attempt is counted by the limiter when it starts, so an address with too many attempts in the window
/// is refused with `rate_limited` before its password is checked. A successful sign-in clears the count of its address.
pub async fn login(
    db: &PgPool,
    limiter: &LoginLimiter,
    input: LoginRequest,
    user_agent: Option<&str>,
    now: DateTime<Utc>,
) -> Result<LoginResponse, AppError> {
    let email = validation::email(&input.email)?;
    if input.password.is_empty() {
        return Err(AppError::field("password", "Enter your password."));
    }
    // The address is ASCII (validation::email), so lowercasing it folds case the way the citext column does.
    let key = email.to_ascii_lowercase();
    if let Err(retry_after_secs) = limiter.begin_attempt(&key, now) {
        return Err(AppError::RateLimited { retry_after_secs });
    }

    let user = {
        let mut conn = db.acquire().await?;
        users::find_row_by_email(&mut conn, &email).await?
    };
    let stored = user.as_ref().and_then(|row| row.password_hash.clone());
    let password_ok = passwords::check_blocking(stored, input.password).await?;

    match user {
        Some(row) if password_ok && row.can_sign_in() => {
            limiter.reset(&key);
            let mut tx = db.begin().await?;
            users::touch_last_login(&mut tx, row.id, now).await?;
            let token = sessions::open(&mut tx, row.id, input.client, user_agent, now).await?;
            activity::record(
                &mut tx,
                Entry {
                    actor_id: Some(row.id),
                    via: Via::from(input.client),
                    client_label: None,
                    entity_type: "user",
                    entity_id: Some(row.id),
                    action: "auth.login",
                    data: json!({}),
                },
                now,
            )
            .await?;
            let user = users::find_dto(&mut tx, row.id)
                .await?
                .ok_or_else(|| AppError::Internal("a signed-in user vanished".to_owned()))?;
            tx.commit().await?;
            Ok(LoginResponse { token, user })
        }
        other => {
            let entity_id = other.as_ref().map(|row| row.id);
            let mut conn = db.acquire().await?;
            activity::record(
                &mut conn,
                Entry {
                    actor_id: None,
                    via: Via::from(input.client),
                    client_label: None,
                    entity_type: "user",
                    entity_id,
                    action: "auth.login_failed",
                    data: json!({ "email": email }),
                },
                now,
            )
            .await?;
            Err(AppError::Unauthorized)
        }
    }
}

/// Ends the caller's session. A personal token has no session to end, so the call changes nothing for it; personal
/// tokens are revoked through `/auth/tokens`.
pub async fn logout(db: &PgPool, actor: &Actor, now: DateTime<Utc>) -> Result<(), AppError> {
    if let Credential::Session(session_id) = actor.credential {
        sqlx::query("UPDATE sessions SET revoked_at = $2 WHERE id = $1 AND revoked_at IS NULL")
            .bind(session_id)
            .bind(now)
            .execute(db)
            .await?;
    }
    Ok(())
}

/// The caller's account and, for a client user, the client.
pub async fn me(db: &PgPool, actor: &Actor) -> Result<MeDto, AppError> {
    let mut conn = db.acquire().await?;
    let user = users::find_dto(&mut conn, actor.user_id)
        .await?
        .ok_or(AppError::Unauthorized)?;
    let client = match actor.client_id {
        Some(client_id) => clients::find(&mut conn, client_id).await?,
        None => None,
    };
    Ok(MeDto {
        user,
        client,
        permissions: actor.permissions.clone(),
        scope_all: actor.scope_all,
    })
}

/// Changes the caller's name, language and time zone. Only the fields that are sent change. Any actor may do it.
pub async fn update_profile(
    db: &PgPool,
    actor: &Actor,
    input: UpdateMe,
    now: DateTime<Utc>,
) -> Result<UserDto, AppError> {
    let name = input.name.as_deref().map(validation::name).transpose()?;
    let timezone = input
        .timezone
        .as_deref()
        .map(validation::timezone)
        .transpose()?
        .map(|zone| zone.name().to_owned());

    let mut tx = db.begin().await?;
    let current = users::find_row(&mut tx, actor.user_id)
        .await?
        .ok_or(AppError::Unauthorized)?;
    let next_name = name.unwrap_or_else(|| current.name.clone());
    let next_locale = input.locale.unwrap_or(current.locale);
    let next_timezone = timezone.unwrap_or_else(|| current.timezone.clone());

    let mut changed = Vec::new();
    if next_name != current.name {
        changed.push("name");
    }
    if next_locale != current.locale {
        changed.push("locale");
    }
    if next_timezone != current.timezone {
        changed.push("timezone");
    }
    if !changed.is_empty() {
        users::update_profile(
            &mut tx,
            actor.user_id,
            &next_name,
            next_locale,
            &next_timezone,
            now,
        )
        .await?;
        activity::record(
            &mut tx,
            Entry {
                actor_id: Some(actor.user_id),
                via: actor.via,
                client_label: actor.client_label.as_deref(),
                entity_type: "user",
                entity_id: Some(actor.user_id),
                action: "user.updated",
                data: json!({ "fields": changed }),
            },
            now,
        )
        .await?;
    }
    let user = users::find_dto(&mut tx, actor.user_id)
        .await?
        .ok_or(AppError::Unauthorized)?;
    tx.commit().await?;
    Ok(user)
}

/// Changes the caller's password. Needs a session, so a personal token cannot change it. The current password is checked
/// under the limit of sign-ins, keyed by the account, so a stolen session cannot guess it without end: a refused guess
/// counts, and a right one clears the count. The new password must pass the rules of [`validation::new_password`]. Every
/// other session of the account is revoked; the session that made the change stays.
pub async fn change_password(
    db: &PgPool,
    limiter: &LoginLimiter,
    actor: &Actor,
    input: ChangePassword,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    let session = actor.require_session()?;
    let user = {
        let mut conn = db.acquire().await?;
        users::find_row(&mut conn, actor.user_id)
            .await?
            .ok_or(AppError::Unauthorized)?
    };
    let key = format!("user:{}", actor.user_id);
    if let Err(retry_after_secs) = limiter.begin_attempt(&key, now) {
        return Err(AppError::RateLimited { retry_after_secs });
    }

    // Both fields are checked before anything is answered, so the person sees every problem at once.
    let mut problems = BTreeMap::new();
    let stored = user.password_hash.clone();
    if passwords::check_blocking(stored, input.current_password).await? {
        limiter.reset(&key);
    } else {
        problems.insert(
            "current_password".to_owned(),
            "The current password is wrong.".to_owned(),
        );
    }
    if let Err(AppError::Validation(rules)) =
        validation::new_password("new_password", &input.new_password, &user.email)
    {
        problems.extend(rules);
    }
    if !problems.is_empty() {
        return Err(AppError::Validation(problems));
    }

    let hash = passwords::hash_blocking(input.new_password).await?;
    let mut tx = db.begin().await?;
    users::set_password_hash(&mut tx, actor.user_id, &hash, now).await?;
    sessions::revoke_others(&mut tx, actor.user_id, session, now).await?;
    activity::record(
        &mut tx,
        Entry {
            actor_id: Some(actor.user_id),
            via: actor.via,
            client_label: actor.client_label.as_deref(),
            entity_type: "user",
            entity_id: Some(actor.user_id),
            action: "auth.password_changed",
            data: json!({}),
        },
        now,
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Sets the password of an existing account. The operator's commands and the tests use it; the password must pass the
/// same rules as a password that a person chooses. No activity row is written.
pub async fn set_password(
    db: &PgPool,
    user_id: Uuid,
    password: &str,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    let mut conn = db.acquire().await?;
    let user = users::find_row(&mut conn, user_id)
        .await?
        .ok_or(AppError::NotFound)?;
    validation::new_password("password", password, &user.email)?;
    let hash = passwords::hash_blocking(password.to_owned()).await?;
    users::set_password_hash(&mut conn, user_id, &hash, now).await?;
    Ok(())
}

/// The actor of a bearer token on the API: an open session or a live personal token. Any other value is `unauthorized`: an
/// invitation token, an authorization code, and an OAuth access or refresh token (milestone M5-B: OAuth tokens work on the MCP
/// endpoint only).
pub async fn authenticate(db: &PgPool, token: &str, now: DateTime<Utc>) -> Result<Actor, AppError> {
    match tokens::kind_of(token) {
        Some(TokenKind::Session) => sessions::authenticate(db, token, now).await,
        Some(TokenKind::Personal) => api_tokens::authenticate(db, token, Via::Api, now).await,
        Some(TokenKind::Invite | TokenKind::Code | TokenKind::Access | TokenKind::Refresh)
        | None => Err(AppError::Unauthorized),
    }
}

/// The actor of a bearer token on the MCP endpoint: a live personal token, or an OAuth access token (milestone M5-B). A session
/// cannot be used there. The calls act through the `mcp` via. A personal token's calls are labelled with `user_agent_label`, the
/// client the request names (when it names one); an OAuth call is labelled with the client's host, whatever the request says.
pub async fn authenticate_mcp(
    db: &PgPool,
    token: &str,
    user_agent_label: Option<String>,
    now: DateTime<Utc>,
) -> Result<Actor, AppError> {
    match tokens::kind_of(token) {
        Some(TokenKind::Personal) => {
            let mut actor = api_tokens::authenticate(db, token, Via::Mcp, now).await?;
            actor.client_label = user_agent_label;
            Ok(actor)
        }
        Some(TokenKind::Access) => oauth_tokens::authenticate_access(db, token, now).await,
        _ => Err(AppError::Unauthorized),
    }
}

/// Revokes every session, personal token and connected application (OAuth grant, milestone M5-B) of `user_id`. Deactivating a user
/// and resetting a password call it in the same transaction, so the user's credentials stop working with the change.
pub async fn revoke_user_credentials(
    conn: &mut PgConnection,
    user_id: Uuid,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    sessions::revoke_all_for_user(conn, user_id, now).await?;
    sqlx::query("UPDATE api_tokens SET revoked_at = $2 WHERE user_id = $1 AND revoked_at IS NULL")
        .bind(user_id)
        .bind(now)
        .execute(&mut *conn)
        .await?;
    oauth_grants::revoke_for_user(conn, user_id, now).await?;
    Ok(())
}

/// Revokes every session, personal token and connected application of the users of `client_id`. Deactivating a client calls it.
pub async fn revoke_client_credentials(
    conn: &mut PgConnection,
    client_id: Uuid,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    sqlx::query(
        "UPDATE sessions SET revoked_at = $2 \
         WHERE revoked_at IS NULL AND user_id IN (SELECT id FROM users WHERE client_id = $1)",
    )
    .bind(client_id)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "UPDATE api_tokens SET revoked_at = $2 \
         WHERE revoked_at IS NULL AND user_id IN (SELECT id FROM users WHERE client_id = $1)",
    )
    .bind(client_id)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    oauth_grants::revoke_for_client(conn, client_id, now).await?;
    Ok(())
}
