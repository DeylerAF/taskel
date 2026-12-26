//! The tickets of milestone M3-A over HTTP: the role matrix and the cross-client rule, the client shapes (their exact
//! fields), the drafts and internal notes that never reach a client, the status and timestamp rules, the first response,
//! the unread marks, the bounded thread, the draft rules and the validation of the input.

use axum::{Router, http::StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use taskel_server::domain::common::{UserKind, UserRole};
use uuid::Uuid;

use crate::common::{Reply, app, seed, tickets, work};

/// The callers and the clients of the tests: staff (an admin, a member and the member's personal token), two client users of
/// Acme, one client admin of Globex, and the projects ACM (Acme) and GLX (Globex).
struct World {
    app: Router,
    admin: String,
    admin_id: Uuid,
    member: String,
    member_id: Uuid,
    personal: String,
    acme_admin: String,
    acme_user: String,
    acme_user_id: Uuid,
    globex_admin: String,
    acme: Uuid,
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
        let acme_user_id = seed::bare_user(
            &pool,
            "user@acme.test",
            UserKind::Client,
            UserRole::ClientUser,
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
        tickets::name_user(&pool, member_id, "Mara Staff").await;
        tickets::name_user(&pool, acme_admin_id, "Ana Acme").await;
        tickets::name_user(&pool, acme_user_id, "Beto Acme").await;
        let app = app(pool.clone());
        let admin = seed::session_for(&pool, admin_id).await;
        work::project(&app, &admin, "ACM", Some(acme)).await;
        work::project(&app, &admin, "GLX", Some(globex)).await;
        Self {
            admin: admin.clone(),
            admin_id,
            member: seed::session_for(&pool, member_id).await,
            member_id,
            personal: work::personal_token(&pool, member_id).await,
            acme_admin: seed::session_for(&pool, acme_admin_id).await,
            acme_user: seed::session_for(&pool, acme_user_id).await,
            acme_user_id,
            globex_admin: seed::session_for(&pool, globex_admin_id).await,
            acme,
            app,
        }
    }
}

/// Sends one request as `token` (none for anonymous) and asserts its status. Returns the answer.
async fn expect(
    w: &World,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
    status: StatusCode,
) -> Reply {
    let reply = work::call(&w.app, method, uri, token, body).await;
    assert_eq!(reply.status, status, "{method} {uri}: {}", reply.text());
    reply
}

/// A public reply that staff post on the ticket `key`; the answer must be 201.
async fn staff_reply(w: &World, token: &str, key: &str, body: &str) -> Value {
    expect(
        w,
        "POST",
        &format!("/api/v1/tickets/{key}/messages"),
        Some(token),
        Some(json!({ "body": body, "visibility": "public" })),
        StatusCode::CREATED,
    )
    .await
    .json()
}

/// A message that a client user posts on the ticket `key`; the answer must be 201. A client names no visibility.
async fn client_says(w: &World, token: &str, key: &str, body: &str) -> Value {
    expect(
        w,
        "POST",
        &format!("/api/v1/tickets/{key}/messages"),
        Some(token),
        Some(json!({ "body": body })),
        StatusCode::CREATED,
    )
    .await
    .json()
}

/// The first response of the ticket `key`, as the member sees it.
async fn first_response(w: &World, key: &str) -> Value {
    let detail = expect(
        w,
        "GET",
        &format!("/api/v1/tickets/{key}"),
        Some(&w.member),
        None,
        StatusCode::OK,
    )
    .await
    .json();
    detail["first_response_at"].clone()
}

/// Whether the ticket `uri` is unread for the caller `token`, as its detail says.
async fn unread_of(w: &World, uri: &str, token: &str) -> bool {
    let detail = work::call(&w.app, "GET", uri, Some(token), None)
        .await
        .json();
    detail["unread"].as_bool().expect("an unread flag")
}

/// The keys of the items of a list answer.
fn keys_of(reply: &Value) -> Vec<String> {
    reply["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["key"].as_str().expect("a key").to_owned())
        .collect()
}

/// A GET of a list, as `token` sends it.
async fn list_get(w: &World, uri: &str, token: &str) -> Reply {
    work::call(&w.app, "GET", uri, Some(token), None).await
}

/// The field names every client answer must have, as the tests compare them.
const CLIENT_DETAIL_FIELDS: [&str; 22] = [
    "actual_behavior",
    "attachments",
    "can_answer_solution",
    "solution",
    "created_at",
    "description",
    "environment",
    "expected_behavior",
    "key",
    "kind",
    "messages",
    "messages_total",
    "messages_truncated",
    "priority",
    "project_key",
    "project_name",
    "reporter_name",
    "status",
    "steps_to_reproduce",
    "title",
    "unread",
    "updated_at",
];

/// The field names of a client row of a list.
const CLIENT_LIST_FIELDS: [&str; 13] = [
    "created_at",
    "description",
    "description_truncated",
    "key",
    "kind",
    "priority",
    "project_key",
    "project_name",
    "reporter_name",
    "status",
    "title",
    "unread",
    "updated_at",
];

/// The field names of a public message as a client sees it.
const CLIENT_MESSAGE_FIELDS: [&str; 7] = [
    "solution",
    "author_is_agent",
    "author_is_staff",
    "author_name",
    "body",
    "id",
    "sent_at",
];

/// The field names of an attachment as a client sees it.
const CLIENT_ATTACHMENT_FIELDS: [&str; 6] = [
    "content_type",
    "created_at",
    "file_name",
    "id",
    "message_id",
    "size_bytes",
];

/// The field names of a message as staff see it.
const STAFF_MESSAGE_FIELDS: [&str; 14] = [
    "solution",
    "author_id",
    "author_is_agent",
    "author_is_staff",
    "author_name",
    "body",
    "created_at",
    "drafted_via",
    "id",
    "sent_at",
    "sent_by_name",
    "state",
    "updated_at",
    "visibility",
];

fn sorted(names: &[&str]) -> Vec<String> {
    let mut list: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
    list.sort();
    list
}

#[sqlx::test(migrations = "./migrations")]
async fn the_role_matrix_answers_each_endpoint(pool: PgPool) {
    let w = World::new(pool.clone()).await;
    let ticket = tickets::create(&w.app, &w.acme_admin, tickets::bug("Login fails")).await;
    let key = tickets::key(&ticket);
    let client_message = client_says(&w, &w.acme_admin, &key, "Still failing.").await;
    let client_message_id = client_message["id"].as_str().expect("an id").to_owned();
    let draft = expect(
        &w,
        "POST",
        &format!("/api/v1/tickets/{key}/messages"),
        Some(&w.member),
        Some(json!({ "body": "A draft for the client.", "visibility": "public", "draft": true })),
        StatusCode::CREATED,
    )
    .await
    .json();
    let draft_id = draft["id"].as_str().expect("an id").to_owned();
    let ticket_uri = format!("/api/v1/tickets/{key}");
    let draft_uri = format!("{ticket_uri}/messages/{draft_id}");
    let message_uri = format!("{ticket_uri}/messages");
    let client_message_uri = format!("{ticket_uri}/messages/{client_message_id}");

    for (token, who) in [(&w.acme_admin, "acme admin"), (&w.acme_user, "acme user")] {
        let list = expect(
            &w,
            "GET",
            "/api/v1/tickets",
            Some(token),
            None,
            StatusCode::OK,
        )
        .await;
        assert!(
            list.json()["total"].as_i64().expect("a total") >= 1,
            "{who} sees the tickets of Acme"
        );
        let own = expect(
            &w,
            "POST",
            "/api/v1/tickets",
            Some(token),
            Some(tickets::bug("Filed by a client")),
            StatusCode::CREATED,
        )
        .await
        .json();
        assert_eq!(
            own["source"],
            Value::Null,
            "a client answer has no source: {who}"
        );
        expect(
            &w,
            "POST",
            "/api/v1/tickets",
            Some(token),
            Some(json!({ "kind": "bug", "title": "x", "description": "y", "client_id": w.acme })),
            StatusCode::FORBIDDEN,
        )
        .await;
        expect(&w, "POST", "/api/v1/tickets", Some(token), Some(json!({ "kind": "bug", "title": "x", "description": "y", "reporter_id": w.acme_user_id })), StatusCode::FORBIDDEN).await;
        expect(&w, "GET", &ticket_uri, Some(token), None, StatusCode::OK).await;
        expect(
            &w,
            "PATCH",
            &ticket_uri,
            Some(token),
            Some(json!({ "priority": "high" })),
            StatusCode::FORBIDDEN,
        )
        .await;
        expect(
            &w,
            "PATCH",
            &ticket_uri,
            Some(token),
            Some(json!({ "status": "resolved" })),
            StatusCode::FORBIDDEN,
        )
        .await;
        expect(
            &w,
            "POST",
            &message_uri,
            Some(token),
            Some(json!({ "body": "Me again." })),
            StatusCode::CREATED,
        )
        .await;
        expect(
            &w,
            "POST",
            &message_uri,
            Some(token),
            Some(json!({ "body": "Note.", "visibility": "internal" })),
            StatusCode::FORBIDDEN,
        )
        .await;
        expect(
            &w,
            "POST",
            &message_uri,
            Some(token),
            Some(json!({ "body": "Draft.", "draft": true })),
            StatusCode::FORBIDDEN,
        )
        .await;
        expect(
            &w,
            "PATCH",
            &draft_uri,
            Some(token),
            Some(json!({ "body": "Edited." })),
            StatusCode::FORBIDDEN,
        )
        .await;
        expect(
            &w,
            "POST",
            &format!("{draft_uri}/send"),
            Some(token),
            None,
            StatusCode::FORBIDDEN,
        )
        .await;
        expect(
            &w,
            "DELETE",
            &draft_uri,
            Some(token),
            None,
            StatusCode::FORBIDDEN,
        )
        .await;
        expect(
            &w,
            "POST",
            &format!("{ticket_uri}/read"),
            Some(token),
            None,
            StatusCode::NO_CONTENT,
        )
        .await;
        expect(
            &w,
            "GET",
            "/api/v1/tickets/TK-9999",
            Some(token),
            None,
            StatusCode::NOT_FOUND,
        )
        .await;
        expect(
            &w,
            "GET",
            "/api/v1/tickets/not-a-key",
            Some(token),
            None,
            StatusCode::NOT_FOUND,
        )
        .await;
    }

    // A client of another client: every endpoint that names the ticket answers not_found, even the staff-only ones.
    let globex_list = expect(
        &w,
        "GET",
        "/api/v1/tickets",
        Some(&w.globex_admin),
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(globex_list.json()["total"], 0, "Globex has no ticket yet");
    expect(
        &w,
        "POST",
        "/api/v1/tickets",
        Some(&w.globex_admin),
        Some(tickets::bug("Globex bug")),
        StatusCode::CREATED,
    )
    .await;
    expect(
        &w,
        "GET",
        &ticket_uri,
        Some(&w.globex_admin),
        None,
        StatusCode::NOT_FOUND,
    )
    .await;
    expect(
        &w,
        "PATCH",
        &ticket_uri,
        Some(&w.globex_admin),
        Some(json!({ "status": "closed" })),
        StatusCode::NOT_FOUND,
    )
    .await;
    expect(
        &w,
        "PATCH",
        &ticket_uri,
        Some(&w.globex_admin),
        Some(json!({ "priority": "high" })),
        StatusCode::NOT_FOUND,
    )
    .await;
    expect(
        &w,
        "POST",
        &message_uri,
        Some(&w.globex_admin),
        Some(json!({ "body": "Hi." })),
        StatusCode::NOT_FOUND,
    )
    .await;
    expect(
        &w,
        "POST",
        &message_uri,
        Some(&w.globex_admin),
        Some(json!({ "body": "Note.", "visibility": "internal" })),
        StatusCode::NOT_FOUND,
    )
    .await;
    expect(
        &w,
        "POST",
        &format!("{ticket_uri}/read"),
        Some(&w.globex_admin),
        None,
        StatusCode::NOT_FOUND,
    )
    .await;
    expect(
        &w,
        "PATCH",
        &draft_uri,
        Some(&w.globex_admin),
        Some(json!({ "body": "Edited." })),
        StatusCode::NOT_FOUND,
    )
    .await;
    expect(
        &w,
        "POST",
        &format!("{draft_uri}/send"),
        Some(&w.globex_admin),
        None,
        StatusCode::NOT_FOUND,
    )
    .await;
    expect(
        &w,
        "DELETE",
        &draft_uri,
        Some(&w.globex_admin),
        None,
        StatusCode::NOT_FOUND,
    )
    .await;
    expect(
        &w,
        "PATCH",
        &client_message_uri,
        Some(&w.globex_admin),
        Some(json!({ "body": "Edited." })),
        StatusCode::NOT_FOUND,
    )
    .await;
    expect(
        &w,
        "POST",
        &format!("{client_message_uri}/send"),
        Some(&w.globex_admin),
        None,
        StatusCode::NOT_FOUND,
    )
    .await;
    expect(
        &w,
        "DELETE",
        &client_message_uri,
        Some(&w.globex_admin),
        None,
        StatusCode::NOT_FOUND,
    )
    .await;

    // Anonymous callers are refused before anything else.
    expect(
        &w,
        "GET",
        "/api/v1/tickets",
        None,
        None,
        StatusCode::UNAUTHORIZED,
    )
    .await;
    expect(
        &w,
        "POST",
        "/api/v1/tickets",
        None,
        Some(tickets::bug("Anonymous")),
        StatusCode::UNAUTHORIZED,
    )
    .await;
    expect(&w, "GET", &ticket_uri, None, None, StatusCode::UNAUTHORIZED).await;
    expect(
        &w,
        "PATCH",
        &ticket_uri,
        None,
        Some(json!({ "priority": "high" })),
        StatusCode::UNAUTHORIZED,
    )
    .await;
    expect(
        &w,
        "POST",
        &message_uri,
        None,
        Some(json!({ "body": "Hi." })),
        StatusCode::UNAUTHORIZED,
    )
    .await;
    expect(
        &w,
        "POST",
        &format!("{ticket_uri}/read"),
        None,
        None,
        StatusCode::UNAUTHORIZED,
    )
    .await;
    expect(
        &w,
        "PATCH",
        &draft_uri,
        None,
        Some(json!({ "body": "Edited." })),
        StatusCode::UNAUTHORIZED,
    )
    .await;
    expect(
        &w,
        "POST",
        &format!("{draft_uri}/send"),
        None,
        None,
        StatusCode::UNAUTHORIZED,
    )
    .await;
    expect(
        &w,
        "DELETE",
        &draft_uri,
        None,
        None,
        StatusCode::UNAUTHORIZED,
    )
    .await;

    // Staff of both roles, and a personal token, reach every endpoint of the ticket. The personal token is an AI-facing caller,
    // so it needs the client's AI consent (security review): Acme gives it here. Without consent it is refused, as the test
    // `a_personal_token_reads_no_ticket_of_a_client_without_ai_consent` checks.
    tickets::set_ai_consent(&pool, w.acme, true).await;
    for token in [&w.admin, &w.member, &w.personal] {
        expect(
            &w,
            "GET",
            "/api/v1/tickets",
            Some(token),
            None,
            StatusCode::OK,
        )
        .await;
        expect(&w, "GET", &ticket_uri, Some(token), None, StatusCode::OK).await;
        expect(&w, "POST", "/api/v1/tickets", Some(token), Some(json!({ "client_id": w.acme, "kind": "question", "title": "Filed by staff", "description": "On behalf of Acme." })), StatusCode::CREATED).await;
        expect(
            &w,
            "POST",
            "/api/v1/tickets",
            Some(token),
            Some(json!({ "kind": "question", "title": "No client", "description": "x" })),
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await;
        expect(
            &w,
            "POST",
            &message_uri,
            Some(token),
            Some(json!({ "body": "Internal.", "visibility": "internal" })),
            StatusCode::CREATED,
        )
        .await;
        expect(
            &w,
            "POST",
            &format!("{ticket_uri}/read"),
            Some(token),
            None,
            StatusCode::NO_CONTENT,
        )
        .await;
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn a_client_files_for_its_own_client_and_staff_file_for_the_client_they_name(pool: PgPool) {
    let w = World::new(pool.clone()).await;
    let filed = tickets::create(&w.app, &w.acme_user, tickets::bug("Export is empty")).await;
    assert_eq!(filed["kind"], "bug");
    assert_eq!(filed["status"], "new");
    assert_eq!(filed["priority"], "medium");
    assert_eq!(
        filed["reporter_name"], "Beto Acme",
        "the client user is the reporter"
    );
    assert_eq!(
        filed["unread"], false,
        "the creator has read its own ticket"
    );
    assert_eq!(filed["project_key"], Value::Null);
    let key = tickets::key(&filed);

    let as_staff = work::call(
        &w.app,
        "GET",
        &format!("/api/v1/tickets/{key}"),
        Some(&w.member),
        None,
    )
    .await;
    let detail = as_staff.json();
    assert_eq!(detail["client_name"], "Acme");
    assert_eq!(detail["source"], "form");
    assert_eq!(detail["reporter_name"], "Beto Acme");

    // A project of the client, not archived, is accepted; a project of another client, an unknown one, and an archived one are not.
    let created = tickets::create(&w.app, &w.acme_admin, json!({ "kind": "improvement", "title": "Dark mode", "description": "Please.", "project": "acm" })).await;
    assert_eq!(created["project_key"], "ACM");
    assert_eq!(created["project_name"], "Project ACM");
    expect(
        &w,
        "POST",
        "/api/v1/tickets",
        Some(&w.acme_admin),
        Some(json!({ "kind": "bug", "title": "x", "description": "y", "project": "GLX" })),
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;
    expect(
        &w,
        "POST",
        "/api/v1/tickets",
        Some(&w.acme_admin),
        Some(json!({ "kind": "bug", "title": "x", "description": "y", "project": "NOPE" })),
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;
    work::project(&w.app, &w.admin, "ARC", Some(w.acme)).await;
    expect(
        &w,
        "PATCH",
        "/api/v1/projects/ARC",
        Some(&w.admin),
        Some(json!({ "is_archived": true })),
        StatusCode::OK,
    )
    .await;
    let refused = expect(
        &w,
        "POST",
        "/api/v1/tickets",
        Some(&w.acme_admin),
        Some(json!({ "kind": "bug", "title": "x", "description": "y", "project": "ARC" })),
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;
    assert_eq!(
        refused.json()["error"]["fields"]["project"],
        "Choose an active project of this client."
    );

    // Staff file for the client they name, and the reporter must be a user of that client.
    let staff_filed = expect(&w, "POST", "/api/v1/tickets", Some(&w.member), Some(json!({ "client_id": w.acme, "reporter_id": w.acme_user_id, "kind": "bug", "title": "On behalf", "description": "Reported by phone." })), StatusCode::CREATED).await.json();
    assert_eq!(staff_filed["source"], "staff");
    assert_eq!(staff_filed["reporter_name"], "Beto Acme");
    assert_eq!(
        staff_filed["unread"], false,
        "the member who filed it has read it"
    );
    let wrong_reporter = expect(&w, "POST", "/api/v1/tickets", Some(&w.member), Some(json!({ "client_id": w.acme, "reporter_id": w.globex_admin_user_id(&pool).await, "kind": "bug", "title": "x", "description": "y" })), StatusCode::UNPROCESSABLE_ENTITY).await;
    assert_eq!(
        wrong_reporter.json()["error"]["fields"]["reporter_id"],
        "Choose a user of this client."
    );
    expect(&w, "POST", "/api/v1/tickets", Some(&w.member), Some(json!({ "client_id": Uuid::from_u128(77), "kind": "bug", "title": "x", "description": "y" })), StatusCode::UNPROCESSABLE_ENTITY).await;
}

impl World {
    /// The id of the Globex client admin: a user of another client, used to check the reporter rule.
    async fn globex_admin_user_id(&self, pool: &PgPool) -> Uuid {
        sqlx::query_scalar("SELECT id FROM users WHERE email = 'admin@globex.test'")
            .fetch_one(pool)
            .await
            .expect("the Globex admin exists")
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn bad_input_is_refused_on_the_field_it_names(pool: PgPool) {
    let w = World::new(pool.clone()).await;
    let bodies = [
        (
            json!({ "kind": "bug", "title": "   ", "description": "x" }),
            "title",
        ),
        (
            json!({ "kind": "bug", "title": "x", "description": "  \n " }),
            "description",
        ),
        (
            json!({ "kind": "bug", "title": "a".repeat(201), "description": "x" }),
            "title",
        ),
        (
            json!({ "kind": "bug", "title": "x", "description": "x", "steps_to_reproduce": "s".repeat(20_001) }),
            "steps_to_reproduce",
        ),
        (
            json!({ "kind": "bug", "title": "x", "description": "x", "environment": "e".repeat(5_001) }),
            "environment",
        ),
    ];
    for (body, field) in bodies {
        let reply = expect(
            &w,
            "POST",
            "/api/v1/tickets",
            Some(&w.acme_user),
            Some(body),
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await;
        assert_eq!(reply.json()["error"]["code"], "validation");
        assert!(
            reply.json()["error"]["fields"].get(field).is_some(),
            "{field}: {}",
            reply.text()
        );
    }
    // A kind outside the list, and a field the API does not know, are refused as validation too.
    let unknown_kind = expect(
        &w,
        "POST",
        "/api/v1/tickets",
        Some(&w.acme_user),
        Some(json!({ "kind": "feature", "title": "x", "description": "x" })),
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;
    assert_eq!(unknown_kind.json()["error"]["code"], "validation");
    expect(
        &w,
        "POST",
        "/api/v1/tickets",
        Some(&w.acme_user),
        Some(json!({ "kind": "bug", "title": "x", "description": "x", "status": "closed" })),
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;
    // Staff: an unknown status and an unknown sort.
    let ticket = tickets::create(&w.app, &w.acme_user, tickets::bug("Validation target")).await;
    let key = tickets::key(&ticket);
    expect(
        &w,
        "PATCH",
        &format!("/api/v1/tickets/{key}"),
        Some(&w.member),
        Some(json!({ "status": "archived" })),
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;
    expect(
        &w,
        "GET",
        "/api/v1/tickets?sort=id",
        Some(&w.member),
        None,
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;
    expect(
        &w,
        "GET",
        "/api/v1/tickets?status=archived",
        Some(&w.member),
        None,
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;
    // The thread: an empty body, a draft that is internal, and a missing visibility.
    let thread = format!("/api/v1/tickets/{key}/messages");
    let empty = expect(
        &w,
        "POST",
        &thread,
        Some(&w.acme_user),
        Some(json!({ "body": "   " })),
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;
    assert!(empty.json()["error"]["fields"].get("body").is_some());
    let internal_draft = expect(
        &w,
        "POST",
        &thread,
        Some(&w.member),
        Some(json!({ "body": "x", "visibility": "internal", "draft": true })),
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;
    assert!(
        internal_draft.json()["error"]["fields"]
            .get("draft")
            .is_some()
    );
    let no_visibility = expect(
        &w,
        "POST",
        &thread,
        Some(&w.member),
        Some(json!({ "body": "x" })),
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;
    assert!(
        no_visibility.json()["error"]["fields"]
            .get("visibility")
            .is_some()
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_client_answers_have_exactly_the_client_fields(pool: PgPool) {
    let w = World::new(pool.clone()).await;
    let ticket = tickets::create(&w.app, &w.acme_user, tickets::bug("Field check")).await;
    let key = tickets::key(&ticket);
    let ticket_id = tickets::id_of(&pool, &key).await;
    staff_reply(&w, &w.member, &key, "Thanks, looking into it.").await;
    // A client message and a public reply of staff, each with an attachment.
    let client_reply: Value = expect(
        &w,
        "POST",
        &format!("/api/v1/tickets/{key}/messages"),
        Some(&w.acme_admin),
        Some(json!({ "body": "Here is the screenshot." })),
        StatusCode::CREATED,
    )
    .await
    .json();
    let client_message_id: Uuid = client_reply["id"]
        .as_str()
        .expect("an id")
        .parse()
        .expect("a uuid");
    tickets::insert_attachment(&pool, ticket_id, Some(client_message_id), "screen.png").await;
    tickets::insert_attachment(&pool, ticket_id, None, "ticket-level.png").await;

    let detail = expect(
        &w,
        "GET",
        &format!("/api/v1/tickets/{key}"),
        Some(&w.acme_admin),
        None,
        StatusCode::OK,
    )
    .await
    .json();
    assert_eq!(
        tickets::fields(&detail),
        sorted(&CLIENT_DETAIL_FIELDS),
        "the client detail fields"
    );
    assert_eq!(
        tickets::fields(&detail["messages"][0]),
        sorted(&CLIENT_MESSAGE_FIELDS),
        "the client message fields"
    );
    assert_eq!(
        tickets::fields(&detail["attachments"][0]),
        sorted(&CLIENT_ATTACHMENT_FIELDS),
        "the client attachment fields"
    );
    assert_eq!(
        detail["attachments"].as_array().expect("attachments").len(),
        2
    );

    let list = expect(
        &w,
        "GET",
        "/api/v1/tickets",
        Some(&w.acme_user),
        None,
        StatusCode::OK,
    )
    .await
    .json();
    assert_eq!(
        tickets::fields(&list["items"][0]),
        sorted(&CLIENT_LIST_FIELDS),
        "the client list row fields"
    );
    assert_eq!(tickets::fields(&list), sorted(&["items", "total"]));

    // The staff detail carries the same client-facing fields plus the staff ones.
    let staff = expect(
        &w,
        "GET",
        &format!("/api/v1/tickets/{key}"),
        Some(&w.member),
        None,
        StatusCode::OK,
    )
    .await
    .json();
    for name in [
        "assignee_id",
        "first_response_at",
        "resolved_at",
        "closed_at",
        "drafts",
        "linked_tasks",
        "logged_minutes",
        "source",
        "client_id",
        "messages_total",
        "messages_truncated",
    ] {
        assert!(staff.get(name).is_some(), "the staff detail has {name}");
    }
    assert_eq!(
        tickets::fields(&staff["messages"][0]),
        sorted(&STAFF_MESSAGE_FIELDS),
        "the staff message fields"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn drafts_and_internal_notes_never_reach_a_client(pool: PgPool) {
    let w = World::new(pool.clone()).await;
    let ticket = tickets::create(&w.app, &w.acme_admin, tickets::bug("Secret check")).await;
    let key = tickets::key(&ticket);
    let ticket_id = tickets::id_of(&pool, &key).await;
    let thread = format!("/api/v1/tickets/{key}/messages");

    let draft: Value = expect(
        &w,
        "POST",
        &thread,
        Some(&w.member),
        Some(json!({ "body": "DRAFT-SECRET-TEXT", "visibility": "public", "draft": true })),
        StatusCode::CREATED,
    )
    .await
    .json();
    let draft_id: Uuid = draft["id"]
        .as_str()
        .expect("an id")
        .parse()
        .expect("a uuid");
    let note: Value = expect(
        &w,
        "POST",
        &thread,
        Some(&w.member),
        Some(json!({ "body": "NOTE-SECRET-TEXT", "visibility": "internal" })),
        StatusCode::CREATED,
    )
    .await
    .json();
    let note_id: Uuid = note["id"].as_str().expect("an id").parse().expect("a uuid");
    tickets::insert_attachment(&pool, ticket_id, Some(draft_id), "draft-secret.png").await;
    tickets::insert_attachment(&pool, ticket_id, Some(note_id), "note-secret.pdf").await;
    tickets::insert_attachment(&pool, ticket_id, None, "public-shot.png").await;

    for token in [&w.acme_admin, &w.acme_user] {
        let detail = expect(
            &w,
            "GET",
            &format!("/api/v1/tickets/{key}"),
            Some(token),
            None,
            StatusCode::OK,
        )
        .await;
        let text = detail.text();
        for secret in [
            "DRAFT-SECRET-TEXT",
            "NOTE-SECRET-TEXT",
            "draft-secret.png",
            "note-secret.pdf",
        ] {
            assert!(!text.contains(secret), "{secret} reached a client: {text}");
        }
        assert!(
            text.contains("public-shot.png"),
            "the ticket's own attachment is visible"
        );
        assert_eq!(detail.json()["messages_total"], 0, "no public message yet");
        assert_eq!(
            detail.json()["unread"],
            *token == w.acme_user,
            "only the other client user has not read it"
        );
        let list = expect(
            &w,
            "GET",
            "/api/v1/tickets",
            Some(token),
            None,
            StatusCode::OK,
        )
        .await;
        for secret in ["DRAFT-SECRET-TEXT", "NOTE-SECRET-TEXT"] {
            assert!(
                !list.text().contains(secret),
                "{secret} reached a client list"
            );
        }
    }
    // The staff detail holds them all: the note in the thread, the draft apart, and every attachment.
    let staff = expect(
        &w,
        "GET",
        &format!("/api/v1/tickets/{key}"),
        Some(&w.member),
        None,
        StatusCode::OK,
    )
    .await
    .json();
    assert_eq!(
        staff["messages"].as_array().expect("messages").len(),
        1,
        "the note is a sent message"
    );
    assert_eq!(staff["drafts"].as_array().expect("drafts").len(), 1);
    assert_eq!(
        staff["attachments"].as_array().expect("attachments").len(),
        3
    );

    // Once the member sends the draft, the client sees it, with its attachment; the note and its attachment stay hidden.
    expect(
        &w,
        "POST",
        &format!("{thread}/{draft_id}/send"),
        Some(&w.member),
        None,
        StatusCode::OK,
    )
    .await;
    let after = expect(
        &w,
        "GET",
        &format!("/api/v1/tickets/{key}"),
        Some(&w.acme_admin),
        None,
        StatusCode::OK,
    )
    .await;
    let text = after.text();
    assert!(text.contains("DRAFT-SECRET-TEXT"), "a sent draft is public");
    assert!(
        text.contains("draft-secret.png"),
        "the attachment of a sent draft is public"
    );
    assert!(!text.contains("NOTE-SECRET-TEXT"));
    assert!(!text.contains("note-secret.pdf"));
    assert_eq!(after.json()["messages_total"], 1);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_draft_is_staff_only_until_it_is_sent_and_then_the_client_reads_it_as_unread(
    pool: PgPool,
) {
    let w = World::new(pool.clone()).await;
    // Acme gives its AI consent, so the refusal of the personal token below is the rule of agents, not the consent's.
    tickets::set_ai_consent(&pool, w.acme, true).await;
    let ticket = tickets::create(&w.app, &w.acme_admin, tickets::bug("Draft timing")).await;
    let key = tickets::key(&ticket);
    let thread = format!("/api/v1/tickets/{key}/messages");
    // The client reads the ticket first, so that only later changes count.
    expect(
        &w,
        "POST",
        &format!("/api/v1/tickets/{key}/read"),
        Some(&w.acme_admin),
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    let draft: Value = expect(
        &w,
        "POST",
        &thread,
        Some(&w.member),
        Some(json!({ "body": "Waiting for the sent time", "visibility": "public", "draft": true })),
        StatusCode::CREATED,
    )
    .await
    .json();
    assert_eq!(draft["state"], "draft");
    assert_eq!(
        draft["drafted_via"], "web",
        "a session drafts through the web channel"
    );
    assert_eq!(draft["sent_at"], Value::Null);
    assert_eq!(draft["sent_by_name"], Value::Null);
    let client = expect(
        &w,
        "GET",
        &format!("/api/v1/tickets/{key}"),
        Some(&w.acme_admin),
        None,
        StatusCode::OK,
    )
    .await
    .json();
    assert_eq!(
        client["unread"], false,
        "a draft does not mark the ticket unread for the client"
    );
    let draft_id = draft["id"].as_str().expect("an id").to_owned();
    // A token sends a draft only when its account is the agent that holds the ticket (docs/agents.md): a person sends it.
    expect(
        &w,
        "POST",
        &format!("{thread}/{draft_id}/send"),
        Some(&w.personal),
        None,
        StatusCode::FORBIDDEN,
    )
    .await;
    let sent = expect(
        &w,
        "POST",
        &format!("{thread}/{draft_id}/send"),
        Some(&w.member),
        None,
        StatusCode::OK,
    )
    .await
    .json();
    assert_eq!(sent["state"], "sent");
    assert_eq!(sent["sent_by_name"], "Mara Staff");
    assert!(sent["sent_at"].is_string());
    let client = expect(
        &w,
        "GET",
        &format!("/api/v1/tickets/{key}"),
        Some(&w.acme_admin),
        None,
        StatusCode::OK,
    )
    .await
    .json();
    assert_eq!(
        client["unread"], true,
        "a sent draft is someone else's new message"
    );
    assert_eq!(client["messages"][0]["body"], "Waiting for the sent time");
    assert_eq!(client["messages"][0]["author_is_staff"], true);
    assert_eq!(client["messages"][0]["author_name"], "Mara Staff");
}

#[sqlx::test(migrations = "./migrations")]
async fn status_moves_set_and_clear_the_timestamps_and_are_logged(pool: PgPool) {
    let w = World::new(pool.clone()).await;
    let ticket = tickets::create(&w.app, &w.acme_user, tickets::bug("Status rules")).await;
    let key = tickets::key(&ticket);
    let uri = format!("/api/v1/tickets/{key}");
    let id = tickets::id_of(&pool, &key).await;

    let set = |status: &str| json!({ "status": status });
    let resolved = expect(
        &w,
        "PATCH",
        &uri,
        Some(&w.member),
        Some(set("resolved")),
        StatusCode::OK,
    )
    .await
    .json();
    assert_eq!(resolved["status"], "resolved");
    assert!(resolved["resolved_at"].is_string());
    assert_eq!(resolved["closed_at"], Value::Null);

    let reopened = expect(
        &w,
        "PATCH",
        &uri,
        Some(&w.member),
        Some(set("in_progress")),
        StatusCode::OK,
    )
    .await
    .json();
    assert_eq!(
        reopened["resolved_at"],
        Value::Null,
        "reopening clears resolved_at"
    );

    let closed = expect(
        &w,
        "PATCH",
        &uri,
        Some(&w.member),
        Some(set("closed")),
        StatusCode::OK,
    )
    .await
    .json();
    assert!(closed["closed_at"].is_string());
    assert!(
        closed["resolved_at"].is_null(),
        "closing from in progress sets no resolved_at"
    );

    let rejected = expect(
        &w,
        "PATCH",
        &uri,
        Some(&w.member),
        Some(set("rejected")),
        StatusCode::OK,
    )
    .await
    .json();
    assert_eq!(
        rejected["closed_at"], closed["closed_at"],
        "moving between the two closed statuses keeps closed_at"
    );

    let triaged = expect(
        &w,
        "PATCH",
        &uri,
        Some(&w.member),
        Some(set("triaged")),
        StatusCode::OK,
    )
    .await
    .json();
    assert_eq!(
        triaged["closed_at"],
        Value::Null,
        "reopening clears closed_at"
    );

    let log = expect(
        &w,
        "GET",
        &format!("/api/v1/activity?entity_type=ticket&entity_id={id}"),
        Some(&w.member),
        None,
        StatusCode::OK,
    )
    .await
    .json();
    let changes: Vec<&Value> = log["items"]
        .as_array()
        .expect("items")
        .iter()
        .filter(|row| row["action"] == "ticket.updated")
        .collect();
    assert_eq!(
        changes.len(),
        5,
        "one ticket.updated per status move: {log}"
    );
    assert_eq!(
        changes[0]["data"]["changes"]["status"]["new"], "triaged",
        "the newest row comes first"
    );
    expect(
        &w,
        "GET",
        &format!("/api/v1/activity?entity_type=ticket&entity_id={id}"),
        Some(&w.acme_user),
        None,
        StatusCode::FORBIDDEN,
    )
    .await;
}

#[sqlx::test(migrations = "./migrations")]
async fn the_first_response_is_the_first_public_reply_sent_by_staff(pool: PgPool) {
    let w = World::new(pool.clone()).await;
    let ticket = tickets::create(&w.app, &w.acme_user, tickets::bug("First response")).await;
    let key = tickets::key(&ticket);
    let thread = format!("/api/v1/tickets/{key}/messages");
    assert_eq!(first_response(&w, &key).await, Value::Null);

    expect(
        &w,
        "POST",
        &thread,
        Some(&w.member),
        Some(json!({ "body": "Internal first.", "visibility": "internal" })),
        StatusCode::CREATED,
    )
    .await;
    assert_eq!(
        first_response(&w, &key).await,
        Value::Null,
        "an internal note is not a response"
    );

    let draft: Value = expect(
        &w,
        "POST",
        &thread,
        Some(&w.member),
        Some(json!({ "body": "Reply draft.", "visibility": "public", "draft": true })),
        StatusCode::CREATED,
    )
    .await
    .json();
    assert_eq!(
        first_response(&w, &key).await,
        Value::Null,
        "a draft is not a response"
    );

    let draft_id = draft["id"].as_str().expect("an id").to_owned();
    expect(
        &w,
        "POST",
        &format!("{thread}/{draft_id}/send"),
        Some(&w.member),
        None,
        StatusCode::OK,
    )
    .await;
    let answered = first_response(&w, &key).await;
    assert!(
        answered.is_string(),
        "sending the draft is the first response"
    );

    staff_reply(&w, &w.member, &key, "Second reply.").await;
    assert_eq!(
        first_response(&w, &key).await,
        answered,
        "a later reply keeps the first moment"
    );

    client_says(&w, &w.acme_user, &key, "Client follow-up.").await;
    assert_eq!(
        first_response(&w, &key).await,
        answered,
        "a client message is no response"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_client_message_moves_a_waiting_or_resolved_ticket_back_to_in_progress(pool: PgPool) {
    let w = World::new(pool.clone()).await;
    for status in ["waiting_client", "resolved"] {
        let ticket = tickets::create(&w.app, &w.acme_admin, tickets::bug(status)).await;
        let key = tickets::key(&ticket);
        let uri = format!("/api/v1/tickets/{key}");
        expect(
            &w,
            "PATCH",
            &uri,
            Some(&w.member),
            Some(json!({ "status": status })),
            StatusCode::OK,
        )
        .await;
        client_says(&w, &w.acme_admin, &key, "Here you go.").await;
        let after = expect(&w, "GET", &uri, Some(&w.acme_admin), None, StatusCode::OK)
            .await
            .json();
        assert_eq!(
            after["status"], "in_progress",
            "a client message on {status} moves it"
        );
        let staff = expect(&w, "GET", &uri, Some(&w.member), None, StatusCode::OK)
            .await
            .json();
        assert_eq!(
            staff["resolved_at"],
            Value::Null,
            "leaving resolved clears resolved_at"
        );
    }
    // A staff reply does not move the ticket.
    let ticket = tickets::create(&w.app, &w.acme_admin, tickets::bug("Staff reply stays")).await;
    let key = tickets::key(&ticket);
    expect(
        &w,
        "PATCH",
        &format!("/api/v1/tickets/{key}"),
        Some(&w.member),
        Some(json!({ "status": "waiting_client" })),
        StatusCode::OK,
    )
    .await;
    staff_reply(&w, &w.member, &key, "Could you check again?").await;
    let still = expect(
        &w,
        "GET",
        &format!("/api/v1/tickets/{key}"),
        Some(&w.member),
        None,
        StatusCode::OK,
    )
    .await
    .json();
    assert_eq!(still["status"], "waiting_client");
}

#[sqlx::test(migrations = "./migrations")]
async fn closed_and_rejected_tickets_take_no_client_messages(pool: PgPool) {
    let w = World::new(pool.clone()).await;
    let ticket = tickets::create(&w.app, &w.acme_user, tickets::bug("Close me")).await;
    let key = tickets::key(&ticket);
    let uri = format!("/api/v1/tickets/{key}");
    expect(
        &w,
        "PATCH",
        &uri,
        Some(&w.acme_user),
        Some(json!({ "status": "closed" })),
        StatusCode::OK,
    )
    .await;
    let refused = expect(
        &w,
        "POST",
        &format!("{uri}/messages"),
        Some(&w.acme_admin),
        Some(json!({ "body": "One more." })),
        StatusCode::CONFLICT,
    )
    .await;
    assert_eq!(refused.json()["error"]["code"], "conflict");
    expect(
        &w,
        "PATCH",
        &uri,
        Some(&w.acme_admin),
        Some(json!({ "status": "closed" })),
        StatusCode::OK,
    )
    .await;

    let rejected = tickets::create(&w.app, &w.acme_user, tickets::bug("Reject me")).await;
    let rejected_key = tickets::key(&rejected);
    let rejected_uri = format!("/api/v1/tickets/{rejected_key}");
    expect(
        &w,
        "PATCH",
        &rejected_uri,
        Some(&w.member),
        Some(json!({ "status": "rejected" })),
        StatusCode::OK,
    )
    .await;
    expect(
        &w,
        "POST",
        &format!("{rejected_uri}/messages"),
        Some(&w.acme_user),
        Some(json!({ "body": "Please reconsider." })),
        StatusCode::CONFLICT,
    )
    .await;
    // Staff may still write on a closed ticket: an internal note is allowed.
    expect(
        &w,
        "POST",
        &format!("{rejected_uri}/messages"),
        Some(&w.member),
        Some(json!({ "body": "Noted.", "visibility": "internal" })),
        StatusCode::CREATED,
    )
    .await;
    // A client closing a rejected ticket moves it to closed and keeps its closed moment.
    let before = expect(
        &w,
        "GET",
        &rejected_uri,
        Some(&w.member),
        None,
        StatusCode::OK,
    )
    .await
    .json();
    let after = expect(
        &w,
        "PATCH",
        &rejected_uri,
        Some(&w.acme_user),
        Some(json!({ "status": "closed" })),
        StatusCode::OK,
    )
    .await
    .json();
    assert_eq!(after["status"], "closed");
    let staff_after = expect(
        &w,
        "GET",
        &rejected_uri,
        Some(&w.member),
        None,
        StatusCode::OK,
    )
    .await
    .json();
    assert_eq!(staff_after["closed_at"], before["closed_at"]);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_client_may_only_close_the_ticket(pool: PgPool) {
    let w = World::new(pool.clone()).await;
    let ticket = tickets::create(&w.app, &w.acme_user, tickets::bug("Clients close")).await;
    let key = tickets::key(&ticket);
    let uri = format!("/api/v1/tickets/{key}");
    for body in [
        json!({ "title": "A new title" }),
        json!({ "description": "New text" }),
        json!({ "assignee_id": w.member_id }),
        json!({ "project": "ACM" }),
        json!({ "status": "closed", "priority": "high" }),
        json!({ "status": "resolved" }),
        json!({ "status": "in_progress" }),
    ] {
        let reply = expect(
            &w,
            "PATCH",
            &uri,
            Some(&w.acme_user),
            Some(body),
            StatusCode::FORBIDDEN,
        )
        .await;
        assert_eq!(reply.json()["error"]["code"], "forbidden");
    }
    let unchanged = expect(&w, "GET", &uri, Some(&w.member), None, StatusCode::OK)
        .await
        .json();
    assert_eq!(
        unchanged["title"], "Clients close",
        "a refused change changes nothing"
    );
    assert_eq!(unchanged["status"], "new");
    expect(
        &w,
        "PATCH",
        &uri,
        Some(&w.acme_user),
        Some(json!({})),
        StatusCode::OK,
    )
    .await;
    let closed = expect(
        &w,
        "PATCH",
        &uri,
        Some(&w.acme_user),
        Some(json!({ "status": "closed" })),
        StatusCode::OK,
    )
    .await
    .json();
    assert_eq!(closed["status"], "closed");
    // The client answer carries no close moment: response and close times are staff fields.
    assert_eq!(closed.get("closed_at"), None);
    let staff_view = expect(&w, "GET", &uri, Some(&w.member), None, StatusCode::OK)
        .await
        .json();
    assert!(
        staff_view["closed_at"].is_string(),
        "staff see the moment the ticket closed"
    );
    expect(
        &w,
        "PATCH",
        &uri,
        Some(&w.acme_admin),
        Some(json!({ "status": "closed" })),
        StatusCode::OK,
    )
    .await;
}

#[sqlx::test(migrations = "./migrations")]
async fn unread_follows_what_each_user_may_see(pool: PgPool) {
    let w = World::new(pool.clone()).await;
    let ticket = tickets::create(&w.app, &w.acme_admin, tickets::bug("Unread rules")).await;
    let key = tickets::key(&ticket);
    let uri = format!("/api/v1/tickets/{key}");
    let thread = format!("{uri}/messages");
    let read = format!("{uri}/read");

    // The creator has read it; the other client user and the staff have not.
    assert!(!unread_of(&w, &uri, &w.acme_admin).await);
    assert!(
        unread_of(&w, &uri, &w.acme_user).await,
        "a ticket another user filed is unread"
    );
    assert!(
        unread_of(&w, &uri, &w.member).await,
        "a new ticket is unread for staff who never opened it"
    );

    expect(
        &w,
        "POST",
        &read,
        Some(&w.acme_user),
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    expect(
        &w,
        "POST",
        &read,
        Some(&w.member),
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    assert!(!unread_of(&w, &uri, &w.acme_user).await);
    assert!(!unread_of(&w, &uri, &w.member).await);

    // A public reply of staff is new for the client and not for the member who wrote it.
    staff_reply(&w, &w.member, &key, "Reply from staff.").await;
    assert!(unread_of(&w, &uri, &w.acme_admin).await);
    assert!(unread_of(&w, &uri, &w.acme_user).await);
    assert!(
        !unread_of(&w, &uri, &w.member).await,
        "a member's own message is not new to the member"
    );

    expect(
        &w,
        "POST",
        &read,
        Some(&w.acme_admin),
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    expect(
        &w,
        "POST",
        &read,
        Some(&w.acme_user),
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    assert!(!unread_of(&w, &uri, &w.acme_admin).await);

    // An internal note is invisible to the client, and new for the other staff.
    expect(
        &w,
        "POST",
        &thread,
        Some(&w.member),
        Some(json!({ "body": "Internal.", "visibility": "internal" })),
        StatusCode::CREATED,
    )
    .await;
    assert!(
        !unread_of(&w, &uri, &w.acme_admin).await,
        "an internal note does not reach the client"
    );
    assert!(
        unread_of(&w, &uri, &w.admin).await,
        "another staff member sees the note as new"
    );
    assert!(!unread_of(&w, &uri, &w.member).await);

    // A draft is not new for the client until it is sent, and then it is.
    let draft: Value = expect(
        &w,
        "POST",
        &thread,
        Some(&w.member),
        Some(json!({ "body": "Later.", "visibility": "public", "draft": true })),
        StatusCode::CREATED,
    )
    .await
    .json();
    assert!(!unread_of(&w, &uri, &w.acme_admin).await);
    let draft_id = draft["id"].as_str().expect("an id").to_owned();
    expect(
        &w,
        "POST",
        &format!("{thread}/{draft_id}/send"),
        Some(&w.member),
        None,
        StatusCode::OK,
    )
    .await;
    assert!(unread_of(&w, &uri, &w.acme_admin).await);

    // The client's own message is not new to that client, but the others read after it are.
    client_says(&w, &w.acme_admin, &key, "My own message.").await;
    assert!(
        unread_of(&w, &uri, &w.acme_user).await,
        "another client user sees it as new"
    );
    expect(
        &w,
        "POST",
        &read,
        Some(&w.acme_admin),
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    expect(
        &w,
        "POST",
        &read,
        Some(&w.acme_admin),
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    assert!(
        !unread_of(&w, &uri, &w.acme_admin).await,
        "marking read twice changes nothing"
    );

    // Globex does not see the ticket at all, so it has no unread mark there.
    expect(
        &w,
        "POST",
        &read,
        Some(&w.globex_admin),
        None,
        StatusCode::NOT_FOUND,
    )
    .await;
}

#[sqlx::test(migrations = "./migrations")]
async fn the_unread_filter_splits_the_list(pool: PgPool) {
    let w = World::new(pool.clone()).await;
    let first =
        tickets::key(&tickets::create(&w.app, &w.acme_admin, tickets::bug("First one")).await);
    let second =
        tickets::key(&tickets::create(&w.app, &w.acme_admin, tickets::bug("Second one")).await);
    expect(
        &w,
        "POST",
        &format!("/api/v1/tickets/{first}/read"),
        Some(&w.member),
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    let unread = expect(
        &w,
        "GET",
        "/api/v1/tickets?unread=true",
        Some(&w.member),
        None,
        StatusCode::OK,
    )
    .await
    .json();
    assert_eq!(unread["total"], 1);
    assert_eq!(unread["items"][0]["key"], second.as_str());
    let read = expect(
        &w,
        "GET",
        "/api/v1/tickets?unread=false",
        Some(&w.member),
        None,
        StatusCode::OK,
    )
    .await
    .json();
    assert_eq!(read["items"][0]["key"], first.as_str());
    let client = expect(
        &w,
        "GET",
        "/api/v1/tickets?unread=true",
        Some(&w.acme_user),
        None,
        StatusCode::OK,
    )
    .await
    .json();
    assert_eq!(client["total"], 2, "the other client user has read neither");
}

#[sqlx::test(migrations = "./migrations")]
async fn the_list_filters_sorts_and_pages(pool: PgPool) {
    let w = World::new(pool.clone()).await;
    let login = tickets::create(&w.app, &w.acme_admin, json!({ "kind": "bug", "title": "Login fails", "description": "x", "priority": "high", "project": "ACM" })).await;
    let invoice = tickets::create(&w.app, &w.acme_admin, json!({ "kind": "improvement", "title": "Invoice export", "description": "x", "priority": "low", "project": "ACM" })).await;
    let slow = tickets::create(&w.app, &w.acme_admin, json!({ "kind": "bug", "title": "Login slow", "description": "x", "priority": "medium", "project": "ACM" })).await;
    let login_key = tickets::key(&login);
    let slow_key = tickets::key(&slow);
    // Assign the slow login to the member, and close the invoice ticket.
    expect(
        &w,
        "PATCH",
        &format!("/api/v1/tickets/{slow_key}"),
        Some(&w.member),
        Some(json!({ "assignee_id": w.member_id })),
        StatusCode::OK,
    )
    .await;
    expect(
        &w,
        "PATCH",
        &format!("/api/v1/tickets/{}", tickets::key(&invoice)),
        Some(&w.member),
        Some(json!({ "status": "closed" })),
        StatusCode::OK,
    )
    .await;

    let all = list_get(&w, "/api/v1/tickets", &w.member).await.json();
    assert_eq!(all["total"], 3);
    assert_eq!(
        keys_of(
            &list_get(&w, "/api/v1/tickets?q=login", &w.member)
                .await
                .json()
        )
        .len(),
        2,
        "free text matches titles"
    );
    assert_eq!(
        keys_of(
            &list_get(
                &w,
                &format!("/api/v1/tickets?q={}", login_key.to_lowercase()),
                &w.member
            )
            .await
            .json()
        ),
        vec![login_key.clone()],
        "free text matches keys"
    );
    assert_eq!(
        keys_of(
            &list_get(&w, "/api/v1/tickets?kind=bug", &w.member)
                .await
                .json()
        )
        .len(),
        2
    );
    assert_eq!(
        keys_of(
            &list_get(&w, "/api/v1/tickets?priority=high", &w.member)
                .await
                .json()
        ),
        vec![login_key.clone()]
    );
    assert_eq!(
        list_get(&w, "/api/v1/tickets?status=closed", &w.member)
            .await
            .json()["total"],
        1
    );
    assert_eq!(
        list_get(&w, "/api/v1/tickets?status=new&status=closed", &w.member)
            .await
            .json()["total"],
        3,
        "statuses repeat"
    );
    assert_eq!(
        list_get(&w, "/api/v1/tickets?project=ACM", &w.member)
            .await
            .json()["total"],
        3
    );
    assert_eq!(
        list_get(&w, "/api/v1/tickets?project=GLX", &w.member)
            .await
            .json()["total"],
        0,
        "another project matches nothing"
    );
    assert_eq!(
        list_get(
            &w,
            &format!("/api/v1/tickets?client_id={}", w.acme),
            &w.member
        )
        .await
        .json()["total"],
        3
    );
    assert_eq!(
        list_get(&w, "/api/v1/tickets?assignee=me", &w.member)
            .await
            .json()["total"],
        1
    );
    assert_eq!(
        list_get(&w, "/api/v1/tickets?assignee=none", &w.member)
            .await
            .json()["total"],
        2
    );
    assert_eq!(
        list_get(&w, "/api/v1/tickets?sort=title", &w.member)
            .await
            .json()["items"][0]["title"],
        "Invoice export"
    );
    assert_eq!(
        list_get(&w, "/api/v1/tickets?sort=-priority", &w.member)
            .await
            .json()["items"][0]["priority"],
        "high"
    );
    let page = list_get(&w, "/api/v1/tickets?limit=2&offset=0&sort=title", &w.member)
        .await
        .json();
    assert_eq!(page["items"].as_array().expect("items").len(), 2);
    assert_eq!(
        page["total"], 3,
        "the total counts every match, not the page"
    );
    assert_eq!(
        list_get(&w, "/api/v1/tickets?limit=0", &w.member)
            .await
            .status,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    // A client sees its own client's tickets, and may not filter by client or assignee.
    let client = list_get(&w, "/api/v1/tickets", &w.acme_user).await.json();
    assert_eq!(client["total"], 3);
    let globex = list_get(&w, "/api/v1/tickets", &w.globex_admin)
        .await
        .json();
    assert_eq!(globex["total"], 0);
    expect(
        &w,
        "GET",
        &format!("/api/v1/tickets?client_id={}", w.acme),
        Some(&w.acme_user),
        None,
        StatusCode::FORBIDDEN,
    )
    .await;
    expect(
        &w,
        "GET",
        "/api/v1/tickets?assignee=me",
        Some(&w.acme_user),
        None,
        StatusCode::FORBIDDEN,
    )
    .await;
}

#[sqlx::test(migrations = "./migrations")]
async fn the_thread_is_bounded_to_the_newest_fifty_and_drafts_are_kept_apart(pool: PgPool) {
    let w = World::new(pool.clone()).await;
    let ticket = tickets::create(&w.app, &w.acme_admin, tickets::bug("Long thread")).await;
    let key = tickets::key(&ticket);
    let uri = format!("/api/v1/tickets/{key}");
    expect(
        &w,
        "POST",
        &format!("{uri}/messages"),
        Some(&w.member),
        Some(json!({ "body": "Draft kept apart.", "visibility": "public", "draft": true })),
        StatusCode::CREATED,
    )
    .await;
    for index in 0..55 {
        client_says(&w, &w.acme_admin, &key, &format!("m{index}")).await;
    }
    let client = expect(&w, "GET", &uri, Some(&w.acme_user), None, StatusCode::OK)
        .await
        .json();
    assert_eq!(client["messages_total"], 55);
    assert_eq!(client["messages_truncated"], true);
    let bodies: Vec<&str> = client["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .map(|m| m["body"].as_str().expect("a body"))
        .collect();
    assert_eq!(bodies.len(), 50);
    assert_eq!(
        bodies.first().copied(),
        Some("m5"),
        "the newest 50, oldest first"
    );
    assert_eq!(bodies.last().copied(), Some("m54"));

    let staff = expect(&w, "GET", &uri, Some(&w.member), None, StatusCode::OK)
        .await
        .json();
    assert_eq!(
        staff["messages_total"], 55,
        "the staff total counts the sent messages"
    );
    assert_eq!(staff["messages"].as_array().expect("messages").len(), 50);
    assert_eq!(
        staff["drafts"].as_array().expect("drafts").len(),
        1,
        "the draft is listed apart, however old"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_draft_rules_edit_send_and_discard(pool: PgPool) {
    let w = World::new(pool.clone()).await;
    let ticket = tickets::create(&w.app, &w.acme_admin, tickets::bug("Draft rules")).await;
    let key = tickets::key(&ticket);
    let thread = format!("/api/v1/tickets/{key}/messages");
    let draft: Value = expect(
        &w,
        "POST",
        &thread,
        Some(&w.member),
        Some(json!({ "body": "First text", "visibility": "public", "draft": true })),
        StatusCode::CREATED,
    )
    .await
    .json();
    let draft_id = draft["id"].as_str().expect("an id").to_owned();
    let draft_uri = format!("{thread}/{draft_id}");

    // Any staff member may edit a draft; the text is trimmed; a missing text is refused.
    let edited = expect(
        &w,
        "PATCH",
        &draft_uri,
        Some(&w.admin),
        Some(json!({ "body": "  Edited text  " })),
        StatusCode::OK,
    )
    .await
    .json();
    assert_eq!(edited["body"], "Edited text");
    expect(
        &w,
        "PATCH",
        &draft_uri,
        Some(&w.member),
        Some(json!({ "body": "" })),
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;

    // A draft of another ticket is not found through this ticket's key.
    let other =
        tickets::key(&tickets::create(&w.app, &w.acme_admin, tickets::bug("Other ticket")).await);
    expect(
        &w,
        "PATCH",
        &format!("/api/v1/tickets/{other}/messages/{draft_id}"),
        Some(&w.member),
        Some(json!({ "body": "x" })),
        StatusCode::NOT_FOUND,
    )
    .await;
    expect(
        &w,
        "POST",
        &format!("/api/v1/tickets/{other}/messages/{draft_id}/send"),
        Some(&w.member),
        None,
        StatusCode::NOT_FOUND,
    )
    .await;
    expect(
        &w,
        "PATCH",
        &format!("{thread}/not-an-id"),
        Some(&w.member),
        Some(json!({ "body": "x" })),
        StatusCode::NOT_FOUND,
    )
    .await;

    // Sent once, a message is no draft: it cannot be edited, sent again or discarded.
    expect(
        &w,
        "POST",
        &format!("{draft_uri}/send"),
        Some(&w.member),
        None,
        StatusCode::OK,
    )
    .await;
    expect(
        &w,
        "PATCH",
        &draft_uri,
        Some(&w.member),
        Some(json!({ "body": "Too late" })),
        StatusCode::CONFLICT,
    )
    .await;
    expect(
        &w,
        "POST",
        &format!("{draft_uri}/send"),
        Some(&w.member),
        None,
        StatusCode::CONFLICT,
    )
    .await;
    expect(
        &w,
        "DELETE",
        &draft_uri,
        Some(&w.member),
        None,
        StatusCode::CONFLICT,
    )
    .await;

    // A second draft can be discarded once, and then it is gone.
    let second: Value = expect(
        &w,
        "POST",
        &thread,
        Some(&w.member),
        Some(json!({ "body": "Throwaway", "visibility": "public", "draft": true })),
        StatusCode::CREATED,
    )
    .await
    .json();
    let second_uri = format!("{thread}/{}", second["id"].as_str().expect("an id"));
    expect(
        &w,
        "DELETE",
        &second_uri,
        Some(&w.member),
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    expect(
        &w,
        "DELETE",
        &second_uri,
        Some(&w.member),
        None,
        StatusCode::NOT_FOUND,
    )
    .await;
    let detail = expect(
        &w,
        "GET",
        &format!("/api/v1/tickets/{key}"),
        Some(&w.member),
        None,
        StatusCode::OK,
    )
    .await
    .json();
    assert_eq!(detail["drafts"], json!([]), "a discarded draft is gone");
    let activity = expect(
        &w,
        "GET",
        &format!(
            "/api/v1/activity?entity_type=ticket&entity_id={}",
            tickets::id_of(&pool, &key).await
        ),
        Some(&w.member),
        None,
        StatusCode::OK,
    )
    .await
    .json();
    let actions: Vec<&str> = activity["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|row| row["action"].as_str().expect("an action"))
        .collect();
    for action in [
        "ticket.created",
        "ticket.draft_created",
        "ticket.draft_sent",
        "ticket.draft_discarded",
    ] {
        assert!(actions.contains(&action), "{action} is logged: {actions:?}");
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn the_attachments_of_a_discarded_draft_are_removed_with_it(pool: PgPool) {
    let w = World::new(pool.clone()).await;
    let ticket = tickets::create(&w.app, &w.acme_admin, tickets::bug("Attachments")).await;
    let key = tickets::key(&ticket);
    let ticket_id = tickets::id_of(&pool, &key).await;
    let draft: Value = expect(
        &w,
        "POST",
        &format!("/api/v1/tickets/{key}/messages"),
        Some(&w.member),
        Some(json!({ "body": "With a file", "visibility": "public", "draft": true })),
        StatusCode::CREATED,
    )
    .await
    .json();
    let draft_id: Uuid = draft["id"]
        .as_str()
        .expect("an id")
        .parse()
        .expect("a uuid");
    tickets::insert_attachment(&pool, ticket_id, Some(draft_id), "stays-out.png").await;
    expect(
        &w,
        "DELETE",
        &format!("/api/v1/tickets/{key}/messages/{draft_id}"),
        Some(&w.member),
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM attachments WHERE ticket_id = $1")
        .bind(ticket_id)
        .fetch_one(&pool)
        .await
        .expect("a count");
    assert_eq!(
        left, 0,
        "the draft's attachment row is removed, not left on the ticket"
    );
    let client = expect(
        &w,
        "GET",
        &format!("/api/v1/tickets/{key}"),
        Some(&w.acme_admin),
        None,
        StatusCode::OK,
    )
    .await;
    assert!(!client.text().contains("stays-out.png"));
}

#[sqlx::test(migrations = "./migrations")]
async fn a_linked_task_shows_in_the_staff_detail_only(pool: PgPool) {
    let w = World::new(pool.clone()).await;
    let ticket = tickets::create(&w.app, &w.acme_admin, tickets::bug("Linked task")).await;
    let key = tickets::key(&ticket);
    let task = work::task(&w.app, &w.member, "ACM", "Fix the login").await;
    let task_id: Uuid = task["id"].as_str().expect("an id").parse().expect("a uuid");
    tickets::link_task(&pool, task_id, tickets::id_of(&pool, &key).await).await;
    let staff = expect(
        &w,
        "GET",
        &format!("/api/v1/tickets/{key}"),
        Some(&w.member),
        None,
        StatusCode::OK,
    )
    .await
    .json();
    assert_eq!(staff["linked_tasks"][0]["key"], "ACM-1");
    assert_eq!(staff["linked_tasks"][0]["title"], "Fix the login");
    assert_eq!(staff["linked_tasks"][0]["logged_minutes"], 0);
    assert_eq!(staff["logged_minutes"], 0);
    let client = expect(
        &w,
        "GET",
        &format!("/api/v1/tickets/{key}"),
        Some(&w.acme_admin),
        None,
        StatusCode::OK,
    )
    .await;
    assert!(
        !client.text().contains("Fix the login"),
        "a client never sees a linked task"
    );
    assert!(!client.text().contains("linked_tasks"));
}

#[sqlx::test(migrations = "./migrations")]
async fn a_client_list_row_cuts_the_description_and_the_detail_has_all_of_it(pool: PgPool) {
    let w = World::new(pool.clone()).await;
    let long = "d".repeat(1_000);
    let created = tickets::create(
        &w.app,
        &w.acme_user,
        json!({ "kind": "question", "title": "Long text", "description": long }),
    )
    .await;
    let key = tickets::key(&created);
    let list = expect(
        &w,
        "GET",
        "/api/v1/tickets",
        Some(&w.acme_admin),
        None,
        StatusCode::OK,
    )
    .await
    .json();
    let row = &list["items"][0];
    assert_eq!(
        row["description"].as_str().expect("text").chars().count(),
        500
    );
    assert_eq!(row["description_truncated"], true);
    let detail = expect(
        &w,
        "GET",
        &format!("/api/v1/tickets/{key}"),
        Some(&w.acme_admin),
        None,
        StatusCode::OK,
    )
    .await
    .json();
    assert_eq!(
        detail["description"]
            .as_str()
            .expect("text")
            .chars()
            .count(),
        1_000
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn updated_at_moves_only_for_a_change_a_client_can_see(pool: PgPool) {
    let w = World::new(pool.clone()).await;
    let ticket = tickets::create(&w.app, &w.acme_user, tickets::bug("Quiet changes")).await;
    let key = tickets::key(&ticket);
    let uri = format!("/api/v1/tickets/{key}");
    let before = expect(&w, "GET", &uri, Some(&w.member), None, StatusCode::OK)
        .await
        .json()["updated_at"]
        .clone();
    expect(
        &w,
        "POST",
        &format!("{uri}/messages"),
        Some(&w.member),
        Some(json!({ "body": "Internal only.", "visibility": "internal" })),
        StatusCode::CREATED,
    )
    .await;
    let draft: Value = expect(
        &w,
        "POST",
        &format!("{uri}/messages"),
        Some(&w.member),
        Some(json!({ "body": "Draft.", "visibility": "public", "draft": true })),
        StatusCode::CREATED,
    )
    .await
    .json();
    expect(
        &w,
        "PATCH",
        &format!("{uri}/messages/{}", draft["id"].as_str().expect("an id")),
        Some(&w.member),
        Some(json!({ "body": "Draft edited." })),
        StatusCode::OK,
    )
    .await;
    expect(
        &w,
        "PATCH",
        &uri,
        Some(&w.member),
        Some(json!({ "assignee_id": w.admin_id })),
        StatusCode::OK,
    )
    .await;
    let after_quiet = expect(&w, "GET", &uri, Some(&w.member), None, StatusCode::OK)
        .await
        .json();
    assert_eq!(
        after_quiet["updated_at"], before,
        "an internal note, a draft and an assignee change are not visible to clients"
    );
    assert_eq!(
        after_quiet["assignee_name"], "Bare Fixture",
        "the assignee is set"
    );

    expect(
        &w,
        "PATCH",
        &uri,
        Some(&w.member),
        Some(json!({ "priority": "urgent" })),
        StatusCode::OK,
    )
    .await;
    let after_visible = expect(&w, "GET", &uri, Some(&w.member), None, StatusCode::OK)
        .await
        .json();
    assert_ne!(
        after_visible["updated_at"], before,
        "a priority change is visible to the client"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_personal_token_reads_no_ticket_of_a_client_without_ai_consent(pool: PgPool) {
    let w = World::new(pool.clone()).await;
    // Acme has no AI consent (the fixture default). The personal token is an AI-facing caller, so every read of its tickets is
    // refused, over REST as over MCP (milestone M3-C, security review); the app's session is not limited.
    let key =
        tickets::key(&tickets::create(&w.app, &w.acme_admin, tickets::bug("Refused title")).await);
    let id = tickets::id_of(&pool, &key).await;
    let personal = Some(w.personal.as_str());

    expect(
        &w,
        "GET",
        &format!("/api/v1/tickets/{key}"),
        personal,
        None,
        StatusCode::CONFLICT,
    )
    .await;
    let list = expect(&w, "GET", "/api/v1/tickets", personal, None, StatusCode::OK)
        .await
        .json();
    assert_eq!(
        list["total"], 0,
        "the list leaves the refused ticket out: {list}"
    );
    expect(
        &w,
        "GET",
        &format!("/api/v1/tickets/similar?client_id={}&title=Refused", w.acme),
        personal,
        None,
        StatusCode::CONFLICT,
    )
    .await;
    let rows = expect(
        &w,
        "GET",
        &format!("/api/v1/activity?entity_type=ticket&entity_id={id}"),
        personal,
        None,
        StatusCode::OK,
    )
    .await
    .json();
    assert_eq!(
        rows["total"], 0,
        "no activity row of the ticket reaches the token: {rows}"
    );
    let session_rows = expect(
        &w,
        "GET",
        &format!("/api/v1/activity?entity_type=ticket&entity_id={id}"),
        Some(&w.member),
        None,
        StatusCode::OK,
    )
    .await
    .json();
    assert!(
        session_rows["total"].as_i64().unwrap_or(0) > 0,
        "{session_rows}"
    );
    expect(
        &w,
        "POST",
        &format!("/api/v1/tickets/{key}/messages"),
        personal,
        Some(json!({ "body": "Internal.", "visibility": "internal" })),
        StatusCode::CONFLICT,
    )
    .await;
    expect(
        &w,
        "GET",
        &format!("/api/v1/tickets/{key}"),
        Some(&w.member),
        None,
        StatusCode::OK,
    )
    .await;

    // Once the client gives consent, the same token reads the ticket.
    tickets::set_ai_consent(&pool, w.acme, true).await;
    expect(
        &w,
        "GET",
        &format!("/api/v1/tickets/{key}"),
        personal,
        None,
        StatusCode::OK,
    )
    .await;
}

#[sqlx::test(migrations = "./migrations")]
async fn a_rest_reply_with_a_personal_token_cannot_name_another_clients_ticket(pool: PgPool) {
    let w = World::new(pool.clone()).await;
    tickets::set_ai_consent(&pool, w.acme, true).await;
    let key =
        tickets::key(&tickets::create(&w.app, &w.acme_admin, tickets::bug("Acme first")).await);
    let own =
        tickets::key(&tickets::create(&w.app, &w.acme_admin, tickets::bug("Acme second")).await);
    let foreign =
        tickets::key(&tickets::create(&w.app, &w.globex_admin, tickets::bug("Globex")).await);
    let thread = format!("/api/v1/tickets/{key}/messages");

    // A public message that an AI-facing call writes (a personal token) names no other client's ticket: `validation` on body.
    let refused = expect(
        &w,
        "POST",
        &thread,
        Some(&w.personal),
        Some(json!({ "body": format!("The same as {foreign}."), "visibility": "public", "draft": true })),
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;
    assert!(
        refused.json()["error"]["fields"]["body"].is_string(),
        "{}",
        refused.text()
    );

    // The app's session is a person, so the same text is up to that person.
    expect(
        &w,
        "POST",
        &thread,
        Some(&w.member),
        Some(json!({ "body": format!("The same as {foreign}."), "visibility": "public", "draft": true })),
        StatusCode::CREATED,
    )
    .await;

    // The client's own ticket is fine for the personal token.
    expect(
        &w,
        "POST",
        &thread,
        Some(&w.personal),
        Some(json!({ "body": format!("See {own}."), "visibility": "public", "draft": true })),
        StatusCode::CREATED,
    )
    .await;
}

#[sqlx::test(migrations = "./migrations")]
async fn a_client_user_is_limited_in_its_writes_per_window_and_staff_are_not(pool: PgPool) {
    let w = World::new(pool.clone()).await;
    let limit = taskel_server::state::CLIENT_WRITES_MAX;
    for _ in 0..limit {
        tickets::create(&w.app, &w.acme_user, tickets::bug("Within the limit")).await;
    }

    // The next write of the same client user is refused for the rest of the window, with the seconds to wait.
    let refused = work::call(
        &w.app,
        "POST",
        "/api/v1/tickets",
        Some(&w.acme_user),
        Some(tickets::bug("Over the limit")),
    )
    .await;
    assert_eq!(
        refused.status,
        StatusCode::TOO_MANY_REQUESTS,
        "{}",
        refused.text()
    );
    assert_eq!(refused.json()["error"]["code"], "rate_limited");
    let wait: u64 = refused
        .header(axum::http::header::RETRY_AFTER)
        .expect("a Retry-After")
        .parse()
        .expect("whole seconds");
    assert!(wait >= 1, "{wait}");
    let held: i64 =
        sqlx::query_scalar("SELECT count(*) FROM tickets WHERE title = 'Over the limit'")
            .fetch_one(&pool)
            .await
            .expect("a count");
    assert_eq!(held, 0, "a refused write makes nothing");

    // Staff are not limited by this count, and another client user counts on its own.
    expect(&w, "POST", "/api/v1/tickets", Some(&w.member), Some(json!({ "client_id": w.acme, "kind": "question", "title": "Staff filing", "description": "Not limited." })), StatusCode::CREATED).await;
    expect(
        &w,
        "POST",
        "/api/v1/tickets",
        Some(&w.acme_admin),
        Some(tickets::bug("Another user")),
        StatusCode::CREATED,
    )
    .await;
}

#[sqlx::test(migrations = "./migrations")]
async fn a_client_cannot_hold_more_open_tickets_than_the_cap(pool: PgPool) {
    let w = World::new(pool.clone()).await;
    let cap = taskel_server::domain::tickets::MAX_OPEN_TICKETS_PER_CLIENT;
    // Fill the client with open tickets directly (SQL fixture): the cap is counted over the open statuses.
    sqlx::query(
        "INSERT INTO tickets (id, client_id, kind, title, description) \
         SELECT gen_random_uuid(), $1, 'bug', 'Filler ' || g, 'Filler' FROM generate_series(1, $2) AS g",
    )
    .bind(w.acme)
    .bind(cap)
    .execute(&pool)
    .await
    .expect("the tickets are inserted");

    let refused = work::call(
        &w.app,
        "POST",
        "/api/v1/tickets",
        Some(&w.acme_user),
        Some(tickets::bug("One more")),
    )
    .await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text());

    // A closed ticket no longer counts as open, so the client may file again.
    sqlx::query("UPDATE tickets SET status = 'closed' WHERE id = (SELECT id FROM tickets WHERE client_id = $1 LIMIT 1)")
        .bind(w.acme)
        .execute(&pool)
        .await
        .expect("a ticket is closed");
    tickets::create(&w.app, &w.acme_user, tickets::bug("Filed after a close")).await;

    // Staff are not capped.
    expect(&w, "POST", "/api/v1/tickets", Some(&w.member), Some(json!({ "client_id": w.acme, "kind": "question", "title": "Staff over the cap", "description": "Not capped." })), StatusCode::CREATED).await;
}

#[sqlx::test(migrations = "./migrations")]
async fn a_client_never_sees_a_project_of_another_client_on_its_tickets(pool: PgPool) {
    let w = World::new(pool.clone()).await;
    let ticket = tickets::create(
        &w.app,
        &w.acme_admin,
        json!({ "kind": "bug", "title": "Linked to ACM", "description": "The page is blank.", "project": "ACM" }),
    )
    .await;
    let key = tickets::key(&ticket);
    assert_eq!(
        ticket["project_key"], "ACM",
        "a client sees its own project"
    );

    // The project now belongs to Globex, as an old write would leave it (SQL, so the domain's refusal does not run): a client of
    // Acme must not see Globex's project on its ticket (security review).
    sqlx::query("UPDATE projects SET client_id = (SELECT id FROM clients WHERE slug = 'globex') WHERE key = 'ACM'")
        .execute(&pool)
        .await
        .expect("the project moves");
    let detail = expect(
        &w,
        "GET",
        &format!("/api/v1/tickets/{key}"),
        Some(&w.acme_admin),
        None,
        StatusCode::OK,
    )
    .await
    .json();
    assert!(detail["project_key"].is_null(), "{detail}");
    assert!(detail["project_name"].is_null(), "{detail}");
    let list = expect(
        &w,
        "GET",
        "/api/v1/tickets",
        Some(&w.acme_user),
        None,
        StatusCode::OK,
    )
    .await
    .json();
    assert!(list["items"][0]["project_key"].is_null(), "{list}");
    assert!(list["items"][0]["project_name"].is_null(), "{list}");
}
