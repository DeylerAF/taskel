//! Security headers (milestone M1, rules): every answer carries them, including the JSON errors and the answers that
//! axum sends without a body. Answers that carry a credential are never cached (milestone M2-0, from M1).

use axum::http::{StatusCode, header};
use serde_json::json;
use sqlx::PgPool;
use taskel_server::{BODY_LIMIT_BYTES, domain::common::UserRole};

use crate::common::{
    Reply, app, assert_security_headers, bare, get, json,
    seed::{self, PASSWORD},
    send,
};

/// The answer must say `Cache-Control: no-store`. `what` names the answer in a failure.
fn assert_no_store(reply: &Reply, what: &str) {
    assert_eq!(
        reply.header(header::CACHE_CONTROL).as_deref(),
        Some("no-store"),
        "{what}"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn every_answer_carries_the_security_headers(pool: PgPool) {
    let app = app(pool);

    for (request, what) in [
        (get("/healthz"), "health"),
        (get("/api/v1/meta"), "meta"),
        (get("/api/unknown"), "unknown api path"),
        (bare("POST", "/api/v1/meta", None), "wrong method"),
        (get("/api/v1/auth/me"), "unauthorized"),
    ] {
        let reply = send(app.clone(), request).await;
        assert_security_headers(&reply, what);
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn an_oversized_body_carries_the_security_headers_too(pool: PgPool) {
    let oversized = json!({ "email": "x".repeat(BODY_LIMIT_BYTES) });

    let reply = send(
        app(pool),
        json("POST", "/api/v1/auth/login", None, &oversized),
    )
    .await;

    assert_eq!(reply.status, axum::http::StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(reply.json()["error"]["code"], "payload_too_large");
    assert_security_headers(&reply, "payload too large");
}

/// A session token, a personal token, a new account's invitation link, a re-issued link and the session that an accepted
/// link opens are all credentials, so none of their answers is cached.
#[sqlx::test(migrations = "./migrations")]
async fn answers_that_carry_a_credential_are_never_cached(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool.clone());

    let signed_in = seed::attempt_sign_in(&app, "admin@taskel.test", PASSWORD).await;
    assert_eq!(signed_in.status, StatusCode::OK, "{}", signed_in.text());
    assert_no_store(&signed_in, "sign-in");
    let session = signed_in.json()["token"]
        .as_str()
        .expect("the answer has a session token")
        .to_owned();

    let personal = send(
        app.clone(),
        json(
            "POST",
            "/api/v1/auth/tokens",
            Some(&session),
            &json!({ "name": "Laptop" }),
        ),
    )
    .await;
    assert_eq!(personal.status, StatusCode::CREATED, "{}", personal.text());
    assert_no_store(&personal, "personal token");

    let created = send(
        app.clone(),
        json(
            "POST",
            "/api/v1/users",
            Some(&session),
            &json!({
                "email": "newcomer@taskel.test",
                "name": "Newcomer",
                "kind": "staff",
                "role": "member"
            }),
        ),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.text());
    assert_no_store(&created, "new account and its invitation link");
    let newcomer = created.json()["user"]["id"]
        .as_str()
        .expect("the account has an id")
        .to_owned();

    let reissued = send(
        app.clone(),
        bare(
            "POST",
            &format!("/api/v1/users/{newcomer}/invite"),
            Some(&session),
        ),
    )
    .await;
    assert_eq!(reissued.status, StatusCode::OK, "{}", reissued.text());
    assert_no_store(&reissued, "re-issued invitation link");
    let link = reissued.json()["invite_url"]
        .as_str()
        .expect("the answer has a link")
        .to_owned();

    let accepted = send(
        app.clone(),
        json(
            "POST",
            "/api/v1/auth/invites/accept",
            None,
            &json!({ "token": seed::token_from_link(&link), "password": "a fresh password for me" }),
        ),
    )
    .await;
    assert_eq!(accepted.status, StatusCode::OK, "{}", accepted.text());
    assert_no_store(&accepted, "accepted invitation");
}
