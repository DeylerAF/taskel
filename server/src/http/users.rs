//! The `/users` endpoints of milestone M1: staff and client accounts and their invitation links. Each handler reads its
//! input and calls `domain::users`, which decides what the caller may do.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
};
use chrono::Utc;
use serde::Deserialize;
use uuid::Uuid;

use crate::{
    AppState,
    actor::Actor,
    domain::{
        common::{Page, UserKind},
        users::{
            self, CreateUser, CreatedUser, InviteLink, UpdateUser, UserDto, UserFilter, UserList,
        },
    },
    error::AppError,
    http::{
        NO_STORE,
        extract::{ApiJson, ApiQuery, resource_id},
    },
};

/// Query of `GET /users`.
#[derive(Debug, Clone, Deserialize)]
pub struct UserQuery {
    pub kind: Option<UserKind>,
    pub client_id: Option<Uuid>,
    pub active: Option<bool>,
    pub q: Option<String>,
    /// `false` for people only, `true` for agents only (docs/agents.md).
    pub agent: Option<bool>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

/// `GET /users`.
pub async fn list(
    State(state): State<AppState>,
    actor: Actor,
    ApiQuery(query): ApiQuery<UserQuery>,
) -> Result<Json<UserList>, AppError> {
    let page = Page::new(query.limit, query.offset)?;
    let filter = UserFilter {
        kind: query.kind,
        client_id: query.client_id,
        active: query.active,
        q: query.q,
        agent: query.agent,
    };
    Ok(Json(users::list(&state.db, &actor, filter, page).await?))
}

/// `POST /users`. Answers 201 with the account and its invitation link, which is shown only here and never cached.
pub async fn create(
    State(state): State<AppState>,
    actor: Actor,
    ApiJson(body): ApiJson<CreateUser>,
) -> Result<impl IntoResponse, AppError> {
    let created: CreatedUser =
        users::create(&state.db, &actor, body, &state.config.web_url, Utc::now()).await?;
    Ok((StatusCode::CREATED, NO_STORE, Json(created)))
}

/// `GET /users/{id}`.
pub async fn read(
    State(state): State<AppState>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<Json<UserDto>, AppError> {
    Ok(Json(
        users::read(&state.db, &actor, resource_id(&id)?).await?,
    ))
}

/// `PATCH /users/{id}`.
pub async fn update(
    State(state): State<AppState>,
    actor: Actor,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<UpdateUser>,
) -> Result<Json<UserDto>, AppError> {
    Ok(Json(
        users::update(&state.db, &actor, resource_id(&id)?, body, Utc::now()).await?,
    ))
}

/// `POST /users/{id}/invite`. Issues a new link and cancels the earlier unused ones. The link is never cached.
pub async fn invite(
    State(state): State<AppState>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, AppError> {
    let link: InviteLink = users::invite(
        &state.db,
        &actor,
        resource_id(&id)?,
        &state.config.web_url,
        Utc::now(),
    )
    .await?;
    Ok((NO_STORE, Json(link)))
}
