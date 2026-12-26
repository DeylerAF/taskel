//! The `/admin/agents` endpoints (docs/agents.md): administrators with a session, through `domain::agents`. Each handler reads its
//! input and calls the domain, which decides what the caller may do.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
};
use chrono::Utc;

use crate::{
    AppState,
    actor::Actor,
    domain::agents::{self, AgentDto, AgentList, CreateAgent, IssueAgentToken, UpdateAgent},
    error::AppError,
    http::{
        NO_STORE,
        extract::{ApiJson, ApiQuery, PageQuery, resource_id},
    },
};

/// `GET /admin/agents`.
pub async fn list(
    State(state): State<AppState>,
    actor: Actor,
    ApiQuery(query): ApiQuery<PageQuery>,
) -> Result<Json<AgentList>, AppError> {
    let page = query.page()?;
    Ok(Json(
        agents::list(&state.db, &actor, page, Utc::now()).await?,
    ))
}

/// `POST /admin/agents`. Answers 201 with the agent and its token, which no other answer holds.
pub async fn create(
    State(state): State<AppState>,
    actor: Actor,
    ApiJson(body): ApiJson<CreateAgent>,
) -> Result<impl IntoResponse, AppError> {
    let created = agents::create(&state.db, &actor, body, Utc::now()).await?;
    Ok((StatusCode::CREATED, NO_STORE, Json(created)))
}

/// `PATCH /admin/agents/{id}`.
pub async fn update(
    State(state): State<AppState>,
    actor: Actor,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<UpdateAgent>,
) -> Result<Json<AgentDto>, AppError> {
    Ok(Json(
        agents::update(&state.db, &actor, resource_id(&id)?, body, Utc::now()).await?,
    ))
}

/// `POST /admin/agents/{id}/token`: a new token, which replaces the one the agent had. Answers 201 with it, this once.
pub async fn new_token(
    State(state): State<AppState>,
    actor: Actor,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<IssueAgentToken>,
) -> Result<impl IntoResponse, AppError> {
    let created = agents::new_token(&state.db, &actor, resource_id(&id)?, body, Utc::now()).await?;
    Ok((StatusCode::CREATED, NO_STORE, Json(created)))
}

/// `DELETE /admin/agents/{id}/token`. Answers 204.
pub async fn revoke_token(
    State(state): State<AppState>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    agents::revoke_token(&state.db, &actor, resource_id(&id)?, Utc::now()).await?;
    Ok(StatusCode::NO_CONTENT)
}
