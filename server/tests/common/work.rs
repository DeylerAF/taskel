//! Helpers of the milestone M2 tests: requests to the work endpoints, and the personal tokens they are called with.

use axum::{Router, http::StatusCode};
use chrono::Utc;
use serde_json::{Value, json};
use sqlx::PgPool;
use taskel_server::domain::api_tokens::{self, CreateToken};
use uuid::Uuid;

use super::{Reply, bare, json as json_request, seed, send};

/// One request to the API with `token` (none for anonymous). A body is sent as JSON.
pub async fn call(
    app: &Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> Reply {
    let request = match body {
        Some(body) => json_request(method, uri, token, &body),
        None => bare(method, uri, token),
    };
    send(app.clone(), request).await
}

/// A project created through the API, which must answer 201. Its name is `Project <key>`.
pub async fn project(app: &Router, token: &str, key: &str, client: Option<Uuid>) -> Value {
    let reply = call(
        app,
        "POST",
        "/api/v1/projects",
        Some(token),
        Some(json!({ "key": key, "name": format!("Project {key}"), "client_id": client })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
    reply.json()
}

/// A task in `project` with `title`, created through the API, which must answer 201.
pub async fn task(app: &Router, token: &str, project: &str, title: &str) -> Value {
    let reply = call(
        app,
        "POST",
        "/api/v1/tasks",
        Some(token),
        Some(json!({ "project": project, "title": title })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
    reply.json()
}

/// A personal token of `user_id`, created through the domain. It is the credential an MCP client holds.
pub async fn personal_token(pool: &PgPool, user_id: Uuid) -> String {
    let session = seed::session_for(pool, user_id).await;
    let actor = seed::actor(pool, &session).await;
    api_tokens::create(
        pool,
        &actor,
        CreateToken {
            name: "test client".to_owned(),
            expires_in_days: None,
        },
        Utc::now(),
    )
    .await
    .expect("the personal token is created")
    .token
}

/// The keys of the items of a task list answer, in the order the answer gives them.
pub fn task_keys(reply: &Reply) -> Vec<String> {
    reply.json()["items"]
        .as_array()
        .expect("a list of items")
        .iter()
        .map(|item| item["key"].as_str().expect("a key").to_owned())
        .collect()
}
