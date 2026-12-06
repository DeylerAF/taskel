//! The `/admin/assistant` endpoints (milestone M6-S) and the assistant's client endpoints (milestone M6-A). Each handler reads its input
//! and calls `domain::assistant`, `domain::assistant_session` or `domain::assistant_exchange`, which decide what the caller may do.
//! The message endpoint answers the exchange as a `text/event-stream` (its headers keep proxies from buffering it).

use std::{convert::Infallible, time::Duration};

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderName, StatusCode, header},
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
};
use chrono::Utc;
use futures_util::stream;
use tokio::sync::mpsc;

use crate::{
    AppState,
    actor::Actor,
    domain::{
        assistant::{
            self, AssistantSettingsDto, AssistantStatusDto, OpenAssistantSession,
            UpdateAssistantSettings,
        },
        assistant_exchange::{self, Emit, SendAssistantMessage},
        assistant_session::{self, AssistantSessionDto},
    },
    error::AppError,
    http::extract::{ApiJson, resource_id},
};

/// Events that may wait for the app before the exchange stops for them.
const EVENT_BUFFER: usize = 64;

/// How often the stream says that it is still there while the model thinks, so that no proxy closes it.
const KEEP_ALIVE: Duration = Duration::from_secs(15);

/// `GET /admin/assistant`.
pub async fn read(
    State(state): State<AppState>,
    actor: Actor,
) -> Result<Json<AssistantSettingsDto>, AppError> {
    Ok(Json(
        assistant::read(&state.db, state.assistant_context(), &actor, Utc::now()).await?,
    ))
}

/// `PUT /admin/assistant`.
pub async fn replace(
    State(state): State<AppState>,
    actor: Actor,
    ApiJson(body): ApiJson<UpdateAssistantSettings>,
) -> Result<Json<AssistantSettingsDto>, AppError> {
    Ok(Json(
        assistant::replace(
            &state.db,
            state.assistant_context(),
            &actor,
            body,
            Utc::now(),
        )
        .await?,
    ))
}

/// `GET /assistant/status`: whether the assistant is available to the caller, and why not.
pub async fn status(
    State(state): State<AppState>,
    actor: Actor,
) -> Result<Json<AssistantStatusDto>, AppError> {
    Ok(Json(
        assistant::client_status(&state.db, state.assistant_context(), &actor, Utc::now()).await?,
    ))
}

/// `POST /assistant/sessions`: opens a conversation that starts from the draft of the form.
pub async fn start(
    State(state): State<AppState>,
    actor: Actor,
    ApiJson(body): ApiJson<OpenAssistantSession>,
) -> Result<(StatusCode, Json<AssistantSessionDto>), AppError> {
    let session = assistant::open_session(
        &state.db,
        state.assistant_context(),
        &actor,
        body.draft,
        Utc::now(),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(session)))
}

/// `GET /assistant/sessions/{id}`: the session to restore the page: its draft and its visible transcript.
pub async fn read_session(
    State(state): State<AppState>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<Json<AssistantSessionDto>, AppError> {
    let id = resource_id(&id)?;
    let max_turns = i64::from(state.config.assistant.max_turns);
    Ok(Json(
        assistant_session::read(&state.db, &actor, id, max_turns, Utc::now()).await?,
    ))
}

/// `POST /assistant/sessions/{id}/messages`: one message of the user, answered as a `text/event-stream` of `text`, `draft`, `done`
/// and `error` events. The checks that come before the stream answer with their usual error, and the exchange runs in its own task,
/// which is abandoned when the app disconnects.
pub async fn message(
    State(state): State<AppState>,
    actor: Actor,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<SendAssistantMessage>,
) -> Result<Response, AppError> {
    let id = resource_id(&id)?;
    let started = assistant_exchange::begin(&state, &actor, id, body, Utc::now()).await?;
    let (sender, receiver) = mpsc::channel(EVENT_BUFFER);
    tokio::spawn(assistant_exchange::run(state.clone(), started, sender));
    let events = stream::unfold(receiver, |mut receiver| async move {
        let emit = receiver.recv().await?;
        Some((Ok::<Event, Infallible>(to_event(emit)), receiver))
    });
    let headers = [
        (header::CACHE_CONTROL, "no-store"),
        (HeaderName::from_static("x-accel-buffering"), "no"),
    ];
    Ok((
        headers,
        Sse::new(events).keep_alive(KeepAlive::new().interval(KEEP_ALIVE)),
    )
        .into_response())
}

/// The event of the stream for one item: its name, and its data as JSON.
fn to_event(emit: Emit) -> Event {
    let built = match emit {
        Emit::Text(data) => Event::default().event("text").json_data(data),
        Emit::Draft(data) => Event::default().event("draft").json_data(data),
        Emit::Done(data) => Event::default().event("done").json_data(data),
        Emit::Error(data) => Event::default().event("error").json_data(data),
    };
    built.unwrap_or_else(|_| {
        Event::default()
            .event("error")
            .data(r#"{"code":"internal"}"#)
    })
}
