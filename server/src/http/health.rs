//! `GET /healthz`: liveness of the server and of the database. Infrastructure, not part of the generated API.

use axum::{
    Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;

use crate::{AppState, domain::health};

/// Body of `/healthz`: `{"status":"ok","version":"…","db":true}`. `degraded` and `db: false` come with 503.
#[derive(Debug, Serialize)]
pub struct HealthResponse {
    pub status: &'static str,
    pub version: &'static str,
    pub db: bool,
}

/// Reports 200 when the database answers, and 503 when it does not.
pub async fn healthz(State(state): State<AppState>) -> Response {
    let db = health::database_reachable(&state.db).await;
    let (status, label) = if db {
        (StatusCode::OK, "ok")
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, "degraded")
    };
    let body = HealthResponse {
        status: label,
        version: env!("CARGO_PKG_VERSION"),
        db,
    };
    (status, Json(body)).into_response()
}
