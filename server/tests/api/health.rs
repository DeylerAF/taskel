//! `GET /healthz` reports the database state with 200 or 503.

use std::time::Duration;

use axum::http::StatusCode;
use serde_json::json;
use sqlx::{PgPool, postgres::PgPoolOptions};

use crate::common::{app, app_with, get, send};

#[sqlx::test(migrations = "./migrations")]
async fn healthz_reports_ok_when_the_database_answers(pool: PgPool) {
    let reply = send(app(pool), get("/healthz")).await;

    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(
        reply.json(),
        json!({ "status": "ok", "version": env!("CARGO_PKG_VERSION"), "db": true })
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn healthz_shows_the_commit_of_the_build(pool: PgPool) {
    let commit = "0123456789abcdef0123456789abcdef01234567";
    let reply = send(
        app_with(pool, &[("TASKEL_COMMIT", commit)]),
        get("/healthz"),
    )
    .await;

    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.json()["commit"], commit);
}

#[tokio::test]
async fn healthz_returns_503_when_the_database_is_down() {
    // Nothing listens on port 1, so every connection attempt fails at once.
    let pool = PgPoolOptions::new()
        .acquire_timeout(Duration::from_millis(500))
        .connect_lazy("postgres://qdesk:qdesk_dev@127.0.0.1:1/taskel")
        .expect("the URL is well formed");

    let reply = send(app_with(pool, &[]), get("/healthz")).await;

    assert_eq!(reply.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        reply.json(),
        json!({ "status": "degraded", "version": env!("CARGO_PKG_VERSION"), "db": false })
    );
}
