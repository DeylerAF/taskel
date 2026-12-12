//! The Chat Completions profile of the ticket assistant: Google Gemini through its OpenAI-compatible API (decisions in
//! `docs/milestones/M6-assistant.md`, "Gemini"; sources in `docs/research/gemini-openai-api.md`). The rest of the assistant speaks the
//! Messages format: it builds a [`Request`] whose history is made of Messages blocks, stores the blocks of each answer, and reads the
//! typed [`Event`]s of `assistant::stream`. This module translates both ways, so nothing outside it knows that Gemini speaks another
//! format:
//!
//! - [`body`] turns the request into a Chat Completions body: the system prompt as the first `system` message, the `text` blocks of a
//!   user message as its text parts (in order, so the context, the draft and the user's own text stay apart), the `text` blocks of an
//!   assistant message as its text, each `tool_use` block as a `tool_calls` entry of its assistant message, each `tool_result` block
//!   as a `tool` message, and the effort as `reasoning_effort`. Thinking blocks are never sent (Gemini's answers carry none).
//! - [`ChatAccumulator`] reads the streamed chunks (`choices[].delta.content`, `choices[].delta.tool_calls` fragments,
//!   `finish_reason`, `usage`, `[DONE]`) and answers the same events as the Messages accumulator: a text block per run of text, a
//!   `tool_use` block per tool call, each finished in the order of the answer, and the complete message at the end.
//!
//! A stored `tool_use` block keeps the call's `extra_content`, when Gemini sends one (the place of its thought signature), and the next
//! request sends it back on the same call, as Gemini asks a client to return what the model gave.

use serde_json::{Map, Value, json};

use crate::{
    assistant::{
        messages::{Request, ToolSpec, effort_name},
        providers::ProviderError,
        stream::{Event, Message, StopReason, ToolCall, Usage, empty_object, tool_input},
    },
    domain::model_connections::ModelProvider,
};

/// The data line that ends a Chat Completions stream.
const DONE: &str = "[DONE]";

/// The request body of the Gemini profile for `request`: `model`, `messages` (the system prompt first), `stream` with
/// `stream_options.include_usage` (so the last chunk carries the token counts the budget needs), `max_tokens`, `reasoning_effort`
/// (`low`, `medium` or `high`; another effort is refused before anything is sent), and the tools with `tool_choice` set to `auto`.
/// No other field is sent.
pub fn body(request: &Request) -> Result<Value, ProviderError> {
    if !request.effort.accepted_by(ModelProvider::Gemini) {
        return Err(ProviderError::Unsupported);
    }
    let mut messages = Vec::with_capacity(request.messages.len() + 1);
    messages.push(json!({ "role": "system", "content": request.system }));
    for message in &request.messages {
        translate(message, &mut messages)?;
    }
    let mut body = json!({
        "model": request.model,
        "messages": messages,
        "stream": true,
        "stream_options": { "include_usage": true },
        "max_tokens": request.max_tokens,
        "reasoning_effort": effort_name(request.effort),
    });
    if !request.tools.is_empty() {
        body["tools"] = Value::Array(request.tools.iter().map(tool_body).collect());
        body["tool_choice"] = json!("auto");
    }
    Ok(body)
}

/// One tool as a Chat Completions function: its name, its description and its JSON Schema as `parameters`, sent as it is.
fn tool_body(tool: &ToolSpec) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": tool.name,
            "description": tool.description,
            "parameters": tool.input_schema,
        },
    })
}

/// Appends the Chat Completions messages of one Messages message. A block this profile cannot send is a `Protocol` error, so a
/// history the server does not understand is never sent in part.
fn translate(message: &Value, out: &mut Vec<Value>) -> Result<(), ProviderError> {
    let role = message
        .get("role")
        .and_then(Value::as_str)
        .ok_or(ProviderError::Protocol)?;
    let content = message.get("content").ok_or(ProviderError::Protocol)?;
    match role {
        "user" => user_messages(content, out),
        "assistant" => {
            out.push(assistant_message(content)?);
            Ok(())
        }
        _ => Err(ProviderError::Protocol),
    }
}

/// A user message: the results of tool calls become `tool` messages, which must follow the assistant message that made the calls,
/// so they come first; the text blocks become the text parts of one `user` message after them.
fn user_messages(content: &Value, out: &mut Vec<Value>) -> Result<(), ProviderError> {
    let blocks = match content {
        Value::String(text) => {
            out.push(json!({ "role": "user", "content": text }));
            return Ok(());
        }
        Value::Array(blocks) => blocks,
        _ => return Err(ProviderError::Protocol),
    };
    let mut parts: Vec<Value> = Vec::new();
    for block in blocks {
        match block.get("type").and_then(Value::as_str) {
            Some("text") => parts.push(json!({ "type": "text", "text": block_text(block)? })),
            Some("tool_result") => {
                let id = block
                    .get("tool_use_id")
                    .and_then(Value::as_str)
                    .ok_or(ProviderError::Protocol)?;
                let mut result = result_text(block.get("content"))?;
                if block.get("is_error").and_then(Value::as_bool) == Some(true) {
                    // Chat Completions has no error mark on a tool result, so the text says it.
                    result = format!("Error: {result}");
                }
                out.push(json!({ "role": "tool", "tool_call_id": id, "content": result }));
            }
            _ => return Err(ProviderError::Protocol),
        }
    }
    if !parts.is_empty() {
        out.push(json!({ "role": "user", "content": parts }));
    }
    Ok(())
}

/// An assistant message: its text blocks joined by a blank line (or `null` when it has none), and its `tool_use` blocks as
/// `tool_calls`, each input sent back as the JSON text of its object. Thinking blocks are left out.
fn assistant_message(content: &Value) -> Result<Value, ProviderError> {
    let blocks = match content {
        Value::String(text) => return Ok(json!({ "role": "assistant", "content": text })),
        Value::Array(blocks) => blocks,
        _ => return Err(ProviderError::Protocol),
    };
    let mut texts: Vec<&str> = Vec::new();
    let mut calls: Vec<Value> = Vec::new();
    for block in blocks {
        match block.get("type").and_then(Value::as_str) {
            Some("text") => texts.push(block_text(block)?),
            Some("tool_use") => calls.push(tool_call_of(block)?),
            Some("thinking" | "redacted_thinking") => {}
            _ => return Err(ProviderError::Protocol),
        }
    }
    let text = if texts.is_empty() {
        Value::Null
    } else {
        Value::String(texts.join("\n\n"))
    };
    let mut message = json!({ "role": "assistant", "content": text });
    if !calls.is_empty() {
        message["tool_calls"] = Value::Array(calls);
    } else if message["content"].is_null() {
        message["content"] = json!("");
    }
    Ok(message)
}

/// One `tool_use` block as a `tool_calls` entry, with the `extra_content` the call came with.
fn tool_call_of(block: &Value) -> Result<Value, ProviderError> {
    let id = block
        .get("id")
        .and_then(Value::as_str)
        .ok_or(ProviderError::Protocol)?;
    let name = block
        .get("name")
        .and_then(Value::as_str)
        .ok_or(ProviderError::Protocol)?;
    let input = block.get("input").cloned().unwrap_or_else(empty_object);
    let arguments = serde_json::to_string(&input).map_err(|_| ProviderError::Protocol)?;
    let mut call = json!({
        "id": id,
        "type": "function",
        "function": { "name": name, "arguments": arguments },
    });
    if let Some(extra) = block.get("extra_content").filter(|extra| extra.is_object()) {
        call["extra_content"] = extra.clone();
    }
    Ok(call)
}

/// The text of a `text` block.
fn block_text(block: &Value) -> Result<&str, ProviderError> {
    block
        .get("text")
        .and_then(Value::as_str)
        .ok_or(ProviderError::Protocol)
}

/// The content of a `tool_result` block as text: a string as it is, a list of text blocks joined by a blank line.
fn result_text(content: Option<&Value>) -> Result<String, ProviderError> {
    match content {
        None | Some(Value::Null) => Ok(String::new()),
        Some(Value::String(text)) => Ok(text.clone()),
        Some(Value::Array(blocks)) => Ok(blocks
            .iter()
            .map(block_text)
            .collect::<Result<Vec<_>, _>>()?
            .join("\n\n")),
        Some(_) => Err(ProviderError::Protocol),
    }
}

/// The block of an answer that is streaming now.
#[derive(Debug)]
enum Open {
    Text {
        index: usize,
        text: String,
    },
    Call {
        index: usize,
        /// The `index` the provider gives the call among the calls of the answer.
        position: u64,
        id: String,
        name: String,
        arguments: String,
        /// At least one piece of the arguments came.
        streamed: bool,
        /// The call's `extra_content`, merged from its pieces.
        extra: Map<String, Value>,
    },
}

/// Builds an answer from the chunks of one Chat Completions stream, and answers the events of `assistant::stream`, so the exchange
/// reads a Gemini answer as it reads a Messages one.
#[derive(Debug, Default)]
pub struct ChatAccumulator {
    /// The answer is complete; nothing after it is read.
    done: bool,
    /// The token counts, once the answer reported them.
    usage: Option<Usage>,
    /// The `finish_reason` of the answer, once it came.
    finish: Option<String>,
    /// The finished blocks, in order.
    blocks: Vec<Value>,
    tool_calls: Vec<ToolCall>,
    /// The provider's positions of the calls opened so far, in order.
    positions: Vec<u64>,
    open: Option<Open>,
}

impl ChatAccumulator {
    /// True once the answer is complete.
    pub fn is_done(&self) -> bool {
        self.done
    }

    /// Reads the data of one event: a chunk, an error, or `[DONE]`. A chunk that breaks the format is `Protocol`; an error is
    /// `Stream`, marked retryable when the provider calls the condition temporary.
    pub fn feed(&mut self, data: &str) -> Result<Vec<Event>, ProviderError> {
        let data = data.trim();
        if self.done || data.is_empty() {
            return Ok(Vec::new());
        }
        if data == DONE {
            return self.complete().map_err(|_| ProviderError::Protocol);
        }
        let value: Value = serde_json::from_str(data).map_err(|_| ProviderError::Protocol)?;
        if let Some(error) = error_of(&value) {
            return Err(ProviderError::Stream {
                retryable: is_retryable(error),
            });
        }
        if !value.is_object() {
            return Err(ProviderError::Protocol);
        }
        let mut events = Vec::new();
        if let Some(choices) = value.get("choices").filter(|choices| !choices.is_null()) {
            let choices = choices.as_array().ok_or(ProviderError::Protocol)?;
            for choice in choices {
                self.choice(choice, &mut events)?;
            }
        }
        if let Some(usage) = value.get("usage").filter(|usage| !usage.is_null()) {
            self.take_usage(usage, &mut events)?;
        }
        Ok(events)
    }

    /// Ends the stream when its connection closed without `[DONE]`: an answer that gave its finish reason and its token counts is
    /// complete; any other is `Interrupted`.
    pub fn end(&mut self) -> Result<Vec<Event>, ProviderError> {
        if self.done {
            return Ok(Vec::new());
        }
        self.complete().map_err(|_| ProviderError::Interrupted)
    }

    /// Reads one choice of a chunk. Only the first choice exists (the request asks for one).
    fn choice(&mut self, choice: &Value, events: &mut Vec<Event>) -> Result<(), ProviderError> {
        let index = choice.get("index").map_or(Some(0), Value::as_u64);
        if index != Some(0) {
            return Err(ProviderError::Protocol);
        }
        if let Some(delta) = choice.get("delta").filter(|delta| !delta.is_null()) {
            let delta = delta.as_object().ok_or(ProviderError::Protocol)?;
            if let Some(text) = delta.get("content").and_then(Value::as_str)
                && !text.is_empty()
            {
                self.text(text, events)?;
            }
            if let Some(calls) = delta.get("tool_calls").filter(|calls| !calls.is_null()) {
                let calls = calls.as_array().ok_or(ProviderError::Protocol)?;
                for call in calls {
                    self.call_piece(call, events)?;
                }
            }
        }
        if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str)
            && self.finish.is_none()
        {
            self.close(events)?;
            self.finish = Some(reason.to_owned());
            events.push(Event::Stop(self.stop_reason()));
        }
        Ok(())
    }

    /// A piece of text: it continues the open text block, or opens one after the block before it.
    fn text(&mut self, piece: &str, events: &mut Vec<Event>) -> Result<(), ProviderError> {
        if self.finish.is_some() {
            return Err(ProviderError::Protocol);
        }
        if !matches!(self.open, Some(Open::Text { .. })) {
            self.close(events)?;
            self.open = Some(Open::Text {
                index: self.blocks.len(),
                text: String::new(),
            });
        }
        if let Some(Open::Text { index, text }) = &mut self.open {
            text.push_str(piece);
            events.push(Event::Text {
                index: *index,
                text: piece.to_owned(),
            });
        }
        Ok(())
    }

    /// A piece of a tool call. The first piece of a call names the function (its `index` is new, or it has none and carries an id or a
    /// name); a later piece carries more of the arguments. A piece of a call that is no longer the open one is `Protocol`: the calls of
    /// an answer stream one after the other.
    fn call_piece(&mut self, piece: &Value, events: &mut Vec<Event>) -> Result<(), ProviderError> {
        if self.finish.is_some() {
            return Err(ProviderError::Protocol);
        }
        let piece = piece.as_object().ok_or(ProviderError::Protocol)?;
        let function = piece.get("function").and_then(Value::as_object);
        let name = function
            .and_then(|function| function.get("name"))
            .and_then(Value::as_str)
            .filter(|name| !name.is_empty());
        let id = piece
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty());
        let open_position = match &self.open {
            Some(Open::Call { position, .. }) => Some(*position),
            _ => None,
        };
        let position = match piece.get("index") {
            Some(index) => index.as_u64().ok_or(ProviderError::Protocol)?,
            // Without an index, a piece that names the call starts a new one, and any other continues the open call.
            None if id.is_some() || name.is_some() => {
                u64::try_from(self.positions.len()).unwrap_or(u64::MAX)
            }
            None => open_position.ok_or(ProviderError::Protocol)?,
        };
        if open_position != Some(position) {
            if self.positions.contains(&position) {
                return Err(ProviderError::Protocol);
            }
            let name = name.ok_or(ProviderError::Protocol)?;
            self.close(events)?;
            let index = self.blocks.len();
            self.positions.push(position);
            self.open = Some(Open::Call {
                index,
                position,
                // A call without an id gets one of its own, unique in its answer, so its result can name it.
                id: id.map_or_else(|| format!("call_{index}"), str::to_owned),
                name: name.to_owned(),
                arguments: String::new(),
                streamed: false,
                extra: Map::new(),
            });
        }
        if let Some(Open::Call {
            index,
            arguments,
            streamed,
            extra,
            ..
        }) = &mut self.open
        {
            if let Some(more) = piece.get("extra_content").and_then(Value::as_object) {
                for (key, value) in more {
                    extra.insert(key.clone(), value.clone());
                }
            }
            let fragment = match function.and_then(|function| function.get("arguments")) {
                None | Some(Value::Null) => "",
                Some(Value::String(text)) => text.as_str(),
                Some(_) => return Err(ProviderError::Protocol),
            };
            if !fragment.is_empty() {
                *streamed = true;
                arguments.push_str(fragment);
                events.push(Event::ToolInput {
                    index: *index,
                    partial_json: fragment.to_owned(),
                });
            }
        }
        Ok(())
    }

    /// Finishes the open block, if any: a text block, or a `tool_use` block whose input is the strict parse of its arguments. An
    /// input that is not one JSON object is stored as an empty object, and the call carries the error, as on the Messages profiles.
    fn close(&mut self, events: &mut Vec<Event>) -> Result<(), ProviderError> {
        let Some(open) = self.open.take() else {
            return Ok(());
        };
        let (index, block) = match open {
            Open::Text { index, text } => (index, json!({ "type": "text", "text": text })),
            Open::Call {
                index,
                id,
                name,
                arguments,
                streamed,
                extra,
                ..
            } => {
                let input = tool_input(&arguments, streamed, None);
                let stored = match &input {
                    Ok(value) => value.clone(),
                    Err(_) => empty_object(),
                };
                let mut block =
                    json!({ "type": "tool_use", "id": id, "name": name, "input": stored });
                if !extra.is_empty() {
                    block["extra_content"] = Value::Object(extra);
                }
                self.tool_calls.push(ToolCall {
                    index,
                    id,
                    name,
                    input,
                });
                (index, block)
            }
        };
        if index != self.blocks.len() {
            return Err(ProviderError::Protocol);
        }
        self.blocks.push(block.clone());
        events.push(Event::Block { index, block });
        Ok(())
    }

    /// Takes the token counts of a chunk. The output is the larger of `completion_tokens` and `total_tokens - prompt_tokens`, so
    /// reasoning that a provider counts in the total but not in the completion is counted too.
    fn take_usage(&mut self, usage: &Value, events: &mut Vec<Event>) -> Result<(), ProviderError> {
        let usage = usage.as_object().ok_or(ProviderError::Protocol)?;
        let read = |name: &str| usage.get(name).and_then(Value::as_u64).unwrap_or(0);
        let input = read("prompt_tokens");
        let output = read("completion_tokens").max(read("total_tokens").saturating_sub(input));
        let next = Usage {
            input_tokens: input,
            output_tokens: output,
            ..Usage::default()
        };
        if self.usage != Some(next) {
            self.usage = Some(next);
            events.push(Event::Usage(next));
        }
        Ok(())
    }

    /// The stop reason of the answer. A `stop` that comes with tool calls is a tool turn: the calls must run and get their results.
    fn stop_reason(&self) -> StopReason {
        let calls = !self.tool_calls.is_empty() || matches!(self.open, Some(Open::Call { .. }));
        match self.finish.as_deref() {
            Some("tool_calls" | "function_call") => StopReason::ToolUse,
            Some("stop") if calls => StopReason::ToolUse,
            Some("stop") => StopReason::EndTurn,
            Some("length") => StopReason::MaxTokens,
            Some("content_filter") => StopReason::Refusal,
            _ => StopReason::Other,
        }
    }

    /// Completes the answer: it needs its finish reason and its token counts (the request asks for them), because the budget counts
    /// every call. `Err(())` when either is missing.
    fn complete(&mut self) -> Result<Vec<Event>, ()> {
        let (Some(_), Some(usage)) = (&self.finish, self.usage) else {
            return Err(());
        };
        let mut events = Vec::new();
        self.close(&mut events).map_err(|_| ())?;
        self.done = true;
        events.push(Event::Complete(Message {
            content: std::mem::take(&mut self.blocks),
            stop_reason: self.stop_reason(),
            usage,
            tool_calls: std::mem::take(&mut self.tool_calls),
        }));
        Ok(events)
    }
}

/// The error object of a chunk or of an error body: `{"error": {...}}`, or a list whose first item is one (Google's API answers both).
pub fn error_of(value: &Value) -> Option<&Value> {
    value
        .get("error")
        .or_else(|| value.get(0).and_then(|first| first.get("error")))
        .filter(|error| !error.is_null())
}

/// Whether an error names a condition the provider calls temporary: an HTTP-like `code` of 429, 500, 503 or 504, or a `status` or
/// `type` that names an overload, a rate limit or a server failure.
fn is_retryable(error: &Value) -> bool {
    if let Some(code) = error.get("code").and_then(Value::as_u64) {
        return matches!(code, 429 | 500 | 502 | 503 | 504);
    }
    let kind = error
        .get("status")
        .or_else(|| error.get("type"))
        .or_else(|| error.get("code"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    matches!(
        kind,
        "RESOURCE_EXHAUSTED"
            | "UNAVAILABLE"
            | "INTERNAL"
            | "DEADLINE_EXCEEDED"
            | "rate_limit_exceeded"
            | "server_error"
            | "service_unavailable"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::assistant::Effort;

    fn request(effort: Effort) -> Request {
        Request {
            model: "gemini-3.8-flash".to_owned(),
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

    /// Feeds each data line to a new accumulator, and then the end of the stream when `end` is set. Stops at the first failure.
    fn feed_all(lines: &[&str], end: bool) -> (Vec<Event>, Option<ProviderError>) {
        let mut accumulator = ChatAccumulator::default();
        let mut out = Vec::new();
        for line in lines {
            match accumulator.feed(line) {
                Ok(events) => out.extend(events),
                Err(error) => return (out, Some(error)),
            }
        }
        if end {
            match accumulator.end() {
                Ok(events) => out.extend(events),
                Err(error) => return (out, Some(error)),
            }
        }
        (out, None)
    }

    fn complete_of(events: &[Event]) -> &Message {
        match events.last() {
            Some(Event::Complete(message)) => message,
            other => panic!("the answer should end with Complete, got {other:?}"),
        }
    }

    const USAGE: &str =
        r#"{"choices":[],"usage":{"prompt_tokens":30,"completion_tokens":8,"total_tokens":38}}"#;

    #[test]
    fn the_body_has_exactly_the_documented_fields() {
        let body = body(&request(Effort::Medium)).expect("the body");
        assert_eq!(
            keys_of(&body),
            [
                "max_tokens",
                "messages",
                "model",
                "reasoning_effort",
                "stream",
                "stream_options",
                "tool_choice",
                "tools"
            ]
        );
        assert_eq!(body["reasoning_effort"], json!("medium"));
        assert_eq!(body["stream_options"], json!({ "include_usage": true }));
        assert_eq!(body["tool_choice"], json!("auto"));
        assert_eq!(
            body["tools"][0],
            json!({
                "type": "function",
                "function": {
                    "name": "update_ticket_draft",
                    "description": "Writes the fields of the draft.",
                    "parameters": { "type": "object", "properties": {}, "additionalProperties": false }
                }
            })
        );
        assert_eq!(
            body["messages"],
            json!([
                { "role": "system", "content": "You help a customer write a ticket." },
                { "role": "user", "content": "Hello" }
            ])
        );
    }

    #[test]
    fn only_low_medium_and_high_are_sent() {
        for effort in [Effort::Low, Effort::Medium, Effort::High] {
            assert!(body(&request(effort)).is_ok(), "{effort:?}");
        }
        for effort in [Effort::Xhigh, Effort::Max] {
            assert_eq!(
                body(&request(effort)),
                Err(ProviderError::Unsupported),
                "{effort:?}"
            );
        }
    }

    #[test]
    fn the_history_of_messages_blocks_becomes_chat_messages() {
        let mut history = request(Effort::Low);
        history.messages = vec![
            json!({ "role": "user", "content": [
                { "type": "text", "text": "Context." },
                { "type": "text", "text": "The printer is offline." }
            ] }),
            json!({ "role": "assistant", "content": [
                { "type": "thinking", "thinking": "", "signature": "s" },
                { "type": "text", "text": "I write it." },
                { "type": "tool_use", "id": "call_0", "name": "update_ticket_draft", "input": { "title": "Printer" },
                  "extra_content": { "google": { "thought_signature": "sig" } } }
            ] }),
            json!({ "role": "user", "content": [
                { "type": "tool_result", "tool_use_id": "call_0", "content": "Written: title." },
                { "type": "tool_result", "tool_use_id": "call_1", "content": "No field.", "is_error": true }
            ] }),
            json!({ "role": "assistant", "content": [{ "type": "text", "text": "Which steps?" }] }),
        ];
        let body = body(&history).expect("the body");
        assert_eq!(
            body["messages"],
            json!([
                { "role": "system", "content": "You help a customer write a ticket." },
                { "role": "user", "content": [
                    { "type": "text", "text": "Context." },
                    { "type": "text", "text": "The printer is offline." }
                ] },
                { "role": "assistant", "content": "I write it.", "tool_calls": [{
                    "id": "call_0",
                    "type": "function",
                    "function": { "name": "update_ticket_draft", "arguments": "{\"title\":\"Printer\"}" },
                    "extra_content": { "google": { "thought_signature": "sig" } }
                }] },
                { "role": "tool", "tool_call_id": "call_0", "content": "Written: title." },
                { "role": "tool", "tool_call_id": "call_1", "content": "Error: No field." },
                { "role": "assistant", "content": "Which steps?" }
            ])
        );
    }

    #[test]
    fn a_block_this_profile_cannot_send_refuses_the_request() {
        let mut odd = request(Effort::Low);
        odd.messages =
            vec![json!({ "role": "user", "content": [{ "type": "image", "source": {} }] })];
        assert_eq!(body(&odd), Err(ProviderError::Protocol));
        odd.messages = vec![json!({ "role": "system", "content": "x" })];
        assert_eq!(body(&odd), Err(ProviderError::Protocol));
    }

    #[test]
    fn a_text_answer_is_one_text_block_with_its_usage() {
        let (out, error) = feed_all(
            &[
                r#"{"choices":[{"index":0,"delta":{"role":"assistant","content":"Hel"},"finish_reason":null}]}"#,
                r#"{"choices":[{"index":0,"delta":{"content":"lo"},"finish_reason":null}]}"#,
                r#"{"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}"#,
                USAGE,
                "[DONE]",
            ],
            false,
        );
        assert_eq!(error, None);
        assert!(out.contains(&Event::Text {
            index: 0,
            text: "Hel".to_owned()
        }));
        assert!(out.contains(&Event::Stop(StopReason::EndTurn)));
        let message = complete_of(&out);
        assert_eq!(
            message.content,
            vec![json!({ "type": "text", "text": "Hello" })]
        );
        assert_eq!(message.stop_reason, StopReason::EndTurn);
        assert_eq!(message.usage.input_tokens, 30);
        assert_eq!(message.usage.output_tokens, 8);
    }

    #[test]
    fn text_then_a_streamed_tool_call_keeps_the_order_the_input_and_the_extra_content() {
        let (out, error) = feed_all(
            &[
                r#"{"choices":[{"index":0,"delta":{"content":"I write it."}}]}"#,
                r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"call_a","type":"function","function":{"name":"update_ticket_draft","arguments":""},"extra_content":{"google":{"thought_signature":"sig"}}}]}}]}"#,
                r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{\"title\":"}}]}}]}"#,
                r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":" \"Printer\"}"}}]}}]}"#,
                r#"{"choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}],"usage":{"prompt_tokens":10,"completion_tokens":4,"total_tokens":20}}"#,
                "[DONE]",
            ],
            false,
        );
        assert_eq!(error, None);
        let message = complete_of(&out);
        assert_eq!(message.stop_reason, StopReason::ToolUse);
        assert_eq!(
            message.content,
            vec![
                json!({ "type": "text", "text": "I write it." }),
                json!({ "type": "tool_use", "id": "call_a", "name": "update_ticket_draft", "input": { "title": "Printer" },
                        "extra_content": { "google": { "thought_signature": "sig" } } }),
            ]
        );
        assert_eq!(message.tool_calls.len(), 1);
        assert_eq!(message.tool_calls[0].index, 1);
        assert_eq!(
            message.tool_calls[0].input,
            Ok(json!({ "title": "Printer" }))
        );
        assert_eq!(
            message.usage.output_tokens, 10,
            "the total minus the prompt counts the reasoning too"
        );
    }

    #[test]
    fn whole_calls_without_an_index_or_an_id_are_read_in_order_and_a_stop_with_calls_is_a_tool_turn()
     {
        let (out, error) = feed_all(
            &[
                r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"type":"function","function":{"name":"first","arguments":"{\"n\":1}"}},{"type":"function","function":{"name":"second","arguments":"{\"n\":2}"}}]}}]}"#,
                r#"{"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}"#,
                USAGE,
                "[DONE]",
            ],
            false,
        );
        assert_eq!(error, None);
        let message = complete_of(&out);
        assert_eq!(message.stop_reason, StopReason::ToolUse);
        let ids: Vec<&str> = message
            .tool_calls
            .iter()
            .map(|call| call.id.as_str())
            .collect();
        assert_eq!(ids, ["call_0", "call_1"]);
        assert_eq!(message.tool_calls[1].input, Ok(json!({ "n": 2 })));
    }

    #[test]
    fn an_input_that_is_not_one_object_is_an_error_value_stored_as_an_empty_object() {
        let (out, error) = feed_all(
            &[
                r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"c","function":{"name":"t","arguments":"{\"a\":"}}]}}]}"#,
                r#"{"choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}]}"#,
                USAGE,
                "[DONE]",
            ],
            false,
        );
        assert_eq!(error, None);
        let message = complete_of(&out);
        assert_eq!(message.content[0]["input"], json!({}));
        assert!(message.tool_calls[0].input.is_err());
    }

    #[test]
    fn length_and_content_filter_are_their_stop_reasons() {
        for (reason, expected) in [
            ("length", StopReason::MaxTokens),
            ("content_filter", StopReason::Refusal),
            ("something_new", StopReason::Other),
        ] {
            let finish =
                format!(r#"{{"choices":[{{"index":0,"delta":{{}},"finish_reason":"{reason}"}}]}}"#);
            let (out, error) = feed_all(&[finish.as_str(), USAGE, "[DONE]"], false);
            assert_eq!(error, None, "{reason}");
            assert_eq!(complete_of(&out).stop_reason, expected, "{reason}");
        }
    }

    #[test]
    fn an_answer_without_usage_or_without_a_finish_is_not_complete() {
        let (_, error) = feed_all(
            &[
                r#"{"choices":[{"index":0,"delta":{"content":"Hi"},"finish_reason":"stop"}]}"#,
                "[DONE]",
            ],
            false,
        );
        assert_eq!(error, Some(ProviderError::Protocol), "no usage");

        let (_, error) = feed_all(
            &[
                r#"{"choices":[{"index":0,"delta":{"content":"Hi"}}]}"#,
                USAGE,
            ],
            true,
        );
        assert_eq!(
            error,
            Some(ProviderError::Interrupted),
            "the stream closed before the finish"
        );
    }

    #[test]
    fn a_stream_that_closes_after_its_finish_and_usage_is_complete_without_done() {
        let (out, error) = feed_all(
            &[
                r#"{"choices":[{"index":0,"delta":{"content":"Hi"},"finish_reason":"stop"}],"usage":{"prompt_tokens":3,"completion_tokens":1}}"#,
            ],
            true,
        );
        assert_eq!(error, None);
        assert_eq!(complete_of(&out).usage.input_tokens, 3);
    }

    #[test]
    fn an_error_chunk_is_a_stream_error_marked_by_its_kind() {
        let (_, error) = feed_all(
            &[r#"{"error":{"code":503,"message":"overloaded","status":"UNAVAILABLE"}}"#],
            false,
        );
        assert_eq!(error, Some(ProviderError::Stream { retryable: true }));
        let (_, error) = feed_all(
            &[r#"[{"error":{"code":400,"message":"bad","status":"INVALID_ARGUMENT"}}]"#],
            false,
        );
        assert_eq!(error, Some(ProviderError::Stream { retryable: false }));
        let (_, error) = feed_all(
            &[r#"{"error":{"message":"busy","status":"RESOURCE_EXHAUSTED"}}"#],
            false,
        );
        assert_eq!(error, Some(ProviderError::Stream { retryable: true }));
    }

    #[test]
    fn a_chunk_that_breaks_the_format_is_a_protocol_error() {
        for lines in [
            vec!["not json"],
            vec![r#"{"choices":[{"index":1,"delta":{"content":"x"}}]}"#],
            vec![
                r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{}"}}]}}]}"#,
            ],
            vec![
                r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"a","function":{"name":"x"}}]}}]}"#,
                r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":1,"id":"b","function":{"name":"y"}}]}}]}"#,
                r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{}"}}]}}]}"#,
            ],
            vec![
                r#"{"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}"#,
                r#"{"choices":[{"index":0,"delta":{"content":"late"}}]}"#,
            ],
        ] {
            let (_, error) = feed_all(&lines, false);
            assert_eq!(error, Some(ProviderError::Protocol), "{lines:?}");
        }
    }

    #[test]
    fn nothing_after_the_end_is_read() {
        let mut accumulator = ChatAccumulator::default();
        for line in [
            r#"{"choices":[{"index":0,"delta":{"content":"Hi"},"finish_reason":"stop"}]}"#,
            USAGE,
            "[DONE]",
        ] {
            accumulator.feed(line).expect("a chunk");
        }
        assert!(accumulator.is_done());
        assert_eq!(accumulator.feed("not json"), Ok(Vec::new()));
        assert_eq!(accumulator.end(), Ok(Vec::new()));
    }
}
