//! The invitation lifecycle: lookup, acceptance and the rules that end a link (used, expired, superseded, inactive
//! account), a reset for a user who already has a password, and the way the link is shaped.

use axum::http::StatusCode;
use chrono::{Duration, Utc};
use serde_json::json;
use sqlx::PgPool;
use taskel_server::domain::{
    common::{InvitePurpose, UserKind, UserRole},
    invites,
    users::{self, CreateUser},
};

use crate::common::{
    app, bare, json,
    seed::{self, PASSWORD, WEB_URL},
    send,
};

const FRESH_PASSWORD: &str = "a fresh password for me";

/// Asks for the invitation of `token` through the API.
async fn lookup(app: &axum::Router, token: &str) -> crate::common::Reply {
    send(
        app.clone(),
        json(
            "POST",
            "/api/v1/auth/invites/lookup",
            None,
            &json!({ "token": token }),
        ),
    )
    .await
}

/// Accepts the invitation of `token` with `password`.
async fn accept(app: &axum::Router, token: &str, password: &str) -> crate::common::Reply {
    send(
        app.clone(),
        json(
            "POST",
            "/api/v1/auth/invites/accept",
            None,
            &json!({ "token": token, "password": password }),
        ),
    )
    .await
}

/// An admin and an invitation for a new member. Returns the app, the invitation token and the new user's id.
async fn admin_and_invitation(pool: &PgPool) -> (axum::Router, String, uuid::Uuid) {
    seed::staff(pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool.clone());
    let session = seed::sign_in(&app, "admin@taskel.test").await;
    let by = seed::actor(pool, &session).await;
    let (id, token) = seed::invite(
        pool,
        &by,
        "new@taskel.test",
        UserKind::Staff,
        UserRole::Member,
        None,
    )
    .await;
    (app, token, id)
}

#[sqlx::test(migrations = "./migrations")]
async fn lookup_describes_the_invitation_of_a_staff_member(pool: PgPool) {
    let (app, token, _) = admin_and_invitation(&pool).await;

    let reply = lookup(&app, &token).await;

    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    assert_eq!(
        reply.json(),
        json!({
            "email": "new@taskel.test",
            "name": "Invited Fixture",
            "purpose": "invite",
            "client_name": null
        })
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn lookup_names_the_client_of_a_client_user(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool.clone());
    let session = seed::sign_in(&app, "admin@taskel.test").await;
    let by = seed::actor(&pool, &session).await;
    let acme = seed::client(&pool, "Acme", "acme").await;
    let (_, token) = seed::invite(
        &pool,
        &by,
        "user@acme.test",
        UserKind::Client,
        UserRole::ClientUser,
        Some(acme),
    )
    .await;

    let reply = lookup(&app, &token).await;

    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.json()["client_name"], "Acme");
}

#[sqlx::test(migrations = "./migrations")]
async fn accepting_sets_the_password_signs_in_and_uses_the_link_up(pool: PgPool) {
    let (app, token, _) = admin_and_invitation(&pool).await;

    let accepted = accept(&app, &token, FRESH_PASSWORD).await;

    assert_eq!(accepted.status, StatusCode::OK, "{}", accepted.text());
    assert!(
        accepted.json()["token"]
            .as_str()
            .is_some_and(|t| t.starts_with("qds_"))
    );
    assert_eq!(accepted.json()["user"]["email"], "new@taskel.test");
    assert_eq!(accepted.json()["user"]["has_password"], true);
    let signed_in = send(
        app.clone(),
        json(
            "POST",
            "/api/v1/auth/login",
            None,
            &json!({ "email": "new@taskel.test", "password": FRESH_PASSWORD, "client": "web" }),
        ),
    )
    .await;
    assert_eq!(signed_in.status, StatusCode::OK, "{}", signed_in.text());

    let again = lookup(&app, &token).await;
    assert_eq!(again.status, StatusCode::NOT_FOUND);
    let reused = accept(&app, &token, "another password here").await;
    assert_eq!(reused.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = "./migrations")]
async fn an_expired_link_is_not_found(pool: PgPool) {
    let (app, token, id) = admin_and_invitation(&pool).await;
    sqlx::query("UPDATE invites SET expires_at = now() - interval '1 minute' WHERE user_id = $1")
        .bind(id)
        .execute(&pool)
        .await
        .expect("the link is expired");

    let looked_up = lookup(&app, &token).await;
    let accepted = accept(&app, &token, FRESH_PASSWORD).await;

    assert_eq!(looked_up.status, StatusCode::NOT_FOUND);
    assert_eq!(accepted.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_superseded_link_is_not_found_and_the_newest_one_works(pool: PgPool) {
    let (app, first, id) = admin_and_invitation(&pool).await;
    let mut conn = pool.acquire().await.expect("a connection");
    let second_issue = invites::issue(&mut conn, id, None, WEB_URL, Utc::now())
        .await
        .expect("a new link is issued");
    drop(conn);
    let second = seed::token_from_link(&second_issue.url);

    let old = lookup(&app, &first).await;
    let new = lookup(&app, &second).await;

    assert_eq!(old.status, StatusCode::NOT_FOUND);
    assert_eq!(new.status, StatusCode::OK);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_weak_password_is_refused_and_the_link_stays_usable(pool: PgPool) {
    let (app, token, _) = admin_and_invitation(&pool).await;

    let weak = accept(&app, &token, "short").await;
    let same_as_address = accept(&app, &token, "NEW@taskel.test").await;
    let fixed = accept(&app, &token, FRESH_PASSWORD).await;

    assert_eq!(weak.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(weak.json()["error"]["fields"]["password"].is_string());
    assert_eq!(same_as_address.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fixed.status, StatusCode::OK, "{}", fixed.text());
}

#[sqlx::test(migrations = "./migrations")]
async fn a_malformed_or_foreign_token_is_not_found(pool: PgPool) {
    let (app, _, _) = admin_and_invitation(&pool).await;
    let session = seed::sign_in(&app, "admin@taskel.test").await;

    for token in ["nope", "qdi_short", session.as_str()] {
        let looked_up = lookup(&app, token).await;
        let accepted = accept(&app, token, FRESH_PASSWORD).await;
        assert_eq!(looked_up.status, StatusCode::NOT_FOUND, "{token}");
        assert_eq!(accepted.status, StatusCode::NOT_FOUND, "{token}");
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn the_link_of_an_inactive_account_is_not_found(pool: PgPool) {
    let (app, token, id) = admin_and_invitation(&pool).await;
    seed::set_user_active(&pool, id, false).await;

    let looked_up = lookup(&app, &token).await;

    assert_eq!(looked_up.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_reset_link_for_a_user_with_a_password_lasts_a_day_and_ends_their_sessions(pool: PgPool) {
    let member = seed::staff(&pool, "member@taskel.test", UserRole::Member).await;
    let app = app(pool.clone());
    let member_session = seed::sign_in(&app, "member@taskel.test").await;
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let admin_session = seed::sign_in(&app, "admin@taskel.test").await;
    let admin = seed::actor(&pool, &admin_session).await;

    let mut conn = pool.acquire().await.expect("a connection");
    let issued = invites::issue(&mut conn, member, Some(admin.user_id), WEB_URL, Utc::now())
        .await
        .expect("a reset link is issued");
    drop(conn);
    let token = seed::token_from_link(&issued.url);

    assert_eq!(issued.purpose, InvitePurpose::Reset);
    assert!(
        (issued.expires_at - (Utc::now() + Duration::hours(24)))
            .num_seconds()
            .abs()
            < 60
    );
    let looked_up = lookup(&app, &token).await;
    assert_eq!(looked_up.json()["purpose"], "reset");

    let accepted = accept(&app, &token, FRESH_PASSWORD).await;
    assert_eq!(accepted.status, StatusCode::OK, "{}", accepted.text());
    let old_session = send(
        app.clone(),
        bare("GET", "/api/v1/auth/me", Some(&member_session)),
    )
    .await;
    assert_eq!(
        old_session.status,
        StatusCode::UNAUTHORIZED,
        "the reset ends the old sessions"
    );
    let old_password = send(
        app,
        json(
            "POST",
            "/api/v1/auth/login",
            None,
            &json!({ "email": "member@taskel.test", "password": PASSWORD, "client": "web" }),
        ),
    )
    .await;
    assert_eq!(old_password.status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "./migrations")]
async fn accepting_from_the_desktop_opens_a_desktop_session(pool: PgPool) {
    let (app, token, _) = admin_and_invitation(&pool).await;

    let accepted = send(
        app.clone(),
        json(
            "POST",
            "/api/v1/auth/invites/accept",
            None,
            &json!({ "token": token, "password": FRESH_PASSWORD, "client": "desktop" }),
        ),
    )
    .await;

    assert_eq!(accepted.status, StatusCode::OK, "{}", accepted.text());
    let via: String = sqlx::query_scalar("SELECT via FROM sessions WHERE token_hash = $1")
        .bind(taskel_server::auth::tokens::hash(
            accepted.json()["token"].as_str().expect("a token"),
        ))
        .fetch_one(&pool)
        .await
        .expect("the session exists");
    assert_eq!(via, "desktop");
}

#[sqlx::test(migrations = "./migrations")]
async fn the_invitation_link_puts_the_token_in_the_fragment_of_the_web_app(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let session = seed::sign_in(&app(pool.clone()), "admin@taskel.test").await;
    let by = seed::actor(&pool, &session).await;

    let created = users::create(
        &pool,
        &by,
        CreateUser {
            email: "new@taskel.test".to_owned(),
            name: "New Person".to_owned(),
            kind: UserKind::Staff,
            role: UserRole::Member,
            client_id: None,
            locale: None,
            timezone: None,
            profile_id: None,
            scope: None,
        },
        WEB_URL,
        Utc::now(),
    )
    .await
    .expect("the user is created");

    let prefix = format!("{WEB_URL}/invite/#token=qdi_");
    assert!(
        created.invite_url.starts_with(&prefix),
        "{}",
        created.invite_url
    );
    assert!(
        !created.invite_url.contains('?'),
        "no query string carries the token"
    );
    assert!(!created.user.has_password);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_first_invitation_expires_in_seven_days(pool: PgPool) {
    let (_, token, id) = admin_and_invitation(&pool).await;
    let expires: chrono::DateTime<Utc> =
        sqlx::query_scalar("SELECT expires_at FROM invites WHERE user_id = $1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .expect("the invitation exists");
    assert!(
        (expires - (Utc::now() + Duration::days(7)))
            .num_seconds()
            .abs()
            < 60
    );
    assert!(token.starts_with("qdi_"));
}

/// A reset ends the personal tokens of the account as well as its sessions: the link answers a forgotten or compromised
/// password, so a token issued under the old one stops working with the reset.
#[sqlx::test(migrations = "./migrations")]
async fn a_reset_ends_the_personal_tokens_of_the_account_too(pool: PgPool) {
    let member = seed::staff(&pool, "member@taskel.test", UserRole::Member).await;
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool.clone());
    let member_session = seed::sign_in(&app, "member@taskel.test").await;
    let created = send(
        app.clone(),
        json(
            "POST",
            "/api/v1/auth/tokens",
            Some(&member_session),
            &json!({ "name": "script" }),
        ),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.text());
    let personal = created.json()["token"]
        .as_str()
        .expect("a token")
        .to_owned();

    let admin_session = seed::sign_in(&app, "admin@taskel.test").await;
    let issued = send(
        app.clone(),
        bare(
            "POST",
            &format!("/api/v1/users/{member}/invite"),
            Some(&admin_session),
        ),
    )
    .await;
    assert_eq!(issued.status, StatusCode::OK, "{}", issued.text());
    let reset = seed::token_from_link(issued.json()["invite_url"].as_str().expect("a link"));
    assert_eq!(
        accept(&app, &reset, FRESH_PASSWORD).await.status,
        StatusCode::OK
    );

    let gone = send(app.clone(), bare("GET", "/api/v1/auth/me", Some(&personal))).await;
    assert_eq!(
        gone.status,
        StatusCode::UNAUTHORIZED,
        "the personal token ended with the reset"
    );
}
