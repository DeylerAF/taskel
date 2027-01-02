//! The tokens of the OAuth flow (milestone M5-B, `docs/milestones/M5-oauth.md`): the token endpoint, which turns an authorization code
//! into tokens and rotates a refresh token at every use; the revocation of a grant (RFC 7009); and the check of an access token on the
//! MCP endpoint. Business rules and SQL live here; the HTTP adapter only reads the form and writes the JSON.
//!
//! A code and a refresh token are single-use. A code that comes back, or a retired refresh token that comes back after its grace
//! window, revokes the whole grant: every token of that consent stops (RFC 6749, section 4.1.2, and the reuse rule of the milestone).
//! Inside the window a retired refresh token is refreshed once more, because the answer that retired it may have been lost (M7-0S,
//! item 1). That repeat marks the token, and a second use of a marked token revokes the grant too (M7 review), so a copy of the token
//! cannot take the grant over inside the window. Tokens are found by their SHA-256 (`auth::tokens::hash`), never compared as text.

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::{
    actor::{Actor, Credential},
    auth::tokens::{self, TokenKind},
    domain::{
        activity::CLIENT_LABEL_CHARS,
        common::{UserKind, Via},
        oauth_clients, oauth_grants,
        oauth_requests::{self, SCOPE_OFFLINE_ACCESS},
        users::AuthUser,
    },
    error::AppError,
    oauth::{self, limits::RequestLimits},
};

/// How long an access token lives: one hour (milestone M5, lifetimes). It ends earlier when its grant does.
pub const ACCESS_TOKEN_LIFETIME: Duration = Duration::hours(1);

/// How long a refresh token lives at most: 30 days. A new one replaces it at every use, and it ends with its grant (milestone M5).
pub const REFRESH_TOKEN_LIFETIME: Duration = Duration::days(30);

/// How long after its retirement a refresh token may still be repeated: 30 seconds (milestone M7-0S, item 1). A client whose answer to
/// a refresh was lost holds the token that the answer would have replaced, and repeats its request with it; inside this window the
/// grant answers with new tokens once, and the repeated token is marked (M7 review). After the window, or after that one repeat, the
/// use of the retired token revokes the grant, as before.
pub const RETIRED_REFRESH_GRACE: Duration = Duration::seconds(30);

/// A grant's `last_used_at` moves at most once per this span on the MCP endpoint, so that reads do not write on every request.
const LAST_USED_EVERY: Duration = Duration::minutes(1);

/// A refused request, as RFC 6749 section 5.2 names it: the error code, and a description for the developer. It is answered with
/// status 400.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub code: &'static str,
    pub description: String,
}

/// Why a token request or a revocation failed: the request was refused, the client asked too often, or the server failed. A failure
/// is logged and answered as `server_error`; the answer never says what went wrong.
#[derive(Debug)]
pub enum TokenFailure {
    Refused(Refusal),
    /// The client_id sent more requests than `CLIENT_REQUESTS_PER_MINUTE` in a minute (milestone M5, review findings 3 and 4). The
    /// answer is 429 with `Retry-After`, and it is not a refusal of the grant itself.
    Limited {
        retry_after_secs: u64,
    },
    Failed(AppError),
}

impl From<AppError> for TokenFailure {
    fn from(error: AppError) -> Self {
        Self::Failed(error)
    }
}

impl From<sqlx::Error> for TokenFailure {
    fn from(error: sqlx::Error) -> Self {
        Self::Failed(AppError::from(error))
    }
}

/// The answer of a token request (RFC 6749, section 5.1). `refresh_token` is there only when `offline_access` was granted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TokenAnswer {
    pub access_token: String,
    pub token_type: &'static str,
    /// The lifetime of the access token in seconds: an hour, or less when the grant ends first.
    pub expires_in: i64,
    /// The scopes the grant holds, space separated.
    pub scope: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
}

/// A grant with the person it belongs to, as the token rules read it.
#[derive(sqlx::FromRow)]
struct GrantAccount {
    grant_id: Uuid,
    client_host: String,
    grant_client_id: String,
    scopes: Vec<String>,
    grant_expires_at: DateTime<Utc>,
    grant_revoked_at: Option<DateTime<Utc>>,
    last_used_at: Option<DateTime<Utc>>,
    #[sqlx(flatten)]
    user: AuthUser,
}

/// A token with its grant and person. A refresh token is read under a row lock, which the rotation holds until it commits.
#[derive(sqlx::FromRow)]
struct TokenAccount {
    token_id: Uuid,
    token_kind: String,
    token_expires_at: DateTime<Utc>,
    token_retired_at: Option<DateTime<Utc>>,
    token_repeated_at: Option<DateTime<Utc>>,
    #[sqlx(flatten)]
    account: GrantAccount,
}

/// An authorization code and the grant it belongs to.
#[derive(sqlx::FromRow)]
struct CodeRow {
    id: Uuid,
    grant_id: Uuid,
    client_id: String,
    redirect_uri: String,
    code_challenge: String,
    expires_at: DateTime<Utc>,
    used_at: Option<DateTime<Utc>>,
}

/// `POST /oauth/token` (milestone M5-B). `form` holds the decoded fields in their order, and `issuer` is the configured origin
/// (`TASKEL_PUBLIC_URL`), which a `resource` parameter must name. The grant types are `authorization_code` and `refresh_token`.
pub async fn token(
    db: &PgPool,
    limits: &RequestLimits,
    form: &[(String, String)],
    issuer: &str,
    source: &str,
    now: DateTime<Utc>,
) -> Result<TokenAnswer, TokenFailure> {
    refuse_repeated(form)?;
    check_resource(form, issuer)?;
    match required(form, "grant_type")? {
        "authorization_code" => exchange_code(db, limits, form, source, now).await,
        "refresh_token" => exchange_refresh(db, limits, form, source, now).await,
        _ => Err(refuse(
            "unsupported_grant_type",
            "Only the authorization_code and refresh_token grants are granted.",
        )),
    }
}

/// `POST /oauth/revoke` (RFC 7009, milestone M5-B): revokes the grant of the token it is given, and so every token of that grant. A
/// token that is unknown, or that another client holds (when the request names its client), changes nothing, and the answer is the
/// same: a well-formed request always succeeds. The form must carry `token`. A `client_id` that is not a valid client identifier is
/// `invalid_client` (milestone M5, review finding 4), and the requests are counted per client and per source (review findings 1 and 5).
pub async fn revoke(
    db: &PgPool,
    limits: &RequestLimits,
    form: &[(String, String)],
    source: &str,
    now: DateTime<Utc>,
) -> Result<(), TokenFailure> {
    refuse_repeated(form)?;
    let presented = required(form, "token")?;
    let named_client = single(form, "client_id");
    // A named client must be a valid client_id before it is counted, so that a count never keeps a key that is not one (review finding
    // 4). A request that names no client is counted for its source (review finding 5), so no revocation is unlimited.
    if let Some(client_id) = named_client {
        check_client_id(client_id)?;
    }
    limit_request(limits, named_client, source, now)?;
    let mut tx = db.begin().await?;
    let holder = sqlx::query_as::<_, (Uuid, String)>(
        "SELECT g.id, g.client_id FROM oauth_tokens t JOIN oauth_grants g ON g.id = t.grant_id WHERE t.token_hash = $1",
    )
    .bind(tokens::hash(presented))
    .fetch_optional(&mut *tx)
    .await?;
    if let Some((grant_id, holder_client)) = holder
        && named_client.is_none_or(|named| named == holder_client)
    {
        oauth_grants::revoke_grant(&mut tx, grant_id, now).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// The actor of an OAuth access token on the MCP endpoint (milestone M5-B). The actor is the staff member of the grant, through `mcp`,
/// labelled with the client's host. A token that is unknown, is not an access token, is retired or expired, or whose grant is revoked
/// or past its end, or whose person may not act, is `unauthorized`. A client account is `forbidden`, as a personal token of one is.
pub async fn authenticate_access(
    db: &PgPool,
    token: &str,
    now: DateTime<Utc>,
) -> Result<Actor, AppError> {
    let stored = sqlx::query_as::<_, TokenAccount>(
        "SELECT t.id AS token_id, t.kind AS token_kind, t.expires_at AS token_expires_at, t.retired_at AS token_retired_at, \
                t.repeated_at AS token_repeated_at, \
                g.id AS grant_id, g.client_host, g.client_id AS grant_client_id, g.scopes, \
                g.expires_at AS grant_expires_at, g.revoked_at AS grant_revoked_at, g.last_used_at, \
                u.id AS user_id, u.kind, u.role, u.client_id, u.locale, u.timezone, \
                u.is_active AS user_active, c.is_active AS client_active, u.scope_all, \
                (SELECT pr.permissions FROM profiles pr WHERE pr.id = u.profile_id) AS permissions \
         FROM oauth_tokens t \
         JOIN oauth_grants g ON g.id = t.grant_id \
         JOIN users u ON u.id = g.user_id \
         LEFT JOIN clients c ON c.id = u.client_id \
         WHERE t.token_hash = $1",
    )
    .bind(tokens::hash(token))
    .fetch_optional(db)
    .await?
    .ok_or(AppError::Unauthorized)?;

    let account = &stored.account;
    if stored.token_kind != "access"
        || stored.token_retired_at.is_some()
        || stored.token_expires_at <= now
        || account.grant_revoked_at.is_some()
        || account.grant_expires_at <= now
        || !account.user.may_act()
    {
        return Err(AppError::Unauthorized);
    }
    if account.user.kind != UserKind::Staff {
        return Err(AppError::Forbidden);
    }
    if account
        .last_used_at
        .is_none_or(|used| now - used >= LAST_USED_EVERY)
    {
        sqlx::query("UPDATE oauth_grants SET last_used_at = $2 WHERE id = $1")
            .bind(account.grant_id)
            .bind(now)
            .execute(db)
            .await?;
    }
    let grant_id = account.grant_id;
    let label: String = account
        .client_host
        .chars()
        .take(CLIENT_LABEL_CHARS)
        .collect();
    let mut actor = stored
        .account
        .user
        .into_actor(Via::Mcp, Credential::OAuth(grant_id))?;
    actor.client_label = Some(label);
    Ok(actor)
}

/// The authorization code grant: the code is used once, its PKCE verifier and its redirect URI and client must match the request
/// that made it, and the grant must still be live. A second use revokes the grant.
async fn exchange_code(
    db: &PgPool,
    limits: &RequestLimits,
    form: &[(String, String)],
    source: &str,
    now: DateTime<Utc>,
) -> Result<TokenAnswer, TokenFailure> {
    let code = required(form, "code")?;
    let redirect_uri = required(form, "redirect_uri")?;
    let client_id = required(form, "client_id")?;
    let verifier = required(form, "code_verifier")?;
    check_client_id(client_id)?;
    limit_request(limits, Some(client_id), source, now)?;

    let mut tx = db.begin().await?;
    let stored = sqlx::query_as::<_, CodeRow>(
        "SELECT id, grant_id, client_id, redirect_uri, code_challenge, expires_at, used_at \
         FROM oauth_codes WHERE code_hash = $1 FOR UPDATE",
    )
    .bind(tokens::hash(code))
    .fetch_optional(&mut *tx)
    .await?;
    let Some(stored) = stored else {
        return Err(refuse_grant("The authorization code is not valid."));
    };
    if stored.used_at.is_some() {
        // A code is used once, so a second use is the sign of a stolen code: the grant and every token of it go (RFC 6749, 4.1.2).
        oauth_grants::revoke_grant(&mut tx, stored.grant_id, now).await?;
        tx.commit().await?;
        return Err(refuse_grant(
            "The authorization code was already used, so its grant was revoked.",
        ));
    }
    if stored.expires_at <= now {
        return Err(refuse_grant("The authorization code has expired."));
    }
    if stored.client_id != client_id {
        return Err(refuse_grant(
            "The authorization code was issued to another client.",
        ));
    }
    if stored.redirect_uri != redirect_uri {
        return Err(refuse_grant(
            "The redirect_uri does not match the one of the authorization request.",
        ));
    }
    if !is_valid_verifier(verifier) {
        return Err(refuse(
            "invalid_request",
            "The code_verifier must be 43 to 128 characters: letters, digits, '-', '.', '_' and '~'.",
        ));
    }
    if !pkce_matches(verifier, &stored.code_challenge) {
        return Err(refuse_grant(
            "The code_verifier does not match the code_challenge.",
        ));
    }
    let Some(grant) = load_grant(&mut tx, stored.grant_id).await? else {
        return Err(refuse_grant("The grant is no longer valid."));
    };
    if !is_live(&grant, now) {
        return Err(refuse_grant("The grant is no longer valid."));
    }
    sqlx::query("UPDATE oauth_codes SET used_at = $2 WHERE id = $1")
        .bind(stored.id)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    let answer = issue(&mut tx, &grant, now).await?;
    tx.commit().await?;
    Ok(answer)
}

/// The refresh token grant: the token is replaced by a new one at every use, and its scope may only ask for what the grant holds. A
/// retired token that comes back revokes the grant, unless it comes back inside [`RETIRED_REFRESH_GRACE`] of its retirement: then the
/// lost answer of its refresh is repeated, and the grant answers with new tokens (milestone M7-0S, item 1).
async fn exchange_refresh(
    db: &PgPool,
    limits: &RequestLimits,
    form: &[(String, String)],
    source: &str,
    now: DateTime<Utc>,
) -> Result<TokenAnswer, TokenFailure> {
    let presented = required(form, "refresh_token")?;
    let client_id = required(form, "client_id")?;
    check_client_id(client_id)?;
    limit_request(limits, Some(client_id), source, now)?;

    let mut tx = db.begin().await?;
    let stored = sqlx::query_as::<_, TokenAccount>(
        "SELECT t.id AS token_id, t.kind AS token_kind, t.expires_at AS token_expires_at, t.retired_at AS token_retired_at, \
                t.repeated_at AS token_repeated_at, \
                g.id AS grant_id, g.client_host, g.client_id AS grant_client_id, g.scopes, \
                g.expires_at AS grant_expires_at, g.revoked_at AS grant_revoked_at, g.last_used_at, \
                u.id AS user_id, u.kind, u.role, u.client_id, u.locale, u.timezone, \
                u.is_active AS user_active, c.is_active AS client_active, u.scope_all, \
                (SELECT pr.permissions FROM profiles pr WHERE pr.id = u.profile_id) AS permissions \
         FROM oauth_tokens t \
         JOIN oauth_grants g ON g.id = t.grant_id \
         JOIN users u ON u.id = g.user_id \
         LEFT JOIN clients c ON c.id = u.client_id \
         WHERE t.token_hash = $1 FOR UPDATE OF t",
    )
    .bind(tokens::hash(presented))
    .fetch_optional(&mut *tx)
    .await?;
    let Some(stored) = stored else {
        return Err(refuse_grant("The refresh token is not valid."));
    };
    if stored.token_kind != "refresh" {
        return Err(refuse_grant("The refresh token is not valid."));
    }
    if stored.account.grant_revoked_at.is_some() {
        return Err(refuse_grant("The grant of this refresh token was revoked."));
    }
    // A retired token was replaced at its first use. Inside the grace window of that retirement the answer of the refresh may have been
    // lost, so the client repeats it and the token is refreshed once more (milestone M7-0S, item 1). That repeat marks the token, so a
    // second use is refused like a late one (M7 review). Later, its use is the sign of a stolen token: the grant goes (milestone M5).
    let repeated = match stored.token_retired_at {
        None => false,
        Some(retired_at) if within_grace(retired_at, now) && stored.token_repeated_at.is_none() => {
            true
        }
        Some(_) => {
            oauth_grants::revoke_grant(&mut tx, stored.account.grant_id, now).await?;
            tx.commit().await?;
            return Err(refuse_grant(
                "The refresh token was already used, so its grant was revoked.",
            ));
        }
    };
    if stored.account.grant_client_id != client_id {
        return Err(refuse_grant(
            "The refresh token was issued to another client.",
        ));
    }
    if stored.token_expires_at <= now {
        return Err(refuse_grant("The refresh token has expired."));
    }
    let grant = &stored.account;
    if !is_live(grant, now) {
        return Err(refuse_grant("The grant is no longer valid."));
    }
    if let Some(requested) = single(form, "scope")
        && requested
            .split_whitespace()
            .any(|name| !grant.scopes.iter().any(|granted| granted == name))
    {
        return Err(refuse(
            "invalid_scope",
            "The scope asks for more than the grant holds.",
        ));
    }
    if repeated {
        // The repeat stands for the refresh that the lost answer made: the refresh token that answer issued is retired with it, so
        // the grant keeps one live refresh token, the one that `issue` writes below. The repeated token is marked, so that its next
        // use is a reuse (M7 review).
        sqlx::query(
            "UPDATE oauth_tokens SET retired_at = $2 \
             WHERE grant_id = $1 AND kind = 'refresh' AND retired_at IS NULL",
        )
        .bind(grant.grant_id)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE oauth_tokens SET repeated_at = $2 WHERE id = $1")
            .bind(stored.token_id)
            .bind(now)
            .execute(&mut *tx)
            .await?;
    } else {
        sqlx::query("UPDATE oauth_tokens SET retired_at = $2 WHERE id = $1")
            .bind(stored.token_id)
            .bind(now)
            .execute(&mut *tx)
            .await?;
    }
    let answer = issue(&mut tx, grant, now).await?;
    tx.commit().await?;
    Ok(answer)
}

/// Whether a token retired at `retired_at` may still be repeated at `now`: from its retirement up to [`RETIRED_REFRESH_GRACE`] later.
fn within_grace(retired_at: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    let elapsed = now - retired_at;
    elapsed >= Duration::zero() && elapsed <= RETIRED_REFRESH_GRACE
}

/// The grant with its person, on `conn`. `None` when the grant does not exist.
async fn load_grant(
    conn: &mut PgConnection,
    grant_id: Uuid,
) -> Result<Option<GrantAccount>, AppError> {
    Ok(sqlx::query_as::<_, GrantAccount>(
        "SELECT g.id AS grant_id, g.client_host, g.client_id AS grant_client_id, g.scopes, \
                g.expires_at AS grant_expires_at, g.revoked_at AS grant_revoked_at, g.last_used_at, \
                u.id AS user_id, u.kind, u.role, u.client_id, u.locale, u.timezone, \
                u.is_active AS user_active, c.is_active AS client_active, u.scope_all, \
                (SELECT pr.permissions FROM profiles pr WHERE pr.id = u.profile_id) AS permissions \
         FROM oauth_grants g \
         JOIN users u ON u.id = g.user_id \
         LEFT JOIN clients c ON c.id = u.client_id \
         WHERE g.id = $1",
    )
    .bind(grant_id)
    .fetch_optional(&mut *conn)
    .await?)
}

/// Whether a grant may issue or use a token now: not revoked, not past its end, and its person is an active staff member.
fn is_live(grant: &GrantAccount, now: DateTime<Utc>) -> bool {
    grant.grant_revoked_at.is_none()
        && grant.grant_expires_at > now
        && grant.user.kind == UserKind::Staff
        && grant.user.may_act()
}

/// The tokens of a grant that a token request answers with, on `conn`: an access token, and a refresh token when the grant holds
/// `offline_access`. Expired tokens of the grant that were not retired go first. A retired refresh token stays until its grant
/// ends, so that its reuse still revokes the grant (milestone M5, review finding 6).
async fn issue(
    conn: &mut PgConnection,
    grant: &GrantAccount,
    now: DateTime<Utc>,
) -> Result<TokenAnswer, AppError> {
    sqlx::query(
        "DELETE FROM oauth_tokens WHERE grant_id = $1 AND expires_at <= $2 AND retired_at IS NULL",
    )
    .bind(grant.grant_id)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    let access = tokens::generate(TokenKind::Access);
    let access_expires_at = (now + ACCESS_TOKEN_LIFETIME).min(grant.grant_expires_at);
    insert_token(
        conn,
        grant.grant_id,
        &access,
        "access",
        now,
        access_expires_at,
    )
    .await?;
    let refresh_token = if grant
        .scopes
        .iter()
        .any(|scope| scope == SCOPE_OFFLINE_ACCESS)
    {
        let refresh = tokens::generate(TokenKind::Refresh);
        let expires_at = (now + REFRESH_TOKEN_LIFETIME).min(grant.grant_expires_at);
        insert_token(conn, grant.grant_id, &refresh, "refresh", now, expires_at).await?;
        Some(refresh)
    } else {
        None
    };
    sqlx::query("UPDATE oauth_grants SET last_used_at = $2 WHERE id = $1")
        .bind(grant.grant_id)
        .bind(now)
        .execute(&mut *conn)
        .await?;
    Ok(TokenAnswer {
        access_token: access,
        token_type: "Bearer",
        expires_in: (access_expires_at - now).num_seconds(),
        scope: grant.scopes.join(" "),
        refresh_token,
    })
}

/// Stores the hash of one token of `grant_id` (never the token itself).
async fn insert_token(
    conn: &mut PgConnection,
    grant_id: Uuid,
    token: &str,
    kind: &str,
    now: DateTime<Utc>,
    expires_at: DateTime<Utc>,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO oauth_tokens (id, token_hash, grant_id, kind, created_at, expires_at) \
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(Uuid::now_v7())
    .bind(tokens::hash(token))
    .bind(grant_id)
    .bind(kind)
    .bind(now)
    .bind(expires_at)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Counts one request at the token or revocation endpoint, before any transaction starts: of `client_id` (`None` for a revocation that
/// names none) from `source` (milestone M5, review findings 1, 4 and 5). Over the limit the answer is `Limited`.
fn limit_request(
    limits: &RequestLimits,
    client_id: Option<&str>,
    source: &str,
    now: DateTime<Utc>,
) -> Result<(), TokenFailure> {
    limits
        .begin(client_id, source, now)
        .map_err(|retry_after_secs| TokenFailure::Limited { retry_after_secs })
}

/// A `client_id` the token endpoint may name: the same rules as the consent (an `https` URL of a host name with a path).
fn check_client_id(client_id: &str) -> Result<(), TokenFailure> {
    match oauth_clients::parse_client_id(client_id) {
        Ok(_) => Ok(()),
        Err(_) => Err(refuse(
            "invalid_client",
            "The client_id is not a valid client identifier.",
        )),
    }
}

/// A `resource` parameter of a token request must name this server's MCP endpoint (RFC 8707). It is optional.
fn check_resource(form: &[(String, String)], issuer: &str) -> Result<(), TokenFailure> {
    match single(form, "resource") {
        Some(resource) if resource != oauth::resource(issuer) => Err(refuse(
            "invalid_target",
            "The resource is not this server's MCP endpoint.",
        )),
        _ => Ok(()),
    }
}

/// A request that names a parameter twice is refused (RFC 6749, section 3.1).
fn refuse_repeated(form: &[(String, String)]) -> Result<(), TokenFailure> {
    if oauth_requests::repeated_name(form) {
        Err(refuse("invalid_request", "A parameter is repeated."))
    } else {
        Ok(())
    }
}

/// The value of a required parameter, named once. A missing one is `invalid_request`.
fn required<'a>(form: &'a [(String, String)], name: &str) -> Result<&'a str, TokenFailure> {
    single(form, name).ok_or_else(|| {
        refuse(
            "invalid_request",
            format!("The {name} parameter is missing."),
        )
    })
}

fn single<'a>(form: &'a [(String, String)], name: &str) -> Option<&'a str> {
    oauth_requests::single(form, name)
}

fn refuse(code: &'static str, description: impl Into<String>) -> TokenFailure {
    TokenFailure::Refused(Refusal {
        code,
        description: description.into(),
    })
}

fn refuse_grant(description: impl Into<String>) -> TokenFailure {
    refuse("invalid_grant", description)
}

/// A PKCE code verifier (RFC 7636, section 4.1): 43 to 128 characters of the unreserved set.
fn is_valid_verifier(verifier: &str) -> bool {
    (43..=128).contains(&verifier.len())
        && verifier
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~'))
}

/// Whether `verifier` is the code verifier of `challenge` under the S256 method (RFC 7636, section 4.2): the base64url text of its
/// SHA-256 is the challenge. The comparison takes the same time whatever the first difference is.
fn pkce_matches(verifier: &str, challenge: &str) -> bool {
    let computed = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    oauth::same_bytes(computed.as_bytes(), challenge.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The worked example of RFC 7636, Appendix B.
    const RFC_VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    const RFC_CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";

    #[test]
    fn the_worked_example_of_rfc_7636_verifies_under_s256() {
        assert!(is_valid_verifier(RFC_VERIFIER));
        assert!(pkce_matches(RFC_VERIFIER, RFC_CHALLENGE));
        assert!(
            !pkce_matches(&RFC_VERIFIER.replacen('d', "e", 1), RFC_CHALLENGE),
            "a wrong verifier"
        );
        assert!(
            !pkce_matches(RFC_VERIFIER, &RFC_CHALLENGE.replacen('E', "F", 1)),
            "a wrong challenge"
        );
        assert!(
            !pkce_matches(RFC_VERIFIER, &RFC_CHALLENGE[..42]),
            "a challenge of another length"
        );
    }

    #[test]
    fn a_verifier_is_43_to_128_characters_of_the_unreserved_set() {
        assert!(is_valid_verifier(&"a".repeat(43)));
        assert!(is_valid_verifier(&"a".repeat(128)));
        assert!(!is_valid_verifier(&"a".repeat(42)));
        assert!(!is_valid_verifier(&"a".repeat(129)));
        assert!(!is_valid_verifier(&format!("{}+", "a".repeat(42))), "'+'");
        assert!(!is_valid_verifier(&format!("{}=", "a".repeat(42))), "'='");
        assert!(
            !is_valid_verifier(&format!("{} ", "a".repeat(42))),
            "a space"
        );
        assert!(!is_valid_verifier(""));
    }

    #[test]
    fn a_refused_request_names_its_rfc_code() {
        let refusal = refuse_grant("nope");

        match refusal {
            TokenFailure::Refused(Refusal { code, description }) => {
                assert_eq!(code, "invalid_grant");
                assert_eq!(description, "nope");
            }
            TokenFailure::Limited { .. } => panic!("a refusal is not a limit"),
            TokenFailure::Failed(error) => panic!("a refusal is not a failure: {error}"),
        }
    }
}
