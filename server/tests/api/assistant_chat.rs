//! Integration tests of the ticket assistant's conversations (milestone M6-A, docs/milestones/M6-assistant.md, "Tests" → "Exchanges"):
//! the status and the sessions of one user, the exchanges of both profiles against the stand-in (the tool, several calls, a bad
//! input, a refused field, the text null, a project of another client, refusal, the length limit, retries, a rejected key, a cut
//! stream), what the provider
//! receives, the limits and the budget, one exchange at a time, a session unused for a day, and a ticket made from a session.

use std::{
    net::{Ipv4Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use axum::{
    Router,
    http::{HeaderName, StatusCode, header},
};
use chrono::{Duration as ChronoDuration, Utc};
use serde_json::{Value, json};
use sqlx::PgPool;
use taskel_server::{
    AppState,
    actor::{Actor, Credential},
    assistant::providers::ProviderClient,
    build_app,
    domain::{
        assistant_draft::AssistantDraft,
        assistant_exchange::{self, SendAssistantMessage},
        common::{Locale, UserKind, UserRole, Via},
    },
    state::MAX_RUNNING_EXCHANGES,
};
use taskel_standin::{Block, Recorded, Reply as Scripted, StandIn, Turn};
use uuid::Uuid;

use crate::common::{self, seed, tickets, work};

/// A key the stand-in accepts: none of its words (`invalid`, `limited`, `broken`) is in it.
const KEY: &str = "sk-valid-stand-in-key-1234";

/// The providers the exchanges run on, each with a model that does not train on the content it receives.
const PROVIDERS: [(&str, &str); 2] = [
    ("meta", "muse-spark-1.3"),
    ("anthropic", "claude-haiku-5-5"),
];

/// The application over the test database, a stand-in provider on loopback, and an administrator's session. The provider client
/// waits a millisecond between its retries, so the tests stay short.
struct Harness {
    app: Router,
    state: AppState,
    standin: StandIn,
    admin: String,
}

async fn harness(pool: &PgPool, vars: &[(&str, &str)]) -> Harness {
    // The stand-in starts first: its origin is the one custom address the operator lists (TASKEL_ASSISTANT_CUSTOM_ORIGINS).
    let standin = StandIn::start(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
        .await
        .expect("the stand-in starts");
    let origin = standin.base_url();
    let mut all: Vec<(&str, &str)> = vars.to_vec();
    all.push(("TASKEL_ASSISTANT_CUSTOM_ORIGINS", origin.as_str()));
    let mut state = AppState::new(pool.clone(), common::config_with(&all));
    state.providers = Arc::new(ProviderClient::with_pauses([
        Duration::from_millis(1),
        Duration::from_millis(1),
    ]));
    let admin_id = seed::staff(pool, "owner@example.test", UserRole::Admin).await;
    let admin = seed::session_for(pool, admin_id).await;
    Harness {
        app: build_app(state.clone()),
        state,
        standin,
        admin,
    }
}

/// Saves a connection to the stand-in under `provider`'s label, with `key`, and the settings that use it.
async fn configure(h: &Harness, provider: &str, model: &str, key: &str) {
    let created = common::send(
        h.app.clone(),
        common::json(
            "POST",
            "/api/v1/admin/model-connections",
            Some(h.admin.as_str()),
            &json!({
                "label": format!("{provider} {key}"),
                "provider": provider,
                "api_key": key,
                "base_url": h.standin.base_url(),
            }),
        ),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.text());
    let id = created.json()["id"].as_str().expect("the id").to_owned();
    settings(h, &id, model, false).await;
}

/// Saves the assistant's settings: the connection, the model and the training switch, at the effort `low`.
async fn settings(h: &Harness, connection: &str, model: &str, allow_training: bool) {
    let saved = common::send(
        h.app.clone(),
        common::json(
            "PUT",
            "/api/v1/admin/assistant",
            Some(h.admin.as_str()),
            &json!({
                "connection_id": connection,
                "model": model,
                "effort": "low",
                "allow_training": allow_training,
            }),
        ),
    )
    .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text());
}

/// The first configured connection's id, for the settings of a test that changes only the model.
async fn connection_id(pool: &PgPool) -> String {
    let id: Option<Uuid> =
        sqlx::query_scalar("SELECT connection_id FROM assistant_settings WHERE id = 1")
            .fetch_one(pool)
            .await
            .expect("the settings row");
    id.expect("a connection is saved").to_string()
}

/// A client with AI consent and one client administrator: the client id, the user id and the user's session token.
async fn acme(pool: &PgPool) -> (Uuid, Uuid, String) {
    let client = seed::client(pool, "Acme", "acme").await;
    tickets::set_ai_consent(pool, client, true).await;
    let user =
        seed::client_user(pool, client, "ana@acme.example.test", UserRole::ClientAdmin).await;
    let token = seed::session_for(pool, user).await;
    (client, user, token)
}

/// A draft with every field empty, as the form holds it before anything is written.
fn blank() -> Value {
    json!({
        "kind": null,
        "priority": null,
        "project": null,
        "title": null,
        "description": null,
        "steps_to_reproduce": null,
        "expected_behavior": null,
        "actual_behavior": null,
        "environment": null,
    })
}

/// Opens a session with `draft`, and answers its id.
async fn open(h: &Harness, token: &str, draft: Value) -> String {
    let reply = common::send(
        h.app.clone(),
        common::json(
            "POST",
            "/api/v1/assistant/sessions",
            Some(token),
            &json!({ "draft": draft }),
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
    reply.json()["id"].as_str().expect("the id").to_owned()
}

/// One message to a session, with the draft the form holds now.
async fn say(h: &Harness, token: &str, session: &str, text: &str, draft: Value) -> common::Reply {
    common::send(
        h.app.clone(),
        common::json(
            "POST",
            &format!("/api/v1/assistant/sessions/{session}/messages"),
            Some(token),
            &json!({ "text": text, "draft": draft }),
        ),
    )
    .await
}

/// The session as `token` reads it.
async fn read(h: &Harness, token: &str, session: &str) -> common::Reply {
    common::send(
        h.app.clone(),
        common::bare(
            "GET",
            &format!("/api/v1/assistant/sessions/{session}"),
            Some(token),
        ),
    )
    .await
}

/// The events of a streamed answer, in order: the name of each event and its data as JSON.
fn events(reply: &common::Reply) -> Vec<(String, Value)> {
    reply
        .text()
        .split("\n\n")
        .filter_map(|block| {
            let mut name = None;
            let mut data = String::new();
            for line in block.lines() {
                if let Some(value) = line.strip_prefix("event:") {
                    name = Some(value.trim().to_owned());
                } else if let Some(value) = line.strip_prefix("data:") {
                    data.push_str(value.trim_start());
                }
            }
            name.map(|name| (name, serde_json::from_str(&data).unwrap_or(Value::Null)))
        })
        .collect()
}

/// The text of the `text` events of an answer, put together.
fn streamed_text(events: &[(String, Value)]) -> String {
    events
        .iter()
        .filter(|(name, _)| name == "text")
        .filter_map(|(_, data)| data["text"].as_str())
        .collect()
}

/// The data of the events called `name`, in order.
fn data_of<'a>(events: &'a [(String, Value)], name: &str) -> Vec<&'a Value> {
    events
        .iter()
        .filter(|(event, _)| event == name)
        .map(|(_, data)| data)
        .collect()
}

/// One scripted turn that calls the tool with `input`.
fn tool_turn(id: &str, input: &Value) -> Turn {
    Turn {
        blocks: vec![Block::ToolUse {
            id: id.to_owned(),
            name: "update_ticket_draft".to_owned(),
            input_json: input.to_string(),
        }],
        stop_reason: "tool_use",
        input_tokens: 20,
        output_tokens: 9,
    }
}

/// One call of the tool in a turn, with `input` (the tool's input as the model writes it).
fn tool_use(id: &str, input: &Value) -> Block {
    Block::ToolUse {
        id: id.to_owned(),
        name: "update_ticket_draft".to_owned(),
        input_json: input.to_string(),
    }
}

/// The `tool_result` block of the call `id`, which the second request of a turn carries with the results of the turn's calls.
fn result_of(h: &Harness, before: usize, id: &str) -> Value {
    let sent = received_since(h, before);
    sent[1].body["messages"][2]["content"]
        .as_array()
        .and_then(|blocks| {
            blocks
                .iter()
                .find(|block| block["tool_use_id"] == id)
                .cloned()
        })
        .expect("the result of the call")
}

/// The answer of a `tool_result` block, parsed as JSON. An error answer is a sentence, not JSON, and gives `Null`.
fn answer_of(block: &Value) -> Value {
    serde_json::from_str(block["content"].as_str().unwrap_or_default()).unwrap_or(Value::Null)
}

/// The text of the message's first text block (the context or the note, when there is one).
fn first_text(message: &Value) -> String {
    message["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

/// The tokens the server counted for the assistant, in all days: (input, output).
async fn usage(pool: &PgPool) -> (i64, i64) {
    sqlx::query_as(
        "SELECT COALESCE(SUM(input_tokens), 0)::bigint, COALESCE(SUM(output_tokens), 0)::bigint FROM assistant_usage",
    )
    .fetch_one(pool)
    .await
    .expect("the usage")
}

/// The messages the stand-in received since `from` (an index into its requests), in order.
fn received_since(h: &Harness, from: usize) -> Vec<Recorded> {
    h.standin.requests().into_iter().skip(from).collect()
}

#[sqlx::test(migrations = "./migrations")]
async fn the_status_says_why_a_client_cannot_use_the_assistant(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let client = seed::client(&pool, "Acme", "acme").await;
    let user = seed::client_user(
        &pool,
        client,
        "ana@acme.example.test",
        UserRole::ClientAdmin,
    )
    .await;
    let token = seed::session_for(&pool, user).await;

    let status = |token: String| {
        let app = h.app.clone();
        async move {
            common::send(
                app,
                common::bare("GET", "/api/v1/assistant/status", Some(token.as_str())),
            )
            .await
            .json()
        }
    };
    let without_consent = status(token.clone()).await;
    assert_eq!(without_consent["available"], false);
    assert_eq!(without_consent["reason"], "no_consent");
    assert_eq!(without_consent["max_turns"], 30);
    assert_eq!(without_consent["messages_per_hour"], 40);
    assert_eq!(without_consent["message_max_chars"], 4000);

    tickets::set_ai_consent(&pool, client, true).await;
    assert_eq!(status(token.clone()).await["reason"], "not_configured");

    configure(&h, "meta", "muse-spark-1.3", KEY).await;
    let configured = status(token.clone()).await;
    assert_eq!(configured["available"], true, "{configured}");
    assert_eq!(configured["reason"], Value::Null);
    assert_eq!(configured["provider"], "meta");
    assert_eq!(configured["trains_on_content"], false);

    let connection = connection_id(&pool).await;
    settings(&h, &connection, "muse-spark-1.3-contributor", true).await;
    let training = status(token.clone()).await;
    assert_eq!(
        training["trains_on_content"], true,
        "a contributor model is marked"
    );

    let staff = common::send(
        h.app.clone(),
        common::bare("GET", "/api/v1/assistant/status", Some(h.admin.as_str())),
    )
    .await;
    assert_eq!(staff.status, StatusCode::OK);
    assert_eq!(staff.json()["available"], false, "staff hold no assistant");
    assert_eq!(staff.json()["reason"], Value::Null);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_session_starts_from_the_draft_and_only_its_owner_reads_it(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    configure(&h, "meta", "muse-spark-1.3", KEY).await;
    let (client, _ana, ana) = acme(&pool).await;
    let ben_id =
        seed::client_user(&pool, client, "ben@acme.example.test", UserRole::ClientUser).await;
    let ben = seed::session_for(&pool, ben_id).await;
    let globex = seed::client(&pool, "Globex", "globex").await;
    tickets::set_ai_consent(&pool, globex, true).await;
    let gus_id = seed::client_user(
        &pool,
        globex,
        "gus@globex.example.test",
        UserRole::ClientAdmin,
    )
    .await;
    let gus = seed::session_for(&pool, gus_id).await;

    let mut draft = blank();
    draft["title"] = json!("Export");
    let session = open(&h, &ana, draft).await;

    let restored = read(&h, &ana, &session).await;
    assert_eq!(restored.status, StatusCode::OK, "{}", restored.text());
    assert_eq!(restored.json()["draft"]["title"], "Export");
    assert_eq!(restored.json()["transcript"], json!([]));
    assert_eq!(restored.json()["status"], "open");
    assert_eq!(restored.json()["user_messages"], 0);
    assert_eq!(restored.json()["max_turns"], 30);

    for (who, token) in [
        ("a colleague", &ben),
        ("another client", &gus),
        ("staff", &h.admin),
    ] {
        let reply = read(&h, token, &session).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{who} gets not_found");
    }
    for (who, token) in [("a colleague", &ben), ("another client", &gus)] {
        let message = say(&h, token, &session, "Hello", blank()).await;
        assert_eq!(
            message.status,
            StatusCode::NOT_FOUND,
            "{who} cannot write to it"
        );
    }
    let staff_message = say(&h, &h.admin, &session, "Hello", blank()).await;
    assert_eq!(
        staff_message.status,
        StatusCode::FORBIDDEN,
        "staff hold no assistant"
    );
    assert!(
        h.standin.requests().is_empty(),
        "no refused message reached the provider"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_tool_call_then_text_streams_the_answer_fills_the_draft_and_stores_the_exchange(
    pool: PgPool,
) {
    let h = harness(&pool, &[]).await;
    let (client, _ana, ana) = acme(&pool).await;
    work::project(&h.app, &h.admin, "ACM", Some(client)).await;
    for (index, (provider, model)) in PROVIDERS.iter().enumerate() {
        configure(&h, provider, model, KEY).await;
        let session = open(&h, &ana, blank()).await;
        let before = h.standin.requests().len();
        let usage_before = usage(&pool).await;
        h.standin.script([
            Scripted::Turn(tool_turn(
                "t1",
                &json!({
                    "kind": "bug",
                    "title": "Export fails",
                    "description": "The CSV export fails after 20 rows.",
                    "project": null, "priority": null, "steps_to_reproduce": null,
                    "expected_behavior": null, "actual_behavior": null, "environment": null,
                }),
            )),
            Scripted::Turn(Turn::text("Thanks. Which browser do you use?")),
        ]);

        let reply = say(
            &h,
            &ana,
            &session,
            "The CSV export fails after 20 rows.",
            blank(),
        )
        .await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
        assert!(
            reply
                .header(header::CONTENT_TYPE)
                .unwrap_or_default()
                .starts_with("text/event-stream"),
            "the answer is an event stream"
        );
        assert_eq!(
            reply.header(header::CACHE_CONTROL).as_deref(),
            Some("no-store")
        );
        assert_eq!(
            reply
                .header(HeaderName::from_static("x-accel-buffering"))
                .as_deref(),
            Some("no")
        );

        let events = events(&reply);
        let names: Vec<&str> = events.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(
            names.first(),
            Some(&"draft"),
            "the tool's change comes first: {names:?}"
        );
        assert_eq!(names.last(), Some(&"done"), "{names:?}");
        let draft = data_of(&events, "draft")[0];
        assert_eq!(draft["changed"], json!(["kind", "title", "description"]));
        assert_eq!(draft["draft"]["title"], "Export fails");
        assert_eq!(draft["missing_required"], json!([]));
        assert_eq!(
            draft["missing_recommended"],
            json!([
                "steps_to_reproduce",
                "expected_behavior",
                "actual_behavior",
                "environment"
            ])
        );
        assert_eq!(streamed_text(&events), "Thanks. Which browser do you use?");
        let done = data_of(&events, "done")[0];
        assert_eq!(done["message"]["text"], "Thanks. Which browser do you use?");
        assert_eq!(done["turns_left"], 29);
        assert_eq!(
            done["messages_left"],
            40 - (index as i64 + 1),
            "the hourly places count the messages of this user"
        );

        let stored = read(&h, &ana, &session).await.json();
        assert_eq!(stored["user_messages"], 1);
        assert_eq!(stored["draft"]["title"], "Export fails");
        assert_eq!(
            stored["transcript"][0]["text"],
            "The CSV export fails after 20 rows."
        );
        assert_eq!(
            stored["transcript"][1]["text"],
            "Thanks. Which browser do you use?"
        );
        assert_eq!(
            stored["transcript"].as_array().map(Vec::len),
            Some(2),
            "no tool block is shown"
        );

        let sent = received_since(&h, before);
        assert_eq!(sent.len(), 2, "one call for the tool, one for the text");
        let second = &sent[1].body["messages"];
        assert_eq!(second[2]["role"], "user");
        assert_eq!(second[2]["content"][0]["type"], "tool_result");
        assert!(
            second[2]["content"][0].get("is_error").is_none(),
            "an applied call is no error"
        );
        assert!(sent.iter().all(|request| request.profile
            == match *provider {
                "meta" => taskel_standin::Profile::Meta,
                _ => taskel_standin::Profile::Anthropic,
            }));

        let usage_after = usage(&pool).await;
        assert_eq!(
            usage_after.0 - usage_before.0,
            20 + 12,
            "the input tokens of both turns are counted"
        );
        assert_eq!(
            usage_after.1 - usage_before.1,
            9 + 7,
            "the output tokens of both turns are counted"
        );
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn several_tool_calls_in_one_turn_are_applied_in_order(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let (_client, _ana_id, ana) = acme(&pool).await;
    for (provider, model) in PROVIDERS {
        configure(&h, provider, model, KEY).await;
        let session = open(&h, &ana, blank()).await;
        let before = h.standin.requests().len();
        h.standin.script([
            Scripted::Turn(Turn {
                blocks: vec![
                    Block::ToolUse {
                        id: "t1".to_owned(),
                        name: "update_ticket_draft".to_owned(),
                        input_json: json!({"title": "Export fails", "kind": "bug"}).to_string(),
                    },
                    Block::ToolUse {
                        id: "t2".to_owned(),
                        name: "update_ticket_draft".to_owned(),
                        input_json: json!({"description": "The CSV export fails."}).to_string(),
                    },
                ],
                stop_reason: "tool_use",
                input_tokens: 20,
                output_tokens: 9,
            }),
            Scripted::Turn(Turn::text("Noted.")),
        ]);

        let reply = say(&h, &ana, &session, "The CSV export fails.", blank()).await;
        let events = events(&reply);
        let changes = data_of(&events, "draft");
        assert_eq!(changes.len(), 2, "one change for each call");
        assert_eq!(changes[0]["changed"], json!(["kind", "title"]));
        assert_eq!(changes[1]["changed"], json!(["description"]));

        let sent = received_since(&h, before);
        let results = sent[1].body["messages"][2]["content"]
            .as_array()
            .expect("the results");
        assert_eq!(results.len(), 2);
        assert_eq!(results[0]["tool_use_id"], "t1");
        assert_eq!(results[1]["tool_use_id"], "t2");
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn a_bad_tool_input_is_a_tool_error_and_the_loop_goes_on(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let (_client, _id, ana) = acme(&pool).await;
    for (provider, model) in PROVIDERS {
        configure(&h, provider, model, KEY).await;
        let session = open(&h, &ana, blank()).await;
        let before = h.standin.requests().len();
        h.standin.script([
            Scripted::Turn(Turn {
                blocks: vec![Block::ToolUse {
                    id: "t1".to_owned(),
                    name: "update_ticket_draft".to_owned(),
                    input_json: "{not json".to_owned(),
                }],
                stop_reason: "tool_use",
                input_tokens: 20,
                output_tokens: 9,
            }),
            Scripted::Turn(Turn::text("Could you say the title again?")),
        ]);

        let reply = say(&h, &ana, &session, "Export", blank()).await;
        assert_eq!(reply.status, StatusCode::OK);
        let events = events(&reply);
        assert!(data_of(&events, "draft").is_empty(), "nothing changed");
        assert_eq!(data_of(&events, "done").len(), 1, "the exchange still ends");

        let sent = received_since(&h, before);
        let result = &sent[1].body["messages"][2]["content"][0];
        assert_eq!(
            result["is_error"], true,
            "the model is told the call failed"
        );
        assert_eq!(
            read(&h, &ana, &session).await.json()["draft"]["title"],
            Value::Null
        );
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn a_project_of_another_client_is_refused_and_the_other_fields_of_the_call_are_written(
    pool: PgPool,
) {
    let h = harness(&pool, &[]).await;
    let (client, _id, ana) = acme(&pool).await;
    work::project(&h.app, &h.admin, "ACM", Some(client)).await;
    let globex = seed::client(&pool, "Globex", "globex").await;
    work::project(&h.app, &h.admin, "GLX", Some(globex)).await;
    for (provider, model) in PROVIDERS {
        configure(&h, provider, model, KEY).await;
        let session = open(&h, &ana, blank()).await;
        let before = h.standin.requests().len();
        h.standin.script([
            Scripted::Turn(tool_turn(
                "t1",
                &json!({"project": "GLX", "title": "Export"}),
            )),
            Scripted::Turn(tool_turn(
                "t2",
                &json!({"project": "ACM", "title": "Export"}),
            )),
            Scripted::Turn(Turn::text("Done with the project.")),
        ]);

        let reply = say(&h, &ana, &session, "It is about the Acme project.", blank()).await;
        let events = events(&reply);
        let changes = data_of(&events, "draft");
        assert_eq!(
            changes.len(),
            2,
            "the first call writes the title, the second the project"
        );
        assert_eq!(changes[0]["changed"], json!(["title"]));
        assert_eq!(
            changes[0]["draft"]["project"],
            Value::Null,
            "the refused project is not written"
        );
        assert_eq!(changes[1]["changed"], json!(["project"]));
        assert_eq!(changes[1]["draft"]["project"], "ACM");

        let refused = result_of(&h, before, "t1");
        assert!(
            refused.get("is_error").is_none(),
            "a call that writes a field is no error"
        );
        assert_eq!(
            answer_of(&refused)["refused"]["project"],
            "Choose an active project of this client. Active projects: ACM."
        );
        assert_eq!(
            read(&h, &ana, &session).await.json()["draft"]["project"],
            "ACM"
        );
    }
}

/// A JSON `null`, the text `null` in any case and a blank choice leave their fields as they are; the valid fields are written.
#[sqlx::test(migrations = "./migrations")]
async fn the_text_null_leaves_its_field_and_the_valid_fields_are_written(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let (client, _id, ana) = acme(&pool).await;
    work::project(&h.app, &h.admin, "ACM", Some(client)).await;
    for (provider, model) in PROVIDERS {
        configure(&h, provider, model, KEY).await;
        let session = open(&h, &ana, blank()).await;
        let before = h.standin.requests().len();
        h.standin.script([
            Scripted::Turn(tool_turn(
                "t1",
                &json!({
                    "kind": "bug",
                    "priority": " NULL ",
                    "project": "",
                    "title": "Export fails",
                    "description": "The CSV export fails after 20 rows.",
                    "steps_to_reproduce": "null",
                    "expected_behavior": "  ",
                    "actual_behavior": "Null",
                    "environment": "null",
                }),
            )),
            Scripted::Turn(Turn::text("Thanks. Which browser do you use?")),
        ]);

        let reply = say(
            &h,
            &ana,
            &session,
            "The CSV export fails after 20 rows.",
            blank(),
        )
        .await;
        let events = events(&reply);
        let changes = data_of(&events, "draft");
        assert_eq!(changes.len(), 1, "the call wrote three fields");
        assert_eq!(
            changes[0]["changed"],
            json!(["kind", "title", "description"])
        );
        assert_eq!(changes[0]["draft"]["kind"], "bug");
        assert_eq!(changes[0]["draft"]["title"], "Export fails");

        let block = result_of(&h, before, "t1");
        assert!(
            block.get("is_error").is_none(),
            "a call that writes a field is no error"
        );
        let answer = answer_of(&block);
        assert_eq!(answer["changed"], json!(["kind", "title", "description"]));
        assert_eq!(answer["refused"], json!({}), "nothing is refused");

        let stored = read(&h, &ana, &session).await.json()["draft"].clone();
        assert_eq!(stored["kind"], "bug");
        assert_eq!(stored["title"], "Export fails");
        for name in [
            "priority",
            "project",
            "steps_to_reproduce",
            "expected_behavior",
            "actual_behavior",
            "environment",
        ] {
            assert_eq!(stored[name], Value::Null, "{name} is left as it was");
        }
    }
}

/// JSON `null` and the text `null` leave the value a field already has (milestone M6, "Live check, 2026-11-15"): the session opens with
/// a draft that holds values, and a call whose `null` texts name those fields keeps them, while its other field is written.
#[sqlx::test(migrations = "./migrations")]
async fn a_null_or_the_text_null_keeps_the_value_a_field_already_has(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let (client, _id, ana) = acme(&pool).await;
    work::project(&h.app, &h.admin, "ACM", Some(client)).await;
    let start = json!({
        "kind": "bug",
        "priority": "high",
        "project": "ACM",
        "title": "Export fails",
        "description": null,
        "steps_to_reproduce": null,
        "expected_behavior": null,
        "actual_behavior": null,
        "environment": "Chrome 130",
    });
    for (provider, model) in PROVIDERS {
        configure(&h, provider, model, KEY).await;
        let session = open(&h, &ana, start.clone()).await;
        let before = h.standin.requests().len();
        h.standin.script([
            Scripted::Turn(tool_turn(
                "t1",
                &json!({
                    "kind": null,
                    "priority": "null",
                    "project": " Null ",
                    "title": "NULL",
                    "description": "The CSV export fails after 20 rows.",
                    "steps_to_reproduce": null,
                    "expected_behavior": null,
                    "actual_behavior": null,
                    "environment": "null",
                }),
            )),
            Scripted::Turn(Turn::text("Which browser do you use?")),
        ]);

        let reply = say(
            &h,
            &ana,
            &session,
            "The CSV export fails after 20 rows.",
            start.clone(),
        )
        .await;
        let events = events(&reply);
        let changes = data_of(&events, "draft");
        assert_eq!(changes.len(), 1, "only the description was written");
        assert_eq!(changes[0]["changed"], json!(["description"]));
        assert_eq!(changes[0]["draft"]["kind"], "bug");
        assert_eq!(changes[0]["draft"]["priority"], "high");
        assert_eq!(changes[0]["draft"]["project"], "ACM");
        assert_eq!(changes[0]["draft"]["title"], "Export fails");
        assert_eq!(changes[0]["draft"]["environment"], "Chrome 130");

        let block = result_of(&h, before, "t1");
        assert!(
            block.get("is_error").is_none(),
            "a call that writes a field is no error"
        );
        let answer = answer_of(&block);
        assert_eq!(answer["changed"], json!(["description"]));
        assert_eq!(answer["refused"], json!({}), "the nulls refuse nothing");

        let stored = read(&h, &ana, &session).await.json()["draft"].clone();
        assert_eq!(stored["kind"], "bug");
        assert_eq!(stored["priority"], "high");
        assert_eq!(stored["project"], "ACM");
        assert_eq!(stored["title"], "Export fails");
        assert_eq!(stored["environment"], "Chrome 130");
        assert_eq!(stored["description"], "The CSV export fails after 20 rows.");
    }
}

/// A call with one refused field per kind of refusal writes the others, names each refused one with its reason, lists the client's
/// active projects for a refused project, and sends a change only for the fields that were written; a refused field keeps its value.
#[sqlx::test(migrations = "./migrations")]
async fn a_refused_field_is_named_with_its_reason_and_the_other_fields_are_written(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let (client, _id, ana) = acme(&pool).await;
    for key in ["ACM", "WEB", "OLD"] {
        work::project(&h.app, &h.admin, key, Some(client)).await;
    }
    sqlx::query("UPDATE projects SET is_archived = true WHERE key = 'OLD'")
        .execute(&pool)
        .await
        .expect("the project is archived");
    let globex = seed::client(&pool, "Globex", "globex").await;
    work::project(&h.app, &h.admin, "GLX", Some(globex)).await;
    for (provider, model) in PROVIDERS {
        configure(&h, provider, model, KEY).await;
        let session = open(&h, &ana, blank()).await;
        let before = h.standin.requests().len();
        h.standin.script([
            Scripted::Turn(Turn {
                blocks: vec![
                    tool_use(
                        "t1",
                        &json!({
                            "kind": "bug",
                            "priority": "urgent",
                            "project": "GLX",
                            "title": 5,
                            "description": "The export fails.",
                            "colour": "blue",
                        }),
                    ),
                    tool_use("t2", &json!({"project": "acm"})),
                    tool_use("t3", &json!({"project": "GLX", "title": "Export fails"})),
                ],
                stop_reason: "tool_use",
                input_tokens: 20,
                output_tokens: 9,
            }),
            Scripted::Turn(Turn::text("Which browser do you use?")),
        ]);

        let reply = say(&h, &ana, &session, "The export fails.", blank()).await;
        let events = events(&reply);
        let changes = data_of(&events, "draft");
        assert_eq!(
            changes.len(),
            3,
            "each call that writes a field sends its change"
        );
        assert_eq!(
            changes[0]["changed"],
            json!(["kind", "priority", "description"]),
            "the refused project and title are not changed"
        );
        assert_eq!(changes[0]["draft"]["description"], "The export fails.");
        assert_eq!(changes[0]["draft"]["project"], Value::Null);
        assert_eq!(changes[0]["draft"]["title"], Value::Null);
        assert_eq!(changes[1]["changed"], json!(["project"]));
        assert_eq!(changes[1]["draft"]["project"], "ACM");
        assert_eq!(changes[2]["changed"], json!(["title"]));
        assert_eq!(
            changes[2]["draft"]["project"], "ACM",
            "a refused project keeps the value it had"
        );
        assert_eq!(changes[2]["draft"]["title"], "Export fails");

        let first = answer_of(&result_of(&h, before, "t1"));
        assert_eq!(first["changed"], json!(["kind", "priority", "description"]));
        assert_eq!(
            first["refused"]["title"],
            "Send a text, or JSON null to leave the field as it is."
        );
        assert_eq!(
            first["refused"]["colour"],
            "Not a field of the draft: the tool takes only the fields of its schema."
        );
        assert_eq!(
            first["refused"]["project"],
            "Choose an active project of this client. Active projects: ACM, WEB."
        );
        let third = result_of(&h, before, "t3");
        assert!(
            third.get("is_error").is_none(),
            "a call that writes a field is no error"
        );
        assert_eq!(
            answer_of(&third)["refused"]["project"],
            "Choose an active project of this client. Active projects: ACM, WEB."
        );

        let stored = read(&h, &ana, &session).await.json()["draft"].clone();
        assert_eq!(stored["kind"], "bug");
        assert_eq!(stored["priority"], "urgent");
        assert_eq!(stored["description"], "The export fails.");
        assert_eq!(stored["project"], "ACM");
        assert_eq!(stored["title"], "Export fails");
    }
}

/// A call whose every field is refused is a tool error that names each field, and nothing changes: no change is sent, and the draft
/// keeps what it had.
#[sqlx::test(migrations = "./migrations")]
async fn a_call_whose_every_field_is_refused_is_a_tool_error_and_changes_nothing(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let (client, _id, ana) = acme(&pool).await;
    work::project(&h.app, &h.admin, "ACM", Some(client)).await;
    work::project(&h.app, &h.admin, "WEB", Some(client)).await;
    let globex = seed::client(&pool, "Globex", "globex").await;
    work::project(&h.app, &h.admin, "GLX", Some(globex)).await;
    for (provider, model) in PROVIDERS {
        configure(&h, provider, model, KEY).await;
        let session = open(&h, &ana, blank()).await;
        let before = h.standin.requests().len();
        h.standin.script([
            Scripted::Turn(tool_turn(
                "t1",
                &json!({"project": "GLX", "kind": "urgent", "title": 7}),
            )),
            Scripted::Turn(Turn::text("Which project is it?")),
        ]);

        let events = events(&say(&h, &ana, &session, "Export fails.", blank()).await);
        assert!(
            data_of(&events, "draft").is_empty(),
            "nothing was written, so no change is sent"
        );
        assert_eq!(data_of(&events, "done").len(), 1, "the exchange still ends");

        let block = result_of(&h, before, "t1");
        assert_eq!(block["is_error"], true, "the model is told the call failed");
        let content = block["content"].as_str().unwrap_or_default();
        assert!(content.starts_with("Nothing changed. "), "{content}");
        for part in [
            "kind: Use bug, improvement or question, or JSON null to leave it as it is.",
            "project: Choose an active project of this client. Active projects: ACM, WEB.",
            "title: Send a text, or JSON null to leave the field as it is.",
        ] {
            assert!(content.contains(part), "{content}");
        }

        let stored = read(&h, &ana, &session).await.json()["draft"].clone();
        assert_eq!(stored["kind"], Value::Null);
        assert_eq!(stored["project"], Value::Null);
        assert_eq!(stored["title"], Value::Null);
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn a_refusal_and_the_length_limit_run_no_tool_and_store_nothing_but_count_their_tokens(
    pool: PgPool,
) {
    let h = harness(&pool, &[]).await;
    let (_client, _id, ana) = acme(&pool).await;
    for (provider, model) in PROVIDERS {
        configure(&h, provider, model, KEY).await;
        let session = open(&h, &ana, blank()).await;
        let usage_before = usage(&pool).await;
        h.standin.script([
            Scripted::Turn(Turn {
                blocks: vec![
                    Block::ToolUse {
                        id: "t1".to_owned(),
                        name: "update_ticket_draft".to_owned(),
                        input_json: json!({"title": "Should not be written"}).to_string(),
                    },
                    Block::Text("I cannot help with that.".to_owned()),
                ],
                stop_reason: "refusal",
                input_tokens: 30,
                output_tokens: 5,
            }),
            Scripted::Turn(Turn {
                blocks: vec![Block::Text("A very long answer".to_owned())],
                stop_reason: "max_tokens",
                input_tokens: 10,
                output_tokens: 4,
            }),
        ]);

        let refused = events(&say(&h, &ana, &session, "Tell me something.", blank()).await);
        let error = data_of(&refused, "error")[0];
        assert_eq!(error["code"], "refusal");
        assert_eq!(error["retryable"], false);
        assert!(
            data_of(&refused, "draft").is_empty(),
            "the refused turn ran no tool"
        );

        let cut = events(&say(&h, &ana, &session, "Tell me something else.", blank()).await);
        assert_eq!(data_of(&cut, "error")[0]["code"], "max_tokens");

        let stored = read(&h, &ana, &session).await.json();
        assert_eq!(stored["user_messages"], 0, "nothing was stored");
        assert_eq!(stored["transcript"], json!([]));
        assert_eq!(stored["draft"]["title"], Value::Null);

        let usage_after = usage(&pool).await;
        assert_eq!(
            usage_after.0 - usage_before.0,
            30 + 10,
            "a failed exchange still counts its tokens"
        );
        assert_eq!(usage_after.1 - usage_before.1, 5 + 4);
    }
}

/// A tool call that comes with `end_turn` would be stored without its result, so the exchange refuses it as a protocol error: the
/// call does not run, and nothing is stored.
#[sqlx::test(migrations = "./migrations")]
async fn a_tool_call_that_ends_the_answer_is_a_protocol_error_and_stores_nothing(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let (_client, _id, ana) = acme(&pool).await;
    for (provider, model) in PROVIDERS {
        configure(&h, provider, model, KEY).await;
        let session = open(&h, &ana, blank()).await;
        h.standin.script([Scripted::Turn(Turn {
            blocks: vec![Block::ToolUse {
                id: "t1".to_owned(),
                name: "update_ticket_draft".to_owned(),
                input_json: json!({ "title": "Never written" }).to_string(),
            }],
            stop_reason: "end_turn",
            input_tokens: 11,
            output_tokens: 3,
        })]);

        let reply = events(&say(&h, &ana, &session, "Export fails.", blank()).await);

        assert_eq!(data_of(&reply, "error")[0]["code"], "protocol");
        assert!(data_of(&reply, "draft").is_empty(), "the call did not run");
        let stored = read(&h, &ana, &session).await.json();
        assert_eq!(stored["user_messages"], 0, "nothing was stored");
        assert_eq!(stored["transcript"], json!([]));
        assert_eq!(stored["draft"]["title"], Value::Null);
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn a_529_before_the_answer_is_retried_and_one_that_stays_is_reported_as_busy(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let (_client, _id, ana) = acme(&pool).await;
    for (provider, model) in PROVIDERS {
        configure(&h, provider, model, KEY).await;
        let session = open(&h, &ana, blank()).await;
        let overloaded = |message: &str| Scripted::Status {
            status: 529,
            message: message.to_owned(),
            retry_after: None,
        };
        h.standin.script([
            overloaded("Overloaded"),
            overloaded("Overloaded"),
            Scripted::Turn(Turn::text("Hello.")),
        ]);
        let answered = events(&say(&h, &ana, &session, "Hi", blank()).await);
        assert_eq!(streamed_text(&answered), "Hello.", "the third call answers");
        assert_eq!(data_of(&answered, "done").len(), 1);

        let before = h.standin.requests().len();
        h.standin
            .script([overloaded("a"), overloaded("b"), overloaded("c")]);
        let failed = events(&say(&h, &ana, &session, "Again", blank()).await);
        let error = data_of(&failed, "error")[0];
        assert_eq!(error["code"], "busy");
        assert_eq!(error["retryable"], true);
        assert_eq!(received_since(&h, before).len(), 3, "three calls at most");
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn a_rejected_key_is_not_available_is_not_retried_and_stores_nothing(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let (_client, _id, ana) = acme(&pool).await;
    for (provider, model) in PROVIDERS {
        configure(&h, provider, model, "sk-invalid-stand-in-key-1234").await;
        let session = open(&h, &ana, blank()).await;
        let before = h.standin.requests().len();
        let answered = events(&say(&h, &ana, &session, "Hi", blank()).await);
        let error = data_of(&answered, "error")[0];
        assert_eq!(error["code"], "not_available");
        assert_eq!(error["retryable"], false);
        assert_eq!(
            received_since(&h, before).len(),
            1,
            "a rejected key is not sent again"
        );
        assert_eq!(read(&h, &ana, &session).await.json()["user_messages"], 0);
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn a_stream_cut_in_the_middle_is_an_error_and_nothing_is_stored(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let (_client, _id, ana) = acme(&pool).await;
    for (provider, model) in PROVIDERS {
        configure(&h, provider, model, KEY).await;
        let session = open(&h, &ana, blank()).await;
        h.standin.script([Scripted::Cut {
            turn: Turn::text("A partial answer that the stand-in cuts"),
            after: 6,
        }]);
        let answered = events(&say(&h, &ana, &session, "Hi", blank()).await);
        assert!(
            data_of(&answered, "done").is_empty(),
            "the answer never completes"
        );
        let error = data_of(&answered, "error")[0];
        assert_eq!(error["code"], "interrupted");
        assert_eq!(error["retryable"], true);
        let stored = read(&h, &ana, &session).await.json();
        assert_eq!(stored["user_messages"], 0);
        assert_eq!(stored["transcript"], json!([]));
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn the_next_request_carries_the_stored_blocks_and_the_same_system_and_tools(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let (_client, _id, ana) = acme(&pool).await;
    for (provider, model) in PROVIDERS {
        configure(&h, provider, model, KEY).await;
        let session = open(&h, &ana, blank()).await;
        let before = h.standin.requests().len();
        h.standin.script([
            Scripted::Turn(Turn {
                blocks: vec![
                    Block::Thinking {
                        text: "reasoning of the first turn".to_owned(),
                        signature: "sig-1".to_owned(),
                    },
                    Block::Text("Which browser?".to_owned()),
                ],
                stop_reason: "end_turn",
                input_tokens: 12,
                output_tokens: 7,
            }),
            Scripted::Turn(Turn::text("Thanks.")),
        ]);
        say(&h, &ana, &session, "It fails.", blank()).await;
        say(&h, &ana, &session, "In Firefox.", blank()).await;

        let sent = received_since(&h, before);
        assert_eq!(sent.len(), 2);
        let answer = &sent[1].body["messages"][1];
        assert_eq!(answer["role"], "assistant");
        let blocks = answer["content"].as_array().expect("the blocks");
        assert_eq!(blocks[0]["type"], "thinking", "reasoning is sent back");
        assert_eq!(blocks[0]["thinking"], "reasoning of the first turn");
        assert_eq!(
            blocks[0]["signature"], "sig-1",
            "the signature is sent back"
        );
        assert_eq!(
            blocks[1],
            json!({ "type": "text", "text": "Which browser?" })
        );
        assert_eq!(
            sent[0].body["system"], sent[1].body["system"],
            "the same system prompt"
        );
        assert_eq!(
            sent[0].body["tools"], sent[1].body["tools"],
            "the same tools"
        );
        assert_eq!(
            sent[1].body["messages"][2]["content"][1]["text"],
            "In Firefox."
        );
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn the_context_comes_first_and_the_draft_goes_with_the_newest_message_only(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let (client, _id, ana) = acme(&pool).await;
    work::project(&h.app, &h.admin, "ACM", Some(client)).await;
    for (provider, model) in PROVIDERS {
        configure(&h, provider, model, KEY).await;
        let session = open(&h, &ana, blank()).await;
        let before = h.standin.requests().len();
        h.standin.script([
            Scripted::Turn(Turn::text("Tell me more.")),
            Scripted::Turn(Turn::text("Got it.")),
        ]);

        say(&h, &ana, &session, "Export fails.", blank()).await;
        let requests = h.standin.requests();
        let first = &requests[before].body["messages"][0];
        let context = first_text(first);
        assert!(context.contains("Interface language: en."), "{context}");
        assert!(context.contains("Today: "), "{context}");
        assert!(
            context.contains("ACM: Project ACM"),
            "the client's own project: {context}"
        );
        assert!(
            !context.contains("draft"),
            "the stored context names no draft: {context}"
        );
        // The draft goes into the newest message of the request, before the user's text, and is never stored (milestone M6, security
        // review).
        let newest = first["content"][1]["text"].as_str().unwrap_or_default();
        assert!(
            newest.contains("\"title\":null"),
            "the draft as the form holds it: {newest}"
        );
        assert_eq!(
            first["content"][2]["text"], "Export fails.",
            "the user's text comes last"
        );

        let mut edited = blank();
        edited["title"] = json!("Export");
        say(&h, &ana, &session, "Also the title.", edited).await;
        let requests = h.standin.requests();
        let turns = &requests[before + 1].body["messages"];
        let stored_first = turns[0].to_string();
        assert!(
            !stored_first.contains("ticket draft"),
            "the history keeps no copy of a draft: {stored_first}"
        );
        let second = &turns[2];
        assert!(
            second["content"][0]["text"]
                .as_str()
                .unwrap_or_default()
                .contains("\"title\":\"Export\""),
            "the newest message carries the edited draft: {second}"
        );
        assert_eq!(second["content"][1]["text"], "Also the title.");

        let transcript = read(&h, &ana, &session).await.json()["transcript"].clone();
        let texts: Vec<&str> = transcript
            .as_array()
            .expect("the transcript")
            .iter()
            .filter_map(|item| item["text"].as_str())
            .collect();
        assert_eq!(
            texts,
            [
                "Export fails.",
                "Tell me more.",
                "Also the title.",
                "Got it."
            ],
            "no context in the transcript"
        );
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn what_the_provider_receives_is_only_what_the_rule_lists(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let (client, ana_id, ana) = acme(&pool).await;
    work::project(&h.app, &h.admin, "ACM", Some(client)).await;
    let globex = seed::client(&pool, "Globex", "globex").await;
    tickets::set_ai_consent(&pool, globex, true).await;
    work::project(&h.app, &h.admin, "GLX", Some(globex)).await;
    for (provider, model) in PROVIDERS {
        configure(&h, provider, model, KEY).await;
        let session = open(&h, &ana, blank()).await;
        let before = h.standin.requests().len();
        h.standin.script([Scripted::Turn(Turn::text("Noted."))]);

        let mut draft = blank();
        draft["title"] = json!("Export fails");
        say(&h, &ana, &session, "The CSV export fails.", draft).await;

        let sent = received_since(&h, before);
        assert_eq!(sent.len(), 1);
        let body = sent[0].body.to_string();
        let (ana_text, client_text) = (ana_id.to_string(), client.to_string());
        for private in [
            "ana@acme.example.test",
            "Client Fixture",
            "Acme",
            "Globex",
            "GLX",
            ana_text.as_str(),
            client_text.as_str(),
        ] {
            assert!(!body.contains(private), "the request holds no {private}");
        }
        for allowed in [
            "ACM",
            "Project ACM",
            "Interface language: en.",
            "Today: ",
            "Export fails",
        ] {
            assert!(body.contains(allowed), "the request holds {allowed}");
        }
        // The first message is text only: no file, image or document block reaches the provider.
        for message in sent[0].body["messages"].as_array().expect("the messages") {
            for block in message["content"].as_array().expect("the blocks") {
                assert_eq!(
                    block["type"], "text",
                    "only text reaches the provider: {block}"
                );
            }
        }
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn the_hourly_limit_refuses_a_message_with_rate_limited(pool: PgPool) {
    let h = harness(&pool, &[("TASKEL_ASSISTANT_MESSAGES_PER_HOUR", "2")]).await;
    let (_client, _id, ana) = acme(&pool).await;
    configure(&h, "meta", "muse-spark-1.3", KEY).await;
    let session = open(&h, &ana, blank()).await;
    h.standin.script([
        Scripted::Turn(Turn::text("One.")),
        Scripted::Turn(Turn::text("Two.")),
    ]);
    assert_eq!(
        say(&h, &ana, &session, "First", blank()).await.status,
        StatusCode::OK
    );
    assert_eq!(
        say(&h, &ana, &session, "Second", blank()).await.status,
        StatusCode::OK
    );
    let refused = say(&h, &ana, &session, "Third", blank()).await;
    assert_eq!(
        refused.status,
        StatusCode::TOO_MANY_REQUESTS,
        "{}",
        refused.text()
    );
    assert_eq!(refused.json()["error"]["code"], "rate_limited");
    assert!(
        refused.header(header::RETRY_AFTER).is_some(),
        "the answer says when to try again"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_turn_limit_ends_the_session_with_a_conflict(pool: PgPool) {
    let h = harness(&pool, &[("TASKEL_ASSISTANT_MAX_TURNS", "1")]).await;
    let (_client, _id, ana) = acme(&pool).await;
    configure(&h, "meta", "muse-spark-1.3", KEY).await;
    let session = open(&h, &ana, blank()).await;
    h.standin.script([Scripted::Turn(Turn::text("One."))]);
    assert_eq!(
        say(&h, &ana, &session, "First", blank()).await.status,
        StatusCode::OK
    );
    let refused = say(&h, &ana, &session, "Second", blank()).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text());
    assert_eq!(refused.json()["error"]["code"], "conflict");
}

/// The status of the assistant as `token` reads it (`GET /assistant/status`).
async fn status(h: &Harness, token: &str) -> Value {
    common::send(
        h.app.clone(),
        common::bare("GET", "/api/v1/assistant/status", Some(token)),
    )
    .await
    .json()
}

/// A message that read its session before another message stored its turn does not pass the limit of turns once it holds the run
/// slot (milestone M5-0S, item 1). The test holds the table of the day's usage, so the second message stops inside its checks, after
/// it has read the session with 29 of 30 turns. Meanwhile the first message's turn is stored (30 of 30) and the lock is released.
#[sqlx::test(migrations = "./migrations")]
async fn a_message_that_read_the_count_before_another_stored_its_turn_is_refused(pool: PgPool) {
    let h = harness(&pool, &[("TASKEL_ASSISTANT_MAX_TURNS", "30")]).await;
    let (_client, _id, ana) = acme(&pool).await;
    configure(&h, "meta", "muse-spark-1.3", KEY).await;
    let session = open(&h, &ana, blank()).await;
    let session_id: Uuid = session.parse().expect("a UUID");
    sqlx::query("UPDATE assistant_sessions SET user_messages = 29 WHERE id = $1")
        .bind(session_id)
        .execute(&pool)
        .await
        .expect("29 turns");

    // The day's usage is locked: the second message blocks in its checks, after it has read the session.
    let mut holder = pool.begin().await.expect("a transaction");
    sqlx::query("LOCK TABLE assistant_usage IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *holder)
        .await
        .expect("the usage is locked");
    let request = tokio::spawn(common::send(
        h.app.clone(),
        common::json(
            "POST",
            &format!("/api/v1/assistant/sessions/{session}/messages"),
            Some(ana.as_str()),
            &json!({ "text": "Second message", "draft": blank() }),
        ),
    ));
    common::wait_for_a_waiting_statement(&pool).await;
    assert!(!request.is_finished(), "the message waits for the usage");

    // The first message's turn is stored while the second one waits (30 of 30 turns), and then the lock is released.
    sqlx::query("UPDATE assistant_sessions SET user_messages = 30 WHERE id = $1")
        .bind(session_id)
        .execute(&pool)
        .await
        .expect("the stored turn");
    holder.rollback().await.expect("the lock is released");

    let reply = request.await.expect("the request ran");
    assert_eq!(reply.status, StatusCode::CONFLICT, "{}", reply.text());
    assert_eq!(reply.json()["error"]["code"], "conflict");
    assert!(
        h.standin.requests().is_empty(),
        "no call goes out for the refused message"
    );
}

/// The daily share of one user is a setting, and a share that is spent is a reason of the status of its own. The reservations of the
/// running calls count as spent (milestone M5-0S, item 6). The panel shows the two shares among the limits.
#[sqlx::test(migrations = "./migrations")]
async fn a_spent_user_share_is_a_status_reason_and_the_shares_are_settings(pool: PgPool) {
    let h = harness(&pool, &[("TASKEL_ASSISTANT_USER_DAILY_TOKENS", "1000")]).await;
    let (_client, user, ana) = acme(&pool).await;
    configure(&h, "meta", "muse-spark-1.3", KEY).await;
    let before = status(&h, &ana).await;
    assert_eq!(before["available"], true, "{before}");

    // Running calls hold 1 000 tokens of this user's share today: the share is spent, the server's day is not.
    sqlx::query(
        "INSERT INTO assistant_user_usage (user_id, day, input_tokens, output_tokens, reserved_tokens) \
         VALUES ($1, (now() AT TIME ZONE 'UTC')::date, 0, 0, 1000)",
    )
    .bind(user)
    .execute(&pool)
    .await
    .expect("the share is held");
    let spent = status(&h, &ana).await;
    assert_eq!(spent["available"], false, "{spent}");
    assert_eq!(spent["reason"], "user_budget_spent", "{spent}");

    let panel = common::send(
        h.app.clone(),
        common::bare("GET", "/api/v1/admin/assistant", Some(h.admin.as_str())),
    )
    .await
    .json();
    assert_eq!(panel["limits"]["user_daily_tokens"], 1000, "{panel}");
    assert_eq!(panel["limits"]["session_tokens"], 400_000, "{panel}");
}

/// The cap of one conversation is a setting: a conversation whose tokens and the reservation of the next call pass it is closed
/// before any call goes out (milestone M5-0S, item 6).
#[sqlx::test(migrations = "./migrations")]
async fn the_conversation_cap_is_a_setting_and_closes_the_conversation_past_it(pool: PgPool) {
    let h = harness(&pool, &[("TASKEL_ASSISTANT_SESSION_TOKENS", "1000")]).await;
    let (_client, _id, ana) = acme(&pool).await;
    configure(&h, "meta", "muse-spark-1.3", KEY).await;
    let session = open(&h, &ana, blank()).await;
    sqlx::query("UPDATE assistant_sessions SET input_tokens = 1000 WHERE id = $1")
        .bind(Uuid::parse_str(&session).expect("a UUID"))
        .execute(&pool)
        .await
        .expect("the conversation spent its cap");

    let answered = events(&say(&h, &ana, &session, "One more", blank()).await);
    assert_eq!(
        data_of(&answered, "error")[0]["code"],
        "closed",
        "{answered:?}"
    );
    assert!(
        h.standin.requests().is_empty(),
        "no call goes out for a conversation past its cap"
    );
}

/// The reservations of the running calls count as spent when the status says whether the assistant is available (milestone M5-0S,
/// item 6): the day's budget is spent by them, although no token has been counted yet.
#[sqlx::test(migrations = "./migrations")]
async fn the_status_counts_the_reserved_tokens_of_the_day(pool: PgPool) {
    let h = harness(&pool, &[("TASKEL_ASSISTANT_DAILY_TOKEN_BUDGET", "1000")]).await;
    let (_client, _id, ana) = acme(&pool).await;
    configure(&h, "meta", "muse-spark-1.3", KEY).await;
    sqlx::query(
        "INSERT INTO assistant_usage (day, input_tokens, output_tokens, reserved_tokens) \
         VALUES ((now() AT TIME ZONE 'UTC')::date, 0, 0, 1000)",
    )
    .execute(&pool)
    .await
    .expect("the day's reservations");

    let answered = status(&h, &ana).await;
    assert_eq!(answered["available"], false, "{answered}");
    assert_eq!(answered["reason"], "budget_spent", "{answered}");
}

#[sqlx::test(migrations = "./migrations")]
async fn the_tool_limit_stops_an_exchange_and_stores_nothing(pool: PgPool) {
    let h = harness(&pool, &[("TASKEL_ASSISTANT_MAX_TOOL_ITERATIONS", "1")]).await;
    let (_client, _id, ana) = acme(&pool).await;
    configure(&h, "meta", "muse-spark-1.3", KEY).await;
    let session = open(&h, &ana, blank()).await;
    h.standin.script([
        Scripted::Turn(tool_turn("t1", &json!({"title": "One"}))),
        Scripted::Turn(tool_turn("t2", &json!({"title": "Two"}))),
    ]);
    let answered = events(&say(&h, &ana, &session, "Tool twice", blank()).await);
    assert_eq!(data_of(&answered, "error")[0]["code"], "tool_limit");
    let stored = read(&h, &ana, &session).await.json();
    assert_eq!(stored["user_messages"], 0);
    assert_eq!(
        stored["draft"]["title"],
        Value::Null,
        "the draft is not stored either"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_daily_budget_refuses_a_turn_it_cannot_cover_and_counts_failed_exchanges(pool: PgPool) {
    // 45 000 tokens a day. A refused exchange stores nothing, but its tokens count: two of them spend 30 000, so the assistant still
    // answers. A call reserves four requests of `max_tokens` (1 000 here, milestone M6 security review: a retry counts) and the size of
    // its body before it starts, and a third turn cannot be covered by the 15 000 that are left, so it is refused and no call goes out.
    let h = harness(
        &pool,
        &[
            ("TASKEL_ASSISTANT_DAILY_TOKEN_BUDGET", "45000"),
            ("TASKEL_ASSISTANT_MAX_TOKENS", "1000"),
        ],
    )
    .await;
    let (_client, _id, ana) = acme(&pool).await;
    configure(&h, "meta", "muse-spark-1.3", KEY).await;
    let session = open(&h, &ana, blank()).await;
    let refusal = || {
        Scripted::Turn(Turn {
            blocks: vec![Block::Text("No.".to_owned())],
            stop_reason: "refusal",
            input_tokens: 0,
            output_tokens: 15_000,
        })
    };
    h.standin.script([refusal(), refusal()]);
    for text in ["First refused turn", "Second refused turn"] {
        let refused = events(&say(&h, &ana, &session, text, blank()).await);
        assert_eq!(data_of(&refused, "error")[0]["code"], "refusal");
    }
    assert_eq!(usage(&pool).await, (0, 30_000), "refused exchanges count");

    let status = common::send(
        h.app.clone(),
        common::bare("GET", "/api/v1/assistant/status", Some(ana.as_str())),
    )
    .await
    .json();
    assert_eq!(
        status["available"], true,
        "30 000 of 45 000 tokens are spent, the assistant still answers"
    );

    let before = h.standin.requests().len();
    let next = events(&say(&h, &ana, &session, "Third message", blank()).await);
    assert_eq!(data_of(&next, "error")[0]["code"], "not_available");
    assert_eq!(
        h.standin.requests().len(),
        before,
        "no call goes out for a turn the budget cannot cover"
    );
    assert_eq!(usage(&pool).await, (0, 30_000), "nothing more is spent");
}

#[sqlx::test(migrations = "./migrations")]
async fn a_session_unused_for_a_day_is_closed(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let (_client, _id, ana) = acme(&pool).await;
    configure(&h, "meta", "muse-spark-1.3", KEY).await;
    let session = open(&h, &ana, blank()).await;
    let id: Uuid = session.parse().expect("a uuid");
    sqlx::query("UPDATE assistant_sessions SET updated_at = $2 WHERE id = $1")
        .bind(id)
        .bind(Utc::now() - ChronoDuration::hours(25))
        .execute(&pool)
        .await
        .expect("the session is aged");
    assert_eq!(read(&h, &ana, &session).await.json()["status"], "closed");
    let refused = say(&h, &ana, &session, "Still there?", blank()).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text());
}

#[sqlx::test(migrations = "./migrations")]
async fn one_exchange_runs_at_a_time_per_session(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let (_client, _id, ana) = acme(&pool).await;
    configure(&h, "meta", "muse-spark-1.3", KEY).await;
    let session = open(&h, &ana, blank()).await;
    let id: Uuid = session.parse().expect("a uuid");
    let running = h
        .state
        .assistant_runs
        .try_start(id)
        .expect("the first exchange starts");
    let busy = say(&h, &ana, &session, "Second at once", blank()).await;
    assert_eq!(busy.status, StatusCode::CONFLICT, "{}", busy.text());
    drop(running);
    h.standin.script([Scripted::Turn(Turn::text("Now."))]);
    let answered = events(&say(&h, &ana, &session, "Second, later", blank()).await);
    assert_eq!(data_of(&answered, "done").len(), 1, "the slot came back");
}

#[sqlx::test(migrations = "./migrations")]
async fn a_message_is_checked_before_any_call_and_a_stranger_gets_no_answer(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let (_client, _id, ana) = acme(&pool).await;
    configure(&h, "meta", "muse-spark-1.3", KEY).await;
    let session = open(&h, &ana, blank()).await;

    let empty = say(&h, &ana, &session, "   ", blank()).await;
    assert_eq!(empty.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(empty.json()["error"]["fields"]["text"].is_string());

    let long = say(&h, &ana, &session, &"a".repeat(4_001), blank()).await;
    assert_eq!(long.status, StatusCode::UNPROCESSABLE_ENTITY);

    let mut bad = blank();
    bad["title"] = json!("bad\u{0}title");
    bad["project"] = json!("not a key");
    let refused = say(&h, &ana, &session, "Fine text", bad).await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(refused.json()["error"]["fields"]["title"].is_string());
    assert!(
        refused.json()["error"]["fields"]["project"].is_string(),
        "every refused field is named"
    );

    assert!(
        h.standin.requests().is_empty(),
        "no refused message reached the provider"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_ticket_made_from_a_session_is_its_source_and_a_session_makes_one_ticket(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let (client, _id, ana) = acme(&pool).await;
    let ben_id =
        seed::client_user(&pool, client, "ben@acme.example.test", UserRole::ClientUser).await;
    let ben = seed::session_for(&pool, ben_id).await;
    configure(&h, "meta", "muse-spark-1.3", KEY).await;
    let session = open(&h, &ana, blank()).await;
    h.standin
        .script([Scripted::Turn(Turn::text("Which browser?"))]);
    say(&h, &ana, &session, "It fails.", blank()).await;

    let stranger = common::send(
        h.app.clone(),
        common::json(
            "POST",
            "/api/v1/tickets",
            Some(ben.as_str()),
            &json!({ "kind": "bug", "title": "Export", "description": "It fails.", "assistant_session_id": session }),
        ),
    )
    .await;
    assert_eq!(
        stranger.status,
        StatusCode::NOT_FOUND,
        "{}",
        stranger.text()
    );

    let ticket = tickets::create(
        &h.app,
        &ana,
        json!({ "kind": "bug", "title": "Export fails", "description": "The CSV export fails.", "assistant_session_id": session }),
    )
    .await;
    let key = tickets::key(&ticket);
    let ticket_id = tickets::id_of(&pool, &key).await;
    let source: String = sqlx::query_scalar("SELECT source FROM tickets WHERE id = $1")
        .bind(ticket_id)
        .fetch_one(&pool)
        .await
        .expect("the ticket");
    assert_eq!(source, "assistant");

    let read_back = read(&h, &ana, &session).await.json();
    assert_eq!(read_back["status"], "submitted");
    assert_eq!(read_back["ticket_key"], key);

    let twice = common::send(
        h.app.clone(),
        common::json(
            "POST",
            "/api/v1/tickets",
            Some(ana.as_str()),
            &json!({ "kind": "bug", "title": "Again", "description": "Again.", "assistant_session_id": session }),
        ),
    )
    .await;
    assert_eq!(twice.status, StatusCode::CONFLICT, "{}", twice.text());

    let after = say(&h, &ana, &session, "One more", blank()).await;
    assert_eq!(
        after.status,
        StatusCode::CONFLICT,
        "a submitted session takes no message"
    );
}

/// The actor of a client user with a session, as the request extractor builds it.
fn client_actor(user: Uuid, client: Uuid) -> Actor {
    Actor {
        user_id: user,
        kind: UserKind::Client,
        role: UserRole::ClientAdmin,
        client_id: Some(client),
        via: Via::Web,
        client_label: None,
        locale: Locale::En,
        tz: chrono_tz::UTC,
        credential: Credential::Session(Uuid::now_v7()),
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn a_client_that_stops_reading_cannot_hold_an_exchange_past_its_limit(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let (client, user, ana) = acme(&pool).await;
    configure(&h, "meta", "muse-spark-1.3", KEY).await;
    let session = open(&h, &ana, blank()).await;
    let session_id: Uuid = session.parse().expect("a session id");
    // More pieces than the channel holds, and a reader that takes none of them: every send after the first one waits.
    h.standin.script([Scripted::Turn(Turn {
        blocks: (0..100)
            .map(|i| Block::Text(format!("Piece {i}.")))
            .collect(),
        stop_reason: "end_turn",
        input_tokens: 10,
        output_tokens: 5,
    })]);
    let message = SendAssistantMessage {
        text: "The export fails.".to_owned(),
        draft: AssistantDraft::default(),
    };
    let started = assistant_exchange::begin(
        &h.state,
        &client_actor(user, client),
        session_id,
        message,
        Utc::now(),
    )
    .await
    .expect("the exchange starts");
    let (sink, _reader_that_never_reads) = tokio::sync::mpsc::channel(1);
    let run = tokio::spawn(assistant_exchange::run_within(
        h.state.clone(),
        started,
        sink,
        Duration::from_millis(500),
        Duration::from_millis(500),
    ));
    tokio::time::timeout(Duration::from_secs(20), run)
        .await
        .expect("the exchange ends at its limit, not when the reader comes back")
        .expect("the exchange task finishes");

    let stored: i64 =
        sqlx::query_scalar("SELECT count(*) FROM assistant_messages WHERE session_id = $1")
            .bind(session_id)
            .fetch_one(&pool)
            .await
            .expect("the count");
    assert_eq!(stored, 0, "an abandoned exchange stores nothing");
    assert!(
        h.state.assistant_runs.try_start(session_id).is_some(),
        "the session takes its next message again"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_turn_the_budget_cannot_cover_is_refused_and_spends_nothing(pool: PgPool) {
    // 30 000 tokens a day. The first turn spends 15 000 of them. A call may use up to four requests of `max_tokens` (1 000 here) and
    // its body more, so the next turn cannot be covered by what is left, and no call may go out for it.
    let h = harness(
        &pool,
        &[
            ("TASKEL_ASSISTANT_DAILY_TOKEN_BUDGET", "30000"),
            ("TASKEL_ASSISTANT_MAX_TOKENS", "1000"),
        ],
    )
    .await;
    let (_client, _id, ana) = acme(&pool).await;
    configure(&h, "meta", "muse-spark-1.3", KEY).await;
    let session = open(&h, &ana, blank()).await;
    h.standin.script([Scripted::Turn(Turn {
        blocks: vec![Block::Text("No.".to_owned())],
        stop_reason: "refusal",
        input_tokens: 0,
        output_tokens: 15_000,
    })]);
    let refused = events(&say(&h, &ana, &session, "Refused turn", blank()).await);
    assert_eq!(data_of(&refused, "error")[0]["code"], "refusal");
    assert_eq!(usage(&pool).await, (0, 15_000));

    let before = h.standin.requests().len();
    let next = events(&say(&h, &ana, &session, "Next message", blank()).await);
    assert_eq!(data_of(&next, "error")[0]["code"], "not_available");
    assert_eq!(
        h.standin.requests().len(),
        before,
        "no call goes out for a turn the budget cannot cover"
    );
    assert_eq!(usage(&pool).await, (0, 15_000), "nothing is spent on it");
}

#[sqlx::test(migrations = "./migrations")]
async fn a_finished_exchange_gives_back_the_tokens_it_reserved_and_did_not_use(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let (_client, _id, ana) = acme(&pool).await;
    configure(&h, "meta", "muse-spark-1.3", KEY).await;
    let session = open(&h, &ana, blank()).await;
    h.standin.script([Scripted::Turn(Turn::text("Noted."))]);
    let answered = events(&say(&h, &ana, &session, "Hello", blank()).await);
    assert_eq!(answered.last().map(|(name, _)| name.as_str()), Some("done"));
    let reserved: i64 =
        sqlx::query_scalar("SELECT COALESCE(SUM(reserved_tokens), 0)::bigint FROM assistant_usage")
            .fetch_one(&pool)
            .await
            .expect("the reservations");
    assert_eq!(reserved, 0, "nothing stays reserved after the answer");
    assert_eq!(
        usage(&pool).await,
        (12, 7),
        "the counts are the tokens the turn used"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_server_refuses_one_exchange_more_than_it_runs_at_once(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let (_client, _id, ana) = acme(&pool).await;
    configure(&h, "meta", "muse-spark-1.3", KEY).await;
    let session = open(&h, &ana, blank()).await;
    let every_slot = h
        .state
        .assistant_slots
        .clone()
        .acquire_many_owned(MAX_RUNNING_EXCHANGES as u32)
        .await
        .expect("the slots are free");
    let refused = say(&h, &ana, &session, "The server is busy", blank()).await;
    assert_eq!(
        refused.status,
        StatusCode::TOO_MANY_REQUESTS,
        "{}",
        refused.text()
    );
    assert_eq!(refused.header(header::RETRY_AFTER).as_deref(), Some("1"));
    drop(every_slot);

    h.standin.script([Scripted::Turn(Turn::text("Noted."))]);
    let answered = events(&say(&h, &ana, &session, "Now", blank()).await);
    assert_eq!(answered.last().map(|(name, _)| name.as_str()), Some("done"));
}

#[sqlx::test(migrations = "./migrations")]
async fn a_turn_runs_at_most_eight_tool_calls_and_answers_the_rest_as_errors(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let (_client, _id, ana) = acme(&pool).await;
    configure(&h, "meta", "muse-spark-1.3", KEY).await;
    let session = open(&h, &ana, blank()).await;
    let blocks: Vec<Block> = (0..10)
        .map(|i| Block::ToolUse {
            id: format!("call-{i}"),
            name: "update_ticket_draft".to_owned(),
            input_json: json!({ "title": format!("T{i}") }).to_string(),
        })
        .collect();
    h.standin.script([Scripted::Turn(Turn {
        blocks,
        stop_reason: "tool_use",
        input_tokens: 20,
        output_tokens: 9,
    })]);
    let answered = events(&say(&h, &ana, &session, "Ten changes at once", blank()).await);
    assert_eq!(
        data_of(&answered, "draft").len(),
        8,
        "eight calls run, one draft event each"
    );
    assert_eq!(
        read(&h, &ana, &session).await.json()["draft"]["title"],
        "T7",
        "the ninth and the tenth calls do not run"
    );
    let results = h.standin.requests()[1].body["messages"][2]["content"].clone();
    assert_eq!(
        results.as_array().map(Vec::len),
        Some(10),
        "every call is answered"
    );
    assert_eq!(results[8]["is_error"], true);
    assert_eq!(results[9]["is_error"], true);
    assert!(results[7].get("is_error").is_none(), "the eighth call ran");
}

#[sqlx::test(migrations = "./migrations")]
async fn the_answer_to_a_tool_call_names_the_changes_and_does_not_repeat_the_draft(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let (_client, _id, ana) = acme(&pool).await;
    configure(&h, "meta", "muse-spark-1.3", KEY).await;
    let session = open(&h, &ana, blank()).await;
    h.standin
        .script([Scripted::Turn(tool_turn("t1", &json!({"title": "One"})))]);
    let answered = events(&say(&h, &ana, &session, "Title it", blank()).await);
    assert_eq!(answered.last().map(|(name, _)| name.as_str()), Some("done"));
    let results = h.standin.requests()[1].body["messages"][2]["content"].clone();
    let answer: Value =
        serde_json::from_str(results[0]["content"].as_str().expect("the answer is text"))
            .expect("the answer is JSON");
    assert_eq!(answer["changed"], json!(["title"]));
    assert!(answer["missing_required"].is_array());
    assert!(
        answer.get("draft").is_none(),
        "the draft is not repeated in every answer"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn switching_the_assistant_off_stops_the_conversations_that_are_open(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let (_client, _id, ana) = acme(&pool).await;
    configure(&h, "meta", "muse-spark-1.3", KEY).await;
    let session = open(&h, &ana, blank()).await;
    let off = common::send(
        h.app.clone(),
        common::json(
            "PUT",
            "/api/v1/admin/assistant",
            Some(h.admin.as_str()),
            &json!({
                "connection_id": null,
                "model": "muse-spark-1.3",
                "effort": "low",
                "allow_training": false,
            }),
        ),
    )
    .await;
    assert_eq!(off.status, StatusCode::OK, "{}", off.text());

    let before = h.standin.requests().len();
    let refused = say(&h, &ana, &session, "Still there?", blank()).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text());
    assert_eq!(
        h.standin.requests().len(),
        before,
        "no call goes out while the assistant is off"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_session_reports_the_provider_and_the_training_mark_it_opened_with(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let (_client, _id, ana) = acme(&pool).await;
    configure(&h, "meta", "muse-spark-1.3", KEY).await;
    let connection = connection_id(&pool).await;
    settings(&h, &connection, "muse-spark-1.3-contributor", true).await;
    let trained = open(&h, &ana, blank()).await;
    let opened = read(&h, &ana, &trained).await.json();
    assert_eq!(opened["provider"], "meta");
    assert_eq!(opened["trains_on_content"], true);

    // The administrator moves the assistant to a model that does not train. The open conversation keeps the model it started with.
    settings(&h, &connection, "muse-spark-1.3", false).await;
    let kept = read(&h, &ana, &trained).await.json();
    assert_eq!(kept["provider"], "meta");
    assert_eq!(
        kept["trains_on_content"], true,
        "the open conversation still trains"
    );
    let fresh = open(&h, &ana, blank()).await;
    assert_eq!(
        read(&h, &ana, &fresh).await.json()["trains_on_content"],
        false
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_request_above_its_size_bound_ends_the_exchange_as_too_long_and_stores_nothing(
    pool: PgPool,
) {
    let h = harness(&pool, &[]).await;
    let (_client, _user, ana) = acme(&pool).await;
    configure(&h, "meta", "muse-spark-1.3", KEY).await;
    let session = open(&h, &ana, blank()).await;
    let session_id: Uuid = session.parse().expect("a session id");
    // The stored history alone is above the bound of one request (512 KiB), so the next request could not carry it. A conversation
    // that size takes more messages than its limits allow, so the history is written directly.
    let content = json!([{ "type": "text", "text": "x".repeat(600 * 1024) }]).to_string();
    sqlx::query(
        "INSERT INTO assistant_messages (id, session_id, seq, role, content, token_usage, created_at) \
         VALUES ($1, $2, 1, 'user', $3::jsonb, NULL, $4)",
    )
    .bind(Uuid::now_v7())
    .bind(session_id)
    .bind(content)
    .bind(Utc::now())
    .execute(&pool)
    .await
    .expect("the history is written");

    let before = h.standin.requests().len();
    let reply = events(&say(&h, &ana, &session, "One more thing.", blank()).await);
    let error = data_of(&reply, "error");
    assert_eq!(error.len(), 1, "{reply:?}");
    assert_eq!(error[0]["code"], "too_long");
    assert_eq!(error[0]["retryable"], false, "a new conversation can go on");
    assert_eq!(
        h.standin.requests().len(),
        before,
        "no request goes out for a body above the bound"
    );
    let stored: i64 =
        sqlx::query_scalar("SELECT count(*) FROM assistant_messages WHERE session_id = $1")
            .bind(session_id)
            .fetch_one(&pool)
            .await
            .expect("the count");
    assert_eq!(stored, 1, "only the history that was there is stored");
    assert_eq!(usage(&pool).await, (0, 0), "no token is spent");
}

#[sqlx::test(migrations = "./migrations")]
async fn an_app_that_takes_no_done_event_stores_nothing(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let (client, user, ana) = acme(&pool).await;
    configure(&h, "meta", "muse-spark-1.3", KEY).await;
    let session = open(&h, &ana, blank()).await;
    let session_id: Uuid = session.parse().expect("a session id");
    // One short answer: its text takes the only place of the channel and the app never takes it, so the `done` event that
    // follows the stored answer has no place. The answer must not be stored for an app that takes no further event.
    h.standin.script([Scripted::Turn(Turn::text("Noted."))]);
    let message = SendAssistantMessage {
        text: "The export fails.".to_owned(),
        draft: AssistantDraft::default(),
    };
    let started = assistant_exchange::begin(
        &h.state,
        &client_actor(user, client),
        session_id,
        message,
        Utc::now(),
    )
    .await
    .expect("the exchange starts");
    let (sink, _reader_that_never_reads) = tokio::sync::mpsc::channel(1);
    tokio::time::timeout(
        Duration::from_secs(20),
        assistant_exchange::run_within(
            h.state.clone(),
            started,
            sink,
            Duration::from_millis(500),
            Duration::from_millis(500),
        ),
    )
    .await
    .expect("the exchange ends at its limit");

    let stored: i64 =
        sqlx::query_scalar("SELECT count(*) FROM assistant_messages WHERE session_id = $1")
            .bind(session_id)
            .fetch_one(&pool)
            .await
            .expect("the count");
    assert_eq!(
        stored, 0,
        "an answer whose done event has no place is not stored"
    );
    assert!(
        h.state.assistant_runs.try_start(session_id).is_some(),
        "the session takes its next message again"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_stored_address_the_operator_no_longer_lists_is_refused_before_any_call(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let (_client, _user, ana) = acme(&pool).await;
    configure(&h, "meta", "muse-spark-1.3", KEY).await;
    let session = open(&h, &ana, blank()).await;
    let session_id: Uuid = session.parse().expect("a session id");

    // The operator takes the stand-in's origin off the list and restarts the server. The connection keeps its address, which the
    // server now checks at every call.
    let mut state = AppState::new(pool.clone(), common::config_with(&[]));
    state.providers = Arc::new(ProviderClient::with_pauses([
        Duration::from_millis(1),
        Duration::from_millis(1),
    ]));
    let unlisted = build_app(state.clone());

    let status = common::send(
        unlisted.clone(),
        common::bare("GET", "/api/v1/assistant/status", Some(ana.as_str())),
    )
    .await;
    assert_eq!(status.json()["available"], false, "{}", status.text());
    assert_eq!(status.json()["reason"], "not_configured");

    let before = h.standin.requests().len();
    let refused = common::send(
        unlisted,
        common::json(
            "POST",
            &format!("/api/v1/assistant/sessions/{session_id}/messages"),
            Some(ana.as_str()),
            &json!({ "text": "Still there?", "draft": blank() }),
        ),
    )
    .await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text());
    assert_eq!(
        h.standin.requests().len(),
        before,
        "no request and no key goes to an address the operator no longer lists"
    );
    assert_eq!(usage(&pool).await, (0, 0), "nothing is spent on it");
}

#[sqlx::test(migrations = "./migrations")]
async fn a_reservation_a_stopped_server_left_behind_is_released_at_the_start(pool: PgPool) {
    // A server that stopped in the middle of a turn leaves the turn's reservation in the day's row. The next start gives it back, so
    // a process that no longer runs holds none of the budget (milestone M6, security review, finding 2).
    let today = Utc::now().date_naive();
    sqlx::query(
        "INSERT INTO assistant_usage (day, input_tokens, output_tokens, reserved_tokens, updated_at) VALUES ($1, 0, 0, 16000, $2)",
    )
    .bind(today)
    .bind(Utc::now())
    .execute(&pool)
    .await
    .expect("the leftover reservation is written");

    let released = assistant_exchange::release_reservations(&pool)
        .await
        .expect("the start releases the leftovers");
    assert_eq!(released, 1, "the one day with a reservation is released");
    let left: i64 =
        sqlx::query_scalar("SELECT reserved_tokens FROM assistant_usage WHERE day = $1")
            .bind(today)
            .fetch_one(&pool)
            .await
            .expect("the day's row");
    assert_eq!(left, 0, "nothing stays reserved after the start");
}

/// The tokens reserved in the day rows of the database.
async fn reserved_of(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT COALESCE(SUM(reserved_tokens), 0)::bigint FROM assistant_usage")
        .fetch_one(pool)
        .await
        .expect("the reserved tokens")
}

#[sqlx::test(migrations = "./migrations")]
async fn a_cut_answer_that_reached_the_provider_is_charged_its_worst_case(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let (_client, _user, ana) = acme(&pool).await;
    configure(&h, "meta", "muse-spark-1.3", KEY).await;
    let session = open(&h, &ana, blank()).await;
    // The cut comes before any output count: the provider may have charged the request all the same (milestone M6, security review).
    h.standin.script([Scripted::Cut {
        turn: Turn::text("A partial answer that the stand-in cuts"),
        after: 2,
    }]);
    let answered = events(&say(&h, &ana, &session, "Hi", blank()).await);
    assert_eq!(data_of(&answered, "error")[0]["code"], "interrupted");
    let (input, output) = usage(&pool).await;
    assert!(
        input + output >= 16_000,
        "a cut call keeps its worst case as spent, not only what it reported: {input} + {output}"
    );
    assert_eq!(reserved_of(&pool).await, 0, "nothing stays reserved");
}

#[sqlx::test(migrations = "./migrations")]
async fn a_call_dropped_before_it_settles_is_settled_by_its_guard(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let (client, user, ana) = acme(&pool).await;
    configure(&h, "meta", "muse-spark-1.3", KEY).await;
    let session = open(&h, &ana, blank()).await;
    let session_id: Uuid = session.parse().expect("a session id");
    h.standin.script([Scripted::Turn(Turn {
        blocks: (0..100)
            .map(|i| Block::Text(format!("Piece {i}.")))
            .collect(),
        stop_reason: "end_turn",
        input_tokens: 10,
        output_tokens: 5,
    })]);
    let message = SendAssistantMessage {
        text: "The export fails.".to_owned(),
        draft: AssistantDraft::default(),
    };
    let started = assistant_exchange::begin(
        &h.state,
        &client_actor(user, client),
        session_id,
        message,
        Utc::now(),
    )
    .await
    .expect("the exchange starts");
    // A reader that takes none of the pieces: the call waits in a send, and its task is dropped there.
    let (sink, _reader_that_never_reads) = tokio::sync::mpsc::channel(1);
    let run = tokio::spawn(assistant_exchange::run_within(
        h.state.clone(),
        started,
        sink,
        Duration::from_secs(120),
        Duration::from_secs(120),
    ));
    tokio::time::sleep(Duration::from_millis(500)).await;
    run.abort();
    let mut settled = false;
    for _ in 0..200 {
        if reserved_of(&pool).await == 0 {
            settled = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(
        settled,
        "the guard gave the reservation of the dropped call back"
    );
    let (input, output) = usage(&pool).await;
    assert!(
        input + output >= 16_000,
        "the dropped call keeps its worst case as spent: {input} + {output}"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_second_server_cannot_claim_a_database_that_a_server_serves(pool: PgPool) {
    let first = assistant_exchange::claim_database(&pool)
        .await
        .expect("the first server claims the database");
    assert!(
        matches!(
            assistant_exchange::claim_database(&pool).await,
            Err(assistant_exchange::ClaimError::Held)
        ),
        "a second claim is refused while the first server runs"
    );
    drop(first);
    let mut claimed = false;
    for _ in 0..200 {
        if assistant_exchange::claim_database(&pool).await.is_ok() {
            claimed = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(
        claimed,
        "the database is claimed again once the first server stopped"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_user_share_and_a_conversation_cap_refuse_a_turn_they_cannot_cover(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let (_client, user, ana) = acme(&pool).await;
    configure(&h, "meta", "muse-spark-1.3", KEY).await;
    let session = open(&h, &ana, blank()).await;
    let session_id: Uuid = session.parse().expect("a session id");
    // The user spent her share of the day: a fifth of the default budget of 2,000,000 tokens.
    sqlx::query(
        "INSERT INTO assistant_user_usage (user_id, day, input_tokens, output_tokens, reserved_tokens, updated_at) \
         VALUES ($1, (now() AT TIME ZONE 'UTC')::date, 400000, 0, 0, now())",
    )
    .bind(user)
    .execute(&pool)
    .await
    .expect("the user's usage");
    let answered = events(&say(&h, &ana, &session, "Export fails.", blank()).await);
    assert_eq!(data_of(&answered, "error")[0]["code"], "not_available");

    // The user's day is new, and the conversation has spent its cap: a fifth of the budget.
    sqlx::query("UPDATE assistant_user_usage SET input_tokens = 0")
        .execute(&pool)
        .await
        .expect("the user's usage starts again");
    sqlx::query("UPDATE assistant_sessions SET input_tokens = 400000 WHERE id = $1")
        .bind(session_id)
        .execute(&pool)
        .await
        .expect("the conversation's tokens");
    let answered = events(&say(&h, &ana, &session, "Still the export.", blank()).await);
    assert_eq!(data_of(&answered, "error")[0]["code"], "closed");
    assert_eq!(
        reserved_of(&pool).await,
        0,
        "a refused turn reserves nothing"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_send_that_finds_no_room_gives_up_after_its_own_idle_limit(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let (client, user, ana) = acme(&pool).await;
    configure(&h, "meta", "muse-spark-1.3", KEY).await;
    let session = open(&h, &ana, blank()).await;
    let session_id: Uuid = session.parse().expect("a session id");
    h.standin
        .script([Scripted::Turn(Turn::text("An answer that nobody reads."))]);
    let message = SendAssistantMessage {
        text: "The export fails.".to_owned(),
        draft: AssistantDraft::default(),
    };
    let started = assistant_exchange::begin(
        &h.state,
        &client_actor(user, client),
        session_id,
        message,
        Utc::now(),
    )
    .await
    .expect("the exchange starts");
    // The app takes no event: the text fills the channel and the place of `done` waits. The wait ends after the send's own idle limit,
    // long before the limit of the whole exchange (milestone M6, security review).
    let (sink, _reader_that_never_reads) = tokio::sync::mpsc::channel(1);
    let finished = tokio::time::timeout(
        Duration::from_secs(20),
        assistant_exchange::run_within(
            h.state.clone(),
            started,
            sink,
            Duration::from_secs(120),
            Duration::from_millis(300),
        ),
    )
    .await;
    assert!(
        finished.is_ok(),
        "the exchange ends after the send's idle limit"
    );
    let stored: i32 =
        sqlx::query_scalar("SELECT user_messages FROM assistant_sessions WHERE id = $1")
            .bind(session_id)
            .fetch_one(&pool)
            .await
            .expect("the session");
    assert_eq!(stored, 0, "an app that takes nothing stores nothing");
}

#[sqlx::test(migrations = "./migrations")]
async fn a_conversation_whose_connection_is_gone_is_closed_and_says_so(pool: PgPool) {
    let h = harness(&pool, &[]).await;
    let (_client, _user, ana) = acme(&pool).await;
    configure(&h, "meta", "muse-spark-1.3", KEY).await;
    let session = open(&h, &ana, blank()).await;
    let session_id: Uuid = session.parse().expect("a session id");
    // The connection was removed: the database leaves the session without one (on delete set null).
    sqlx::query("UPDATE assistant_sessions SET connection_id = NULL WHERE id = $1")
        .bind(session_id)
        .execute(&pool)
        .await
        .expect("the removal");
    let refused = say(&h, &ana, &session, "Hi", blank()).await.json();
    assert_eq!(refused["error"]["code"], "conflict");
    let status: String = sqlx::query_scalar("SELECT status FROM assistant_sessions WHERE id = $1")
        .bind(session_id)
        .fetch_one(&pool)
        .await
        .expect("the session");
    assert_eq!(
        status, "closed",
        "the conversation ends, so the app stops asking the user to send again"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_call_whose_connection_is_removed_meanwhile_ends_with_a_closed_conversation(
    pool: PgPool,
) {
    let h = harness(&pool, &[]).await;
    let (client, user, ana) = acme(&pool).await;
    configure(&h, "meta", "muse-spark-1.3", KEY).await;
    let session = open(&h, &ana, blank()).await;
    let session_id: Uuid = session.parse().expect("a session id");
    let message = SendAssistantMessage {
        text: "The export fails.".to_owned(),
        draft: AssistantDraft::default(),
    };
    let started = assistant_exchange::begin(
        &h.state,
        &client_actor(user, client),
        session_id,
        message,
        Utc::now(),
    )
    .await
    .expect("the exchange starts");
    // The connection goes after the exchange started: the settings let go of it, and then it is deleted.
    sqlx::query("UPDATE assistant_settings SET connection_id = NULL WHERE id = 1")
        .execute(&pool)
        .await
        .expect("the switch");
    sqlx::query("DELETE FROM model_connections")
        .execute(&pool)
        .await
        .expect("the removal");
    let (sink, mut reader) = tokio::sync::mpsc::channel(8);
    assistant_exchange::run(h.state.clone(), started, sink).await;
    let mut codes = Vec::new();
    while let Ok(event) = reader.try_recv() {
        if let assistant_exchange::Emit::Error(error) = event {
            codes.push(error.code);
        }
    }
    assert_eq!(
        codes,
        [assistant_exchange::ExchangeCode::Closed],
        "a call that finds its connection gone ends the conversation"
    );
    assert_eq!(
        reserved_of(&pool).await,
        0,
        "a refused call reserves nothing"
    );
}

/// A conversation on the Gemini profile (milestone M6, "Gemini"): the exchange is the same, over Chat Completions. The tool fills the
/// draft, the answer streams and is stored as Messages blocks, the next message sends the stored call back as a `tool_calls` entry with
/// the `extra_content` Gemini gave it, and the tokens of the usage chunks are counted.
#[sqlx::test(migrations = "./migrations")]
async fn a_gemini_conversation_fills_the_draft_streams_its_answer_and_sends_its_calls_back(
    pool: PgPool,
) {
    let h = harness(&pool, &[]).await;
    let (client, _ana, ana) = acme(&pool).await;
    work::project(&h.app, &h.admin, "ACM", Some(client)).await;
    let created = common::send(
        h.app.clone(),
        common::json(
            "POST",
            "/api/v1/admin/model-connections",
            Some(h.admin.as_str()),
            &json!({
                "label": "Gemini free tier",
                "provider": "gemini",
                "api_key": KEY,
                "base_url": h.standin.base_url(),
            }),
        ),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.text());
    let id = created.json()["id"].as_str().expect("the id").to_owned();
    // Every Gemini model trains on the content (its free tier), so the switch is on.
    settings(&h, &id, "gemini-3.8-flash", true).await;

    let seen = status(&h, &ana).await;
    assert_eq!(seen["available"], true, "{seen}");
    assert_eq!(seen["provider"], "gemini");
    assert_eq!(seen["trains_on_content"], true);

    let session = open(&h, &ana, blank()).await;
    let usage_before = usage(&pool).await;
    h.standin.script([
        Scripted::Turn(tool_turn(
            "call_gemini",
            &json!({
                "kind": "bug",
                "title": "Export fails",
                "description": "The CSV export fails after 20 rows.",
                "project": null, "priority": null, "steps_to_reproduce": null,
                "expected_behavior": null, "actual_behavior": null, "environment": null,
            }),
        )),
        Scripted::Turn(Turn::text("Thanks. Which browser do you use?")),
        Scripted::Turn(Turn::text("Thanks, noted.")),
    ]);

    let reply = say(
        &h,
        &ana,
        &session,
        "The CSV export fails after 20 rows.",
        blank(),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let events = events(&reply);
    let names: Vec<&str> = events.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names.first(), Some(&"draft"), "{names:?}");
    assert_eq!(names.last(), Some(&"done"), "{names:?}");
    let draft = data_of(&events, "draft")[0];
    assert_eq!(draft["changed"], json!(["kind", "title", "description"]));
    assert_eq!(streamed_text(&events), "Thanks. Which browser do you use?");

    let stored = read(&h, &ana, &session).await.json();
    assert_eq!(stored["draft"]["title"], "Export fails");
    assert_eq!(
        stored["transcript"][1]["text"],
        "Thanks. Which browser do you use?"
    );

    let usage_after = usage(&pool).await;
    assert_eq!(usage_after.0 - usage_before.0, 20 + 12, "the input tokens");
    assert_eq!(usage_after.1 - usage_before.1, 9 + 7, "the output tokens");

    // The tool's result goes back as a `tool` message after the call, in the same exchange.
    let sent = h.standin.requests();
    assert_eq!(sent.len(), 2);
    assert!(
        sent.iter()
            .all(|request| request.profile == taskel_standin::Profile::Gemini
                && request.path == "/v1beta/openai/chat/completions")
    );
    let second = sent[1].body["messages"].as_array().expect("the messages");
    assert_eq!(second[0]["role"], "system");
    assert_eq!(second[1]["role"], "user");
    let parts = second[1]["content"].as_array().expect("the text parts");
    assert_eq!(
        parts.last().map(|part| part["text"].clone()),
        Some(json!("The CSV export fails after 20 rows.")),
        "the user's own text is the last part"
    );
    assert_eq!(second[2]["tool_calls"][0]["id"], "call_gemini");
    assert_eq!(second[3]["role"], "tool");
    assert_eq!(second[3]["tool_call_id"], "call_gemini");
    assert!(
        second[3]["content"]
            .as_str()
            .is_some_and(|text| !text.is_empty())
    );

    // The next message sends the stored history back: the call with its thought signature, its result, and the answer's text.
    let next = say(&h, &ana, &session, "In Firefox.", blank()).await;
    assert_eq!(next.status, StatusCode::OK, "{}", next.text());
    let sent = h.standin.requests();
    assert_eq!(sent.len(), 3);
    let third = sent[2].body["messages"].as_array().expect("the messages");
    let call = third
        .iter()
        .find(|message| message["tool_calls"].is_array())
        .expect("the stored call");
    assert_eq!(call["tool_calls"][0]["id"], "call_gemini");
    assert_eq!(
        call["tool_calls"][0]["extra_content"],
        taskel_standin::gemini_extra_content(0),
        "the stored call keeps the extra content Gemini gave it"
    );
    assert!(third.iter().any(|message| message["role"] == "assistant"
        && message["content"] == "Thanks. Which browser do you use?"));
    assert_eq!(
        third
            .last()
            .and_then(|message| message["content"].as_array())
            .and_then(|parts| parts.last())
            .map(|part| part["text"].clone()),
        Some(json!("In Firefox."))
    );
}
