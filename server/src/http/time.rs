//! The `/timer` and `/time-entries` endpoints of milestone M2. Each handler reads its input and calls `domain::time`, which
//! decides what the caller may do.

use std::collections::BTreeMap;

use axum::{
    Json,
    body::Bytes,
    extract::{Path, State},
    http::StatusCode,
};
use chrono::{NaiveDate, Utc};
use serde::Deserialize;

use crate::{
    AppState,
    actor::Actor,
    domain::{
        common::Page,
        time::{
            self, CreateTimeEntry, EntryFilter, OwnerFilter, StartTimer, StopTimer, TimeEntryDto,
            TimeEntryList, UpdateTimeEntry,
        },
    },
    error::AppError,
    http::extract::{ApiJson, ApiQuery},
};

/// Query of `GET /time-entries`. `user_id` takes `me` (the default), `all` or a team member's id.
#[derive(Debug, Clone, Deserialize)]
pub struct TimeQuery {
    pub user_id: Option<String>,
    pub project: Option<String>,
    pub task: Option<String>,
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

/// `GET /timer`: the caller's running timer, or null.
pub async fn current(
    State(state): State<AppState>,
    actor: Actor,
) -> Result<Json<Option<TimeEntryDto>>, AppError> {
    Ok(Json(time::current(&state.db, &actor).await?))
}

/// `POST /timer/start`. Answers 201 with the new timer.
pub async fn start(
    State(state): State<AppState>,
    actor: Actor,
    ApiJson(body): ApiJson<StartTimer>,
) -> Result<(StatusCode, Json<TimeEntryDto>), AppError> {
    let entry = time::start(&state.db, &actor, body, Utc::now()).await?;
    Ok((StatusCode::CREATED, Json(entry)))
}

/// `POST /timer/stop`. The body is optional: an empty one stops the timer and keeps its note.
pub async fn stop(
    State(state): State<AppState>,
    actor: Actor,
    body: Bytes,
) -> Result<Json<TimeEntryDto>, AppError> {
    let body = stop_body(&body)?;
    Ok(Json(time::stop(&state.db, &actor, body, Utc::now()).await?))
}

/// The body of `POST /timer/stop`: nothing, or only whitespace, means no note. Any other text that is not that object is
/// `validation`, as every other body is.
fn stop_body(raw: &[u8]) -> Result<StopTimer, AppError> {
    if raw.iter().all(u8::is_ascii_whitespace) {
        return Ok(StopTimer::default());
    }
    serde_json::from_slice(raw).map_err(|_| AppError::Validation(BTreeMap::new()))
}

/// `GET /time-entries`.
pub async fn list(
    State(state): State<AppState>,
    actor: Actor,
    ApiQuery(query): ApiQuery<TimeQuery>,
) -> Result<Json<TimeEntryList>, AppError> {
    let page = Page::new(query.limit, query.offset)?;
    let filter = EntryFilter {
        owner: query
            .user_id
            .as_deref()
            .map(OwnerFilter::parse)
            .transpose()?
            .unwrap_or_default(),
        project: query.project,
        task: query.task,
        from: query.from,
        to: query.to,
    };
    Ok(Json(time::list(&state.db, &actor, filter, page).await?))
}

/// `POST /time-entries`. Answers 201 with the new entry.
pub async fn log(
    State(state): State<AppState>,
    actor: Actor,
    ApiJson(body): ApiJson<CreateTimeEntry>,
) -> Result<(StatusCode, Json<TimeEntryDto>), AppError> {
    let entry = time::log(&state.db, &actor, body, Utc::now()).await?;
    Ok((StatusCode::CREATED, Json(entry)))
}

/// `PATCH /time-entries/{id}`. Answers 204, as the milestone table says; the entry is read again with the list.
pub async fn update(
    State(state): State<AppState>,
    actor: Actor,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<UpdateTimeEntry>,
) -> Result<StatusCode, AppError> {
    time::update(&state.db, &actor, &id, body, Utc::now()).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `DELETE /time-entries/{id}`. Answers 204.
pub async fn delete(
    State(state): State<AppState>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    time::delete(&state.db, &actor, &id, Utc::now()).await?;
    Ok(StatusCode::NO_CONTENT)
}
