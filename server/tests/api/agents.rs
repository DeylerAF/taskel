//! Integration tests of the agents (docs/agents.md): who may manage them, their token, what they may assign, and the rule that
//! only the agent that holds a ticket publishes to its client with a token. Every permission rule is tried allowed and denied.

use axum::{Router, http::StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use taskel_server::domain::common::UserRole;
use uuid::Uuid;

use crate::common::{app, mcp, seed, tickets, work};

const AGENTS: &str = "/api/v1/admin/agents";

/// An administrator, a member, and a client with AI consent and one user who filed a ticket.
struct World {
    app: Router,
    pool: PgPool,
    admin_id: Uuid,
    admin: String,
    member_id: Uuid,
    member: String,
    client_id: Uuid,
    client: String,
    key: String,
}

impl World {
    async fn new(pool: PgPool) -> Self {
        let app = app(pool.clone());
        let admin_id = seed::staff(&pool, "owner@example.test", UserRole::Admin).await;
        let admin = seed::session_for(&pool, admin_id).await;
        let member_id = seed::staff(&pool, "mia@example.test", UserRole::Member).await;
        let member = seed::session_for(&pool, member_id).await;
        let client_id = seed::client(&pool, "Acme", "acme").await;
        tickets::set_ai_consent(&pool, client_id, true).await;
        let user = seed::client_user(&pool, client_id, "ana@acme.test", UserRole::ClientUser).await;
        let client = seed::session_for(&pool, user).await;
        let key = tickets::key(&tickets::create(&app, &client, tickets::bug("Login fails")).await);
        Self {
            app,
            pool,
            admin_id,
            admin,
            member_id,
            member,
            client_id,
            client,
            key,
        }
    }

    async fn call(
        &self,
        method: &str,
        uri: &str,
        token: &str,
        body: Option<Value>,
    ) -> crate::common::Reply {
        work::call(&self.app, method, uri, Some(token), body).await
    }

    /// Creates an agent and answers its id and token.
    async fn agent(&self, autonomy: &str) -> (String, String) {
        let reply = self
            .call(
                "POST",
                AGENTS,
                &self.admin,
                Some(json!({ "name": "Ticket agent", "autonomy": autonomy })),
            )
            .await;
        assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
        let answer = reply.json();
        (
            answer["agent"]["id"].as_str().expect("an id").to_owned(),
            answer["token"].as_str().expect("a token").to_owned(),
        )
    }

    fn ticket(&self) -> String {
        format!("/api/v1/tickets/{}", self.key)
    }

    fn messages(&self) -> String {
        format!("/api/v1/tickets/{}/messages", self.key)
    }

    async fn assign(&self, token: &str, assignee: Value) -> crate::common::Reply {
        self.call(
            "PATCH",
            &self.ticket(),
            token,
            Some(json!({ "assignee_id": assignee })),
        )
        .await
    }

    async fn reply(&self, token: &str, draft: Option<bool>) -> crate::common::Reply {
        let mut body =
            json!({ "body": "We found the cause and fixed it.", "visibility": "public" });
        if let Some(draft) = draft {
            body["draft"] = json!(draft);
        }
        self.call("POST", &self.messages(), token, Some(body)).await
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn only_an_administrator_with_a_session_manages_agents(pool: PgPool) {
    let world = World::new(pool).await;
    let body = json!({ "name": "Ticket agent", "autonomy": "all" });
    let admin_token = work::personal_token(&world.pool, world.admin_id).await;
    for (token, status) in [
        (&world.member, StatusCode::FORBIDDEN),
        (&admin_token, StatusCode::FORBIDDEN),
        (&world.client, StatusCode::FORBIDDEN),
    ] {
        let reply = world.call("POST", AGENTS, token, Some(body.clone())).await;
        assert_eq!(reply.status, status, "{}", reply.text());
        let reply = world.call("GET", AGENTS, token, None).await;
        assert_eq!(reply.status, status, "{}", reply.text());
    }
    let anonymous = work::call(&world.app, "GET", AGENTS, None, None).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);

    let reply = world.call("POST", AGENTS, &world.admin, Some(body)).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
    assert_eq!(
        reply.header(axum::http::header::CACHE_CONTROL).as_deref(),
        Some("no-store")
    );
    let answer = reply.json();
    assert!(
        answer["token"]
            .as_str()
            .expect("a token")
            .starts_with("qdp_")
    );
    assert_eq!(answer["agent"]["autonomy"], "all");
    assert_eq!(answer["agent"]["is_active"], true);
    assert!(answer["agent"]["token"]["token_hint"].is_string());

    let list = world.call("GET", AGENTS, &world.admin, None).await.json();
    assert_eq!(list["total"], 1);
    assert!(list["items"][0].get("token").is_some());
    assert!(
        !list
            .to_string()
            .contains(answer["token"].as_str().expect("a token"))
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn an_agent_is_named_as_one_and_is_no_ordinary_account(pool: PgPool) {
    let world = World::new(pool).await;
    let (id, token) = world.agent("all").await;

    // The pickers of an assignee list it, named as an agent; the accounts page asks for people only.
    let staff = world
        .call(
            "GET",
            "/api/v1/users?kind=staff&active=true",
            &world.member,
            None,
        )
        .await
        .json();
    let agent = staff["items"]
        .as_array()
        .expect("a list")
        .iter()
        .find(|user| user["id"] == json!(id))
        .expect("the agent is listed")
        .clone();
    assert_eq!(agent["agent"], "all");
    assert_eq!(agent["has_password"], false);
    let people = world
        .call("GET", "/api/v1/users?agent=false", &world.admin, None)
        .await
        .json();
    assert!(!people.to_string().contains(&id));
    let only = world
        .call("GET", "/api/v1/users?agent=true", &world.admin, None)
        .await
        .json();
    assert_eq!(only["total"], 1);

    // It is changed only on its own page, gets no link, and cannot sign in.
    let path = format!("/api/v1/users/{id}");
    let reply = world
        .call(
            "PATCH",
            &path,
            &world.admin,
            Some(json!({ "role": "admin" })),
        )
        .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND, "{}", reply.text());
    let reply = world
        .call("POST", &format!("{path}/invite"), &world.admin, None)
        .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND, "{}", reply.text());
    let email: String = sqlx::query_scalar("SELECT email::text FROM users WHERE id = $1::uuid")
        .bind(&id)
        .fetch_one(&world.pool)
        .await
        .expect("the address");
    assert!(email.ends_with("@agents.invalid"));
    let reply = seed::attempt_sign_in(&world.app, &email, seed::PASSWORD).await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{}", reply.text());

    // It acts with its token, like a member.
    let reply = world.call("GET", "/api/v1/tickets", &token, None).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
}

#[sqlx::test(migrations = "./migrations")]
async fn an_agent_holds_one_token_at_a_time(pool: PgPool) {
    let world = World::new(pool).await;
    let (id, first) = world.agent("all").await;
    let token_path = format!("{AGENTS}/{id}/token");

    let reply = world
        .call("POST", &token_path, &world.member, Some(json!({})))
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    let reply = world
        .call(
            "POST",
            &token_path,
            &world.admin,
            Some(json!({ "expires_in_days": 30 })),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
    let second = reply.json()["token"].as_str().expect("a token").to_owned();
    let old = world.call("GET", "/api/v1/tickets", &first, None).await;
    assert_eq!(old.status, StatusCode::UNAUTHORIZED);
    let new = world.call("GET", "/api/v1/tickets", &second, None).await;
    assert_eq!(new.status, StatusCode::OK);

    let reply = world.call("DELETE", &token_path, &world.member, None).await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    let reply = world.call("DELETE", &token_path, &world.admin, None).await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    let revoked = world.call("GET", "/api/v1/tickets", &second, None).await;
    assert_eq!(revoked.status, StatusCode::UNAUTHORIZED);
    let list = world.call("GET", AGENTS, &world.admin, None).await.json();
    assert_eq!(list["items"][0]["token"], Value::Null);

    // Turned off, it loses its token and gets no new one until it is on again.
    let third = world
        .call("POST", &token_path, &world.admin, Some(json!({})))
        .await
        .json()["token"]
        .as_str()
        .expect("a token")
        .to_owned();
    let path = format!("{AGENTS}/{id}");
    let reply = world
        .call(
            "PATCH",
            &path,
            &world.member,
            Some(json!({ "is_active": false })),
        )
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    let reply = world
        .call(
            "PATCH",
            &path,
            &world.admin,
            Some(json!({ "is_active": false })),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let off = world.call("GET", "/api/v1/tickets", &third, None).await;
    assert_eq!(off.status, StatusCode::UNAUTHORIZED);
    let reply = world
        .call("POST", &token_path, &world.admin, Some(json!({})))
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT, "{}", reply.text());
    let reply = world
        .call(
            "PATCH",
            &path,
            &world.admin,
            Some(json!({ "is_active": true, "autonomy": "delegated", "name": "Tickets" })),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    assert_eq!(reply.json()["autonomy"], "delegated");
    assert_eq!(reply.json()["name"], "Tickets");

    let reply = world
        .call(
            "PATCH",
            &format!("{AGENTS}/{}", world.member_id),
            &world.admin,
            Some(json!({ "name": "X" })),
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::NOT_FOUND,
        "a person is not an agent"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn only_the_agent_that_holds_a_ticket_publishes_with_a_token(pool: PgPool) {
    let world = World::new(pool).await;
    let (agent_id, agent) = world.agent("all").await;

    // Before it holds the ticket, its reply is a draft, and it may neither ask to publish nor send a draft.
    let draft = world.reply(&agent, None).await;
    assert_eq!(draft.status, StatusCode::CREATED, "{}", draft.text());
    assert_eq!(draft.json()["state"], "draft");
    let draft_id = draft.json()["id"].as_str().expect("an id").to_owned();
    let refused = world.reply(&agent, Some(false)).await;
    assert_eq!(
        refused.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        refused.text()
    );
    let send = format!("{}/{draft_id}/send", world.messages());
    let reply = world.call("POST", &send, &agent, None).await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN, "{}", reply.text());

    // Holding it, it publishes, and the client sees the author named as an agent.
    let reply = world.assign(&agent, json!(agent_id)).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let sent = world.reply(&agent, None).await;
    assert_eq!(sent.status, StatusCode::CREATED, "{}", sent.text());
    assert_eq!(sent.json()["state"], "sent");
    assert_eq!(sent.json()["author_is_agent"], true);
    let reply = world.call("POST", &send, &agent, None).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let detail = world
        .call("GET", &world.ticket(), &world.client, None)
        .await
        .json();
    let thread = detail["messages"].as_array().expect("messages");
    assert_eq!(thread.len(), 2);
    assert!(
        thread
            .iter()
            .all(|message| message["author_is_agent"] == true)
    );

    // A member's token never publishes, even on a ticket the member holds; the member's session does.
    let member_token = work::personal_token(&world.pool, world.member_id).await;
    let reply = world.assign(&agent, json!(world.member_id)).await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "the agent hands the ticket over: {}",
        reply.text()
    );
    let refused = world.reply(&member_token, Some(false)).await;
    assert_eq!(
        refused.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        refused.text()
    );
    let draft = world.reply(&member_token, None).await;
    assert_eq!(draft.json()["state"], "draft");
    let person = world.reply(&world.member, None).await;
    assert_eq!(person.json()["state"], "sent");
    assert_eq!(person.json()["author_is_agent"], false);

    // Handed over, the agent publishes no more.
    let refused = world.reply(&agent, Some(false)).await;
    assert_eq!(
        refused.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        refused.text()
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn an_agent_takes_only_what_its_autonomy_allows(pool: PgPool) {
    let world = World::new(pool).await;
    let (all_id, all) = world.agent("all").await;
    let reply = world
        .call(
            "POST",
            AGENTS,
            &world.admin,
            Some(json!({ "name": "Careful agent", "autonomy": "delegated" })),
        )
        .await;
    let answer = reply.json();
    let delegated_id = answer["agent"]["id"].as_str().expect("an id").to_owned();
    let delegated = answer["token"].as_str().expect("a token").to_owned();

    // A delegated agent does not take a free ticket; a person delegates it.
    let reply = world.assign(&delegated, json!(delegated_id)).await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        reply.text()
    );
    let reply = world.assign(&world.member, json!(delegated_id)).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let sent = world.reply(&delegated, Some(false)).await;
    assert_eq!(sent.status, StatusCode::CREATED, "{}", sent.text());

    // Another agent never takes a ticket that someone holds, nor gives one away.
    let reply = world.assign(&all, json!(all_id)).await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        reply.text()
    );
    let reply = world.assign(&all, Value::Null).await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        reply.text()
    );

    // The holder lets it go; then the other agent may take it, and people may always reassign.
    let reply = world.assign(&delegated, Value::Null).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let reply = world.assign(&all, json!(world.member_id)).await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "an agent gives only what it holds: {}",
        reply.text()
    );
    let reply = world.assign(&all, json!(all_id)).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let reply = world.assign(&world.member, json!(world.member_id)).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
}

#[sqlx::test(migrations = "./migrations")]
async fn an_agent_keeps_the_ai_consent_of_clients(pool: PgPool) {
    let world = World::new(pool).await;
    let (agent_id, agent) = world.agent("all").await;
    tickets::set_ai_consent(&world.pool, world.client_id, false).await;
    let reply = world.assign(&agent, json!(agent_id)).await;
    assert_eq!(reply.status, StatusCode::CONFLICT, "{}", reply.text());
    let reply = world.reply(&agent, None).await;
    assert_eq!(reply.status, StatusCode::CONFLICT, "{}", reply.text());
}

#[sqlx::test(migrations = "./migrations")]
async fn the_reply_tool_publishes_only_for_the_holding_agent(pool: PgPool) {
    let world = World::new(pool).await;
    let (agent_id, agent) = world.agent("all").await;
    let member_token = work::personal_token(&world.pool, world.member_id).await;
    let args = json!({ "key": world.key, "body": "Fixed; please try again." });

    let result = mcp::call(&world.app, &agent, "reply_to_ticket", args.clone()).await;
    assert!(!mcp::failed(&result), "{result}");
    assert_eq!(mcp::data(&result)["state"], "draft");

    let result = mcp::call(
        &world.app,
        &agent,
        "update_ticket",
        json!({ "key": world.key, "assignee": "me" }),
    )
    .await;
    assert!(!mcp::failed(&result), "{result}");
    let result = mcp::call(&world.app, &agent, "reply_to_ticket", args.clone()).await;
    assert!(!mcp::failed(&result), "{result}");
    assert_eq!(mcp::data(&result)["state"], "sent");
    assert!(
        mcp::data(&result)["next_step"]
            .as_str()
            .expect("a step")
            .starts_with("Published")
    );

    let result = mcp::call(&world.app, &member_token, "reply_to_ticket", args).await;
    assert_eq!(mcp::data(&result)["state"], "draft");
    let ticket = tickets::id_of(&world.pool, &world.key).await;
    let holder: Option<Uuid> = sqlx::query_scalar("SELECT assignee_id FROM tickets WHERE id = $1")
        .bind(ticket)
        .fetch_one(&world.pool)
        .await
        .expect("the ticket");
    assert_eq!(holder.map(|id| id.to_string()), Some(agent_id));
}

#[sqlx::test(migrations = "./migrations")]
async fn an_agent_hands_its_ticket_to_the_person_in_charge_of_the_project(pool: PgPool) {
    let world = World::new(pool).await;
    let (_, agent) = world.agent("all").await;
    let update = |args: Value| {
        let mut args = args;
        args["key"] = json!(world.key);
        mcp::call(&world.app, &agent, "update_ticket", args)
    };
    let result = update(json!({ "assignee": "me" })).await;
    assert!(!mcp::failed(&result), "{result}");

    let result = update(json!({ "assignee": "lead" })).await;
    assert!(mcp::failed(&result), "{result}");
    assert!(result.to_string().contains("no project"), "{result}");

    work::project(&world.app, &world.admin, "WEB", Some(world.client_id)).await;
    let result = update(json!({ "project": "WEB", "assignee": "lead" })).await;
    assert!(mcp::failed(&result), "{result}");
    assert!(result.to_string().contains("nobody in charge"), "{result}");

    let reply = world
        .call(
            "PATCH",
            "/api/v1/projects/WEB",
            &world.admin,
            Some(json!({ "lead_id": world.member_id })),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let result = update(json!({ "project": "WEB" })).await;
    assert!(!mcp::failed(&result), "{result}");
    let result = update(json!({ "assignee": "lead" })).await;
    assert!(!mcp::failed(&result), "{result}");
    let holder: Option<Uuid> = sqlx::query_scalar("SELECT assignee_id FROM tickets WHERE id = $1")
        .bind(tickets::id_of(&world.pool, &world.key).await)
        .fetch_one(&world.pool)
        .await
        .expect("the ticket");
    assert_eq!(holder, Some(world.member_id));

    // It gave the ticket away, so it no longer decides who holds it.
    let result = update(json!({ "assignee": "none" })).await;
    assert!(mcp::failed(&result), "{result}");
}

#[sqlx::test(migrations = "./migrations")]
async fn an_agent_that_writes_drafts_publishes_nothing(pool: PgPool) {
    let world = World::new(pool).await;
    let (id, token) = world.agent("all").await;
    world.assign(&token, json!(id)).await;
    let uri = format!("{AGENTS}/{id}");
    let set = json!({ "replies": "draft" });
    let reply = world.call("PATCH", &uri, &world.admin, Some(set)).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    assert_eq!(reply.json()["replies"], "draft");

    let refused = world.reply(&token, Some(false)).await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    let draft = world.reply(&token, None).await;
    assert_eq!(draft.status, StatusCode::CREATED, "{}", draft.text());
    let draft = draft.json();
    assert_eq!(draft["state"], "draft");
    let send = format!(
        "{}/{}/send",
        world.messages(),
        draft["id"].as_str().expect("an id")
    );
    let reply = world.call("POST", &send, &token, None).await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    let reply = world.call("POST", &send, &world.member, None).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
}

#[sqlx::test(migrations = "./migrations")]
async fn an_agent_sees_only_its_scope(pool: PgPool) {
    let world = World::new(pool).await;
    let other = seed::client(&world.pool, "Globex", "globex").await;
    let (id, token) = world.agent("all").await;
    let listed = || async {
        let uri = "/api/v1/tickets";
        world.call("GET", uri, &token, None).await.json()["total"].clone()
    };
    assert_eq!(listed().await, 1);
    let uri = format!("{AGENTS}/{id}");
    for (scope, status, total) in [
        (json!({ "all": false }), StatusCode::UNPROCESSABLE_ENTITY, 1),
        (
            json!({ "all": false, "clients": [other] }),
            StatusCode::OK,
            0,
        ),
        (
            json!({ "all": false, "clients": [world.client_id] }),
            StatusCode::OK,
            1,
        ),
    ] {
        let body = json!({ "scope": scope });
        let reply = world.call("PATCH", &uri, &world.admin, Some(body)).await;
        assert_eq!(reply.status, status, "{}", reply.text());
        assert_eq!(listed().await, total);
    }
    let agents = world.call("GET", AGENTS, &world.admin, None).await.json();
    assert_eq!(agents["items"][0]["scope"]["clients"][0]["name"], "Acme");
}

#[sqlx::test(migrations = "./migrations")]
async fn only_somebody_who_may_authorize_releases_lets_an_agent_release_alone(pool: PgPool) {
    let world = World::new(pool).await;
    let (id, _) = world.agent("all").await;
    sqlx::query(
        "INSERT INTO profiles (id, name, permissions) SELECT $1, 'Integrator', array_append(permissions, 'integrations_manage') \
         FROM profiles WHERE builtin = 'member'",
    )
    .bind(Uuid::from_u128(77))
    .execute(&world.pool)
    .await
    .expect("a profile");
    sqlx::query("UPDATE users SET profile_id = $2 WHERE id = $1")
        .bind(world.member_id)
        .bind(Uuid::from_u128(77))
        .execute(&world.pool)
        .await
        .expect("the profile of the member");
    let uri = format!("{AGENTS}/{id}");
    for (token, releases, status) in [
        (&world.member, "alone", StatusCode::UNPROCESSABLE_ENTITY),
        (&world.member, "never", StatusCode::OK),
        (&world.admin, "alone", StatusCode::OK),
        (&world.member, "alone", StatusCode::OK),
        (&world.member, "confirm", StatusCode::OK),
    ] {
        let body = json!({ "releases": releases });
        let reply = world.call("PATCH", &uri, token, Some(body)).await;
        assert_eq!(reply.status, status, "{releases}: {}", reply.text());
    }
    let body = json!({ "name": "Other", "autonomy": "all", "releases": "alone" });
    let reply = world.call("POST", AGENTS, &world.member, Some(body)).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
}
