//! The `/admin/model-connections` endpoints (milestone M6-S): administrators with a session, through `domain::model_connections`.
//! Each handler reads its input and calls the domain, which decides what the caller may do.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use chrono::Utc;

use crate::{
    AppState,
    actor::Actor,
    domain::model_connections::{
        self, ConnectionTest, CreateModelConnection, ModelConnectionDto, ModelConnectionList,
        UpdateModelConnection,
    },
    error::AppError,
    http::extract::{ApiJson, ApiQuery, PageQuery, resource_id},
};

/// `GET /admin/model-connections`.
pub async fn list(
    State(state): State<AppState>,
    actor: Actor,
    ApiQuery(query): ApiQuery<PageQuery>,
) -> Result<Json<ModelConnectionList>, AppError> {
    let page = query.page()?;
    Ok(Json(
        model_connections::list(&state.db, state.assistant_context(), &actor, page).await?,
    ))
}

/// `POST /admin/model-connections`. Answers 201 with the connection, never with its key.
pub async fn create(
    State(state): State<AppState>,
    actor: Actor,
    ApiJson(body): ApiJson<CreateModelConnection>,
) -> Result<(StatusCode, Json<ModelConnectionDto>), AppError> {
    let connection = model_connections::create(
        &state.db,
        state.assistant_context(),
        &actor,
        body,
        Utc::now(),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(connection)))
}

/// `PATCH /admin/model-connections/{id}`.
pub async fn update(
    State(state): State<AppState>,
    actor: Actor,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<UpdateModelConnection>,
) -> Result<Json<ModelConnectionDto>, AppError> {
    Ok(Json(
        model_connections::update(
            &state.db,
            state.assistant_context(),
            &actor,
            resource_id(&id)?,
            body,
            Utc::now(),
        )
        .await?,
    ))
}

/// `DELETE /admin/model-connections/{id}`. Answers 204.
pub async fn remove(
    State(state): State<AppState>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    model_connections::remove(&state.db, &actor, resource_id(&id)?, Utc::now()).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /admin/model-connections/{id}/test`: one request to the provider, classified.
pub async fn test(
    State(state): State<AppState>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<Json<ConnectionTest>, AppError> {
    Ok(Json(
        model_connections::test(
            &state.db,
            state.assistant_context(),
            &state.providers,
            &state.connection_tests,
            &actor,
            resource_id(&id)?,
            Utc::now(),
        )
        .await?,
    ))
}
