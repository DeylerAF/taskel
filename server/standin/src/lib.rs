//! The scripted stand-in of the three model providers (milestone M6-S, M6-A, M6-C; `docs/milestones/M6-assistant.md`). The gates use
//! it in place of Meta, Anthropic and Google Gemini: the integration tests run it in-process, and `taskel-standin` runs it for the e2e
//! script.
//! It is a test tool only. It is not part of the server binary, it never talks to a real provider, and it listens on loopback
//! addresses only (`StandIn::start` refuses any other).
//!
//! Which profile a request speaks: a request to a path under `/v1beta/openai/` is the Gemini profile (Chat Completions), which must
//! carry `Authorization: Bearer`; on the `/v1/` paths, a request with `anthropic-version` is the Anthropic profile, which must carry
//! `x-api-key` and that version, and any other request is the Meta profile, which must carry `Authorization: Bearer`. A missing header
//! is `401`, the same as an invalid key, so a server that sends the wrong header fails a test. Gemini refuses an invalid key the way
//! Google's API does, with `400` and the reason `API_KEY_INVALID`.
//!
//! What a key does is written into the key itself (a stand-in key is any text): a key with `invalid` is refused with `401`, one
//! with `limited` is rate limited with `429` and `retry-after: 1`, one with `broken` gets `500`, and any other key gets the model
//! list of its profile. Pointing a connection at a port nothing listens on gives the unreachable case.
//!
//! The Messages endpoint (`POST /v1/messages`) answers an accepted key with the next scripted reply ([`StandIn::script`]). When nothing
//! is scripted, it gives a short text turn ([`Answers::Fixed`], the integration tests) or the reply that the request itself asks for
//! ([`Answers::FromRequest`], the e2e suite, see [`reply_for_request`]). A turn is streamed in the events of the Messages format, with a
//! ping and a keep-alive comment among them, and each event is sent in two pieces, so a client has to put them together. A reply can
//! also cut the answer off after a number of events, or answer with an error status. The Chat Completions endpoint of the Gemini profile
//! (`POST /v1beta/openai/chat/completions`) answers the same replies as Chat Completions chunks: the text as `delta.content`, each tool
//! call as `delta.tool_calls` pieces with an `extra_content` thought signature, the finish reason, a usage chunk and `[DONE]`.

use std::{
    collections::VecDeque,
    io,
    net::SocketAddr,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use axum::{
    Json, Router,
    body::Body,
    extract::State,
    http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use futures_util::{StreamExt, stream};
use serde_json::{Value, json};
use tokio::{net::TcpListener, task::JoinHandle};

/// The `anthropic-version` of the Anthropic profile. The server sends the same value (`assistant::providers::ANTHROPIC_VERSION`).
pub const ANTHROPIC_VERSION: &str = "2026-10-21";

/// The models of the Meta list, in the order the list answers them. Contributor IDs train on the content; the others do not.
pub const META_MODELS: [&str; 7] = [
    "muse-spark-1.3-contributor",
    "muse-spark-1.2-contributor",
    "muse-spark-1.3",
    "muse-spark-1.2",
    "muse-spark-1.1",
    "muse-ember-1.0",
    "muse-wonder-1.0",
];

/// The models of the Gemini list, in the order the list answers them: the free-tier models of Google's documentation.
pub const GEMINI_MODELS: [&str; 4] = [
    "gemini-3.8-flash",
    "gemini-3.6-flash",
    "gemini-3.5-flash-lite",
    "gemini-3.1-flash-lite",
];

/// The path of the Gemini model list, below the stand-in's origin (the server's `GEMINI_MODELS_PATH`).
pub const GEMINI_MODELS_PATH: &str = "/v1beta/openai/models";

/// The path of the Gemini Chat Completions endpoint, below the stand-in's origin (the server's `GEMINI_CHAT_PATH`).
pub const GEMINI_CHAT_PATH: &str = "/v1beta/openai/chat/completions";

/// The `extra_content` that the stand-in gives the tool call at `position` of a Gemini answer, as Gemini carries a thought signature.
/// The server must send it back with the call in the next request.
pub fn gemini_extra_content(position: usize) -> Value {
    json!({ "google": { "thought_signature": format!("standin-signature-{position}") } })
}

/// The models of the Anthropic list: its ID, its display name and its line, in the order the list answers them.
pub const ANTHROPIC_MODELS: [(&str, &str, &str); 7] = [
    ("claude-fable-5-2", "Claude Fable 5.2", "fable"),
    ("claude-opus-5-5", "Claude Opus 5.5", "opus"),
    ("claude-opus-5", "Claude Opus 5", "opus"),
    ("claude-sonnet-5-5", "Claude Sonnet 5.5", "sonnet"),
    ("claude-sonnet-5", "Claude Sonnet 5", "sonnet"),
    ("claude-haiku-5-5", "Claude Haiku 5.5", "haiku"),
    ("claude-haiku-4-5", "Claude Haiku 4.5", "haiku"),
];

/// The text of the refusal of a key that is not accepted.
const NOT_ACCEPTED: &str = "the key is not accepted";

/// The text of the failure of a key that the stand-in breaks on purpose.
const BROKEN: &str = "the stand-in fails on this key";

/// The profile a request speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    /// Meta's Model API: `Authorization: Bearer`.
    Meta,
    /// Anthropic's Messages API: `x-api-key` and `anthropic-version`.
    Anthropic,
    /// Google Gemini's OpenAI-compatible Chat Completions API: `Authorization: Bearer`.
    Gemini,
}

/// What the stand-in does with a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Behaviour {
    Accept,
    Invalid,
    Limited,
    Broken,
}

/// The behaviour of a key, from the words it contains (see the module documentation).
pub fn behaviour_of(key: &str) -> Behaviour {
    if key.contains("invalid") {
        Behaviour::Invalid
    } else if key.contains("limited") {
        Behaviour::Limited
    } else if key.contains("broken") {
        Behaviour::Broken
    } else {
        Behaviour::Accept
    }
}

/// A request the stand-in received. The tests read them to check the path, the query, the headers and the body of each request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorded {
    pub profile: Profile,
    pub method: String,
    pub path: String,
    pub query: Option<String>,
    /// Every header of the request, with its name in lower case and its value as text.
    pub headers: Vec<(String, String)>,
    /// The body of a request, parsed as JSON; `null` when it is absent or not JSON.
    pub body: Value,
}

impl Recorded {
    fn new(profile: Profile, method: &Method, uri: &Uri, headers: &HeaderMap, body: Value) -> Self {
        Self {
            profile,
            method: method.to_string(),
            path: uri.path().to_owned(),
            query: uri.query().map(str::to_owned),
            headers: header_pairs(headers),
            body,
        }
    }
}

/// One block of a scripted turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    /// A text block with its text.
    Text(String),
    /// A thinking block with its reasoning text (often empty) and its signature.
    Thinking { text: String, signature: String },
    /// A redacted thinking block with its opaque data.
    RedactedThinking(String),
    /// A tool call with its id, its name and its input exactly as the model writes it (the stand-in streams these characters).
    ToolUse {
        id: String,
        name: String,
        input_json: String,
    },
}

/// One scripted answer: its blocks, its stop reason and its token counts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    pub blocks: Vec<Block>,
    /// The stop reason as the API spells it: `end_turn`, `tool_use`, `max_tokens` or `refusal`.
    pub stop_reason: &'static str,
    pub input_tokens: u64,
    pub output_tokens: u64,
}

impl Turn {
    /// A turn of one text block that ends the answer.
    pub fn text(text: &str) -> Self {
        Self {
            blocks: vec![Block::Text(text.to_owned())],
            stop_reason: "end_turn",
            input_tokens: 12,
            output_tokens: 7,
        }
    }
}

/// What the stand-in answers to one Messages request whose key it accepts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// A complete answer, streamed in the events of the Messages format.
    Turn(Turn),
    /// The answer of `turn`, cut off after `after` events: the body ends with an error and no `message_stop` is sent.
    Cut { turn: Turn, after: usize },
    /// An error answer: the status, the profile's error body with `message`, and a `retry-after` header when `retry_after` is set.
    Status {
        status: u16,
        message: String,
        retry_after: Option<u64>,
    },
}

/// What the stand-in answers a Messages request with when nothing is queued for it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Answers {
    /// A short text turn that says nothing about the request (the in-process tests).
    #[default]
    Fixed,
    /// The reply that the request asks for, by [`reply_for_request`] (the e2e suite, which runs the stand-in as a process).
    FromRequest,
}

/// The requests received so far, the replies still scripted and the answers of an empty queue, shared with the handlers.
#[derive(Clone, Default)]
struct Shared {
    recorded: Arc<Mutex<Vec<Recorded>>>,
    scripted: Arc<Mutex<VecDeque<Reply>>>,
    answers: Answers,
}

impl Shared {
    fn record(&self, request: Recorded) {
        self.recorded
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(request);
    }

    fn next_reply(&self) -> Option<Reply> {
        self.scripted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
    }
}

/// A running stand-in. Dropping it stops the server.
pub struct StandIn {
    address: SocketAddr,
    shared: Shared,
    task: JoinHandle<()>,
}

impl StandIn {
    /// Starts the stand-in on `bind`, which must be a loopback address (`127.0.0.1` or `[::1]`); port 0 picks a free port. An
    /// empty queue gets the short text turn ([`Answers::Fixed`]).
    pub async fn start(bind: SocketAddr) -> io::Result<Self> {
        Self::start_with(bind, Answers::Fixed).await
    }

    /// Starts the stand-in like [`StandIn::start`], but answers a request that finds the queue empty with the reply it asks for
    /// ([`reply_for_request`]). The e2e suite runs the stand-in this way, as its own process.
    pub async fn start_answering_requests(bind: SocketAddr) -> io::Result<Self> {
        Self::start_with(bind, Answers::FromRequest).await
    }

    async fn start_with(bind: SocketAddr, answers: Answers) -> io::Result<Self> {
        if !bind.ip().is_loopback() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the stand-in listens on loopback addresses only",
            ));
        }
        let listener = TcpListener::bind(bind).await?;
        let address = listener.local_addr()?;
        let shared = Shared {
            answers,
            ..Shared::default()
        };
        let app = router(shared.clone());
        let task = tokio::spawn(async move {
            // The server ends when its task is aborted, so its own result is of no interest here.
            let _ = axum::serve(listener, app).await;
        });
        Ok(Self {
            address,
            shared,
            task,
        })
    }

    /// The address the stand-in listens on.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// The origin of the stand-in, as a connection's custom address takes it, for example `http://127.0.0.1:8799`.
    pub fn base_url(&self) -> String {
        format!("http://{}", self.address)
    }

    /// The requests received so far, oldest first.
    pub fn requests(&self) -> Vec<Recorded> {
        self.shared
            .recorded
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The model of each Messages request received so far, oldest first (the same list `GET /__requests` answers).
    pub fn requested_models(&self) -> Vec<String> {
        models_of(&self.requests())
    }

    /// Queues the answers of the next Messages requests whose key the stand-in accepts, oldest first. A request that finds the queue
    /// empty gets a short text turn.
    pub fn script<I>(&self, replies: I)
    where
        I: IntoIterator<Item = Reply>,
    {
        self.shared
            .scripted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend(replies);
    }
}

impl Drop for StandIn {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn router(shared: Shared) -> Router {
    Router::new()
        .route("/v1/models", get(list_models))
        .route("/v1/messages", post(messages))
        .route(GEMINI_MODELS_PATH, get(gemini_list_models))
        .route(GEMINI_CHAT_PATH, post(gemini_chat))
        .route("/__requests", get(requested_models))
        .fallback(not_found)
        .with_state(shared)
}

/// The model that each Messages or Chat Completions request asked for, oldest first. A request without a model (a list request, or a
/// body that is not JSON) is left out.
fn models_of(recorded: &[Recorded]) -> Vec<String> {
    recorded
        .iter()
        .filter(|request| {
            request.method == "POST"
                && (request.path == "/v1/messages" || request.path == GEMINI_CHAT_PATH)
        })
        .filter_map(|request| {
            request
                .body
                .get("model")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .collect()
}

/// `GET /__requests`: the models of the Messages requests received so far, as a JSON array of strings. The e2e suite reads it to show
/// which model a conversation asked for, because the answers of the stand-in do not name the model (milestone M7 review). Only the
/// models are listed: no key, no header and no body.
async fn requested_models(State(shared): State<Shared>) -> Json<Vec<String>> {
    let recorded = shared
        .recorded
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    Json(models_of(&recorded))
}

/// `GET /v1/models` of the Meta and Anthropic profiles.
async fn list_models(
    State(shared): State<Shared>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
) -> Response {
    let profile = profile_of(&headers);
    answer_list(&shared, profile, &method, &uri, &headers)
}

/// `GET /v1beta/openai/models` of the Gemini profile.
async fn gemini_list_models(
    State(shared): State<Shared>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
) -> Response {
    answer_list(&shared, Profile::Gemini, &method, &uri, &headers)
}

/// The model list of `profile`, or the refusal its key asks for.
fn answer_list(
    shared: &Shared,
    profile: Profile,
    method: &Method,
    uri: &Uri,
    headers: &HeaderMap,
) -> Response {
    shared.record(Recorded::new(profile, method, uri, headers, Value::Null));
    let key = match admit(profile, headers) {
        Ok(key) => key,
        Err(answer) => return *answer,
    };
    match behaviour_of(&key) {
        Behaviour::Invalid => invalid_key(profile),
        Behaviour::Limited => limited(profile),
        Behaviour::Broken => refusal(StatusCode::INTERNAL_SERVER_ERROR, profile, BROKEN),
        Behaviour::Accept => (StatusCode::OK, Json(model_list(profile))).into_response(),
    }
}

/// `POST /v1/messages` of the Meta and Anthropic profiles: the next scripted reply, streamed as the Messages events.
async fn messages(
    State(shared): State<Shared>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: String,
) -> Response {
    let profile = profile_of(&headers);
    answer_turn(&shared, profile, &method, &uri, &headers, &body)
}

/// `POST /v1beta/openai/chat/completions` of the Gemini profile: the next scripted reply, streamed as Chat Completions chunks. A reply
/// that the queue does not hold is decided on the Messages view of the request ([`messages_view`]).
async fn gemini_chat(
    State(shared): State<Shared>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: String,
) -> Response {
    answer_turn(&shared, Profile::Gemini, &method, &uri, &headers, &body)
}

/// The answer of one turn request of `profile`: the refusal its key asks for, or the next reply.
fn answer_turn(
    shared: &Shared,
    profile: Profile,
    method: &Method,
    uri: &Uri,
    headers: &HeaderMap,
    body: &str,
) -> Response {
    let request: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    shared.record(Recorded::new(
        profile,
        method,
        uri,
        headers,
        request.clone(),
    ));
    let key = match admit(profile, headers) {
        Ok(key) => key,
        Err(answer) => return *answer,
    };
    match behaviour_of(&key) {
        Behaviour::Invalid => invalid_key(profile),
        Behaviour::Limited => limited(profile),
        Behaviour::Broken => refusal(StatusCode::INTERNAL_SERVER_ERROR, profile, BROKEN),
        Behaviour::Accept => {
            let reply = shared.next_reply().unwrap_or_else(|| {
                let view = match profile {
                    Profile::Gemini => messages_view(&request),
                    Profile::Meta | Profile::Anthropic => request.clone(),
                };
                default_reply(shared.answers, &view)
            });
            render(profile, &request, reply)
        }
    }
}

/// The refusal of a key that is not accepted: `401` on Meta and Anthropic; on Gemini `400` with the reason `API_KEY_INVALID`, the
/// way Google's API refuses a key.
fn invalid_key(profile: Profile) -> Response {
    match profile {
        Profile::Gemini => {
            let body = json!([{
                "error": {
                    "code": 400,
                    "message": "API key not valid. Please pass a valid API key.",
                    "status": "INVALID_ARGUMENT",
                    "details": [{ "reason": "API_KEY_INVALID" }],
                },
            }]);
            (StatusCode::BAD_REQUEST, Json(body)).into_response()
        }
        Profile::Meta | Profile::Anthropic => {
            refusal(StatusCode::UNAUTHORIZED, profile, NOT_ACCEPTED)
        }
    }
}

/// The profile a request speaks: the Anthropic one when it carries `anthropic-version`.
fn profile_of(headers: &HeaderMap) -> Profile {
    if headers.contains_key("anthropic-version") {
        Profile::Anthropic
    } else {
        Profile::Meta
    }
}

/// The key of a request that the profile accepts. A request without its header, or an Anthropic one without the version, is refused.
fn admit(profile: Profile, headers: &HeaderMap) -> Result<String, Box<Response>> {
    let Some(key) = key_of(profile, headers) else {
        return Err(Box::new(refusal(
            StatusCode::UNAUTHORIZED,
            profile,
            NOT_ACCEPTED,
        )));
    };
    if profile == Profile::Anthropic && !has_version(headers) {
        return Err(Box::new(refusal(
            StatusCode::BAD_REQUEST,
            profile,
            "the anthropic-version header is missing or wrong",
        )));
    }
    Ok(key)
}

/// The key a request carries in the header of its profile, when it carries one that is not empty.
fn key_of(profile: Profile, headers: &HeaderMap) -> Option<String> {
    let key = match profile {
        Profile::Meta | Profile::Gemini => headers
            .get(header::AUTHORIZATION)?
            .to_str()
            .ok()?
            .strip_prefix("Bearer ")?
            .to_owned(),
        Profile::Anthropic => headers.get("x-api-key")?.to_str().ok()?.to_owned(),
    };
    (!key.is_empty()).then_some(key)
}

/// Whether the request carries the `anthropic-version` the profile sends.
fn has_version(headers: &HeaderMap) -> bool {
    headers
        .get("anthropic-version")
        .and_then(|value| value.to_str().ok())
        == Some(ANTHROPIC_VERSION)
}

/// Every header of a request, with its name in lower case and its value as text.
fn header_pairs(headers: &HeaderMap) -> Vec<(String, String)> {
    headers
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_owned(),
                String::from_utf8_lossy(value.as_bytes()).into_owned(),
            )
        })
        .collect()
}

/// The model list of `profile`, in the shape of the provider's documentation.
pub fn model_list(profile: Profile) -> Value {
    match profile {
        Profile::Meta => {
            let data: Vec<Value> = META_MODELS
                .iter()
                .map(|id| {
                    json!({
                        "id": id,
                        "object": "model",
                        "created": 1_763_000_000_u64,
                        "owned_by": "meta",
                    })
                })
                .collect();
            json!({ "object": "list", "data": data })
        }
        Profile::Anthropic => {
            let data: Vec<Value> = ANTHROPIC_MODELS
                .iter()
                .map(|(id, name, line)| {
                    json!({
                        "type": "model",
                        "id": id,
                        "display_name": name,
                        "created_at": "2026-09-21T00:00:00Z",
                        "lifecycle": "active",
                        "deprecated_at": null,
                        "retires_at": null,
                        "line": line,
                        "max_input_tokens": 1_000_000,
                        "max_tokens": 128_000,
                    })
                })
                .collect();
            json!({
                "data": data,
                "first_id": ANTHROPIC_MODELS[0].0,
                "has_more": false,
                "last_id": ANTHROPIC_MODELS[ANTHROPIC_MODELS.len() - 1].0,
            })
        }
        Profile::Gemini => {
            let data: Vec<Value> = GEMINI_MODELS
                .iter()
                .map(|id| {
                    json!({
                        "id": id,
                        "object": "model",
                        "created": 1_763_000_000_u64,
                        "owned_by": "google",
                    })
                })
                .collect();
            json!({ "object": "list", "data": data })
        }
    }
}

/// The answer of a refusal: the status and the profile's own error body with `message`.
fn refusal(status: StatusCode, profile: Profile, message: &str) -> Response {
    let body = match profile {
        Profile::Meta => json!({
            "error": { "message": message, "type": error_type(status), "param": null, "code": null },
        }),
        Profile::Anthropic => json!({
            "type": "error",
            "error": { "type": error_type(status), "message": message },
        }),
        Profile::Gemini => json!([{
            "error": { "code": status.as_u16(), "message": message, "status": google_status(status) },
        }]),
    };
    (status, Json(body)).into_response()
}

/// The status name of Google's API for an HTTP status.
fn google_status(status: StatusCode) -> &'static str {
    match status.as_u16() {
        400 => "INVALID_ARGUMENT",
        401 => "UNAUTHENTICATED",
        403 => "PERMISSION_DENIED",
        404 => "NOT_FOUND",
        429 => "RESOURCE_EXHAUSTED",
        503 => "UNAVAILABLE",
        _ => "INTERNAL",
    }
}

/// The error type of a status, as the Anthropic profile names it.
fn error_type(status: StatusCode) -> &'static str {
    match status.as_u16() {
        400 => "invalid_request_error",
        401 => "authentication_error",
        404 => "not_found_error",
        429 => "rate_limit_error",
        529 => "overloaded_error",
        _ => "api_error",
    }
}

/// The answer of a limited key: `429` with `retry-after: 1`.
fn limited(profile: Profile) -> Response {
    let mut answer = refusal(StatusCode::TOO_MANY_REQUESTS, profile, "the key is limited");
    answer
        .headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from_static("1"));
    answer
}

/// The answer to a scripted reply.
fn render(profile: Profile, request: &Value, reply: Reply) -> Response {
    let events_of = |turn: &Turn| match profile {
        Profile::Gemini => chat_chunks(request, turn),
        Profile::Meta | Profile::Anthropic => events(request, turn),
    };
    match reply {
        Reply::Turn(turn) => event_stream(&events_of(&turn), None),
        Reply::Cut { turn, after } => event_stream(&events_of(&turn), Some(after)),
        Reply::Status {
            status,
            message,
            retry_after,
        } => {
            let status = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
            let mut answer = refusal(status, profile, &message);
            if let Some(seconds) = retry_after
                && let Ok(value) = HeaderValue::from_str(&seconds.to_string())
            {
                answer.headers_mut().insert(header::RETRY_AFTER, value);
            }
            answer
        }
    }
}

/// How long a cut answer waits before its error, so the pieces before it reach the client: without the pause the connection would
/// close before the headers are flushed, and the client would see no answer at all.
const CUT_PAUSE: Duration = Duration::from_millis(200);

/// The events of a turn as an event stream. Each event goes out in two pieces, split in the middle of its bytes. With `cut`, the body
/// ends with an error before that event, so the client never sees `message_stop`.
fn event_stream(events: &[String], cut: Option<usize>) -> Response {
    let mut pieces: Vec<io::Result<Vec<u8>>> = Vec::new();
    let mut cut_here = false;
    for (position, event) in events.iter().enumerate() {
        if cut == Some(position) {
            cut_here = true;
            break;
        }
        let bytes = event.as_bytes();
        let middle = bytes.len() / 2;
        pieces.push(Ok(bytes[..middle].to_vec()));
        pieces.push(Ok(bytes[middle..].to_vec()));
    }
    let body = if cut_here {
        let error = stream::once(async {
            tokio::time::sleep(CUT_PAUSE).await;
            Err::<Vec<u8>, io::Error>(io::Error::other("the stand-in cuts the answer"))
        });
        Body::from_stream(stream::iter(pieces).chain(error))
    } else {
        Body::from_stream(stream::iter(pieces))
    };
    let mut response = Response::new(body);
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream"),
    );
    response
}

/// The events of a turn in the Messages format, in order: the start of the message, a keep-alive comment and a ping, every block with
/// its start, deltas and stop, and the end of the message with its stop reason and its usage.
fn events(request: &Value, turn: &Turn) -> Vec<String> {
    let model = request
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    let mut out = vec![
        event(
            "message_start",
            &json!({
                "type": "message_start",
                "message": {
                    "id": "msg_standin",
                    "type": "message",
                    "role": "assistant",
                    "model": model,
                    "content": [],
                    "stop_reason": null,
                    "stop_sequence": null,
                    "usage": {
                        "input_tokens": turn.input_tokens,
                        "cache_creation_input_tokens": 0,
                        "cache_read_input_tokens": 0,
                        "output_tokens": 1,
                    },
                },
            }),
        ),
        ": keep-alive\n\n".to_owned(),
        event("ping", &json!({ "type": "ping" })),
    ];
    for (index, block) in turn.blocks.iter().enumerate() {
        block_events(index, block, &mut out);
    }
    let mut delta = json!({ "stop_reason": turn.stop_reason, "stop_sequence": null });
    if turn.stop_reason == "refusal" {
        delta["stop_details"] = json!({
            "type": "refusal",
            "category": "cyber",
            "explanation": "The stand-in refuses this answer.",
        });
    }
    out.push(event(
        "message_delta",
        &json!({
            "type": "message_delta",
            "delta": delta,
            "usage": { "output_tokens": turn.output_tokens },
        }),
    ));
    out.push(event("message_stop", &json!({ "type": "message_stop" })));
    out
}

/// The chunks of a turn in the Chat Completions format, in order: the role, a keep-alive comment, the text of each text block as
/// `delta.content` pieces, each tool call as `delta.tool_calls` pieces (its index, id, name and `extra_content` first, then its
/// arguments), the finish reason (`stop`, `tool_calls`, `length` or `content_filter`), the usage chunk and `[DONE]`. Thinking blocks
/// are not sent: a Chat Completions answer carries none.
fn chat_chunks(request: &Value, turn: &Turn) -> Vec<String> {
    let model = request
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    let chunk = |choice: Value| {
        data(&json!({
            "id": "chatcmpl-standin",
            "object": "chat.completion.chunk",
            "created": 1_763_000_000_u64,
            "model": model,
            "choices": [choice],
        }))
    };
    let mut out = vec![
        chunk(json!({ "index": 0, "delta": { "role": "assistant" }, "finish_reason": null })),
        ": keep-alive\n\n".to_owned(),
    ];
    let mut calls = 0_usize;
    for block in &turn.blocks {
        match block {
            Block::Text(text) => {
                for piece in pieces_of(text, 5) {
                    out.push(chunk(
                        json!({ "index": 0, "delta": { "content": piece }, "finish_reason": null }),
                    ));
                }
            }
            Block::Thinking { .. } | Block::RedactedThinking(_) => {}
            Block::ToolUse {
                id,
                name,
                input_json,
            } => {
                out.push(chunk(json!({
                    "index": 0,
                    "delta": { "tool_calls": [{
                        "index": calls,
                        "id": id,
                        "type": "function",
                        "function": { "name": name, "arguments": "" },
                        "extra_content": gemini_extra_content(calls),
                    }] },
                    "finish_reason": null,
                })));
                for piece in pieces_of(input_json, 6) {
                    out.push(chunk(json!({
                        "index": 0,
                        "delta": { "tool_calls": [{ "index": calls, "function": { "arguments": piece } }] },
                        "finish_reason": null,
                    })));
                }
                calls += 1;
            }
        }
    }
    let finish = match turn.stop_reason {
        "tool_use" => "tool_calls",
        "max_tokens" => "length",
        "refusal" => "content_filter",
        _ => "stop",
    };
    out.push(chunk(
        json!({ "index": 0, "delta": {}, "finish_reason": finish }),
    ));
    out.push(data(&json!({
        "id": "chatcmpl-standin",
        "object": "chat.completion.chunk",
        "created": 1_763_000_000_u64,
        "model": model,
        "choices": [],
        "usage": {
            "prompt_tokens": turn.input_tokens,
            "completion_tokens": turn.output_tokens,
            "total_tokens": turn.input_tokens + turn.output_tokens,
        },
    })));
    out.push("data: [DONE]\n\n".to_owned());
    out
}

/// One Chat Completions chunk: a data line without an event name.
fn data(value: &Value) -> String {
    format!("data: {value}\n\n")
}

/// The Messages view of a Chat Completions request, which [`reply_for_request`] reads: the system message is left out, a user message
/// keeps its text (a string, or its text parts as text blocks), an assistant message becomes its text block and a `tool_use` block per
/// tool call, and the `tool` messages that follow it become one user message of `tool_result` blocks.
pub fn messages_view(request: &Value) -> Value {
    let mut out: Vec<Value> = Vec::new();
    let messages = request
        .get("messages")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    for message in messages {
        match message["role"].as_str() {
            Some("user") => {
                let content = match &message["content"] {
                    Value::Array(parts) => Value::Array(
                        parts
                            .iter()
                            .filter(|part| part["type"] == "text")
                            .map(|part| json!({ "type": "text", "text": part["text"] }))
                            .collect(),
                    ),
                    other => other.clone(),
                };
                out.push(json!({ "role": "user", "content": content }));
            }
            Some("assistant") => {
                let mut blocks = Vec::new();
                if let Some(text) = message["content"].as_str()
                    && !text.is_empty()
                {
                    blocks.push(json!({ "type": "text", "text": text }));
                }
                for call in message["tool_calls"]
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or_default()
                {
                    let input: Value = call["function"]["arguments"]
                        .as_str()
                        .and_then(|arguments| serde_json::from_str(arguments).ok())
                        .unwrap_or_else(|| json!({}));
                    blocks.push(json!({
                        "type": "tool_use",
                        "id": call["id"],
                        "name": call["function"]["name"],
                        "input": input,
                    }));
                }
                out.push(json!({ "role": "assistant", "content": blocks }));
            }
            Some("tool") => {
                let result = json!({
                    "type": "tool_result",
                    "tool_use_id": message["tool_call_id"],
                    "content": message["content"],
                });
                if out.last().is_some_and(has_tool_result) {
                    if let Some(blocks) = out
                        .last_mut()
                        .and_then(|last| last["content"].as_array_mut())
                    {
                        blocks.push(result);
                    }
                } else {
                    out.push(json!({ "role": "user", "content": [result] }));
                }
            }
            _ => {}
        }
    }
    json!({ "model": request.get("model").cloned().unwrap_or(Value::Null), "messages": out })
}

/// The events of one block: its start, its deltas and its stop.
fn block_events(index: usize, block: &Block, out: &mut Vec<String>) {
    match block {
        Block::Text(text) => {
            out.push(start(index, &json!({ "type": "text", "text": "" })));
            for piece in pieces_of(text, 5) {
                out.push(delta(
                    index,
                    &json!({ "type": "text_delta", "text": piece }),
                ));
            }
        }
        Block::Thinking { text, signature } => {
            out.push(start(
                index,
                &json!({ "type": "thinking", "thinking": "", "signature": "" }),
            ));
            for piece in pieces_of(text, 5) {
                out.push(delta(
                    index,
                    &json!({ "type": "thinking_delta", "thinking": piece }),
                ));
            }
            if !signature.is_empty() {
                out.push(delta(
                    index,
                    &json!({ "type": "signature_delta", "signature": signature }),
                ));
            }
        }
        Block::RedactedThinking(data) => {
            out.push(start(
                index,
                &json!({ "type": "redacted_thinking", "data": data }),
            ));
        }
        Block::ToolUse {
            id,
            name,
            input_json,
        } => {
            out.push(start(
                index,
                &json!({ "type": "tool_use", "id": id, "name": name, "input": {} }),
            ));
            for piece in pieces_of(input_json, 6) {
                out.push(delta(
                    index,
                    &json!({ "type": "input_json_delta", "partial_json": piece }),
                ));
            }
        }
    }
    out.push(event(
        "content_block_stop",
        &json!({ "type": "content_block_stop", "index": index }),
    ));
}

fn start(index: usize, content_block: &Value) -> String {
    event(
        "content_block_start",
        &json!({ "type": "content_block_start", "index": index, "content_block": content_block }),
    )
}

fn delta(index: usize, delta: &Value) -> String {
    event(
        "content_block_delta",
        &json!({ "type": "content_block_delta", "index": index, "delta": delta }),
    )
}

/// One event of the stream, with its name and its data on one line.
fn event(name: &str, data: &Value) -> String {
    format!("event: {name}\ndata: {data}\n\n")
}

/// The text cut into pieces of `size` characters, so that no piece splits a character.
fn pieces_of(text: &str, size: usize) -> Vec<String> {
    let characters: Vec<char> = text.chars().collect();
    characters
        .chunks(size)
        .map(|chunk| chunk.iter().collect())
        .collect()
}

/// The word that makes the stand-in refuse an answer: a user's message whose last text holds it gets a refusal with no block.
pub const REFUSAL_MARKER: &str = "REFUSE";

/// The word that gives the first answer of a conversation a sentence before its tool call, so that the answer has two model turns
/// with text (milestone M5-0A, item 13: an answer that spans turns is one bubble).
pub const PREFACE_MARKER: &str = "PREFACE";

/// The word that makes a later answer hold a Markdown link and a bare address (milestone M5-0A, item 11: links are plain text).
pub const LINKS_MARKER: &str = "LINKS";

/// The word that makes a later answer report this many input tokens, so that its turn spends the user's daily share (milestone
/// M5-0A, item 14). It is above the share of 400,000 tokens that the server counts by default.
pub const SPEND_MARKER: &str = "SPEND";
const SPEND_INPUT_TOKENS: u64 = 500_000;

/// The name of the assistant's one tool (`update_ticket_draft`, `server/src/assistant/prompt.rs`).
const DRAFT_TOOL: &str = "update_ticket_draft";

/// The reply to a Messages request whose key is accepted and whose queue is empty, decided by the request alone:
/// - a message whose last text holds [`REFUSAL_MARKER`] is refused (`stop_reason` `refusal`, no block, so no tool runs);
/// - a message that carries the result of a tool call gets a short question about the steps of the problem;
/// - the first message of a conversation (no assistant turn before it) gets a call of the draft tool: a bug whose title is the
///   first line of the user's text (120 characters at most) and whose description is the whole text, every other field `null`;
///   a text holding [`PREFACE_MARKER`] puts a sentence of its own before the call;
/// - any other message gets a short answer; a text holding [`LINKS_MARKER`] adds a link, and one holding [`SPEND_MARKER`] reports
///   [`SPEND_INPUT_TOKENS`] input tokens. The answers do not name the model: the model a request asks for is read through
///   `GET /__requests` ([`StandIn::requested_models`]), so a recorded walk shows no test marker (milestone M7 review);
/// - when the latest text of the user is written in Spanish, the question and the answers are in Spanish too
///   ([`written_in_spanish`]), so a conversation in Spanish reads in one language (milestone M7-C).
pub fn reply_for_request(request: &Value) -> Reply {
    let messages = request
        .get("messages")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let Some(last) = messages.last() else {
        return Reply::Turn(Turn::text("Thank you, I have noted it."));
    };
    if has_tool_result(last) {
        let question = if written_in_spanish(messages) {
            "¿Qué pasos permiten reproducir el problema?"
        } else {
            "Which steps reproduce the problem?"
        };
        return Reply::Turn(Turn::text(question));
    }
    let text = last_text(last).unwrap_or_default();
    if text.contains(REFUSAL_MARKER) {
        return Reply::Turn(Turn {
            blocks: Vec::new(),
            stop_reason: "refusal",
            input_tokens: 12,
            output_tokens: 3,
        });
    }
    if messages
        .iter()
        .any(|message| message["role"] == "assistant")
    {
        let spanish = written_in_spanish(messages);
        let mut answer = Turn::text(if spanish {
            "Gracias, lo he anotado."
        } else {
            "Thank you, I have noted it."
        });
        if text.contains(LINKS_MARKER) {
            answer = Turn::text(&if spanish {
                "Gracias, lo he anotado. Consulta [el portal de Taskel](https://portal.example.test/login) o \
                 https://help.example.test/faq."
                    .to_owned()
            } else {
                "Thank you, I have noted it. See [the Taskel portal](https://portal.example.test/login) or \
                 https://help.example.test/faq."
                    .to_owned()
            });
        }
        if text.contains(SPEND_MARKER) {
            answer.input_tokens = SPEND_INPUT_TOKENS;
        }
        return Reply::Turn(answer);
    }
    let mut blocks = Vec::new();
    if text.contains(PREFACE_MARKER) {
        blocks.push(Block::Text("Voy a anotar el ticket.".to_owned()));
    }
    blocks.push(Block::ToolUse {
        id: "toolu_standin_draft".to_owned(),
        name: DRAFT_TOOL.to_owned(),
        input_json: draft_of(&text),
    });
    Reply::Turn(Turn {
        blocks,
        stop_reason: "tool_use",
        input_tokens: 40,
        output_tokens: 20,
    })
}

/// The reply to a request that finds the queue empty, by the answers of the stand-in.
fn default_reply(answers: Answers, request: &Value) -> Reply {
    match answers {
        Answers::Fixed => Reply::Turn(Turn::text("Scripted answer.")),
        Answers::FromRequest => reply_for_request(request),
    }
}

/// Whether a message carries the result of a tool call.
fn has_tool_result(message: &Value) -> bool {
    message["content"]
        .as_array()
        .is_some_and(|blocks| blocks.iter().any(|block| block["type"] == "tool_result"))
}

/// The last text of a message: the text of a string content, or the last text block of a list of blocks.
fn last_text(message: &Value) -> Option<String> {
    match &message["content"] {
        Value::String(text) => Some(text.clone()),
        Value::Array(blocks) => blocks
            .iter()
            .rev()
            .find(|block| block["type"] == "text")
            .and_then(|block| block["text"].as_str())
            .map(str::to_owned),
        _ => None,
    }
}

/// The letters that Spanish uses and English does not.
const SPANISH_LETTERS: &str = "¿¡ñÑáéíóúÁÉÍÓÚ";

/// Words that Spanish uses and English does not, in lower case. A text without any accent can still be Spanish ("el precio no se
/// actualiza"), so a word of this list decides as well.
const SPANISH_WORDS: &[&str] = &[
    "el", "la", "los", "las", "del", "de", "que", "por", "para", "con", "una", "pero", "cuando",
    "tengo", "puedo", "hola", "gracias", "buenos", "también", "porque", "ya", "al", "es", "se",
    "lo", "mi", "mis", "y",
];

/// Whether a text is written in Spanish: it has a letter that only Spanish uses, or one of [`SPANISH_WORDS`].
fn is_spanish(text: &str) -> bool {
    text.chars().any(|letter| SPANISH_LETTERS.contains(letter))
        || text
            .split(|letter: char| !letter.is_alphabetic())
            .any(|word| {
                let lower = word.to_lowercase();
                SPANISH_WORDS.contains(&lower.as_str())
            })
}

/// Whether the latest text that the user wrote is in Spanish, so that the stand-in answers as a model does: in the language the
/// user writes (the assistant's prompt asks for it, `assistant/prompt.rs`). The server puts the context of a message before the
/// user's own text, so the last text block of the latest user message decides; a context block never does.
fn written_in_spanish(messages: &[Value]) -> bool {
    messages
        .iter()
        .rev()
        .filter(|message| message["role"] == "user")
        .find_map(last_text)
        .is_some_and(|text| is_spanish(&text))
}

/// The input of the draft tool for the first message of a conversation: a bug, its title and its description.
fn draft_of(text: &str) -> String {
    let title: String = text
        .lines()
        .next()
        .unwrap_or_default()
        .trim()
        .chars()
        .take(120)
        .collect();
    json!({
        "kind": "bug",
        "priority": null,
        "project": null,
        "title": title,
        "description": text,
        "steps_to_reproduce": null,
        "expected_behavior": null,
        "actual_behavior": null,
        "environment": null,
    })
    .to_string()
}

/// Any other path: the JSON error of the stand-in.
async fn not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(json!({ "error": { "message": "the stand-in has no such path" } })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(messages: Value) -> Value {
        json!({ "model": "claude-haiku-5-5", "messages": messages })
    }

    /// A user message as the server builds it: the context block first, the user's own text last.
    fn user(text: &str) -> Value {
        json!({
            "role": "user",
            "content": [
                { "type": "text", "text": "Context: the interface language and the projects." },
                { "type": "text", "text": text },
            ],
        })
    }

    fn turn_of(reply: Reply) -> Turn {
        match reply {
            Reply::Turn(turn) => turn,
            other => panic!("expected a turn, got {other:?}"),
        }
    }

    fn text_of(turn: &Turn) -> String {
        match turn.blocks.as_slice() {
            [Block::Text(text)] => text.clone(),
            other => panic!("expected one text block, got {other:?}"),
        }
    }

    #[test]
    fn a_first_message_gets_a_bug_draft_as_a_tool_call() {
        let turn = turn_of(reply_for_request(&request(json!([user(
            "The export button does nothing.\nIt happens every time."
        )]))));
        assert_eq!(turn.stop_reason, "tool_use");
        let [
            Block::ToolUse {
                name, input_json, ..
            },
        ] = turn.blocks.as_slice()
        else {
            panic!("expected one tool call, got {:?}", turn.blocks);
        };
        assert_eq!(name, DRAFT_TOOL);
        let input: Value = serde_json::from_str(input_json).expect("the input is JSON");
        assert_eq!(input["kind"], "bug");
        assert_eq!(input["title"], "The export button does nothing.");
        assert_eq!(
            input["description"],
            "The export button does nothing.\nIt happens every time."
        );
        assert_eq!(input["steps_to_reproduce"], Value::Null);
        assert_eq!(input["priority"], Value::Null);
    }

    #[test]
    fn a_title_is_cut_to_120_characters() {
        let long = "é".repeat(300);
        let turn = turn_of(reply_for_request(&request(json!([user(&long)]))));
        let [Block::ToolUse { input_json, .. }] = turn.blocks.as_slice() else {
            panic!("expected one tool call");
        };
        let input: Value = serde_json::from_str(input_json).expect("the input is JSON");
        assert_eq!(
            input["title"].as_str().map(|title| title.chars().count()),
            Some(120)
        );
    }

    #[test]
    fn after_the_tool_result_a_short_question_asks_for_the_steps() {
        let result = json!({
            "role": "user",
            "content": [{ "type": "tool_result", "tool_use_id": "toolu_standin_draft", "content": "ok" }],
        });
        let messages = json!([
            user("The export button does nothing."),
            { "role": "assistant", "content": [{ "type": "tool_use", "id": "toolu_standin_draft", "name": DRAFT_TOOL, "input": {} }] },
            result,
        ]);
        let turn = turn_of(reply_for_request(&request(messages)));
        assert_eq!(turn.stop_reason, "end_turn");
        // The answer names no model: the test marker of the recorded walk is gone (milestone M7 review).
        assert_eq!(text_of(&turn), "Which steps reproduce the problem?");
    }

    #[test]
    fn the_requested_models_are_the_models_of_the_messages_requests_only() {
        let post = |body: Value| Recorded {
            profile: Profile::Anthropic,
            method: "POST".to_owned(),
            path: "/v1/messages".to_owned(),
            query: None,
            headers: Vec::new(),
            body,
        };
        let recorded = vec![
            post(request(json!([user("First.")]))),
            Recorded {
                profile: Profile::Anthropic,
                method: "GET".to_owned(),
                path: "/v1/models".to_owned(),
                query: None,
                headers: Vec::new(),
                body: Value::Null,
            },
            post(json!({ "model": "muse-ember-1.0", "messages": [] })),
            post(json!("not an object")),
        ];
        assert_eq!(
            models_of(&recorded),
            vec!["claude-haiku-5-5".to_owned(), "muse-ember-1.0".to_owned()]
        );
    }

    #[test]
    fn a_marker_word_is_refused_with_no_block() {
        let turn = turn_of(reply_for_request(&request(json!([user(
            "Please REFUSE this one."
        )]))));
        assert_eq!(turn.stop_reason, "refusal");
        assert!(turn.blocks.is_empty());
    }

    #[test]
    fn a_later_message_gets_a_text_answer_without_a_test_marker() {
        let messages = json!([
            user("The export button does nothing."),
            { "role": "assistant", "content": [{ "type": "text", "text": "Which steps?" }] },
            user("Firefox 140 on Ubuntu."),
        ]);
        let turn = turn_of(reply_for_request(&request(messages)));
        assert_eq!(turn.stop_reason, "end_turn");
        assert_eq!(text_of(&turn), "Thank you, I have noted it.");
    }

    #[test]
    fn a_marker_in_an_earlier_message_does_not_refuse_the_last_one() {
        let messages = json!([
            user("REFUSE this one."),
            { "role": "assistant", "content": [{ "type": "text", "text": "No." }] },
            user("A different question."),
        ]);
        let turn = turn_of(reply_for_request(&request(messages)));
        assert_eq!(turn.stop_reason, "end_turn");
    }

    #[test]
    fn the_answers_of_an_empty_queue_follow_the_setting() {
        let turn = turn_of(default_reply(
            Answers::Fixed,
            &request(json!([user("Anything.")])),
        ));
        assert_eq!(text_of(&turn), "Scripted answer.");
        let turn = turn_of(default_reply(
            Answers::FromRequest,
            &request(json!([user("Anything.")])),
        ));
        assert_eq!(turn.stop_reason, "tool_use");
    }

    #[test]
    fn a_preface_marker_puts_a_sentence_before_the_tool_call() {
        let first = request(json!([user("PREFACE: the export button does nothing.")]));
        let turn = turn_of(reply_for_request(&first));
        assert_eq!(turn.stop_reason, "tool_use");
        assert_eq!(turn.blocks.len(), 2, "{:?}", turn.blocks);
        assert!(
            matches!(&turn.blocks[0], Block::Text(text) if text == "Voy a anotar el ticket."),
            "{:?}",
            turn.blocks
        );
        assert!(
            matches!(&turn.blocks[1], Block::ToolUse { name, .. } if name == DRAFT_TOOL),
            "{:?}",
            turn.blocks
        );
    }

    #[test]
    fn without_the_preface_marker_the_first_answer_is_the_tool_call_alone() {
        let first = request(json!([user("The export button does nothing.")]));
        let turn = turn_of(reply_for_request(&first));
        assert_eq!(turn.blocks.len(), 1, "{:?}", turn.blocks);
        assert!(matches!(&turn.blocks[0], Block::ToolUse { .. }));
    }

    #[test]
    fn a_links_marker_answers_with_a_markdown_link_and_a_bare_address() {
        let later = request(json!([
            user("The export button does nothing."),
            { "role": "assistant", "content": [{ "type": "text", "text": "Which steps?" }] },
            user("LINKS, please."),
        ]));
        let text = text_of(&turn_of(reply_for_request(&later)));
        assert!(
            text.contains("[the Taskel portal](https://portal.example.test/login)"),
            "{text}"
        );
        assert!(text.contains("https://help.example.test/faq"), "{text}");
    }

    #[test]
    fn a_spend_marker_reports_enough_input_tokens_to_spend_a_share() {
        let later = request(json!([
            user("The export button does nothing."),
            { "role": "assistant", "content": [{ "type": "text", "text": "Which steps?" }] },
            user("SPEND, please."),
        ]));
        let turn = turn_of(reply_for_request(&later));
        assert_eq!(turn.stop_reason, "end_turn");
        assert!(turn.input_tokens >= 400_000, "{}", turn.input_tokens);
    }

    #[test]
    fn a_conversation_written_in_spanish_asks_its_question_in_spanish() {
        let result = json!({
            "role": "user",
            "content": [{ "type": "tool_result", "tool_use_id": "toolu_standin_draft", "content": "ok" }],
        });
        let messages = json!([
            user("El precio no se actualiza al cambiar la tarifa."),
            { "role": "assistant", "content": [{ "type": "tool_use", "id": "toolu_standin_draft", "name": DRAFT_TOOL, "input": {} }] },
            result,
        ]);
        let turn = turn_of(reply_for_request(&request(messages)));
        assert_eq!(turn.stop_reason, "end_turn");
        // The answer names no model (milestone M7 review): the question is the whole text.
        assert_eq!(
            text_of(&turn),
            "¿Qué pasos permiten reproducir el problema?"
        );
    }

    #[test]
    fn a_chat_completions_request_is_read_through_its_messages_view() {
        let chat = json!({
            "model": "gemini-3.8-flash",
            "messages": [
                { "role": "system", "content": "You help." },
                { "role": "user", "content": [
                    { "type": "text", "text": "Context: the projects." },
                    { "type": "text", "text": "The export button does nothing." }
                ] },
            ],
        });
        let turn = turn_of(reply_for_request(&messages_view(&chat)));
        assert_eq!(turn.stop_reason, "tool_use");
        let [Block::ToolUse { input_json, .. }] = turn.blocks.as_slice() else {
            panic!("expected one tool call, got {:?}", turn.blocks);
        };
        let input: Value = serde_json::from_str(input_json).expect("the input is JSON");
        assert_eq!(
            input["title"], "The export button does nothing.",
            "the user's own text part decides, not the context"
        );

        let after_tool = json!({
            "model": "gemini-3.8-flash",
            "messages": [
                { "role": "user", "content": [{ "type": "text", "text": "The export button does nothing." }] },
                { "role": "assistant", "content": null, "tool_calls": [{
                    "id": "toolu_standin_draft", "type": "function",
                    "function": { "name": DRAFT_TOOL, "arguments": "{\"title\":\"x\"}" }
                }] },
                { "role": "tool", "tool_call_id": "toolu_standin_draft", "content": "Written: title." },
            ],
        });
        let view = messages_view(&after_tool);
        assert_eq!(
            view["messages"][1]["content"][0]["input"],
            json!({ "title": "x" })
        );
        assert_eq!(view["messages"][2]["content"][0]["type"], "tool_result");
        assert_eq!(
            text_of(&turn_of(reply_for_request(&view))),
            "Which steps reproduce the problem?"
        );
    }

    #[test]
    fn a_turn_is_streamed_as_chat_completions_chunks_that_end_with_usage_and_done() {
        let request = json!({ "model": "gemini-3.8-flash", "messages": [] });
        let turn = Turn {
            blocks: vec![
                Block::Text("Hello".to_owned()),
                Block::ToolUse {
                    id: "call_a".to_owned(),
                    name: DRAFT_TOOL.to_owned(),
                    input_json: "{\"title\":\"Printer\"}".to_owned(),
                },
            ],
            stop_reason: "tool_use",
            input_tokens: 40,
            output_tokens: 20,
        };
        let chunks = chat_chunks(&request, &turn);
        assert_eq!(chunks.last().map(String::as_str), Some("data: [DONE]\n\n"));
        let values: Vec<Value> = chunks
            .iter()
            .filter_map(|chunk| chunk.strip_prefix("data: "))
            .filter_map(|data| serde_json::from_str(data.trim()).ok())
            .collect();
        let text: String = values
            .iter()
            .filter_map(|value| value["choices"][0]["delta"]["content"].as_str())
            .collect();
        assert_eq!(text, "Hello");
        let arguments: String = values
            .iter()
            .filter_map(|value| {
                value["choices"][0]["delta"]["tool_calls"][0]["function"]["arguments"].as_str()
            })
            .collect();
        assert_eq!(arguments, "{\"title\":\"Printer\"}");
        assert!(values.iter().any(|value| {
            value["choices"][0]["delta"]["tool_calls"][0]["extra_content"]
                == gemini_extra_content(0)
        }));
        assert!(
            values
                .iter()
                .any(|value| value["choices"][0]["finish_reason"] == "tool_calls")
        );
        let usage = values
            .iter()
            .find(|value| value["usage"].is_object())
            .expect("a usage chunk");
        assert_eq!(usage["usage"]["prompt_tokens"], 40);
        assert_eq!(usage["usage"]["completion_tokens"], 20);
    }

    #[test]
    fn the_gemini_list_has_the_free_tier_models_in_the_openai_shape() {
        let list = model_list(Profile::Gemini);
        assert_eq!(list["object"], "list");
        let ids: Vec<&str> = list["data"]
            .as_array()
            .expect("the data")
            .iter()
            .filter_map(|model| model["id"].as_str())
            .collect();
        assert_eq!(ids, GEMINI_MODELS);
    }

    #[test]
    fn the_language_of_a_text_is_read_from_its_accents_or_its_words() {
        assert!(is_spanish(
            "El precio no se actualiza al cambiar la tarifa."
        ));
        assert!(is_spanish("¿Cómo se hace?"));
        assert!(is_spanish("Gracias por avisarnos."));
        assert!(!is_spanish(
            "The export button does nothing when I click it."
        ));
        assert!(!is_spanish("Login fails after the password reset."));
        assert!(!is_spanish("It happens on Firefox 140 on Ubuntu 24.04."));
    }

    #[test]
    fn a_later_answer_follows_the_language_of_the_latest_user_text_not_of_its_context() {
        let spanish = request(json!([
            user("El precio no se actualiza."),
            { "role": "assistant", "content": [{ "type": "text", "text": "¿Qué pasos?" }] },
            user("Lo veo también en el móvil, ¿y en el ordenador?"),
        ]));
        // The answer names no model (milestone M7 review): it is the thanks of the language alone.
        let text = text_of(&turn_of(reply_for_request(&spanish)));
        assert_eq!(text, "Gracias, lo he anotado.");

        // The context block carries accents, but the user's own text is English: the answer stays English.
        let english = request(json!([
            user("The export button does nothing."),
            { "role": "assistant", "content": [{ "type": "text", "text": "Which steps?" }] },
            {
                "role": "user",
                "content": [
                    { "type": "text", "text": "Context: the projects are Seguimiento de envíos and Tienda online." },
                    { "type": "text", "text": "Firefox 140 on Ubuntu." },
                ],
            },
        ]));
        let text = text_of(&turn_of(reply_for_request(&english)));
        assert!(text.starts_with("Thank you, I have noted it."), "{text}");
    }
}
