//! The report endpoints of milestone M4-A (docs/milestones/M4-dashboard.md, API). Each handler reads the query and calls
//! `domain::reports`, which decides who may read and computes every figure. Staff only.

use axum::{
    Json,
    extract::State,
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
};
use chrono::Utc;

use crate::{
    AppState,
    actor::Actor,
    domain::reports::{
        self, SummaryDto, SummaryQuery, TaskReportDto, TasksQuery, TicketReportDto, TicketsQuery,
        TimeCsvQuery, TimeQuery, TimeReportDto,
    },
    error::AppError,
    http::extract::ApiQuery,
};

/// `GET /reports/summary`: the range, and the project, client and person filters of the team, task and ticket figures.
pub async fn summary(
    State(state): State<AppState>,
    actor: Actor,
    ApiQuery(query): ApiQuery<SummaryQuery>,
) -> Result<Json<SummaryDto>, AppError> {
    Ok(Json(
        reports::summary(&state.db, &actor, query, Utc::now()).await?,
    ))
}

/// `GET /reports/time`.
pub async fn time(
    State(state): State<AppState>,
    actor: Actor,
    ApiQuery(query): ApiQuery<TimeQuery>,
) -> Result<Json<TimeReportDto>, AppError> {
    Ok(Json(
        reports::time(&state.db, &actor, query, Utc::now()).await?,
    ))
}

/// `GET /reports/time.csv`: one row per entry, as a CSV attachment. Answers `Cache-Control: private, no-store`, because the
/// file holds the times of other people. One export runs at a time for each user (milestone M6-0S, item 4): a second one while the
/// first runs answers `rate_limited`.
pub async fn time_csv(
    State(state): State<AppState>,
    actor: Actor,
    ApiQuery(query): ApiQuery<TimeCsvQuery>,
) -> Result<Response, AppError> {
    let _export = state
        .exports
        .try_start(actor.user_id)
        .ok_or(AppError::RateLimited {
            retry_after_secs: 1,
        })?;
    let file = reports::time_csv(&state.db, &actor, query, Utc::now()).await?;
    let disposition = HeaderValue::from_str(&format!("attachment; filename=\"{}\"", file.name))
        .map_err(|err| AppError::Internal(err.to_string()))?;
    let mut response = file.body.into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/csv; charset=utf-8"),
    );
    headers.insert(header::CONTENT_DISPOSITION, disposition);
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    Ok(response)
}

/// `GET /reports/tasks`.
pub async fn tasks(
    State(state): State<AppState>,
    actor: Actor,
    ApiQuery(query): ApiQuery<TasksQuery>,
) -> Result<Json<TaskReportDto>, AppError> {
    Ok(Json(
        reports::tasks(&state.db, &actor, query, Utc::now()).await?,
    ))
}

/// `GET /reports/tickets`.
pub async fn tickets(
    State(state): State<AppState>,
    actor: Actor,
    ApiQuery(query): ApiQuery<TicketsQuery>,
) -> Result<Json<TicketReportDto>, AppError> {
    Ok(Json(
        reports::tickets(&state.db, &actor, query, Utc::now()).await?,
    ))
}
