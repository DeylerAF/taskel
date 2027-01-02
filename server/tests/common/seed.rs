//! Fixtures of the integration tests, made through the domain services (`users::bootstrap`, `clients::insert`,
//! `auth::set_password`, `users::create`). Timestamps are moved with plain SQL where a rule depends on time, so no test
//! sleeps.

use axum::{Router, http::StatusCode};
use chrono::{DateTime, Utc};
use serde_json::json;
use sqlx::PgPool;
use taskel_server::{
    Actor,
    auth::tokens,
    domain::{
        auth, clients,
        common::{Locale, SessionVia, UserKind, UserRole},
        sessions,
        users::{self, CreateUser, CreatedUser, DEFAULT_TIMEZONE, NewUser},
    },
};
use uuid::Uuid;

use super::{Reply, json, send};

/// The password of every fixture account.
pub const PASSWORD: &str = "correct horse battery";

/// The base URL of the web app that the invitation links are built from in the tests.
pub const WEB_URL: &str = "http://localhost:3000";

/// A staff account (`admin` or `member`) with the fixture password.
pub async fn staff(pool: &PgPool, email: &str, role: UserRole) -> Uuid {
    let now = Utc::now();
    let id = users::bootstrap(
        pool,
        NewUser {
            email: email.to_owned(),
            name: "Staff Fixture".to_owned(),
            kind: UserKind::Staff,
            role,
            client_id: None,
            locale: Locale::Es,
            timezone: DEFAULT_TIMEZONE.to_owned(),
        },
        now,
    )
    .await
    .expect("the staff account is created");
    auth::set_password(pool, id, PASSWORD, now)
        .await
        .expect("the password is set");
    id
}

/// A client organisation with the given name and slug. AI consent is off, as the API creates it.
pub async fn client(pool: &PgPool, name: &str, slug: &str) -> Uuid {
    let mut conn = pool.acquire().await.expect("a connection");
    clients::insert(&mut conn, name, slug, false, Utc::now())
        .await
        .expect("the client is created")
}

/// An account without a password, created through the domain with no actor. Matrix tests use these, because they sign
/// in through [`session_for`] and need no password hashing.
pub async fn bare_user(
    pool: &PgPool,
    email: &str,
    kind: UserKind,
    role: UserRole,
    client_id: Option<Uuid>,
) -> Uuid {
    users::bootstrap(
        pool,
        NewUser {
            email: email.to_owned(),
            name: "Bare Fixture".to_owned(),
            kind,
            role,
            client_id,
            locale: Locale::Es,
            timezone: DEFAULT_TIMEZONE.to_owned(),
        },
        Utc::now(),
    )
    .await
    .expect("the account is created")
}

/// A web session of `user_id`, opened directly through the domain. It is the token a sign-in would have given.
pub async fn session_for(pool: &PgPool, user_id: Uuid) -> String {
    let mut conn = pool.acquire().await.expect("a connection");
    sessions::open(&mut conn, user_id, SessionVia::Web, None, Utc::now())
        .await
        .expect("the session is opened")
}

/// A client user (`client_admin` or `client_user`) of `client_id` with the fixture password.
pub async fn client_user(pool: &PgPool, client_id: Uuid, email: &str, role: UserRole) -> Uuid {
    let now = Utc::now();
    let id = users::bootstrap(
        pool,
        NewUser {
            email: email.to_owned(),
            name: "Client Fixture".to_owned(),
            kind: UserKind::Client,
            role,
            client_id: Some(client_id),
            locale: Locale::En,
            timezone: DEFAULT_TIMEZONE.to_owned(),
        },
        now,
    )
    .await
    .expect("the client user is created");
    auth::set_password(pool, id, PASSWORD, now)
        .await
        .expect("the password is set");
    id
}

/// Signs `email` in with the fixture password, through the API, and returns the session token.
pub async fn sign_in(app: &Router, email: &str) -> String {
    let reply = send(
        app.clone(),
        json(
            "POST",
            "/api/v1/auth/login",
            None,
            &json!({ "email": email, "password": PASSWORD, "client": "web" }),
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    reply.json()["token"]
        .as_str()
        .expect("the answer has a token")
        .to_owned()
}

/// Sends a sign-in for `email` with `password` and returns the whole answer, whatever it is.
pub async fn attempt_sign_in(app: &Router, email: &str, password: &str) -> Reply {
    send(
        app.clone(),
        json(
            "POST",
            "/api/v1/auth/login",
            None,
            &json!({ "email": email, "password": password, "client": "web" }),
        ),
    )
    .await
}

/// The actor of `token`, resolved by the domain: the same check the request extractor runs.
pub async fn actor(pool: &PgPool, token: &str) -> Actor {
    auth::authenticate(pool, token, Utc::now())
        .await
        .expect("the token is valid")
}

/// Creates an account through `users::create` on behalf of `by`. Returns the new user's id and the token of its
/// invitation link.
pub async fn invite(
    pool: &PgPool,
    by: &Actor,
    email: &str,
    kind: UserKind,
    role: UserRole,
    client_id: Option<Uuid>,
) -> (Uuid, String) {
    let created: CreatedUser = users::create(
        pool,
        by,
        CreateUser {
            email: email.to_owned(),
            name: "Invited Fixture".to_owned(),
            kind,
            role,
            client_id,
            locale: None,
            timezone: None,
            profile_id: None,
            scope: None,
        },
        WEB_URL,
        Utc::now(),
    )
    .await
    .expect("the user is created and invited");
    (created.user.id, token_from_link(&created.invite_url))
}

/// The token of an invitation link: the text after `#token=`.
pub fn token_from_link(url: &str) -> String {
    url.split_once("#token=")
        .map(|(_, token)| token.to_owned())
        .expect("the link carries its token in the fragment")
}

/// The id of the session that `token` opened.
pub async fn session_id(pool: &PgPool, token: &str) -> Uuid {
    sqlx::query_scalar("SELECT id FROM sessions WHERE token_hash = $1")
        .bind(tokens::hash(token))
        .fetch_one(pool)
        .await
        .expect("the session exists")
}

/// Sets the times of a session, so that a rule can be tested without waiting.
pub async fn set_session_clock(
    pool: &PgPool,
    token: &str,
    created_at: DateTime<Utc>,
    last_seen_at: DateTime<Utc>,
    expires_at: DateTime<Utc>,
) {
    sqlx::query(
        "UPDATE sessions SET created_at = $2, last_seen_at = $3, expires_at = $4 WHERE token_hash = $1",
    )
    .bind(tokens::hash(token))
    .bind(created_at)
    .bind(last_seen_at)
    .bind(expires_at)
    .execute(pool)
    .await
    .expect("the session is updated");
}

/// Sets, or clears, the expiry of a personal token.
pub async fn set_token_expiry(pool: &PgPool, token: &str, expires_at: Option<DateTime<Utc>>) {
    sqlx::query("UPDATE api_tokens SET expires_at = $2 WHERE token_hash = $1")
        .bind(tokens::hash(token))
        .bind(expires_at)
        .execute(pool)
        .await
        .expect("the token is updated");
}

/// The `last_used_at` of a personal token.
pub async fn token_last_used(pool: &PgPool, token: &str) -> Option<DateTime<Utc>> {
    sqlx::query_scalar("SELECT last_used_at FROM api_tokens WHERE token_hash = $1")
        .bind(tokens::hash(token))
        .fetch_one(pool)
        .await
        .expect("the token exists")
}

/// Sets whether an account is active, without the service rules around it.
pub async fn set_user_active(pool: &PgPool, user_id: Uuid, active: bool) {
    sqlx::query("UPDATE users SET is_active = $2 WHERE id = $1")
        .bind(user_id)
        .bind(active)
        .execute(pool)
        .await
        .expect("the account is updated");
}

/// Sets whether a client is active.
pub async fn set_client_active(pool: &PgPool, client_id: Uuid, active: bool) {
    sqlx::query("UPDATE clients SET is_active = $2 WHERE id = $1")
        .bind(client_id)
        .bind(active)
        .execute(pool)
        .await
        .expect("the client is updated");
}
