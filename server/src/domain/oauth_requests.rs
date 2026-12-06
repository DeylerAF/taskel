//! Consent for the connectors (milestone M5-A, `docs/milestones/M5-oauth.md`). `GET /oauth/authorize` validates a request and stores
//! it; a staff member decides it on the consent page, through `/api/v1`. An approval creates the grant and its one authorization code
//! in one transaction, so a code never exists without its grant. Business rules and SQL live here; the HTTP adapter only turns the
//! outcomes into pages, redirects and JSON.

use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use sqlx::{AssertSqlSafe, PgConnection, PgPool};
use ts_rs::TS;
use url::Url;
use uuid::Uuid;

use crate::{
    actor::Actor,
    auth::tokens::{self, TokenKind},
    domain::{oauth_clients, oauth_grants::LIVE_GRANT},
    error::AppError,
    oauth::{
        self,
        clients::{ClientRegistry, ResolveError},
        limits::RequestLimits,
    },
};

/// The scope of every grant: the MCP endpoint. A request without a `scope` means this one.
pub const SCOPE_MCP: &str = "mcp";

/// The scope that asks for a refresh token: the connection then stays until someone disconnects it.
pub const SCOPE_OFFLINE_ACCESS: &str = "offline_access";

/// The longest `state` a request may carry, in characters: 512 (a decision of M5-A; RFC 6749 leaves the length open).
pub const STATE_MAX_CHARS: usize = 512;

/// How long a consent request waits for a decision: ten minutes (milestone M5, lifetimes).
pub const REQUEST_LIFETIME_MINUTES: i64 = 10;

/// How long an authorization code lives: sixty seconds, and it is used once (milestone M5, lifetimes).
pub const CODE_LIFETIME_SECONDS: i64 = 60;

/// How long a grant lasts at the latest, counted from its consent: 90 days, the limit of a session (milestone M5, lifetimes).
pub const GRANT_LIFETIME_DAYS: i64 = 90;

/// Pending requests in the whole server: 1,000 (milestone M5, limits). A request beyond that is refused with `temporarily_unavailable`.
pub const MAX_PENDING_REQUESTS: i64 = 1_000;

/// Live grants of one person: 20 (milestone M5, limits). An approval beyond that is `conflict`, and the request stays pending. A dead
/// grant, one with no token that works and no code waiting for its exchange, does not count (milestone M7-0S, item 2).
pub const MAX_GRANTS_PER_PERSON: i64 = 20;

/// Undecided requests of one client: 50 (milestone M5, review finding 3). The limit of the server as a whole stays the backstop; the
/// limit per client keeps one client from taking every pending slot. It is high enough for many people to connect the same client
/// (Claude Code's one client id is shared by all of them) at the same time.
pub const MAX_PENDING_PER_CLIENT: i64 = 50;

/// Undecided requests of one client from one source: 10 (milestone M5, review finding 1). The share of one source of the client's 50,
/// so that one anonymous caller cannot take the pending slots of the whole client.
pub const MAX_PENDING_PER_SOURCE: i64 = 10;

/// Undecided requests whose client is on one host: 200 (milestone M5, review finding 2). Twenty valid documents on one host would
/// otherwise fill the 1,000 of the server, so the requests of one host (`client_host`) are counted too.
pub const MAX_PENDING_PER_HOST: i64 = 200;

/// Requests that one client_id may send to the authorization, token and revocation endpoints in a minute: 60 (milestone M5, review
/// findings 3 and 4). The count runs before a transaction starts, so a flood of one client never takes the database connections.
pub const CLIENT_REQUESTS_PER_MINUTE: usize = 60;

/// Requests that one source may send to the endpoints for one client_id in a minute: 20 (milestone M5, review finding 1). The share of
/// one source of the client's 60, so that a second source connects while the first is limited. A revocation that names no client
/// is counted for its source under a key of its own.
pub const SOURCE_REQUESTS_PER_MINUTE: usize = 20;

/// Parameters that one request may carry: 100 (milestone M5, review finding 1). The HTTP adapter refuses a longer request before it
/// reads its parameters.
pub const MAX_PARAMETERS: usize = 100;

/// The advisory lock that serialises the count of pending requests, so that the limit holds when requests arrive together.
const PENDING_REQUESTS_LOCK: i64 = 7_401_915;

/// Why a request is answered with a page and not with a redirect. Until the client and the redirect URI are both valid, nothing may
/// be sent back to the client (milestone M5, `GET /oauth/authorize`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageError {
    /// `client_id` or `redirect_uri` is missing, repeated, or not a value the flow can use.
    Malformed,
    /// The request names more parameters than it may carry. The HTTP adapter answers it before it reads them, so it cannot tell whether the
    /// client and redirect are valid, and the answer is a page (milestone M5, review finding 1).
    TooManyParameters,
    /// The client's document cannot be used: the client_id is not valid, the fetch failed, or the document breaks a rule.
    Client,
    /// The redirect URI is not one that the client's document lists.
    Redirect,
    /// No fetch may start now. The browser may try again after `retry_after_secs` seconds.
    Unavailable { retry_after_secs: u64 },
}

/// The answer of `GET /oauth/authorize`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The request is stored. The browser goes to `location`, the consent page, and keeps `binding` in the cookie of the consent
    /// endpoints: only the browser that holds it may read or decide the request (milestone M5, review finding 2).
    Consent { location: String, binding: String },
    /// The request is refused, and the client and its redirect URI were checked. The browser goes back to the client, to this address.
    Back(String),
    /// Nothing may be sent to the client. The answer is a page.
    Page(PageError),
}

/// A consent request as the consent page shows it. The client's name is self-asserted, and the page marks it as not verified.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct OAuthRequestDto {
    /// The host of the client's address: the first fact the consent page shows.
    pub client_host: String,
    /// The name the application gave itself. It is not verified.
    pub client_name: Option<String>,
    /// The host of the address the answer will be sent to.
    pub redirect_host: String,
    /// Whether that address is a loopback address of this computer.
    pub redirect_loopback: bool,
    /// The scopes that approval grants: `mcp`, and `offline_access` when it was asked for.
    pub scopes: Vec<String>,
    /// When the request expires without a decision.
    pub expires_at: DateTime<Utc>,
}

/// The answer of an approval or a denial: the address the browser goes to next, with the code or the error.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct OAuthDecision {
    pub redirect_to: String,
}

/// The addresses of the consent flow: the configured origin (`TASKEL_PUBLIC_URL`, the issuer), and the address of the web app (`TASKEL_WEB_URL`),
/// where the consent page is.
#[derive(Debug, Clone, Copy)]
pub struct Origins<'a> {
    pub issuer: &'a str,
    pub web: &'a str,
}

/// `GET /oauth/authorize` (milestone M5-A): validates the request and stores it. `query` holds the decoded parameters in their order, and
/// `source` is the source the limits count the request under (review finding 1). The client and the redirect URI are checked first; until
/// both are valid, the answer is a page, and every refusal after them goes back to the client.
pub async fn authorize(
    db: &PgPool,
    clients: &ClientRegistry,
    limits: &RequestLimits,
    origins: Origins<'_>,
    query: &[(String, String)],
    source: &str,
    now: DateTime<Utc>,
) -> Result<Outcome, AppError> {
    let Origins {
        issuer,
        web: web_url,
    } = origins;
    let Some(client_id) = single(query, "client_id") else {
        return Ok(Outcome::Page(PageError::Malformed));
    };
    let Some(redirect_raw) = single(query, "redirect_uri") else {
        return Ok(Outcome::Page(PageError::Malformed));
    };
    let Ok(client_url) = oauth_clients::parse_client_id(client_id) else {
        return Ok(Outcome::Page(PageError::Client));
    };
    let document = match clients.resolve(client_id, now).await {
        Ok(document) => document,
        Err(ResolveError::Invalid) => return Ok(Outcome::Page(PageError::Client)),
        Err(ResolveError::Unavailable { retry_after_secs }) => {
            return Ok(Outcome::Page(PageError::Unavailable { retry_after_secs }));
        }
    };
    let redirect = match oauth_clients::parse_redirect_uri(redirect_raw) {
        Ok(url) if document.allows_redirect(redirect_raw) => url,
        _ => return Ok(Outcome::Page(PageError::Redirect)),
    };

    // From here on, the client and its redirect URI are valid, so every refusal goes back to the redirect URI. The client's `state`
    // is echoed only when it is one valid value; an invalid one is left out.
    let state = single(query, "state");
    let echoed = state.filter(|value| is_valid_state(value));
    let back = |code: &str, description: &str| -> Result<Outcome, AppError> {
        let location = answer_location(
            redirect_raw,
            &[("error", code), ("error_description", description)],
            echoed,
            issuer,
        )?;
        Ok(Outcome::Back(location))
    };
    if query.len() > MAX_PARAMETERS {
        return back("invalid_request", "The request has too many parameters.");
    }
    if repeated_name(query) {
        return back("invalid_request", "A parameter is repeated.");
    }
    match single(query, "response_type") {
        Some("code") => {}
        Some(_) => {
            return back(
                "unsupported_response_type",
                "Only the code response type is granted.",
            );
        }
        None => return back("invalid_request", "The response_type is missing."),
    }
    if single(query, "code_challenge_method") != Some("S256") {
        return back("invalid_request", "The code_challenge_method must be S256.");
    }
    let Some(challenge) = single(query, "code_challenge").filter(|value| is_valid_challenge(value))
    else {
        return back(
            "invalid_request",
            "The code_challenge is missing or not valid.",
        );
    };
    let Some(scopes) = requested_scopes(single(query, "scope")) else {
        return back("invalid_scope", "The scope is not one this server grants.");
    };
    if state.is_some_and(|value| !is_valid_state(value)) {
        return back("invalid_request", "The state is not valid.");
    }
    let resource = oauth::resource(issuer);
    if single(query, "resource").is_some_and(|value| value != resource) {
        return back(
            "invalid_target",
            "The resource is not this server's MCP endpoint.",
        );
    }

    // The client's requests are counted before any transaction starts, so one client cannot hold the database connections of the others.
    // The share of the source is counted with them (milestone M5, review finding 1).
    if limits.begin(Some(client_id), source, now).is_err() {
        return back(
            "temporarily_unavailable",
            "This application has sent too many requests. Try again in a minute.",
        );
    }

    let request_id = oauth::new_request_id();
    let binding = oauth::new_binding();
    let source_hash = tokens::hash(source);
    let host = client_url.host_str().unwrap_or_default();
    let mut tx = db.begin().await?;
    sweep(&mut tx, now).await?;
    // The pending requests are counted under a lock, so the limits hold when requests arrive together. The lock is taken after the
    // sweep, so the sweep never waits for it.
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(PENDING_REQUESTS_LOCK)
        .execute(&mut *tx)
        .await?;
    let pending: i64 =
        sqlx::query_scalar("SELECT count(*) FROM oauth_requests WHERE decided_at IS NULL")
            .fetch_one(&mut *tx)
            .await?;
    if pending >= MAX_PENDING_REQUESTS {
        tx.rollback().await?;
        return back(
            "temporarily_unavailable",
            "The server has too many pending requests. Try again later.",
        );
    }
    let pending_for_host: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM oauth_requests WHERE client_host = $1 AND decided_at IS NULL",
    )
    .bind(host)
    .fetch_one(&mut *tx)
    .await?;
    if pending_for_host >= MAX_PENDING_PER_HOST {
        tx.rollback().await?;
        return back(
            "temporarily_unavailable",
            "Too many requests of applications on this host are waiting. Try again later.",
        );
    }
    let pending_for_client: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM oauth_requests WHERE client_id = $1 AND decided_at IS NULL",
    )
    .bind(client_id)
    .fetch_one(&mut *tx)
    .await?;
    if pending_for_client >= MAX_PENDING_PER_CLIENT {
        tx.rollback().await?;
        return back(
            "temporarily_unavailable",
            "This application has too many pending requests. Try again later.",
        );
    }
    let pending_for_source: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM oauth_requests WHERE client_id = $1 AND source_hash = $2 AND decided_at IS NULL",
    )
    .bind(client_id)
    .bind(&source_hash)
    .fetch_one(&mut *tx)
    .await?;
    if pending_for_source >= MAX_PENDING_PER_SOURCE {
        tx.rollback().await?;
        return back(
            "temporarily_unavailable",
            "Too many of your requests for this application are waiting. Try again later.",
        );
    }
    sqlx::query(
        "INSERT INTO oauth_requests (id, request_hash, binding_hash, client_id, client_host, client_name, redirect_uri, redirect_host, \
         redirect_loopback, scopes, code_challenge, state, created_at, expires_at, source_hash) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)",
    )
    .bind(Uuid::now_v7())
    .bind(tokens::hash(&request_id))
    .bind(tokens::hash(&binding))
    .bind(client_id)
    .bind(host)
    .bind(document.client_name.as_deref())
    .bind(redirect_raw)
    .bind(redirect.host_str().unwrap_or_default())
    .bind(oauth_clients::is_loopback_redirect(&redirect))
    .bind(scopes)
    .bind(challenge)
    .bind(echoed)
    .bind(now)
    .bind(now + Duration::minutes(REQUEST_LIFETIME_MINUTES))
    .bind(&source_hash)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Outcome::Consent {
        location: format!("{web_url}/oauth/consent/?request={request_id}"),
        binding,
    })
}

/// Deletes what no request can use any more (milestone M5, review findings 5 and 6): the expired requests, the expired codes that were
/// never used, and the codes and tokens of ended grants (expired or revoked). A used code of a live grant stays, so that its second
/// use still revokes the grant; a retired token stays until its grant ends, so that its reuse still revokes it.
async fn sweep(conn: &mut PgConnection, now: DateTime<Utc>) -> Result<(), AppError> {
    for statement in [
        "DELETE FROM oauth_requests WHERE expires_at <= $1",
        "DELETE FROM oauth_codes WHERE expires_at <= $1 AND used_at IS NULL",
        "DELETE FROM oauth_codes c USING oauth_grants g \
         WHERE g.id = c.grant_id AND (g.expires_at <= $1 OR g.revoked_at IS NOT NULL)",
        "DELETE FROM oauth_tokens WHERE expires_at <= $1 AND retired_at IS NULL",
        "DELETE FROM oauth_tokens t USING oauth_grants g \
         WHERE g.id = t.grant_id AND (g.expires_at <= $1 OR g.revoked_at IS NOT NULL)",
    ] {
        sqlx::query(statement).bind(now).execute(&mut *conn).await?;
    }
    Ok(())
}

/// `GET /api/v1/oauth/requests/{id}`: the pending request, for the consent page. Staff with a session only: a personal token is
/// `forbidden`, and so is a client user. An unknown, expired or decided request is `not_found`, and so is one that the browser of
/// `binding` did not start (milestone M5, review finding 2).
pub async fn consent(
    db: &PgPool,
    actor: &Actor,
    request_id: &str,
    binding: Option<&str>,
    now: DateTime<Utc>,
) -> Result<OAuthRequestDto, AppError> {
    actor.require_session()?;
    actor.require_staff()?;
    let row = sqlx::query_as::<_, ConsentRow>(
        "SELECT client_host, client_name, redirect_host, redirect_loopback, scopes, expires_at \
         FROM oauth_requests \
         WHERE request_hash = $1 AND binding_hash = $2 AND decided_at IS NULL AND expires_at > $3",
    )
    .bind(tokens::hash(request_id))
    .bind(bound(binding)?)
    .bind(now)
    .fetch_optional(db)
    .await?
    .ok_or(AppError::NotFound)?;
    Ok(OAuthRequestDto {
        client_host: row.client_host,
        client_name: row.client_name,
        redirect_host: row.redirect_host,
        redirect_loopback: row.redirect_loopback,
        scopes: row.scopes,
        expires_at: row.expires_at,
    })
}

/// `POST /api/v1/oauth/requests/{id}/approve` (milestone M5-A): approves a pending request. One transaction creates the grant and its
/// one authorization code, and marks the request decided. The answer is the redirect URI with `code`, `state` and `iss`. Staff with a
/// session only. The person's row is locked for the check of the person and the count of live grants, so the limit holds: at the limit
/// the answer is `conflict`, and the request stays pending for another try after a disconnect. A deactivated person is `unauthorized`
/// (milestone M7-0S, item 3). The dead grants of the same client go in the same transaction (milestone M7-0S, item 2).
pub async fn approve(
    db: &PgPool,
    actor: &Actor,
    request_id: &str,
    binding: Option<&str>,
    issuer: &str,
    now: DateTime<Utc>,
) -> Result<OAuthDecision, AppError> {
    actor.require_session()?;
    actor.require_staff()?;
    let mut tx = db.begin().await?;
    let pending = lock_pending(&mut tx, request_id, binding, now).await?;
    // The person's row is locked until the transaction ends, and the activity is read under that lock: a deactivation that committed
    // before this point is seen, and one that waits for the lock runs after the new grant exists (milestone M7-0S, item 3).
    let active: bool =
        sqlx::query_scalar("SELECT is_active FROM users WHERE id = $1 FOR NO KEY UPDATE")
            .bind(actor.user_id)
            .fetch_one(&mut *tx)
            .await?;
    if !active {
        return Err(AppError::Unauthorized);
    }
    let live: i64 = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT count(*) FROM oauth_grants g WHERE g.user_id = $1 AND {LIVE_GRANT}"
    )))
    .bind(actor.user_id)
    .bind(now)
    .fetch_one(&mut *tx)
    .await?;
    if live >= MAX_GRANTS_PER_PERSON {
        return Err(AppError::Conflict(format!(
            "You already have {MAX_GRANTS_PER_PERSON} connected applications. Disconnect one in Settings, then approve this request again."
        )));
    }
    // The dead consents of this client are replaced by this one. Its live consents, such as those of another installation of the
    // client, are never touched (milestone M7-0S, item 2). A refused approval removes nothing: the transaction is not committed.
    sqlx::query(AssertSqlSafe(format!(
        "DELETE FROM oauth_grants AS g WHERE g.user_id = $1 AND g.client_id = $3 AND NOT ({LIVE_GRANT})"
    )))
    .bind(actor.user_id)
    .bind(now)
    .bind(pending.client_id.as_str())
    .execute(&mut *tx)
    .await?;
    let grant_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO oauth_grants (id, user_id, client_id, client_host, client_name, scopes, created_at, expires_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(grant_id)
    .bind(actor.user_id)
    .bind(pending.client_id.as_str())
    .bind(pending.client_host.as_str())
    .bind(pending.client_name.as_deref())
    .bind(pending.scopes.clone())
    .bind(now)
    .bind(now + Duration::days(GRANT_LIFETIME_DAYS))
    .execute(&mut *tx)
    .await?;
    let code = tokens::generate(TokenKind::Code);
    sqlx::query(
        "INSERT INTO oauth_codes (id, code_hash, grant_id, client_id, redirect_uri, code_challenge, created_at, expires_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(Uuid::now_v7())
    .bind(tokens::hash(&code))
    .bind(grant_id)
    .bind(pending.client_id.as_str())
    .bind(pending.redirect_uri.as_str())
    .bind(pending.code_challenge.as_str())
    .bind(now)
    .bind(now + Duration::seconds(CODE_LIFETIME_SECONDS))
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE oauth_requests SET decided_at = $2, decision = 'approved' WHERE id = $1")
        .bind(pending.id)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    let redirect_to = answer_location(
        &pending.redirect_uri,
        &[("code", code.as_str())],
        pending.state.as_deref(),
        issuer,
    )?;
    Ok(OAuthDecision { redirect_to })
}

/// `POST /api/v1/oauth/requests/{id}/deny` (milestone M5-A): denies a pending request. Nothing is granted. The answer is the redirect URI
/// with `error=access_denied`, `state` and `iss`. Staff with a session only.
pub async fn deny(
    db: &PgPool,
    actor: &Actor,
    request_id: &str,
    binding: Option<&str>,
    issuer: &str,
    now: DateTime<Utc>,
) -> Result<OAuthDecision, AppError> {
    actor.require_session()?;
    actor.require_staff()?;
    let mut tx = db.begin().await?;
    let pending = lock_pending(&mut tx, request_id, binding, now).await?;
    sqlx::query("UPDATE oauth_requests SET decided_at = $2, decision = 'denied' WHERE id = $1")
        .bind(pending.id)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    let redirect_to = answer_location(
        &pending.redirect_uri,
        &[
            ("error", "access_denied"),
            ("error_description", "The person denied the request."),
        ],
        pending.state.as_deref(),
        issuer,
    )?;
    Ok(OAuthDecision { redirect_to })
}

/// The pending request of `request_id`, locked until the transaction ends. `not_found` when it is unknown, expired or decided, or when
/// the browser of `binding` did not start it.
async fn lock_pending(
    conn: &mut PgConnection,
    request_id: &str,
    binding: Option<&str>,
    now: DateTime<Utc>,
) -> Result<Pending, AppError> {
    sqlx::query_as::<_, Pending>(
        "SELECT id, client_id, client_host, client_name, redirect_uri, scopes, code_challenge, state \
         FROM oauth_requests \
         WHERE request_hash = $1 AND binding_hash = $2 AND decided_at IS NULL AND expires_at > $3 \
         FOR UPDATE",
    )
    .bind(tokens::hash(request_id))
    .bind(bound(binding)?)
    .bind(now)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(AppError::NotFound)
}

/// The stored hash of a request's binding: the one the browser of the request sends back in its cookie. Without it, the request is
/// `not_found` (milestone M5, review finding 2), so a link that another browser started is of no use to this one.
fn bound(binding: Option<&str>) -> Result<String, AppError> {
    binding.map(tokens::hash).ok_or(AppError::NotFound)
}

/// The redirect URI with `pairs` added to its query, then `state` when the request had one, then `iss` (RFC 9207). Any query the redirect
/// URI already has is kept. A stored redirect URI was parsed when the request was stored, so it parses again here.
fn answer_location(
    redirect: &str,
    pairs: &[(&str, &str)],
    state: Option<&str>,
    issuer: &str,
) -> Result<String, AppError> {
    let mut url = Url::parse(redirect).map_err(|err| {
        AppError::Internal(format!("a stored redirect URI does not parse: {err}"))
    })?;
    {
        let mut query = url.query_pairs_mut();
        for (key, value) in pairs {
            query.append_pair(key, value);
        }
        if let Some(state) = state {
            query.append_pair("state", state);
        }
        query.append_pair("iss", issuer);
    }
    Ok(url.to_string())
}

/// The scopes of a request, or `None` when it asks for one this server does not grant. `mcp` is always granted, first.
fn requested_scopes(raw: Option<&str>) -> Option<Vec<String>> {
    let mut scopes = vec![SCOPE_MCP.to_owned()];
    for name in raw.unwrap_or_default().split_whitespace() {
        match name {
            SCOPE_MCP => {}
            SCOPE_OFFLINE_ACCESS => {
                if !scopes.iter().any(|scope| scope == SCOPE_OFFLINE_ACCESS) {
                    scopes.push(SCOPE_OFFLINE_ACCESS.to_owned());
                }
            }
            _ => return None,
        }
    }
    Some(scopes)
}

/// The value of a parameter that the request names exactly once. A missing or repeated parameter is `None`.
pub(crate) fn single<'a>(query: &'a [(String, String)], name: &str) -> Option<&'a str> {
    let mut values = query
        .iter()
        .filter(|(key, _)| key == name)
        .map(|(_, value)| value.as_str());
    let first = values.next()?;
    values.next().is_none().then_some(first)
}

/// Whether some parameter name appears more than once. RFC 6749 section 3.1 forbids a repeated parameter. One pass with a set, so
/// that a long form costs what its length costs (milestone M5, review finding 1).
pub(crate) fn repeated_name(query: &[(String, String)]) -> bool {
    let mut seen = std::collections::HashSet::with_capacity(query.len());
    query.iter().any(|(name, _)| !seen.insert(name.as_str()))
}

/// A PKCE S256 challenge: the base64url text of a SHA-256 digest, 43 characters (RFC 7636, section 4.2).
fn is_valid_challenge(raw: &str) -> bool {
    raw.len() == 43
        && raw
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// A `state` the request may carry: visible ASCII (RFC 6749, appendix A.5), at most [`STATE_MAX_CHARS`] characters.
fn is_valid_state(raw: &str) -> bool {
    raw.len() <= STATE_MAX_CHARS && raw.bytes().all(|byte| (0x20..=0x7e).contains(&byte))
}

/// The row of a request that the consent page shows.
#[derive(sqlx::FromRow)]
struct ConsentRow {
    client_host: String,
    client_name: Option<String>,
    redirect_host: String,
    redirect_loopback: bool,
    scopes: Vec<String>,
    expires_at: DateTime<Utc>,
}

/// The pending request that a decision reads, locked.
#[derive(sqlx::FromRow)]
struct Pending {
    id: Uuid,
    client_id: String,
    client_host: String,
    client_name: Option<String>,
    redirect_uri: String,
    scopes: Vec<String>,
    code_challenge: String,
    state: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect()
    }

    #[test]
    fn a_parameter_counts_only_when_it_is_named_once() {
        let pairs = query(&[("state", "a"), ("scope", "mcp"), ("state", "b")]);

        assert_eq!(single(&pairs, "state"), None, "repeated");
        assert_eq!(single(&pairs, "scope"), Some("mcp"));
        assert_eq!(single(&pairs, "resource"), None, "missing");
        assert!(repeated_name(&pairs));
        assert!(!repeated_name(&query(&[("a", "1"), ("b", "2")])));
    }

    #[test]
    fn a_repeated_name_is_found_in_one_pass_over_a_long_form() {
        // 20,000 names: a check that compares every pair with every later one needs about 2 x 10^8 comparisons, and this one
        // takes a few milliseconds. The bound is a second, so the quadratic check fails it.
        let names: Vec<(String, String)> = (0..20_000)
            .map(|index| (format!("n{index}"), String::new()))
            .collect();
        let started = std::time::Instant::now();
        let repeated_found = repeated_name(&names);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(1),
            "the check took {:?}",
            started.elapsed()
        );
        assert!(!repeated_found, "every name is distinct");

        let mut repeated = names;
        repeated.push(("n7".to_owned(), String::new()));
        assert!(repeated_name(&repeated), "a name that comes back is found");
    }

    #[test]
    fn mcp_is_always_granted_and_offline_access_only_when_asked() {
        assert_eq!(requested_scopes(None), Some(vec!["mcp".to_owned()]));
        assert_eq!(requested_scopes(Some("  ")), Some(vec!["mcp".to_owned()]));
        assert_eq!(
            requested_scopes(Some("offline_access mcp offline_access")),
            Some(vec!["mcp".to_owned(), "offline_access".to_owned()])
        );
        assert_eq!(
            requested_scopes(Some("mcp admin")),
            None,
            "an unknown scope"
        );
    }

    #[test]
    fn a_challenge_is_43_base64url_characters_and_a_state_is_visible_ascii() {
        let challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
        assert!(is_valid_challenge(challenge));
        assert!(!is_valid_challenge("short"));
        assert!(
            !is_valid_challenge(&format!("{challenge}+")),
            "not base64url"
        );
        assert!(!is_valid_challenge(&challenge.replace('E', "=")));

        assert!(is_valid_state("xyz 123 ~!"));
        assert!(is_valid_state(""));
        assert!(!is_valid_state("tab\there"));
        assert!(!is_valid_state("\u{e9}t\u{e9}"), "not ASCII");
        assert!(!is_valid_state(&"s".repeat(STATE_MAX_CHARS + 1)));
    }

    #[test]
    fn an_answer_keeps_the_query_of_the_redirect_and_adds_state_and_iss() {
        let location = answer_location(
            "http://localhost:4000/callback?from=cli",
            &[("error", "access_denied")],
            Some("a b&c"),
            "https://desk.example",
        )
        .expect("the redirect parses");

        let url = Url::parse(&location).expect("a URL");
        let pairs: Vec<(String, String)> = url
            .query_pairs()
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect();
        assert_eq!(
            pairs,
            [
                ("from".to_owned(), "cli".to_owned()),
                ("error".to_owned(), "access_denied".to_owned()),
                ("state".to_owned(), "a b&c".to_owned()),
                ("iss".to_owned(), "https://desk.example".to_owned()),
            ],
            "the state comes back unchanged, encoded, and iss is always there"
        );
    }
}
