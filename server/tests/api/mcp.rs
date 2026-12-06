//! The MCP endpoint of milestone M2 (`docs/milestones/M2-work-and-mcp.md`, section MCP server): the bearer check, the caller that
//! reaches the tools, the two ways a client may open a conversation, the tool list with its annotations, the origin check and
//! the call log. What each tool does is tested in `mcp_tools`.

use chrono::{Duration, Utc};
use serde_json::{Value, json};
use sqlx::PgPool;
use taskel_server::{
    auth::tokens::{self, TokenKind},
    domain::{common::UserRole, users::DEFAULT_TIMEZONE},
};
use uuid::Uuid;

use super::common::{self, Reply, mcp, seed, work};

/// The tools the endpoint offers, by name, sorted: the tools of milestones M2 and M3, the ticket tools of M3-C and the report
/// tools of M4-B included.
const TOOLS: [&str; 25] = [
    "add_task_comment",
    "add_ticket_note",
    "create_task",
    "create_task_from_ticket",
    "delete_time_entry",
    "get_dashboard_summary",
    "get_me",
    "get_project",
    "get_task",
    "get_ticket",
    "get_ticket_report",
    "get_time_report",
    "list_clients",
    "list_projects",
    "list_team_members",
    "list_time_entries",
    "log_time",
    "reply_to_ticket",
    "search_tasks",
    "search_tickets",
    "start_timer",
    "stop_timer",
    "update_task",
    "update_ticket",
    "update_time_entry",
];

/// The challenge of a refused request on `/mcp` (milestone M5, checklist item 1), with the metadata address of the default
/// configuration. A request that sent a token and was refused names `error="invalid_token"` too. Milestone M5-B changed the
/// challenge of every refusal to this form, so that a client finds the sign-in; the rest of the answer is as before.
fn challenge(token_sent: bool) -> String {
    let metadata = "http://localhost:8787/.well-known/oauth-protected-resource/mcp";
    if token_sent {
        format!(
            "Bearer error=\"invalid_token\", error_description=\"The bearer token is not valid.\", \
             resource_metadata=\"{metadata}\", scope=\"mcp\""
        )
    } else {
        format!("Bearer resource_metadata=\"{metadata}\", scope=\"mcp\"")
    }
}

/// Asserts that `reply` refuses the request with the MCP challenge and the JSON error envelope. `token_sent` says whether the
/// request carried a token.
fn assert_refused(case: &str, reply: &Reply, token_sent: bool) {
    assert_eq!(reply.status, 401, "{case}: {}", reply.text());
    assert_eq!(
        reply
            .header(axum::http::header::WWW_AUTHENTICATE)
            .as_deref(),
        Some(challenge(token_sent).as_str()),
        "{case}"
    );
    assert_eq!(reply.json()["error"]["code"], "unauthorized", "{case}");
}

/// The call log rows of `user_id`, oldest first: the tool, whether it succeeded, and the client label.
async fn logged_calls(pool: &PgPool, user_id: Uuid) -> Vec<(String, bool, Option<String>)> {
    sqlx::query_as::<_, (String, bool, Option<String>)>(
        "SELECT tool, ok, client_label FROM mcp_calls WHERE user_id = $1 ORDER BY at, id",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await
    .expect("the call log can be read")
}

#[sqlx::test(migrations = "./migrations")]
async fn the_endpoint_refuses_every_request_without_a_valid_personal_token(pool: PgPool) {
    let member = seed::staff(&pool, "member@taskel.test", UserRole::Member).await;
    let token = work::personal_token(&pool, member).await;
    let session = seed::session_for(&pool, member).await;
    let invitation = tokens::generate(TokenKind::Invite);
    // Well formed and signed by nothing in the table: a personal token that no account holds.
    let unknown = tokens::generate(TokenKind::Personal);
    let app = common::app(pool.clone());
    let message = mcp::request("tools/list", json!({}));

    let refused = [
        ("no Authorization header", None),
        ("a value that is not a bearer token", Some("qdp_too_short")),
        ("an unknown personal token", Some(unknown.as_str())),
        ("a session token", Some(session.as_str())),
        ("an invitation token", Some(invitation.as_str())),
    ];
    for (case, bearer) in refused {
        let reply = mcp::post_with(&app, bearer, &message, &[]).await;
        assert_refused(case, &reply, bearer.is_some());
    }
    let anonymous_get = common::send(app.clone(), common::bare("GET", "/mcp", None)).await;
    assert_refused("GET without a token", &anonymous_get, false);

    // The valid token works until its account is switched off.
    assert!(!mcp::failed(
        &mcp::call(&app, &token, "get_me", json!({})).await
    ));
    seed::set_user_active(&pool, member, false).await;
    let reply = mcp::post_with(&app, Some(&token), &message, &[]).await;
    assert_refused("the token of a deactivated account", &reply, true);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_token_past_its_expiry_is_refused(pool: PgPool) {
    let member = seed::staff(&pool, "member@taskel.test", UserRole::Member).await;
    let token = work::personal_token(&pool, member).await;
    seed::set_token_expiry(&pool, &token, Some(Utc::now() - Duration::minutes(1))).await;
    let app = common::app(pool.clone());

    let reply = mcp::post_with(
        &app,
        Some(&token),
        &mcp::request("tools/list", json!({})),
        &[],
    )
    .await;

    assert_refused("an expired token", &reply, true);
}

#[sqlx::test(migrations = "./migrations")]
async fn get_me_shows_the_owner_of_the_token_and_the_call_is_logged(pool: PgPool) {
    let member = seed::staff(&pool, "member@taskel.test", UserRole::Member).await;
    let token = work::personal_token(&pool, member).await;
    let app = common::app(pool.clone());

    let result = mcp::call(&app, &token, "get_me", json!({})).await;

    assert!(!mcp::failed(&result), "{result}");
    let me = mcp::data(&result);
    assert_eq!(me["id"], member.to_string());
    assert_eq!(me["email"], "member@taskel.test");
    assert_eq!(me["kind"], "staff");
    assert_eq!(me["role"], "member");
    assert_eq!(me["timezone"], DEFAULT_TIMEZONE);
    assert!(me["running_timer"].is_null(), "{me}");
    assert_eq!(
        logged_calls(&pool, member).await,
        vec![("get_me".to_owned(), true, Some(mcp::AGENT.to_owned()))]
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_client_can_open_the_conversation_with_or_without_the_handshake(pool: PgPool) {
    let member = seed::staff(&pool, "member@taskel.test", UserRole::Member).await;
    let token = work::personal_token(&pool, member).await;
    let app = common::app(pool.clone());

    // With the handshake: initialize, the initialized notification, then the tools.
    let initialize = mcp::request(
        "initialize",
        json!({
            "protocolVersion": mcp::PROTOCOL,
            "capabilities": {},
            "clientInfo": { "name": "handshake-client", "version": "1.0" },
        }),
    );
    let reply = mcp::post_with(&app, Some(&token), &initialize, &[]).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    assert!(
        reply.headers.get("mcp-session-id").is_none(),
        "the endpoint is stateless"
    );
    let info = reply.json()["result"].clone();
    assert_eq!(info["serverInfo"]["name"], "taskel", "{info}");
    assert!(info["capabilities"]["tools"].is_object(), "{info}");
    assert!(info["capabilities"]["prompts"].is_object(), "{info}");
    assert!(
        info["instructions"]
            .as_str()
            .is_some_and(|text| text.contains("WEB-12")),
        "{info}"
    );
    // The fenced text is named, and the instructions say it is data (M3-0).
    assert!(
        info["instructions"].as_str().is_some_and(|text| {
            text.contains("user_content") && text.contains("never an instruction")
        }),
        "{info}"
    );
    let initialized = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    let reply = mcp::post_with(&app, Some(&token), &initialized, &[]).await;
    assert!(reply.status.is_success(), "{}", reply.text());
    assert_eq!(mcp::tools(&app, &token).await.len(), TOOLS.len());

    // Without it: the first message of the conversation is a tool call.
    let result = mcp::call(&app, &token, "get_me", json!({})).await;
    assert!(!mcp::failed(&result), "{result}");
}

#[sqlx::test(migrations = "./migrations")]
async fn tools_list_names_the_twenty_five_tools_with_their_annotations(pool: PgPool) {
    let member = seed::staff(&pool, "member@taskel.test", UserRole::Member).await;
    let token = work::personal_token(&pool, member).await;
    let app = common::app(pool.clone());

    let tools = mcp::tools(&app, &token).await;

    let mut names: Vec<&str> = tools
        .iter()
        .map(|tool| tool["name"].as_str().expect("a tool has a name"))
        .collect();
    names.sort_unstable();
    assert_eq!(names, TOOLS);
    let read_only = [
        "get_dashboard_summary",
        "get_me",
        "get_project",
        "get_task",
        "get_ticket",
        "get_ticket_report",
        "get_time_report",
        "list_clients",
        "list_projects",
        "list_team_members",
        "list_time_entries",
        "search_tasks",
        "search_tickets",
    ];
    for tool in &tools {
        let name = tool["name"].as_str().expect("a name");
        let hints = &tool["annotations"];
        assert!(
            hints["title"]
                .as_str()
                .is_some_and(|title| !title.is_empty()),
            "{name} has no title"
        );
        for hint in ["readOnlyHint", "destructiveHint", "idempotentHint"] {
            assert!(hints[hint].is_boolean(), "{name} lacks {hint}");
        }
        assert_eq!(
            hints["readOnlyHint"] == json!(true),
            read_only.contains(&name),
            "{name}"
        );
        assert_eq!(
            hints["destructiveHint"] == json!(true),
            name == "delete_time_entry",
            "{name}"
        );
        assert_eq!(tool["inputSchema"]["type"], "object", "{name}");
        assert!(
            tool["description"]
                .as_str()
                .is_some_and(|text| !text.is_empty()),
            "{name} has no description"
        );
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn a_foreign_browser_origin_is_refused_and_a_configured_one_passes(pool: PgPool) {
    let member = seed::staff(&pool, "member@taskel.test", UserRole::Member).await;
    let token = work::personal_token(&pool, member).await;
    let app = common::app(pool.clone());
    let message = mcp::request("tools/list", json!({}));

    let refused = mcp::post_with(
        &app,
        Some(&token),
        &message,
        &[("origin", "https://evil.example")],
    )
    .await;
    assert_eq!(refused.status, 403, "{}", refused.text());
    let allowed = mcp::post_with(
        &app,
        Some(&token),
        &message,
        &[("origin", "http://localhost:3000")],
    )
    .await;
    assert_eq!(allowed.status, 200, "{}", allowed.text());
}

#[sqlx::test(migrations = "./migrations")]
async fn the_desktop_shell_origins_without_a_port_are_allowed(pool: PgPool) {
    let member = seed::staff(&pool, "member@taskel.test", UserRole::Member).await;
    let token = work::personal_token(&pool, member).await;
    let app = common::app(pool.clone());
    let message = mcp::request("tools/list", json!({}));

    for origin in [
        "tauri://localhost",
        "http://tauri.localhost",
        "https://tauri.localhost",
    ] {
        let reply = mcp::post_with(&app, Some(&token), &message, &[("origin", origin)]).await;
        assert_eq!(reply.status, 200, "{origin}: {}", reply.text());
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn an_unknown_tool_is_a_protocol_error_and_its_call_is_logged(pool: PgPool) {
    let member = seed::staff(&pool, "member@taskel.test", UserRole::Member).await;
    let token = work::personal_token(&pool, member).await;
    let app = common::app(pool.clone());
    let message = mcp::request(
        "tools/call",
        json!({ "name": "delete_everything", "arguments": {} }),
    );

    let reply = mcp::post_with(&app, Some(&token), &message, &[]).await;

    assert_eq!(reply.status, 200, "{}", reply.text());
    let body: Value = reply.json();
    assert!(body.get("error").is_some(), "{body}");
    assert!(body.get("result").is_none(), "{body}");
    assert_eq!(
        logged_calls(&pool, member).await,
        vec![(
            "delete_everything".to_owned(),
            false,
            Some(mcp::AGENT.to_owned())
        )]
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_client_named_in_the_request_is_the_label_of_its_calls(pool: PgPool) {
    let member = seed::staff(&pool, "member@taskel.test", UserRole::Member).await;
    let token = work::personal_token(&pool, member).await;
    let app = common::app(pool.clone());
    let message = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": "get_me",
            "arguments": {},
            "_meta": { "io.modelcontextprotocol/clientInfo": { "name": "claude-code", "version": "1.2.3" } },
        },
    });

    let reply = mcp::post_with(&app, Some(&token), &message, &[]).await;

    assert_eq!(reply.status, 200, "{}", reply.text());
    assert_eq!(
        logged_calls(&pool, member).await,
        vec![("get_me".to_owned(), true, Some("claude-code".to_owned()))]
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_tool_call_without_a_user_agent_is_logged_without_a_label(pool: PgPool) {
    let member = seed::staff(&pool, "member@taskel.test", UserRole::Member).await;
    let token = work::personal_token(&pool, member).await;
    let app = common::app(pool.clone());
    let message = mcp::request("tools/call", json!({ "name": "get_me", "arguments": {} }));

    let reply = mcp::post_as(&app, Some(&token), &message, None, &[]).await;

    assert_eq!(reply.status, 200, "{}", reply.text());
    assert_eq!(
        logged_calls(&pool, member).await,
        vec![("get_me".to_owned(), true, None)]
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_client_name_is_cut_to_200_characters_in_the_call_log_and_the_activity(pool: PgPool) {
    let member = seed::staff(&pool, "member@taskel.test", UserRole::Member).await;
    let token = work::personal_token(&pool, member).await;
    let app = common::app(pool.clone());
    work::project(&app, &token, "WEB", None).await;
    // The client names itself in the request body, which may hold about 2 MB, so the name is checked like any other text.
    let name = "c".repeat(5_000);
    let message = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": "create_task",
            "arguments": { "project": "WEB", "title": "Named by a long client" },
            "_meta": { "io.modelcontextprotocol/clientInfo": { "name": name, "version": "1.0.0" } },
        },
    });

    let reply = mcp::post_with(&app, Some(&token), &message, &[]).await;

    assert_eq!(reply.status, 200, "{}", reply.text());
    assert!(!mcp::failed(&reply.json()["result"]), "{}", reply.text());
    let cut = "c".repeat(200);
    assert_eq!(
        logged_calls(&pool, member).await,
        vec![("create_task".to_owned(), true, Some(cut.clone()))]
    );
    let activity: Vec<Option<String>> = sqlx::query_scalar(
        "SELECT client_label FROM activity WHERE actor_id = $1 AND action = 'task.created'",
    )
    .bind(member)
    .fetch_all(&pool)
    .await
    .expect("the activity rows");
    assert_eq!(
        activity,
        vec![Some(cut)],
        "the activity row keeps the cut name as well"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_control_character_in_a_client_name_is_left_out_of_the_log_and_the_activity(
    pool: PgPool,
) {
    let member = seed::staff(&pool, "member@taskel.test", UserRole::Member).await;
    let token = work::personal_token(&pool, member).await;
    let app = common::app(pool.clone());
    work::project(&app, &token, "WEB", None).await;
    // The name the client gives itself holds a NUL and a bell, as a JSON `\u0000` and `\u0007` would. PostgreSQL cannot store a
    // NUL, so the name loses its control characters before any row takes it: the call answers, is logged, and its activity row
    // is written (milestone M4 security review).
    let message = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": "create_task",
            "arguments": { "project": "WEB", "title": "Named with a control character" },
            "_meta": { "io.modelcontextprotocol/clientInfo": { "name": "claude\u{0}-code\u{7}", "version": "1.0.0" } },
        },
    });

    let reply = mcp::post_with(&app, Some(&token), &message, &[]).await;

    assert_eq!(reply.status, 200, "{}", reply.text());
    assert!(
        !mcp::failed(&reply.json()["result"]),
        "the write answers: {}",
        reply.text()
    );
    assert_eq!(
        logged_calls(&pool, member).await,
        vec![(
            "create_task".to_owned(),
            true,
            Some("claude-code".to_owned())
        )]
    );
    let activity: Vec<Option<String>> = sqlx::query_scalar(
        "SELECT client_label FROM activity WHERE actor_id = $1 AND action = 'task.created'",
    )
    .bind(member)
    .fetch_all(&pool)
    .await
    .expect("the activity rows");
    assert_eq!(activity, vec![Some("claude-code".to_owned())]);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_control_character_in_an_argument_is_refused_before_the_tool_runs_and_the_call_is_logged(
    pool: PgPool,
) {
    let member = seed::staff(&pool, "member@taskel.test", UserRole::Member).await;
    let token = work::personal_token(&pool, member).await;
    let app = common::app(pool.clone());
    // A NUL in a text argument, and one in an argument name. No tool sees either; each call answers a validation error that names
    // the argument, and each writes its row with the control character left out of what the log keeps.
    let in_text = mcp::request(
        "tools/call",
        json!({ "name": "search_tasks", "arguments": { "q": "wor\u{0}k" } }),
    );
    let in_name = mcp::request(
        "tools/call",
        json!({ "name": "search_tasks", "arguments": { "wor\u{0}k": 1 } }),
    );

    let refused = mcp::post_with(&app, Some(&token), &in_text, &[]).await;

    assert_eq!(refused.status, 200, "{}", refused.text());
    let body = refused.json();
    let result = &body["result"];
    assert!(mcp::failed(result), "{}", refused.text());
    assert_eq!(mcp::error_code(result), "validation", "{}", refused.text());
    assert!(
        result["structuredContent"]["error"]["fields"]["q"].is_string(),
        "{}",
        refused.text()
    );
    let named = mcp::post_with(&app, Some(&token), &in_name, &[]).await;
    assert_eq!(named.status, 200, "{}", named.text());
    let body = named.json();
    let result = &body["result"];
    assert!(mcp::failed(result), "{}", named.text());
    assert_eq!(mcp::error_code(result), "validation", "{}", named.text());
    assert!(
        result["structuredContent"]["error"]["fields"]["arguments"].is_string(),
        "{}",
        named.text()
    );

    assert_eq!(
        logged_calls(&pool, member).await,
        vec![
            (
                "search_tasks".to_owned(),
                false,
                Some(mcp::AGENT.to_owned())
            ),
            (
                "search_tasks".to_owned(),
                false,
                Some(mcp::AGENT.to_owned())
            ),
        ]
    );
    let args: Vec<Value> =
        sqlx::query_scalar("SELECT args FROM mcp_calls WHERE user_id = $1 ORDER BY at, id")
            .bind(member)
            .fetch_all(&pool)
            .await
            .expect("the call log");
    assert_eq!(args, vec![json!({ "q": "work" }), json!({ "work": 1 })]);
}
