//! The `/projects` endpoints of milestone M2. Each handler reads its input and calls `domain::projects`, which decides what the
//! caller may do.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use chrono::Utc;
use serde::Deserialize;
use uuid::Uuid;

use crate::{
    AppState,
    actor::Actor,
    domain::{
        common::Page,
        projects::{self, CreateProject, ProjectDto, ProjectFilter, ProjectList, UpdateProject},
    },
    error::AppError,
    http::extract::{ApiJson, ApiQuery},
};

/// Query of `GET /projects`.
#[derive(Debug, Clone, Deserialize)]
pub struct ProjectQuery {
    pub q: Option<String>,
    pub client_id: Option<Uuid>,
    pub archived: Option<bool>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

/// `GET /projects`.
pub async fn list(
    State(state): State<AppState>,
    actor: Actor,
    ApiQuery(query): ApiQuery<ProjectQuery>,
) -> Result<Json<ProjectList>, AppError> {
    let page = Page::new(query.limit, query.offset)?;
    let filter = ProjectFilter {
        q: query.q,
        client_id: query.client_id,
        archived: query.archived,
    };
    Ok(Json(projects::list(&state.db, &actor, filter, page).await?))
}

/// `POST /projects`. Answers 201 with the new project.
pub async fn create(
    State(state): State<AppState>,
    actor: Actor,
    ApiJson(body): ApiJson<CreateProject>,
) -> Result<(StatusCode, Json<ProjectDto>), AppError> {
    let project = projects::create(&state.db, &actor, body, Utc::now()).await?;
    Ok((StatusCode::CREATED, Json(project)))
}

/// `GET /projects/{key}`.
pub async fn read(
    State(state): State<AppState>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<Json<ProjectDto>, AppError> {
    Ok(Json(projects::read(&state.db, &actor, &key).await?))
}

/// `PATCH /projects/{key}`.
pub async fn update(
    State(state): State<AppState>,
    actor: Actor,
    Path(key): Path<String>,
    ApiJson(body): ApiJson<UpdateProject>,
) -> Result<Json<ProjectDto>, AppError> {
    Ok(Json(
        projects::update(&state.db, &actor, &key, body, Utc::now()).await?,
    ))
}
