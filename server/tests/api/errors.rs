//! Every error answer is the JSON error envelope: unknown paths, a wrong method and a body over the limit.

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use serde_json::json;
use sqlx::PgPool;
use taskel_server::BODY_LIMIT_BYTES;

use crate::common::{app, get, send};

#[sqlx::test(migrations = "./migrations")]
async fn unknown_paths_return_the_json_not_found_error(pool: PgPool) {
    for uri in [
        "/api",
        "/api/",
        "/api/unknown",
        "/api/v1/unknown",
        "/api/v1/meta/extra",
        "/",
        "/no-such-page",
    ] {
        let reply = send(app(pool.clone()), get(uri)).await;

        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{uri}");
        assert!(
            reply
                .headers
                .get(header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok())
                .is_some_and(|value| value.starts_with("application/json")),
            "{uri}: content type"
        );
        assert_eq!(
            reply.json(),
            json!({ "error": { "code": "not_found", "message": "Not found." } }),
            "{uri}"
        );
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn wrong_method_answers_the_json_error_and_keeps_allow(pool: PgPool) {
    let request = Request::builder()
        .method("POST")
        .uri("/api/v1/meta")
        .body(Body::empty())
        .expect("the request is valid");

    let reply = send(app(pool), request).await;

    assert_eq!(reply.status, StatusCode::METHOD_NOT_ALLOWED);
    assert!(
        reply
            .headers
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("application/json")),
        "content type"
    );
    assert_eq!(reply.json()["error"]["code"], json!("method_not_allowed"));
    let allow = reply
        .headers
        .get(header::ALLOW)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    assert!(allow.contains("GET"), "Allow is {allow:?}");
}

#[sqlx::test(migrations = "./migrations")]
async fn oversized_body_answers_the_json_error(pool: PgPool) {
    let size = BODY_LIMIT_BYTES + 1;
    let request = Request::builder()
        .method("POST")
        .uri("/api/v1/meta")
        .header(header::CONTENT_LENGTH, size.to_string())
        .body(Body::from(vec![b'x'; size]))
        .expect("the request is valid");

    let reply = send(app(pool), request).await;

    assert_eq!(reply.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(reply.json()["error"]["code"], json!("payload_too_large"));
}
