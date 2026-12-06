//! The `/clients` endpoints of milestone M1. Each handler reads its input and calls `domain::clients`, which decides what
//! the caller may do.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use chrono::Utc;
use serde::Deserialize;

use crate::{
    AppState,
    actor::Actor,
    domain::{
        clients::{self, ClientDto, ClientFilter, ClientList, CreateClient, UpdateClient},
        common::Page,
    },
    error::AppError,
    http::extract::{ApiJson, ApiQuery, resource_id},
};

/// Query of `GET /clients`.
#[derive(Debug, Clone, Deserialize)]
pub struct ClientQuery {
    pub q: Option<String>,
    pub active: Option<bool>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

/// `GET /clients`.
pub async fn list(
    State(state): State<AppState>,
    actor: Actor,
    ApiQuery(query): ApiQuery<ClientQuery>,
) -> Result<Json<ClientList>, AppError> {
    let page = Page::new(query.limit, query.offset)?;
    let filter = ClientFilter {
        q: query.q,
        active: query.active,
    };
    Ok(Json(clients::list(&state.db, &actor, filter, page).await?))
}

/// `POST /clients`. Answers 201 with the new client.
pub async fn create(
    State(state): State<AppState>,
    actor: Actor,
    ApiJson(body): ApiJson<CreateClient>,
) -> Result<(StatusCode, Json<ClientDto>), AppError> {
    let client = clients::create(&state.db, &actor, body, Utc::now()).await?;
    Ok((StatusCode::CREATED, Json(client)))
}

/// `GET /clients/{id}`.
pub async fn read(
    State(state): State<AppState>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<Json<ClientDto>, AppError> {
    Ok(Json(
        clients::read(&state.db, &actor, resource_id(&id)?).await?,
    ))
}

/// `PATCH /clients/{id}`.
pub async fn update(
    State(state): State<AppState>,
    actor: Actor,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<UpdateClient>,
) -> Result<Json<ClientDto>, AppError> {
    Ok(Json(
        clients::update(&state.db, &actor, resource_id(&id)?, body, Utc::now()).await?,
    ))
}
