//! `POST /api/v1/auth/login`: the answers of a sign-in, every failure mode with one answer, the limiter, and the rows of the
//! activity log that record them.

use axum::http::{StatusCode, header};
use chrono::Utc;
use serde_json::json;
use sqlx::PgPool;
use taskel_server::domain::common::{UserKind, UserRole};

use crate::common::{
    app, json,
    seed::{self, PASSWORD},
    send,
};

/// The body of a sign-in request.
fn login_body(email: &str, password: &str, client: &str) -> serde_json::Value {
    json!({ "email": email, "password": password, "client": client })
}

async fn attempt(app: &axum::Router, email: &str, password: &str) -> crate::common::Reply {
    send(
        app.clone(),
        json(
            "POST",
            "/api/v1/auth/login",
            None,
            &login_body(email, password, "web"),
        ),
    )
    .await
}

/// Asks to change the password of the account of `session`, from `current` to a fixed new one.
async fn change_password(app: &axum::Router, session: &str, current: &str) -> crate::common::Reply {
    send(
        app.clone(),
        json(
            "POST",
            "/api/v1/auth/password",
            Some(session),
            &json!({ "current_password": current, "new_password": "a much better phrase" }),
        ),
    )
    .await
}

#[sqlx::test(migrations = "./migrations")]
async fn a_correct_sign_in_returns_a_session_and_the_account(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;

    let reply = send(
        app(pool.clone()),
        json(
            "POST",
            "/api/v1/auth/login",
            None,
            &login_body("admin@taskel.test", PASSWORD, "desktop"),
        ),
    )
    .await;

    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let body = reply.json();
    assert!(
        body["token"]
            .as_str()
            .is_some_and(|token| token.starts_with("qds_")),
        "{body}"
    );
    assert_eq!(body["user"]["email"], "admin@taskel.test");
    assert_eq!(body["user"]["kind"], "staff");
    assert_eq!(body["user"]["role"], "admin");
    assert_eq!(body["user"]["has_password"], true);
    assert!(body["user"]["client_id"].is_null());
    assert!(body["user"]["last_login_at"].is_string(), "{body}");
    assert!(
        !body.to_string().contains("password_hash"),
        "the hash is never sent"
    );

    // The session is recorded with the app it came from, and so is the sign-in.
    let via: String =
        sqlx::query_scalar("SELECT via FROM sessions WHERE user_id = (SELECT id FROM users WHERE email = 'admin@taskel.test')")
            .fetch_one(&pool)
            .await
            .expect("one session");
    assert_eq!(via, "desktop");
    let logged: String = sqlx::query_scalar("SELECT via FROM activity WHERE action = 'auth.login'")
        .fetch_one(&pool)
        .await
        .expect("one sign-in row");
    assert_eq!(logged, "desktop");
}

#[sqlx::test(migrations = "./migrations")]
async fn the_address_is_matched_whatever_its_case(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;

    let reply = attempt(&app(pool), "  ADMIN@Taskel.TEST ", PASSWORD).await;

    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
}

#[sqlx::test(migrations = "./migrations")]
async fn an_unknown_address_and_a_wrong_password_get_the_same_answer(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool);

    let unknown = attempt(&app, "nobody@taskel.test", PASSWORD).await;
    let wrong = attempt(&app, "admin@taskel.test", "not the password at all").await;

    assert_eq!(unknown.status, StatusCode::UNAUTHORIZED);
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
    assert_eq!(unknown.json(), wrong.json());
    assert_eq!(unknown.json()["error"]["code"], "unauthorized");
}

#[sqlx::test(migrations = "./migrations")]
async fn a_user_who_has_not_set_a_password_cannot_sign_in(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let token = seed::sign_in(&app(pool.clone()), "admin@taskel.test").await;
    let by = seed::actor(&pool, &token).await;
    seed::invite(
        &pool,
        &by,
        "new@taskel.test",
        UserKind::Staff,
        UserRole::Member,
        None,
    )
    .await;

    let reply = attempt(&app(pool), "new@taskel.test", PASSWORD).await;

    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "./migrations")]
async fn an_inactive_user_cannot_sign_in(pool: PgPool) {
    let member = seed::staff(&pool, "member@taskel.test", UserRole::Member).await;
    seed::set_user_active(&pool, member, false).await;

    let reply = attempt(&app(pool), "member@taskel.test", PASSWORD).await;

    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_client_user_of_an_inactive_client_cannot_sign_in(pool: PgPool) {
    let acme = seed::client(&pool, "Acme", "acme").await;
    seed::client_user(&pool, acme, "admin@acme.test", UserRole::ClientAdmin).await;
    seed::set_client_active(&pool, acme, false).await;

    let reply = attempt(&app(pool), "admin@acme.test", PASSWORD).await;

    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_malformed_sign_in_is_a_validation_error_naming_the_field(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool);

    let bad_address = send(
        app.clone(),
        json(
            "POST",
            "/api/v1/auth/login",
            None,
            &login_body("not-an-address", PASSWORD, "web"),
        ),
    )
    .await;
    assert_eq!(bad_address.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(bad_address.json()["error"]["code"], "validation");
    assert!(bad_address.json()["error"]["fields"]["email"].is_string());

    let empty_password = attempt(&app, "admin@taskel.test", "").await;
    assert_eq!(empty_password.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(empty_password.json()["error"]["fields"]["password"].is_string());

    let unknown_app = send(
        app.clone(),
        json(
            "POST",
            "/api/v1/auth/login",
            None,
            &login_body("admin@taskel.test", PASSWORD, "phone"),
        ),
    )
    .await;
    assert_eq!(unknown_app.status, StatusCode::UNPROCESSABLE_ENTITY);

    let extra_field = send(
        app.clone(),
        json(
            "POST",
            "/api/v1/auth/login",
            None,
            &json!({ "email": "admin@taskel.test", "password": PASSWORD, "client": "web", "role": "admin" }),
        ),
    )
    .await;
    assert_eq!(extra_field.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(extra_field.json()["error"]["code"], "validation");

    let not_json = send(
        app,
        axum::http::Request::builder()
            .method("POST")
            .uri("/api/v1/auth/login")
            .header(header::CONTENT_TYPE, "application/json")
            .body(axum::body::Body::from("{ this is not json"))
            .expect("the request is valid"),
    )
    .await;
    assert_eq!(not_json.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(not_json.json()["error"]["code"], "validation");
}

#[sqlx::test(migrations = "./migrations")]
async fn five_failures_lock_the_address_for_fifteen_minutes(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    seed::staff(&pool, "member@taskel.test", UserRole::Member).await;
    let app = app(pool);

    // The server counts the window from its first counted attempt. The attempts of this test take real time (each sign-in
    // hashes a password), so the test reads its own clock around them: the refused attempt came after the first counted one and
    // before the end of the test, so Retry-After is 900 seconds less the time between the two, whatever the machine's speed.
    let started = Utc::now();
    for _ in 0..5 {
        let wrong = attempt(&app, "admin@taskel.test", "wrong password here").await;
        assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
    }

    // The right password is refused too while the lock lasts.
    let locked = attempt(&app, "admin@taskel.test", PASSWORD).await;
    let finished = Utc::now();
    assert_eq!(
        locked.status,
        StatusCode::TOO_MANY_REQUESTS,
        "{}",
        locked.text()
    );
    assert_eq!(locked.json()["error"]["code"], "rate_limited");
    let retry: u64 = locked
        .header(header::RETRY_AFTER)
        .expect("Retry-After is sent")
        .parse()
        .expect("Retry-After is a number of seconds");
    let measured = u64::try_from((finished - started).num_seconds().max(0)).unwrap_or(0) + 1;
    assert!(retry <= 900, "retry after {retry} seconds");
    assert!(
        retry + measured >= 900,
        "retry after {retry} seconds, but the test ran for {measured} seconds at most"
    );

    // Another address is not affected.
    let other = attempt(&app, "member@taskel.test", PASSWORD).await;
    assert_eq!(other.status, StatusCode::OK);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_successful_sign_in_clears_the_failures_of_its_address(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool);

    for _ in 0..4 {
        attempt(&app, "admin@taskel.test", "wrong password here").await;
    }
    assert_eq!(
        attempt(&app, "admin@taskel.test", PASSWORD).await.status,
        StatusCode::OK
    );

    // The count started again from zero: four more failures are still answered as wrong passwords.
    for _ in 0..4 {
        let wrong = attempt(&app, "admin@taskel.test", "wrong password here").await;
        assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn failures_are_logged_with_the_address_and_no_actor(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;

    attempt(
        &app(pool.clone()),
        "admin@taskel.test",
        "wrong password here",
    )
    .await;

    let row: (bool, String, String) = sqlx::query_as(
        "SELECT actor_id IS NULL, data->>'email', via FROM activity WHERE action = 'auth.login_failed'",
    )
    .fetch_one(&pool)
    .await
    .expect("one failure row");
    assert_eq!(
        row,
        (true, "admin@taskel.test".to_owned(), "web".to_owned())
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_sign_in_of_a_client_user_says_which_client_it_is_for(pool: PgPool) {
    let acme = seed::client(&pool, "Acme", "acme").await;
    seed::client_user(&pool, acme, "user@acme.test", UserRole::ClientUser).await;

    let reply = attempt(&app(pool), "user@acme.test", PASSWORD).await;

    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    assert_eq!(reply.json()["user"]["kind"], "client");
    assert_eq!(reply.json()["user"]["client_name"], "Acme");
}

/// Attempts that overlap for one address: each one is counted when it starts, so exactly five reach the password check
/// and the other fifteen are refused, however the requests interleave. A check made before the count would let them all
/// through.
#[sqlx::test(migrations = "./migrations")]
async fn overlapping_attempts_for_one_address_get_five_checks_between_them(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool);

    let attempts: Vec<_> = (0..20)
        .map(|_| {
            let app = app.clone();
            tokio::spawn(async move {
                attempt(&app, "admin@taskel.test", "wrong password here")
                    .await
                    .status
            })
        })
        .collect();
    let mut statuses = Vec::new();
    for handle in attempts {
        statuses.push(handle.await.expect("the attempt ran"));
    }

    let checked = statuses
        .iter()
        .filter(|status| **status == StatusCode::UNAUTHORIZED)
        .count();
    let refused = statuses
        .iter()
        .filter(|status| **status == StatusCode::TOO_MANY_REQUESTS)
        .count();
    assert_eq!((checked, refused), (5, 15), "{statuses:?}");
}

/// Every spelling of an address that the database treats as the same one shares one count. A spelling with a non-ASCII
/// letter is not an address: it is refused as invalid before it is counted or checked, so it cannot open a counter of
/// its own.
#[sqlx::test(migrations = "./migrations")]
async fn every_spelling_of_one_address_shares_one_count_and_a_non_ascii_one_is_no_address(
    pool: PgPool,
) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool);

    for spelling in [
        "admin@taskel.test",
        "ADMIN@taskel.test",
        " Admin@Taskel.Test ",
        "admin@TASKEL.test",
        "aDmIn@taskel.TEST",
    ] {
        let wrong = attempt(&app, spelling, "wrong password here").await;
        assert_eq!(wrong.status, StatusCode::UNAUTHORIZED, "{spelling}");
    }
    let locked = attempt(&app, "Admin@taskel.test", PASSWORD).await;
    assert_eq!(
        locked.status,
        StatusCode::TOO_MANY_REQUESTS,
        "{}",
        locked.text()
    );

    // The capital I with a dot above is not an ASCII letter.
    let dotted = attempt(&app, "ADMİN@taskel.test", "wrong password here").await;
    assert_eq!(
        dotted.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        dotted.text()
    );
    assert!(dotted.json()["error"]["fields"]["email"].is_string());
}

/// A stolen session cannot guess the current password of its account without a limit: the guesses are counted for the
/// account, and the sign-in limit of the address is a separate key that is not touched.
#[sqlx::test(migrations = "./migrations")]
async fn guessing_the_current_password_through_a_session_is_limited_per_account(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool);
    let session = seed::sign_in(&app, "admin@taskel.test").await;

    for _ in 0..5 {
        let wrong = change_password(&app, &session, "not the password").await;
        assert_eq!(
            wrong.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            wrong.text()
        );
    }
    // The sixth guess is refused on its count, so even the right password is not checked.
    let locked = change_password(&app, &session, PASSWORD).await;
    assert_eq!(
        locked.status,
        StatusCode::TOO_MANY_REQUESTS,
        "{}",
        locked.text()
    );
    assert!(locked.header(header::RETRY_AFTER).is_some());

    // The password did not change, and the sign-in of the address still works.
    let signed_in = attempt(&app, "admin@taskel.test", PASSWORD).await;
    assert_eq!(signed_in.status, StatusCode::OK, "{}", signed_in.text());
}

/// A right current password clears the guesses of its account, as a right sign-in clears the failures of its address.
#[sqlx::test(migrations = "./migrations")]
async fn a_right_current_password_clears_the_guesses_of_the_account(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool);
    let session = seed::sign_in(&app, "admin@taskel.test").await;

    for _ in 0..4 {
        change_password(&app, &session, "not the password").await;
    }
    let changed = change_password(&app, &session, PASSWORD).await;
    assert_eq!(changed.status, StatusCode::NO_CONTENT, "{}", changed.text());

    // The count started again: five more wrong guesses are answered as wrong, and the sixth is refused.
    for _ in 0..5 {
        let wrong = change_password(&app, &session, "not the password").await;
        assert_eq!(
            wrong.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            wrong.text()
        );
    }
    let refused = change_password(&app, &session, "a much better phrase").await;
    assert_eq!(
        refused.status,
        StatusCode::TOO_MANY_REQUESTS,
        "{}",
        refused.text()
    );
}
