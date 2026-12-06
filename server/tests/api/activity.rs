//! The activity log over HTTP (milestone M1): staff read it with filters and pages, and each row names its actor and channel.

use axum::http::StatusCode;
use chrono::Utc;
use serde_json::json;
use sqlx::PgPool;
use taskel_server::domain::{
    activity::{self, Entry},
    common::{UserKind, UserRole, Via},
};
use uuid::Uuid;

use crate::common::{app, bare, json as request_json, seed, send, tickets, work};

#[sqlx::test(migrations = "./migrations")]
async fn staff_read_the_log_with_filters_and_pages(pool: PgPool) {
    let admin = seed::bare_user(
        &pool,
        "admin@taskel.test",
        UserKind::Staff,
        UserRole::Admin,
        None,
    )
    .await;
    let token = seed::session_for(&pool, admin).await;
    let app = app(pool.clone());

    let client = send(
        app.clone(),
        request_json(
            "POST",
            "/api/v1/clients",
            Some(&token),
            &json!({ "name": "Initech" }),
        ),
    )
    .await;
    assert_eq!(client.status, StatusCode::CREATED, "{}", client.text());
    let client_id = client.json()["id"].as_str().expect("an id").to_owned();
    let user = send(
        app.clone(),
        request_json(
            "POST",
            "/api/v1/users",
            Some(&token),
            &json!({ "email": "ana@taskel.test", "name": "Ana", "kind": "staff", "role": "member" }),
        ),
    )
    .await;
    assert_eq!(user.status, StatusCode::CREATED, "{}", user.text());

    // The admin's own creation (by the operator), the client, and the user with its invitation.
    let everything = send(app.clone(), bare("GET", "/api/v1/activity", Some(&token))).await;
    assert_eq!(everything.status, StatusCode::OK, "{}", everything.text());
    assert_eq!(everything.json()["total"], 4);

    let clients = send(
        app.clone(),
        bare("GET", "/api/v1/activity?entity_type=client", Some(&token)),
    )
    .await;
    assert_eq!(clients.json()["total"], 1);
    let row = &clients.json()["items"][0];
    assert_eq!(row["action"], "client.created");
    assert_eq!(row["actor_name"], "Bare Fixture", "the actor is named");
    assert_eq!(row["via"], "web", "the request came over a web session");
    assert_eq!(row["data"]["slug"], "initech");

    let one = send(
        app.clone(),
        bare(
            "GET",
            &format!("/api/v1/activity?entity_id={client_id}"),
            Some(&token),
        ),
    )
    .await;
    assert_eq!(one.json()["total"], 1);

    let by_admin = send(
        app.clone(),
        bare(
            "GET",
            &format!("/api/v1/activity?actor_id={admin}"),
            Some(&token),
        ),
    )
    .await;
    assert_eq!(
        by_admin.json()["total"],
        3,
        "the operator's own creation has no actor"
    );

    let paged = send(
        app.clone(),
        bare("GET", "/api/v1/activity?limit=2&offset=1", Some(&token)),
    )
    .await;
    assert_eq!(paged.json()["total"], 4, "the total ignores the page");
    assert_eq!(paged.json()["items"].as_array().map(Vec::len), Some(2));

    for bad in [
        "/api/v1/activity?entity_id=nope",
        "/api/v1/activity?offset=-1",
        "/api/v1/activity?limit=0",
    ] {
        let refused = send(app.clone(), bare("GET", bad, Some(&token))).await;
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    }
}

/// The channel and the task filters of the log (milestone M2). `via` keeps the rows of one channel, and `entity_key` the rows
/// of one task: its own, and the rows of its time entries, which name the entry. A key that names no task matches nothing.
#[sqlx::test(migrations = "./migrations")]
async fn the_log_filters_by_ticket_key_and_gives_the_rows_of_that_ticket(pool: PgPool) {
    let admin = seed::bare_user(
        &pool,
        "admin@taskel.test",
        UserKind::Staff,
        UserRole::Admin,
        None,
    )
    .await;
    let session = seed::session_for(&pool, admin).await;
    let app = app(pool.clone());
    let acme = seed::client(&pool, "Acme", "acme").await;
    let user = seed::client_user(&pool, acme, "user@acme.test", UserRole::ClientUser).await;
    let client_session = seed::session_for(&pool, user).await;
    let key =
        tickets::key(&tickets::create(&app, &client_session, tickets::bug("Login loops")).await);
    let other =
        tickets::key(&tickets::create(&app, &client_session, tickets::bug("Another")).await);
    let message = work::call(
        &app,
        "POST",
        &format!("/api/v1/tickets/{key}/messages"),
        Some(&client_session),
        Some(json!({ "body": "Still happens." })),
    )
    .await;
    assert_eq!(message.status, StatusCode::CREATED, "{}", message.text());
    let id = tickets::id_of(&pool, &key).await;

    // A ticket key names the ticket: its creation and its message are logged under it, and no row of another ticket is listed
    // (milestone M4-0S, item 5).
    let read = work::call(
        &app,
        "GET",
        &format!("/api/v1/activity?entity_key={key}"),
        Some(&session),
        None,
    )
    .await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.text());
    let body = read.json();
    let items = body["items"].as_array().expect("items");
    let actions: Vec<&str> = items
        .iter()
        .map(|row| row["action"].as_str().expect("an action"))
        .collect();
    assert!(actions.contains(&"ticket.created"), "{body}");
    assert!(actions.contains(&"ticket.message_added"), "{body}");
    for row in items {
        assert_eq!(row["entity_type"], "ticket", "{row}");
        assert_eq!(row["entity_id"], id.to_string(), "{row}");
    }
    assert_eq!(body["total"], items.len(), "{body}");

    // The other ticket's rows are not here, and a key that names nothing matches no row.
    let other_id = tickets::id_of(&pool, &other).await;
    assert!(
        items
            .iter()
            .all(|row| row["entity_id"] != other_id.to_string()),
        "{body}"
    );
    let missing = work::call(
        &app,
        "GET",
        "/api/v1/activity?entity_key=TK-9999",
        Some(&session),
        None,
    )
    .await;
    assert_eq!(missing.status, StatusCode::OK, "{}", missing.text());
    assert_eq!(missing.json()["total"], 0, "{}", missing.text());

    // The log stays staff only: a client gets `forbidden`.
    let client_read = work::call(
        &app,
        "GET",
        &format!("/api/v1/activity?entity_key={key}"),
        Some(&client_session),
        None,
    )
    .await;
    assert_eq!(
        client_read.status,
        StatusCode::FORBIDDEN,
        "{}",
        client_read.text()
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_log_filters_by_channel_and_by_task_key(pool: PgPool) {
    let member = seed::bare_user(
        &pool,
        "member@taskel.test",
        UserKind::Staff,
        UserRole::Member,
        None,
    )
    .await;
    let session = seed::session_for(&pool, member).await;
    let token = work::personal_token(&pool, member).await;
    let app = app(pool.clone());
    work::project(&app, &session, "WEB", None).await;
    work::task(&app, &session, "WEB", "First").await;
    work::task(&app, &session, "WEB", "Second").await;
    let updated = work::call(
        &app,
        "PATCH",
        "/api/v1/tasks/WEB-1",
        Some(&token),
        Some(json!({ "status": "done" })),
    )
    .await;
    assert_eq!(updated.status, StatusCode::OK, "{}", updated.text());

    // A time entry of WEB-1 with the row its writes will log (milestone M2-B writes these through the domain).
    let task_id: Uuid = sqlx::query_scalar("SELECT id FROM tasks WHERE number = 1")
        .fetch_one(&pool)
        .await
        .expect("the task");
    let entry = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO time_entries (id, task_id, user_id, started_at, ended_at, work_date, timezone, source) \
         VALUES ($1, $2, $3, now() - interval '1 hour', now(), CURRENT_DATE, 'UTC', 'manual')",
    )
    .bind(entry)
    .bind(task_id)
    .bind(member)
    .execute(&pool)
    .await
    .expect("the entry is written");
    let mut conn = pool.acquire().await.expect("a connection");
    activity::record(
        &mut conn,
        Entry {
            actor_id: Some(member),
            via: Via::Web,
            client_label: None,
            entity_type: "time_entry",
            entity_id: Some(entry),
            action: "time.logged",
            data: json!({}),
        },
        Utc::now(),
    )
    .await
    .expect("the row is written");
    drop(conn);

    let read = |uri: &'static str| {
        let app = app.clone();
        let token = session.clone();
        async move {
            let reply = send(app, bare("GET", uri, Some(&token))).await;
            (reply.status, reply.json())
        }
    };

    let (status, by_api) = read("/api/v1/activity?via=api").await;
    assert_eq!(status, StatusCode::OK);
    let api_rows = by_api["items"].as_array().expect("items");
    assert!(!api_rows.is_empty(), "the personal token's change is there");
    assert!(
        api_rows.iter().all(|row| row["via"] == "api"),
        "only the api channel"
    );
    assert!(api_rows.iter().any(|row| row["action"] == "task.updated"));

    let (_, for_task) = read("/api/v1/activity?entity_key=WEB-1").await;
    let mut actions: Vec<&str> = for_task["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|row| row["action"].as_str().expect("an action"))
        .collect();
    actions.sort_unstable();
    assert_eq!(
        actions,
        ["task.created", "task.updated", "time.logged"],
        "the task's rows and its time entry's row, and nothing of WEB-2"
    );
    assert_eq!(for_task["total"], 3);

    let (_, web_only) = read("/api/v1/activity?via=web&entity_key=WEB-1").await;
    assert_eq!(
        web_only["total"], 2,
        "the channel and the task filter combine"
    );

    let (_, none) = read("/api/v1/activity?entity_key=WEB-99").await;
    assert_eq!(none["total"], 0, "a key that names no task matches no row");
    assert_eq!(none["items"].as_array().map(Vec::len), Some(0));

    for bad in [
        "/api/v1/activity?entity_key=WEB",
        "/api/v1/activity?entity_key=WEB-0",
        "/api/v1/activity?via=carrier-pigeon",
    ] {
        let (status, _) = read(bad).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    }
}

/// The rows of the assistant's settings and of its connections (milestone M6-S, "Activity of the settings") belong to the
/// administration panel: a member of staff reads none of them, under any filter, while an administrator reads them all.
#[sqlx::test(migrations = "./migrations")]
async fn members_read_no_row_of_the_assistant_settings_or_connections(pool: PgPool) {
    let admin = seed::bare_user(
        &pool,
        "admin@taskel.test",
        UserKind::Staff,
        UserRole::Admin,
        None,
    )
    .await;
    let admin_token = seed::session_for(&pool, admin).await;
    let member = seed::bare_user(
        &pool,
        "member@taskel.test",
        UserKind::Staff,
        UserRole::Member,
        None,
    )
    .await;
    let member_token = seed::session_for(&pool, member).await;
    let app = app(pool.clone());

    let created = send(
        app.clone(),
        request_json(
            "POST",
            "/api/v1/admin/model-connections",
            Some(&admin_token),
            &json!({ "label": "Meta main", "provider": "meta", "api_key": "sk-test-key-1234" }),
        ),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.text());
    let saved = send(
        app.clone(),
        request_json(
            "PUT",
            "/api/v1/admin/assistant",
            Some(&admin_token),
            &json!({ "connection_id": null, "model": "muse-spark-1.3", "effort": "low", "allow_training": false }),
        ),
    )
    .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text());

    let seen_by_admin = send(
        app.clone(),
        bare(
            "GET",
            "/api/v1/activity?entity_type=model_connection",
            Some(&admin_token),
        ),
    )
    .await;
    assert_eq!(
        seen_by_admin.json()["total"],
        1,
        "the administrator reads the connection's row"
    );

    for filter in [
        "",
        "?entity_type=model_connection",
        "?entity_type=assistant",
    ] {
        let uri = format!("/api/v1/activity{filter}");
        let reply = send(app.clone(), bare("GET", &uri, Some(&member_token))).await;
        assert_eq!(reply.status, StatusCode::OK, "{uri}: {}", reply.text());
        let rows = reply.json()["items"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        assert!(
            rows.iter()
                .all(|row| row["entity_type"] != "model_connection"
                    && row["entity_type"] != "assistant"),
            "{uri} shows a settings row to a member: {rows:?}"
        );
    }
    let member_total = send(
        app.clone(),
        bare(
            "GET",
            "/api/v1/activity?entity_type=assistant",
            Some(&member_token),
        ),
    )
    .await;
    assert_eq!(
        member_total.json()["total"],
        0,
        "a member counts no settings row"
    );

    // An administrator's personal token is no administration panel: the settings rows stay out of its answers too.
    let admin_personal = work::personal_token(&pool, admin).await;
    let by_token = send(
        app.clone(),
        bare(
            "GET",
            "/api/v1/activity?entity_type=model_connection",
            Some(&admin_personal),
        ),
    )
    .await;
    assert_eq!(by_token.status, StatusCode::OK, "{}", by_token.text());
    assert_eq!(
        by_token.json()["total"],
        0,
        "a personal token counts no settings row, even an administrator's"
    );
}
