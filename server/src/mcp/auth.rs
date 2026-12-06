//! The bearer check of `/mcp`. It runs before the MCP SDK: a request without a valid token never reaches a tool, and its answer is
//! `401` with the challenge that MCP clients read (milestone M5, checklist item 1). A personal token and an OAuth access token are
//! accepted (milestone M5-B); a session is not.

use axum::{
    extract::{Request, State},
    http::{HeaderValue, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use chrono::Utc;

use crate::{
    AppState,
    auth::tokens,
    domain::{activity::CLIENT_LABEL_CHARS, auth, validation::without_control_characters},
    error::AppError,
    oauth,
};

/// Lets a request through only with a valid bearer token of the MCP endpoint, and puts its actor in the request extensions, where
/// the tools read it from the request parts.
pub async fn require_mcp_token(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    let presented = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(tokens::from_authorization)
        .map(str::to_owned);
    let Some(token) = presented else {
        return unauthorized(&state, false);
    };
    let user_agent_label = request
        .headers()
        .get(header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .and_then(client_label_of);

    match auth::authenticate_mcp(&state.db, &token, user_agent_label, Utc::now()).await {
        Ok(actor) => {
            request.extensions_mut().insert(actor);
            next.run(request).await
        }
        Err(AppError::Unauthorized) => unauthorized(&state, true),
        Err(error) => error.into_response(),
    }
}

/// A `401` with the JSON error envelope and the `WWW-Authenticate` challenge (RFC 6750, RFC 9728). Both forms name the metadata of the
/// protected resource, so that a client can start the sign-in. A token that was sent and is not valid also gets `error`, with its
/// `error_description`.
fn unauthorized(state: &AppState, token_sent: bool) -> Response {
    let metadata = oauth::protected_resource_metadata(&state.config.public_url);
    let challenge = if token_sent {
        format!(
            "Bearer error=\"invalid_token\", error_description=\"The bearer token is not valid.\", \
             resource_metadata=\"{metadata}\", scope=\"mcp\""
        )
    } else {
        format!("Bearer resource_metadata=\"{metadata}\", scope=\"mcp\"")
    };
    let mut response = AppError::Unauthorized.into_response();
    response.headers_mut().insert(
        header::WWW_AUTHENTICATE,
        HeaderValue::from_str(&challenge).unwrap_or(HeaderValue::from_static("Bearer")),
    );
    response
}

/// The client label of a text the client sent, its `User-Agent` or the name in `_meta`: without its control characters, trimmed,
/// and cut to [`CLIENT_LABEL_CHARS`] characters. `None` when nothing is left. The same rules apply to both sources, so no client
/// can label its calls with more text than the log keeps, and no label holds a NUL that PostgreSQL would refuse (milestone M4
/// security review, finding 2).
pub(super) fn client_label_of(raw: &str) -> Option<String> {
    let label: String = without_control_characters(raw)
        .trim()
        .chars()
        .take(CLIENT_LABEL_CHARS)
        .collect();
    (!label.is_empty()).then_some(label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_label_is_trimmed_cut_to_200_characters_and_absent_when_empty() {
        assert_eq!(
            client_label_of("  claude-code  ").as_deref(),
            Some("claude-code")
        );
        let long = client_label_of(&"x".repeat(5_000)).expect("a label");
        assert_eq!(long.chars().count(), CLIENT_LABEL_CHARS);
        assert_eq!(client_label_of("   "), None);
        assert_eq!(client_label_of(""), None);
    }

    #[test]
    fn a_label_loses_its_control_characters_and_is_absent_when_only_they_are_left() {
        assert_eq!(
            client_label_of("claude\0-code\u{7} ").as_deref(),
            Some("claude-code")
        );
        assert_eq!(client_label_of("\0\u{1b}  "), None);
    }
}
