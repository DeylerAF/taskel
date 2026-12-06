//! Personal access tokens: who may create them, what they show, how they expire and are revoked, and the rule that
//! credential management needs a session.

use axum::http::StatusCode;
use chrono::{Duration, Utc};
use serde_json::json;
use sqlx::PgPool;
use taskel_server::domain::common::{UserRole, Via};

use crate::common::{
    app, bare, json,
    seed::{self, PASSWORD},
    send,
};

/// Creates a personal token for the signed-in session `session` and returns the answer.
async fn create_token(
    app: &axum::Router,
    session: &str,
    name: &str,
    days: Option<i64>,
) -> crate::common::Reply {
    let mut body = json!({ "name": name });
    if let Some(days) = days {
        body["expires_in_days"] = json!(days);
    }
    send(
        app.clone(),
        json("POST", "/api/v1/auth/tokens", Some(session), &body),
    )
    .await
}

#[sqlx::test(migrations = "./migrations")]
async fn a_staff_member_creates_a_token_shown_once_that_then_acts_as_them(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool.clone());
    let session = seed::sign_in(&app, "admin@taskel.test").await;

    let created = create_token(&app, &session, "build script", None).await;

    assert_eq!(created.status, StatusCode::CREATED, "{}", created.text());
    let body = created.json();
    let token = body["token"]
        .as_str()
        .expect("the token is shown")
        .to_owned();
    assert!(token.starts_with("qdp_"), "{token}");
    assert_eq!(body["item"]["name"], "build script");
    assert_eq!(body["item"]["token_hint"], &token[token.len() - 4..]);
    assert!(
        body["item"].get("token").is_none(),
        "the list entry has no token"
    );
    let expires = body["item"]["expires_at"].as_str().expect("an expiry");
    let expires: chrono::DateTime<Utc> = expires.parse().expect("an RFC 3339 time");
    assert!(
        (expires - (Utc::now() + Duration::days(90)))
            .num_seconds()
            .abs()
            < 60
    );

    // The token signs requests in as the account, through the REST API.
    let me = send(app.clone(), bare("GET", "/api/v1/auth/me", Some(&token))).await;
    assert_eq!(me.status, StatusCode::OK, "{}", me.text());
    assert_eq!(me.json()["user"]["email"], "admin@taskel.test");
    let actor = seed::actor(&pool, &token).await;
    assert_eq!(actor.via, Via::Api);

    // The list shows the hint and never the token.
    let listed = send(app, bare("GET", "/api/v1/auth/tokens", Some(&session))).await;
    assert_eq!(listed.status, StatusCode::OK);
    assert_eq!(listed.json()["total"], 1);
    assert_eq!(
        listed.json()["items"][0]["token_hint"],
        &token[token.len() - 4..]
    );
    assert!(!listed.text().contains(&token), "the token is never listed");

    // Using it stamps the last use.
    assert!(seed::token_last_used(&pool, &token).await.is_some());
    let logged: i64 =
        sqlx::query_scalar("SELECT count(*) FROM activity WHERE action = 'token.created'")
            .fetch_one(&pool)
            .await
            .expect("count");
    assert_eq!(logged, 1);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_token_lasts_ninety_days_by_default_and_the_lifetime_is_checked(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool.clone());
    let session = seed::sign_in(&app, "admin@taskel.test").await;

    let longest = create_token(&app, &session, "long", Some(365)).await;
    assert_eq!(longest.status, StatusCode::CREATED, "{}", longest.text());
    let too_short = create_token(&app, &session, "zero", Some(0)).await;
    let too_long = create_token(&app, &session, "forever", Some(366)).await;

    for refused in [too_short, too_long] {
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(refused.json()["error"]["fields"]["expires_in_days"].is_string());
    }
    let expires: chrono::DateTime<Utc> = longest.json()["item"]["expires_at"]
        .as_str()
        .expect("an expiry")
        .parse()
        .expect("an RFC 3339 time");
    assert!(
        (expires - (Utc::now() + Duration::days(365)))
            .num_seconds()
            .abs()
            < 60
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_token_name_is_checked(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool.clone());
    let session = seed::sign_in(&app, "admin@taskel.test").await;

    let blank = create_token(&app, &session, "   ", None).await;
    let long = create_token(&app, &session, &"n".repeat(81), None).await;

    assert_eq!(blank.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(blank.json()["error"]["fields"]["name"].is_string());
    assert_eq!(long.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrations = "./migrations")]
async fn client_users_cannot_manage_tokens(pool: PgPool) {
    let acme = seed::client(&pool, "Acme", "acme").await;
    seed::client_user(&pool, acme, "admin@acme.test", UserRole::ClientAdmin).await;
    let app = app(pool.clone());
    let session = seed::sign_in(&app, "admin@acme.test").await;

    let listed = send(
        app.clone(),
        bare("GET", "/api/v1/auth/tokens", Some(&session)),
    )
    .await;
    let created = create_token(&app, &session, "nope", None).await;
    let deleted = send(
        app.clone(),
        bare(
            "DELETE",
            "/api/v1/auth/tokens/00000000-0000-0000-0000-000000000000",
            Some(&session),
        ),
    )
    .await;

    assert_eq!(listed.status, StatusCode::FORBIDDEN);
    assert_eq!(created.status, StatusCode::FORBIDDEN);
    assert_eq!(deleted.status, StatusCode::FORBIDDEN);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_personal_token_cannot_manage_credentials_but_can_read_and_edit_the_profile(
    pool: PgPool,
) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool.clone());
    let session = seed::sign_in(&app, "admin@taskel.test").await;
    let token = create_token(&app, &session, "script", None).await.json()["token"]
        .as_str()
        .expect("the token")
        .to_owned();
    let some_session = seed::session_id(&pool, &session).await.to_string();

    let tokens = send(
        app.clone(),
        bare("GET", "/api/v1/auth/tokens", Some(&token)),
    )
    .await;
    let mint = create_token(&app, &token, "more", None).await;
    let sessions = send(
        app.clone(),
        bare("GET", "/api/v1/auth/sessions", Some(&token)),
    )
    .await;
    let sign_out_session = send(
        app.clone(),
        bare(
            "DELETE",
            &format!("/api/v1/auth/sessions/{some_session}"),
            Some(&token),
        ),
    )
    .await;
    let revoke_token = send(
        app.clone(),
        bare(
            "DELETE",
            "/api/v1/auth/tokens/00000000-0000-0000-0000-000000000000",
            Some(&token),
        ),
    )
    .await;
    let password = send(
        app.clone(),
        json(
            "POST",
            "/api/v1/auth/password",
            Some(&token),
            &json!({ "current_password": PASSWORD, "new_password": "another good phrase" }),
        ),
    )
    .await;

    for refused in [
        tokens,
        mint,
        sessions,
        sign_out_session,
        revoke_token,
        password,
    ] {
        assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.text());
        assert_eq!(refused.json()["error"]["code"], "forbidden");
    }

    // The profile is the account's own, and a token may edit it.
    let profile = send(
        app.clone(),
        json(
            "PATCH",
            "/api/v1/auth/me",
            Some(&token),
            &json!({ "locale": "en" }),
        ),
    )
    .await;
    assert_eq!(profile.status, StatusCode::OK, "{}", profile.text());
    // The session that minted the token still works, and the password is unchanged.
    let still = send(app.clone(), bare("GET", "/api/v1/auth/me", Some(&session))).await;
    assert_eq!(still.status, StatusCode::OK);
    let signed_in = send(
        app,
        json(
            "POST",
            "/api/v1/auth/login",
            None,
            &json!({ "email": "admin@taskel.test", "password": PASSWORD, "client": "web" }),
        ),
    )
    .await;
    assert_eq!(signed_in.status, StatusCode::OK);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_token_is_listed_until_revoked_and_revoking_it_stops_it(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool.clone());
    let session = seed::sign_in(&app, "admin@taskel.test").await;
    let keep = create_token(&app, &session, "keep", None).await;
    let drop = create_token(&app, &session, "drop", None).await;
    let drop_id = drop.json()["item"]["id"]
        .as_str()
        .expect("an id")
        .to_owned();
    let drop_token = drop.json()["token"].as_str().expect("a token").to_owned();

    let revoke = send(
        app.clone(),
        bare(
            "DELETE",
            &format!("/api/v1/auth/tokens/{drop_id}"),
            Some(&session),
        ),
    )
    .await;
    assert_eq!(revoke.status, StatusCode::NO_CONTENT, "{}", revoke.text());
    let repeated = send(
        app.clone(),
        bare(
            "DELETE",
            &format!("/api/v1/auth/tokens/{drop_id}"),
            Some(&session),
        ),
    )
    .await;
    assert_eq!(
        repeated.status,
        StatusCode::NO_CONTENT,
        "revoking twice is harmless"
    );

    let listed = send(
        app.clone(),
        bare("GET", "/api/v1/auth/tokens", Some(&session)),
    )
    .await;
    assert_eq!(listed.json()["total"], 1);
    assert_eq!(listed.json()["items"][0]["name"], "keep");
    let refused = send(
        app.clone(),
        bare("GET", "/api/v1/auth/me", Some(&drop_token)),
    )
    .await;
    assert_eq!(refused.status, StatusCode::UNAUTHORIZED);
    let kept_token = keep.json()["token"].as_str().expect("a token").to_owned();
    let works = send(app, bare("GET", "/api/v1/auth/me", Some(&kept_token))).await;
    assert_eq!(works.status, StatusCode::OK);
}

#[sqlx::test(migrations = "./migrations")]
async fn another_persons_token_and_a_bad_id_are_not_found(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    seed::staff(&pool, "member@taskel.test", UserRole::Member).await;
    let app = app(pool.clone());
    let admin = seed::sign_in(&app, "admin@taskel.test").await;
    let member = seed::sign_in(&app, "member@taskel.test").await;
    let theirs = create_token(&app, &member, "theirs", None).await;
    let their_id = theirs.json()["item"]["id"]
        .as_str()
        .expect("an id")
        .to_owned();
    let their_token = theirs.json()["token"].as_str().expect("a token").to_owned();

    let attempt = send(
        app.clone(),
        bare(
            "DELETE",
            &format!("/api/v1/auth/tokens/{their_id}"),
            Some(&admin),
        ),
    )
    .await;
    let malformed = send(
        app.clone(),
        bare("DELETE", "/api/v1/auth/tokens/not-an-id", Some(&admin)),
    )
    .await;

    assert_eq!(attempt.status, StatusCode::NOT_FOUND);
    assert_eq!(malformed.status, StatusCode::NOT_FOUND);
    let still = send(app, bare("GET", "/api/v1/auth/me", Some(&their_token))).await;
    assert_eq!(still.status, StatusCode::OK);
}

#[sqlx::test(migrations = "./migrations")]
async fn an_expired_token_or_one_of_a_deactivated_user_is_unauthorized(pool: PgPool) {
    let member = seed::staff(&pool, "member@taskel.test", UserRole::Member).await;
    let app = app(pool.clone());
    let session = seed::sign_in(&app, "member@taskel.test").await;
    let expired = create_token(&app, &session, "old", None).await.json()["token"]
        .as_str()
        .expect("a token")
        .to_owned();
    seed::set_token_expiry(&pool, &expired, Some(Utc::now() - Duration::minutes(1))).await;
    let live = create_token(&app, &session, "live", None).await.json()["token"]
        .as_str()
        .expect("a token")
        .to_owned();
    let expired_reply = send(app.clone(), bare("GET", "/api/v1/auth/me", Some(&expired))).await;
    assert_eq!(expired_reply.status, StatusCode::UNAUTHORIZED);

    seed::set_user_active(&pool, member, false).await;

    let deactivated = send(app, bare("GET", "/api/v1/auth/me", Some(&live))).await;
    assert_eq!(deactivated.status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_token_records_its_last_use_at_most_once_a_minute(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool.clone());
    let session = seed::sign_in(&app, "admin@taskel.test").await;
    let token = create_token(&app, &session, "busy", None).await.json()["token"]
        .as_str()
        .expect("a token")
        .to_owned();

    send(app.clone(), bare("GET", "/api/v1/auth/me", Some(&token))).await;
    let first = seed::token_last_used(&pool, &token).await.expect("stamped");
    send(app, bare("GET", "/api/v1/auth/me", Some(&token))).await;
    let second = seed::token_last_used(&pool, &token).await.expect("stamped");

    assert_eq!(first.timestamp_micros(), second.timestamp_micros());
}

#[sqlx::test(migrations = "./migrations")]
async fn a_token_list_pages_and_counts_only_live_tokens(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool.clone());
    let session = seed::sign_in(&app, "admin@taskel.test").await;
    for name in ["one", "two", "three"] {
        create_token(&app, &session, name, None).await;
    }

    let page = send(
        app,
        bare(
            "GET",
            "/api/v1/auth/tokens?limit=2&offset=1",
            Some(&session),
        ),
    )
    .await;

    assert_eq!(page.status, StatusCode::OK);
    assert_eq!(page.json()["total"], 3);
    assert_eq!(page.json()["items"].as_array().map(Vec::len), Some(2));
}
