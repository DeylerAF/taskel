//! HTTP adapters of the OAuth flow (milestone M5-A): the three metadata documents, `GET /oauth/authorize`, and the consent endpoints
//! under `/api/v1`. The handlers are thin: the rules are in `domain::oauth_requests`. Every address in a document comes from the
//! configuration, never from the `Host` header. A document holds nothing that is not public, so any origin may read it.

use std::{convert::Infallible, net::SocketAddr};

use axum::{
    Json, Router,
    body::Bytes,
    extract::{ConnectInfo, FromRequestParts, Path, RawQuery, State},
    http::{HeaderMap, HeaderValue, StatusCode, header, request::Parts},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use chrono::Utc;
use serde_json::{Value, json};
use url::form_urlencoded;

use crate::{
    AppError, AppState,
    actor::Actor,
    domain::{
        oauth_clients,
        oauth_grants::{self, OAuthGrantList},
        oauth_requests::{
            self, MAX_PARAMETERS, OAuthDecision, OAuthRequestDto, Outcome, PageError,
            REQUEST_LIFETIME_MINUTES, SCOPE_MCP, SCOPE_OFFLINE_ACCESS,
        },
        oauth_tokens::{self, Refusal, TokenAnswer, TokenFailure},
    },
    http::{
        NO_STORE,
        extract::{ApiQuery, PageQuery, resource_id},
    },
    oauth,
};

/// The cookie that binds a consent request to the browser that started it (milestone M5, review finding 2). The consent endpoints read it,
/// and nothing else does. Under https its name has the `__Host-` prefix, so a browser keeps it only when it is `Secure`, has `Path=/` and
/// no `Domain`: no other host, not even one of the same parent domain, can set a cookie of that name for this one (review finding 3).
const BINDING_COOKIE_SECURE: &str = "__Host-qd_oauth_request";

/// The binding cookie's name on plain http, where the prefix cannot be used (a development server): its path is the consent endpoints.
const BINDING_COOKIE_PLAIN: &str = "qd_oauth_request";

/// The only path the plain binding cookie is sent to: the consent endpoints, under `/api/v1`.
const BINDING_PATH: &str = "/api/v1/oauth/requests";

/// The header through which a reverse proxy on this machine names the address of the client (see `oauth::source_key`).
const FORWARDED_FOR: &str = "x-forwarded-for";

/// The source of a request, for the OAuth limits (milestone M5, review finding 1): `oauth::source_key` of the address of the connection
/// that `serve` records and of its `X-Forwarded-For` header. A request without a connection address counts as `oauth::UNKNOWN_SOURCE`.
pub struct Source(pub String);

impl<S> FromRequestParts<S> for Source
where
    S: Send + Sync,
{
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        let peer = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|connection| connection.0.ip());
        let forwarded = parts
            .headers
            .get(FORWARDED_FOR)
            .and_then(|value| value.to_str().ok());
        Ok(Self(oauth::source_key(peer, forwarded)))
    }
}

/// The name of the binding cookie of an issuer: the prefixed one when the issuer is https (the same test as the `Secure` attribute).
fn binding_cookie_name(public_url: &str) -> &'static str {
    if public_url.starts_with("https://") {
        BINDING_COOKIE_SECURE
    } else {
        BINDING_COOKIE_PLAIN
    }
}

/// The routes outside `/api`: the metadata documents, `GET /oauth/authorize`, the token endpoint and the revocation (RFC 7009).
pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/.well-known/oauth-protected-resource/mcp",
            get(protected_resource),
        )
        .route(
            "/.well-known/oauth-protected-resource",
            get(protected_resource),
        )
        .route(
            "/.well-known/oauth-authorization-server",
            get(authorization_server),
        )
        .route("/oauth/authorize", get(authorize))
        .route("/oauth/token", post(token))
        .route("/oauth/revoke", post(revoke))
}

/// `GET /.well-known/oauth-protected-resource/mcp` and `GET /.well-known/oauth-protected-resource` (RFC 9728): the MCP endpoint, and
/// the one authorization server that issues its tokens.
pub async fn protected_resource(State(state): State<AppState>) -> Response {
    let issuer = state.config.public_url.as_str();
    public_document(json!({
        "resource": oauth::resource(issuer),
        "authorization_servers": [issuer],
        "bearer_methods_supported": ["header"],
        "scopes_supported": [SCOPE_MCP, SCOPE_OFFLINE_ACCESS],
        "resource_name": "Taskel",
    }))
}

/// `GET /.well-known/oauth-authorization-server` (RFC 8414). It names no registration endpoint: a client is identified by its
/// metadata document, and the server registers nothing.
pub async fn authorization_server(State(state): State<AppState>) -> Response {
    let issuer = state.config.public_url.as_str();
    public_document(json!({
        "issuer": issuer,
        "authorization_endpoint": format!("{issuer}/oauth/authorize"),
        "token_endpoint": format!("{issuer}/oauth/token"),
        "revocation_endpoint": format!("{issuer}/oauth/revoke"),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"],
        "client_id_metadata_document_supported": true,
        "scopes_supported": [SCOPE_MCP, SCOPE_OFFLINE_ACCESS],
        "authorization_response_iss_parameter_supported": true,
    }))
}

/// A metadata document: JSON, readable from any origin (the metadata is public, and carries no credential).
fn public_document(document: Value) -> Response {
    (
        [(
            header::ACCESS_CONTROL_ALLOW_ORIGIN,
            HeaderValue::from_static("*"),
        )],
        Json(document),
    )
        .into_response()
}

/// `GET /oauth/authorize` (milestone M5-A). A valid request is stored and the browser goes to the consent page. A request whose client
/// or redirect URI is not valid gets a plain page and no redirect. Any other refusal goes back to the client with the error, its
/// `state` and `iss`.
pub async fn authorize(
    State(state): State<AppState>,
    source: Source,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let english = prefers_english(&headers);
    let raw = query.unwrap_or_default();
    // Refused before its parameters are read: a long query costs one pass over its bytes (milestone M5, review finding 1). Nothing is
    // known of the client then, so the answer is a page, and the page says why.
    if too_many_pairs(raw.as_bytes()) {
        return Ok(plain_page(PageError::TooManyParameters, None, english));
    }
    let pairs: Vec<(String, String)> = form_urlencoded::parse(raw.as_bytes())
        .into_owned()
        .collect();
    let origins = oauth_requests::Origins {
        issuer: &state.config.public_url,
        web: &state.config.web_url,
    };
    let outcome = oauth_requests::authorize(
        &state.oauth_db,
        &state.client_metadata,
        &state.oauth_limits,
        origins,
        &pairs,
        &source.0,
        Utc::now(),
    )
    .await?;
    match outcome {
        Outcome::Consent { location, binding } => found_consent(
            &location,
            &binding,
            state.config.public_url.starts_with("https://"),
        ),
        Outcome::Back(location) => found(&location),
        Outcome::Page(error) => Ok(plain_page(error, client_host(&pairs).as_deref(), english)),
    }
}

/// `POST /oauth/token` (milestone M5-B, RFC 6749 section 4.1.3 and 6). The body is form-encoded and nothing else is read. A grant
/// answers 200 with the token fields. Every answer carries `Cache-Control: no-store`; a refusal is 400 with the RFC 6749 section 5.2
/// JSON, and a failure of the server is 500 with `server_error`.
pub async fn token(
    State(state): State<AppState>,
    source: Source,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let form = match form_fields(&headers, &body) {
        Ok(form) => form,
        Err(refusal) => return refusal_response(refusal),
    };
    match oauth_tokens::token(
        &state.oauth_db,
        &state.oauth_limits,
        &form,
        &state.config.public_url,
        &source.0,
        Utc::now(),
    )
    .await
    {
        Ok(answer) => token_answer(&answer),
        Err(failure) => failure_response(failure),
    }
}

/// `POST /oauth/revoke` (milestone M5-B, RFC 7009): revokes the grant of the token it is given. It answers 200 for every well-formed
/// request, whether or not the token was known; a form without `token` is a refusal.
pub async fn revoke(
    State(state): State<AppState>,
    source: Source,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let form = match form_fields(&headers, &body) {
        Ok(form) => form,
        Err(refusal) => return refusal_response(refusal),
    };
    match oauth_tokens::revoke(
        &state.oauth_db,
        &state.oauth_limits,
        &form,
        &source.0,
        Utc::now(),
    )
    .await
    {
        Ok(()) => (StatusCode::OK, NO_STORE).into_response(),
        Err(failure) => failure_response(failure),
    }
}

/// `GET /api/v1/oauth/grants` (milestone M5-B): the caller's connected applications. Staff with a session only.
pub async fn grants(
    State(state): State<AppState>,
    actor: Actor,
    ApiQuery(query): ApiQuery<PageQuery>,
) -> Result<Json<OAuthGrantList>, AppError> {
    let page = query.page()?;
    Ok(Json(
        oauth_grants::list(&state.db, &actor, page, Utc::now()).await?,
    ))
}

/// `DELETE /api/v1/oauth/grants/{id}` (milestone M5-B): disconnects one of the caller's applications. Staff with a session only.
pub async fn disconnect(
    State(state): State<AppState>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    oauth_grants::disconnect(&state.db, &actor, resource_id(&id)?, Utc::now()).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /api/v1/oauth/requests/{id}` (milestone M5-A): the pending request for the consent page. Staff with a session only, and the
/// browser that started the request only (its binding cookie, milestone M5 review finding 2).
pub async fn consent_request(
    State(state): State<AppState>,
    actor: Actor,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, AppError> {
    let binding = binding_of(&headers, binding_cookie_name(&state.config.public_url));
    let request: OAuthRequestDto =
        oauth_requests::consent(&state.db, &actor, &id, binding.as_deref(), Utc::now()).await?;
    Ok((StatusCode::OK, NO_STORE, Json(request)))
}

/// `POST /api/v1/oauth/requests/{id}/approve` (milestone M5-A). The answer names the redirect with the code, so it is never cached.
pub async fn approve(
    State(state): State<AppState>,
    actor: Actor,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, AppError> {
    let binding = binding_of(&headers, binding_cookie_name(&state.config.public_url));
    let decision: OAuthDecision = oauth_requests::approve(
        &state.db,
        &actor,
        &id,
        binding.as_deref(),
        &state.config.public_url,
        Utc::now(),
    )
    .await?;
    Ok((StatusCode::OK, NO_STORE, Json(decision)))
}

/// `POST /api/v1/oauth/requests/{id}/deny` (milestone M5-A).
pub async fn deny(
    State(state): State<AppState>,
    actor: Actor,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, AppError> {
    let binding = binding_of(&headers, binding_cookie_name(&state.config.public_url));
    let decision: OAuthDecision = oauth_requests::deny(
        &state.db,
        &actor,
        &id,
        binding.as_deref(),
        &state.config.public_url,
        Utc::now(),
    )
    .await?;
    Ok((StatusCode::OK, NO_STORE, Json(decision)))
}

/// The fields of a form-encoded body, in their order. A body of any other media type is not read (RFC 6749, section 4.1.3), and a body
/// with more parameters than a request may carry is refused before it is parsed (milestone M5, review finding 1).
fn form_fields(headers: &HeaderMap, body: &[u8]) -> Result<Vec<(String, String)>, Refusal> {
    let media = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok());
    let essence = media
        .and_then(|media| media.split(';').next())
        .map(str::trim);
    if !essence
        .is_some_and(|essence| essence.eq_ignore_ascii_case("application/x-www-form-urlencoded"))
    {
        return Err(Refusal {
            code: "invalid_request",
            description: "The request must be form-encoded (application/x-www-form-urlencoded)."
                .to_owned(),
        });
    }
    if too_many_pairs(body) {
        return Err(Refusal {
            code: "invalid_request",
            description: "The request has too many parameters.".to_owned(),
        });
    }
    Ok(form_urlencoded::parse(body).into_owned().collect())
}

/// Whether a query or a form has as many separators as a request may have parameters. The separators are counted before the text is
/// parsed, so a long request costs one pass over its bytes (milestone M5, review finding 1). A request of `MAX_PARAMETERS` parameters
/// has one separator fewer than that.
fn too_many_pairs(raw: &[u8]) -> bool {
    raw.iter().filter(|byte| **byte == b'&').count() >= MAX_PARAMETERS
}

/// The answer of a grant: the token fields, never cached.
fn token_answer(answer: &TokenAnswer) -> Response {
    (StatusCode::OK, NO_STORE, Json(answer)).into_response()
}

/// The answer of a failed token request or revocation: a refusal is the RFC 6749 JSON with 400, a client that asks too often gets 429
/// with `Retry-After` (milestone M5, review findings 3 and 4), and a failure of the server is logged and answered as `server_error`,
/// without what went wrong. The 429 carries an RFC 6749 section 5.2 code, `invalid_request`: that section names no code for a limit, and
/// the checklist of the connectors asks for the RFC codes only (review finding 6).
fn failure_response(failure: TokenFailure) -> Response {
    match failure {
        TokenFailure::Refused(refusal) => refusal_response(refusal),
        TokenFailure::Limited { retry_after_secs } => {
            let mut response = (
                StatusCode::TOO_MANY_REQUESTS,
                NO_STORE,
                Json(json!({
                    "error": "invalid_request",
                    "error_description": "The application has sent too many requests. Try again in a minute.",
                })),
            )
                .into_response();
            if let Ok(retry) = HeaderValue::from_str(&retry_after_secs.to_string()) {
                response.headers_mut().insert(header::RETRY_AFTER, retry);
            }
            response
        }
        TokenFailure::Failed(error) => {
            tracing::error!(%error, "the token endpoint failed");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                NO_STORE,
                Json(json!({ "error": "server_error" })),
            )
                .into_response()
        }
    }
}

/// A refusal in the form of RFC 6749, section 5.2: the code and its description, status 400, never cached.
fn refusal_response(refusal: Refusal) -> Response {
    (
        StatusCode::BAD_REQUEST,
        NO_STORE,
        Json(json!({
            "error": refusal.code,
            "error_description": refusal.description,
        })),
    )
        .into_response()
}

/// A `302 Found` to `location`, never cached: every address of the flow carries a request id or a code.
fn found(location: &str) -> Result<Response, AppError> {
    let value = HeaderValue::from_str(location).map_err(|err| {
        AppError::Internal(format!("a redirect address is not a header value: {err}"))
    })?;
    Ok((StatusCode::FOUND, [(header::LOCATION, value)], NO_STORE).into_response())
}

/// The `302 Found` of a stored request: to the consent page, with the binding cookie (milestone M5, review finding 2). The cookie is
/// HttpOnly and SameSite=Lax and lives as long as the request does. Under https it is the `__Host-` cookie: `Secure`, `Path=/` and no
/// `Domain` (review finding 3). On plain http it is sent only to the consent endpoints.
fn found_consent(location: &str, binding: &str, secure: bool) -> Result<Response, AppError> {
    let value = HeaderValue::from_str(location).map_err(|err| {
        AppError::Internal(format!("a redirect address is not a header value: {err}"))
    })?;
    let max_age = REQUEST_LIFETIME_MINUTES * 60;
    let cookie = if secure {
        format!(
            "{BINDING_COOKIE_SECURE}={binding}; Path=/; Max-Age={max_age}; HttpOnly; SameSite=Lax; Secure"
        )
    } else {
        format!(
            "{BINDING_COOKIE_PLAIN}={binding}; Path={BINDING_PATH}; Max-Age={max_age}; HttpOnly; SameSite=Lax"
        )
    };
    let cookie = HeaderValue::from_str(&cookie)
        .map_err(|err| AppError::Internal(format!("a cookie is not a header value: {err}")))?;
    Ok((
        StatusCode::FOUND,
        [(header::LOCATION, value), (header::SET_COOKIE, cookie)],
        NO_STORE,
    )
        .into_response())
}

/// The binding that the browser sends back in the cookie `name`, when it sends exactly one (milestone M5, review findings 2 and 3). A
/// cookie of another name is not read. Two cookies of that name carry two bindings, one of them possibly set by another host of the
/// parent domain: neither is trusted, so the request is `not_found` (the binding is `None`).
fn binding_of(headers: &HeaderMap, name: &str) -> Option<String> {
    let mut found = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| {
            let (cookie, value) = pair.trim().split_once('=')?;
            (cookie == name && !value.is_empty()).then_some(value)
        });
    let first = found.next()?;
    found.next().is_none().then(|| first.to_owned())
}

/// The plain page of a refused request (milestone M5-A): the reason, in Spanish or in English as the browser asks, and the host of the
/// client when its `client_id` is an address. The page runs no script. Every value on it is escaped, because the client chose it.
fn plain_page(error: PageError, client: Option<&str>, english: bool) -> Response {
    let (status, reason) = match (error, english) {
        (PageError::Malformed, false) => (
            StatusCode::BAD_REQUEST,
            "La solicitud no trae un identificador de aplicación ni una dirección de regreso válidos.",
        ),
        (PageError::Malformed, true) => (
            StatusCode::BAD_REQUEST,
            "The request has no valid application identifier or return address.",
        ),
        (PageError::Client, false) => (
            StatusCode::BAD_REQUEST,
            "No se pudo leer la ficha de la aplicación, o la ficha no es válida.",
        ),
        (PageError::Client, true) => (
            StatusCode::BAD_REQUEST,
            "The application's details could not be read, or they are not valid.",
        ),
        (PageError::Redirect, false) => (
            StatusCode::BAD_REQUEST,
            "La dirección de regreso no está registrada por la aplicación.",
        ),
        (PageError::Redirect, true) => (
            StatusCode::BAD_REQUEST,
            "The return address is not one the application registered.",
        ),
        (PageError::TooManyParameters, false) => (
            StatusCode::BAD_REQUEST,
            "La solicitud tiene demasiados parámetros.",
        ),
        (PageError::TooManyParameters, true) => (
            StatusCode::BAD_REQUEST,
            "The request has too many parameters.",
        ),
        (PageError::Unavailable { .. }, false) => (
            StatusCode::SERVICE_UNAVAILABLE,
            "Hay demasiadas consultas en curso. Inténtelo de nuevo en un minuto.",
        ),
        (PageError::Unavailable { .. }, true) => (
            StatusCode::SERVICE_UNAVAILABLE,
            "There are too many requests in progress. Try again in a minute.",
        ),
    };
    let (lang, title, application) = if english {
        (
            "en",
            "The application could not be connected",
            "Application:",
        )
    } else {
        ("es", "No se pudo conectar la aplicación", "Aplicación:")
    };
    let application_line = client
        .map(|host| format!("<p>{application} {}</p>", escape(host)))
        .unwrap_or_default();
    let body = format!(
        "<!doctype html><html lang=\"{lang}\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>Taskel</title>\
         <style>body{{font-family:system-ui,sans-serif;margin:0;padding:16px}}\
         main{{max-width:36rem;margin:48px auto}}</style>\
         </head><body><main><h1>{title}</h1><p>{reason}</p>{application_line}</main></body></html>"
    );
    let mut response = (status, Html(body)).into_response();
    if let PageError::Unavailable { retry_after_secs } = error
        && let Ok(retry) = HeaderValue::from_str(&retry_after_secs.to_string())
    {
        response.headers_mut().insert(header::RETRY_AFTER, retry);
    }
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        ),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// The host of the `client_id` that the browser sent, when it is an address the flow reads.
fn client_host(pairs: &[(String, String)]) -> Option<String> {
    let (_, client_id) = pairs.iter().find(|(name, _)| name == "client_id")?;
    oauth_clients::parse_client_id(client_id)
        .ok()?
        .host_str()
        .map(str::to_owned)
}

/// Whether the browser asks for English before anything else (its first `Accept-Language` language). Spanish is the default.
fn prefers_english(headers: &HeaderMap) -> bool {
    headers
        .get(header::ACCEPT_LANGUAGE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(',').next())
        .is_some_and(|tag| tag.trim().to_ascii_lowercase().starts_with("en"))
}

/// The text with the characters that HTML reads as markup replaced by their references.
fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            other => escaped.push(other),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_of_a_page_is_escaped_character_by_character() {
        assert_eq!(
            escape("<script>a(\"x\" & 'y')</script>"),
            "&lt;script&gt;a(&quot;x&quot; &amp; &#39;y&#39;)&lt;/script&gt;"
        );
        assert_eq!(escape("plain.example"), "plain.example");
    }

    #[test]
    fn the_client_host_comes_from_a_client_id_that_is_an_address() {
        let pairs = vec![(
            "client_id".to_owned(),
            "https://claude.example/oauth/metadata".to_owned(),
        )];
        assert_eq!(client_host(&pairs).as_deref(), Some("claude.example"));

        let not_an_address = vec![("client_id".to_owned(), "http://claude.example/m".to_owned())];
        assert_eq!(client_host(&not_an_address), None);
        assert_eq!(client_host(&[]), None);
    }

    #[test]
    fn a_page_is_english_only_when_the_browser_asks_for_english_first() {
        let mut headers = HeaderMap::new();
        assert!(!prefers_english(&headers), "Spanish is the default");
        headers.insert(
            header::ACCEPT_LANGUAGE,
            HeaderValue::from_static("en-US,en;q=0.9"),
        );
        assert!(prefers_english(&headers));
        headers.insert(
            header::ACCEPT_LANGUAGE,
            HeaderValue::from_static("es-ES,en;q=0.5"),
        );
        assert!(!prefers_english(&headers));
    }
}
