//! Integration tests of the solutions (docs/solutions.md): who may offer a version and who may answer it, what each answer does,
//! and that an answer counts only for the version it names. Every permission rule is tried allowed and denied.

use axum::{Router, http::StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use taskel_server::domain::common::UserRole;

use crate::common::{Reply, app, mcp, seed, tickets, work};

/// A ticket that `ana` of Acme filed, her colleague, the administrator of Acme, a user of another client, and the team.
struct World {
    app: Router,
    pool: PgPool,
    admin: String,
    member: String,
    ana: String,
    colleague: String,
    client_admin: String,
    stranger: String,
    key: String,
}

impl World {
    async fn new(pool: PgPool) -> Self {
        let app = app(pool.clone());
        let admin = seed::staff(&pool, "owner@example.test", UserRole::Admin).await;
        let admin = seed::session_for(&pool, admin).await;
        let member = seed::staff(&pool, "mia@example.test", UserRole::Member).await;
        let member = seed::session_for(&pool, member).await;
        let acme = seed::client(&pool, "Acme", "acme").await;
        tickets::set_ai_consent(&pool, acme, true).await;
        let globex = seed::client(&pool, "Globex", "globex").await;
        let mut sessions = Vec::new();
        for (client, email, role) in [
            (acme, "ana@acme.test", UserRole::ClientUser),
            (acme, "leo@acme.test", UserRole::ClientUser),
            (acme, "boss@acme.test", UserRole::ClientAdmin),
            (globex, "boss@globex.test", UserRole::ClientAdmin),
        ] {
            let user = seed::client_user(&pool, client, email, role).await;
            sessions.push(seed::session_for(&pool, user).await);
        }
        let [ana, colleague, client_admin, stranger] =
            sessions.try_into().expect("four client sessions");
        let key = tickets::key(&tickets::create(&app, &ana, tickets::bug("Login fails")).await);
        Self {
            app,
            pool,
            admin,
            member,
            ana,
            colleague,
            client_admin,
            stranger,
            key,
        }
    }

    async fn call(&self, method: &str, path: &str, token: &str, body: Option<Value>) -> Reply {
        let uri = format!("/api/v1/tickets/{}{path}", self.key);
        work::call(&self.app, method, &uri, Some(token), body).await
    }

    async fn ticket(&self, token: &str) -> Value {
        let reply = self.call("GET", "", token, None).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
        reply.json()
    }

    /// Posts a reply that offers `version` and answers its id.
    async fn offer(&self, version: &str) -> String {
        let reply = self
            .call("POST", "/messages", &self.member, Some(offer(version)))
            .await;
        assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
        reply.json()["id"].as_str().expect("an id").to_owned()
    }

    async fn answer(&self, token: &str, message: &str, body: Value) -> Reply {
        let path = format!("/solutions/{message}/answer");
        self.call("POST", &path, token, Some(body)).await
    }

    async fn status(&self, status: &str) {
        let reply = self
            .call("PATCH", "", &self.member, Some(json!({ "status": status })))
            .await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    }
}

fn offer(version: &str) -> Value {
    json!({
        "body": "It is fixed. Please try it.",
        "visibility": "public",
        "solution": { "version": version, "test_url": "https://test.example.test/" },
    })
}

fn accepted() -> Value {
    json!({ "verdict": "accepted" })
}

fn rejected() -> Value {
    json!({ "verdict": "rejected", "body": "It still fails on Safari." })
}

#[sqlx::test(migrations = "./migrations")]
async fn an_accepted_version_is_marked_and_still_to_be_published(pool: PgPool) {
    let w = World::new(pool).await;
    assert_eq!(w.ticket(&w.ana).await["solution"], Value::Null);
    let message = w.offer("8ab4908").await;

    let ticket = w.ticket(&w.ana).await;
    assert_eq!(ticket["status"], "waiting_client");
    assert_eq!(ticket["can_answer_solution"], true);
    assert_eq!(ticket["solution"]["message_id"], json!(message));
    assert_eq!(ticket["solution"]["version"], "8ab4908");
    assert_eq!(ticket["solution"]["test_url"], "https://test.example.test/");
    assert_eq!(ticket["solution"]["verdict"], Value::Null);
    let shown = ticket["messages"].as_array().expect("messages");
    assert_eq!(shown[0]["solution"], ticket["solution"]);

    w.call("POST", "/read", &w.member, None).await;
    assert_eq!(w.ticket(&w.member).await["unread"], false);
    let reply = w.answer(&w.ana, &message, accepted()).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let ticket = reply.json();
    assert_eq!(ticket["status"], "in_progress");
    assert_eq!(ticket["solution"]["verdict"], "accepted");
    assert_eq!(ticket["can_answer_solution"], false);
    assert_eq!(ticket["messages_total"], 1, "a yes writes no message");

    let staff = w.ticket(&w.member).await;
    assert_eq!(staff["solution"]["verdict"], "accepted");
    assert!(staff["solution"]["answered_at"].is_string());
    assert_eq!(staff["unread"], true, "the team hears of the answer");

    // Published, the ticket is resolved. Reopened by a message, it needs a new version: the old yes does not count.
    w.status("resolved").await;
    assert_eq!(w.ticket(&w.ana).await["solution"], Value::Null);
    let message = json!({ "body": "It is back." });
    w.call("POST", "/messages", &w.ana, Some(message)).await;
    let ticket = w.ticket(&w.ana).await;
    assert_eq!(ticket["status"], "in_progress");
    assert_eq!(ticket["solution"], Value::Null);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_rejected_version_says_why_and_the_next_one_is_asked_again(pool: PgPool) {
    let w = World::new(pool).await;
    let first = w.offer("v1").await;
    for body in [
        json!({ "verdict": "rejected" }),
        json!({ "verdict": "rejected", "body": "  " }),
        json!({ "verdict": "accepted", "body": "But the colour is wrong" }),
    ] {
        let reply = w.answer(&w.ana, &first, body).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(reply.json()["error"]["fields"]["body"].is_string());
    }

    let reply = w.answer(&w.ana, &first, rejected()).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let ticket = reply.json();
    assert_eq!(ticket["status"], "in_progress");
    assert_eq!(ticket["solution"]["verdict"], "rejected");
    assert_eq!(ticket["messages"][1]["body"], "It still fails on Safari.");
    assert_eq!(ticket["messages"][1]["solution"], Value::Null);

    let twice = w.answer(&w.client_admin, &first, accepted()).await;
    assert_eq!(twice.status, StatusCode::CONFLICT, "the first answer stays");

    let second = w.offer("v2").await;
    let ticket = w.ticket(&w.ana).await;
    assert_eq!(ticket["status"], "waiting_client");
    assert_eq!(ticket["solution"]["version"], "v2");
    assert_eq!(ticket["can_answer_solution"], true);
    let reply = w.answer(&w.ana, &second, accepted()).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
}

#[sqlx::test(migrations = "./migrations")]
async fn an_answer_counts_only_for_the_version_it_names(pool: PgPool) {
    let w = World::new(pool).await;
    let old = w.offer("v1").await;
    let new = w.offer("v2").await;
    let late = w.answer(&w.ana, &old, accepted()).await;
    assert_eq!(late.status, StatusCode::CONFLICT);
    assert_eq!(w.ticket(&w.ana).await["solution"]["verdict"], Value::Null);

    // A comment is never an answer: the version still waits for one.
    let comment = json!({ "body": "It works, thank you!" });
    w.call("POST", "/messages", &w.ana, Some(comment)).await;
    let ticket = w.ticket(&w.ana).await;
    assert_eq!(ticket["solution"]["verdict"], Value::Null);
    assert_eq!(ticket["can_answer_solution"], true);

    // A reply that offers nothing, and a message of another ticket, have no answer.
    let plain = json!({ "body": "We are on it.", "visibility": "public" });
    let plain = w.call("POST", "/messages", &w.member, Some(plain)).await;
    let plain = plain.json()["id"].as_str().expect("an id").to_owned();
    let reply = w.answer(&w.ana, &plain, accepted()).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    let other = tickets::create(&w.app, &w.ana, tickets::bug("Another")).await;
    let uri = format!(
        "/api/v1/tickets/{}/solutions/{new}/answer",
        tickets::key(&other)
    );
    let reply = work::call(&w.app, "POST", &uri, Some(&w.ana), Some(accepted())).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);

    // A ticket that ended takes no answer.
    w.status("closed").await;
    let reply = w.answer(&w.ana, &new, accepted()).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
}

#[sqlx::test(migrations = "./migrations")]
async fn only_the_reporter_and_the_administrator_of_the_client_answer(pool: PgPool) {
    let w = World::new(pool).await;
    let message = w.offer("v1").await;
    assert_eq!(w.ticket(&w.colleague).await["can_answer_solution"], false);
    assert_eq!(w.ticket(&w.client_admin).await["can_answer_solution"], true);
    for (token, status) in [
        (&w.colleague, StatusCode::FORBIDDEN),
        (&w.member, StatusCode::FORBIDDEN),
        (&w.admin, StatusCode::FORBIDDEN),
        (&w.stranger, StatusCode::NOT_FOUND),
    ] {
        let reply = w.answer(token, &message, accepted()).await;
        assert_eq!(reply.status, status, "{}", reply.text());
    }
    let reply = w.answer(&w.client_admin, &message, accepted()).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
}

#[sqlx::test(migrations = "./migrations")]
async fn only_a_public_staff_reply_offers_a_version(pool: PgPool) {
    let w = World::new(pool).await;
    let client = json!({ "body": "Try mine", "solution": { "version": "v1" } });
    let reply = w.call("POST", "/messages", &w.ana, Some(client)).await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);

    let mut internal = offer("v1");
    internal["visibility"] = json!("internal");
    let mut sentence = offer("the new one");
    sentence["solution"]["test_url"] = Value::Null;
    let mut script = offer("v1");
    script["solution"]["test_url"] = json!("javascript:alert(1)");
    for (body, field) in [
        (internal, "solution"),
        (sentence, "version"),
        (script, "test_url"),
    ] {
        let reply = w.call("POST", "/messages", &w.member, Some(body)).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(
            reply.json()["error"]["fields"][field].is_string(),
            "{}",
            reply.text()
        );
    }

    // A draft offers nothing until a person sends it.
    let mut draft = offer("v1");
    draft["draft"] = json!(true);
    let reply = w.call("POST", "/messages", &w.member, Some(draft)).await;
    let draft = reply.json()["id"].as_str().expect("an id").to_owned();
    let ticket = w.ticket(&w.ana).await;
    assert_eq!(ticket["status"], "new");
    assert_eq!(ticket["solution"], Value::Null);
    let reply = w.answer(&w.ana, &draft, accepted()).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    let send = format!("/messages/{draft}/send");
    let reply = w.call("POST", &send, &w.member, None).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let ticket = w.ticket(&w.ana).await;
    assert_eq!(ticket["status"], "waiting_client");
    assert_eq!(ticket["can_answer_solution"], true);

    w.status("closed").await;
    let reply = w
        .call("POST", "/messages", &w.member, Some(offer("v2")))
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
}

#[sqlx::test(migrations = "./migrations")]
async fn the_agent_that_holds_the_ticket_offers_a_version_through_mcp(pool: PgPool) {
    let w = World::new(pool).await;
    let body = json!({ "name": "Ticket agent", "autonomy": "all" });
    let created = work::call(
        &w.app,
        "POST",
        "/api/v1/admin/agents",
        Some(&w.admin),
        Some(body),
    )
    .await
    .json();
    let agent = created["token"].as_str().expect("a token").to_owned();
    let mut args = json!({ "key": w.key, "body": "Please try it.", "version": "8ab4908" });

    // Before it holds the ticket, the agent only writes a draft.
    let result = mcp::call(&w.app, &agent, "reply_to_ticket", args.clone()).await;
    assert!(
        result.to_string().contains("must send this draft"),
        "{result}"
    );
    assert_eq!(w.ticket(&w.ana).await["solution"], Value::Null);

    let take = json!({ "assignee_id": created["agent"]["id"] });
    let reply = w.call("PATCH", "", &agent, Some(take)).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let result = mcp::call(&w.app, &agent, "reply_to_ticket", args.clone()).await;
    assert!(result.to_string().contains("solution.verdict"), "{result}");
    let ticket = w.ticket(&w.ana).await;
    assert_eq!(ticket["solution"]["version"], "8ab4908");
    let message = ticket["solution"]["message_id"].as_str().expect("an id");
    let reply = w.answer(&agent, message, accepted()).await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN, "no agent says yes");

    // An address without a version is refused, and so is a version that names another client's ticket.
    let other = tickets::create(&w.app, &w.stranger, tickets::bug("Private")).await;
    args["version"] = json!(tickets::key(&other));
    let result = mcp::call(&w.app, &agent, "reply_to_ticket", args.clone()).await;
    assert!(result.to_string().contains("another client"), "{result}");
    args["version"] = Value::Null;
    args["test_url"] = json!("https://test.example.test/");
    let result = mcp::call(&w.app, &agent, "reply_to_ticket", args).await;
    assert!(result.to_string().contains("Name the version"), "{result}");
    let offered: i64 = sqlx::query_scalar("SELECT count(*) FROM ticket_solutions")
        .fetch_one(&w.pool)
        .await
        .expect("a count");
    assert_eq!(offered, 2, "the draft and the published one");
}

impl World {
    /// An agent with these settings that took the ticket: its id and its token.
    async fn agent(&self, settings: Value) -> (String, String) {
        let mut body = json!({ "name": "Ticket agent", "autonomy": "all" });
        for (field, value) in settings.as_object().expect("settings") {
            body[field] = value.clone();
        }
        let reply = self.agents("POST", "", &self.admin, body).await;
        assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
        let created = reply.json();
        let text = |value: &Value| value.as_str().expect("text").to_owned();
        let (id, token) = (text(&created["agent"]["id"]), text(&created["token"]));
        let take = json!({ "assignee_id": id });
        let reply = self.call("PATCH", "", &token, Some(take)).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
        (id, token)
    }

    async fn agents(&self, method: &str, path: &str, token: &str, body: Value) -> Reply {
        let uri = format!("/api/v1/admin/agents{path}");
        work::call(&self.app, method, &uri, Some(token), Some(body)).await
    }

    /// `token` offers `version` and the client accepts it: the id of the message and what the team reads of the release.
    async fn accepted(&self, token: &str, version: &str) -> (String, Value) {
        let reply = self
            .call("POST", "/messages", token, Some(offer(version)))
            .await;
        assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
        let message = reply.json()["id"].as_str().expect("an id").to_owned();
        let reply = self.answer(&self.ana, &message, accepted()).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
        let release = self.ticket(&self.member).await["solution"]["release"].clone();
        (message, release)
    }

    async fn authorize(&self, token: &str, message: &str) -> Reply {
        let path = format!("/solutions/{message}/release");
        self.call("POST", &path, token, None).await
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn the_settings_of_the_agent_decide_who_releases_what_the_client_accepted(pool: PgPool) {
    let w = World::new(pool).await;
    let (id, agent) = w.agent(json!({})).await;
    let set = |releases: &'static str| {
        let (w, path) = (&w, format!("/{id}"));
        async move {
            let body = json!({ "releases": releases });
            let reply = w.agents("PATCH", &path, &w.admin, body).await;
            assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
            assert_eq!(reply.json()["releases"], releases);
        }
    };
    let (_, release) = w.accepted(&agent, "v1").await;
    assert_eq!(release, "waiting", "a new agent asks first");
    set("alone").await;
    let (_, release) = w.accepted(&agent, "v2").await;
    assert_eq!(release, "authorized");
    set("never").await;
    let (never, release) = w.accepted(&agent, "v3").await;
    assert_eq!(release, "never");
    let reply = w.authorize(&w.admin, &never).await;
    assert_eq!(reply.status, StatusCode::CONFLICT, "a person releases it");

    // What a person offers is authorized only when that person could authorize it.
    assert_eq!(w.accepted(&w.member, "v4").await.1, "waiting");
    assert_eq!(w.accepted(&w.admin, "v5").await.1, "authorized");

    // The client reads nothing of this, neither in the ticket nor in its messages.
    let ticket = w.ticket(&w.ana).await;
    assert_eq!(ticket["solution"]["verdict"], "accepted");
    assert_eq!(ticket["solution"]["release"], Value::Null);
    for message in ticket["messages"].as_array().expect("messages") {
        assert_eq!(message["solution"]["verdict"], "accepted");
        assert_eq!(message["solution"]["release"], Value::Null, "{message}");
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn only_a_person_who_may_authorizes_a_release_and_only_once(pool: PgPool) {
    let w = World::new(pool).await;
    let (_, agent) = w.agent(json!({ "releases": "confirm" })).await;
    let (message, _) = w.accepted(&agent, "8ab4908").await;
    let owner: uuid::Uuid = sqlx::query_scalar("SELECT id FROM users WHERE email = $1")
        .bind("owner@example.test")
        .fetch_one(&w.pool)
        .await
        .expect("the administrator");
    let owner_token = work::personal_token(&w.pool, owner).await;
    for token in [&w.member, &agent, &owner_token, &w.ana, &w.client_admin] {
        let reply = w.authorize(token, &message).await;
        assert_eq!(reply.status, StatusCode::FORBIDDEN, "{}", reply.text());
    }

    let reply = w.authorize(&w.admin, &message).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let solution = reply.json()["solution"].clone();
    assert_eq!(solution["release"], "authorized");
    assert!(solution["authorized_by_name"].is_string());
    assert_eq!(
        w.ticket(&w.ana).await["solution"]["authorized_by_name"],
        Value::Null
    );
    let logged: Value = sqlx::query_scalar(
        "SELECT data FROM activity WHERE action = 'ticket.release_authorized' AND actor_id = $1",
    )
    .bind(owner)
    .fetch_one(&w.pool)
    .await
    .expect("one row");
    assert_eq!(logged["version"], "8ab4908");
    assert_eq!(logged["release"], "authorized");
    let twice = w.authorize(&w.admin, &message).await;
    assert_eq!(twice.status, StatusCode::CONFLICT);

    // A version that a newer one replaced, and one of a ticket that ended, are authorized no more.
    let (old, _) = w.accepted(&agent, "v2").await;
    let (new, _) = w.accepted(&agent, "v3").await;
    assert_eq!(
        w.authorize(&w.admin, &old).await.status,
        StatusCode::CONFLICT
    );
    w.status("resolved").await;
    assert_eq!(
        w.authorize(&w.admin, &new).await.status,
        StatusCode::CONFLICT
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn an_agent_that_was_turned_off_releases_nothing_alone(pool: PgPool) {
    let w = World::new(pool).await;
    let (id, agent) = w.agent(json!({ "releases": "alone" })).await;
    let reply = w
        .call("POST", "/messages", &agent, Some(offer("v1")))
        .await
        .json();
    let message = reply["id"].as_str().expect("an id");
    let off = json!({ "is_active": false });
    w.agents("PATCH", &format!("/{id}"), &w.admin, off).await;
    w.answer(&w.ana, message, accepted()).await;
    assert_eq!(w.ticket(&w.member).await["solution"]["release"], "waiting");
}
