//! Integration tests of the webhooks (docs/webhooks.md): who may manage them, what each change reports, what a payload never
//! holds, the signature a receiver checks, the retries, and the changes that must not be reported.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU16, Ordering},
};

use axum::{
    Router,
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use chrono::{Duration, Utc};
use serde_json::{Value, json};
use sqlx::PgPool;
use taskel_server::{
    AppState, build_app,
    domain::common::UserRole,
    webhooks::{Sender, sign},
};
use uuid::Uuid;

use crate::common::{config_with, seed, tickets, work};

const HOOKS: &str = "/api/v1/admin/webhooks";

/// A receiver on this machine that keeps what it gets and answers with a status the test sets.
#[derive(Clone)]
struct Receiver {
    origin: String,
    status: Arc<AtomicU16>,
    calls: Arc<Mutex<Vec<(HeaderMap, String)>>>,
}

impl Receiver {
    async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a free port");
        let receiver = Self {
            origin: format!("http://{}", listener.local_addr().expect("the address")),
            status: Arc::new(AtomicU16::new(204)),
            calls: Arc::default(),
        };
        let app = Router::new()
            .route("/hook", post(Self::take))
            .with_state(receiver.clone());
        tokio::spawn(async move { axum::serve(listener, app).await });
        receiver
    }

    async fn take(State(this): State<Self>, headers: HeaderMap, body: Bytes) -> StatusCode {
        let body = String::from_utf8(body.to_vec()).expect("text");
        this.calls.lock().expect("the calls").push((headers, body));
        StatusCode::from_u16(this.status.load(Ordering::SeqCst)).expect("a status")
    }

    fn calls(&self) -> Vec<(HeaderMap, String)> {
        self.calls.lock().expect("the calls").clone()
    }

    /// The payloads received since the last call of this function.
    fn take_payloads(&self) -> Vec<Value> {
        std::mem::take(&mut *self.calls.lock().expect("the calls"))
            .into_iter()
            .map(|(_, body)| serde_json::from_str(&body).expect("JSON"))
            .collect()
    }
}

/// A server, a receiver it may call, an administrator, and a client with one user.
struct World {
    pool: PgPool,
    state: AppState,
    app: Router,
    receiver: Receiver,
    sender: Sender,
    admin_id: Uuid,
    admin: String,
    client_id: Uuid,
    client: String,
}

impl World {
    async fn new(pool: PgPool) -> Self {
        let receiver = Receiver::start().await;
        let config = config_with(&[("TASKEL_WEBHOOK_PRIVATE_ORIGINS", &receiver.origin)]);
        let state = AppState::new(pool.clone(), config);
        let admin_id = seed::staff(&pool, "owner@example.test", UserRole::Admin).await;
        let admin = seed::session_for(&pool, admin_id).await;
        let client_id = seed::client(&pool, "Acme", "acme").await;
        let user = seed::client_user(&pool, client_id, "ana@acme.test", UserRole::ClientUser).await;
        let client = seed::session_for(&pool, user).await;
        Self {
            app: build_app(state.clone()),
            sender: Sender::new().expect("the HTTP client"),
            state,
            pool,
            receiver,
            admin_id,
            admin,
            client_id,
            client,
        }
    }

    fn body(&self, label: &str, events: Value) -> Value {
        json!({ "label": label, "url": format!("{}/hook", self.receiver.origin), "events": events, "for_ai": false })
    }

    /// Creates a webhook and answers its id and its secret.
    async fn hook(&self, body: Value) -> (String, String) {
        let reply = work::call(&self.app, "POST", HOOKS, Some(&self.admin), Some(body)).await;
        assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
        let answer = reply.json();
        let text = |value: &Value| value.as_str().expect("text").to_owned();
        (text(&answer["webhook"]["id"]), text(&answer["secret"]))
    }

    async fn call(&self, method: &str, uri: &str, token: &str, body: Option<Value>) -> Value {
        let reply = work::call(&self.app, method, uri, Some(token), body).await;
        assert!(
            reply.status.is_success(),
            "{method} {uri}: {}",
            reply.text()
        );
        if reply.body.is_empty() {
            Value::Null
        } else {
            reply.json()
        }
    }

    async fn send(&self) -> usize {
        self.sender
            .send_due(&self.state, Utc::now())
            .await
            .expect("the deliveries are sent")
    }

    async fn deliveries(&self, hook: &str) -> Vec<Value> {
        self.call(
            "GET",
            &format!("{HOOKS}/{hook}/deliveries"),
            &self.admin,
            None,
        )
        .await["items"]
            .as_array()
            .expect("a list")
            .clone()
    }
}

fn types(payloads: &[Value]) -> Vec<&str> {
    payloads
        .iter()
        .map(|payload| payload["type"].as_str().expect("a type"))
        .collect()
}

#[sqlx::test]
async fn only_an_administrator_with_a_session_manages_webhooks(pool: PgPool) {
    let world = World::new(pool).await;
    let (hook, _) = world
        .hook(world.body("Main", json!(["ticket.created"])))
        .await;
    let member = seed::staff(&world.pool, "member@example.test", UserRole::Member).await;
    let refused = [
        seed::session_for(&world.pool, member).await,
        work::personal_token(&world.pool, world.admin_id).await,
        world.client.clone(),
    ];
    let one = format!("{HOOKS}/{hook}");
    let resend = format!("{one}/deliveries/{}/resend", Uuid::now_v7());
    let deliveries = format!("{one}/deliveries");
    let routes = [
        ("GET", HOOKS, None),
        (
            "POST",
            HOOKS,
            Some(world.body("Other", json!(["ticket.created"]))),
        ),
        ("PATCH", one.as_str(), Some(json!({ "enabled": false }))),
        ("DELETE", one.as_str(), None),
        ("GET", deliveries.as_str(), None),
        ("POST", resend.as_str(), None),
    ];
    for (method, uri, body) in routes {
        for token in &refused {
            let reply = work::call(&world.app, method, uri, Some(token), body.clone()).await;
            assert_eq!(reply.status, StatusCode::FORBIDDEN, "{method} {uri}");
        }
        let reply = work::call(&world.app, method, uri, None, body).await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{method} {uri}");
    }

    let log = work::call(
        &world.app,
        "GET",
        "/api/v1/activity?entity_type=webhook",
        Some(&refused[0]),
        None,
    )
    .await;
    assert_eq!(log.json()["total"], 0, "a member reads no row of a webhook");
}

#[sqlx::test]
async fn the_secret_is_answered_once_and_kept_sealed(pool: PgPool) {
    let world = World::new(pool).await;
    let (_, secret) = world
        .hook(world.body("Main", json!(["ticket.created"])))
        .await;
    assert!(secret.starts_with("whsec_"));

    let list = world
        .call("GET", HOOKS, &world.admin, None)
        .await
        .to_string();
    assert!(
        !list.contains(&secret) && !list.contains("secret"),
        "{list}"
    );
    let log = world
        .call(
            "GET",
            "/api/v1/activity?entity_type=webhook",
            &world.admin,
            None,
        )
        .await;
    assert_eq!(log["total"], 1);
    assert!(!log.to_string().contains(&secret));
    assert!(
        !log.to_string().contains("/hook"),
        "the address stays out of the log"
    );
    let stored: Vec<u8> = sqlx::query_scalar("SELECT secret_ciphertext FROM webhooks")
        .fetch_one(&world.pool)
        .await
        .expect("the row");
    assert!(!String::from_utf8_lossy(&stored).contains(&secret));
}

#[sqlx::test]
async fn a_bad_webhook_is_refused(pool: PgPool) {
    let world = World::new(pool).await;
    let client_user: Uuid = sqlx::query_scalar("SELECT id FROM users WHERE kind = 'client'")
        .fetch_one(&world.pool)
        .await
        .expect("the client user");
    let good = world.body("Main", json!(["ticket.created"]));
    for (field, value) in [
        ("url", json!("http://hooks.example.com/")),
        ("url", json!("https://10.0.0.1/")),
        ("events", json!([])),
        ("label", json!("  ")),
        ("account_id", json!(client_user)),
    ] {
        let mut body = good.clone();
        body[field] = value;
        let reply = work::call(&world.app, "POST", HOOKS, Some(&world.admin), Some(body)).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{field}");
        assert!(
            reply.json()["error"]["fields"][field].is_string(),
            "{field}"
        );
    }
    world.hook(good.clone()).await;
    let twice = work::call(&world.app, "POST", HOOKS, Some(&world.admin), Some(good)).await;
    assert_eq!(twice.status, StatusCode::CONFLICT);
}

#[sqlx::test]
async fn a_ticket_reports_its_changes_signed_and_without_any_text(pool: PgPool) {
    let world = World::new(pool).await;
    let (_, secret) = world
        .hook(world.body(
            "Main",
            json!([
                "ticket.created",
                "ticket.commented",
                "ticket.status_changed",
                "ticket.assigned",
                "ticket.solution_accepted",
                "ticket.solution_rejected",
                "ticket.release_authorized"
            ]),
        ))
        .await;

    let ticket = tickets::create(&world.app, &world.client, tickets::bug("Private title")).await;
    let key = tickets::key(&ticket);
    assert_eq!(world.send().await, 1);
    let calls = world.receiver.calls();
    let (headers, body) = &calls[0];
    let header = |name: &str| headers[name].to_str().expect("text").to_owned();
    let id: Uuid = header("webhook-id").parse().expect("an id");
    let at: i64 = header("webhook-timestamp").parse().expect("a time");
    assert_eq!(
        Some(header("webhook-signature")),
        sign(&secret, id, at, body),
        "the receiver can check the signature with the secret it was given"
    );
    let payload = &world.receiver.take_payloads()[0];
    assert_eq!(payload["type"], "ticket.created");
    assert_eq!(payload["ticket"], json!({ "key": key, "project": null }));
    assert_eq!(payload["actor"]["kind"], "client");
    assert!(!payload.to_string().contains("Private title"), "{payload}");

    let uri = format!("/api/v1/tickets/{key}");
    let messages = format!("{uri}/messages");
    let update = json!({ "status": "waiting_client", "assignee_id": world.admin_id });
    world.call("PATCH", &uri, &world.admin, Some(update)).await;
    let note = json!({ "body": "Private note", "visibility": "internal" });
    world
        .call("POST", &messages, &world.admin, Some(note))
        .await;
    let draft = json!({ "body": "Private draft", "visibility": "public", "draft": true });
    let draft = world
        .call("POST", &messages, &world.admin, Some(draft))
        .await;
    world.send().await;
    let payloads = world.receiver.take_payloads();
    let mut found = types(&payloads);
    found.sort_unstable();
    assert_eq!(
        found,
        ["ticket.assigned", "ticket.status_changed"],
        "no internal note and no draft"
    );

    let draft = draft["id"].as_str().expect("an id");
    world
        .call(
            "POST",
            &format!("{messages}/{draft}/send"),
            &world.admin,
            None,
        )
        .await;
    let reply = json!({ "body": "Private reply" });
    world
        .call("POST", &messages, &world.client, Some(reply))
        .await;
    world.send().await;
    let payloads = world.receiver.take_payloads();
    let mut found = types(&payloads);
    found.sort_unstable();
    assert_eq!(
        found,
        [
            "ticket.commented",
            "ticket.commented",
            "ticket.status_changed"
        ],
        "the sent draft, the client's reply, and the status the reply moved"
    );
    let moved = payloads
        .iter()
        .find(|payload| payload["type"] == "ticket.status_changed")
        .expect("the change of status");
    assert_eq!(
        moved["change"]["status"],
        json!({ "from": "waiting_client", "to": "in_progress" })
    );
    assert!(!json!(payloads).to_string().contains("Private"));

    // The client's answer to a version: its name goes in the payload, and what is still wrong does not (docs/solutions.md).
    for (verdict, event) in [
        (
            json!({ "verdict": "rejected", "body": "Private reason" }),
            "ticket.solution_rejected",
        ),
        (json!({ "verdict": "accepted" }), "ticket.solution_accepted"),
    ] {
        let offer = json!({
            "body": "Private offer",
            "visibility": "public",
            "solution": { "version": "8ab4908", "test_url": "https://test.example.test/Private" },
        });
        let offer = world
            .call("POST", &messages, &world.admin, Some(offer))
            .await;
        let message = offer["id"].as_str().expect("an id");
        world.send().await;
        world.receiver.take_payloads();
        let answer = format!("{uri}/solutions/{message}/answer");
        world
            .call("POST", &answer, &world.client, Some(verdict))
            .await;
        world.send().await;
        let payloads = world.receiver.take_payloads();
        let said = payloads
            .iter()
            .find(|payload| payload["type"] == event)
            .expect("the client's answer");
        let mut change = json!({ "message_id": message, "version": "8ab4908" });
        if event == "ticket.solution_accepted" {
            change["release"] = json!("authorized");
        }
        assert_eq!(said["change"], change);
        assert_eq!(said["actor"]["kind"], "client");
        assert!(!json!(payloads).to_string().contains("Private"));
    }
}

#[sqlx::test]
async fn a_task_reports_its_changes(pool: PgPool) {
    let world = World::new(pool).await;
    world
        .hook(world.body(
            "Main",
            json!(["task.created", "task.updated", "task.commented"]),
        ))
        .await;
    work::project(&world.app, &world.admin, "WEB", None).await;
    let task = work::task(&world.app, &world.admin, "WEB", "Private title").await;
    let uri = format!("/api/v1/tasks/{}", task["key"].as_str().expect("a key"));
    let update = json!({ "title": "Private too", "status": "done" });
    world.call("PATCH", &uri, &world.admin, Some(update)).await;
    let comment = json!({ "body": "Private comment" });
    world
        .call(
            "POST",
            &format!("{uri}/comments"),
            &world.admin,
            Some(comment),
        )
        .await;
    world.send().await;
    let payloads = world.receiver.take_payloads();
    let mut found = types(&payloads);
    found.sort_unstable();
    assert_eq!(found, ["task.commented", "task.created", "task.updated"]);
    for payload in &payloads {
        assert_eq!(
            payload["task"],
            json!({ "key": task["key"], "project": "WEB" })
        );
    }
    let updated = payloads
        .iter()
        .find(|payload| payload["type"] == "task.updated")
        .expect("the update");
    assert_eq!(updated["change"]["fields"], json!(["status", "title"]));
    assert_eq!(updated["change"]["status"]["to"], "done");
    assert!(!json!(payloads).to_string().contains("Private"));
}

#[sqlx::test]
async fn consent_the_own_account_and_the_switch_decide_what_is_reported(pool: PgPool) {
    let world = World::new(pool).await;
    let events = json!(["ticket.created", "ticket.commented"]);
    let mut for_ai = world.body("For an AI", events.clone());
    for_ai["for_ai"] = json!(true);
    let (for_ai, _) = world.hook(for_ai).await;
    let mut own = world.body("Own account", events.clone());
    own["account_id"] = json!(world.admin_id);
    let (own, _) = world.hook(own).await;
    let (off, _) = world.hook(world.body("Off", events)).await;
    let switch = json!({ "enabled": false });
    world
        .call(
            "PATCH",
            &format!("{HOOKS}/{off}"),
            &world.admin,
            Some(switch),
        )
        .await;

    let ticket = tickets::create(&world.app, &world.client, tickets::bug("One")).await;
    assert!(world.deliveries(&for_ai).await.is_empty(), "no AI consent");
    assert_eq!(world.deliveries(&own).await.len(), 1);

    tickets::set_ai_consent(&world.pool, world.client_id, true).await;
    let messages = format!("/api/v1/tickets/{}/messages", tickets::key(&ticket));
    let reply = json!({ "body": "Hello", "visibility": "public" });
    world
        .call("POST", &messages, &world.admin, Some(reply))
        .await;
    assert_eq!(world.deliveries(&for_ai).await.len(), 1);
    assert_eq!(
        world.deliveries(&own).await.len(),
        1,
        "its own comment is not sent back"
    );
    assert!(world.deliveries(&off).await.is_empty());
}

#[sqlx::test]
async fn a_failed_delivery_is_tried_again_and_a_person_can_send_it_once_more(pool: PgPool) {
    let world = World::new(pool).await;
    let (hook, _) = world
        .hook(world.body("Main", json!(["ticket.created"])))
        .await;
    tickets::create(&world.app, &world.client, tickets::bug("One")).await;
    world.receiver.status.store(500, Ordering::SeqCst);

    let mut now = Utc::now();
    for attempt in 1..=8 {
        let sent = world
            .sender
            .send_due(&world.state, now)
            .await
            .expect("sent");
        assert_eq!(sent, 1, "attempt {attempt}");
        let sent = world
            .sender
            .send_due(&world.state, now)
            .await
            .expect("sent");
        assert_eq!(sent, 0, "it waits before attempt {}", attempt + 1);
        now += Duration::hours(11);
    }
    let failed = &world.deliveries(&hook).await[0];
    assert_eq!(failed["state"], "failed");
    assert_eq!(failed["attempts"], 8);
    assert_eq!(failed["last_status"], 500);
    assert_eq!(failed["last_error"], "status");
    let ids = |calls: Vec<(HeaderMap, String)>| -> Vec<String> {
        let mut ids: Vec<String> = calls
            .iter()
            .map(|(headers, _)| headers["webhook-id"].to_str().expect("text").to_owned())
            .collect();
        ids.dedup();
        ids
    };
    assert_eq!(
        ids(world.receiver.calls()).len(),
        1,
        "one id in every attempt"
    );

    world.receiver.status.store(200, Ordering::SeqCst);
    let resend = format!(
        "{HOOKS}/{hook}/deliveries/{}/resend",
        failed["id"].as_str().expect("an id")
    );
    world.call("POST", &resend, &world.admin, None).await;
    let again = work::call(&world.app, "POST", &resend, Some(&world.admin), None).await;
    assert_eq!(again.status, StatusCode::CONFLICT, "it already waits");
    assert_eq!(world.send().await, 1);
    let delivered = &world.deliveries(&hook).await[0];
    assert_eq!(delivered["state"], "delivered");
    assert_eq!(delivered["last_error"], Value::Null);
    assert_eq!(ids(world.receiver.calls()).len(), 1);
}

#[sqlx::test]
async fn an_address_the_operator_no_longer_lists_is_not_called(pool: PgPool) {
    let world = World::new(pool).await;
    let (hook, _) = world
        .hook(world.body("Main", json!(["ticket.created"])))
        .await;
    tickets::create(&world.app, &world.client, tickets::bug("One")).await;
    let unlisted = AppState::new(world.pool.clone(), config_with(&[]));
    world
        .sender
        .send_due(&unlisted, Utc::now())
        .await
        .expect("the attempt ends");
    assert!(world.receiver.calls().is_empty());
    assert_eq!(
        world.deliveries(&hook).await[0]["last_error"],
        "address_refused"
    );
}

#[sqlx::test]
async fn a_change_that_is_refused_reports_nothing_and_a_removed_webhook_takes_its_deliveries(
    pool: PgPool,
) {
    let world = World::new(pool).await;
    let (hook, _) = world
        .hook(world.body("Main", json!(["ticket.created"])))
        .await;
    let mut body = tickets::bug("One");
    body["description"] = json!(" ");
    let refused = work::call(
        &world.app,
        "POST",
        "/api/v1/tickets",
        Some(&world.client),
        Some(body),
    )
    .await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(world.deliveries(&hook).await.is_empty());

    // The outbox row is part of the change's transaction: rolled back with it.
    let mut tx = world.pool.begin().await.expect("a transaction");
    let ticket = tickets::create(&world.app, &world.client, tickets::bug("Two")).await;
    let id = tickets::id_of(&world.pool, &tickets::key(&ticket)).await;
    taskel_server::domain::activity::record(
        &mut tx,
        taskel_server::domain::activity::Entry {
            actor_id: None,
            via: taskel_server::domain::common::Via::System,
            client_label: None,
            entity_type: "ticket",
            entity_id: Some(id),
            action: "ticket.created",
            data: json!({}),
        },
        Utc::now(),
    )
    .await
    .expect("recorded");
    tx.rollback().await.expect("rolled back");
    assert_eq!(world.deliveries(&hook).await.len(), 1);

    world
        .call("DELETE", &format!("{HOOKS}/{hook}"), &world.admin, None)
        .await;
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM webhook_deliveries")
        .fetch_one(&world.pool)
        .await
        .expect("a count");
    assert_eq!(left, 0);
    assert_eq!(world.send().await, 0);
}

#[sqlx::test]
async fn a_webhook_reports_only_what_its_account_sees(pool: PgPool) {
    let world = World::new(pool.clone()).await;
    let other = seed::client(&pool, "Globex", "globex").await;
    let agent = json!({
        "name": "Globex agent", "autonomy": "delegated", "scope": { "all": false, "clients": [other] },
    });
    let agent = world
        .call("POST", "/api/v1/admin/agents", &world.admin, Some(agent))
        .await;
    let mut limited = world.body("Globex", json!(["ticket.created"]));
    limited["account_id"] = agent["agent"]["id"].clone();
    world.hook(limited).await;

    tickets::create(&world.app, &world.client, tickets::bug("Of Acme")).await;
    assert_eq!(world.send().await, 0, "Acme is outside the scope");
    let user = seed::client_user(&pool, other, "gil@globex.test", UserRole::ClientUser).await;
    let user = seed::session_for(&pool, user).await;
    tickets::create(&world.app, &user, tickets::bug("Of Globex")).await;
    assert_eq!(world.send().await, 1);
}
