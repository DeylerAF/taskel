//! Sessions and the caller's own account: who a token belongs to, sliding and the absolute cap, sign-out, the session
//! list, revocation, the password change and the profile.

use axum::http::StatusCode;
use chrono::{Duration, Utc};
use serde_json::json;
use sqlx::PgPool;
use taskel_server::domain::common::{UserKind, UserRole};

use crate::common::{
    app, bare, json,
    seed::{self, PASSWORD},
    send,
};

#[sqlx::test(migrations = "./migrations")]
async fn me_shows_the_account_and_no_client_for_staff(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool.clone());
    let token = seed::sign_in(&app, "admin@taskel.test").await;

    let reply = send(app, bare("GET", "/api/v1/auth/me", Some(&token))).await;

    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    assert_eq!(reply.json()["user"]["email"], "admin@taskel.test");
    assert!(reply.json()["client"].is_null());
}

#[sqlx::test(migrations = "./migrations")]
async fn me_shows_the_own_client_with_its_user_count(pool: PgPool) {
    let acme = seed::client(&pool, "Acme", "acme").await;
    seed::client_user(&pool, acme, "admin@acme.test", UserRole::ClientAdmin).await;
    seed::client_user(&pool, acme, "user@acme.test", UserRole::ClientUser).await;
    let app = app(pool.clone());
    let token = seed::sign_in(&app, "admin@acme.test").await;

    let reply = send(app, bare("GET", "/api/v1/auth/me", Some(&token))).await;

    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    assert_eq!(reply.json()["client"]["name"], "Acme");
    assert_eq!(reply.json()["client"]["slug"], "acme");
    assert_eq!(reply.json()["client"]["user_count"], 2);
}

#[sqlx::test(migrations = "./migrations")]
async fn missing_malformed_and_invite_tokens_are_unauthorized(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool.clone());
    let session = seed::sign_in(&app, "admin@taskel.test").await;
    let by = seed::actor(&pool, &session).await;
    let (_, invite_token) = seed::invite(
        &pool,
        &by,
        "new@taskel.test",
        UserKind::Staff,
        UserRole::Member,
        None,
    )
    .await;

    let none = send(app.clone(), bare("GET", "/api/v1/auth/me", None)).await;
    assert_eq!(none.status, StatusCode::UNAUTHORIZED);
    assert_eq!(none.json()["error"]["code"], "unauthorized");

    for header in ["Bearer nonsense", "Basic dXNlcjpwYXNz", "Bearer qds_short"] {
        let request = axum::http::Request::builder()
            .uri("/api/v1/auth/me")
            .header(axum::http::header::AUTHORIZATION, header)
            .body(axum::body::Body::empty())
            .expect("the request is valid");
        let reply = send(app.clone(), request).await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{header}");
    }

    // An invitation link is not a credential for the API.
    let with_invite = send(app, bare("GET", "/api/v1/auth/me", Some(&invite_token))).await;
    assert_eq!(with_invite.status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "./migrations")]
async fn logout_ends_the_session(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool.clone());
    let token = seed::sign_in(&app, "admin@taskel.test").await;

    let out = send(
        app.clone(),
        bare("POST", "/api/v1/auth/logout", Some(&token)),
    )
    .await;
    assert_eq!(out.status, StatusCode::NO_CONTENT);

    let after = send(app, bare("GET", "/api/v1/auth/me", Some(&token))).await;
    assert_eq!(after.status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_session_used_after_an_hour_is_refreshed_for_thirty_days(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool.clone());
    let token = seed::sign_in(&app, "admin@taskel.test").await;
    let now = Utc::now();
    seed::set_session_clock(
        &pool,
        &token,
        now - Duration::days(10),
        now - Duration::hours(2),
        now + Duration::days(5),
    )
    .await;

    let reply = send(app, bare("GET", "/api/v1/auth/me", Some(&token))).await;

    assert_eq!(reply.status, StatusCode::OK);
    let (last_seen, expires): (chrono::DateTime<Utc>, chrono::DateTime<Utc>) =
        sqlx::query_as("SELECT last_seen_at, expires_at FROM sessions WHERE id = $1")
            .bind(seed::session_id(&pool, &token).await)
            .fetch_one(&pool)
            .await
            .expect("the session exists");
    assert!(
        last_seen > now - Duration::minutes(1),
        "last seen {last_seen}"
    );
    let thirty_days = Duration::days(30);
    assert!(
        (expires - (Utc::now() + thirty_days)).num_seconds().abs() < 60,
        "expires {expires}"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_session_used_within_the_hour_is_not_touched(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool.clone());
    let token = seed::sign_in(&app, "admin@taskel.test").await;
    let now = Utc::now();
    let last_seen = now - Duration::minutes(5);
    let expires = now + Duration::days(29);
    seed::set_session_clock(&pool, &token, now - Duration::days(1), last_seen, expires).await;

    let reply = send(app, bare("GET", "/api/v1/auth/me", Some(&token))).await;

    assert_eq!(reply.status, StatusCode::OK);
    let (stored_seen, stored_expires): (chrono::DateTime<Utc>, chrono::DateTime<Utc>) =
        sqlx::query_as("SELECT last_seen_at, expires_at FROM sessions WHERE token_hash = $1")
            .bind(taskel_server::auth::tokens::hash(&token))
            .fetch_one(&pool)
            .await
            .expect("the session exists");
    assert_eq!(stored_seen.timestamp_micros(), last_seen.timestamp_micros());
    assert_eq!(
        stored_expires.timestamp_micros(),
        expires.timestamp_micros()
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn sliding_never_passes_ninety_days_after_the_session_was_opened(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool.clone());
    let token = seed::sign_in(&app, "admin@taskel.test").await;
    let now = Utc::now();
    let created = now - Duration::days(89);
    seed::set_session_clock(
        &pool,
        &token,
        created,
        now - Duration::hours(2),
        now + Duration::days(1),
    )
    .await;

    let reply = send(app, bare("GET", "/api/v1/auth/me", Some(&token))).await;

    assert_eq!(reply.status, StatusCode::OK);
    let expires: chrono::DateTime<Utc> =
        sqlx::query_scalar("SELECT expires_at FROM sessions WHERE token_hash = $1")
            .bind(taskel_server::auth::tokens::hash(&token))
            .fetch_one(&pool)
            .await
            .expect("the session exists");
    // Thirty days from now would be past the cap, so the expiry is the cap itself.
    assert!(
        (expires - (created + Duration::days(90)))
            .num_seconds()
            .abs()
            < 2,
        "expires {expires}, cap {}",
        created + Duration::days(90)
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn an_expired_or_revoked_session_is_unauthorized(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool.clone());
    let expired = seed::sign_in(&app, "admin@taskel.test").await;
    let revoked = seed::sign_in(&app, "admin@taskel.test").await;
    let now = Utc::now();
    seed::set_session_clock(
        &pool,
        &expired,
        now - Duration::days(31),
        now - Duration::days(31),
        now - Duration::minutes(1),
    )
    .await;
    sqlx::query("UPDATE sessions SET revoked_at = now() WHERE token_hash = $1")
        .bind(taskel_server::auth::tokens::hash(&revoked))
        .execute(&pool)
        .await
        .expect("the session is revoked");

    let app_again = app.clone();
    let expired_reply = send(app, bare("GET", "/api/v1/auth/me", Some(&expired))).await;
    let revoked_reply = send(app_again, bare("GET", "/api/v1/auth/me", Some(&revoked))).await;

    assert_eq!(expired_reply.status, StatusCode::UNAUTHORIZED);
    assert_eq!(revoked_reply.status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "./migrations")]
async fn the_session_list_marks_the_current_one_and_pages(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool.clone());
    let _first = seed::sign_in(&app, "admin@taskel.test").await;
    let second = seed::sign_in(&app, "admin@taskel.test").await;

    let page = send(
        app.clone(),
        bare("GET", "/api/v1/auth/sessions?limit=1", Some(&second)),
    )
    .await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.text());
    assert_eq!(page.json()["total"], 2);
    assert_eq!(page.json()["items"].as_array().map(Vec::len), Some(1));

    let all = send(app, bare("GET", "/api/v1/auth/sessions", Some(&second))).await;
    let items = all.json()["items"].as_array().cloned().unwrap_or_default();
    assert_eq!(items.len(), 2);
    let current: Vec<_> = items
        .iter()
        .filter(|item| item["current"] == true)
        .collect();
    assert_eq!(current.len(), 1);
    assert_eq!(
        current[0]["id"],
        seed::session_id(&pool, &second).await.to_string()
    );
    assert_eq!(current[0]["via"], "web");
}

#[sqlx::test(migrations = "./migrations")]
async fn a_list_refuses_a_bad_page_and_caps_the_size(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool.clone());
    let token = seed::sign_in(&app, "admin@taskel.test").await;

    for uri in [
        "/api/v1/auth/sessions?limit=0",
        "/api/v1/auth/sessions?limit=-3",
        "/api/v1/auth/sessions?offset=-1",
        "/api/v1/auth/sessions?limit=many",
    ] {
        let refused = send(app.clone(), bare("GET", uri, Some(&token))).await;
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY, "{uri}");
        assert_eq!(refused.json()["error"]["code"], "validation", "{uri}");
    }
    // A limit above 200 is allowed and reduced, so the request still succeeds.
    let capped = send(
        app,
        bare("GET", "/api/v1/auth/sessions?limit=5000", Some(&token)),
    )
    .await;
    assert_eq!(capped.status, StatusCode::OK);
}

#[sqlx::test(migrations = "./migrations")]
async fn revoking_another_session_signs_it_out(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool.clone());
    let laptop = seed::sign_in(&app, "admin@taskel.test").await;
    let phone = seed::sign_in(&app, "admin@taskel.test").await;
    let listed = send(
        app.clone(),
        bare("GET", "/api/v1/auth/sessions", Some(&phone)),
    )
    .await;
    let laptop_id = seed::session_id(&pool, &laptop).await.to_string();

    let revoke = send(
        app.clone(),
        bare(
            "DELETE",
            &format!("/api/v1/auth/sessions/{laptop_id}"),
            Some(&phone),
        ),
    )
    .await;

    assert_eq!(revoke.status, StatusCode::NO_CONTENT, "{}", revoke.text());
    assert_eq!(listed.json()["total"], 2);
    let signed_out = send(app.clone(), bare("GET", "/api/v1/auth/me", Some(&laptop))).await;
    assert_eq!(signed_out.status, StatusCode::UNAUTHORIZED);
    let still_in = send(app, bare("GET", "/api/v1/auth/me", Some(&phone))).await;
    assert_eq!(still_in.status, StatusCode::OK);
}

#[sqlx::test(migrations = "./migrations")]
async fn another_persons_session_and_a_bad_id_are_not_found(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    seed::staff(&pool, "member@taskel.test", UserRole::Member).await;
    let app = app(pool.clone());
    let admin = seed::sign_in(&app, "admin@taskel.test").await;
    let member = seed::sign_in(&app, "member@taskel.test").await;
    let member_session = seed::session_id(&pool, &member).await;

    let theirs = send(
        app.clone(),
        bare(
            "DELETE",
            &format!("/api/v1/auth/sessions/{member_session}"),
            Some(&admin),
        ),
    )
    .await;
    let malformed = send(
        app.clone(),
        bare("DELETE", "/api/v1/auth/sessions/not-an-id", Some(&admin)),
    )
    .await;

    assert_eq!(theirs.status, StatusCode::NOT_FOUND);
    assert_eq!(theirs.json()["error"]["code"], "not_found");
    assert_eq!(malformed.status, StatusCode::NOT_FOUND);
    let member_still_in = send(app, bare("GET", "/api/v1/auth/me", Some(&member))).await;
    assert_eq!(member_still_in.status, StatusCode::OK);
}

#[sqlx::test(migrations = "./migrations")]
async fn changing_the_password_revokes_the_other_sessions(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool.clone());
    let here = seed::sign_in(&app, "admin@taskel.test").await;
    let elsewhere = seed::sign_in(&app, "admin@taskel.test").await;

    let change = send(
        app.clone(),
        json(
            "POST",
            "/api/v1/auth/password",
            Some(&here),
            &json!({ "current_password": PASSWORD, "new_password": "a much better phrase" }),
        ),
    )
    .await;

    assert_eq!(change.status, StatusCode::NO_CONTENT, "{}", change.text());
    let kept = send(app.clone(), bare("GET", "/api/v1/auth/me", Some(&here))).await;
    assert_eq!(kept.status, StatusCode::OK);
    let revoked = send(
        app.clone(),
        bare("GET", "/api/v1/auth/me", Some(&elsewhere)),
    )
    .await;
    assert_eq!(revoked.status, StatusCode::UNAUTHORIZED);

    let old = send(
        app.clone(),
        json(
            "POST",
            "/api/v1/auth/login",
            None,
            &json!({ "email": "admin@taskel.test", "password": PASSWORD, "client": "web" }),
        ),
    )
    .await;
    assert_eq!(old.status, StatusCode::UNAUTHORIZED);
    let new = send(
        app,
        json(
            "POST",
            "/api/v1/auth/login",
            None,
            &json!({ "email": "admin@taskel.test", "password": "a much better phrase", "client": "web" }),
        ),
    )
    .await;
    assert_eq!(new.status, StatusCode::OK);

    let logged: i64 =
        sqlx::query_scalar("SELECT count(*) FROM activity WHERE action = 'auth.password_changed'")
            .fetch_one(&pool)
            .await
            .expect("count");
    assert_eq!(logged, 1);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_wrong_current_password_and_a_weak_new_one_are_reported_together(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool.clone());
    let token = seed::sign_in(&app, "admin@taskel.test").await;

    let reply = send(
        app.clone(),
        json(
            "POST",
            "/api/v1/auth/password",
            Some(&token),
            &json!({ "current_password": "wrong wrong wrong", "new_password": "short" }),
        ),
    )
    .await;

    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(reply.json()["error"]["fields"]["current_password"].is_string());
    assert!(reply.json()["error"]["fields"]["new_password"].is_string());
    let still_in = send(app, bare("GET", "/api/v1/auth/me", Some(&token))).await;
    assert_eq!(
        still_in.status,
        StatusCode::OK,
        "a refused change keeps the sessions"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_password_must_differ_from_the_address(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool.clone());
    let token = seed::sign_in(&app, "admin@taskel.test").await;

    let reply = send(
        app,
        json(
            "POST",
            "/api/v1/auth/password",
            Some(&token),
            &json!({ "current_password": PASSWORD, "new_password": "ADMIN@taskel.test" }),
        ),
    )
    .await;

    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(reply.json()["error"]["fields"]["new_password"].is_string());
}

#[sqlx::test(migrations = "./migrations")]
async fn the_profile_changes_only_the_fields_sent_and_checks_them(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool.clone());
    let token = seed::sign_in(&app, "admin@taskel.test").await;

    let changed = send(
        app.clone(),
        json(
            "PATCH",
            "/api/v1/auth/me",
            Some(&token),
            &json!({ "name": "  Ana Mora  ", "locale": "en" }),
        ),
    )
    .await;
    assert_eq!(changed.status, StatusCode::OK, "{}", changed.text());
    assert_eq!(changed.json()["name"], "Ana Mora");
    assert_eq!(changed.json()["locale"], "en");
    assert_eq!(changed.json()["timezone"], "America/Costa_Rica");

    let bad_zone = send(
        app.clone(),
        json(
            "PATCH",
            "/api/v1/auth/me",
            Some(&token),
            &json!({ "timezone": "Mars/Olympus" }),
        ),
    )
    .await;
    assert_eq!(bad_zone.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(bad_zone.json()["error"]["fields"]["timezone"].is_string());

    let extra = send(
        app.clone(),
        json(
            "PATCH",
            "/api/v1/auth/me",
            Some(&token),
            &json!({ "role": "admin" }),
        ),
    )
    .await;
    assert_eq!(extra.status, StatusCode::UNPROCESSABLE_ENTITY);

    let fields: serde_json::Value =
        sqlx::query_scalar("SELECT data->'fields' FROM activity WHERE action = 'user.updated'")
            .fetch_one(&pool)
            .await
            .expect("one update row");
    assert_eq!(fields, json!(["name", "locale"]));
}
