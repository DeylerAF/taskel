//! The `/profiles` endpoints (docs/permissions.md): what the people of the team may do. Each handler reads its input and calls
//! `domain::profiles`, which decides what the caller may do.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use chrono::Utc;

use crate::{
    AppState,
    actor::Actor,
    domain::profiles::{self, CreateProfile, ProfileDto, ProfileList, UpdateProfile},
    error::AppError,
    http::extract::{ApiJson, resource_id},
};

/// `GET /profiles`.
pub async fn list(
    State(state): State<AppState>,
    actor: Actor,
) -> Result<Json<ProfileList>, AppError> {
    Ok(Json(profiles::list(&state.db, &actor).await?))
}

/// `POST /profiles`. Answers 201.
pub async fn create(
    State(state): State<AppState>,
    actor: Actor,
    ApiJson(body): ApiJson<CreateProfile>,
) -> Result<(StatusCode, Json<ProfileDto>), AppError> {
    let profile = profiles::create(&state.db, &actor, body, Utc::now()).await?;
    Ok((StatusCode::CREATED, Json(profile)))
}

/// `PATCH /profiles/{id}`.
pub async fn update(
    State(state): State<AppState>,
    actor: Actor,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<UpdateProfile>,
) -> Result<Json<ProfileDto>, AppError> {
    Ok(Json(
        profiles::update(&state.db, &actor, resource_id(&id)?, body, Utc::now()).await?,
    ))
}

/// `DELETE /profiles/{id}`. Answers 204.
pub async fn delete(
    State(state): State<AppState>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    profiles::delete(&state.db, &actor, resource_id(&id)?, Utc::now()).await?;
    Ok(StatusCode::NO_CONTENT)
}
