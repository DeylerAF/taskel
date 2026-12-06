//! Client management of milestone M1 over HTTP: creation and its slug rules, edits that log only real changes, deactivation
//! that signs out the users of the client, and the client list with its filters and pages.

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use taskel_server::domain::common::{UserKind, UserRole};
use uuid::Uuid;

use crate::common::{
    app, bare, json as request_json,
    seed::{self, PASSWORD},
    send,
};

/// The activity rows of one entity as `(action, data)` pairs, sorted, so that a test can compare them as a set.
async fn activity_of(pool: &PgPool, entity_id: Uuid) -> Vec<(String, Value)> {
    let mut rows: Vec<(String, Value)> =
        sqlx::query_as("SELECT action, data FROM activity WHERE entity_id = $1")
            .bind(entity_id)
            .fetch_all(pool)
            .await
            .expect("the rows");
    rows.sort_by(|left, right| {
        left.0
            .cmp(&right.0)
            .then(left.1.to_string().cmp(&right.1.to_string()))
    });
    rows
}

/// The id in the `id` field of an answer.
fn id_of(body: &Value) -> Uuid {
    body["id"].as_str().expect("an id").parse().expect("a UUID")
}

#[sqlx::test(migrations = "./migrations")]
async fn an_admin_creates_a_client_and_the_creation_is_logged(pool: PgPool) {
    let admin = seed::bare_user(
        &pool,
        "admin@taskel.test",
        UserKind::Staff,
        UserRole::Admin,
        None,
    )
    .await;
    let token = seed::session_for(&pool, admin).await;

    let reply = send(
        app(pool.clone()),
        request_json(
            "POST",
            "/api/v1/clients",
            Some(&token),
            &json!({ "name": "Initech", "slug": "Initech-Labs" }),
        ),
    )
    .await;

    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
    let body = reply.json();
    assert_eq!(body["slug"], "initech-labs", "the slug is lowercased");
    assert_eq!(body["is_active"], true);
    assert_eq!(body["ai_enabled"], false);
    assert_eq!(body["user_count"], 0);
    assert_eq!(
        activity_of(&pool, id_of(&body)).await,
        vec![(
            "client.created".to_owned(),
            json!({ "slug": "initech-labs" })
        )]
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_slug_is_derived_when_missing_and_taken_or_malformed_slugs_are_refused(pool: PgPool) {
    seed::client(&pool, "Acme", "acme").await;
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

    let derived = send(
        app.clone(),
        request_json(
            "POST",
            "/api/v1/clients",
            Some(&token),
            &json!({ "name": "  Initech & Sons!! ", "slug": "  " }),
        ),
    )
    .await;
    assert_eq!(derived.status, StatusCode::CREATED, "{}", derived.text());
    assert_eq!(derived.json()["slug"], "initech-sons");

    let taken = send(
        app.clone(),
        request_json(
            "POST",
            "/api/v1/clients",
            Some(&token),
            &json!({ "name": "Acme Two", "slug": "acme" }),
        ),
    )
    .await;
    assert_eq!(taken.status, StatusCode::CONFLICT, "{}", taken.text());

    let malformed = send(
        app.clone(),
        request_json(
            "POST",
            "/api/v1/clients",
            Some(&token),
            &json!({ "name": "Tiny", "slug": "a" }),
        ),
    )
    .await;
    assert_eq!(malformed.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        malformed.json()["error"]["fields"]["slug"].is_string(),
        "{}",
        malformed.text()
    );

    let blank_name = send(
        app.clone(),
        request_json(
            "POST",
            "/api/v1/clients",
            Some(&token),
            &json!({ "name": "   " }),
        ),
    )
    .await;
    assert_eq!(blank_name.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(blank_name.json()["error"]["fields"]["name"].is_string());

    let unknown_field = send(
        app,
        request_json(
            "POST",
            "/api/v1/clients",
            Some(&token),
            &json!({ "name": "Owned", "owner": "x" }),
        ),
    )
    .await;
    assert_eq!(unknown_field.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        unknown_field.json()["error"]["fields"],
        json!({}),
        "an unknown field names no field: {}",
        unknown_field.text()
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn an_admin_edits_a_client_and_only_real_changes_are_logged(pool: PgPool) {
    let acme = seed::client(&pool, "Acme", "acme").await;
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
    let path = format!("/api/v1/clients/{acme}");

    let renamed = send(
        app.clone(),
        request_json(
            "PATCH",
            &path,
            Some(&token),
            &json!({ "name": "Acme Corp" }),
        ),
    )
    .await;
    assert_eq!(renamed.status, StatusCode::OK, "{}", renamed.text());
    assert_eq!(renamed.json()["name"], "Acme Corp");

    // The same name again changes nothing, so no row is written.
    let same = send(
        app.clone(),
        request_json(
            "PATCH",
            &path,
            Some(&token),
            &json!({ "name": "Acme Corp" }),
        ),
    )
    .await;
    assert_eq!(same.status, StatusCode::OK);

    let consent = send(
        app.clone(),
        request_json(
            "PATCH",
            &path,
            Some(&token),
            &json!({ "name": "Acme Corp", "ai_enabled": true }),
        ),
    )
    .await;
    assert_eq!(consent.status, StatusCode::OK);
    assert_eq!(consent.json()["ai_enabled"], true);

    let slug_change = send(
        app,
        request_json("PATCH", &path, Some(&token), &json!({ "slug": "other" })),
    )
    .await;
    assert_eq!(
        slug_change.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "the slug never changes"
    );

    // Sorted by action, then by data: the `ai_enabled` change sorts before the `name` change.
    assert_eq!(
        activity_of(&pool, acme).await,
        vec![
            (
                "client.updated".to_owned(),
                json!({ "fields": ["ai_enabled"] })
            ),
            ("client.updated".to_owned(), json!({ "fields": ["name"] })),
        ]
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn deactivating_a_client_signs_out_its_users_and_reactivating_lets_them_back_in(
    pool: PgPool,
) {
    let acme = seed::client(&pool, "Acme", "acme").await;
    seed::client_user(&pool, acme, "admin@acme.test", UserRole::ClientAdmin).await;
    seed::client_user(&pool, acme, "user@acme.test", UserRole::ClientUser).await;
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool.clone());
    let admin = seed::sign_in(&app, "admin@taskel.test").await;
    let acme_admin = seed::sign_in(&app, "admin@acme.test").await;
    let path = format!("/api/v1/clients/{acme}");

    let off = send(
        app.clone(),
        request_json("PATCH", &path, Some(&admin), &json!({ "is_active": false })),
    )
    .await;
    assert_eq!(off.status, StatusCode::OK, "{}", off.text());
    assert_eq!(off.json()["is_active"], false);

    let signed_out = send(
        app.clone(),
        bare("GET", "/api/v1/auth/me", Some(&acme_admin)),
    )
    .await;
    assert_eq!(
        signed_out.status,
        StatusCode::UNAUTHORIZED,
        "the session of its user is revoked"
    );
    let refused = seed::attempt_sign_in(&app, "user@acme.test", PASSWORD).await;
    assert_eq!(
        refused.status,
        StatusCode::UNAUTHORIZED,
        "a user of an inactive client cannot sign in"
    );

    let on = send(
        app.clone(),
        request_json("PATCH", &path, Some(&admin), &json!({ "is_active": true })),
    )
    .await;
    assert_eq!(on.status, StatusCode::OK);
    let back = seed::attempt_sign_in(&app, "user@acme.test", PASSWORD).await;
    assert_eq!(
        back.status,
        StatusCode::OK,
        "the user signs in again once the client is active"
    );

    let old_session = send(app, bare("GET", "/api/v1/auth/me", Some(&acme_admin))).await;
    assert_eq!(
        old_session.status,
        StatusCode::UNAUTHORIZED,
        "reactivating does not bring a session back"
    );

    assert_eq!(
        activity_of(&pool, acme).await,
        vec![
            (
                "client.updated".to_owned(),
                json!({ "fields": ["is_active"] })
            ),
            (
                "client.updated".to_owned(),
                json!({ "fields": ["is_active"] })
            ),
        ]
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_client_list_counts_users_filters_and_pages(pool: PgPool) {
    let acme = seed::client(&pool, "Acme", "acme").await;
    let globex = seed::client(&pool, "Globex", "globex").await;
    let initech = seed::client(&pool, "Initech", "initech").await;
    seed::bare_user(
        &pool,
        "admin@acme.test",
        UserKind::Client,
        UserRole::ClientAdmin,
        Some(acme),
    )
    .await;
    seed::bare_user(
        &pool,
        "user@acme.test",
        UserKind::Client,
        UserRole::ClientUser,
        Some(acme),
    )
    .await;
    seed::bare_user(
        &pool,
        "user@globex.test",
        UserKind::Client,
        UserRole::ClientUser,
        Some(globex),
    )
    .await;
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
    let off = send(
        app.clone(),
        request_json(
            "PATCH",
            &format!("/api/v1/clients/{initech}"),
            Some(&token),
            &json!({ "is_active": false }),
        ),
    )
    .await;
    assert_eq!(off.status, StatusCode::OK);

    let all = send(app.clone(), bare("GET", "/api/v1/clients", Some(&token))).await;
    let body = all.json();
    assert_eq!(body["total"], 3);
    let names: Vec<&str> = body["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["name"].as_str().expect("a name"))
        .collect();
    assert_eq!(names, ["Acme", "Globex", "Initech"], "ordered by name");
    assert_eq!(body["items"][0]["user_count"], 2);
    assert_eq!(body["items"][1]["user_count"], 1);
    assert_eq!(body["items"][2]["user_count"], 0);

    let search = send(
        app.clone(),
        bare("GET", "/api/v1/clients?q=GLOB", Some(&token)),
    )
    .await;
    assert_eq!(search.json()["total"], 1);
    assert_eq!(search.json()["items"][0]["slug"], "globex");

    let inactive = send(
        app.clone(),
        bare("GET", "/api/v1/clients?active=false", Some(&token)),
    )
    .await;
    assert_eq!(inactive.json()["total"], 1);
    assert_eq!(inactive.json()["items"][0]["slug"], "initech");

    let second = send(
        app.clone(),
        bare("GET", "/api/v1/clients?limit=1&offset=1", Some(&token)),
    )
    .await;
    assert_eq!(second.json()["total"], 3, "the total ignores the page");
    assert_eq!(second.json()["items"][0]["name"], "Globex");

    let bad_page = send(
        app.clone(),
        bare("GET", "/api/v1/clients?limit=0", Some(&token)),
    )
    .await;
    assert_eq!(bad_page.status, StatusCode::UNPROCESSABLE_ENTITY);

    let acme_admin = seed::session_for(
        &pool,
        seed::bare_user(
            &pool,
            "boss@acme.test",
            UserKind::Client,
            UserRole::ClientAdmin,
            Some(acme),
        )
        .await,
    )
    .await;
    let client_list = send(app, bare("GET", "/api/v1/clients", Some(&acme_admin))).await;
    assert_eq!(
        client_list.status,
        StatusCode::FORBIDDEN,
        "client users never list clients"
    );
}
