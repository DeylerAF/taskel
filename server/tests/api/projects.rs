//! Projects over HTTP (milestone M2): keys, clients, the archive, filters and pages, and the activity each change writes.

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use taskel_server::domain::common::{UserKind, UserRole};
use uuid::Uuid;

use crate::common::{app, seed, tickets, work};

#[sqlx::test(migrations = "./migrations")]
async fn a_project_is_created_read_by_either_case_and_logged(pool: PgPool) {
    let admin = seed::bare_user(
        &pool,
        "admin@taskel.test",
        UserKind::Staff,
        UserRole::Admin,
        None,
    )
    .await;
    let token = seed::session_for(&pool, admin).await;
    let acme = seed::client(&pool, "Acme", "acme").await;
    let app = app(pool.clone());

    let created = work::call(
        &app,
        "POST",
        "/api/v1/projects",
        Some(&token),
        Some(json!({ "key": "web", "name": "Acme website", "description": "The site.", "client_id": acme })),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.text());
    let project = created.json();
    assert_eq!(project["key"], "WEB", "the key is stored uppercased");
    assert_eq!(project["client_name"], "Acme");
    assert_eq!(project["open_tasks"], 0);
    assert_eq!(project["is_archived"], false);

    for uri in ["/api/v1/projects/WEB", "/api/v1/projects/web"] {
        let read = work::call(&app, "GET", uri, Some(&token), None).await;
        assert_eq!(read.status, StatusCode::OK, "{uri}: {}", read.text());
        assert_eq!(
            read.json()["id"],
            project["id"],
            "{uri} names the same project"
        );
    }

    let project_id: Uuid = project["id"]
        .as_str()
        .expect("an id")
        .parse()
        .expect("a uuid");
    let rows: Vec<(String, Value)> = sqlx::query_as(
        "SELECT action, data FROM activity WHERE entity_type = 'project' AND entity_id = $1",
    )
    .bind(project_id)
    .fetch_all(&pool)
    .await
    .expect("the rows");
    assert_eq!(
        rows,
        vec![("project.created".to_owned(), json!({ "key": "WEB" }))]
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_project_key_is_checked_and_stays_unique(pool: PgPool) {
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

    for bad in ["W", "WEB-1", "WEBBBBBBBBBBB", "1WEB", "WE B"] {
        let refused = work::call(
            &app,
            "POST",
            "/api/v1/projects",
            Some(&token),
            Some(json!({ "key": bad, "name": "Bad key" })),
        )
        .await;
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
        assert!(
            refused.json()["error"]["fields"]["key"].is_string(),
            "{bad}: the key is named"
        );
    }

    let blank = work::call(
        &app,
        "POST",
        "/api/v1/projects",
        Some(&token),
        Some(json!({ "key": "WEB", "name": "   " })),
    )
    .await;
    assert_eq!(blank.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(blank.json()["error"]["fields"]["name"].is_string());

    let unknown_client = work::call(
        &app,
        "POST",
        "/api/v1/projects",
        Some(&token),
        Some(json!({ "key": "WEB", "name": "Web", "client_id": Uuid::from_u128(404) })),
    )
    .await;
    assert_eq!(unknown_client.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(unknown_client.json()["error"]["fields"]["client_id"].is_string());

    let unknown_field = work::call(
        &app,
        "POST",
        "/api/v1/projects",
        Some(&token),
        Some(json!({ "key": "WEB", "name": "Web", "owner": "me" })),
    )
    .await;
    assert_eq!(
        unknown_field.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "unknown fields are refused"
    );

    work::project(&app, &token, "WEB", None).await;
    let taken = work::call(
        &app,
        "POST",
        "/api/v1/projects",
        Some(&token),
        Some(json!({ "key": "web", "name": "Again" })),
    )
    .await;
    assert_eq!(
        taken.status,
        StatusCode::CONFLICT,
        "a key is unique, whatever its case"
    );

    for uri in [
        "/api/v1/projects/NOPE",
        "/api/v1/projects/x",
        "/api/v1/projects/W-1",
    ] {
        let missing = work::call(&app, "GET", uri, Some(&token), None).await;
        assert_eq!(missing.status, StatusCode::NOT_FOUND, "{uri}");
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn projects_filter_by_text_client_archive_and_page(pool: PgPool) {
    let admin = seed::bare_user(
        &pool,
        "admin@taskel.test",
        UserKind::Staff,
        UserRole::Admin,
        None,
    )
    .await;
    let token = seed::session_for(&pool, admin).await;
    let acme = seed::client(&pool, "Acme", "acme").await;
    let app = app(pool.clone());
    work::project(&app, &token, "WEB", Some(acme)).await;
    work::project(&app, &token, "INT", None).await;
    work::project(&app, &token, "OPS", Some(acme)).await;
    let archived = work::call(
        &app,
        "PATCH",
        "/api/v1/projects/OPS",
        Some(&token),
        Some(json!({ "is_archived": true })),
    )
    .await;
    assert_eq!(archived.status, StatusCode::OK, "{}", archived.text());

    let total = |uri: &'static str| {
        let app = app.clone();
        let token = token.clone();
        async move {
            let reply = work::call(&app, "GET", uri, Some(&token), None).await;
            assert_eq!(reply.status, StatusCode::OK, "{uri}: {}", reply.text());
            reply.json()["total"].as_i64().expect("a total")
        }
    };
    assert_eq!(total("/api/v1/projects").await, 3);
    let by_client = work::call(
        &app,
        "GET",
        &format!("/api/v1/projects?client_id={acme}"),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(by_client.json()["total"], 2, "WEB and OPS belong to Acme");
    assert_eq!(total("/api/v1/projects?archived=true").await, 1);
    assert_eq!(total("/api/v1/projects?archived=false").await, 2);
    assert_eq!(
        total("/api/v1/projects?q=int").await,
        1,
        "the name and the key are searched"
    );
    assert_eq!(
        total("/api/v1/projects?q=%20%20").await,
        3,
        "a blank search is no filter"
    );

    let paged = work::call(
        &app,
        "GET",
        "/api/v1/projects?limit=2&offset=1",
        Some(&token),
        None,
    )
    .await;
    assert_eq!(paged.json()["total"], 3, "the total ignores the page");
    let paged_body = paged.json();
    let keys: Vec<&str> = paged_body["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["key"].as_str().expect("a key"))
        .collect();
    assert_eq!(keys, ["OPS", "WEB"], "projects come ordered by key");

    for bad in ["/api/v1/projects?limit=0", "/api/v1/projects?offset=-1"] {
        let refused = work::call(&app, "GET", bad, Some(&token), None).await;
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn a_patch_changes_only_what_it_names_and_logs_each_change(pool: PgPool) {
    let admin = seed::bare_user(
        &pool,
        "admin@taskel.test",
        UserKind::Staff,
        UserRole::Admin,
        None,
    )
    .await;
    let token = seed::session_for(&pool, admin).await;
    let acme = seed::client(&pool, "Acme", "acme").await;
    let app = app(pool.clone());
    let project = work::project(&app, &token, "WEB", Some(acme)).await;
    let project_id: Uuid = project["id"]
        .as_str()
        .expect("an id")
        .parse()
        .expect("a uuid");
    let patch = |body: Value| {
        let app = app.clone();
        let token = token.clone();
        async move {
            work::call(
                &app,
                "PATCH",
                "/api/v1/projects/WEB",
                Some(&token),
                Some(body),
            )
            .await
        }
    };

    let renamed = patch(json!({ "name": "Website" })).await;
    assert_eq!(renamed.status, StatusCode::OK, "{}", renamed.text());
    assert_eq!(renamed.json()["name"], "Website");
    assert_eq!(
        renamed.json()["client_name"],
        "Acme",
        "a field not named stays as it was"
    );

    let logged = |pool: PgPool| async move {
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM activity WHERE entity_type = 'project' AND entity_id = $1",
        )
        .bind(project_id)
        .fetch_one(&pool)
        .await
        .expect("the count");
        count
    };
    let before_empty = logged(pool.clone()).await;
    let nothing = patch(json!({})).await;
    assert_eq!(nothing.status, StatusCode::OK);
    assert_eq!(
        logged(pool.clone()).await,
        before_empty,
        "an empty change writes no row"
    );

    let internal = patch(json!({ "client_id": null })).await;
    assert_eq!(internal.status, StatusCode::OK, "{}", internal.text());
    assert!(
        internal.json()["client_id"].is_null(),
        "null makes the project internal"
    );
    assert!(internal.json()["client_name"].is_null());

    let back =
        patch(json!({ "client_id": acme, "is_archived": true, "description": "Closed" })).await;
    assert_eq!(back.status, StatusCode::OK, "{}", back.text());
    assert_eq!(back.json()["client_name"], "Acme");
    assert_eq!(back.json()["is_archived"], true);
    assert_eq!(back.json()["description"], "Closed");

    let unknown = patch(json!({ "client_id": Uuid::from_u128(404) })).await;
    assert_eq!(unknown.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(unknown.json()["error"]["fields"]["client_id"].is_string());
    let key_change = patch(json!({ "key": "NEW" })).await;
    assert_eq!(
        key_change.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "the key never changes"
    );

    let rows: Vec<(String, Value)> = sqlx::query_as(
        "SELECT action, data FROM activity WHERE entity_type = 'project' AND entity_id = $1 ORDER BY at, id",
    )
    .bind(project_id)
    .fetch_all(&pool)
    .await
    .expect("the rows");
    let actions: Vec<&str> = rows.iter().map(|(action, _)| action.as_str()).collect();
    assert_eq!(
        actions,
        [
            "project.created",
            "project.updated",
            "project.updated",
            "project.updated"
        ]
    );
    let client_cleared = &rows[2].1["changes"]["client_id"];
    assert_eq!(client_cleared["old"], acme.to_string());
    assert!(client_cleared["new"].is_null());
    let archived = &rows[3].1["changes"];
    assert_eq!(archived["is_archived"]["new"], true);
    assert_eq!(archived["description"]["new"], "Closed");
    assert!(
        archived.get("name").is_none(),
        "only what changed is logged"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn open_tasks_count_the_unfinished_and_an_archived_project_takes_no_task(pool: PgPool) {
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
    work::task(&app, &token, "WEB", "Open one").await;
    for status in ["done", "canceled"] {
        let finished = work::call(
            &app,
            "POST",
            "/api/v1/tasks",
            Some(&token),
            Some(json!({ "project": "WEB", "title": "Finished", "status": status })),
        )
        .await;
        assert_eq!(finished.status, StatusCode::CREATED, "{}", finished.text());
    }
    let read = work::call(&app, "GET", "/api/v1/projects/WEB", Some(&token), None).await;
    assert_eq!(
        read.json()["open_tasks"],
        1,
        "done and canceled tasks are not open"
    );

    let archived = work::call(
        &app,
        "PATCH",
        "/api/v1/projects/WEB",
        Some(&token),
        Some(json!({ "is_archived": true })),
    )
    .await;
    assert_eq!(archived.status, StatusCode::OK);
    let late = work::call(
        &app,
        "POST",
        "/api/v1/tasks",
        Some(&token),
        Some(json!({ "project": "WEB", "title": "Too late" })),
    )
    .await;
    assert_eq!(
        late.status,
        StatusCode::CONFLICT,
        "an archived project takes no new tasks"
    );
    let tasks_now: i64 = sqlx::query_scalar("SELECT count(*) FROM tasks")
        .fetch_one(&pool)
        .await
        .expect("the count");
    assert_eq!(tasks_now, 3, "the refused task was not written");
}

#[sqlx::test(migrations = "./migrations")]
async fn a_project_description_holds_at_most_50000_characters(pool: PgPool) {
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

    let refused = work::call(
        &app,
        "POST",
        "/api/v1/projects",
        Some(&token),
        Some(json!({ "key": "WEB", "name": "Web", "description": "d".repeat(50_001) })),
    )
    .await;
    assert_eq!(
        refused.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        refused.text()
    );
    assert!(refused.json()["error"]["fields"]["description"].is_string());

    let created = work::call(
        &app,
        "POST",
        "/api/v1/projects",
        Some(&token),
        Some(json!({ "key": "WEB", "name": "Web", "description": "d".repeat(50_000) })),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.text());

    let refused_edit = work::call(
        &app,
        "PATCH",
        "/api/v1/projects/WEB",
        Some(&token),
        Some(json!({ "description": "e".repeat(50_001) })),
    )
    .await;
    assert_eq!(
        refused_edit.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        refused_edit.text()
    );
    assert!(refused_edit.json()["error"]["fields"]["description"].is_string());
    let kept = work::call(&app, "GET", "/api/v1/projects/WEB", Some(&token), None).await;
    assert_eq!(
        kept.json()["description"]
            .as_str()
            .map(|text| text.chars().count()),
        Some(50_000),
        "a refused edit changes nothing"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_database_refuses_a_project_description_over_the_limit(pool: PgPool) {
    // The domain checks the length before it writes; the CHECK of the table holds for any other writer.
    let refused = sqlx::query(
        "INSERT INTO projects (id, key, name, description) VALUES ($1, 'WEB', 'Web', $2)",
    )
    .bind(Uuid::now_v7())
    .bind("d".repeat(50_001))
    .execute(&pool)
    .await;

    let error = refused.expect_err("the table refuses the row");
    assert!(
        error.to_string().contains("projects_description_length"),
        "{error}"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_list_row_holds_at_most_500_characters_of_a_description_and_the_read_holds_all(
    pool: PgPool,
) {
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
    // Accented letters take two bytes each: the list cuts by characters, and says that it did.
    let long = format!("{}tail", "é".repeat(500));
    for (key, description) in [("WEB", long.as_str()), ("INT", "Short.")] {
        let created = work::call(
            &app,
            "POST",
            "/api/v1/projects",
            Some(&token),
            Some(json!({ "key": key, "name": key, "description": description })),
        )
        .await;
        assert_eq!(created.status, StatusCode::CREATED, "{}", created.text());
    }

    let list = work::call(&app, "GET", "/api/v1/projects", Some(&token), None).await;
    let rows = list.json()["items"].as_array().expect("items").clone();
    let web = rows
        .iter()
        .find(|row| row["key"] == "WEB")
        .expect("the WEB row");
    assert_eq!(
        web["description"].as_str().map(|text| text.chars().count()),
        Some(500)
    );
    assert_eq!(web["description_truncated"], true);
    let internal = rows
        .iter()
        .find(|row| row["key"] == "INT")
        .expect("the INT row");
    assert_eq!(internal["description"], "Short.");
    assert_eq!(internal["description_truncated"], false);

    let read = work::call(&app, "GET", "/api/v1/projects/WEB", Some(&token), None).await;
    let whole = read.json()["description"]
        .as_str()
        .expect("a description")
        .to_owned();
    assert_eq!(whole.chars().count(), 504, "the read holds the whole text");
    assert!(whole.ends_with("tail"));
    assert_eq!(read.json()["description_truncated"], false);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_project_that_tickets_of_another_client_use_cannot_change_its_client(pool: PgPool) {
    let admin = seed::bare_user(
        &pool,
        "admin@taskel.test",
        UserKind::Staff,
        UserRole::Admin,
        None,
    )
    .await;
    let token = seed::session_for(&pool, admin).await;
    let acme = seed::client(&pool, "Acme", "acme").await;
    let globex = seed::client(&pool, "Globex", "globex").await;
    let acme_admin = seed::bare_user(
        &pool,
        "admin@acme.test",
        UserKind::Client,
        UserRole::ClientAdmin,
        Some(acme),
    )
    .await;
    let acme_token = seed::session_for(&pool, acme_admin).await;
    let app = app(pool.clone());
    work::project(&app, &token, "ACM", Some(acme)).await;
    tickets::create(
        &app,
        &acme_token,
        json!({ "kind": "bug", "title": "On ACM", "description": "The page is blank.", "project": "ACM" }),
    )
    .await;

    // Tickets of Acme use ACM, so Globex cannot take it, and clearing its client is refused too (milestone M3, security
    // review). The project keeps its client and its name.
    let moved = work::call(
        &app,
        "PATCH",
        "/api/v1/projects/ACM",
        Some(&token),
        Some(json!({ "client_id": globex })),
    )
    .await;
    assert_eq!(moved.status, StatusCode::CONFLICT, "{}", moved.text());
    let cleared = work::call(
        &app,
        "PATCH",
        "/api/v1/projects/ACM",
        Some(&token),
        Some(json!({ "client_id": null })),
    )
    .await;
    assert_eq!(cleared.status, StatusCode::CONFLICT, "{}", cleared.text());
    let kept = work::call(&app, "GET", "/api/v1/projects/ACM", Some(&token), None).await;
    assert_eq!(
        kept.json()["client_id"],
        acme.to_string(),
        "{}",
        kept.text()
    );

    // A project without tickets of another client can still change its client.
    work::project(&app, &token, "GLX", None).await;
    let free = work::call(
        &app,
        "PATCH",
        "/api/v1/projects/GLX",
        Some(&token),
        Some(json!({ "client_id": globex })),
    )
    .await;
    assert_eq!(free.status, StatusCode::OK, "{}", free.text());
    assert_eq!(free.json()["client_id"], globex.to_string());
}

/// Creates a project with `body` and answers the reply.
async fn patch_web(app: &axum::Router, token: &str, body: Value) -> crate::common::Reply {
    work::call(
        app,
        "PATCH",
        "/api/v1/projects/WEB",
        Some(token),
        Some(body),
    )
    .await
}

#[sqlx::test(migrations = "./migrations")]
async fn a_project_has_a_person_in_charge_and_never_an_agent(pool: PgPool) {
    let admin = seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let mia = seed::staff(&pool, "mia@taskel.test", UserRole::Member).await;
    let token = seed::session_for(&pool, admin).await;
    let acme = seed::client(&pool, "Acme", "acme").await;
    let client = seed::client_user(&pool, acme, "ana@acme.test", UserRole::ClientUser).await;
    let app = app(pool.clone());
    let agent = work::call(
        &app,
        "POST",
        "/api/v1/admin/agents",
        Some(&token),
        Some(json!({ "name": "Ticket agent", "autonomy": "all" })),
    )
    .await
    .json()["agent"]["id"]
        .clone();

    let created = work::call(
        &app,
        "POST",
        "/api/v1/projects",
        Some(&token),
        Some(json!({ "key": "WEB", "name": "Website", "lead_id": mia })),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.text());
    assert_eq!(created.json()["lead_id"], json!(mia));
    assert!(created.json()["lead_name"].is_string());

    for nobody in [agent, json!(client), json!(Uuid::now_v7())] {
        let refused = patch_web(&app, &token, json!({ "lead_id": nobody })).await;
        assert_eq!(
            refused.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            refused.text()
        );
        assert!(refused.text().contains("lead_id"), "{}", refused.text());
    }

    // Someone who leaves the team stays named until a person chooses another, and other edits still work.
    sqlx::query("UPDATE users SET is_active = false WHERE id = $1")
        .bind(mia)
        .execute(&pool)
        .await
        .expect("turned off");
    let renamed = patch_web(&app, &token, json!({ "name": "Site", "lead_id": mia })).await;
    assert_eq!(renamed.status, StatusCode::OK, "{}", renamed.text());
    assert_eq!(renamed.json()["lead_id"], json!(mia));

    let cleared = patch_web(&app, &token, json!({ "lead_id": null })).await;
    assert_eq!(cleared.json()["lead_id"], Value::Null);
    let logged: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM activity WHERE action = 'project.updated' AND data::text LIKE '%lead_id%'",
    )
    .fetch_one(&pool)
    .await
    .expect("the count");
    assert_eq!(logged, 1, "only the change of the person is logged");
}
