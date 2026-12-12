//! The Messages client of the ticket assistant (milestone M6-A; decisions in `docs/milestones/M6-assistant.md`, "Providers"). It
//! builds the request of each profile, sends it and reads the streamed answer. It takes a connection, a model and a request, and
//! returns the answer: it knows nothing about tickets, sessions or permissions. It logs no key, no message body and no text of a
//! provider: a retry is logged with the kind of failure only. The Gemini profile speaks Chat Completions: its body and its stream are
//! translated by `assistant::chat`, behind the same [`Request`], [`MessageStream`] and events, so its callers do not tell them apart.

use std::collections::VecDeque;

use reqwest::{
    Url,
    header::{AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue},
};
use serde_json::{Value, json};
use tracing::{debug, warn};

use crate::{
    assistant::{
        chat::{self, ChatAccumulator},
        providers::{
            ANSWER_TIMEOUT, ANTHROPIC_FALLBACKS_BETA, ANTHROPIC_VERSION, MAX_ERROR_BYTES,
            ProviderClient, ProviderError, STREAM_IDLE_TIMEOUT, is_key_error, messages_path,
        },
        sse::SseParser,
        stream::{Accumulator, Event},
    },
    domain::{assistant::Effort, model_connections::ModelProvider},
    secrets::ApiKey,
};

/// The models that accept the `fallbacks` parameter (the `claude-api` skill, "Refusal fallbacks"; Haiku 5.5 has none). For them the
/// server retries a refused turn on another model.
const FALLBACK_MODELS: [&str; 5] = [
    "claude-fable-5-2",
    "claude-fable-5-1",
    "claude-opus-5-5",
    "claude-opus-5",
    "claude-sonnet-5-5",
];

/// Where a call goes and with which key: the connection's provider, its origin (the connection's own address when the operator
/// allows one, the provider's fixed address otherwise) and its key.
#[derive(Debug, Clone, Copy)]
pub struct Endpoint<'a> {
    pub provider: ModelProvider,
    pub base: &'a str,
    pub key: &'a ApiKey,
}

/// One tool of the constant tools array of the assistant.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    /// The JSON Schema of the input, sent as it is. The profile adds `strict`.
    pub input_schema: Value,
}

/// What the exchange asks of the model for one turn. The profile of the connection builds the request body from it.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub model: String,
    pub max_tokens: u32,
    pub effort: Effort,
    /// The constant system prompt.
    pub system: String,
    /// The constant tools array, in the same order on every turn.
    pub tools: Vec<ToolSpec>,
    /// The history: `{"role": ..., "content": [...]}` objects, each block exactly as it was stored.
    pub messages: Vec<Value>,
}

/// Whether `model` accepts the `fallbacks` parameter.
pub fn accepts_fallbacks(model: &str) -> bool {
    FALLBACK_MODELS.contains(&model)
}

/// The name of an effort level on the wire (`output_config.effort`).
pub const fn effort_name(effort: Effort) -> &'static str {
    match effort {
        Effort::Low => "low",
        Effort::Medium => "medium",
        Effort::High => "high",
        Effort::Xhigh => "xhigh",
        Effort::Max => "max",
    }
}

/// The request body of `provider`'s profile for `request`. The Meta profile sends the fields its documentation lists: `system` as a
/// string, and each tool with `strict`. It sends no cache mark (its caching needs none, its documentation says), no
/// `eager_input_streaming` (its documentation does not list it) and no `fallbacks`. The Anthropic profile adds a cache mark on the
/// system prompt, `eager_input_streaming` on every tool, and `fallbacks` for the models that accept it. Both send `stream`,
/// `tool_choice` set to `auto` and `output_config.effort`; neither configures thinking, so the provider's own default applies. The
/// Gemini profile's body is the Chat Completions one of [`chat::body`].
pub fn body(provider: ModelProvider, request: &Request) -> Result<Value, ProviderError> {
    if provider == ModelProvider::Gemini {
        return chat::body(request);
    }
    if !request.effort.accepted_by(provider) {
        return Err(ProviderError::Unsupported);
    }
    let anthropic = provider == ModelProvider::Anthropic;
    let system = if anthropic {
        json!([{
            "type": "text",
            "text": request.system,
            "cache_control": { "type": "ephemeral" },
        }])
    } else {
        Value::String(request.system.clone())
    };
    let mut body = json!({
        "model": request.model,
        "max_tokens": request.max_tokens,
        "stream": true,
        "system": system,
        "messages": request.messages,
        "output_config": { "effort": effort_name(request.effort) },
    });
    if !request.tools.is_empty() {
        body["tools"] = Value::Array(
            request
                .tools
                .iter()
                .map(|tool| tool_body(tool, anthropic))
                .collect(),
        );
        body["tool_choice"] = json!({ "type": "auto" });
    }
    if anthropic && accepts_fallbacks(&request.model) {
        body["fallbacks"] = json!("default");
    }
    Ok(body)
}

/// One tool of the body: its name, description and schema, strict, and streamed eagerly on the Anthropic profile.
fn tool_body(tool: &ToolSpec, eager: bool) -> Value {
    let mut entry = json!({
        "name": tool.name,
        "description": tool.description,
        "input_schema": tool.input_schema,
        "strict": true,
    });
    if eager {
        entry["eager_input_streaming"] = json!(true);
    }
    entry
}

/// The headers of a Messages request. The Meta and Gemini profiles send the key as a bearer. The Anthropic profile sends it as
/// `x-api-key` with the version, and the beta value of `fallbacks` when the body carries it. All send the JSON content type.
pub fn message_headers(
    provider: ModelProvider,
    key: &ApiKey,
    body: &Value,
) -> Result<HeaderMap, ProviderError> {
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    match provider {
        ModelProvider::Meta | ModelProvider::Gemini => {
            let mut value = HeaderValue::from_str(&format!("Bearer {}", key.as_str()))
                .map_err(|_| ProviderError::KeyRejected)?;
            // The header that carries the key is sensitive, so HTTP stacks keep it out of their output (M5-0S, item 5).
            value.set_sensitive(true);
            headers.insert(AUTHORIZATION, value);
        }
        ModelProvider::Anthropic => {
            let mut value =
                HeaderValue::from_str(key.as_str()).map_err(|_| ProviderError::KeyRejected)?;
            value.set_sensitive(true);
            headers.insert(HeaderName::from_static("x-api-key"), value);
            headers.insert(
                HeaderName::from_static("anthropic-version"),
                HeaderValue::from_static(ANTHROPIC_VERSION),
            );
            if body.get("fallbacks").is_some() {
                headers.insert(
                    HeaderName::from_static("anthropic-beta"),
                    HeaderValue::from_static(ANTHROPIC_FALLBACKS_BETA),
                );
            }
        }
    }
    Ok(headers)
}

/// The address of the endpoint that answers a turn of `provider` at `base` (Messages, or Chat Completions for Gemini), or `None`
/// when that is not a URL.
pub fn messages_url(provider: ModelProvider, base: &str) -> Option<Url> {
    Url::parse(&format!("{base}{}", messages_path(provider))).ok()
}

/// Whether a 400 answer is the binding error: a thinking block that the provider no longer binds to the history. Its text names
/// that and nothing the client keeps; it is read here and never returned or logged.
fn is_binding_error(answer: &Value) -> bool {
    answer
        .pointer("/error/message")
        .and_then(Value::as_str)
        .is_some_and(|message| {
            message
                .to_ascii_lowercase()
                .contains("bound to a different conversation")
        })
}

/// Removes every thinking block from the assistant turns of a body: the recovery of the binding error that the milestone allows.
/// The other blocks and the order of the turns stay as they are.
fn without_thinking(body: &mut Value) {
    let Some(messages) = body.get_mut("messages").and_then(Value::as_array_mut) else {
        return;
    };
    for message in messages.iter_mut() {
        if message.get("role").and_then(Value::as_str) != Some("assistant") {
            continue;
        }
        if let Some(content) = message.get_mut("content").and_then(Value::as_array_mut) {
            content.retain(|block| {
                !matches!(
                    block.get("type").and_then(Value::as_str),
                    Some("thinking" | "redacted_thinking")
                )
            });
        }
    }
}

/// The outcome of one request.
enum Attempt {
    /// The answer has started; its stream is read from here.
    Open(reqwest::Response),
    /// A failure that sending the request again may cure.
    Retry(ProviderError),
    /// The provider answered 400 with the binding error.
    Binding,
    /// A failure that sending the request again does not cure.
    Fail(ProviderError),
}

impl ProviderClient {
    /// Sends `request` to `endpoint` and opens its streamed answer. Before the answer starts, a 429, a 5xx and a request that gets no
    /// answer in time are retried after each pause of the client, so at most three requests go out. The Anthropic profile retries
    /// the binding error once, without the thinking blocks of the history. A key the provider refuses (for Gemini also a 400 that
    /// names the key, `providers::is_key_error`), a model it does not know and any other refused request are not retried.
    pub async fn stream(
        &self,
        endpoint: Endpoint<'_>,
        request: &Request,
    ) -> Result<MessageStream, ProviderError> {
        let mut body = body(endpoint.provider, request)?;
        let url =
            messages_url(endpoint.provider, endpoint.base).ok_or(ProviderError::Unreachable)?;
        let headers = message_headers(endpoint.provider, endpoint.key, &body)?;
        let mut pauses = self.pauses.iter();
        let mut tries = 1_u32;
        let mut stripped = false;
        loop {
            match self.attempt(endpoint.provider, &url, &headers, &body).await {
                Attempt::Open(answer) => {
                    return Ok(MessageStream::new(answer, endpoint.provider));
                }
                Attempt::Retry(error) => match pauses.next() {
                    Some(pause) => {
                        warn!(
                            provider = ?endpoint.provider,
                            tries,
                            error = %error,
                            "a model call failed before its answer; retrying after a pause"
                        );
                        tries += 1;
                        tokio::time::sleep(*pause).await;
                    }
                    None => return Err(error),
                },
                Attempt::Binding if endpoint.provider == ModelProvider::Anthropic && !stripped => {
                    debug!(
                        provider = ?endpoint.provider,
                        "the provider rejected a thinking block of the history; retrying once without the thinking blocks"
                    );
                    without_thinking(&mut body);
                    stripped = true;
                }
                Attempt::Binding => return Err(ProviderError::Refused { status: 400 }),
                Attempt::Fail(error) => return Err(error),
            }
        }
    }

    /// One request: its answer, or the kind of failure it had.
    async fn attempt(
        &self,
        provider: ModelProvider,
        url: &Url,
        headers: &HeaderMap,
        body: &Value,
    ) -> Attempt {
        let Ok(bytes) = serde_json::to_vec(body) else {
            return Attempt::Fail(ProviderError::Protocol);
        };
        let send = self
            .http
            .post(url.clone())
            .headers(headers.clone())
            .body(bytes)
            .send();
        let answer = match tokio::time::timeout(ANSWER_TIMEOUT, send).await {
            Ok(Ok(answer)) => answer,
            Ok(Err(_)) | Err(_) => return Attempt::Retry(ProviderError::Unreachable),
        };
        let status = answer.status().as_u16();
        match status {
            200..=299 => Attempt::Open(answer),
            400 => {
                let error = tokio::time::timeout(ANSWER_TIMEOUT, error_body(answer))
                    .await
                    .unwrap_or(Value::Null);
                if is_binding_error(&error) {
                    Attempt::Binding
                } else if provider == ModelProvider::Gemini && is_key_error(&error) {
                    Attempt::Fail(ProviderError::KeyRejected)
                } else {
                    Attempt::Fail(ProviderError::Refused { status: 400 })
                }
            }
            401 | 403 => Attempt::Fail(ProviderError::KeyRejected),
            404 => Attempt::Fail(ProviderError::ModelNotFound),
            429 => Attempt::Retry(ProviderError::RateLimited),
            500..=599 => Attempt::Retry(ProviderError::Unavailable),
            other => Attempt::Fail(ProviderError::Refused { status: other }),
        }
    }
}

/// Reads the start of an error body, at most [`MAX_ERROR_BYTES`], as JSON. Anything else, or a longer body, is `Null`.
async fn error_body(mut answer: reqwest::Response) -> Value {
    let mut bytes = Vec::new();
    while let Ok(Some(chunk)) = answer.chunk().await {
        if bytes.len() + chunk.len() > MAX_ERROR_BYTES {
            return Value::Null;
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

/// What reads the events of a stream: the Messages accumulator, or the Chat Completions one of the Gemini profile. Both answer the
/// same [`Event`]s.
enum Decoder {
    Messages(Accumulator),
    Chat(ChatAccumulator),
}

impl Decoder {
    fn of(provider: ModelProvider) -> Self {
        match provider {
            ModelProvider::Meta | ModelProvider::Anthropic => {
                Self::Messages(Accumulator::default())
            }
            ModelProvider::Gemini => Self::Chat(ChatAccumulator::default()),
        }
    }

    fn feed(&mut self, data: &str) -> Result<Vec<Event>, ProviderError> {
        match self {
            Self::Messages(accumulator) => accumulator.feed(data),
            Self::Chat(accumulator) => accumulator.feed(data),
        }
    }

    fn is_done(&self) -> bool {
        match self {
            Self::Messages(accumulator) => accumulator.is_done(),
            Self::Chat(accumulator) => accumulator.is_done(),
        }
    }

    /// The events that the end of the connection completes. A Messages answer is complete only at `message_stop`; a Chat Completions
    /// answer that gave its finish reason and its token counts is complete without `[DONE]`.
    fn end(&mut self) -> Result<Vec<Event>, ProviderError> {
        match self {
            Self::Messages(accumulator) if accumulator.is_done() => Ok(Vec::new()),
            Self::Messages(_) => Err(ProviderError::Interrupted),
            Self::Chat(accumulator) => accumulator.end(),
        }
    }
}

/// The streamed answer of one request. [`MessageStream::next_event`] gives its events in order and ends with [`Event::Complete`].
/// An answer that stops early, or that breaks the format, ends with an error, and then nothing is complete.
pub struct MessageStream {
    answer: reqwest::Response,
    parser: SseParser,
    decoder: Decoder,
    queue: VecDeque<Result<Event, ProviderError>>,
    finished: bool,
}

impl MessageStream {
    fn new(answer: reqwest::Response, provider: ModelProvider) -> Self {
        Self {
            answer,
            parser: SseParser::default(),
            decoder: Decoder::of(provider),
            queue: VecDeque::new(),
            finished: false,
        }
    }

    /// The next event. `None` comes after the complete answer, once every event was read.
    pub async fn next_event(&mut self) -> Result<Option<Event>, ProviderError> {
        loop {
            if let Some(item) = self.queue.pop_front() {
                return item.map(Some);
            }
            if self.finished {
                return Ok(None);
            }
            match tokio::time::timeout(STREAM_IDLE_TIMEOUT, self.answer.chunk()).await {
                Ok(Ok(Some(bytes))) => self.read(&bytes),
                Ok(Ok(None)) => {
                    self.finished = true;
                    match self.decoder.end() {
                        Ok(events) => self.queue.extend(events.into_iter().map(Ok)),
                        Err(error) => self.queue.push_back(Err(error)),
                    }
                }
                Ok(Err(_)) | Err(_) => {
                    self.finished = true;
                    self.queue.push_back(Err(ProviderError::Interrupted));
                }
            }
        }
    }

    /// Reads one piece of the stream. Its events are queued in order, and the first failure ends the stream.
    fn read(&mut self, bytes: &[u8]) {
        let events = match self.parser.push(bytes) {
            Ok(events) => events,
            Err(_) => {
                self.finished = true;
                self.queue.push_back(Err(ProviderError::Protocol));
                return;
            }
        };
        for event in events {
            match self.decoder.feed(&event.data) {
                Ok(decoded) => self.queue.extend(decoded.into_iter().map(Ok)),
                Err(error) => {
                    self.finished = true;
                    self.queue.push_back(Err(error));
                    return;
                }
            }
            if self.decoder.is_done() {
                self.finished = true;
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn request(model: &str, effort: Effort) -> Request {
        Request {
            model: model.to_owned(),
            max_tokens: 1_000,
            effort,
            system: "You help a customer write a ticket.".to_owned(),
            tools: vec![ToolSpec {
                name: "update_ticket_draft".to_owned(),
                description: "Writes the fields of the draft.".to_owned(),
                input_schema: json!({ "type": "object", "properties": {}, "additionalProperties": false }),
            }],
            messages: vec![json!({ "role": "user", "content": "Hello" })],
        }
    }

    fn keys_of(value: &Value) -> Vec<&str> {
        let mut keys: Vec<&str> = value
            .as_object()
            .expect("an object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        keys
    }

    #[test]
    fn the_meta_body_has_exactly_the_documented_top_level_fields() {
        let body = body(
            ModelProvider::Meta,
            &request("muse-spark-1.3", Effort::Xhigh),
        )
        .expect("the body");
        assert_eq!(
            keys_of(&body),
            [
                "max_tokens",
                "messages",
                "model",
                "output_config",
                "stream",
                "system",
                "tool_choice",
                "tools"
            ]
        );
        assert_eq!(body["system"], json!("You help a customer write a ticket."));
        assert_eq!(body["tool_choice"], json!({ "type": "auto" }));
        assert_eq!(body["output_config"], json!({ "effort": "xhigh" }));
        assert_eq!(body["tools"][0]["strict"], json!(true));
        assert!(body["tools"][0].get("eager_input_streaming").is_none());
        assert!(body["tools"][0].get("cache_control").is_none());
        assert!(body.get("fallbacks").is_none());
        assert!(body.get("thinking").is_none());
    }

    #[test]
    fn the_anthropic_body_adds_the_eager_stream_the_cache_mark_and_fallbacks_for_the_models_that_take_them()
     {
        let body = body(
            ModelProvider::Anthropic,
            &request("claude-opus-5-5", Effort::Medium),
        )
        .expect("the body");
        assert_eq!(
            keys_of(&body),
            [
                "fallbacks",
                "max_tokens",
                "messages",
                "model",
                "output_config",
                "stream",
                "system",
                "tool_choice",
                "tools"
            ]
        );
        assert_eq!(body["fallbacks"], json!("default"));
        assert_eq!(body["tools"][0]["eager_input_streaming"], json!(true));
        assert_eq!(body["tools"][0]["strict"], json!(true));
        assert_eq!(
            body["system"],
            json!([{
                "type": "text",
                "text": "You help a customer write a ticket.",
                "cache_control": { "type": "ephemeral" }
            }])
        );
        assert_eq!(body["output_config"], json!({ "effort": "medium" }));
    }

    #[test]
    fn haiku_takes_no_fallbacks_and_max_is_refused_for_meta_only() {
        let haiku = body(
            ModelProvider::Anthropic,
            &request("claude-haiku-5-5", Effort::Max),
        )
        .expect("the body");
        assert!(
            haiku.get("fallbacks").is_none(),
            "Haiku 5.5 has no fallbacks"
        );
        assert_eq!(haiku["output_config"], json!({ "effort": "max" }));

        assert_eq!(
            body(ModelProvider::Meta, &request("muse-spark-1.3", Effort::Max)),
            Err(ProviderError::Unsupported)
        );
    }

    #[test]
    fn the_meta_headers_are_the_bearer_and_the_json_type_only() {
        let key = ApiKey::new("sk-test-meta-1234".to_owned());
        let body =
            body(ModelProvider::Meta, &request("muse-spark-1.3", Effort::Low)).expect("body");
        let headers = message_headers(ModelProvider::Meta, &key, &body).expect("headers");
        let mut names: Vec<&str> = headers.keys().map(HeaderName::as_str).collect();
        names.sort_unstable();
        assert_eq!(names, ["authorization", "content-type"]);
        assert_eq!(
            headers.get(AUTHORIZATION).expect("bearer"),
            "Bearer sk-test-meta-1234"
        );
        assert!(
            headers.get(AUTHORIZATION).expect("bearer").is_sensitive(),
            "the bearer carries the key, so it is sensitive (M5-0S, item 5)"
        );
        assert_eq!(
            headers.get(CONTENT_TYPE).expect("content type"),
            "application/json"
        );
    }

    #[test]
    fn the_anthropic_headers_are_the_key_the_version_and_the_beta_only_with_fallbacks() {
        let key = ApiKey::new("sk-test-anthropic-1234".to_owned());

        let opus = body(
            ModelProvider::Anthropic,
            &request("claude-opus-5-5", Effort::High),
        )
        .expect("body");
        let headers = message_headers(ModelProvider::Anthropic, &key, &opus).expect("headers");
        let mut names: Vec<&str> = headers.keys().map(HeaderName::as_str).collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "anthropic-beta",
                "anthropic-version",
                "content-type",
                "x-api-key"
            ]
        );
        assert_eq!(
            headers.get("x-api-key").expect("key"),
            "sk-test-anthropic-1234"
        );
        assert!(
            headers.get("x-api-key").expect("key").is_sensitive(),
            "the key header is sensitive (M5-0S, item 5)"
        );
        assert_eq!(
            headers.get("anthropic-version").expect("version"),
            ANTHROPIC_VERSION
        );
        assert_eq!(
            headers.get("anthropic-beta").expect("beta"),
            ANTHROPIC_FALLBACKS_BETA
        );
        assert!(headers.get(AUTHORIZATION).is_none());

        let haiku = body(
            ModelProvider::Anthropic,
            &request("claude-haiku-5-5", Effort::High),
        )
        .expect("body");
        let headers = message_headers(ModelProvider::Anthropic, &key, &haiku).expect("headers");
        assert!(headers.get("anthropic-beta").is_none());
    }

    #[test]
    fn the_addresses_of_the_two_profiles() {
        assert_eq!(
            messages_url(ModelProvider::Meta, ModelProvider::Meta.fixed_base())
                .expect("a URL")
                .as_str(),
            "https://api.meta.ai/v1/messages"
        );
        assert_eq!(
            messages_url(
                ModelProvider::Anthropic,
                ModelProvider::Anthropic.fixed_base()
            )
            .expect("a URL")
            .as_str(),
            "https://api.anthropic.com/v1/messages"
        );
        assert_eq!(
            messages_url(ModelProvider::Anthropic, "http://127.0.0.1:9000")
                .expect("a URL")
                .as_str(),
            "http://127.0.0.1:9000/v1/messages"
        );
    }

    #[test]
    fn the_gemini_profile_sends_the_chat_completions_body_with_the_bearer_to_its_own_path() {
        let key = ApiKey::new("sk-test-gemini-1234".to_owned());
        let sent = body(
            ModelProvider::Gemini,
            &request("gemini-3.8-flash", Effort::High),
        )
        .expect("the body");
        assert_eq!(sent["reasoning_effort"], json!("high"));
        assert_eq!(sent["messages"][0]["role"], json!("system"));
        assert!(sent.get("output_config").is_none());
        assert!(sent.get("system").is_none());

        let headers = message_headers(ModelProvider::Gemini, &key, &sent).expect("headers");
        let mut names: Vec<&str> = headers.keys().map(HeaderName::as_str).collect();
        names.sort_unstable();
        assert_eq!(names, ["authorization", "content-type"]);
        assert_eq!(
            headers.get(AUTHORIZATION).expect("bearer"),
            "Bearer sk-test-gemini-1234"
        );
        assert!(headers.get(AUTHORIZATION).expect("bearer").is_sensitive());

        assert_eq!(
            messages_url(ModelProvider::Gemini, ModelProvider::Gemini.fixed_base())
                .expect("a URL")
                .as_str(),
            "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions"
        );
        assert_eq!(
            body(
                ModelProvider::Gemini,
                &request("gemini-3.8-flash", Effort::Xhigh)
            ),
            Err(ProviderError::Unsupported),
            "Gemini takes low, medium and high only"
        );
    }

    #[test]
    fn the_binding_error_is_recognised_and_thinking_blocks_are_removed_from_the_history() {
        let binding = json!({ "type": "error", "error": { "type": "invalid_request_error", "message": "Invalid `signature` in `thinking` block. The block is bound to a different conversation." } });
        assert!(is_binding_error(&binding));
        let other = json!({ "type": "error", "error": { "type": "invalid_request_error", "message": "messages: roles must alternate" } });
        assert!(!is_binding_error(&other));
        let meta = json!({ "error": { "message": "The block is bound to a different conversation", "type": "invalid_request_error" } });
        assert!(is_binding_error(&meta));

        let mut history = json!({
            "messages": [
                { "role": "user", "content": "hi" },
                { "role": "assistant", "content": [
                    { "type": "thinking", "thinking": "", "signature": "s" },
                    { "type": "text", "text": "answer" },
                    { "type": "tool_use", "id": "t", "name": "n", "input": {} }
                ] },
                { "role": "user", "content": [{ "type": "tool_result", "tool_use_id": "t", "content": "ok" }] }
            ]
        });
        without_thinking(&mut history);
        assert_eq!(
            history["messages"][1]["content"],
            json!([
                { "type": "text", "text": "answer" },
                { "type": "tool_use", "id": "t", "name": "n", "input": {} }
            ])
        );
        assert_eq!(
            history["messages"][0]["content"],
            json!("hi"),
            "user turns stay"
        );
        assert_eq!(
            history["messages"][2]["content"][0]["type"],
            json!("tool_result")
        );
    }

    /// The pauses that a test uses between the retries, so that the tests stay short.
    fn quick() -> ProviderClient {
        ProviderClient::with_pauses([Duration::from_millis(1), Duration::from_millis(1)])
    }

    #[test]
    fn a_client_is_built_with_the_pauses_it_is_given() {
        assert_eq!(
            quick().pauses,
            [Duration::from_millis(1), Duration::from_millis(1)]
        );
    }
}
