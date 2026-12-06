//! The `/tasks` endpoints of milestone M2. Each handler reads its input and calls `domain::tasks`, which decides what the caller
//! may do.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use chrono::{DateTime, NaiveDate, Utc};
use serde::Deserialize;
use uuid::Uuid;

use crate::{
    AppState,
    actor::Actor,
    domain::{
        common::Page,
        tasks::{
            self, AssigneeFilter, CreateTask, CreateTaskComment, TaskCommentDto, TaskCommentList,
            TaskDetailDto, TaskDto, TaskFilter, TaskKind, TaskList, TaskPriority, TaskSort,
            TaskStatus, UpdateTask,
        },
    },
    error::AppError,
    http::extract::{ApiJson, ApiQuery},
};

/// Query of `GET /tasks`. The repeatable `status` is read from the raw pairs in [`list`], because a struct field takes one
/// value only.
#[derive(Debug, Clone, Deserialize)]
pub struct TaskQuery {
    pub project: Option<String>,
    pub assignee: Option<String>,
    pub priority: Option<TaskPriority>,
    pub kind: Option<TaskKind>,
    pub q: Option<String>,
    pub due_before: Option<NaiveDate>,
    pub updated_since: Option<DateTime<Utc>>,
    pub sort: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

/// `GET /tasks`.
pub async fn list(
    State(state): State<AppState>,
    actor: Actor,
    ApiQuery(query): ApiQuery<TaskQuery>,
    ApiQuery(pairs): ApiQuery<Vec<(String, String)>>,
) -> Result<Json<TaskList>, AppError> {
    let page = Page::new(query.limit, query.offset)?;
    let mut statuses = Vec::new();
    for (name, value) in pairs {
        if name == "status" {
            statuses.push(TaskStatus::parse(&value)?);
        }
    }
    let filter = TaskFilter {
        project: query.project,
        statuses,
        assignee: query
            .assignee
            .as_deref()
            .map(AssigneeFilter::parse)
            .transpose()?,
        priority: query.priority,
        kind: query.kind,
        q: query.q,
        due_before: query.due_before,
        updated_since: query.updated_since,
        sort: query
            .sort
            .as_deref()
            .map(TaskSort::parse)
            .transpose()?
            .unwrap_or_default(),
    };
    Ok(Json(tasks::list(&state.db, &actor, filter, page).await?))
}

/// `POST /tasks`. Answers 201 with the new task.
pub async fn create(
    State(state): State<AppState>,
    actor: Actor,
    ApiJson(body): ApiJson<CreateTask>,
) -> Result<(StatusCode, Json<TaskDto>), AppError> {
    let task = tasks::create(&state.db, &actor, body, Utc::now()).await?;
    Ok((StatusCode::CREATED, Json(task)))
}

/// `GET /tasks/{key}`.
pub async fn read(
    State(state): State<AppState>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<Json<TaskDetailDto>, AppError> {
    Ok(Json(tasks::read(&state.db, &actor, &key).await?))
}

/// `PATCH /tasks/{key}`.
pub async fn update(
    State(state): State<AppState>,
    actor: Actor,
    Path(key): Path<String>,
    ApiJson(body): ApiJson<UpdateTask>,
) -> Result<Json<TaskDetailDto>, AppError> {
    Ok(Json(
        tasks::update(&state.db, &actor, &key, body, Utc::now()).await?,
    ))
}

/// Query of `GET /tasks/{key}/comments`: the comments older than `before` (a comment id), in a page of `limit` (milestone M4-0S,
/// item 6).
#[derive(Debug, Clone, Deserialize)]
pub struct CommentsQuery {
    pub before: Option<Uuid>,
    pub limit: Option<i64>,
}

/// `GET /tasks/{key}/comments`: one page of the comments older than `before`, oldest first. Staff only.
pub async fn comments(
    State(state): State<AppState>,
    actor: Actor,
    Path(key): Path<String>,
    ApiQuery(query): ApiQuery<CommentsQuery>,
) -> Result<Json<TaskCommentList>, AppError> {
    let page = tasks::comments(&state.db, &actor, &key, query.before, query.limit).await?;
    Ok(Json(page))
}

/// `POST /tasks/{key}/comments`. Answers 201 with the new comment.
pub async fn comment(
    State(state): State<AppState>,
    actor: Actor,
    Path(key): Path<String>,
    ApiJson(body): ApiJson<CreateTaskComment>,
) -> Result<(StatusCode, Json<TaskCommentDto>), AppError> {
    let comment = tasks::comment(&state.db, &actor, &key, body, Utc::now()).await?;
    Ok((StatusCode::CREATED, Json(comment)))
}
