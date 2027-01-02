//! The `/tickets` endpoints of milestone M3 (SPEC section 3). Each handler reads its input and calls `domain::tickets` or
//! `domain::ticket_messages`, which decide what the caller may see and do.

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
        tasks::{AssigneeFilter, TaskDto},
        ticket_messages::{
            self, CreateTicketMessage, MessageAnswer, MessageListAnswer, TicketMessageDto,
            UpdateTicketMessage,
        },
        ticket_solutions::{self, AnswerSolution},
        tickets::{
            self, CreateTicket, CreateTicketTask, SimilarTicketList, TicketAnswer, TicketFilter,
            TicketKind, TicketListAnswer, TicketPriority, TicketSort, TicketStatus, UpdateTicket,
        },
    },
    error::AppError,
    http::{
        count_client_write,
        extract::{ApiJson, ApiQuery, resource_id},
    },
};

/// Query of `GET /tickets`. The repeatable `status` is read from the raw pairs in [`list`], because a struct field takes one
/// value only.
#[derive(Debug, Clone, Deserialize)]
pub struct TicketQuery {
    pub project: Option<String>,
    pub kind: Option<TicketKind>,
    pub priority: Option<TicketPriority>,
    pub q: Option<String>,
    pub unread: Option<bool>,
    pub client_id: Option<Uuid>,
    pub assignee: Option<String>,
    pub sort: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

/// `GET /tickets`.
pub async fn list(
    State(state): State<AppState>,
    actor: Actor,
    ApiQuery(query): ApiQuery<TicketQuery>,
    ApiQuery(pairs): ApiQuery<Vec<(String, String)>>,
) -> Result<Json<TicketListAnswer>, AppError> {
    let page = Page::new(query.limit, query.offset)?;
    let mut statuses = Vec::new();
    for (name, value) in pairs {
        if name == "status" {
            statuses.push(TicketStatus::parse(&value)?);
        }
    }
    let filter = TicketFilter {
        statuses,
        kind: query.kind,
        priority: query.priority,
        project: query.project,
        q: query.q,
        unread: query.unread,
        client_id: query.client_id,
        assignee: query
            .assignee
            .as_deref()
            .map(AssigneeFilter::parse)
            .transpose()?,
        sort: query
            .sort
            .as_deref()
            .map(TicketSort::parse)
            .transpose()?
            .unwrap_or_default(),
    };
    Ok(Json(tickets::list(&state.db, &actor, filter, page).await?))
}

/// `POST /tickets`. Answers 201 with the new ticket, as the caller sees it.
pub async fn create(
    State(state): State<AppState>,
    actor: Actor,
    ApiJson(body): ApiJson<CreateTicket>,
) -> Result<(StatusCode, Json<TicketAnswer>), AppError> {
    count_client_write(&state, &actor)?;
    let ticket = tickets::create(&state.db, &actor, body, Utc::now()).await?;
    Ok((StatusCode::CREATED, Json(ticket)))
}

/// Query of `GET /tickets/similar`: the title the client is writing, and the client that staff search in.
#[derive(Debug, Clone, Deserialize)]
pub struct SimilarQuery {
    pub title: Option<String>,
    pub client_id: Option<Uuid>,
}

/// `GET /tickets/similar` (milestone M3-B): up to five tickets of one client with a similar title, for the form.
pub async fn similar(
    State(state): State<AppState>,
    actor: Actor,
    ApiQuery(query): ApiQuery<SimilarQuery>,
) -> Result<Json<SimilarTicketList>, AppError> {
    let title = query.title.unwrap_or_default();
    Ok(Json(
        tickets::similar(&state.db, &actor, &title, query.client_id).await?,
    ))
}

/// `GET /tickets/{key}`.
pub async fn read(
    State(state): State<AppState>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<Json<TicketAnswer>, AppError> {
    Ok(Json(tickets::read(&state.db, &actor, &key).await?))
}

/// `PATCH /tickets/{key}`.
pub async fn update(
    State(state): State<AppState>,
    actor: Actor,
    Path(key): Path<String>,
    ApiJson(body): ApiJson<UpdateTicket>,
) -> Result<Json<TicketAnswer>, AppError> {
    Ok(Json(
        tickets::update(&state.db, &actor, &key, body, Utc::now()).await?,
    ))
}

/// `POST /tickets/{key}/tasks` (milestone M3-B): a task linked to the ticket. Staff only. Answers 201 with the task.
pub async fn create_task(
    State(state): State<AppState>,
    actor: Actor,
    Path(key): Path<String>,
    ApiJson(body): ApiJson<CreateTicketTask>,
) -> Result<(StatusCode, Json<TaskDto>), AppError> {
    let task = tickets::create_task(&state.db, &actor, &key, body, Utc::now()).await?;
    Ok((StatusCode::CREATED, Json(task)))
}

/// Query of `GET /tickets/{key}/messages`: the messages older than `before` (a message id), in a page of `limit` (milestone M4-0S,
/// item 6).
#[derive(Debug, Clone, Deserialize)]
pub struct MessagesQuery {
    pub before: Option<Uuid>,
    pub limit: Option<i64>,
}

/// `GET /tickets/{key}/messages`: one page of the messages older than `before`, oldest first, in the caller's shape.
pub async fn messages(
    State(state): State<AppState>,
    actor: Actor,
    Path(key): Path<String>,
    ApiQuery(query): ApiQuery<MessagesQuery>,
) -> Result<Json<MessageListAnswer>, AppError> {
    let page = tickets::messages(&state.db, &actor, &key, query.before, query.limit).await?;
    Ok(Json(page))
}

/// `POST /tickets/{key}/messages`. Answers 201 with the new message.
pub async fn add_message(
    State(state): State<AppState>,
    actor: Actor,
    Path(key): Path<String>,
    ApiJson(body): ApiJson<CreateTicketMessage>,
) -> Result<(StatusCode, Json<MessageAnswer>), AppError> {
    count_client_write(&state, &actor)?;
    let message = ticket_messages::add(&state.db, &actor, &key, body, Utc::now()).await?;
    Ok((StatusCode::CREATED, Json(message)))
}

/// `PATCH /tickets/{key}/messages/{id}`: the text of a draft.
pub async fn edit_message(
    State(state): State<AppState>,
    actor: Actor,
    Path((key, id)): Path<(String, String)>,
    ApiJson(body): ApiJson<UpdateTicketMessage>,
) -> Result<Json<TicketMessageDto>, AppError> {
    let id = resource_id(&id)?;
    Ok(Json(
        ticket_messages::edit_draft(&state.db, &actor, &key, id, body, Utc::now()).await?,
    ))
}

/// `POST /tickets/{key}/messages/{id}/send`: sends a draft.
pub async fn send_message(
    State(state): State<AppState>,
    actor: Actor,
    Path((key, id)): Path<(String, String)>,
) -> Result<Json<TicketMessageDto>, AppError> {
    let id = resource_id(&id)?;
    Ok(Json(
        ticket_messages::send_draft(&state.db, &actor, &key, id, Utc::now()).await?,
    ))
}

/// `DELETE /tickets/{key}/messages/{id}`: discards a draft. Answers 204.
pub async fn discard_message(
    State(state): State<AppState>,
    actor: Actor,
    Path((key, id)): Path<(String, String)>,
) -> Result<StatusCode, AppError> {
    let id = resource_id(&id)?;
    ticket_messages::discard_draft(
        &state.db,
        &state.config.data_dir,
        &actor,
        &key,
        id,
        Utc::now(),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /tickets/{key}/solutions/{id}/answer`: the client's answer to the version that message `id` offers (docs/solutions.md).
pub async fn answer_solution(
    State(state): State<AppState>,
    actor: Actor,
    Path((key, id)): Path<(String, String)>,
    ApiJson(body): ApiJson<AnswerSolution>,
) -> Result<Json<TicketAnswer>, AppError> {
    count_client_write(&state, &actor)?;
    let id = resource_id(&id)?;
    Ok(Json(
        ticket_solutions::answer(&state.db, &actor, &key, id, body, Utc::now()).await?,
    ))
}

/// `POST /tickets/{key}/solutions/{id}/release`: a person authorizes the release of an accepted version (docs/solutions.md).
pub async fn authorize_release(
    State(state): State<AppState>,
    actor: Actor,
    Path((key, id)): Path<(String, String)>,
) -> Result<Json<TicketAnswer>, AppError> {
    let id = resource_id(&id)?;
    Ok(Json(
        ticket_solutions::authorize_release(&state.db, &actor, &key, id, Utc::now()).await?,
    ))
}

/// `POST /tickets/{key}/read`: marks the ticket read for the caller. Answers 204.
pub async fn mark_read(
    State(state): State<AppState>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<StatusCode, AppError> {
    tickets::mark_read(&state.db, &actor, &key, Utc::now()).await?;
    Ok(StatusCode::NO_CONTENT)
}
