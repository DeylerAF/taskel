//! Earlier messages and comments (milestone M4-0S, item 6). A ticket thread and a task's comments come in pages that are older
//! than the message or comment that a request names with `before`. A page is oldest first, and its `total` counts the items that
//! are older than `before` (all of them without `before`). The caller's rules hold: a client sees public messages only, a draft
//! and an internal note never come back, an AI-facing call needs the client's consent, and tasks are for staff.

use axum::{Router, http::StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use taskel_server::domain::common::UserRole;
use uuid::Uuid;

use crate::common::{Reply, app, seed, tickets, work};

/// The people of the tests: a staff member with a session and a personal token (an AI-facing caller), and two clients (Acme
/// with its user, Globex with its user). Acme has no AI consent until a test gives it.
struct World {
    app: Router,
    pool: PgPool,
    staff: String,
    token: String,
    acme: Uuid,
    acme_user: String,
    globex_user: String,
}

impl World {
    async fn new(pool: &PgPool) -> Self {
        let member = seed::staff(pool, "member@taskel.test", UserRole::Member).await;
        let acme = seed::client(pool, "Acme", "acme").await;
        let acme_user = seed::client_user(pool, acme, "user@acme.test", UserRole::ClientUser).await;
        let globex = seed::client(pool, "Globex", "globex").await;
        let globex_user =
            seed::client_user(pool, globex, "user@globex.test", UserRole::ClientUser).await;
        Self {
            app: app(pool.clone()),
            pool: pool.clone(),
            staff: seed::session_for(pool, member).await,
            token: work::personal_token(pool, member).await,
            acme,
            acme_user: seed::session_for(pool, acme_user).await,
            globex_user: seed::session_for(pool, globex_user).await,
        }
    }

    /// A `GET` of `uri` with `token`.
    async fn get(&self, token: &str, uri: &str) -> Reply {
        work::call(&self.app, "GET", uri, Some(token), None).await
    }

    /// A `POST` of `body` to `uri` with `token`.
    async fn post(&self, token: &str, uri: &str, body: Value) -> Reply {
        work::call(&self.app, "POST", uri, Some(token), Some(body)).await
    }
}

/// The `body` of every item of a page, in the order of the page.
fn bodies(page: &Value) -> Vec<String> {
    page["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["body"].as_str().expect("a body").to_owned())
        .collect()
}

/// The `id` of the item at `index` of a page.
fn id_at(page: &Value, index: usize) -> String {
    page["items"][index]["id"]
        .as_str()
        .expect("an id")
        .to_owned()
}

/// The numbered bodies `m{from}` to `m{to}` (excluded), in order.
fn numbered(prefix: &str, from: usize, to: usize) -> Vec<String> {
    (from..to).map(|n| format!("{prefix}{n}")).collect()
}

/// A page answer that must be 200, as JSON.
fn page(reply: &Reply) -> Value {
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    reply.json()
}

#[sqlx::test(migrations = "./migrations")]
async fn the_earlier_messages_of_a_ticket_come_in_pages_older_than_a_message(pool: PgPool) {
    let w = World::new(&pool).await;
    let key =
        tickets::key(&tickets::create(&w.app, &w.acme_user, tickets::bug("Long thread")).await);
    let uri = format!("/api/v1/tickets/{key}/messages");
    for n in 0..55 {
        let posted = w
            .post(
                &w.staff,
                &format!("/api/v1/tickets/{key}/messages"),
                json!({ "body": format!("m{n}"), "visibility": "public" }),
            )
            .await;
        assert_eq!(posted.status, StatusCode::CREATED, "{}", posted.text());
    }

    // Without `before` the page is the newest 50, oldest first, and `total` counts every message.
    let first = page(&w.get(&w.staff, &uri).await);
    assert_eq!(bodies(&first), numbered("m", 5, 55), "{first}");
    assert_eq!(first["total"], 55, "{first}");

    // The page before the oldest message of the first page holds the five older ones.
    let older = page(
        &w.get(&w.staff, &format!("{uri}?before={}", id_at(&first, 0)))
            .await,
    );
    assert_eq!(bodies(&older), numbered("m", 0, 5), "{older}");
    assert_eq!(older["total"], 5, "{older}");

    // A smaller page is the newest of the older messages: two of the four older than m4, oldest first.
    let small = page(
        &w.get(
            &w.staff,
            &format!("{uri}?before={}&limit=2", id_at(&older, 4)),
        )
        .await,
    );
    assert_eq!(bodies(&small), ["m2", "m3"], "{small}");
    assert_eq!(small["total"], 4, "{small}");

    // A limit is 1 to 50, and a message that names no message of this ticket is not found.
    for limit in ["0", "51"] {
        let refused = w.get(&w.staff, &format!("{uri}?limit={limit}")).await;
        assert_eq!(
            refused.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            refused.text()
        );
        assert!(
            refused.json()["error"]["fields"]["limit"].is_string(),
            "{}",
            refused.text()
        );
    }
    let unknown = w
        .get(&w.staff, &format!("{uri}?before={}", Uuid::now_v7()))
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND, "{}", unknown.text());

    // A draft is staff work and never comes back in a page; its ticket keeps the same count.
    let draft = w
        .post(
            &w.staff,
            &format!("/api/v1/tickets/{key}/messages"),
            json!({ "body": "A draft", "visibility": "public", "draft": true }),
        )
        .await;
    assert_eq!(draft.status, StatusCode::CREATED, "{}", draft.text());
    let after_draft = page(&w.get(&w.staff, &uri).await);
    assert_eq!(after_draft["total"], 55, "{after_draft}");
    assert!(
        !bodies(&after_draft).contains(&"A draft".to_owned()),
        "{after_draft}"
    );

    // An internal note is staff's: staff pages include it, a client's pages never do, and a client cannot name it.
    let note = w
        .post(
            &w.staff,
            &format!("/api/v1/tickets/{key}/messages"),
            json!({ "body": "Internal note", "visibility": "internal" }),
        )
        .await;
    assert_eq!(note.status, StatusCode::CREATED, "{}", note.text());
    let note_id = note.json()["id"].as_str().expect("an id").to_owned();
    let staff_now = page(&w.get(&w.staff, &uri).await);
    assert_eq!(staff_now["total"], 56, "{staff_now}");
    assert!(
        bodies(&staff_now).contains(&"Internal note".to_owned()),
        "{staff_now}"
    );

    let client_first = page(&w.get(&w.acme_user, &uri).await);
    assert_eq!(client_first["total"], 55, "{client_first}");
    assert!(
        !bodies(&client_first).contains(&"Internal note".to_owned()),
        "{client_first}"
    );
    assert_eq!(
        bodies(&client_first),
        numbered("m", 5, 55),
        "a client sees the public messages in order: {client_first}"
    );
    let client_older = page(
        &w.get(
            &w.acme_user,
            &format!("{uri}?before={}", id_at(&client_first, 0)),
        )
        .await,
    );
    assert_eq!(bodies(&client_older), numbered("m", 0, 5), "{client_older}");
    let hidden = w
        .get(&w.acme_user, &format!("{uri}?before={note_id}"))
        .await;
    assert_eq!(hidden.status, StatusCode::NOT_FOUND, "{}", hidden.text());

    // Another client's ticket is not found, as on every ticket route.
    let foreign = w.get(&w.globex_user, &format!("{uri}?limit=2")).await;
    assert_eq!(foreign.status, StatusCode::NOT_FOUND, "{}", foreign.text());

    // An AI-facing call (a personal token) needs the client's consent: refused before consent, answered after it.
    let refused = w.get(&w.token, &uri).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text());
    tickets::set_ai_consent(&w.pool, w.acme, true).await;
    let allowed = page(&w.get(&w.token, &uri).await);
    assert_eq!(allowed["total"], 56, "{allowed}");
}

#[sqlx::test(migrations = "./migrations")]
async fn the_earlier_comments_of_a_task_come_in_pages_older_than_a_comment(pool: PgPool) {
    let w = World::new(&pool).await;
    work::project(&w.app, &w.staff, "WEB", None).await;
    let task = work::task(&w.app, &w.staff, "WEB", "Board").await;
    let key = task["key"].as_str().expect("a key").to_owned();
    let uri = format!("/api/v1/tasks/{key}/comments");
    for n in 0..55 {
        let posted = w
            .post(&w.staff, &uri, json!({ "body": format!("c{n}") }))
            .await;
        assert_eq!(posted.status, StatusCode::CREATED, "{}", posted.text());
    }

    let first = page(&w.get(&w.staff, &uri).await);
    assert_eq!(bodies(&first), numbered("c", 5, 55), "{first}");
    assert_eq!(first["total"], 55, "{first}");

    let older = page(
        &w.get(&w.staff, &format!("{uri}?before={}", id_at(&first, 0)))
            .await,
    );
    assert_eq!(bodies(&older), numbered("c", 0, 5), "{older}");
    assert_eq!(older["total"], 5, "{older}");

    let small = page(
        &w.get(
            &w.staff,
            &format!("{uri}?before={}&limit=2", id_at(&older, 4)),
        )
        .await,
    );
    assert_eq!(bodies(&small), ["c2", "c3"], "{small}");
    assert_eq!(small["total"], 4, "{small}");

    let refused = w.get(&w.staff, &format!("{uri}?limit=0")).await;
    assert_eq!(
        refused.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        refused.text()
    );
    let unknown = w
        .get(&w.staff, &format!("{uri}?before={}", Uuid::now_v7()))
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND, "{}", unknown.text());

    // Tasks are staff work: a client gets `forbidden`.
    let client = w.get(&w.acme_user, &uri).await;
    assert_eq!(client.status, StatusCode::FORBIDDEN, "{}", client.text());
}
