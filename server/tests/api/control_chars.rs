//! Control characters in the text fields and the search texts (milestone M4-0S, item 2). NUL and the other control characters,
//! except tab, line feed and carriage return, are refused as `validation` on the field that holds them, in every text that a
//! person writes and in every search text. Before this, a JSON `\u0000` reached PostgreSQL and answered a server error.

use axum::{Router, http::StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use taskel_server::domain::common::UserRole;
use uuid::Uuid;

use crate::common::{Reply, app, seed, tickets, work};

/// The people of the tests: an administrator, and a client user of Acme who files tickets.
struct World {
    app: Router,
    admin: String,
    acme: Uuid,
    acme_user: String,
}

async fn world(pool: &PgPool) -> World {
    let admin = seed::staff(pool, "admin@taskel.test", UserRole::Admin).await;
    let acme = seed::client(pool, "Acme", "acme").await;
    let acme_user = seed::client_user(pool, acme, "user@acme.test", UserRole::ClientUser).await;
    World {
        app: app(pool.clone()),
        admin: seed::session_for(pool, admin).await,
        acme,
        acme_user: seed::session_for(pool, acme_user).await,
    }
}

/// A write or a search that the API refuses on `field`: `validation` (422) with that field named.
fn refused_on(reply: &Reply, field: &str) {
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{field}: {}",
        reply.text()
    );
    assert!(
        reply.json()["error"]["fields"][field].is_string(),
        "{field} is named: {}",
        reply.text()
    );
}

/// One request with `token` and a JSON `body`.
async fn send_json(w: &World, method: &str, uri: &str, token: &str, body: Value) -> Reply {
    work::call(&w.app, method, uri, Some(token), Some(body)).await
}

/// A bug report that a client files, with the given title and description.
fn bug(title: &str, description: &str) -> Value {
    json!({ "kind": "bug", "title": title, "description": description })
}

#[sqlx::test(migrations = "./migrations")]
async fn a_control_character_in_a_ticket_or_its_message_is_refused_on_its_field(pool: PgPool) {
    let w = world(&pool).await;

    refused_on(
        &send_json(
            &w,
            "POST",
            "/api/v1/tickets",
            &w.acme_user,
            bug("Bad\u{0}title", "The page fails."),
        )
        .await,
        "title",
    );
    refused_on(
        &send_json(
            &w,
            "POST",
            "/api/v1/tickets",
            &w.acme_user,
            bug("Good title", "The page\u{1b} fails."),
        )
        .await,
        "description",
    );
    refused_on(
        &send_json(
            &w,
            "POST",
            "/api/v1/tickets",
            &w.acme_user,
            json!({
                "kind": "bug",
                "title": "Good title",
                "description": "The page fails.",
                "environment": "Linux\u{7f}",
            }),
        )
        .await,
        "environment",
    );
    refused_on(
        &send_json(
            &w,
            "POST",
            "/api/v1/tickets",
            &w.acme_user,
            json!({
                "kind": "bug",
                "title": "Good title",
                "description": "The page fails.",
                "steps_to_reproduce": "1. Open it\u{0}",
            }),
        )
        .await,
        "steps_to_reproduce",
    );

    // Tab, line feed and carriage return are text, as they always were.
    let kept = send_json(
        &w,
        "POST",
        "/api/v1/tickets",
        &w.acme_user,
        bug("Tabs\tand lines", "Line one\nLine\ttwo\r\nLine three"),
    )
    .await;
    assert_eq!(kept.status, StatusCode::CREATED, "{}", kept.text());
    let key = tickets::key(&kept.json());

    refused_on(
        &send_json(
            &w,
            "POST",
            &format!("/api/v1/tickets/{key}/messages"),
            &w.acme_user,
            json!({ "body": "Thanks\u{0}" }),
        )
        .await,
        "body",
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_control_character_in_a_task_comment_or_time_note_is_refused(pool: PgPool) {
    let w = world(&pool).await;
    work::project(&w.app, &w.admin, "WEB", None).await;
    let task = work::task(&w.app, &w.admin, "WEB", "Board").await;
    let key = task["key"].as_str().expect("a key").to_owned();

    refused_on(
        &send_json(
            &w,
            "POST",
            "/api/v1/tasks",
            &w.admin,
            json!({ "project": "WEB", "title": "Bad\u{0}" }),
        )
        .await,
        "title",
    );
    refused_on(
        &send_json(
            &w,
            "POST",
            "/api/v1/tasks",
            &w.admin,
            json!({ "project": "WEB", "title": "Good", "description": "Bad\u{0}" }),
        )
        .await,
        "description",
    );
    refused_on(
        &send_json(
            &w,
            "POST",
            &format!("/api/v1/tasks/{key}/comments"),
            &w.admin,
            json!({ "body": "Bad\u{0}" }),
        )
        .await,
        "body",
    );
    refused_on(
        &send_json(
            &w,
            "POST",
            "/api/v1/time-entries",
            &w.admin,
            json!({ "task": key, "date": "2026-11-10", "minutes": 30, "note": "Bad\u{0}" }),
        )
        .await,
        "note",
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_control_character_in_a_project_client_person_or_token_name_is_refused(pool: PgPool) {
    let w = world(&pool).await;

    refused_on(
        &send_json(
            &w,
            "POST",
            "/api/v1/projects",
            &w.admin,
            json!({ "key": "CTL", "name": "Bad\u{0}" }),
        )
        .await,
        "name",
    );
    refused_on(
        &send_json(
            &w,
            "POST",
            "/api/v1/projects",
            &w.admin,
            json!({ "key": "CTL", "name": "Good", "description": "Bad\u{7}" }),
        )
        .await,
        "description",
    );
    refused_on(
        &send_json(
            &w,
            "POST",
            "/api/v1/clients",
            &w.admin,
            json!({ "name": "Bad\u{0}" }),
        )
        .await,
        "name",
    );
    refused_on(
        &send_json(
            &w,
            "POST",
            "/api/v1/users",
            &w.admin,
            json!({
                "email": "new@taskel.test",
                "name": "Bad\u{0}",
                "kind": "staff",
                "role": "member",
            }),
        )
        .await,
        "name",
    );
    refused_on(
        &send_json(
            &w,
            "POST",
            "/api/v1/auth/tokens",
            &w.admin,
            json!({ "name": "Laptop\u{0}" }),
        )
        .await,
        "name",
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_control_character_in_a_search_is_refused_on_q_and_a_tab_is_only_a_blank(pool: PgPool) {
    let w = world(&pool).await;

    for uri in [
        "/api/v1/tickets?q=%00",
        "/api/v1/tasks?q=%01",
        "/api/v1/projects?q=%00",
        "/api/v1/clients?q=%00",
        "/api/v1/users?q=%00",
    ] {
        let reply = work::call(&w.app, "GET", uri, Some(&w.admin), None).await;
        refused_on(&reply, "q");
    }

    // A tab is allowed, and a search of blanks is no filter.
    let blank = work::call(&w.app, "GET", "/api/v1/tasks?q=%09", Some(&w.admin), None).await;
    assert_eq!(blank.status, StatusCode::OK, "{}", blank.text());
}

#[sqlx::test(migrations = "./migrations")]
async fn a_control_character_in_a_similar_title_is_refused_on_title(pool: PgPool) {
    let w = world(&pool).await;
    let uri = format!("/api/v1/tickets/similar?client_id={}&title=%00", w.acme);
    let reply = work::call(&w.app, "GET", &uri, Some(&w.admin), None).await;
    refused_on(&reply, "title");
}

#[sqlx::test(migrations = "./migrations")]
async fn no_text_of_a_request_reaches_the_database_with_a_control_character(pool: PgPool) {
    // Milestone M6-0S, item 5: every text of a request is checked before a query uses it. A NUL in a query value, a path segment, a
    // body or a sign-in address is a client error on its field, never a server error (PostgreSQL cannot store a NUL, so a text that
    // reached a query answered 500).
    let w = world(&pool).await;
    let nul = "\u{0}";

    // Query values of the lists, the reports and the activity log.
    for uri in [
        "/api/v1/activity?entity_type=%00",
        "/api/v1/activity?entity_key=%00",
        "/api/v1/tasks?project=%00",
        "/api/v1/tasks?assignee=%00",
        "/api/v1/tasks?sort=%00",
        "/api/v1/tickets?project=%00",
        "/api/v1/tickets?assignee=%00",
        "/api/v1/tickets?sort=%00",
        "/api/v1/time-entries?project=%00",
        "/api/v1/time-entries?task=%00",
        "/api/v1/time-entries?user_id=%00",
        "/api/v1/reports/time?project=%00",
        "/api/v1/reports/time?client_id=%00",
        "/api/v1/reports/time?user_id=%00",
        "/api/v1/reports/time?group_by=%00",
        "/api/v1/reports/time?split_by=%00",
        "/api/v1/reports/time.csv?separator=%00",
        "/api/v1/reports/summary?project=%00",
        "/api/v1/reports/tasks?project=%00",
        "/api/v1/reports/tickets?client_id=%00",
    ] {
        let reply = work::call(&w.app, "GET", uri, Some(&w.admin), None).await;
        assert!(
            reply.status.is_client_error(),
            "{uri} answers a client error: {}",
            reply.text()
        );
    }

    // Path segments: a key or an id that does not parse names nothing.
    for uri in [
        "/api/v1/tasks/W%00-1",
        "/api/v1/tickets/TK%00-1",
        "/api/v1/projects/%00",
        "/api/v1/users/%00",
        "/api/v1/attachments/%00",
    ] {
        let reply = work::call(&w.app, "GET", uri, Some(&w.admin), None).await;
        assert!(
            reply.status.is_client_error(),
            "{uri} answers a client error: {}",
            reply.text()
        );
    }

    // Bodies, each refused on the field that holds the NUL.
    let refusals = [
        (
            "POST",
            "/api/v1/auth/login",
            None,
            json!({ "email": format!("ana{nul}@taskel.test"), "password": "password-of-ten", "client": "web" }),
            "email",
        ),
        (
            "PATCH",
            "/api/v1/auth/me",
            Some(w.admin.clone()),
            json!({ "name": format!("Ana{nul}") }),
            "name",
        ),
        (
            "PATCH",
            "/api/v1/auth/me",
            Some(w.admin.clone()),
            json!({ "timezone": format!("UTC{nul}") }),
            "timezone",
        ),
        (
            "POST",
            "/api/v1/users",
            Some(w.admin.clone()),
            json!({
                "email": format!("new{nul}@taskel.test"),
                "name": "New",
                "kind": "staff",
                "role": "member",
            }),
            "email",
        ),
        (
            "POST",
            "/api/v1/clients",
            Some(w.admin.clone()),
            json!({ "name": "Good", "slug": format!("ac{nul}me") }),
            "slug",
        ),
        (
            "POST",
            "/api/v1/projects",
            Some(w.admin.clone()),
            json!({ "key": format!("AB{nul}"), "name": "Good", "description": "" }),
            "key",
        ),
        (
            "POST",
            "/api/v1/tasks",
            Some(w.admin.clone()),
            json!({ "project": format!("AB{nul}"), "title": "Good" }),
            "project",
        ),
        (
            "POST",
            "/api/v1/timer/start",
            Some(w.admin.clone()),
            json!({ "task": format!("WEB-1{nul}") }),
            "task",
        ),
        (
            "POST",
            "/api/v1/time-entries",
            Some(w.admin.clone()),
            json!({ "task": format!("WEB{nul}-1"), "date": "2026-11-02", "minutes": 30 }),
            "task",
        ),
    ];
    for (method, uri, token, body, field) in refusals {
        let reply = work::call(&w.app, method, uri, token.as_deref(), Some(body)).await;
        refused_on(&reply, field);
    }

    // Credentials and invitations: a token or a password is never a query text, so a NUL there is only a wrong answer.
    let lookup = work::call(
        &w.app,
        "POST",
        "/api/v1/auth/invites/lookup",
        None,
        Some(json!({ "token": format!("qdi_{nul}") })),
    )
    .await;
    assert!(lookup.status.is_client_error(), "{}", lookup.text());
    let accepted = work::call(
        &w.app,
        "POST",
        "/api/v1/auth/invites/accept",
        None,
        Some(json!({ "token": format!("qdi_{nul}"), "password": format!("ten{nul}chars!!") })),
    )
    .await;
    assert!(accepted.status.is_client_error(), "{}", accepted.text());
}
