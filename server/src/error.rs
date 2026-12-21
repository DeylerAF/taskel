//! Error types (SPEC section 3): [`AppError`] becomes the JSON error body of an HTTP response, and
//! [`StartupError`] reports why the server or a CLI command could not run.

use std::{collections::BTreeMap, path::PathBuf};

use axum::{
    Json,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde_json::json;

use crate::config::ConfigError;

/// An error returned by a handler. It renders as `{"error":{"code","message"}}`, and `fields` is added for
/// validation errors only.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("unauthorized")]
    Unauthorized,
    #[error("forbidden")]
    Forbidden,
    #[error("not found")]
    NotFound,
    /// The route exists, but not for this HTTP method.
    #[error("method not allowed")]
    MethodNotAllowed,
    #[error("conflict: {0}")]
    Conflict(String),
    /// Field name to message.
    #[error("validation failed")]
    Validation(BTreeMap<String, String>),
    /// The request body is over the limit of the server (`BODY_LIMIT_BYTES`).
    #[error("payload too large")]
    PayloadTooLarge,
    /// Too many failed logins for one e-mail address. `retry_after_secs` goes into the `Retry-After` header.
    #[error("rate limited")]
    RateLimited { retry_after_secs: u64 },
    /// The detail is written to the log only. The client gets a generic message.
    #[error("internal error: {0}")]
    Internal(String),
}

impl AppError {
    /// HTTP status and machine-readable code of the error.
    pub fn status_and_code(&self) -> (StatusCode, &'static str) {
        match self {
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, "unauthorized"),
            Self::Forbidden => (StatusCode::FORBIDDEN, "forbidden"),
            Self::NotFound => (StatusCode::NOT_FOUND, "not_found"),
            Self::MethodNotAllowed => (StatusCode::METHOD_NOT_ALLOWED, "method_not_allowed"),
            Self::Conflict(_) => (StatusCode::CONFLICT, "conflict"),
            Self::Validation(_) => (StatusCode::UNPROCESSABLE_ENTITY, "validation"),
            Self::PayloadTooLarge => (StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large"),
            Self::RateLimited { .. } => (StatusCode::TOO_MANY_REQUESTS, "rate_limited"),
            Self::Internal(_) => (StatusCode::INTERNAL_SERVER_ERROR, "internal"),
        }
    }

    /// A validation error about one field.
    pub fn field(name: &str, message: &str) -> Self {
        Self::Validation(BTreeMap::from([(name.to_owned(), message.to_owned())]))
    }

    /// The error in plain text for a command line: the fields and their messages for a validation error, the message
    /// for a conflict, and the usual text otherwise.
    pub fn describe(&self) -> String {
        match self {
            Self::Validation(fields) if !fields.is_empty() => fields
                .iter()
                .map(|(field, message)| format!("{field}: {message}"))
                .collect::<Vec<_>>()
                .join("; "),
            Self::Conflict(message) => message.clone(),
            other => other.to_string(),
        }
    }
}

impl From<sqlx::Error> for AppError {
    /// A database failure is an internal error. Its text is logged, never sent to the client.
    fn from(err: sqlx::Error) -> Self {
        Self::Internal(err.to_string())
    }
}

/// Maps a unique-constraint violation to `conflict` with `message`. Every other database failure is internal.
pub fn unique_violation(err: sqlx::Error, message: &str) -> AppError {
    match err.as_database_error() {
        Some(database) if database.is_unique_violation() => AppError::Conflict(message.to_owned()),
        _ => AppError::from(err),
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, code) = self.status_and_code();
        let message = match &self {
            Self::Unauthorized => "Authentication is required.".to_owned(),
            Self::Forbidden => "You do not have access to this resource.".to_owned(),
            Self::NotFound => "Not found.".to_owned(),
            Self::MethodNotAllowed => "This method is not allowed for this resource.".to_owned(),
            Self::Conflict(message) => message.clone(),
            Self::Validation(_) => "One or more fields are invalid.".to_owned(),
            Self::PayloadTooLarge => "The request body is too large.".to_owned(),
            Self::RateLimited { .. } => "Too many requests. Try again later.".to_owned(),
            Self::Internal(detail) => {
                tracing::error!(%detail, "internal error");
                "Internal server error.".to_owned()
            }
        };
        let mut error = json!({ "code": code, "message": message });
        if let Self::Validation(fields) = &self {
            error["fields"] = json!(fields);
        }
        let mut response = (status, Json(json!({ "error": error }))).into_response();
        if let Self::RateLimited { retry_after_secs } = self {
            // Whole seconds, as RFC 9110 allows; the limiter never reports less than one.
            if let Ok(value) = HeaderValue::from_str(&retry_after_secs.to_string()) {
                response.headers_mut().insert(header::RETRY_AFTER, value);
            }
        }
        response
    }
}

/// Gives the answers that axum and tower-http send without a body the JSON error envelope: 405 for a wrong method and
/// 413 for a body over the limit. The `Allow` header of a 405 is kept, as HTTP requires. Every other answer, JSON
/// errors included, passes through unchanged.
pub fn json_transport_errors(response: Response) -> Response {
    let is_json = response
        .headers()
        .get(header::CONTENT_TYPE)
        .is_some_and(|value| value.as_bytes().starts_with(b"application/json"));
    if is_json {
        return response;
    }
    match response.status() {
        StatusCode::METHOD_NOT_ALLOWED => {
            let mut replaced = AppError::MethodNotAllowed.into_response();
            if let Some(allow) = response.headers().get(header::ALLOW).cloned() {
                replaced.headers_mut().insert(header::ALLOW, allow);
            }
            replaced
        }
        StatusCode::PAYLOAD_TOO_LARGE => AppError::PayloadTooLarge.into_response(),
        _ => response,
    }
}

#[cfg(test)]
mod tests {
    use axum::body::{Body, to_bytes};
    use serde_json::Value;

    use super::*;

    async fn body_json(response: Response) -> Value {
        let bytes = to_bytes(response.into_body(), 4096)
            .await
            .expect("the body is small");
        serde_json::from_slice(&bytes).expect("the body is JSON")
    }

    #[tokio::test]
    async fn bodiless_405_becomes_the_json_error_and_keeps_allow() {
        let answer = Response::builder()
            .status(StatusCode::METHOD_NOT_ALLOWED)
            .header(header::ALLOW, "GET")
            .body(Body::empty())
            .expect("the response is valid");

        let reply = json_transport_errors(answer);

        assert_eq!(reply.status(), StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(
            reply
                .headers()
                .get(header::ALLOW)
                .and_then(|value| value.to_str().ok()),
            Some("GET")
        );
        assert_eq!(
            body_json(reply).await,
            json!({
                "error": {
                    "code": "method_not_allowed",
                    "message": "This method is not allowed for this resource."
                }
            })
        );
    }

    #[tokio::test]
    async fn bodiless_413_becomes_the_json_error() {
        let answer = Response::builder()
            .status(StatusCode::PAYLOAD_TOO_LARGE)
            .body(Body::empty())
            .expect("the response is valid");

        let reply = json_transport_errors(answer);

        assert_eq!(reply.status(), StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(body_json(reply).await["error"]["code"], "payload_too_large");
    }

    #[tokio::test]
    async fn other_answers_pass_through_unchanged() {
        let missing = Response::builder()
            .status(StatusCode::NOT_FOUND)
            .header(header::CONTENT_TYPE, "text/html")
            .body(Body::from("<title>Missing</title>"))
            .expect("the response is valid");
        let json_error = Response::builder()
            .status(StatusCode::METHOD_NOT_ALLOWED)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"error":{"code":"x"}}"#))
            .expect("the response is valid");

        let reply = json_transport_errors(missing);
        assert_eq!(reply.status(), StatusCode::NOT_FOUND);
        let bytes = to_bytes(reply.into_body(), 4096)
            .await
            .expect("the body is small");
        assert_eq!(&bytes[..], b"<title>Missing</title>");

        let reply = json_transport_errors(json_error);
        assert_eq!(reply.status(), StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(body_json(reply).await["error"]["code"], "x");
    }

    #[tokio::test]
    async fn rate_limited_answers_with_retry_after_and_the_envelope() {
        let reply = AppError::RateLimited {
            retry_after_secs: 42,
        }
        .into_response();

        assert_eq!(reply.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(
            reply
                .headers()
                .get(header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok()),
            Some("42")
        );
        assert_eq!(body_json(reply).await["error"]["code"], "rate_limited");
    }

    #[tokio::test]
    async fn validation_errors_carry_the_field_name() {
        let reply = AppError::field("email", "Enter a valid e-mail address.").into_response();

        assert_eq!(reply.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let body = body_json(reply).await;
        assert_eq!(body["error"]["code"], "validation");
        assert_eq!(
            body["error"]["fields"]["email"],
            "Enter a valid e-mail address."
        );
    }
}

/// Why the server or a CLI command could not start or run.
#[derive(Debug, thiserror::Error)]
pub enum StartupError {
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),
    #[error("another taskel server already serves this database; stop it before starting another")]
    DatabaseHeld,
    #[error("migration failed: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    #[error("cannot serve HTTP: {0}")]
    Io(#[from] std::io::Error),
    #[error("TASKEL_STATIC_DIR is not a directory: {}", .0.display())]
    StaticDir(PathBuf),
    /// The key file of the provider keys cannot be used, so the server does not start (milestone M6-S).
    #[error(transparent)]
    KeyFile(#[from] crate::secrets::KeyFileError),
    /// The operator's file of pinned OAuth clients cannot be used, so the server does not start (milestone M5-A).
    #[error(transparent)]
    KnownClients(#[from] crate::oauth::clients::KnownClientsError),
    /// The HTTP client of the webhook deliveries cannot be built: the TLS backend does not start.
    #[error("the HTTP client of the webhooks cannot be built: {0}")]
    WebhookClient(#[from] reqwest::Error),
}
