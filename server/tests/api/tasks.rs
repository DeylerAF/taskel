//! Tasks over HTTP (milestone M2): keys and numbers, the fields and their rules, completion, updates, comments and the detail
//! with its time summary. The lists and their filters are in `task_list.rs`.

use axum::http::StatusCode;
use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use sqlx::PgPool;
use taskel_server::domain::{
    common::{UserKind, UserRole},
    tasks::{self, CreateTaskComment},
};
use uuid::Uuid;

use crate::common::{app, seed, work};

#[sqlx::test(migrations = "./migrations")]
async fn the_first_task_of_each_project_is_number_one(pool: PgPool) {
    let member = seed::bare_user(
        &pool,
        "member@taskel.test",
        UserKind::Staff,
        UserRole::Member,
        None,
    )
    .await;
    let token = seed::session_for(&pool, member).await;
    let app = app(pool.clone());
    work::project(&app, &token, "WEB", None).await;
    work::project(&app, &token, "INT", None).await;

    let first = work::task(&app, &token, "WEB", "  First task  ").await;
    assert_eq!(first["key"], "WEB-1");
    assert_eq!(first["title"], "First task", "the title is trimmed");
    assert_eq!(first["status"], "todo");
    assert_eq!(first["priority"], "medium");
    assert_eq!(first["kind"], "task");
    assert_eq!(first["project_key"], "WEB");
    assert_eq!(first["project_name"], "Project WEB");
    assert_eq!(
        first["reporter_name"], "Bare Fixture",
        "the caller reports the task"
    );
    assert_eq!(first["logged_minutes"], 0);
    assert!(first["completed_at"].is_null());

    let second = work::task(&app, &token, "WEB", "Second task").await;
    assert_eq!(second["key"], "WEB-2");
    let other = work::task(&app, &token, "int", "Internal task").await;
    assert_eq!(other["key"], "INT-1", "each project numbers its own tasks");

    let keys: Vec<String> = sqlx::query_scalar(
        "SELECT data->>'key' FROM activity WHERE action = 'task.created' ORDER BY data->>'key'",
    )
    .fetch_all(&pool)
    .await
    .expect("the rows");
    assert_eq!(
        keys,
        ["INT-1", "WEB-1", "WEB-2"],
        "one created row per task"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn done_sets_completed_at_and_leaving_done_clears_it(pool: PgPool) {
    let member = seed::bare_user(
        &pool,
        "member@taskel.test",
        UserKind::Staff,
        UserRole::Member,
        None,
    )
    .await;
    let token = seed::session_for(&pool, member).await;
    let app = app(pool.clone());
    work::project(&app, &token, "WEB", None).await;

    let created = work::call(
        &app,
        "POST",
        "/api/v1/tasks",
        Some(&token),
        Some(json!({
            "project": "WEB",
            "title": "Ship it",
            "status": "done",
            "priority": "urgent",
            "kind": "bug",
            "assignee_id": member,
            "estimate_minutes": 90,
            "due_date": "2026-12-01"
        })),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.text());
    let task = created.json();
    assert!(
        task["completed_at"].is_string(),
        "entering done at creation sets it"
    );
    assert_eq!(task["priority"], "urgent");
    assert_eq!(task["kind"], "bug");
    assert_eq!(task["assignee_name"], "Bare Fixture");
    assert_eq!(task["estimate_minutes"], 90);
    assert_eq!(task["due_date"], "2026-12-01");
    let finished_at = task["completed_at"].clone();

    let again = work::call(
        &app,
        "PATCH",
        "/api/v1/tasks/WEB-1",
        Some(&token),
        Some(json!({ "status": "done" })),
    )
    .await;
    assert_eq!(
        again.json()["completed_at"],
        finished_at,
        "staying done keeps the moment"
    );

    let reopened = work::call(
        &app,
        "PATCH",
        "/api/v1/tasks/WEB-1",
        Some(&token),
        Some(json!({ "status": "in_progress" })),
    )
    .await;
    assert_eq!(reopened.status, StatusCode::OK);
    assert!(
        reopened.json()["completed_at"].is_null(),
        "leaving done clears it"
    );

    let finished_again = work::call(
        &app,
        "PATCH",
        "/api/v1/tasks/WEB-1",
        Some(&token),
        Some(json!({ "status": "done" })),
    )
    .await;
    assert!(
        finished_again.json()["completed_at"].is_string(),
        "entering done sets it again"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn create_refuses_what_the_rules_forbid_and_names_the_field(pool: PgPool) {
    let member = seed::bare_user(
        &pool,
        "member@taskel.test",
        UserKind::Staff,
        UserRole::Member,
        None,
    )
    .await;
    let token = seed::session_for(&pool, member).await;
    let acme = seed::client(&pool, "Acme", "acme").await;
    let client_user = seed::bare_user(
        &pool,
        "user@acme.test",
        UserKind::Client,
        UserRole::ClientUser,
        Some(acme),
    )
    .await;
    let retired = seed::bare_user(
        &pool,
        "retired@taskel.test",
        UserKind::Staff,
        UserRole::Member,
        None,
    )
    .await;
    seed::set_user_active(&pool, retired, false).await;
    let app = app(pool.clone());
    work::project(&app, &token, "WEB", None).await;

    let named: [(Value, &str); 9] = [
        (json!({ "project": "NOPE", "title": "x" }), "project"),
        (json!({ "project": "W", "title": "x" }), "project"),
        (json!({ "project": "WEB", "title": "   " }), "title"),
        (
            json!({ "project": "WEB", "title": "a".repeat(201) }),
            "title",
        ),
        (
            json!({ "project": "WEB", "title": "x", "description": "d".repeat(50_001) }),
            "description",
        ),
        (
            json!({ "project": "WEB", "title": "x", "estimate_minutes": -1 }),
            "estimate_minutes",
        ),
        (
            json!({ "project": "WEB", "title": "x", "estimate_minutes": 600_001 }),
            "estimate_minutes",
        ),
        (
            json!({ "project": "WEB", "title": "x", "assignee_id": Uuid::from_u128(99) }),
            "assignee_id",
        ),
        (
            json!({ "project": "WEB", "title": "x", "assignee_id": client_user }),
            "assignee_id",
        ),
    ];
    for (body, field) in named {
        let refused = work::call(
            &app,
            "POST",
            "/api/v1/tasks",
            Some(&token),
            Some(body.clone()),
        )
        .await;
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert!(
            refused.json()["error"]["fields"][field].is_string(),
            "{body}: the field {field} is named"
        );
    }
    let retired_assignee = work::call(
        &app,
        "POST",
        "/api/v1/tasks",
        Some(&token),
        Some(json!({ "project": "WEB", "title": "x", "assignee_id": retired })),
    )
    .await;
    assert_eq!(
        retired_assignee.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "an inactive team member cannot be assigned"
    );

    for body in [
        json!({ "title": "no project" }),
        json!({ "project": "WEB", "title": "x", "status": "finished" }),
        json!({ "project": "WEB", "title": "x", "owner": "me" }),
    ] {
        let refused = work::call(
            &app,
            "POST",
            "/api/v1/tasks",
            Some(&token),
            Some(body.clone()),
        )
        .await;
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }
    let written: i64 = sqlx::query_scalar("SELECT count(*) FROM tasks")
        .fetch_one(&pool)
        .await
        .expect("the count");
    assert_eq!(
        written, 0,
        "a refused task is not written, and its number is not used"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_patch_changes_only_what_it_names_and_clears_what_null_clears(pool: PgPool) {
    let admin = seed::bare_user(
        &pool,
        "admin@taskel.test",
        UserKind::Staff,
        UserRole::Admin,
        None,
    )
    .await;
    let member = seed::bare_user(
        &pool,
        "member@taskel.test",
        UserKind::Staff,
        UserRole::Member,
        None,
    )
    .await;
    let token = seed::session_for(&pool, admin).await;
    let app = app(pool.clone());
    work::project(&app, &token, "WEB", None).await;
    let created = work::call(
        &app,
        "POST",
        "/api/v1/tasks",
        Some(&token),
        Some(json!({
            "project": "WEB",
            "title": "Draft",
            "assignee_id": member,
            "estimate_minutes": 60,
            "due_date": "2026-12-02"
        })),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.text());

    let cleared = work::call(
        &app,
        "PATCH",
        "/api/v1/tasks/WEB-1",
        Some(&token),
        Some(json!({ "assignee_id": null, "estimate_minutes": null, "due_date": null, "title": "Final" })),
    )
    .await;
    assert_eq!(cleared.status, StatusCode::OK, "{}", cleared.text());
    let task = cleared.json();
    assert!(task["assignee_id"].is_null());
    assert!(task["estimate_minutes"].is_null());
    assert!(task["due_date"].is_null());
    assert_eq!(task["title"], "Final");
    assert_eq!(task["status"], "todo", "a field not named stays as it was");

    let unchanged = work::call(
        &app,
        "PATCH",
        "/api/v1/tasks/WEB-1",
        Some(&token),
        Some(json!({})),
    )
    .await;
    assert_eq!(unchanged.status, StatusCode::OK);
    let moved = work::call(
        &app,
        "PATCH",
        "/api/v1/tasks/WEB-1",
        Some(&token),
        Some(json!({ "project": "INT" })),
    )
    .await;
    assert_eq!(
        moved.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a task never changes project"
    );

    let updates: Vec<Value> = sqlx::query_scalar(
        "SELECT data FROM activity WHERE action = 'task.updated' ORDER BY at, id",
    )
    .fetch_all(&pool)
    .await
    .expect("the rows");
    assert_eq!(updates.len(), 1, "the empty patch wrote no row");
    let changes = &updates[0]["changes"];
    assert_eq!(changes["assignee_id"]["old"], member.to_string());
    assert!(changes["assignee_id"]["new"].is_null());
    assert_eq!(changes["title"]["old"], "Draft");
    assert_eq!(changes["title"]["new"], "Final");
    assert!(
        changes.get("status").is_none(),
        "only changed fields are logged"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_status_change_is_logged_with_its_old_and_new_value(pool: PgPool) {
    let member = seed::bare_user(
        &pool,
        "member@taskel.test",
        UserKind::Staff,
        UserRole::Member,
        None,
    )
    .await;
    let token = seed::session_for(&pool, member).await;
    let app = app(pool.clone());
    work::project(&app, &token, "WEB", None).await;
    work::task(&app, &token, "WEB", "Moving").await;
    let moved = work::call(
        &app,
        "PATCH",
        "/api/v1/tasks/WEB-1",
        Some(&token),
        Some(json!({ "status": "in_progress", "priority": "high" })),
    )
    .await;
    assert_eq!(moved.status, StatusCode::OK, "{}", moved.text());

    let data: Value = sqlx::query_scalar("SELECT data FROM activity WHERE action = 'task.updated'")
        .fetch_one(&pool)
        .await
        .expect("the row");
    assert_eq!(data["changes"]["status"]["old"], "todo");
    assert_eq!(data["changes"]["status"]["new"], "in_progress");
    assert_eq!(data["changes"]["priority"]["new"], "high");
}

#[sqlx::test(migrations = "./migrations")]
async fn comments_are_trimmed_listed_in_order_and_logged(pool: PgPool) {
    let member = seed::bare_user(
        &pool,
        "member@taskel.test",
        UserKind::Staff,
        UserRole::Member,
        None,
    )
    .await;
    let token = seed::session_for(&pool, member).await;
    let app = app(pool.clone());
    work::project(&app, &token, "WEB", None).await;
    work::task(&app, &token, "WEB", "Talked about").await;

    for body in ["  First thought.  ", "Second thought."] {
        let posted = work::call(
            &app,
            "POST",
            "/api/v1/tasks/WEB-1/comments",
            Some(&token),
            Some(json!({ "body": body })),
        )
        .await;
        assert_eq!(posted.status, StatusCode::CREATED, "{}", posted.text());
    }
    let first = work::call(
        &app,
        "POST",
        "/api/v1/tasks/WEB-1/comments",
        Some(&token),
        Some(json!({ "body": "  Third.  " })),
    )
    .await;
    assert_eq!(first.json()["body"], "Third.", "the body is trimmed");
    assert_eq!(first.json()["author_name"], "Bare Fixture");

    for body in ["   ", ""] {
        let blank = work::call(
            &app,
            "POST",
            "/api/v1/tasks/WEB-1/comments",
            Some(&token),
            Some(json!({ "body": body })),
        )
        .await;
        assert_eq!(blank.status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
        assert!(blank.json()["error"]["fields"]["body"].is_string());
    }
    let long = work::call(
        &app,
        "POST",
        "/api/v1/tasks/WEB-1/comments",
        Some(&token),
        Some(json!({ "body": "x".repeat(20_001) })),
    )
    .await;
    assert_eq!(long.status, StatusCode::UNPROCESSABLE_ENTITY);

    let detail = work::call(&app, "GET", "/api/v1/tasks/WEB-1", Some(&token), None).await;
    let detail_body = detail.json();
    let bodies: Vec<&str> = detail_body["comments"]
        .as_array()
        .expect("comments")
        .iter()
        .map(|comment| comment["body"].as_str().expect("a body"))
        .collect();
    assert_eq!(bodies, ["First thought.", "Second thought.", "Third."]);

    let logged: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM activity WHERE action = 'task.commented' AND data->>'key' = 'WEB-1' AND data ? 'comment_id'",
    )
    .fetch_one(&pool)
    .await
    .expect("the count");
    assert_eq!(logged, 3, "every comment is logged with its id");
}

#[sqlx::test(migrations = "./migrations")]
async fn the_detail_answers_the_newest_fifty_comments_and_says_how_many_there_are(pool: PgPool) {
    let member = seed::bare_user(
        &pool,
        "member@taskel.test",
        UserKind::Staff,
        UserRole::Member,
        None,
    )
    .await;
    let token = seed::session_for(&pool, member).await;
    let app = app(pool.clone());
    work::project(&app, &token, "WEB", None).await;
    work::task(&app, &token, "WEB", "Much discussed").await;
    work::task(&app, &token, "WEB", "Barely discussed").await;

    // The comments are written with instants one second apart, so their order is fixed.
    let actor = seed::actor(&pool, &token).await;
    let start = Utc::now() - Duration::hours(1);
    for n in 1..=55 {
        tasks::comment(
            &pool,
            &actor,
            "WEB-1",
            CreateTaskComment {
                body: format!("Comment {n}"),
            },
            start + Duration::seconds(n),
        )
        .await
        .expect("the comment is written");
    }
    tasks::comment(
        &pool,
        &actor,
        "WEB-2",
        CreateTaskComment {
            body: "The only one".to_owned(),
        },
        start,
    )
    .await
    .expect("the comment is written");

    let detail = work::call(&app, "GET", "/api/v1/tasks/WEB-1", Some(&token), None).await;
    assert_eq!(detail.status, StatusCode::OK, "{}", detail.text());
    let body = detail.json();
    let bodies: Vec<&str> = body["comments"]
        .as_array()
        .expect("comments")
        .iter()
        .map(|comment| comment["body"].as_str().expect("a body"))
        .collect();
    assert_eq!(
        bodies.len(),
        50,
        "the detail holds the newest fifty comments"
    );
    assert_eq!(bodies.first(), Some(&"Comment 6"));
    assert_eq!(
        bodies.last(),
        Some(&"Comment 55"),
        "the newest comment comes last"
    );
    assert_eq!(body["comments_total"], 55);
    assert_eq!(body["comments_truncated"], true);

    let short = work::call(&app, "GET", "/api/v1/tasks/WEB-2", Some(&token), None).await;
    assert_eq!(short.json()["comments"].as_array().map(Vec::len), Some(1));
    assert_eq!(short.json()["comments_total"], 1);
    assert_eq!(short.json()["comments_truncated"], false);
}

#[sqlx::test(migrations = "./migrations")]
async fn the_detail_shows_the_description_comments_and_the_time_on_the_task(pool: PgPool) {
    let member = seed::bare_user(
        &pool,
        "member@taskel.test",
        UserKind::Staff,
        UserRole::Member,
        None,
    )
    .await;
    let token = seed::session_for(&pool, member).await;
    let app = app(pool.clone());
    work::project(&app, &token, "WEB", None).await;
    let created = work::call(
        &app,
        "POST",
        "/api/v1/tasks",
        Some(&token),
        Some(json!({ "project": "WEB", "title": "Timed", "description": "Some **Markdown**" })),
    )
    .await;
    let task_id: Uuid = created.json()["id"]
        .as_str()
        .expect("an id")
        .parse()
        .expect("a uuid");

    // Time entries are written by milestone M2-B; these rows are the shape its writes produce.
    let now = Utc::now();
    // (started, ended, deleted, source)
    type Fixture = (
        DateTime<Utc>,
        Option<DateTime<Utc>>,
        Option<DateTime<Utc>>,
        &'static str,
    );
    let entries: [Fixture; 4] = [
        (
            now - Duration::minutes(200),
            Some(now - Duration::minutes(50)),
            None,
            "manual",
        ),
        (
            now - Duration::minutes(10),
            Some(now - Duration::minutes(10) + Duration::seconds(90)),
            None,
            "manual",
        ),
        (
            now - Duration::minutes(400),
            Some(now - Duration::minutes(370)),
            Some(now),
            "manual",
        ),
        (now - Duration::minutes(5), None, None, "timer"),
    ];
    for (started, ended, deleted, source) in entries {
        sqlx::query(
            "INSERT INTO time_entries (id, task_id, user_id, started_at, ended_at, work_date, timezone, source, deleted_at) \
             VALUES ($1, $2, $3, $4, $5, CURRENT_DATE, 'UTC', $6, $7)",
        )
        .bind(Uuid::now_v7())
        .bind(task_id)
        .bind(member)
        .bind(started)
        .bind(ended)
        .bind(source)
        .bind(deleted)
        .execute(&pool)
        .await
        .expect("the entry is written");
    }

    let detail = work::call(&app, "GET", "/api/v1/tasks/WEB-1", Some(&token), None).await;
    assert_eq!(detail.status, StatusCode::OK, "{}", detail.text());
    let body = detail.json();
    assert_eq!(body["description"], "Some **Markdown**");
    assert_eq!(
        body["time"]["logged_minutes"], 151,
        "150 minutes, and 90 seconds count as one minute"
    );
    assert_eq!(
        body["time"]["entries_count"], 3,
        "the deleted entry is left out, the running one is in"
    );
    assert_eq!(
        body["time"]["running_users"][0]["user_id"],
        member.to_string()
    );
    assert_eq!(
        body["time"]["running_users"][0]["user_name"],
        "Bare Fixture"
    );
    assert_eq!(
        body["logged_minutes"], 151,
        "the task carries the same minutes"
    );

    let listed = work::call(&app, "GET", "/api/v1/tasks?project=WEB", Some(&token), None).await;
    assert_eq!(listed.json()["items"][0]["logged_minutes"], 151);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_key_that_names_no_task_is_not_found(pool: PgPool) {
    let member = seed::bare_user(
        &pool,
        "member@taskel.test",
        UserKind::Staff,
        UserRole::Member,
        None,
    )
    .await;
    let token = seed::session_for(&pool, member).await;
    let app = app(pool.clone());
    work::project(&app, &token, "WEB", None).await;
    work::task(&app, &token, "WEB", "Exists").await;

    let cases = [
        ("GET", "/api/v1/tasks/WEB-99", None),
        ("GET", "/api/v1/tasks/web", None),
        ("GET", "/api/v1/tasks/WEB-0", None),
        ("GET", "/api/v1/tasks/NOPE-1", None),
        (
            "PATCH",
            "/api/v1/tasks/WEB-99",
            Some(json!({ "title": "x" })),
        ),
        (
            "POST",
            "/api/v1/tasks/WEB-99/comments",
            Some(json!({ "body": "x" })),
        ),
    ];
    for (method, uri, body) in cases {
        let missing = work::call(&app, method, uri, Some(&token), body).await;
        assert_eq!(missing.status, StatusCode::NOT_FOUND, "{method} {uri}");
    }
}
