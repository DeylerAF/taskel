//! `GET /api/v1/meta` returns the `MetaDto` that the frontend types are generated from.

use axum::http::{StatusCode, header};
use serde_json::json;
use sqlx::PgPool;
use taskel_server::domain::{
    common::UserRole,
    meta::{MetaDto, PRODUCT_NAME},
};

use crate::common::{self, app, get, seed, send};

#[sqlx::test(migrations = "./migrations")]
async fn meta_describes_the_server_without_the_assistant(pool: PgPool) {
    let reply = send(app(pool), get("/api/v1/meta")).await;

    assert_eq!(reply.status, StatusCode::OK);
    assert!(
        reply
            .headers
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("application/json")),
        "content type"
    );
    assert_eq!(
        reply.json(),
        json!({
            "name": "Taskel",
            "version": env!("CARGO_PKG_VERSION"),
            "assistant_enabled": false
        })
    );
    let dto: MetaDto = serde_json::from_slice(&reply.body).expect("the body is a MetaDto");
    assert_eq!(dto.name, PRODUCT_NAME);
}

#[sqlx::test(migrations = "./migrations")]
async fn meta_reports_the_assistant_once_a_connection_and_a_model_are_chosen(pool: PgPool) {
    let admin = seed::staff(&pool, "owner@example.test", UserRole::Admin).await;
    let token = seed::session_for(&pool, admin).await;
    let app = app(pool.clone());
    let created = send(
        app.clone(),
        common::json(
            "POST",
            "/api/v1/admin/model-connections",
            Some(&token),
            &json!({ "label": "Meta main", "provider": "meta", "api_key": "sk-meta-test-1234" }),
        ),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.text());
    let id = created.json()["id"].as_str().expect("the id").to_owned();
    assert_eq!(
        send(app.clone(), get("/api/v1/meta")).await.json()["assistant_enabled"],
        json!(false),
        "a connection alone does not configure the assistant"
    );

    let chosen = send(
        app.clone(),
        common::json(
            "PUT",
            "/api/v1/admin/assistant",
            Some(&token),
            &json!({ "connection_id": id, "model": "muse-ember-1.0", "effort": "low", "allow_training": false }),
        ),
    )
    .await;
    assert_eq!(chosen.status, StatusCode::OK, "{}", chosen.text());
    assert_eq!(
        send(app, get("/api/v1/meta")).await.json()["assistant_enabled"],
        json!(true)
    );
}
