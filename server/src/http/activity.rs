//! `GET /activity`: the activity log of milestone M1. Staff only; the domain decides, the handler only reads the filters.

use axum::{Json, extract::State};
use serde::Deserialize;
use uuid::Uuid;

use crate::{
    AppState,
    actor::Actor,
    domain::{
        activity::{self, ActivityList, Filter},
        common::{Page, Via},
    },
    error::AppError,
    http::extract::ApiQuery,
};

/// Query of `GET /activity`. Every filter is optional and they combine with AND.
#[derive(Debug, Clone, Deserialize)]
pub struct ActivityQuery {
    pub entity_type: Option<String>,
    pub entity_id: Option<Uuid>,
    pub actor_id: Option<Uuid>,
    pub via: Option<Via>,
    pub entity_key: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

/// `GET /activity`.
pub async fn list(
    State(state): State<AppState>,
    actor: Actor,
    ApiQuery(query): ApiQuery<ActivityQuery>,
) -> Result<Json<ActivityList>, AppError> {
    let page = Page::new(query.limit, query.offset)?;
    let filter = Filter {
        entity_type: query.entity_type,
        entity_id: query.entity_id,
        actor_id: query.actor_id,
        via: query.via,
        entity_key: query.entity_key,
    };
    Ok(Json(activity::list(&state.db, &actor, filter, page).await?))
}
