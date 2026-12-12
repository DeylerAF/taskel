//! Integration tests of the Messages client (milestone M6-A, docs/milestones/M6-assistant.md, "Tests" → "Profiles" and "Exchanges"):
//! the request of each profile, its address, its headers and its top-level fields as the stand-in receives them; the streamed
//! answers (a tool call followed by text, several tool calls, refusal, max_tokens); the retries of the upstream failures; a rejected
//! key; a stream cut in the middle; the binding error and its single retry; and what the logs of a call hold. The Gemini profile's
//! Chat Completions requests and streams are checked the same way, through the same client (milestone M6, "Gemini").

use std::{
    net::{Ipv4Addr, SocketAddr},
    time::Duration,
};

use serde_json::{Value, json};
use taskel_server::{
    assistant::{
        messages::{Endpoint, Request, ToolSpec},
        providers::{ProviderClient, ProviderError},
        stream::{Event, Message, StopReason},
    },
    domain::{assistant::Effort, model_connections::ModelProvider},
    secrets::ApiKey,
};
use taskel_standin::{Block, Profile, Recorded, Reply, StandIn, Turn};

use crate::model_connections::captured_logs;

/// A key the stand-in accepts: none of its words (`invalid`, `limited`, `broken`) is in it.
const KEY: &str = "sk-valid-stand-in-key-1234";

/// The binding error of the Anthropic profile, as the provider words it (`shared/error-codes.md`).
const BINDING: &str = "Invalid `signature` in `thinking` block. The block is bound to a different conversation. Remove the block.";

async fn start() -> StandIn {
    StandIn::start(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
        .await
        .expect("the stand-in starts")
}

fn key() -> ApiKey {
    ApiKey::new(KEY.to_owned())
}

/// A client whose retries wait a millisecond, so the tests stay short.
fn quick() -> ProviderClient {
    ProviderClient::with_pauses([Duration::from_millis(1), Duration::from_millis(1)])
}

fn tool() -> ToolSpec {
    ToolSpec {
        name: "update_ticket_draft".to_owned(),
        description: "Writes the fields of the draft that the user gave.".to_owned(),
        input_schema: json!({
            "type": "object",
            "properties": { "title": { "type": "string" } },
            "additionalProperties": false,
        }),
    }
}

fn request(model: &str, messages: Vec<Value>) -> Request {
    Request {
        model: model.to_owned(),
        max_tokens: 4_000,
        effort: Effort::High,
        system: "You help a customer write a ticket.".to_owned(),
        tools: vec![tool()],
        messages,
    }
}

fn user(text: &str) -> Value {
    json!({ "role": "user", "content": text })
}

/// The events of one answer, in order. Fails with the error that ended the stream.
async fn drain(
    client: &ProviderClient,
    provider: ModelProvider,
    base: &str,
    key: &ApiKey,
    request: &Request,
) -> Result<Vec<Event>, ProviderError> {
    let mut stream = client
        .stream(
            Endpoint {
                provider,
                base,
                key,
            },
            request,
        )
        .await?;
    let mut events = Vec::new();
    while let Some(event) = stream.next_event().await? {
        events.push(event);
    }
    Ok(events)
}

/// The complete answer at the end of the events.
fn complete(events: &[Event]) -> Message {
    match events.last() {
        Some(Event::Complete(message)) => message.clone(),
        other => panic!("the answer should end with Complete, got {other:?}"),
    }
}

fn keys_of(value: &Value) -> Vec<&str> {
    let mut keys: Vec<&str> = value
        .as_object()
        .expect("the body is an object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    keys
}

/// The headers of a request that the profile sends. The transport's own (`host`, `content-length`, `accept`, `user-agent`) are left
/// out, as the HTTP stack adds them.
fn profile_headers(recorded: &Recorded) -> Vec<String> {
    let transport = ["host", "content-length", "accept", "user-agent"];
    let mut names: Vec<String> = recorded
        .headers
        .iter()
        .map(|(name, _)| name.clone())
        .filter(|name| !transport.contains(&name.as_str()))
        .collect();
    names.sort_unstable();
    names
}

fn header_of(recorded: &Recorded, name: &str) -> Option<String> {
    recorded
        .headers
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.clone())
}

fn text_of(events: &[Event]) -> String {
    events
        .iter()
        .filter_map(|event| match event {
            Event::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn the_meta_request_has_its_documented_address_headers_and_fields() {
    let standin = start().await;
    let client = quick();
    let answer = drain(
        &client,
        ModelProvider::Meta,
        &standin.base_url(),
        &key(),
        &request("muse-spark-1.3", vec![user("Hello")]),
    )
    .await;
    assert!(answer.is_ok(), "{answer:?}");

    let requests = standin.requests();
    assert_eq!(requests.len(), 1, "one request, no retry");
    let sent = &requests[0];
    assert_eq!(sent.profile, Profile::Meta);
    assert_eq!(sent.method, "POST");
    assert_eq!(sent.path, "/v1/messages");
    assert_eq!(sent.query, None);
    assert_eq!(profile_headers(sent), ["authorization", "content-type"]);
    assert_eq!(
        header_of(sent, "authorization").as_deref(),
        Some(format!("Bearer {KEY}").as_str())
    );
    assert_eq!(
        keys_of(&sent.body),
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
    assert_eq!(sent.body["model"], "muse-spark-1.3");
    assert_eq!(sent.body["stream"], json!(true));
    assert_eq!(sent.body["output_config"], json!({ "effort": "high" }));
    assert_eq!(sent.body["tool_choice"], json!({ "type": "auto" }));
    assert_eq!(sent.body["tools"][0]["strict"], json!(true));
    assert!(
        sent.body["tools"][0].get("eager_input_streaming").is_none(),
        "Meta's documentation does not list it"
    );
    assert!(
        sent.body["tools"][0].get("cache_control").is_none(),
        "Meta needs no cache mark"
    );
    assert!(
        sent.body.get("fallbacks").is_none(),
        "Meta never takes fallbacks"
    );
}

#[tokio::test]
async fn the_anthropic_request_has_its_version_its_key_and_its_fields() {
    let standin = start().await;
    let client = quick();
    let answer = drain(
        &client,
        ModelProvider::Anthropic,
        &standin.base_url(),
        &key(),
        &request("claude-opus-5-5", vec![user("Hello")]),
    )
    .await;
    assert!(answer.is_ok(), "{answer:?}");

    let requests = standin.requests();
    let sent = &requests[0];
    assert_eq!(sent.profile, Profile::Anthropic);
    assert_eq!(sent.path, "/v1/messages");
    assert_eq!(
        profile_headers(sent),
        [
            "anthropic-beta",
            "anthropic-version",
            "content-type",
            "x-api-key"
        ],
        "the key as x-api-key, the version, the JSON type and the beta value of fallbacks"
    );
    assert_eq!(header_of(sent, "x-api-key").as_deref(), Some(KEY));
    assert_eq!(
        header_of(sent, "anthropic-version").as_deref(),
        Some("2026-10-21")
    );
    assert_eq!(
        header_of(sent, "anthropic-beta").as_deref(),
        Some("server-side-fallback-2026-07-01")
    );
    assert!(header_of(sent, "authorization").is_none());
    assert_eq!(
        keys_of(&sent.body),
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
    assert_eq!(sent.body["fallbacks"], json!("default"));
    assert_eq!(sent.body["tools"][0]["eager_input_streaming"], json!(true));
    assert_eq!(sent.body["tools"][0]["strict"], json!(true));
    assert_eq!(
        sent.body["system"],
        json!([{
            "type": "text",
            "text": "You help a customer write a ticket.",
            "cache_control": { "type": "ephemeral" }
        }])
    );
}

#[tokio::test]
async fn haiku_is_sent_without_fallbacks_and_without_their_beta_header() {
    let standin = start().await;
    drain(
        &quick(),
        ModelProvider::Anthropic,
        &standin.base_url(),
        &key(),
        &request("claude-haiku-5-5", vec![user("Hello")]),
    )
    .await
    .expect("the answer");

    let sent = &standin.requests()[0];
    assert!(
        sent.body.get("fallbacks").is_none(),
        "Haiku 5.5 takes no fallbacks"
    );
    assert!(header_of(sent, "anthropic-beta").is_none());
    assert_eq!(sent.body["output_config"], json!({ "effort": "high" }));
}

#[tokio::test]
async fn meta_refuses_the_max_effort_and_sends_nothing() {
    let standin = start().await;
    let mut asked = request("muse-spark-1.3", vec![user("Hello")]);
    asked.effort = Effort::Max;
    let outcome = quick()
        .stream(
            Endpoint {
                provider: ModelProvider::Meta,
                base: &standin.base_url(),
                key: &key(),
            },
            &asked,
        )
        .await;
    assert_eq!(outcome.err(), Some(ProviderError::Unsupported));
    assert!(standin.requests().is_empty(), "no request left the server");
}

#[tokio::test]
async fn a_text_answer_streams_its_pieces_and_is_kept_as_received() {
    let standin = start().await;
    standin.script([Reply::Turn(Turn::text("Hello, I can help with that."))]);
    let events = drain(
        &quick(),
        ModelProvider::Anthropic,
        &standin.base_url(),
        &key(),
        &request("claude-opus-5-5", vec![user("Hi")]),
    )
    .await
    .expect("the answer");

    assert_eq!(text_of(&events), "Hello, I can help with that.");
    assert!(events.iter().any(|event| matches!(
        event,
        Event::Usage(usage) if usage.input_tokens == 12 && usage.output_tokens == 7
    )));
    assert!(events.contains(&Event::Stop(StopReason::EndTurn)));
    let message = complete(&events);
    assert_eq!(
        message.content,
        vec![json!({ "type": "text", "text": "Hello, I can help with that." })]
    );
    assert!(message.tool_calls.is_empty());
    assert_eq!(message.usage.output_tokens, 7);
}

#[tokio::test]
async fn a_tool_call_followed_by_text_comes_in_the_order_of_the_answer() {
    let standin = start().await;
    standin.script([Reply::Turn(Turn {
        blocks: vec![
            Block::ToolUse {
                id: "toolu_1".to_owned(),
                name: "update_ticket_draft".to_owned(),
                input_json: "{\"title\": \"Printer offline\"}".to_owned(),
            },
            Block::Text("I wrote the title.".to_owned()),
        ],
        stop_reason: "tool_use",
        input_tokens: 40,
        output_tokens: 20,
    })]);
    let events = drain(
        &quick(),
        ModelProvider::Anthropic,
        &standin.base_url(),
        &key(),
        &request("claude-opus-5-5", vec![user("The printer is offline")]),
    )
    .await
    .expect("the answer");

    let message = complete(&events);
    assert_eq!(message.stop_reason, StopReason::ToolUse);
    assert_eq!(
        message.content[0],
        json!({
            "type": "tool_use",
            "id": "toolu_1",
            "name": "update_ticket_draft",
            "input": { "title": "Printer offline" }
        })
    );
    assert_eq!(
        message.content[1],
        json!({ "type": "text", "text": "I wrote the title." })
    );
    assert_eq!(message.tool_calls.len(), 1);
    assert_eq!(
        message.tool_calls[0].input,
        Ok(json!({ "title": "Printer offline" }))
    );
    assert_eq!(text_of(&events), "I wrote the title.");
}

#[tokio::test]
async fn several_tool_calls_in_one_turn_are_all_read_in_order() {
    let standin = start().await;
    standin.script([Reply::Turn(Turn {
        blocks: vec![
            Block::ToolUse {
                id: "toolu_a".to_owned(),
                name: "update_ticket_draft".to_owned(),
                input_json: "{\"title\": \"First\"}".to_owned(),
            },
            Block::ToolUse {
                id: "toolu_b".to_owned(),
                name: "update_ticket_draft".to_owned(),
                input_json: "{\"title\": \"Second\"}".to_owned(),
            },
        ],
        stop_reason: "tool_use",
        input_tokens: 40,
        output_tokens: 20,
    })]);
    let events = drain(
        &quick(),
        ModelProvider::Anthropic,
        &standin.base_url(),
        &key(),
        &request("claude-opus-5-5", vec![user("Two things")]),
    )
    .await
    .expect("the answer");

    let message = complete(&events);
    let ids: Vec<&str> = message
        .tool_calls
        .iter()
        .map(|call| call.id.as_str())
        .collect();
    assert_eq!(ids, ["toolu_a", "toolu_b"]);
    assert_eq!(
        message.tool_calls[1].input,
        Ok(json!({ "title": "Second" }))
    );
    assert_eq!(message.content.len(), 2);
}

#[tokio::test]
async fn a_refusal_is_reported_with_its_tool_calls_and_nothing_else_is_decided_here() {
    let standin = start().await;
    standin.script([Reply::Turn(Turn {
        blocks: vec![Block::ToolUse {
            id: "toolu_r".to_owned(),
            name: "update_ticket_draft".to_owned(),
            input_json: "{\"title\": \"Refused\"}".to_owned(),
        }],
        stop_reason: "refusal",
        input_tokens: 5,
        output_tokens: 2,
    })]);
    let events = drain(
        &quick(),
        ModelProvider::Anthropic,
        &standin.base_url(),
        &key(),
        &request("claude-opus-5-5", vec![user("Something refused")]),
    )
    .await
    .expect("a refusal is an answer, not an error");

    assert!(events.contains(&Event::Stop(StopReason::Refusal)));
    let message = complete(&events);
    assert_eq!(message.stop_reason, StopReason::Refusal);
    assert_eq!(
        message.tool_calls.len(),
        1,
        "the calls are reported; the exchange runs none of them on a refusal"
    );
}

#[tokio::test]
async fn max_tokens_is_reported_and_the_truncated_text_is_kept() {
    let standin = start().await;
    standin.script([Reply::Turn(Turn {
        blocks: vec![Block::Text("The ticket is about a print".to_owned())],
        stop_reason: "max_tokens",
        input_tokens: 9,
        output_tokens: 4_000,
    })]);
    let events = drain(
        &quick(),
        ModelProvider::Meta,
        &standin.base_url(),
        &key(),
        &request("muse-spark-1.3", vec![user("Long")]),
    )
    .await
    .expect("the answer");

    let message = complete(&events);
    assert_eq!(message.stop_reason, StopReason::MaxTokens);
    assert_eq!(
        message.content,
        vec![json!({ "type": "text", "text": "The ticket is about a print" })]
    );
}

#[tokio::test]
async fn a_529_before_the_answer_is_retried_and_the_second_answer_is_used() {
    let standin = start().await;
    standin.script([
        Reply::Status {
            status: 529,
            message: "Overloaded".to_owned(),
            retry_after: None,
        },
        Reply::Turn(Turn::text("Back again.")),
    ]);
    let events = drain(
        &quick(),
        ModelProvider::Anthropic,
        &standin.base_url(),
        &key(),
        &request("claude-opus-5-5", vec![user("Hello")]),
    )
    .await
    .expect("the answer after the retry");

    assert_eq!(text_of(&events), "Back again.");
    assert_eq!(
        standin.requests().len(),
        2,
        "the failed request and its retry"
    );
}

#[tokio::test]
async fn a_503_from_meta_is_retried_too() {
    let standin = start().await;
    standin.script([
        Reply::Status {
            status: 503,
            message: "busy".to_owned(),
            retry_after: Some(60),
        },
        Reply::Turn(Turn::text("Here.")),
    ]);
    let events = drain(
        &quick(),
        ModelProvider::Meta,
        &standin.base_url(),
        &key(),
        &request("muse-spark-1.3", vec![user("Hello")]),
    )
    .await
    .expect("the answer after the retry");
    assert_eq!(text_of(&events), "Here.");
    assert_eq!(standin.requests().len(), 2);
}

#[tokio::test]
async fn a_failure_that_stays_is_retried_twice_and_then_reported() {
    let standin = start().await;
    standin.script((0..3).map(|_| Reply::Status {
        status: 529,
        message: "Overloaded".to_owned(),
        retry_after: None,
    }));
    let outcome = drain(
        &quick(),
        ModelProvider::Anthropic,
        &standin.base_url(),
        &key(),
        &request("claude-opus-5-5", vec![user("Hello")]),
    )
    .await;
    assert_eq!(outcome, Err(ProviderError::Unavailable));
    assert_eq!(
        standin.requests().len(),
        3,
        "the request and two retries, no more"
    );
}

#[tokio::test]
async fn a_rate_limit_that_stays_is_reported_as_one() {
    let standin = start().await;
    standin.script((0..3).map(|_| Reply::Status {
        status: 429,
        message: "slow down".to_owned(),
        retry_after: Some(1),
    }));
    let outcome = drain(
        &quick(),
        ModelProvider::Anthropic,
        &standin.base_url(),
        &key(),
        &request("claude-opus-5-5", vec![user("Hello")]),
    )
    .await;
    assert_eq!(outcome, Err(ProviderError::RateLimited));
    assert_eq!(standin.requests().len(), 3);
}

#[tokio::test]
async fn a_rejected_key_is_answered_once_and_never_retried() {
    let standin = start().await;
    let rejected = ApiKey::new("sk-invalid-key-1234".to_owned());
    let outcome = drain(
        &quick(),
        ModelProvider::Anthropic,
        &standin.base_url(),
        &rejected,
        &request("claude-opus-5-5", vec![user("Hello")]),
    )
    .await;
    assert_eq!(outcome, Err(ProviderError::KeyRejected));
    assert_eq!(
        standin.requests().len(),
        1,
        "a refused key is not sent again"
    );
}

#[tokio::test]
async fn an_unknown_model_is_reported_and_not_retried() {
    let standin = start().await;
    standin.script([Reply::Status {
        status: 404,
        message: "model: claude-unknown".to_owned(),
        retry_after: None,
    }]);
    let outcome = drain(
        &quick(),
        ModelProvider::Anthropic,
        &standin.base_url(),
        &key(),
        &request("claude-unknown", vec![user("Hello")]),
    )
    .await;
    assert_eq!(outcome, Err(ProviderError::ModelNotFound));
    assert_eq!(standin.requests().len(), 1);
}

#[tokio::test]
async fn a_stream_cut_in_the_middle_is_an_error_and_no_answer_is_complete() {
    let standin = start().await;
    standin.script([Reply::Cut {
        turn: Turn::text("This answer is never finished."),
        after: 6,
    }]);
    let mut stream = quick()
        .stream(
            Endpoint {
                provider: ModelProvider::Anthropic,
                base: &standin.base_url(),
                key: &key(),
            },
            &request("claude-opus-5-5", vec![user("Hello")]),
        )
        .await
        .expect("the answer starts");

    let mut seen = Vec::new();
    let error = loop {
        match stream.next_event().await {
            Ok(Some(event)) => seen.push(event),
            Ok(None) => panic!("the stream ended without an error: {seen:?}"),
            Err(error) => break error,
        }
    };
    assert_eq!(error, ProviderError::Interrupted);
    assert!(
        !seen.iter().any(|event| matches!(event, Event::Complete(_))),
        "a cut answer is never complete"
    );
    assert!(
        !seen.iter().any(|event| matches!(event, Event::Stop(_))),
        "the cut comes before the stop reason"
    );
    assert!(
        seen.iter().any(|event| matches!(event, Event::Text { .. })),
        "the pieces before the cut were read: {seen:?}"
    );
}

#[tokio::test]
async fn the_binding_error_is_retried_once_without_the_thinking_blocks() {
    let standin = start().await;
    standin.script([
        Reply::Status {
            status: 400,
            message: BINDING.to_owned(),
            retry_after: None,
        },
        Reply::Turn(Turn::text("Thanks.")),
    ]);
    let history = vec![
        user("Hi"),
        json!({
            "role": "assistant",
            "content": [
                { "type": "thinking", "thinking": "", "signature": "sig-1" },
                { "type": "text", "text": "Which printer?" }
            ]
        }),
        user("The office one"),
    ];
    let events = drain(
        &quick(),
        ModelProvider::Anthropic,
        &standin.base_url(),
        &key(),
        &request("claude-opus-5-5", history.clone()),
    )
    .await
    .expect("the retried answer");
    assert_eq!(text_of(&events), "Thanks.");

    let sent = standin.requests();
    assert_eq!(sent.len(), 2, "one retry");
    assert_eq!(
        sent[0].body["messages"][1]["content"][0],
        json!({ "type": "thinking", "thinking": "", "signature": "sig-1" }),
        "the first request carries the thinking block"
    );
    assert_eq!(
        sent[1].body["messages"][1]["content"],
        json!([{ "type": "text", "text": "Which printer?" }]),
        "the retry does not"
    );
    assert_eq!(sent[1].body["messages"][0], history[0]);
    assert_eq!(sent[1].body["messages"][2], history[2]);
}

#[tokio::test]
async fn the_binding_error_is_retried_only_once() {
    let standin = start().await;
    let binding = || Reply::Status {
        status: 400,
        message: BINDING.to_owned(),
        retry_after: None,
    };
    standin.script([
        binding(),
        binding(),
        Reply::Turn(Turn::text("never reached")),
    ]);
    let outcome = drain(
        &quick(),
        ModelProvider::Anthropic,
        &standin.base_url(),
        &key(),
        &request(
            "claude-opus-5-5",
            vec![
                user("Hi"),
                json!({ "role": "assistant", "content": [{ "type": "thinking", "thinking": "", "signature": "s" }, { "type": "text", "text": "x" }] }),
                user("More"),
            ],
        ),
    )
    .await;
    assert_eq!(outcome, Err(ProviderError::Refused { status: 400 }));
    assert_eq!(
        standin.requests().len(),
        2,
        "the request and one retry, no third"
    );
}

#[tokio::test]
async fn the_meta_profile_has_no_binding_retry() {
    let standin = start().await;
    standin.script([Reply::Status {
        status: 400,
        message: BINDING.to_owned(),
        retry_after: None,
    }]);
    let outcome = drain(
        &quick(),
        ModelProvider::Meta,
        &standin.base_url(),
        &key(),
        &request("muse-spark-1.3", vec![user("Hi")]),
    )
    .await;
    assert_eq!(outcome, Err(ProviderError::Refused { status: 400 }));
    assert_eq!(standin.requests().len(), 1);
}

#[tokio::test]
async fn the_next_request_sends_the_blocks_of_the_last_answer_unchanged() {
    let standin = start().await;
    standin.script([
        Reply::Turn(Turn {
            blocks: vec![
                Block::Thinking {
                    text: "Weighing the options".to_owned(),
                    signature: "sig-xyz".to_owned(),
                },
                Block::Text("Let me note the title.".to_owned()),
                Block::ToolUse {
                    id: "toolu_9".to_owned(),
                    name: "update_ticket_draft".to_owned(),
                    input_json: "{\"title\": \"Printer\", \"description\": \"Línea ñ €\"}"
                        .to_owned(),
                },
            ],
            stop_reason: "tool_use",
            input_tokens: 50,
            output_tokens: 30,
        }),
        Reply::Turn(Turn::text("Done.")),
    ]);
    let client = quick();
    let first = drain(
        &client,
        ModelProvider::Anthropic,
        &standin.base_url(),
        &key(),
        &request("claude-opus-5-5", vec![user("My printer is offline.")]),
    )
    .await
    .expect("the first answer");
    let answer = complete(&first);

    let second = request(
        "claude-opus-5-5",
        vec![
            user("My printer is offline."),
            json!({ "role": "assistant", "content": answer.content }),
            json!({
                "role": "user",
                "content": [{ "type": "tool_result", "tool_use_id": "toolu_9", "content": "Draft updated." }]
            }),
        ],
    );
    drain(
        &client,
        ModelProvider::Anthropic,
        &standin.base_url(),
        &key(),
        &second,
    )
    .await
    .expect("the second answer");

    let sent = standin.requests();
    assert_eq!(sent.len(), 2);
    let sent_back = &sent[1].body["messages"][1]["content"];
    assert_eq!(
        serde_json::to_string(sent_back).expect("JSON"),
        serde_json::to_string(&answer.content).expect("JSON"),
        "the blocks go back byte for byte, reasoning included"
    );
    assert_eq!(answer.content[0]["signature"], "sig-xyz");
    assert_eq!(sent[0].body["tools"], sent[1].body["tools"]);
    assert_eq!(sent[0].body["system"], sent[1].body["system"]);
}

#[tokio::test]
async fn an_invalid_tool_input_is_an_error_value_and_the_answer_goes_on() {
    let standin = start().await;
    standin.script([Reply::Turn(Turn {
        blocks: vec![
            Block::ToolUse {
                id: "toolu_bad".to_owned(),
                name: "update_ticket_draft".to_owned(),
                input_json: "{\"title\": \"Printer".to_owned(),
            },
            Block::Text("Could you say that again?".to_owned()),
        ],
        stop_reason: "tool_use",
        input_tokens: 30,
        output_tokens: 12,
    })]);
    let events = drain(
        &quick(),
        ModelProvider::Anthropic,
        &standin.base_url(),
        &key(),
        &request("claude-opus-5-5", vec![user("Printer")]),
    )
    .await
    .expect("the stream itself is fine");

    let message = complete(&events);
    assert_eq!(message.content[0]["input"], json!({}));
    assert_eq!(
        message.content[1],
        json!({ "type": "text", "text": "Could you say that again?" })
    );
    assert_eq!(message.tool_calls.len(), 1);
    assert!(
        message.tool_calls[0].input.is_err(),
        "a truncated input is never run"
    );
}

#[tokio::test]
async fn the_logs_of_a_call_hold_neither_the_key_nor_the_message_body() {
    let logs = captured_logs();
    let standin = start().await;
    let secret = "sk-secret-key-marker-8642";
    let body_text = "CONFIDENTIAL-BODY-7731: my badge is 4411";
    standin.script([
        Reply::Status {
            status: 529,
            message: "Overloaded".to_owned(),
            retry_after: None,
        },
        Reply::Turn(Turn::text("ok")),
    ]);

    // A probe of the capture: without it, the checks below would pass on an empty capture.
    tracing::info!(
        probe = "assistant-messages-check",
        "the log capture of this test is on"
    );
    drain(
        &quick(),
        ModelProvider::Anthropic,
        &standin.base_url(),
        &ApiKey::new(secret.to_owned()),
        &request("claude-opus-5-5", vec![user(body_text)]),
    )
    .await
    .expect("the answer after one retry");

    let logged = String::from_utf8_lossy(&logs.0.lock().expect("the log buffer")).into_owned();
    assert!(
        logged.contains("assistant-messages-check"),
        "the capture holds the probe: {logged}"
    );
    assert!(
        logged.contains("retrying after a pause"),
        "the retry is logged, so the check covers a warning: {logged}"
    );
    assert!(
        !logged.contains(secret),
        "a log line holds the key: {logged}"
    );
    assert!(
        !logged.contains("CONFIDENTIAL-BODY-7731"),
        "a log line holds the message body: {logged}"
    );
}

// The Gemini profile: Chat Completions behind the same request, stream and events (milestone M6, "Gemini").

#[tokio::test]
async fn the_gemini_request_has_its_path_its_bearer_and_the_chat_completions_fields() {
    let standin = start().await;
    let answer = drain(
        &quick(),
        ModelProvider::Gemini,
        &standin.base_url(),
        &key(),
        &request("gemini-3.8-flash", vec![user("Hello")]),
    )
    .await
    .expect("the answer");
    assert_eq!(text_of(&answer), "Scripted answer.");

    let requests = standin.requests();
    assert_eq!(requests.len(), 1, "one request, no retry");
    let sent = &requests[0];
    assert_eq!(sent.profile, Profile::Gemini);
    assert_eq!(sent.method, "POST");
    assert_eq!(sent.path, "/v1beta/openai/chat/completions");
    assert_eq!(sent.query, None);
    assert_eq!(profile_headers(sent), ["authorization", "content-type"]);
    assert_eq!(
        header_of(sent, "authorization").as_deref(),
        Some(format!("Bearer {KEY}").as_str())
    );
    assert_eq!(
        keys_of(&sent.body),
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
    assert_eq!(sent.body["model"], "gemini-3.8-flash");
    assert_eq!(sent.body["stream"], json!(true));
    assert_eq!(
        sent.body["stream_options"],
        json!({ "include_usage": true })
    );
    assert_eq!(sent.body["max_tokens"], json!(4_000));
    assert_eq!(sent.body["reasoning_effort"], json!("high"));
    assert_eq!(sent.body["tool_choice"], json!("auto"));
    assert_eq!(sent.body["tools"][0]["type"], json!("function"));
    assert_eq!(
        sent.body["tools"][0]["function"]["name"],
        json!("update_ticket_draft")
    );
    assert_eq!(
        sent.body["tools"][0]["function"]["parameters"],
        tool().input_schema,
        "the schema goes as it is"
    );
    assert_eq!(
        sent.body["messages"],
        json!([
            { "role": "system", "content": "You help a customer write a ticket." },
            { "role": "user", "content": "Hello" }
        ])
    );
}

#[tokio::test]
async fn gemini_refuses_an_effort_above_high_and_sends_nothing() {
    let standin = start().await;
    let mut xhigh = request("gemini-3.8-flash", vec![user("Hello")]);
    xhigh.effort = Effort::Xhigh;
    let outcome = drain(
        &quick(),
        ModelProvider::Gemini,
        &standin.base_url(),
        &key(),
        &xhigh,
    )
    .await;
    assert_eq!(outcome, Err(ProviderError::Unsupported));
    assert!(standin.requests().is_empty(), "nothing was sent");
}

#[tokio::test]
async fn a_gemini_answer_of_text_and_a_tool_call_comes_back_as_messages_blocks() {
    let standin = start().await;
    standin.script([Reply::Turn(Turn {
        blocks: vec![
            Block::Text("I wrote the title.".to_owned()),
            Block::ToolUse {
                id: "call_1".to_owned(),
                name: "update_ticket_draft".to_owned(),
                input_json: "{\"title\": \"Printer offline\"}".to_owned(),
            },
        ],
        stop_reason: "tool_use",
        input_tokens: 40,
        output_tokens: 20,
    })]);
    let events = drain(
        &quick(),
        ModelProvider::Gemini,
        &standin.base_url(),
        &key(),
        &request("gemini-3.8-flash", vec![user("The printer is offline")]),
    )
    .await
    .expect("the answer");

    assert_eq!(text_of(&events), "I wrote the title.");
    assert!(events.contains(&Event::Stop(StopReason::ToolUse)));
    assert!(events.iter().any(|event| matches!(
        event,
        Event::Usage(usage) if usage.input_tokens == 40 && usage.output_tokens == 20
    )));
    let message = complete(&events);
    assert_eq!(message.stop_reason, StopReason::ToolUse);
    assert_eq!(
        message.content,
        vec![
            json!({ "type": "text", "text": "I wrote the title." }),
            json!({
                "type": "tool_use",
                "id": "call_1",
                "name": "update_ticket_draft",
                "input": { "title": "Printer offline" },
                "extra_content": taskel_standin::gemini_extra_content(0),
            }),
        ]
    );
    assert_eq!(message.tool_calls.len(), 1);
    assert_eq!(message.tool_calls[0].index, 1);
    assert_eq!(
        message.tool_calls[0].input,
        Ok(json!({ "title": "Printer offline" }))
    );
}

#[tokio::test]
async fn the_next_gemini_request_sends_the_call_back_with_its_extra_content_and_its_result() {
    let standin = start().await;
    standin.script([
        Reply::Turn(Turn {
            blocks: vec![Block::ToolUse {
                id: "call_9".to_owned(),
                name: "update_ticket_draft".to_owned(),
                input_json: "{\"title\": \"Printer\", \"description\": \"Línea ñ €\"}".to_owned(),
            }],
            stop_reason: "tool_use",
            input_tokens: 50,
            output_tokens: 30,
        }),
        Reply::Turn(Turn::text("Done.")),
    ]);
    let client = quick();
    let first = drain(
        &client,
        ModelProvider::Gemini,
        &standin.base_url(),
        &key(),
        &request("gemini-3.8-flash", vec![user("My printer is offline.")]),
    )
    .await
    .expect("the first answer");
    let answer = complete(&first);

    let second = request(
        "gemini-3.8-flash",
        vec![
            user("My printer is offline."),
            json!({ "role": "assistant", "content": answer.content }),
            json!({
                "role": "user",
                "content": [{ "type": "tool_result", "tool_use_id": "call_9", "content": "Draft updated." }]
            }),
        ],
    );
    let events = drain(
        &client,
        ModelProvider::Gemini,
        &standin.base_url(),
        &key(),
        &second,
    )
    .await
    .expect("the second answer");
    assert_eq!(text_of(&events), "Done.");

    let sent = standin.requests();
    assert_eq!(sent.len(), 2);
    let messages = &sent[1].body["messages"];
    assert_eq!(
        messages[2],
        json!({
            "role": "assistant",
            "content": null,
            "tool_calls": [{
                "id": "call_9",
                "type": "function",
                "function": {
                    "name": "update_ticket_draft",
                    "arguments": serde_json::to_string(&json!({ "title": "Printer", "description": "Línea ñ €" })).expect("JSON"),
                },
                "extra_content": taskel_standin::gemini_extra_content(0),
            }],
        }),
        "the call goes back with the thought signature Gemini gave it"
    );
    assert_eq!(
        messages[3],
        json!({ "role": "tool", "tool_call_id": "call_9", "content": "Draft updated." })
    );
    assert_eq!(sent[0].body["tools"], sent[1].body["tools"]);
    assert_eq!(sent[0].body["messages"][0], sent[1].body["messages"][0]);
}

#[tokio::test]
async fn a_503_from_gemini_is_retried_and_a_refused_gemini_key_is_not() {
    let standin = start().await;
    standin.script([
        Reply::Status {
            status: 503,
            message: "The model is overloaded.".to_owned(),
            retry_after: None,
        },
        Reply::Turn(Turn::text("Here.")),
    ]);
    let events = drain(
        &quick(),
        ModelProvider::Gemini,
        &standin.base_url(),
        &key(),
        &request("gemini-3.8-flash", vec![user("Hello")]),
    )
    .await
    .expect("the answer after the retry");
    assert_eq!(text_of(&events), "Here.");
    assert_eq!(standin.requests().len(), 2);

    // Google refuses a key with 400 and the reason API_KEY_INVALID: a refused key, sent once.
    let refused = start().await;
    let outcome = drain(
        &quick(),
        ModelProvider::Gemini,
        &refused.base_url(),
        &ApiKey::new("sk-invalid-key-1234".to_owned()),
        &request("gemini-3.8-flash", vec![user("Hello")]),
    )
    .await;
    assert_eq!(outcome, Err(ProviderError::KeyRejected));
    assert_eq!(
        refused.requests().len(),
        1,
        "a refused key is not sent again"
    );

    // Any other 400 is a refused request, not a refused key.
    let other = start().await;
    other.script([Reply::Status {
        status: 400,
        message: "Invalid JSON payload received.".to_owned(),
        retry_after: None,
    }]);
    let outcome = drain(
        &quick(),
        ModelProvider::Gemini,
        &other.base_url(),
        &key(),
        &request("gemini-3.8-flash", vec![user("Hello")]),
    )
    .await;
    assert_eq!(outcome, Err(ProviderError::Refused { status: 400 }));
}

#[tokio::test]
async fn a_gemini_stream_cut_in_the_middle_is_an_error_and_no_answer_is_complete() {
    let standin = start().await;
    standin.script([Reply::Cut {
        turn: Turn::text("This answer is never finished."),
        after: 6,
    }]);
    let mut stream = quick()
        .stream(
            Endpoint {
                provider: ModelProvider::Gemini,
                base: &standin.base_url(),
                key: &key(),
            },
            &request("gemini-3.8-flash", vec![user("Hello")]),
        )
        .await
        .expect("the answer starts");

    let mut seen = Vec::new();
    let error = loop {
        match stream.next_event().await {
            Ok(Some(event)) => seen.push(event),
            Ok(None) => panic!("the stream ended without an error: {seen:?}"),
            Err(error) => break error,
        }
    };
    assert_eq!(error, ProviderError::Interrupted);
    assert!(
        !seen.iter().any(|event| matches!(event, Event::Complete(_))),
        "a cut answer is never complete"
    );
    assert!(
        seen.iter().any(|event| matches!(event, Event::Text { .. })),
        "the pieces before the cut were read: {seen:?}"
    );
}
