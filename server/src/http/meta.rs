//! `GET /api/v1/meta`: server name, version and feature flags.

use axum::{Json, extract::State};

use crate::{
    AppState,
    domain::{
        assistant,
        meta::{MetaDto, describe},
    },
};

/// Returns [`MetaDto`] for the running server. A database that cannot answer shows the assistant as off: the database's own
/// state is `/healthz`, and the failure is logged, never returned.
pub async fn meta(State(state): State<AppState>) -> Json<MetaDto> {
    let enabled = match assistant::configured(&state.db, state.assistant_context()).await {
        Ok(enabled) => enabled,
        Err(err) => {
            tracing::warn!(error = ?err, "cannot read the assistant settings for the meta answer");
            false
        }
    };
    Json(describe(enabled))
}
