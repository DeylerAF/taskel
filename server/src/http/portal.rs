//! The portal endpoints: what a client user needs to file a ticket (milestone M3-B; the rules are in `domain::projects`) and
//! the counters of the portal home (milestone M4-A; the rules are in `domain::reports`).

use axum::{Json, extract::State};
use chrono::Utc;

use crate::{
    AppState,
    actor::Actor,
    domain::{
        projects::{self, PortalProjectList},
        reports::{self, PortalSummaryDto},
    },
    error::AppError,
    http::extract::{ApiQuery, PageQuery},
};

/// `GET /portal/projects`: the active projects of the caller's client, by name. Staff get `forbidden`.
pub async fn list(
    State(state): State<AppState>,
    actor: Actor,
    ApiQuery(query): ApiQuery<PageQuery>,
) -> Result<Json<PortalProjectList>, AppError> {
    let page = query.page()?;
    Ok(Json(projects::portal_list(&state.db, &actor, page).await?))
}

/// `GET /portal/summary`: the counters of the caller's client. Staff get `forbidden`.
pub async fn summary(
    State(state): State<AppState>,
    actor: Actor,
) -> Result<Json<PortalSummaryDto>, AppError> {
    Ok(Json(
        reports::portal_summary(&state.db, &actor, Utc::now()).await?,
    ))
}
