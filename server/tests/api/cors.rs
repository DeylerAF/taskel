//! CORS preflight: configured origins are allowed, every other origin is refused. Credentials are never allowed. The
//! headers the web app must read across origins (`Retry-After`) are listed as exposed.

use axum::{
    body::Body,
    http::{HeaderMap, Request, StatusCode, header},
};
use serde_json::json;
use sqlx::PgPool;

use crate::common::{app, preflight, send};

fn allowed_origin(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
        .and_then(|value| value.to_str().ok())
}

#[sqlx::test(migrations = "./migrations")]
async fn preflight_is_allowed_for_a_configured_origin(pool: PgPool) {
    let reply = send(
        app(pool),
        preflight("/api/v1/meta", "http://localhost:3000", "GET"),
    )
    .await;

    assert!(reply.status.is_success(), "status {}", reply.status);
    assert_eq!(
        allowed_origin(&reply.headers),
        Some("http://localhost:3000")
    );
    assert!(
        reply
            .headers
            .get(header::ACCESS_CONTROL_ALLOW_CREDENTIALS)
            .is_none(),
        "credentials must not be allowed"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn preflight_is_allowed_for_the_desktop_origin(pool: PgPool) {
    let reply = send(
        app(pool),
        preflight("/api/v1/meta", "tauri://localhost", "GET"),
    )
    .await;

    assert_eq!(allowed_origin(&reply.headers), Some("tauri://localhost"));
}

#[sqlx::test(migrations = "./migrations")]
async fn preflight_is_refused_for_another_origin(pool: PgPool) {
    let reply = send(
        app(pool),
        preflight("/api/v1/meta", "https://evil.example", "GET"),
    )
    .await;

    assert_eq!(allowed_origin(&reply.headers), None);
}

/// A refused sign-in says how long to wait in `Retry-After`. A page on a configured origin can read that header only when
/// the answer lists it in `Access-Control-Expose-Headers` (milestone M2-0, carried over from M1).
#[sqlx::test(migrations = "./migrations")]
async fn retry_after_is_exposed_to_the_web_app(pool: PgPool) {
    let app = app(pool);
    let sign_in = |password: &str| {
        Request::builder()
            .method("POST")
            .uri("/api/v1/auth/login")
            .header(header::ORIGIN, "http://localhost:3000")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "email": "nobody@taskel.test", "password": password, "client": "web" })
                    .to_string(),
            ))
            .expect("the request is valid")
    };

    // Five failures are allowed in the window; the sixth attempt is refused with the wait.
    for _ in 0..5 {
        let failed = send(app.clone(), sign_in("a wrong password")).await;
        assert_eq!(failed.status, StatusCode::UNAUTHORIZED, "{}", failed.text());
    }
    let refused = send(app.clone(), sign_in("a wrong password")).await;
    assert_eq!(
        refused.status,
        StatusCode::TOO_MANY_REQUESTS,
        "{}",
        refused.text()
    );
    assert!(
        refused.header(header::RETRY_AFTER).is_some(),
        "the refusal says how long to wait"
    );
    let exposed = refused
        .header(header::ACCESS_CONTROL_EXPOSE_HEADERS)
        .unwrap_or_default()
        .to_ascii_lowercase();
    assert!(
        exposed.split(',').any(|name| name.trim() == "retry-after"),
        "Retry-After must be exposed to the web app, got {exposed:?}"
    );
}
