//! The `/auth` endpoints of milestone M1. Each handler reads its input, calls the domain and answers JSON. Credential
//! endpoints (tokens, sessions, password) need a session; the domain checks that, and the handlers check it before they
//! parse an id, so a personal token always gets `forbidden` there.

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    response::IntoResponse,
};
use chrono::Utc;

use crate::{
    AppState,
    actor::Actor,
    domain::{
        api_tokens::{self, ApiTokenList, CreateToken, CreatedToken},
        auth::{self, ChangePassword, LoginRequest, MeDto, UpdateMe},
        invites::{self, AcceptInvite, InviteInfo, LookupInvite},
        sessions::{self, SessionList},
        users::UserDto,
    },
    error::AppError,
    http::{
        NO_STORE,
        extract::{ApiJson, ApiQuery, PageQuery, resource_id},
    },
};

/// The `User-Agent` header of the request, if it has one.
fn user_agent(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
}

/// `POST /auth/login` (public). The answer carries a session token, so it is never cached.
pub async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiJson(body): ApiJson<LoginRequest>,
) -> Result<impl IntoResponse, AppError> {
    let agent = user_agent(&headers);
    let reply = auth::login(
        &state.db,
        &state.limiter,
        body,
        agent.as_deref(),
        Utc::now(),
    )
    .await?;
    Ok((NO_STORE, Json(reply)))
}

/// `POST /auth/logout`.
pub async fn logout(State(state): State<AppState>, actor: Actor) -> Result<StatusCode, AppError> {
    auth::logout(&state.db, &actor, Utc::now()).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /auth/me`.
pub async fn me(State(state): State<AppState>, actor: Actor) -> Result<Json<MeDto>, AppError> {
    Ok(Json(auth::me(&state.db, &actor).await?))
}

/// `PATCH /auth/me`.
pub async fn update_me(
    State(state): State<AppState>,
    actor: Actor,
    ApiJson(body): ApiJson<UpdateMe>,
) -> Result<Json<UserDto>, AppError> {
    Ok(Json(
        auth::update_profile(&state.db, &actor, body, Utc::now()).await?,
    ))
}

/// `POST /auth/password`.
pub async fn change_password(
    State(state): State<AppState>,
    actor: Actor,
    ApiJson(body): ApiJson<ChangePassword>,
) -> Result<StatusCode, AppError> {
    auth::change_password(&state.db, &state.limiter, &actor, body, Utc::now()).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /auth/sessions`.
pub async fn list_sessions(
    State(state): State<AppState>,
    actor: Actor,
    ApiQuery(query): ApiQuery<PageQuery>,
) -> Result<Json<SessionList>, AppError> {
    actor.require_session()?;
    let page = query.page()?;
    Ok(Json(
        sessions::list(&state.db, &actor, page, Utc::now()).await?,
    ))
}

/// `DELETE /auth/sessions/{id}`.
pub async fn revoke_session(
    State(state): State<AppState>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    actor.require_session()?;
    sessions::revoke(&state.db, &actor, resource_id(&id)?, Utc::now()).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /auth/tokens`.
pub async fn list_tokens(
    State(state): State<AppState>,
    actor: Actor,
    ApiQuery(query): ApiQuery<PageQuery>,
) -> Result<Json<ApiTokenList>, AppError> {
    actor.require_session()?;
    let page = query.page()?;
    Ok(Json(api_tokens::list(&state.db, &actor, page).await?))
}

/// `POST /auth/tokens`. Answers 201 with the token, which is shown only here and never cached.
pub async fn create_token(
    State(state): State<AppState>,
    actor: Actor,
    ApiJson(body): ApiJson<CreateToken>,
) -> Result<impl IntoResponse, AppError> {
    let created: CreatedToken = api_tokens::create(&state.db, &actor, body, Utc::now()).await?;
    Ok((StatusCode::CREATED, NO_STORE, Json(created)))
}

/// `DELETE /auth/tokens/{id}`.
pub async fn revoke_token(
    State(state): State<AppState>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    actor.require_session()?;
    api_tokens::revoke(&state.db, &actor, resource_id(&id)?, Utc::now()).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /auth/invites/lookup` (public).
pub async fn lookup_invite(
    State(state): State<AppState>,
    ApiJson(body): ApiJson<LookupInvite>,
) -> Result<Json<InviteInfo>, AppError> {
    Ok(Json(
        invites::lookup(&state.db, &body.token, Utc::now()).await?,
    ))
}

/// `POST /auth/invites/accept` (public). Signs the person in, so the answer carries a session token and is never cached.
pub async fn accept_invite(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiJson(body): ApiJson<AcceptInvite>,
) -> Result<impl IntoResponse, AppError> {
    let agent = user_agent(&headers);
    let reply = invites::accept(&state.db, body, agent.as_deref(), Utc::now()).await?;
    Ok((NO_STORE, Json(reply)))
}
