//! Helpers of the milestone M3 tests: ticket requests, and the fixtures that no endpoint writes yet (attachments and the link
//! of a task to a ticket). Those fixtures use SQL, the way the seed fixtures set times; every request goes through the router.

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use super::work;
use axum::Router;

/// The body of a bug report that a client user files: the three fields every client gives.
pub fn bug(title: &str) -> Value {
    json!({
        "kind": "bug",
        "title": title,
        "description": "The page shows an error after I sign in."
    })
}

/// A ticket created through the API with `body`, which must answer 201. Returns the answer.
pub async fn create(app: &Router, token: &str, body: Value) -> Value {
    let reply = work::call(app, "POST", "/api/v1/tickets", Some(token), Some(body)).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
    reply.json()
}

/// The key of a ticket answer, such as `TK-1001`.
pub fn key(ticket: &Value) -> String {
    ticket["key"].as_str().expect("a key").to_owned()
}

/// The id of the ticket with `key`. Client answers carry no id, so tests read it here.
pub async fn id_of(pool: &PgPool, key: &str) -> Uuid {
    let number: i32 = key
        .trim_start_matches("TK-")
        .parse()
        .expect("a ticket number");
    sqlx::query_scalar("SELECT id FROM tickets WHERE number = $1")
        .bind(number)
        .fetch_one(pool)
        .await
        .expect("the ticket exists")
}

/// The field names of a JSON object, sorted, so that a test can compare them with an exact list.
pub fn fields(value: &Value) -> Vec<String> {
    let mut names: Vec<String> = value
        .as_object()
        .expect("an object")
        .keys()
        .cloned()
        .collect();
    names.sort();
    names
}

/// Sets the name of a user. The fixtures of the users are all named alike, so a test that reads names sets its own.
pub async fn name_user(pool: &PgPool, user_id: Uuid, name: &str) {
    sqlx::query("UPDATE users SET name = $2 WHERE id = $1")
        .bind(user_id)
        .bind(name)
        .execute(pool)
        .await
        .expect("the user is renamed");
}

/// Inserts an attachment on the ticket `ticket_id`: on the message `message_id` when one is given, otherwise on the ticket
/// itself. The row is written as an upload by the ticket's reporter would write it (the uploads of M3-B), so the file is the
/// reporter's own, and it does not count as news for the reporter. The file itself is not stored: the rows are what a list or
/// a detail reads. Returns the attachment id.
pub async fn insert_attachment(
    pool: &PgPool,
    ticket_id: Uuid,
    message_id: Option<Uuid>,
    file_name: &str,
) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO attachments (id, ticket_id, message_id, uploader_id, file_name, content_type, size_bytes, storage_key) \
         VALUES ($1, $2, $3, (SELECT reporter_id FROM tickets WHERE id = $2), $4, 'image/png', 1024, $5)",
    )
    .bind(id)
    .bind(ticket_id)
    .bind(message_id)
    .bind(file_name)
    .bind(Uuid::now_v7().to_string())
    .execute(pool)
    .await
    .expect("the attachment is stored");
    id
}

/// Sets the AI consent of a client (`clients.ai_enabled`), which an administrator sets in the client's settings. The fixtures
/// make every client without consent, so a test that uses the ticket tools of MCP turns it on where it needs it.
pub async fn set_ai_consent(pool: &PgPool, client_id: Uuid, enabled: bool) {
    sqlx::query("UPDATE clients SET ai_enabled = $2 WHERE id = $1")
        .bind(client_id)
        .bind(enabled)
        .execute(pool)
        .await
        .expect("the client is updated");
}

/// Links the task `task_id` to the ticket `ticket_id`, as the ticket-to-task step of M3-B will do.
pub async fn link_task(pool: &PgPool, task_id: Uuid, ticket_id: Uuid) {
    sqlx::query("UPDATE tasks SET ticket_id = $2 WHERE id = $1")
        .bind(task_id)
        .bind(ticket_id)
        .execute(pool)
        .await
        .expect("the task is linked");
}
