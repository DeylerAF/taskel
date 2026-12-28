//! `GET /healthz`: liveness of the server and of the database. Infrastructure, not part of the generated API.

use axum::{
    Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;

use crate::{AppState, domain::health};

/// Body of `/healthz`: `{"status":"ok","version":"…","commit":"…","db":true}`. `degraded` and `db: false` come with 503. `commit` is
/// there when the build says it (`TASKEL_COMMIT`): whoever deploys a version waits until it shows.
#[derive(Debug, Serialize)]
pub struct HealthResponse<'a> {
    pub status: &'static str,
    pub version: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit: Option<&'a str>,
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
        commit: state.config.commit.as_deref(),
        db,
    };
    (status, Json(body)).into_response()
}
