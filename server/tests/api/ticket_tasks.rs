//! Ticket to task over HTTP (milestone M3-B): staff make tasks from a ticket, a task carries its ticket's key, a new ticket becomes
//! triaged when its first task is made, several tasks link to one ticket and their minutes add up on the ticket, a client never
//! sees a linked task, and the refusals follow the ticket rules (not found, forbidden, validation, conflict).

use axum::{Router, http::StatusCode};
use chrono::Utc;
use serde_json::{Value, json};
use sqlx::PgPool;
use taskel_server::domain::common::{UserKind, UserRole};

use uuid::Uuid;

use crate::common::{Reply, app, mcp, seed, tickets, work};

/// The callers of the tests: staff (an admin and a member), a client admin and a client user of Acme, and a client admin of
/// Globex. The projects are ACM (Acme) and INT (internal).
struct World {
    app: Router,
    pool: PgPool,
    admin: String,
    member: String,
    acme_admin: String,
    globex_admin: String,
}

impl World {
    async fn new(pool: PgPool) -> Self {
        let admin_id = seed::bare_user(
            &pool,
            "admin@taskel.test",
            UserKind::Staff,
            UserRole::Admin,
            None,
        )
        .await;
        let member_id = seed::bare_user(
            &pool,
            "member@taskel.test",
            UserKind::Staff,
            UserRole::Member,
            None,
        )
        .await;
        let acme = seed::client(&pool, "Acme", "acme").await;
        let globex = seed::client(&pool, "Globex", "globex").await;
        let acme_admin_id = seed::bare_user(
            &pool,
            "admin@acme.test",
            UserKind::Client,
            UserRole::ClientAdmin,
            Some(acme),
        )
        .await;
        let globex_admin_id = seed::bare_user(
            &pool,
            "admin@globex.test",
            UserKind::Client,
            UserRole::ClientAdmin,
            Some(globex),
        )
        .await;
        let app = app(pool.clone());
        let admin = seed::session_for(&pool, admin_id).await;
        work::project(&app, &admin, "ACM", Some(acme)).await;
        work::project(&app, &admin, "INT", None).await;
        Self {
            app,
            admin,
            member: seed::session_for(&pool, member_id).await,
            acme_admin: seed::session_for(&pool, acme_admin_id).await,
            globex_admin: seed::session_for(&pool, globex_admin_id).await,
            pool,
        }
    }

    /// A ticket of Acme, filed by the Acme admin. Returns its key.
    async fn ticket(&self, title: &str) -> String {
        tickets::key(&tickets::create(&self.app, &self.acme_admin, tickets::bug(title)).await)
    }

    /// The detail of a ticket as `token` sees it.
    async fn detail(&self, token: &str, key: &str) -> Value {
        let reply = work::call(
            &self.app,
            "GET",
            &format!("/api/v1/tickets/{key}"),
            Some(token),
            None,
        )
        .await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
        reply.json()
    }

    /// Asks `POST /tickets/{key}/tasks` as `token`.
    async fn make_task(&self, token: &str, key: &str, body: Value) -> Reply {
        work::call(
            &self.app,
            "POST",
            &format!("/api/v1/tickets/{key}/tasks"),
            Some(token),
            Some(body),
        )
        .await
    }

    /// The actions of the activity rows of a ticket, oldest first.
    async fn actions(&self, key: &str) -> Vec<String> {
        let id = tickets::id_of(&self.pool, key).await;
        let reply = work::call(
            &self.app,
            "GET",
            &format!("/api/v1/activity?entity_type=ticket&entity_id={id}&limit=200"),
            Some(&self.admin),
            None,
        )
        .await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
        let mut rows: Vec<Value> = reply.json()["items"].as_array().expect("items").clone();
        rows.reverse();
        rows.iter()
            .map(|row| row["action"].as_str().expect("an action").to_owned())
            .collect()
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn staff_make_a_task_from_a_new_ticket_and_the_ticket_becomes_triaged(pool: PgPool) {
    let w = World::new(pool.clone()).await;
    let key = w.ticket("Login loops").await;

    // The task needs its own title: the ticket's title is the client's text, and it is never copied (security review).
    let untitled = w
        .make_task(&w.member, &key, json!({ "project": "ACM" }))
        .await;
    assert_eq!(
        untitled.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        untitled.text()
    );
    assert!(untitled.json()["error"]["fields"]["title"].is_string());

    let reply = w
        .make_task(
            &w.member,
            &key,
            json!({ "project": "ACM", "title": "Fix the login loop" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
    let task = reply.json();
    assert_eq!(task["key"], "ACM-1");
    assert_eq!(task["title"], "Fix the login loop");
    assert_eq!(task["ticket_key"], key.as_str());
    assert_eq!(task["status"], "todo");

    let staff = w.detail(&w.member, &key).await;
    assert_eq!(
        staff["status"], "triaged",
        "a new ticket is triaged by its first task"
    );
    assert_eq!(staff["linked_tasks"][0]["key"], "ACM-1");
    assert_eq!(staff["linked_tasks"][0]["title"], "Fix the login loop");

    let shown = work::call(&w.app, "GET", "/api/v1/tasks/ACM-1", Some(&w.member), None).await;
    assert_eq!(shown.status, StatusCode::OK);
    assert_eq!(shown.json()["ticket_key"], key.as_str());

    let client = w.detail(&w.acme_admin, &key).await;
    assert_eq!(
        client["status"], "triaged",
        "the status is one a client sees"
    );
    assert!(
        client.get("linked_tasks").is_none(),
        "a client never sees a linked task"
    );
    assert!(client.get("logged_minutes").is_none());
    assert!(!client.to_string().contains("ACM-1"), "{client}");

    let actions = w.actions(&key).await;
    assert!(
        actions.contains(&"ticket.task_created".to_owned()),
        "{actions:?}"
    );
    assert!(
        actions.contains(&"ticket.updated".to_owned()),
        "the triage is logged: {actions:?}"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn several_tasks_link_to_one_ticket_and_their_minutes_add_up_on_it(pool: PgPool) {
    let w = World::new(pool).await;
    let key = w.ticket("Several tasks").await;

    let first = w
        .make_task(
            &w.member,
            &key,
            json!({ "project": "ACM", "title": "Check the form" }),
        )
        .await;
    assert_eq!(first.status, StatusCode::CREATED, "{}", first.text());
    let second = w
        .make_task(
            &w.admin,
            &key,
            json!({ "project": "ACM", "title": "Write the fix", "description": "For the developer." }),
        )
        .await;
    assert_eq!(second.status, StatusCode::CREATED, "{}", second.text());
    assert_eq!(second.json()["key"], "ACM-2");

    let today = Utc::now().date_naive().to_string();
    let logged = work::call(
        &w.app,
        "POST",
        "/api/v1/time-entries",
        Some(&w.member),
        Some(json!({ "task": "ACM-1", "date": today, "minutes": 45 })),
    )
    .await;
    assert_eq!(logged.status, StatusCode::CREATED, "{}", logged.text());

    let staff = w.detail(&w.member, &key).await;
    assert_eq!(staff["status"], "triaged");
    let linked = staff["linked_tasks"].as_array().expect("linked tasks");
    assert_eq!(linked.len(), 2);
    assert_eq!(linked[0]["title"], "Check the form");
    assert_eq!(
        linked[0]["logged_minutes"], 45,
        "a finished entry counts its minutes"
    );
    assert_eq!(linked[1]["title"], "Write the fix");
    assert_eq!(linked[1]["logged_minutes"], 0);
    assert_eq!(
        staff["logged_minutes"], 45,
        "the minutes add up on the ticket"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_closed_ticket_keeps_its_status_when_a_task_is_made(pool: PgPool) {
    let w = World::new(pool).await;
    let key = w.ticket("Closed already").await;
    let closed = work::call(
        &w.app,
        "PATCH",
        &format!("/api/v1/tickets/{key}"),
        Some(&w.admin),
        Some(json!({ "status": "closed" })),
    )
    .await;
    assert_eq!(closed.status, StatusCode::OK, "{}", closed.text());

    let reply = w
        .make_task(
            &w.member,
            &key,
            json!({ "project": "ACM", "title": "Check the closed one" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
    assert_eq!(w.detail(&w.member, &key).await["status"], "closed");
}

#[sqlx::test(migrations = "./migrations")]
async fn the_refusals_follow_the_ticket_rules(pool: PgPool) {
    let w = World::new(pool.clone()).await;
    let key = w.ticket("Refusals").await;

    let client = w
        .make_task(&w.acme_admin, &key, json!({ "project": "ACM" }))
        .await;
    assert_eq!(
        client.status,
        StatusCode::FORBIDDEN,
        "a client sees the ticket but may not make tasks"
    );
    let other = w
        .make_task(&w.globex_admin, &key, json!({ "project": "ACM" }))
        .await;
    assert_eq!(
        other.status,
        StatusCode::NOT_FOUND,
        "another client's ticket is not found"
    );
    let unknown = w
        .make_task(&w.member, "TK-99999", json!({ "project": "ACM" }))
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    let malformed = w
        .make_task(&w.member, "ACM-1", json!({ "project": "ACM" }))
        .await;
    assert_eq!(malformed.status, StatusCode::NOT_FOUND);

    let missing = w
        .make_task(
            &w.member,
            &key,
            json!({ "project": "NOPE", "title": "Check the form" }),
        )
        .await;
    assert_eq!(
        missing.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        missing.text()
    );
    assert!(missing.json()["error"]["fields"]["project"].is_string());
    let bad_key = w
        .make_task(&w.member, &key, json!({ "project": "x" }))
        .await;
    assert!(bad_key.json()["error"]["fields"]["project"].is_string());
    let blank = w
        .make_task(&w.member, &key, json!({ "project": "ACM", "title": "   " }))
        .await;
    assert_eq!(
        blank.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        blank.text()
    );
    assert!(blank.json()["error"]["fields"]["title"].is_string());
    let unknown_field = w
        .make_task(&w.member, &key, json!({ "project": "ACM", "estimate": 3 }))
        .await;
    assert_eq!(
        unknown_field.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        unknown_field.text()
    );

    let archived = work::call(
        &w.app,
        "PATCH",
        "/api/v1/projects/ACM",
        Some(&w.admin),
        Some(json!({ "is_archived": true })),
    )
    .await;
    assert_eq!(archived.status, StatusCode::OK, "{}", archived.text());
    let refused = w
        .make_task(
            &w.member,
            &key,
            json!({ "project": "ACM", "title": "Check the form" }),
        )
        .await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text());

    let no_task: i64 = sqlx::query_scalar("SELECT count(*) FROM tasks WHERE ticket_id IS NOT NULL")
        .fetch_one(&pool)
        .await
        .expect("a count");
    assert_eq!(no_task, 0, "a refused request makes no task");
    assert_eq!(
        w.detail(&w.member, &key).await["status"],
        "new",
        "and no status change"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_task_list_carries_the_ticket_key_only_on_linked_tasks(pool: PgPool) {
    let w = World::new(pool).await;
    let key = w.ticket("Listed").await;
    let linked = w
        .make_task(
            &w.member,
            &key,
            json!({ "project": "ACM", "title": "Linked task" }),
        )
        .await;
    assert_eq!(linked.status, StatusCode::CREATED, "{}", linked.text());
    let plain = work::task(&w.app, &w.member, "ACM", "Not linked").await;
    assert_eq!(plain["ticket_key"], Value::Null);

    let list = work::call(&w.app, "GET", "/api/v1/tasks", Some(&w.member), None).await;
    assert_eq!(list.status, StatusCode::OK, "{}", list.text());
    let items = list.json()["items"].as_array().expect("items").clone();
    let find = |key: &str| {
        items
            .iter()
            .find(|item| item["key"] == key)
            .expect("the task is listed")
            .clone()
    };
    assert_eq!(find("ACM-1")["ticket_key"], key.as_str());
    assert!(find("ACM-2")["ticket_key"].is_null());
}

#[sqlx::test(migrations = "./migrations")]
async fn a_task_from_a_ticket_never_takes_the_ticket_title(pool: PgPool) {
    let w = World::new(pool.clone()).await;
    let key = w.ticket("The client's own words").await;

    // The ticket's title is a client's text, so neither a missing title nor a null one falls back to it (security review).
    for body in [
        json!({ "project": "ACM" }),
        json!({ "project": "ACM", "title": null }),
        json!({ "project": "ACM", "title": "" }),
    ] {
        let refused = w.make_task(&w.member, &key, body.clone()).await;
        assert_eq!(
            refused.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{body}: {}",
            refused.text()
        );
        assert!(
            refused.json()["error"]["fields"]["title"].is_string(),
            "{body}: the title is named"
        );
    }

    let tasks: i64 = sqlx::query_scalar("SELECT count(*) FROM tasks WHERE ticket_id IS NOT NULL")
        .fetch_one(&pool)
        .await
        .expect("a count");
    assert_eq!(tasks, 0, "a refused request makes no task");
    assert_eq!(
        w.detail(&w.member, &key).await["status"],
        "new",
        "and the ticket keeps its status"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn an_ai_facing_call_gets_no_ticket_key_of_a_client_without_consent(pool: PgPool) {
    // Milestone M6-0S, item 7: a personal token is AI-facing, so a task linked to a ticket of a client without AI consent answers a
    // `null` ticket key over REST and in the MCP detail (`get_task`). The MCP search rows carry no ticket key at all. A session still
    // sees the key, and so does a personal token once the client has consented.
    let w = World::new(pool.clone()).await;
    let key = w.ticket("Linked without consent").await;
    let made = w
        .make_task(
            &w.member,
            &key,
            json!({ "project": "ACM", "title": "Linked without consent" }),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.text());
    let member = seed::actor(&pool, &w.member).await.user_id;
    let token = work::personal_token(&pool, member).await;

    let shown = work::call(&w.app, "GET", "/api/v1/tasks/ACM-1", Some(&token), None).await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.text());
    assert_eq!(shown.json()["ticket_key"], Value::Null, "{}", shown.text());
    let listed = work::call(&w.app, "GET", "/api/v1/tasks", Some(&token), None).await;
    let row = listed.json()["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["key"] == "ACM-1")
        .cloned()
        .expect("the task is listed");
    assert_eq!(row["ticket_key"], Value::Null, "{}", listed.text());
    let through_mcp = mcp::call(&w.app, &token, "get_task", json!({ "key": "ACM-1" })).await;
    assert!(!mcp::failed(&through_mcp), "{through_mcp}");
    assert_eq!(
        mcp::data(&through_mcp)["ticket_key"],
        Value::Null,
        "{through_mcp}"
    );

    let session = work::call(&w.app, "GET", "/api/v1/tasks/ACM-1", Some(&w.member), None).await;
    assert_eq!(session.status, StatusCode::OK, "{}", session.text());
    assert_eq!(session.json()["ticket_key"], key.as_str());

    let acme: Uuid = sqlx::query_scalar("SELECT id FROM clients WHERE slug = 'acme'")
        .fetch_one(&pool)
        .await
        .expect("the client");
    tickets::set_ai_consent(&pool, acme, true).await;
    let consented = work::call(&w.app, "GET", "/api/v1/tasks/ACM-1", Some(&token), None).await;
    assert_eq!(consented.status, StatusCode::OK, "{}", consented.text());
    assert_eq!(consented.json()["ticket_key"], key.as_str());
}
