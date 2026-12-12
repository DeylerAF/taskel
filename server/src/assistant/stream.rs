//! The events of a Messages answer and the blocks they build (milestone M6-A; decisions in `docs/milestones/M6-assistant.md`).
//! [`Accumulator`] reads the JSON of each server-sent event and answers the typed [`Event`]s it completes. Every content block is
//! kept exactly as the provider sent it, so the history can send it back unchanged, and blocks are read by their `type`, never
//! by their position. A tool call's input is parsed strictly when its block ends: text that is not one JSON object is an error
//! value, never a shorter object.

use std::fmt;

use serde_json::{Map, Value};

use crate::assistant::providers::ProviderError;

/// Why the model stopped (`stop_reason`). `Other` holds every value this client does not act on (`stop_sequence`, `pause_turn`,
/// and any later value).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    EndTurn,
    ToolUse,
    MaxTokens,
    Refusal,
    Other,
}

impl StopReason {
    fn parse(text: &str) -> Self {
        match text {
            "end_turn" => Self::EndTurn,
            "tool_use" => Self::ToolUse,
            "max_tokens" => Self::MaxTokens,
            "refusal" => Self::Refusal,
            _ => Self::Other,
        }
    }
}

/// Token counts of an answer. Each field holds the latest value the answer reported for it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub input_tokens: u64,
    pub cache_read_input_tokens: u64,
    pub cache_creation_input_tokens: u64,
    pub output_tokens: u64,
}

impl Usage {
    /// Every counted token, input and output together, saturating at the largest count.
    pub fn total(&self) -> u64 {
        [
            self.input_tokens,
            self.cache_read_input_tokens,
            self.cache_creation_input_tokens,
            self.output_tokens,
        ]
        .iter()
        .fold(0, |sum, count| sum.saturating_add(*count))
    }

    /// Takes the counts that `usage` reports. A count that is absent or not a number keeps its value. True when a count changed.
    fn take(&mut self, usage: Option<&Value>) -> bool {
        let Some(usage) = usage.and_then(Value::as_object) else {
            return false;
        };
        let changed = [
            count(usage, "input_tokens", &mut self.input_tokens),
            count(
                usage,
                "cache_read_input_tokens",
                &mut self.cache_read_input_tokens,
            ),
            count(
                usage,
                "cache_creation_input_tokens",
                &mut self.cache_creation_input_tokens,
            ),
            count(usage, "output_tokens", &mut self.output_tokens),
        ];
        changed.contains(&true)
    }
}

/// Sets `slot` to the count that `usage` reports under `name`, and says whether it changed.
fn count(usage: &Map<String, Value>, name: &str, slot: &mut u64) -> bool {
    match usage.get(name).and_then(Value::as_u64) {
        Some(value) if value != *slot => {
            *slot = value;
            true
        }
        _ => false,
    }
}

/// One step of an answer, in the order the provider sent it.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// A piece of the text of the text block at `index`.
    Text { index: usize, text: String },
    /// A piece of the reasoning of the thinking block at `index`. It may be empty, because the provider can leave the text out.
    /// It is never shown to the user.
    Reasoning { index: usize, text: String },
    /// A piece of the JSON input of the tool call at `index`, as the provider streamed it.
    ToolInput { index: usize, partial_json: String },
    /// The block at `index` is complete. `block` is the block as it goes into the history.
    Block { index: usize, block: Value },
    /// The token counts, after the latest change the answer reported.
    Usage(Usage),
    /// The stop reason, when the answer reports it.
    Stop(StopReason),
    /// The answer is complete. It is the last event of a stream that did not fail.
    Complete(Message),
}

/// A complete answer.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    /// Every content block in the order of the answer, each exactly as received.
    pub content: Vec<Value>,
    pub stop_reason: StopReason,
    pub usage: Usage,
    /// The tool calls of the answer, in order: the `tool_use` blocks, read by their type.
    pub tool_calls: Vec<ToolCall>,
}

/// A tool call of an answer.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    /// The position of the block in the answer.
    pub index: usize,
    pub id: String,
    pub name: String,
    /// The input, or the reason it is not one JSON object.
    pub input: Result<Value, ToolInputError>,
}

/// The input of a tool call is not one JSON object. `raw` holds what the provider streamed, which can contain user text, so
/// `Debug` shows its length and nothing else.
#[derive(Clone, PartialEq, Eq)]
pub struct ToolInputError {
    pub raw: String,
}

impl fmt::Debug for ToolInputError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ToolInputError {{ raw: <{} bytes> }}", self.raw.len())
    }
}

/// The block that is streaming now, with what has arrived for it.
#[derive(Debug)]
enum Pending {
    /// A block that is complete when it starts (`redacted_thinking`).
    Whole(Map<String, Value>),
    Text {
        block: Map<String, Value>,
        text: String,
    },
    Thinking {
        block: Map<String, Value>,
        text: String,
        signature: String,
    },
    ToolUse {
        block: Map<String, Value>,
        partial: String,
        /// At least one `input_json_delta` came.
        streamed: bool,
    },
}

/// Builds an answer from the events of one stream.
#[derive(Default)]
pub struct Accumulator {
    /// `message_start` came.
    started: bool,
    /// `message_stop` came; the answer is complete and nothing after it is read.
    done: bool,
    usage: Usage,
    stop_reason: Option<StopReason>,
    /// The finished blocks, in order.
    blocks: Vec<Value>,
    tool_calls: Vec<ToolCall>,
    /// The block that is streaming, with its index.
    open: Option<(usize, Pending)>,
}

impl Accumulator {
    /// True once the answer is complete.
    pub fn is_done(&self) -> bool {
        self.done
    }

    /// Reads the JSON data of one event and answers the events it completes. A stream that breaks the Messages format is
    /// `Protocol`; an error event is `Stream`, marked retryable when the provider calls it temporary. The events the client does
    /// not know (`ping`, and any later one) are read and ignored.
    pub fn feed(&mut self, data: &str) -> Result<Vec<Event>, ProviderError> {
        if self.done || data.trim().is_empty() {
            return Ok(Vec::new());
        }
        let value: Value = serde_json::from_str(data).map_err(|_| ProviderError::Protocol)?;
        match value.get("type").and_then(Value::as_str) {
            Some("message_start") => self.message_start(&value),
            Some("content_block_start") => self.block_start(&value),
            Some("content_block_delta") => self.block_delta(&value),
            Some("content_block_stop") => self.block_stop(&value),
            Some("message_delta") => self.message_delta(&value),
            Some("message_stop") => self.message_stop(),
            Some("error") => Err(ProviderError::Stream {
                retryable: is_retryable(&value),
            }),
            _ => Ok(Vec::new()),
        }
    }

    fn message_start(&mut self, value: &Value) -> Result<Vec<Event>, ProviderError> {
        if self.started || value.get("message").is_none() {
            return Err(ProviderError::Protocol);
        }
        self.started = true;
        Ok(self.usage_event(value.pointer("/message/usage")))
    }

    fn block_start(&mut self, value: &Value) -> Result<Vec<Event>, ProviderError> {
        if !self.started || self.open.is_some() {
            return Err(ProviderError::Protocol);
        }
        let index = index_of(value)?;
        if index != self.blocks.len() {
            return Err(ProviderError::Protocol);
        }
        let block = value
            .get("content_block")
            .and_then(Value::as_object)
            .cloned()
            .ok_or(ProviderError::Protocol)?;
        let pending = match block.get("type").and_then(Value::as_str) {
            Some("text") => {
                let text = optional_text(&block, "text");
                Pending::Text { block, text }
            }
            Some("thinking") => {
                let text = optional_text(&block, "thinking");
                let signature = optional_text(&block, "signature");
                Pending::Thinking {
                    block,
                    text,
                    signature,
                }
            }
            Some("tool_use") => Pending::ToolUse {
                block,
                partial: String::new(),
                streamed: false,
            },
            Some("redacted_thinking") => Pending::Whole(block),
            _ => return Err(ProviderError::Protocol),
        };
        self.open = Some((index, pending));
        Ok(Vec::new())
    }

    fn block_delta(&mut self, value: &Value) -> Result<Vec<Event>, ProviderError> {
        let index = index_of(value)?;
        let delta = value
            .get("delta")
            .and_then(Value::as_object)
            .ok_or(ProviderError::Protocol)?;
        let kind = delta
            .get("type")
            .and_then(Value::as_str)
            .ok_or(ProviderError::Protocol)?;
        let (open, pending) = self.open.as_mut().ok_or(ProviderError::Protocol)?;
        if *open != index {
            return Err(ProviderError::Protocol);
        }
        match (kind, pending) {
            ("text_delta", Pending::Text { text, .. }) => {
                let piece = text_field(delta, "text")?;
                text.push_str(&piece);
                Ok(vec![Event::Text { index, text: piece }])
            }
            ("thinking_delta", Pending::Thinking { text, .. }) => {
                let piece = text_field(delta, "thinking")?;
                text.push_str(&piece);
                Ok(vec![Event::Reasoning { index, text: piece }])
            }
            ("signature_delta", Pending::Thinking { signature, .. }) => {
                signature.push_str(&text_field(delta, "signature")?);
                Ok(Vec::new())
            }
            (
                "input_json_delta",
                Pending::ToolUse {
                    partial, streamed, ..
                },
            ) => {
                let piece = text_field(delta, "partial_json")?;
                *streamed = true;
                partial.push_str(&piece);
                Ok(vec![Event::ToolInput {
                    index,
                    partial_json: piece,
                }])
            }
            // A delta this client does not know would make the stored block differ from the provider's, so it is refused.
            _ => Err(ProviderError::Protocol),
        }
    }

    fn block_stop(&mut self, value: &Value) -> Result<Vec<Event>, ProviderError> {
        let index = index_of(value)?;
        let (open, pending) = self.open.take().ok_or(ProviderError::Protocol)?;
        if open != index {
            return Err(ProviderError::Protocol);
        }
        let mut call = None;
        let block = match pending {
            Pending::Whole(block) => block,
            Pending::Text { mut block, text } => {
                block.insert("text".to_owned(), Value::String(text));
                block
            }
            Pending::Thinking {
                mut block,
                text,
                signature,
            } => {
                block.insert("thinking".to_owned(), Value::String(text));
                if !signature.is_empty() || block.contains_key("signature") {
                    block.insert("signature".to_owned(), Value::String(signature));
                }
                block
            }
            Pending::ToolUse {
                mut block,
                partial,
                streamed,
            } => {
                let input = tool_input(&partial, streamed, block.get("input"));
                let id = required_text(&block, "id")?;
                let name = required_text(&block, "name")?;
                // The stored block must be valid for the provider, so an invalid input is stored as an empty object; the tool call
                // carries the error, and the exchange answers it as a failed tool call instead of running the tool.
                let stored = match &input {
                    Ok(value) => value.clone(),
                    Err(_) => empty_object(),
                };
                block.insert("input".to_owned(), stored);
                call = Some(ToolCall {
                    index,
                    id,
                    name,
                    input,
                });
                block
            }
        };
        let block = Value::Object(block);
        if let Some(call) = call {
            self.tool_calls.push(call);
        }
        self.blocks.push(block.clone());
        Ok(vec![Event::Block { index, block }])
    }

    fn message_delta(&mut self, value: &Value) -> Result<Vec<Event>, ProviderError> {
        if !self.started || self.open.is_some() {
            return Err(ProviderError::Protocol);
        }
        let mut events = self.usage_event(value.get("usage"));
        if let Some(reason) = value.pointer("/delta/stop_reason").and_then(Value::as_str) {
            let reason = StopReason::parse(reason);
            self.stop_reason = Some(reason);
            events.push(Event::Stop(reason));
        }
        Ok(events)
    }

    fn message_stop(&mut self) -> Result<Vec<Event>, ProviderError> {
        if !self.started || self.open.is_some() {
            return Err(ProviderError::Protocol);
        }
        let stop_reason = self.stop_reason.ok_or(ProviderError::Protocol)?;
        self.done = true;
        Ok(vec![Event::Complete(Message {
            content: std::mem::take(&mut self.blocks),
            stop_reason,
            usage: self.usage,
            tool_calls: std::mem::take(&mut self.tool_calls),
        })])
    }

    /// The usage event, when the counts changed.
    fn usage_event(&mut self, usage: Option<&Value>) -> Vec<Event> {
        if self.usage.take(usage) {
            vec![Event::Usage(self.usage)]
        } else {
            Vec::new()
        }
    }
}

/// The index of a block event.
fn index_of(value: &Value) -> Result<usize, ProviderError> {
    value
        .get("index")
        .and_then(Value::as_u64)
        .and_then(|index| usize::try_from(index).ok())
        .ok_or(ProviderError::Protocol)
}

/// A string field of a block that may be missing (its start block carries empty text in practice).
fn optional_text(block: &Map<String, Value>, name: &str) -> String {
    block
        .get(name)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// A string field of a block that must be there.
fn required_text(block: &Map<String, Value>, name: &str) -> Result<String, ProviderError> {
    block
        .get(name)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or(ProviderError::Protocol)
}

/// A string field of a delta, which must be there.
fn text_field(delta: &Map<String, Value>, name: &str) -> Result<String, ProviderError> {
    required_text(delta, name)
}

/// The input of a tool call. Without any streamed piece it is the block's own input (an empty object in practice). With pieces
/// it is the strict parse of their text: text that does not parse, or parses to something other than an object, is an error that
/// keeps the text. The tolerant parsers of the SDKs would return a truncated object here, which is why this one does not. The Chat
/// Completions profile (`assistant::chat`) parses its tool calls with it too.
pub(crate) fn tool_input(
    partial: &str,
    streamed: bool,
    start: Option<&Value>,
) -> Result<Value, ToolInputError> {
    if !streamed || partial.is_empty() {
        return Ok(start
            .filter(|value| value.is_object())
            .cloned()
            .unwrap_or_else(empty_object));
    }
    match serde_json::from_str::<Value>(partial) {
        Ok(value) if value.is_object() => Ok(value),
        _ => Err(ToolInputError {
            raw: partial.to_owned(),
        }),
    }
}

pub(crate) fn empty_object() -> Value {
    Value::Object(Map::new())
}

/// Whether an error event names a condition the provider calls temporary. Anthropic nests the type under `error`; Meta puts a
/// `code` next to the message.
fn is_retryable(value: &Value) -> bool {
    let kind = value
        .pointer("/error/type")
        .or_else(|| value.get("code"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    matches!(
        kind,
        "overloaded_error"
            | "rate_limit_error"
            | "api_error"
            | "service_overloaded"
            | "rate_limit_exceeded"
            | "server_error"
            | "backend_unavailable"
            | "server_shutting_down"
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Feeds the data of each event to a new accumulator and collects what it answers. Stops at the first failure.
    fn feed_all(events: &[Value]) -> (Vec<Event>, Option<ProviderError>) {
        let mut accumulator = Accumulator::default();
        let mut out = Vec::new();
        for event in events {
            match accumulator.feed(&event.to_string()) {
                Ok(decoded) => out.extend(decoded),
                Err(error) => return (out, Some(error)),
            }
        }
        (out, None)
    }

    fn start(index: usize, block: Value) -> Value {
        json!({ "type": "content_block_start", "index": index, "content_block": block })
    }

    fn delta(index: usize, delta: Value) -> Value {
        json!({ "type": "content_block_delta", "index": index, "delta": delta })
    }

    fn stop(index: usize) -> Value {
        json!({ "type": "content_block_stop", "index": index })
    }

    fn message_start() -> Value {
        json!({ "type": "message_start", "message": { "id": "msg_1", "content": [], "usage": { "input_tokens": 9, "output_tokens": 1 } } })
    }

    fn message_end(stop_reason: &str, output_tokens: u64) -> Vec<Value> {
        vec![
            json!({ "type": "message_delta", "delta": { "stop_reason": stop_reason, "stop_sequence": null }, "usage": { "output_tokens": output_tokens } }),
            json!({ "type": "message_stop" }),
        ]
    }

    fn complete_of(events: &[Event]) -> &Message {
        match events.last() {
            Some(Event::Complete(message)) => message,
            other => panic!("the answer should end with Complete, got {other:?}"),
        }
    }

    #[test]
    fn a_text_block_is_built_from_its_pieces_and_kept_as_received() {
        let mut events = vec![
            message_start(),
            start(0, json!({ "type": "text", "text": "" })),
        ];
        events.push(delta(0, json!({ "type": "text_delta", "text": "Hel" })));
        events.push(delta(0, json!({ "type": "text_delta", "text": "lo" })));
        events.push(stop(0));
        events.extend(message_end("end_turn", 4));

        let (out, error) = feed_all(&events);
        assert_eq!(error, None);
        assert!(out.contains(&Event::Text {
            index: 0,
            text: "Hel".to_owned()
        }));
        assert!(out.contains(&Event::Block {
            index: 0,
            block: json!({ "type": "text", "text": "Hello" })
        }));
        let message = complete_of(&out);
        assert_eq!(
            message.content,
            vec![json!({ "type": "text", "text": "Hello" })]
        );
        assert_eq!(message.stop_reason, StopReason::EndTurn);
        assert_eq!(message.usage.input_tokens, 9);
        assert_eq!(
            message.usage.output_tokens, 4,
            "the latest count of the answer"
        );
        assert!(message.tool_calls.is_empty());
    }

    #[test]
    fn a_thinking_block_keeps_its_signature_and_its_reasoning_comes_as_events() {
        let mut events = vec![
            message_start(),
            start(
                0,
                json!({ "type": "thinking", "thinking": "", "signature": "" }),
            ),
            delta(
                0,
                json!({ "type": "thinking_delta", "thinking": "weighing" }),
            ),
            delta(0, json!({ "type": "signature_delta", "signature": "sig-" })),
            delta(0, json!({ "type": "signature_delta", "signature": "abc" })),
            stop(0),
            start(1, json!({ "type": "redacted_thinking", "data": "opaque" })),
            stop(1),
        ];
        events.extend(message_end("end_turn", 2));

        let (out, error) = feed_all(&events);
        assert_eq!(error, None);
        assert!(out.contains(&Event::Reasoning {
            index: 0,
            text: "weighing".to_owned()
        }));
        let message = complete_of(&out);
        assert_eq!(
            message.content,
            vec![
                json!({ "type": "thinking", "thinking": "weighing", "signature": "sig-abc" }),
                json!({ "type": "redacted_thinking", "data": "opaque" }),
            ]
        );
    }

    #[test]
    fn a_tool_call_followed_by_text_keeps_the_order_and_the_parsed_input() {
        let mut events = vec![
            message_start(),
            start(
                0,
                json!({ "type": "tool_use", "id": "toolu_1", "name": "update_ticket_draft", "input": {} }),
            ),
            delta(
                0,
                json!({ "type": "input_json_delta", "partial_json": "{\"title\":" }),
            ),
            delta(
                0,
                json!({ "type": "input_json_delta", "partial_json": " \"Printer\"}" }),
            ),
            stop(0),
            start(1, json!({ "type": "text", "text": "" })),
            delta(1, json!({ "type": "text_delta", "text": "Done." })),
            stop(1),
        ];
        events.extend(message_end("tool_use", 12));

        let (out, error) = feed_all(&events);
        assert_eq!(error, None);
        let message = complete_of(&out);
        assert_eq!(
            message.content[0],
            json!({ "type": "tool_use", "id": "toolu_1", "name": "update_ticket_draft", "input": { "title": "Printer" } })
        );
        assert_eq!(
            message.content[1],
            json!({ "type": "text", "text": "Done." })
        );
        assert_eq!(message.stop_reason, StopReason::ToolUse);
        assert_eq!(message.tool_calls.len(), 1);
        assert_eq!(message.tool_calls[0].index, 0);
        assert_eq!(
            message.tool_calls[0].input,
            Ok(json!({ "title": "Printer" }))
        );
    }

    #[test]
    fn several_tool_calls_in_one_turn_are_all_read_in_order() {
        let mut events = vec![
            message_start(),
            start(
                0,
                json!({ "type": "tool_use", "id": "toolu_a", "name": "first", "input": {} }),
            ),
            delta(
                0,
                json!({ "type": "input_json_delta", "partial_json": "{\"n\":1}" }),
            ),
            stop(0),
            start(
                1,
                json!({ "type": "tool_use", "id": "toolu_b", "name": "second", "input": {} }),
            ),
            delta(
                1,
                json!({ "type": "input_json_delta", "partial_json": "{\"n\":2}" }),
            ),
            stop(1),
        ];
        events.extend(message_end("tool_use", 6));

        let (out, error) = feed_all(&events);
        assert_eq!(error, None);
        let message = complete_of(&out);
        let names: Vec<&str> = message
            .tool_calls
            .iter()
            .map(|call| call.name.as_str())
            .collect();
        assert_eq!(names, ["first", "second"]);
        assert_eq!(message.tool_calls[1].input, Ok(json!({ "n": 2 })));
    }

    #[test]
    fn an_input_that_is_not_one_object_is_an_error_value_and_is_stored_as_an_empty_object() {
        for partial in [
            "{\"title\": \"Printer",
            "{\"a\":1} trailing",
            "[1,2]",
            "{\"a\":1",
        ] {
            let mut events = vec![
                message_start(),
                start(
                    0,
                    json!({ "type": "tool_use", "id": "toolu_x", "name": "t", "input": {} }),
                ),
                delta(
                    0,
                    json!({ "type": "input_json_delta", "partial_json": partial }),
                ),
                stop(0),
            ];
            events.extend(message_end("tool_use", 3));

            let (out, error) = feed_all(&events);
            assert_eq!(error, None, "{partial}: the stream itself is fine");
            let message = complete_of(&out);
            assert_eq!(message.content[0]["input"], json!({}), "{partial}");
            assert_eq!(
                message.tool_calls[0].input,
                Err(ToolInputError {
                    raw: partial.to_owned()
                }),
                "{partial}"
            );
        }
    }

    #[test]
    fn an_empty_streamed_input_is_an_empty_object() {
        let mut events = vec![
            message_start(),
            start(
                0,
                json!({ "type": "tool_use", "id": "toolu_e", "name": "list", "input": {} }),
            ),
            delta(0, json!({ "type": "input_json_delta", "partial_json": "" })),
            stop(0),
        ];
        events.extend(message_end("tool_use", 1));
        let (out, _) = feed_all(&events);
        assert_eq!(complete_of(&out).tool_calls[0].input, Ok(json!({})));
    }

    #[test]
    fn refusal_and_max_tokens_are_reported_as_their_stop_reasons() {
        let mut refused = vec![
            message_start(),
            start(0, json!({ "type": "text", "text": "" })),
            stop(0),
        ];
        refused.extend(message_end("refusal", 1));
        let (out, error) = feed_all(&refused);
        assert_eq!(error, None);
        assert_eq!(complete_of(&out).stop_reason, StopReason::Refusal);

        let mut cut = vec![
            message_start(),
            start(0, json!({ "type": "text", "text": "" })),
            stop(0),
        ];
        cut.extend(message_end("max_tokens", 9));
        let (out, _) = feed_all(&cut);
        assert_eq!(complete_of(&out).stop_reason, StopReason::MaxTokens);
    }

    #[test]
    fn an_unknown_stop_reason_is_other_and_an_unknown_event_is_ignored() {
        let mut events = vec![
            json!({ "type": "ping" }),
            json!({ "type": "something_new", "value": 1 }),
            message_start(),
            start(0, json!({ "type": "text", "text": "" })),
            stop(0),
        ];
        events.extend(message_end("stop_sequence", 1));
        let (out, error) = feed_all(&events);
        assert_eq!(error, None);
        assert_eq!(complete_of(&out).stop_reason, StopReason::Other);
    }

    #[test]
    fn an_error_event_is_a_stream_error_marked_by_its_kind() {
        let (_, error) = feed_all(&[
            message_start(),
            json!({ "type": "error", "error": { "type": "overloaded_error", "message": "Overloaded" } }),
        ]);
        assert_eq!(error, Some(ProviderError::Stream { retryable: true }));

        let (_, error) = feed_all(&[
            message_start(),
            json!({ "type": "error", "error": { "type": "invalid_request_error", "message": "no" } }),
        ]);
        assert_eq!(error, Some(ProviderError::Stream { retryable: false }));

        let (_, error) = feed_all(&[
            message_start(),
            json!({ "type": "error", "code": "service_overloaded", "message": "busy" }),
        ]);
        assert_eq!(
            error,
            Some(ProviderError::Stream { retryable: true }),
            "Meta's error event"
        );
    }

    #[test]
    fn a_stream_that_breaks_the_format_is_a_protocol_error() {
        // A block of a type this client does not know.
        let (_, error) = feed_all(&[
            message_start(),
            start(0, json!({ "type": "server_tool_use", "id": "x" })),
        ]);
        assert_eq!(error, Some(ProviderError::Protocol));
        // A delta that does not belong to its block.
        let (_, error) = feed_all(&[
            message_start(),
            start(0, json!({ "type": "text", "text": "" })),
            delta(
                0,
                json!({ "type": "input_json_delta", "partial_json": "{}" }),
            ),
        ]);
        assert_eq!(error, Some(ProviderError::Protocol));
        // A block that does not come next.
        let (_, error) = feed_all(&[
            message_start(),
            start(1, json!({ "type": "text", "text": "" })),
        ]);
        assert_eq!(error, Some(ProviderError::Protocol));
        // A stop without a stop reason.
        let mut no_reason = vec![
            message_start(),
            start(0, json!({ "type": "text", "text": "" })),
            stop(0),
        ];
        no_reason.push(json!({ "type": "message_stop" }));
        let (_, error) = feed_all(&no_reason);
        assert_eq!(error, Some(ProviderError::Protocol));
        // Data that is not JSON.
        let mut accumulator = Accumulator::default();
        assert_eq!(accumulator.feed("not json"), Err(ProviderError::Protocol));
    }

    #[test]
    fn nothing_after_the_stop_is_read() {
        let mut events = vec![
            message_start(),
            start(0, json!({ "type": "text", "text": "" })),
            stop(0),
        ];
        events.extend(message_end("end_turn", 1));
        events.push(json!({ "type": "content_block_start", "index": 1, "content_block": { "type": "text", "text": "late" } }));
        let (out, error) = feed_all(&events);
        assert_eq!(error, None);
        assert_eq!(
            out.len(),
            4,
            "the usage, the block, the stop and the complete answer, and nothing after the stop: {out:?}"
        );
    }

    #[test]
    fn the_total_counts_every_kind_of_token() {
        let usage = Usage {
            input_tokens: 3,
            cache_read_input_tokens: 5,
            cache_creation_input_tokens: 7,
            output_tokens: 11,
        };
        assert_eq!(usage.total(), 26);
        assert_eq!(
            Usage {
                input_tokens: u64::MAX,
                output_tokens: 1,
                ..Usage::default()
            }
            .total(),
            u64::MAX
        );
    }

    #[test]
    fn the_debug_output_of_an_invalid_input_hides_its_text() {
        let error = ToolInputError {
            raw: "{\"secret\": \"customer's words\"".to_owned(),
        };
        let shown = format!("{error:?}");
        assert!(!shown.contains("customer"), "{shown}");
        assert!(shown.contains("bytes"), "{shown}");
    }
}
