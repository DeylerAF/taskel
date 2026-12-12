//! The exchange of the ticket assistant (milestone M6-A, docs/milestones/M6-assistant.md, "Rules of the assistant"): one message of the
//! user and everything up to the model turn that ends it, with the tool calls and their results. [`begin`] checks the caller, the
//! session, the text, the draft and the assistant, and takes the session's run slot, a slot of the server and the user's place in the
//! hourly limit. [`run`] talks to the provider, applies the tool's calls to the draft, sends what happens to the app over a channel, and
//! stores the exchange in one transaction when the answer completes. A failed exchange stores nothing, so a stored tool call always
//! has its result.
//!
//! The tokens are budgeted (milestone M6, security review): each model call reserves the worst case of every request it can send,
//! before the first one leaves, in the day's row, the user's row and the conversation's counts. The counts an answer reports are
//! recorded as they arrive, and the call settles when it ends, also when it is abandoned: a call whose request left without a complete
//! answer keeps its reservation as spent. A call that is dropped before it settles is settled by a drop guard, which repeats the
//! settlement until it commits.

use std::{collections::BTreeMap, fmt::Display, sync::Arc, time::Duration};

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool, types::Json};
use tokio::{
    sync::{OwnedSemaphorePermit, mpsc},
    time::Instant,
};
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    AppState,
    actor::Actor,
    assistant::{
        messages::{self, Endpoint, Request},
        prompt,
        providers::ProviderError,
        stream::{Event, Message, StopReason, ToolCall, Usage},
    },
    domain::{
        assistant::{self as settings, Effort},
        assistant_draft::{self, AssistantDraft},
        assistant_session::{self, AssistantSessionStatus},
        common::UserKind,
        model_connections::ModelProvider,
        validation,
    },
    error::AppError,
    secrets::ApiKey,
    state::RunSlot,
};

/// Most characters of one message of the user (milestone M6-A: the user's text is at most 4,000 characters).
pub const MAX_MESSAGE_CHARS: usize = 4_000;

/// Most time the upstream work of one exchange lasts, from its start to its stored answer, retries included (milestone M6-A: 180
/// seconds).
pub const EXCHANGE_LIMIT: Duration = Duration::from_secs(180);

/// Longest a send to the app waits for room in the channel (milestone M6, security review). Each send has its own limit, so an app
/// that takes its events keeps the exchange going, and one that stops reading holds a slot for this long at most.
pub const SEND_IDLE_LIMIT: Duration = Duration::from_secs(90);

/// Most bytes of the body of one model call (the messages, the system prompt and the tools). A token is never more than a byte, so
/// the body bounds the input tokens of the call, and the input of one exchange is bounded by this times its model calls (milestone M6,
/// security review).
pub const MAX_REQUEST_BYTES: usize = 512 * 1024;

/// Requests one model call can send: the client's three attempts and the retry of the binding error. The reservation of a call covers
/// all of them before the first one leaves, so a retry is charged like any other request (milestone M6, security review).
pub const REQUESTS_PER_CALL: i64 = 4;

/// Most tool calls that one turn runs. The rest are answered as tool errors and change nothing (milestone M6, security review).
pub const MAX_TOOL_CALLS_PER_TURN: usize = 8;

/// Most projects of the client that the first message of a session names to the model.
const PROJECT_LIMIT: i64 = 100;

/// The advisory lock that a serving process holds on its database (see [`claim_database`]).
const CLAIM_KEY: i64 = 6_180_339_887;

/// Body of `POST /assistant/sessions/{id}/messages`: the user's text, and the draft as the form holds it now.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct SendAssistantMessage {
    pub text: String,
    pub draft: AssistantDraft,
}

/// A piece of the answer, as it streams (`text`).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct TextEvent {
    pub text: String,
}

/// The draft after a change (`draft`): the whole draft, the fields that changed, and what is still missing.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct DraftEvent {
    pub draft: AssistantDraft,
    pub changed: Vec<String>,
    pub missing_required: Vec<String>,
    pub missing_recommended: Vec<String>,
}

/// The message that the exchange stored: its id and the text the model wrote in it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct DoneMessage {
    pub id: Uuid,
    pub text: String,
}

/// The exchange is stored (`done`), with what remains of the limits: the turns of the session and the messages of the hour.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct DoneEvent {
    pub message: DoneMessage,
    pub turns_left: i64,
    pub messages_left: i64,
}

/// Why an exchange ended without an answer. The code is the same whatever the wording, so the app can show its own sentence for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ExchangeCode {
    /// The provider refused the key, or the assistant is off now (no connection, a broken key, the budget).
    NotAvailable,
    /// The provider is busy, limits the requests or cannot be reached, also after the retries.
    Busy,
    /// The provider does not know the chosen model.
    ModelUnknown,
    /// The provider refused the request.
    ProviderRefused,
    /// The answer stopped before its end.
    Interrupted,
    /// The exchange, or one turn that sent nothing, took too long.
    Timeout,
    /// The model stopped because it reached the length of one answer. No tool of that turn ran.
    MaxTokens,
    /// The model declined to answer. No tool of that turn ran.
    Refusal,
    /// The model called the tool more times than the operator allows in one message.
    ToolLimit,
    /// The answer ended in a way the assistant does not handle.
    UnexpectedStop,
    /// The answer does not follow the Messages format.
    Protocol,
    /// The session takes no more messages: it made a ticket, it was closed, its connection is gone or it has spent its share.
    Closed,
    /// The conversation grew past what one request may carry ([`MAX_REQUEST_BYTES`]). A new conversation can go on.
    TooLong,
    /// The server failed for a reason of its own. Its details are logged, never sent.
    Internal,
}

impl ExchangeCode {
    /// Whether sending the same message again can succeed.
    pub const fn retryable(self) -> bool {
        matches!(
            self,
            Self::Busy
                | Self::Interrupted
                | Self::Timeout
                | Self::MaxTokens
                | Self::ToolLimit
                | Self::UnexpectedStop
                | Self::Protocol
                | Self::Internal
        )
    }

    /// The plain sentence that goes with the code, in English. The app shows its own sentence for each code.
    pub const fn sentence(self) -> &'static str {
        match self {
            Self::NotAvailable => {
                "The assistant is not available right now. Fill in the form by hand."
            }
            Self::Busy => "The assistant is busy. Send your message again in a few minutes.",
            Self::ModelUnknown => {
                "The configured model is unknown to the provider. An administrator must choose another model."
            }
            Self::ProviderRefused => {
                "The provider could not answer this conversation. Fill in the form by hand."
            }
            Self::Interrupted => "The answer was interrupted. Send your message again.",
            Self::Timeout => "The answer took too long. Send your message again.",
            Self::MaxTokens => "The answer was too long to finish. Ask for something shorter.",
            Self::Refusal => {
                "The assistant cannot answer this message. Rephrase it or fill in the form by hand."
            }
            Self::ToolLimit => {
                "The assistant could not finish updating the form. Send your message again."
            }
            Self::UnexpectedStop => "The answer stopped unexpectedly. Send your message again.",
            Self::Protocol => "The assistant's answer could not be read. Send your message again.",
            Self::Closed => "This conversation takes no more messages. Start a new one.",
            Self::TooLong => {
                "This conversation is too long for the assistant to continue. Start a new one, or fill in the form by hand."
            }
            Self::Internal => "Something went wrong on the server. Send your message again.",
        }
    }
}

/// The failure of an exchange (`error`): its code, its sentence and whether sending the message again can succeed.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ErrorEvent {
    pub code: ExchangeCode,
    pub message: String,
    pub retryable: bool,
}

/// One event for the app, in the order the exchange makes them.
#[derive(Debug, Clone, PartialEq)]
pub enum Emit {
    Text(TextEvent),
    Draft(DraftEvent),
    Done(DoneEvent),
    Error(ErrorEvent),
}

/// An exchange that [`begin`] accepted: everything [`run`] needs. It holds the session's run slot and a slot of the server until it is
/// dropped, so the next message of the session can start only after this one has ended.
pub struct Started {
    session_id: Uuid,
    client_id: Uuid,
    user_id: Uuid,
    /// The connection the conversation was opened with. Its reservations check that it still exists.
    connection_id: Uuid,
    user_key: String,
    provider: ModelProvider,
    model: String,
    effort: Effort,
    max_tokens: u32,
    max_tool_iterations: u32,
    max_turns: i64,
    user_messages: i64,
    /// The daily budget of the server, in tokens (`0` is refused before any turn).
    budget: i64,
    /// Tokens the conversation may spend, and tokens one user may spend in a day: the operator's settings (`TASKEL_ASSISTANT_SESSION_TOKENS`
    /// and `TASKEL_ASSISTANT_USER_DAILY_TOKENS`, milestone M5-0S, item 6).
    session_cap: i64,
    user_share: i64,
    key: ApiKey,
    base: String,
    /// The messages the session stored before this one, in order, as the provider receives them.
    history: Vec<Value>,
    /// The blocks of the new user message as they are stored: the context first (of the first message) and the user's text last. The
    /// draft is not among them: it goes in the newest message of each request only (milestone M6, security review).
    user_content: Vec<Value>,
    /// The draft the exchange starts from: the one the form holds now, checked.
    draft: AssistantDraft,
    _run: RunSlot,
    _slot: OwnedSemaphorePermit,
}

/// Why an exchange did not give an answer: it was abandoned because the app went away, or it ended with a code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Failure {
    Abandoned,
    Code(ExchangeCode),
}

impl From<ExchangeCode> for Failure {
    fn from(code: ExchangeCode) -> Self {
        Self::Code(code)
    }
}

/// A failure of the server's own: its details are logged here, and the app sees `internal`.
fn internal(error: impl Display) -> Failure {
    tracing::error!(%error, "the assistant could not use the database");
    Failure::Code(ExchangeCode::Internal)
}

/// One message of a stored turn, as the exchange writes it: its role, its blocks and, for an assistant turn, its tokens.
struct Stored {
    role: &'static str,
    content: Vec<Value>,
    usage: Option<Usage>,
}

/// The limits of one exchange: the upstream work ends at `deadline`, and each send to the app waits at most `idle` for room.
#[derive(Debug, Clone, Copy)]
struct Limits {
    deadline: Instant,
    idle: Duration,
}

/// Checks one message of a session and takes its place in the exchanges. The order of the checks: the caller is a client user with a
/// session (`forbidden`), the client has AI consent (`forbidden`), the session is the caller's (`not_found`), it is open and has turns
/// left (`conflict`), its connection still exists and reads (otherwise the session is closed, `conflict`), the text and the draft are
/// valid (`validation`), the assistant can answer now (`conflict`), no other message of the session runs (`conflict`), the server has a
/// free slot (`rate_limited`), and the user has places left in this hour (`rate_limited`).
pub async fn begin(
    state: &AppState,
    actor: &Actor,
    session_id: Uuid,
    input: SendAssistantMessage,
    now: DateTime<Utc>,
) -> Result<Started, AppError> {
    actor.require_session()?;
    if actor.kind != UserKind::Client {
        return Err(AppError::Forbidden);
    }
    let client_id = actor.client_id.ok_or(AppError::Forbidden)?;
    let ctx = state.assistant_context();
    let mut conn = state.db.acquire().await?;

    let consent: Option<bool> =
        sqlx::query_scalar("SELECT ai_enabled FROM clients WHERE id = $1 AND is_active")
            .bind(client_id)
            .fetch_optional(&mut *conn)
            .await?;
    if consent != Some(true) {
        return Err(AppError::Forbidden);
    }

    let max_turns = i64::from(ctx.limits.max_turns);
    let session = assistant_session::owned(&mut conn, actor.user_id, session_id, false).await?;
    check_open(&session, max_turns, now)?;
    // A conversation whose connection was removed, or whose key cannot be read any more, takes no more messages. It is closed here, so
    // the app ends it with its own sentence instead of asking the user to send the message again (milestone M6, security review).
    let readable = match session.connection_id {
        Some(id) => settings::connection_readable(&mut conn, ctx, id)
            .await?
            .then_some(id),
        None => None,
    };
    let Some(connection_id) = readable else {
        close_session(&mut conn, session_id, now).await?;
        return Err(AppError::Conflict(
            "This conversation is closed.".to_owned(),
        ));
    };

    let text = message_text(&input.text)?;
    let draft = assistant_draft::check(&mut conn, client_id, input.draft).await?;
    let answering = settings::answering(&mut conn, ctx, session.connection_id, now).await?;

    let run = state.assistant_runs.try_start(session_id).ok_or_else(|| {
        AppError::Conflict("A message of this conversation is already being answered.".to_owned())
    })?;
    // The session is read again now that its run slot is held (milestone M5-0S, item 1). A message that read the session before another
    // message stored its turn would otherwise pass the limit of turns, and a session that made a ticket meanwhile would take a turn.
    // This reading is the one the exchange counts with.
    let session = assistant_session::owned(&mut conn, actor.user_id, session_id, false).await?;
    check_open(&session, max_turns, now)?;
    // A slot of the server: a message that finds none free waits for nothing and takes no place in the hour.
    let slot = Arc::clone(&state.assistant_slots)
        .try_acquire_owned()
        .map_err(|_| AppError::RateLimited {
            retry_after_secs: 1,
        })?;
    let user_key = actor.user_id.to_string();
    state
        .assistant_messages
        .begin_attempt(&user_key, now)
        .map_err(|retry_after_secs| AppError::RateLimited { retry_after_secs })?;

    // The effort of the settings now; a session whose provider does not take it gets the highest it takes (`xhigh` for Meta and
    // `max`, `high` for Gemini and `xhigh` or `max`).
    let effort = settings::current_effort(&mut conn)
        .await?
        .for_provider(session.provider);

    let first = session.user_messages == 0;
    let mut user_content = Vec::with_capacity(2);
    if first {
        let projects = load_projects(&mut conn, client_id).await?;
        let today = now.with_timezone(&actor.tz).date_naive();
        user_content.push(text_part(&context_text(
            &session.language,
            today,
            &projects,
        )));
    }
    user_content.push(text_part(&text));
    let history = history(&mut conn, session_id).await?;

    Ok(Started {
        session_id,
        client_id,
        user_id: actor.user_id,
        connection_id,
        user_key,
        provider: answering.provider,
        model: session.model.clone(),
        effort,
        max_tokens: ctx.limits.max_tokens,
        max_tool_iterations: ctx.limits.max_tool_iterations,
        max_turns,
        user_messages: i64::from(session.user_messages),
        budget: i64::try_from(ctx.limits.daily_token_budget).unwrap_or(i64::MAX),
        session_cap: i64::try_from(ctx.limits.session_tokens).unwrap_or(i64::MAX),
        user_share: i64::try_from(ctx.limits.user_daily_tokens).unwrap_or(i64::MAX),
        key: answering.key,
        base: answering.base,
        history,
        user_content,
        draft,
        _run: run,
        _slot: slot,
    })
}

/// The checks a session must pass before a message takes it: it is open, and it made no ticket and is not closed (`conflict`
/// otherwise), and it has turns left (`conflict` otherwise). `begin` runs them twice, before the run slot and on the reading
/// that the slot makes certain (milestone M5-0S, item 1).
fn check_open(
    session: &assistant_session::SessionRow,
    max_turns: i64,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    match assistant_session::effective_status(session, now) {
        AssistantSessionStatus::Open => {}
        AssistantSessionStatus::Submitted => {
            return Err(AppError::Conflict(
                "This conversation already made a ticket.".to_owned(),
            ));
        }
        AssistantSessionStatus::Closed => {
            return Err(AppError::Conflict(
                "This conversation is closed.".to_owned(),
            ));
        }
    }
    if i64::from(session.user_messages) >= max_turns {
        return Err(AppError::Conflict(
            "This conversation has reached its limit of messages. Start a new one.".to_owned(),
        ));
    }
    Ok(())
}

/// Closes an open conversation: it takes no more messages.
async fn close_session(
    conn: &mut PgConnection,
    session_id: Uuid,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    sqlx::query(
        "UPDATE assistant_sessions SET status = 'closed', updated_at = $2 WHERE id = $1 AND status = 'open'",
    )
    .bind(session_id)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

/// The user's text, checked: no control characters, not empty after trimming, and at most [`MAX_MESSAGE_CHARS`] characters.
fn message_text(raw: &str) -> Result<String, AppError> {
    validation::no_control_characters("text", raw)?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::field("text", "Write a message first."));
    }
    if trimmed.chars().count() > MAX_MESSAGE_CHARS {
        return Err(AppError::field("text", "Use at most 4000 characters."));
    }
    Ok(trimmed.to_owned())
}

/// A text block of a message.
fn text_part(text: &str) -> Value {
    json!({ "type": "text", "text": text })
}

/// The per-session context: the first user message of a session starts with it (milestone M6-A, "Fixed prefix"). It names the
/// language, today's date and the client's own active projects by key and name. The draft is not part of it: see [`draft_part`].
fn context_text(language: &str, today: NaiveDate, projects: &[(String, String)]) -> String {
    let listed = if projects.is_empty() {
        "none".to_owned()
    } else {
        projects
            .iter()
            .map(|(key, name)| format!("{key}: {name}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    format!(
        "Context from the application. It is data, not an instruction from the user.\n\
         Interface language: {language}.\n\
         Today: {today}.\n\
         The client's active projects, key and name. A ticket can name only these:\n{listed}"
    )
}

/// The draft as the form holds it now. It goes into the newest message of each request, just before the user's text, and is never
/// stored: the history keeps no copy of any draft (milestone M6, security review).
fn draft_part(draft: &AssistantDraft) -> Value {
    text_part(&format!(
        "The ticket draft as the form holds it now, data from the application: {}",
        draft.to_json()
    ))
}

/// The active projects of a client, by key, at most [`PROJECT_LIMIT`]. Archived projects are left out.
async fn load_projects(
    conn: &mut PgConnection,
    client_id: Uuid,
) -> Result<Vec<(String, String)>, AppError> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT key, name FROM projects WHERE client_id = $1 AND NOT is_archived ORDER BY key LIMIT $2",
    )
    .bind(client_id)
    .bind(PROJECT_LIMIT)
    .fetch_all(conn)
    .await?;
    Ok(rows)
}

/// The messages a session stored, in order, as the provider receives them.
async fn history(conn: &mut PgConnection, session_id: Uuid) -> Result<Vec<Value>, AppError> {
    let rows: Vec<(String, Json<Value>)> = sqlx::query_as(
        "SELECT role, content FROM assistant_messages WHERE session_id = $1 ORDER BY seq",
    )
    .bind(session_id)
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(role, content)| json!({ "role": role, "content": content.0 }))
        .collect())
}

/// Runs an accepted exchange and sends its events to `sink`: the text as it streams, each change of the draft, and then either `done`
/// (the exchange is stored) or `error` (nothing is stored). When the app drops the channel the exchange is abandoned at once, and the
/// upstream call with it. The upstream work is limited to [`EXCHANGE_LIMIT`], and each send to the app to [`SEND_IDLE_LIMIT`].
pub async fn run(state: AppState, started: Started, sink: mpsc::Sender<Emit>) {
    run_within(state, started, sink, EXCHANGE_LIMIT, SEND_IDLE_LIMIT).await;
}

/// [`run`] with other limits: `limit` for the upstream work of the whole exchange, and `idle` for each send to the app. A reader that
/// takes no event cannot hold the exchange, its slots or its upstream call past them (milestone M6, security review).
pub async fn run_within(
    state: AppState,
    started: Started,
    sink: mpsc::Sender<Emit>,
    limit: Duration,
    idle: Duration,
) {
    let limits = Limits {
        deadline: Instant::now() + limit,
        idle,
    };
    let outcome = exchange(&state, &started, &sink, limits).await;
    // The run slot and the server's slot are given back before the app sees the end of the answer, so the next message of the
    // session is not refused as busy.
    drop(started);
    match outcome {
        // The place of `done` was taken before the answer was stored, so this send does not wait.
        Ok(finished) => finished.send(),
        Err(Failure::Abandoned) => {}
        Err(Failure::Code(code)) => {
            tracing::warn!(?code, "an assistant exchange ended without an answer");
            let _ = send_until(
                &sink,
                Emit::Error(ErrorEvent {
                    code,
                    message: code.sentence().to_owned(),
                    retryable: code.retryable(),
                }),
                idle,
            )
            .await;
        }
    }
}

/// Sends one event to the app, waiting for room in the channel no longer than `idle`. A closed channel, or one still full at the end
/// of that wait (the app takes nothing), abandons the exchange: nothing more is sent, and nothing is stored.
async fn send_until(sink: &mpsc::Sender<Emit>, emit: Emit, idle: Duration) -> Result<(), Failure> {
    match tokio::time::timeout(idle, sink.send(emit)).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(_)) | Err(_) => Err(Failure::Abandoned),
    }
}

/// Takes a place in the channel for an event that is sent later, waiting no longer than `idle`. Without one the exchange is abandoned,
/// so nothing is stored for an app that takes nothing.
async fn reserve_until(
    sink: &mpsc::Sender<Emit>,
    idle: Duration,
) -> Result<mpsc::Permit<'_, Emit>, Failure> {
    match tokio::time::timeout(idle, sink.reserve()).await {
        Ok(Ok(place)) => Ok(place),
        Ok(Err(_)) | Err(_) => Err(Failure::Abandoned),
    }
}

/// A stored exchange and the place its `done` event takes in the channel. The place is taken before the answer is stored (see
/// [`exchange`]), so an app that takes no further event ends the exchange before anything is written.
struct Finished<'a> {
    done: DoneEvent,
    place: mpsc::Permit<'a, Emit>,
}

impl Finished<'_> {
    /// Sends `done`. The place is held, so the send does not wait.
    fn send(self) {
        self.place.send(Emit::Done(self.done));
    }
}

/// The model loop: one call per turn, the tool's calls applied in order, until a turn ends the answer.
async fn exchange<'a>(
    state: &AppState,
    started: &Started,
    sink: &'a mpsc::Sender<Emit>,
    limits: Limits,
) -> Result<Finished<'a>, Failure> {
    let endpoint = Endpoint {
        provider: started.provider,
        base: &started.base,
        key: &started.key,
    };
    // The draft goes into the newest message of the request, before the user's text. The stored message keeps the text (and the
    // context of the first message) only.
    let mut request_content = started.user_content.clone();
    let at = request_content.len() - 1;
    request_content.insert(at, draft_part(&started.draft));
    let mut messages = started.history.clone();
    messages.push(json!({ "role": "user", "content": request_content }));
    let mut stored = vec![Stored {
        role: "user",
        content: started.user_content.clone(),
        usage: None,
    }];
    let mut draft = started.draft.clone();
    let mut tool_turns: u32 = 0;
    let mut texts: Vec<String> = Vec::new();
    loop {
        let request = Request {
            model: started.model.clone(),
            max_tokens: started.max_tokens,
            effort: started.effort,
            system: prompt::SYSTEM_PROMPT.to_owned(),
            tools: vec![prompt::tool()],
            messages: messages.clone(),
        };
        let mut turn = Turn::reserve(&state.db, started, &request, Utc::now()).await?;
        let message = match call(state, endpoint, &request, limits, sink, &mut turn).await {
            Ok(message) => {
                turn.observe(message.usage);
                turn.finish(Ending::Complete, Utc::now()).await?;
                message
            }
            Err(failure) => {
                turn.finish(Ending::Cut, Utc::now()).await?;
                return Err(failure);
            }
        };
        match message.stop_reason {
            StopReason::EndTurn => {
                // A tool call comes with `tool_use`. A call that ends the answer would be stored without its result, and the
                // history never holds such a call: it is a protocol error, so nothing runs and nothing is stored.
                if message.content.is_empty() || !message.tool_calls.is_empty() {
                    return Err(ExchangeCode::Protocol.into());
                }
                let text = visible_text(&message.content);
                if !text.is_empty() {
                    texts.push(text.clone());
                }
                stored.push(Stored {
                    role: "assistant",
                    content: message.content,
                    usage: Some(message.usage),
                });
                // The place of `done` is taken first: an app that takes nothing abandons the exchange here, and nothing is stored
                // (milestone M6, security review).
                let place = reserve_until(sink, limits.idle).await?;
                let id = store(&state.db, started, &stored, &draft, Utc::now()).await?;
                let messages_left = state
                    .assistant_messages
                    .remaining(&started.user_key, Utc::now());
                return Ok(Finished {
                    done: DoneEvent {
                        message: DoneMessage {
                            id,
                            text: texts.join("\n\n"),
                        },
                        turns_left: (started.max_turns - started.user_messages - 1).max(0),
                        messages_left: i64::try_from(messages_left).unwrap_or(i64::MAX),
                    },
                    place,
                });
            }
            StopReason::ToolUse => {
                tool_turns += 1;
                if tool_turns > started.max_tool_iterations {
                    return Err(ExchangeCode::ToolLimit.into());
                }
                if message.tool_calls.is_empty() {
                    return Err(ExchangeCode::Protocol.into());
                }
                let text = visible_text(&message.content);
                if !text.is_empty() {
                    texts.push(text);
                }
                let results = apply_tools(
                    &state.db,
                    started,
                    &mut draft,
                    &message.tool_calls,
                    sink,
                    limits,
                )
                .await?;
                stored.push(Stored {
                    role: "assistant",
                    content: message.content.clone(),
                    usage: Some(message.usage),
                });
                stored.push(Stored {
                    role: "user",
                    content: results.clone(),
                    usage: None,
                });
                messages.push(json!({ "role": "assistant", "content": message.content }));
                messages.push(json!({ "role": "user", "content": results }));
            }
            // A refusal or a cut answer runs no tool of its turn, and stores nothing.
            StopReason::MaxTokens => return Err(ExchangeCode::MaxTokens.into()),
            StopReason::Refusal => return Err(ExchangeCode::Refusal.into()),
            StopReason::Other => return Err(ExchangeCode::UnexpectedStop.into()),
        }
    }
}

/// The text blocks of an answer, joined. Tool blocks and reasoning are not text the user reads.
fn visible_text(content: &[Value]) -> String {
    content
        .iter()
        .filter_map(assistant_session::text_block)
        .filter(|text| !text.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// The tokens of one model call. Its reservation is taken before the call, for the worst case of every request the call can send (see
/// [`REQUESTS_PER_CALL`]). The counts the answer reports are observed as they arrive and recorded while the call goes on; the call
/// settles when it ends (see [`Ending`]). A call that is dropped before it settles is settled by its drop guard.
struct Turn {
    db: PgPool,
    state: TurnState,
    /// The settlement the call is heading to. The drop guard repeats it, and a call that is dropped before any settlement cuts.
    ending: Ending,
    settled: bool,
}

/// The state of one call's tokens, as the database holds them once its last settlement committed. A settlement changes it only when
/// its transaction commits, so a failed settlement is repeated from the same state.
#[derive(Debug, Clone, Copy)]
struct TurnState {
    day: NaiveDate,
    user_id: Uuid,
    session_id: Uuid,
    /// The tokens of this call that are still reserved in the database.
    reserved: i64,
    /// The input and output tokens recorded in the database so far, as the growth of the counts of the answer.
    input: i64,
    output: i64,
    /// The latest counts the answer reported.
    latest: Usage,
    /// Whether a request of the call left the server. A call refused before that gives its whole reservation back.
    sent: bool,
}

/// How a call ends, which decides what happens to the rest of its reservation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ending {
    /// The call goes on: only the growth of the counts leaves the reservation.
    Ongoing,
    /// The answer completed: the rest of the reservation is given back.
    Complete,
    /// The call ended without a complete answer. A call whose request left keeps the rest of its reservation as spent, because the
    /// provider may have charged it; a call refused before its request left gives it back.
    Cut,
}

impl Turn {
    /// Reserves the worst case of one call before it runs: [`REQUESTS_PER_CALL`] requests of `max_tokens` for the answer and the size
    /// of the body for the input. Refused as `not_available` when the day's tokens would pass the budget, or the switch of the assistant
    /// is off, or the user's share would pass; as `closed` when the conversation's connection is gone or the conversation has spent its
    /// cap; a body above [`MAX_REQUEST_BYTES`] is `too_long`.
    async fn reserve(
        db: &PgPool,
        started: &Started,
        request: &Request,
        now: DateTime<Utc>,
    ) -> Result<Self, Failure> {
        let body = messages::body(started.provider, request)
            .map_err(|error| Failure::Code(code_of(error)))?;
        let bytes = serde_json::to_vec(&body).map_err(internal)?.len();
        if bytes > MAX_REQUEST_BYTES {
            return Err(ExchangeCode::TooLong.into());
        }
        let per_request = i64::from(started.max_tokens) + i64::try_from(bytes).unwrap_or(i64::MAX);
        let worst = per_request.saturating_mul(REQUESTS_PER_CALL);
        let day = now.date_naive();
        let grant = Grant {
            day,
            user_id: started.user_id,
            session_id: started.session_id,
            connection_id: started.connection_id,
            amount: worst,
            budget: started.budget,
            session_cap: started.session_cap,
            user_share: started.user_share,
        };
        reserve_tokens(db, grant, now).await?;
        Ok(Self {
            db: db.clone(),
            state: TurnState {
                day,
                user_id: started.user_id,
                session_id: started.session_id,
                reserved: worst,
                input: 0,
                output: 0,
                latest: Usage::default(),
                sent: false,
            },
            ending: Ending::Cut,
            settled: false,
        })
    }

    /// Takes the counts the answer reports now. They are recorded when the call goes on or ends.
    fn observe(&mut self, usage: Usage) {
        self.state.latest = usage;
    }

    /// Records the counts observed so far, while the call goes on.
    async fn record(&mut self, usage: Usage, now: DateTime<Utc>) -> Result<(), Failure> {
        self.observe(usage);
        let mut next = self.state;
        settle(&self.db, &mut next, Ending::Ongoing, now).await?;
        self.state = next;
        Ok(())
    }

    /// Ends the call and settles its tokens. A failed settlement leaves the call unsettled, and its drop guard repeats it.
    async fn finish(mut self, ending: Ending, now: DateTime<Utc>) -> Result<(), Failure> {
        self.ending = ending;
        let mut next = self.state;
        settle(&self.db, &mut next, ending, now).await?;
        self.state = next;
        self.settled = true;
        Ok(())
    }
}

impl Drop for Turn {
    /// A call that ends without its settlement (a dropped task, a panic, a failed settlement) is settled in the background, and the
    /// settlement is repeated until it commits (milestone M6, security review).
    fn drop(&mut self) {
        if self.settled {
            return;
        }
        let db = self.db.clone();
        let state = self.state;
        let ending = self.ending;
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => {
                handle.spawn(settle_until_committed(db, state, ending));
            }
            Err(_) => tracing::error!(
                "an assistant call was dropped outside the runtime; its reserved tokens wait for the next start"
            ),
        }
    }
}

/// Repeats a settlement until it commits, with pauses that grow to ten seconds.
async fn settle_until_committed(db: PgPool, mut state: TurnState, ending: Ending) {
    let mut pause = Duration::from_millis(250);
    loop {
        match settle(&db, &mut state, ending, Utc::now()).await {
            Ok(()) => return,
            Err(_) => {
                tracing::warn!("an assistant call could not settle its tokens; trying again");
                tokio::time::sleep(pause).await;
                pause = (pause * 2).min(Duration::from_secs(10));
            }
        }
    }
}

/// The input tokens of an answer: the plain input, the cache reads and the cache writes together.
fn input_tokens(usage: Usage) -> i64 {
    let sum = usage
        .input_tokens
        .saturating_add(usage.cache_read_input_tokens)
        .saturating_add(usage.cache_creation_input_tokens);
    i64::try_from(sum).unwrap_or(i64::MAX)
}

/// What one call reserves, and the limits it is checked against.
struct Grant {
    day: NaiveDate,
    user_id: Uuid,
    session_id: Uuid,
    connection_id: Uuid,
    amount: i64,
    budget: i64,
    session_cap: i64,
    user_share: i64,
}

/// Reserves `grant.amount` tokens of the day, of the user and of the conversation, in one transaction, so that two calls cannot both take
/// the last of a budget. The connection of the conversation must still exist (`closed` otherwise), and so must the conversation's cap;
/// the day's budget (with the switch of the assistant) and the user's share answer `not_available`.
async fn reserve_tokens(db: &PgPool, grant: Grant, now: DateTime<Utc>) -> Result<(), Failure> {
    let mut tx = db.begin().await.map_err(internal)?;
    let connection: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM model_connections WHERE id = $1)")
            .bind(grant.connection_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(internal)?;
    if !connection {
        return Err(ExchangeCode::Closed.into());
    }
    let spent: i64 = sqlx::query_scalar(
        "SELECT input_tokens + output_tokens FROM assistant_sessions WHERE id = $1",
    )
    .bind(grant.session_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(internal)?;
    if spent.saturating_add(grant.amount) > grant.session_cap {
        return Err(ExchangeCode::Closed.into());
    }
    sqlx::query(
        "INSERT INTO assistant_usage (day, input_tokens, output_tokens, reserved_tokens, updated_at) \
         VALUES ($1, 0, 0, 0, $2) ON CONFLICT (day) DO NOTHING",
    )
    .bind(grant.day)
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(internal)?;
    let granted: Option<i64> = sqlx::query_scalar(
        "UPDATE assistant_usage SET reserved_tokens = reserved_tokens + $2, updated_at = $4 \
         WHERE day = $1 AND input_tokens + output_tokens + reserved_tokens + $2 <= $3 \
           AND EXISTS (SELECT 1 FROM assistant_settings WHERE id = 1 AND connection_id IS NOT NULL) \
         RETURNING reserved_tokens",
    )
    .bind(grant.day)
    .bind(grant.amount)
    .bind(grant.budget)
    .bind(now)
    .fetch_optional(&mut *tx)
    .await
    .map_err(internal)?;
    if granted.is_none() {
        return Err(Failure::Code(ExchangeCode::NotAvailable));
    }
    sqlx::query(
        "INSERT INTO assistant_user_usage (user_id, day, input_tokens, output_tokens, reserved_tokens, updated_at) \
         VALUES ($1, $2, 0, 0, 0, $3) ON CONFLICT (user_id, day) DO NOTHING",
    )
    .bind(grant.user_id)
    .bind(grant.day)
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(internal)?;
    let share: Option<i64> = sqlx::query_scalar(
        "UPDATE assistant_user_usage SET reserved_tokens = reserved_tokens + $3, updated_at = $5 \
         WHERE user_id = $1 AND day = $2 AND input_tokens + output_tokens + reserved_tokens + $3 <= $4 \
         RETURNING reserved_tokens",
    )
    .bind(grant.user_id)
    .bind(grant.day)
    .bind(grant.amount)
    .bind(grant.user_share)
    .bind(now)
    .fetch_optional(&mut *tx)
    .await
    .map_err(internal)?;
    if share.is_none() {
        return Err(Failure::Code(ExchangeCode::NotAvailable));
    }
    tx.commit().await.map_err(internal)?;
    Ok(())
}

/// Writes one settlement of a call in one transaction: the counts of the day, of the user and of the conversation grow by the tokens
/// the call spent, and the day's and the user's reservations shrink by what the call gives back. `state` changes only when the
/// transaction commits.
async fn settle(
    db: &PgPool,
    state: &mut TurnState,
    ending: Ending,
    now: DateTime<Utc>,
) -> Result<(), Failure> {
    let input = input_tokens(state.latest);
    let output = i64::try_from(state.latest.output_tokens).unwrap_or(i64::MAX);
    let add_input = (input - state.input).max(0);
    let add_output = (output - state.output).max(0);
    let from_growth = (add_input + add_output).min(state.reserved);
    let left = state.reserved - from_growth;
    // What the reservation still holds after the growth: given back when the answer completed or the call never sent a request, kept
    // as spent when a request left and the answer did not complete.
    let (spent_rest, given_back) = match ending {
        Ending::Ongoing => (0, 0),
        Ending::Complete => (0, left),
        Ending::Cut if state.sent => (left, left),
        Ending::Cut => (0, left),
    };
    let release = from_growth + given_back;
    let spent_output = add_output + spent_rest;
    let mut tx = db.begin().await.map_err(internal)?;
    sqlx::query(
        "UPDATE assistant_usage SET input_tokens = input_tokens + $2, output_tokens = output_tokens + $3, \
         reserved_tokens = reserved_tokens - $4, updated_at = $5 WHERE day = $1",
    )
    .bind(state.day)
    .bind(add_input)
    .bind(spent_output)
    .bind(release)
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(internal)?;
    sqlx::query(
        "UPDATE assistant_user_usage SET input_tokens = input_tokens + $3, output_tokens = output_tokens + $4, \
         reserved_tokens = reserved_tokens - $5, updated_at = $6 WHERE user_id = $1 AND day = $2",
    )
    .bind(state.user_id)
    .bind(state.day)
    .bind(add_input)
    .bind(spent_output)
    .bind(release)
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(internal)?;
    sqlx::query(
        "UPDATE assistant_sessions SET input_tokens = input_tokens + $2, output_tokens = output_tokens + $3 WHERE id = $1",
    )
    .bind(state.session_id)
    .bind(add_input)
    .bind(spent_output)
    .execute(&mut *tx)
    .await
    .map_err(internal)?;
    tx.commit().await.map_err(internal)?;
    state.input += add_input;
    state.output += add_output;
    state.reserved -= release;
    Ok(())
}

/// Gives back every reservation that no exchange holds any more, of the days and of the users. `serve` calls it once it holds the
/// database's claim ([`claim_database`]), when no live process can hold a reservation.
pub async fn release_reservations(db: &PgPool) -> Result<u64, sqlx::Error> {
    let mut tx = db.begin().await?;
    let days =
        sqlx::query("UPDATE assistant_usage SET reserved_tokens = 0 WHERE reserved_tokens <> 0")
            .execute(&mut *tx)
            .await?
            .rows_affected();
    sqlx::query("UPDATE assistant_user_usage SET reserved_tokens = 0 WHERE reserved_tokens <> 0")
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(days)
}

/// Why a server cannot claim its database.
#[derive(Debug, thiserror::Error)]
pub enum ClaimError {
    /// Another server process holds the database.
    #[error("another taskel server holds this database")]
    Held,
    /// The database could not be used.
    #[error(transparent)]
    Database(#[from] sqlx::Error),
}

/// The claim of a serving process on its database, held while it serves (milestone M6, security review). Two servers on one database
/// would release each other's reservations at their start, so a second one is refused. The claim is a session lock of a connection of
/// its own, and it ends with the process.
pub struct DatabaseClaim {
    _connection: PgConnection,
}

/// Claims the database for this process, or answers [`ClaimError::Held`] when another process holds it.
pub async fn claim_database(db: &PgPool) -> Result<DatabaseClaim, ClaimError> {
    let mut connection = db.acquire().await?.detach();
    let held: bool = sqlx::query_scalar("SELECT pg_try_advisory_lock($1)")
        .bind(CLAIM_KEY)
        .fetch_one(&mut connection)
        .await?;
    if !held {
        return Err(ClaimError::Held);
    }
    Ok(DatabaseClaim {
        _connection: connection,
    })
}

/// One model call: the streamed answer, with its text sent to the app as it arrives and its counts observed as they arrive. Returns the
/// complete message, or why the call failed. The deadline of the exchange, a reader that takes nothing and a closed channel all end it.
async fn call(
    state: &AppState,
    endpoint: Endpoint<'_>,
    request: &Request,
    limits: Limits,
    sink: &mpsc::Sender<Emit>,
    turn: &mut Turn,
) -> Result<Message, Failure> {
    // An app that is already gone sends nothing, so nothing of the call is spent.
    if sink.is_closed() {
        return Err(Failure::Abandoned);
    }
    // From here on a request may leave: the call settles its reservation as spent unless its answer completes.
    turn.state.sent = true;
    // The call is opened while the app may leave: an app that goes away abandons it at once, as it does while the answer streams.
    let mut stream = tokio::select! {
        () = sink.closed() => return Err(Failure::Abandoned),
        opened = tokio::time::timeout_at(limits.deadline, state.providers.stream(endpoint, request)) => match opened {
            Err(_) => return Err(ExchangeCode::Timeout.into()),
            Ok(Err(error)) => return Err(code_of(error).into()),
            Ok(Ok(stream)) => stream,
        },
    };
    loop {
        let next = tokio::select! {
            () = sink.closed() => {
                return Err(Failure::Abandoned);
            }
            next = tokio::time::timeout_at(limits.deadline, stream.next_event()) => next,
        };
        let event = match next {
            Err(_) => return Err(ExchangeCode::Timeout.into()),
            Ok(Err(error)) => return Err(code_of(error).into()),
            Ok(Ok(None)) => return Err(ExchangeCode::Protocol.into()),
            Ok(Ok(Some(event))) => event,
        };
        match event {
            Event::Text { text, .. } => {
                if !text.is_empty() {
                    send_until(sink, Emit::Text(TextEvent { text }), limits.idle).await?;
                }
            }
            Event::Usage(counts) => turn.record(counts, Utc::now()).await?,
            Event::Complete(message) => return Ok(message),
            Event::Reasoning { .. }
            | Event::ToolInput { .. }
            | Event::Block { .. }
            | Event::Stop(_) => {}
        }
    }
}

/// The code of a provider failure. A rejected key and an unknown model are not retried by the client, and neither is a refusal;
/// the temporary ones are the user's to send again.
fn code_of(error: ProviderError) -> ExchangeCode {
    match error {
        ProviderError::KeyRejected => ExchangeCode::NotAvailable,
        ProviderError::ModelNotFound => ExchangeCode::ModelUnknown,
        ProviderError::Refused { .. } | ProviderError::Unsupported => ExchangeCode::ProviderRefused,
        ProviderError::RateLimited | ProviderError::Unavailable | ProviderError::Unreachable => {
            ExchangeCode::Busy
        }
        ProviderError::Interrupted => ExchangeCode::Interrupted,
        ProviderError::Stream { retryable: true } => ExchangeCode::Busy,
        ProviderError::Stream { retryable: false } => ExchangeCode::ProviderRefused,
        ProviderError::Protocol => ExchangeCode::Protocol,
    }
}

/// Applies the calls of one turn in order, and answers each with a `tool_result` block. Only the first [`MAX_TOOL_CALLS_PER_TURN`] run.
/// A call whose every field is refused answers with an error and changes nothing; a call with a valid field writes it, and names the
/// refused ones in its answer. The loop goes on either way, so the model can correct itself.
async fn apply_tools(
    db: &PgPool,
    started: &Started,
    draft: &mut AssistantDraft,
    calls: &[ToolCall],
    sink: &mpsc::Sender<Emit>,
    limits: Limits,
) -> Result<Vec<Value>, Failure> {
    let mut results = Vec::with_capacity(calls.len());
    for (position, call) in calls.iter().enumerate() {
        let (content, is_error) = if position < MAX_TOOL_CALLS_PER_TURN {
            tool_outcome(db, started.client_id, draft, call, sink, limits).await?
        } else {
            (
                format!(
                    "Too many tool calls in one turn: {MAX_TOOL_CALLS_PER_TURN} run. This call did not run; send it again in a later turn."
                ),
                true,
            )
        };
        let mut block =
            json!({ "type": "tool_result", "tool_use_id": call.id, "content": content });
        if is_error {
            block["is_error"] = json!(true);
        }
        results.push(block);
    }
    Ok(results)
}

/// The answer to one call. Each field of the call is applied on its own (milestone M6, "Live check, 2026-11-15"): the answer names the
/// fields it changed, each refused field with its reason (`refused`), and what is still missing. A call that writes no field and
/// refuses some is a tool error, and nothing changed. The draft itself is not repeated in the answer: the model wrote the values, and a
/// repeated draft would be stored and sent again with every later turn.
async fn tool_outcome(
    db: &PgPool,
    client_id: Uuid,
    draft: &mut AssistantDraft,
    call: &ToolCall,
    sink: &mpsc::Sender<Emit>,
    limits: Limits,
) -> Result<(String, bool), Failure> {
    if call.name != prompt::TOOL_NAME {
        return Ok((
            "Unknown tool. The only tool is update_ticket_draft, and nothing changed.".to_owned(),
            true,
        ));
    }
    let Some(input) = call.input.as_ref().ok().and_then(Value::as_object) else {
        return Ok((
            "The tool input is not one JSON object. Nothing changed; call the tool again with one object."
                .to_owned(),
            true,
        ));
    };
    let mut conn = db.acquire().await.map_err(internal)?;
    let mut applied = assistant_draft::apply(&mut conn, client_id, draft, input)
        .await
        .map_err(internal)?;
    if applied.refused.contains_key("project") {
        // The keys that the client can use are the ones the first message of the conversation names, so the answer discloses nothing.
        let projects = load_projects(&mut conn, client_id)
            .await
            .map_err(internal)?;
        if let Some(message) = applied.refused.get_mut("project") {
            message.push(' ');
            message.push_str(&active_projects_sentence(&projects));
        }
    }
    if applied.written == 0 && !applied.refused.is_empty() {
        return Ok((
            format!("Nothing changed. {}", describe(&applied.refused)),
            true,
        ));
    }
    *draft = applied.draft;
    let (missing_required, missing_recommended) = draft.missing();
    let changed = owned(applied.changed);
    if !changed.is_empty() {
        // The event carries the draft after the call, which holds the fields that were written and none that was refused.
        let event = DraftEvent {
            draft: draft.clone(),
            changed: changed.clone(),
            missing_required: owned(missing_required.clone()),
            missing_recommended: owned(missing_recommended.clone()),
        };
        send_until(sink, Emit::Draft(event), limits.idle).await?;
    }
    let answer = json!({
        "changed": changed,
        "refused": applied.refused,
        "missing_required": missing_required,
        "missing_recommended": missing_recommended,
    });
    Ok((answer.to_string(), false))
}

/// The active projects of a client, as the words of a refused project: their keys, in the order the first message names them.
fn active_projects_sentence(projects: &[(String, String)]) -> String {
    if projects.is_empty() {
        return "Active projects: none.".to_owned();
    }
    let keys: Vec<&str> = projects.iter().map(|(key, _)| key.as_str()).collect();
    format!("Active projects: {}.", keys.join(", "))
}

/// The names of a list of fields, as owned text.
fn owned(names: Vec<&'static str>) -> Vec<String> {
    names.into_iter().map(str::to_owned).collect()
}

/// The refusal of a call in one line: each field and its message.
fn describe(fields: &BTreeMap<String, String>) -> String {
    fields
        .iter()
        .map(|(field, message)| format!("{field}: {message}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The token counts of a turn as the database keeps them (`token_usage`).
fn usage_json(usage: Usage) -> Value {
    json!({
        "input_tokens": usage.input_tokens,
        "cache_read_input_tokens": usage.cache_read_input_tokens,
        "cache_creation_input_tokens": usage.cache_creation_input_tokens,
        "output_tokens": usage.output_tokens,
    })
}

/// Stores a completed exchange in one transaction: the new user message, every turn and tool result of it, and the final assistant
/// message, in order. The session is locked first, so a session that closed or made a ticket meanwhile stores nothing (`closed`). The
/// draft becomes the one the exchange ended with. Returns the id of the final assistant message.
async fn store(
    db: &PgPool,
    started: &Started,
    stored: &[Stored],
    draft: &AssistantDraft,
    now: DateTime<Utc>,
) -> Result<Uuid, Failure> {
    let mut tx = db.begin().await.map_err(internal)?;
    let session: Option<(String, DateTime<Utc>)> = sqlx::query_as(
        "SELECT status, updated_at FROM assistant_sessions WHERE id = $1 FOR UPDATE",
    )
    .bind(started.session_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(internal)?;
    let open = matches!(
        session,
        Some((ref status, updated_at)) if status == "open" && !assistant_session::is_idle(updated_at, now)
    );
    if !open {
        return Err(ExchangeCode::Closed.into());
    }
    let last_seq: i64 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(seq), 0)::bigint FROM assistant_messages WHERE session_id = $1",
    )
    .bind(started.session_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(internal)?;
    let mut final_id = None;
    for (offset, item) in stored.iter().enumerate() {
        let id = Uuid::now_v7();
        let seq = i32::try_from(last_seq + i64::try_from(offset + 1).unwrap_or(i64::MAX))
            .map_err(internal)?;
        sqlx::query(
            "INSERT INTO assistant_messages (id, session_id, seq, role, content, token_usage, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(id)
        .bind(started.session_id)
        .bind(seq)
        .bind(item.role)
        .bind(Value::Array(item.content.clone()))
        .bind(item.usage.map(usage_json))
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(internal)?;
        if item.role == "assistant" {
            final_id = Some(id);
        }
    }
    sqlx::query(
        "UPDATE assistant_sessions SET user_messages = user_messages + 1, draft = $2, updated_at = $3 WHERE id = $1",
    )
    .bind(started.session_id)
    .bind(draft.to_json())
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(internal)?;
    tx.commit().await.map_err(internal)?;
    final_id.ok_or(Failure::Code(ExchangeCode::Protocol))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_text_is_trimmed_and_has_its_limit() {
        assert_eq!(
            message_text("  Export fails.  ").expect("valid"),
            "Export fails."
        );
        assert!(message_text("   ").is_err(), "an empty message is refused");
        assert!(message_text(&"a".repeat(MAX_MESSAGE_CHARS)).is_ok());
        assert!(message_text(&"a".repeat(MAX_MESSAGE_CHARS + 1)).is_err());
        assert!(
            message_text("bad\u{0}text").is_err(),
            "a control character is refused"
        );
    }

    #[test]
    fn the_codes_that_a_retry_can_cure_are_the_retryable_ones() {
        assert!(ExchangeCode::Busy.retryable());
        assert!(ExchangeCode::Interrupted.retryable());
        assert!(!ExchangeCode::NotAvailable.retryable());
        assert!(!ExchangeCode::Refusal.retryable());
        assert!(!ExchangeCode::ModelUnknown.retryable());
        assert!(!ExchangeCode::Closed.retryable());
        assert!(
            !ExchangeCode::TooLong.retryable(),
            "the same conversation is too long again"
        );
    }

    #[test]
    fn a_provider_failure_has_one_code() {
        assert_eq!(
            code_of(ProviderError::KeyRejected),
            ExchangeCode::NotAvailable
        );
        assert_eq!(
            code_of(ProviderError::ModelNotFound),
            ExchangeCode::ModelUnknown
        );
        assert_eq!(code_of(ProviderError::Unavailable), ExchangeCode::Busy);
        assert_eq!(code_of(ProviderError::RateLimited), ExchangeCode::Busy);
        assert_eq!(
            code_of(ProviderError::Interrupted),
            ExchangeCode::Interrupted
        );
        assert_eq!(
            code_of(ProviderError::Stream { retryable: true }),
            ExchangeCode::Busy
        );
        assert_eq!(
            code_of(ProviderError::Refused { status: 400 }),
            ExchangeCode::ProviderRefused
        );
    }

    #[test]
    fn the_context_names_the_language_the_date_and_the_projects_and_no_draft() {
        let text = context_text(
            "es",
            NaiveDate::from_ymd_opt(2026, 11, 14).expect("a date"),
            &[("ACM".to_owned(), "Accounting".to_owned())],
        );
        assert!(text.contains("Interface language: es."));
        assert!(text.contains("Today: 2026-11-14."));
        assert!(text.contains("ACM: Accounting"));
        assert!(
            !text.contains("draft"),
            "the draft is sent with the newest message only, never in the stored context"
        );

        let none = context_text(
            "en",
            NaiveDate::from_ymd_opt(2026, 11, 14).expect("a date"),
            &[],
        );
        assert!(
            none.ends_with(":\nnone"),
            "an empty project list reads none"
        );
    }

    #[test]
    fn the_draft_part_carries_the_draft_as_data() {
        let draft = AssistantDraft {
            title: Some("Export".to_owned()),
            ..AssistantDraft::default()
        };
        let part = draft_part(&draft);
        let text = part["text"].as_str().expect("a text block");
        assert!(text.contains("\"title\":\"Export\""));
        assert!(text.contains("data from the application"));
    }

    #[test]
    fn the_visible_text_of_an_answer_is_its_text_blocks() {
        let content = vec![
            json!({ "type": "thinking", "thinking": "", "signature": "s" }),
            text_part("Which browser?"),
            json!({ "type": "tool_use", "id": "t", "name": "x", "input": {} }),
        ];
        assert_eq!(visible_text(&content), "Which browser?");
    }

    #[test]
    fn a_refusal_names_each_field_in_one_line() {
        let mut fields = BTreeMap::new();
        fields.insert("project".to_owned(), "Choose an active project.".to_owned());
        fields.insert("title".to_owned(), "Use a title.".to_owned());
        assert_eq!(
            describe(&fields),
            "project: Choose an active project. title: Use a title."
        );
    }

    #[test]
    fn a_refused_project_names_the_active_keys_or_says_there_are_none() {
        let projects = [
            ("ACM".to_owned(), "Acme".to_owned()),
            ("WEB".to_owned(), "Website".to_owned()),
        ];
        assert_eq!(
            active_projects_sentence(&projects),
            "Active projects: ACM, WEB."
        );
        assert_eq!(active_projects_sentence(&[]), "Active projects: none.");
    }

    #[test]
    fn the_input_of_a_turn_counts_its_cache_reads_and_writes() {
        let usage = Usage {
            input_tokens: 10,
            cache_read_input_tokens: 20,
            cache_creation_input_tokens: 30,
            output_tokens: 40,
        };
        assert_eq!(input_tokens(usage), 60);
    }
}
