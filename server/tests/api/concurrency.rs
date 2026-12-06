//! Requests that run at the same time (milestone M2-0, carried over from the M1 security review). The last-admin rail and
//! the re-issue of an invitation take row locks, so two requests that race cannot both pass. The pairs run on tasks of
//! their own, so they overlap in the database. The race is a window between two statements, so each pair repeats a few
//! rounds. The tests that hold a lock by hand do not rely on timing: they watch the other request wait. The last three are
//! the time races of milestone M3-0 (a stop against a delete, a time write against an archiving).

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use serde_json::json;
use sqlx::PgPool;
use taskel_server::{
    auth::tokens,
    domain::{
        common::{UserKind, UserRole},
        users,
    },
};
use tokio::task::JoinHandle;
use uuid::Uuid;

use crate::common::{Reply, app, bare, json, seed, send, wait_for_a_waiting_statement, work};

/// Rounds of each pair. Without a lock a pair usually passes in most rounds, so one round in eight is enough to fail.
const ROUNDS: usize = 8;

/// Sends `request` on a task of its own, so that it overlaps with the other requests of the test.
fn spawn_send(app: &axum::Router, request: Request<Body>) -> JoinHandle<Reply> {
    let app = app.clone();
    tokio::spawn(async move { send(app, request).await })
}

/// Two admins deactivate each other at the same moment. Exactly one request passes and one admin stays active. Without
/// the lock both requests count the other admin as active, both pass, and nobody is left to sign in.
#[sqlx::test(migrations = "./migrations")]
async fn two_demotions_of_the_last_two_admins_let_only_one_through(pool: PgPool) {
    let first = seed::staff(&pool, "first@taskel.test", UserRole::Admin).await;
    let second = seed::staff(&pool, "second@taskel.test", UserRole::Admin).await;
    let app = app(pool.clone());

    for round in 0..ROUNDS {
        // Both admins are active at the start of every round, each with a session of its own.
        seed::set_user_active(&pool, first, true).await;
        seed::set_user_active(&pool, second, true).await;
        let first_session = seed::session_for(&pool, first).await;
        let second_session = seed::session_for(&pool, second).await;

        let by_first = spawn_send(
            &app,
            json(
                "PATCH",
                &format!("/api/v1/users/{second}"),
                Some(&first_session),
                &json!({ "is_active": false }),
            ),
        );
        let by_second = spawn_send(
            &app,
            json(
                "PATCH",
                &format!("/api/v1/users/{first}"),
                Some(&second_session),
                &json!({ "is_active": false }),
            ),
        );
        let statuses = [
            by_first.await.expect("the request ran").status,
            by_second.await.expect("the request ran").status,
        ];

        let passed = statuses
            .iter()
            .filter(|status| **status == StatusCode::OK)
            .count();
        assert_eq!(
            passed, 1,
            "round {round}: exactly one request may pass, got {statuses:?}"
        );
        let active: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM users WHERE kind = 'staff' AND role = 'admin' AND is_active",
        )
        .fetch_one(&pool)
        .await
        .expect("the count");
        assert_eq!(active, 1, "round {round}: one admin must remain active");
    }
}

/// Two invitations for one account at the same moment. Both are answered, and only the newer link works. Without the
/// lock both links are inserted and both work.
#[sqlx::test(migrations = "./migrations")]
async fn two_invitations_at_once_leave_only_the_newest_link_working(pool: PgPool) {
    let admin = seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let newcomer = seed::bare_user(
        &pool,
        "newcomer@taskel.test",
        UserKind::Staff,
        UserRole::Member,
        None,
    )
    .await;
    let session = seed::session_for(&pool, admin).await;
    let app = app(pool.clone());

    for round in 0..ROUNDS {
        let by_first = spawn_send(
            &app,
            bare(
                "POST",
                &format!("/api/v1/users/{newcomer}/invite"),
                Some(&session),
            ),
        );
        let by_second = spawn_send(
            &app,
            bare(
                "POST",
                &format!("/api/v1/users/{newcomer}/invite"),
                Some(&session),
            ),
        );
        let answers = [
            by_first.await.expect("the request ran"),
            by_second.await.expect("the request ran"),
        ];

        let links: Vec<String> = answers
            .iter()
            .map(|reply| {
                assert_eq!(
                    reply.status,
                    StatusCode::OK,
                    "round {round}: {}",
                    reply.text()
                );
                reply.json()["invite_url"]
                    .as_str()
                    .expect("the answer has a link")
                    .to_owned()
            })
            .collect();
        let mut working = 0;
        for link in &links {
            let lookup = send(
                app.clone(),
                json(
                    "POST",
                    "/api/v1/auth/invites/lookup",
                    None,
                    &json!({ "token": seed::token_from_link(link) }),
                ),
            )
            .await;
            if lookup.status == StatusCode::OK {
                working += 1;
            }
        }
        assert_eq!(working, 1, "round {round}: only the newest link may work");
    }
}

/// A re-invitation waits while another transaction holds the account row. Without the lock it finishes at once.
#[sqlx::test(migrations = "./migrations")]
async fn a_re_invitation_waits_for_the_account_row(pool: PgPool) {
    let admin = seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let newcomer = seed::bare_user(
        &pool,
        "newcomer@taskel.test",
        UserKind::Staff,
        UserRole::Member,
        None,
    )
    .await;
    let session = seed::session_for(&pool, admin).await;
    let app = app(pool.clone());

    // Another transaction holds the account, as an accept or an earlier re-invitation would.
    let mut holder = pool.begin().await.expect("a transaction");
    users::lock_row(&mut holder, newcomer)
        .await
        .expect("the account is locked");
    let request = spawn_send(
        &app,
        bare(
            "POST",
            &format!("/api/v1/users/{newcomer}/invite"),
            Some(&session),
        ),
    );

    wait_for_a_waiting_statement(&pool).await;
    assert!(
        !request.is_finished(),
        "the re-invitation must wait for the account row"
    );
    holder.rollback().await.expect("the lock is released");
    let reply = request.await.expect("the request ran");
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
}

/// An accept takes the account row before it claims the link, the order a re-invitation uses too. So while another
/// transaction holds the account, the link is still unclaimed: a second transaction can lock its row at once. Taking the
/// link first could deadlock with a re-invitation.
#[sqlx::test(migrations = "./migrations")]
async fn an_accept_takes_the_account_before_the_link(pool: PgPool) {
    let admin = seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let session = seed::session_for(&pool, admin).await;
    let by = seed::actor(&pool, &session).await;
    let (newcomer, link) = seed::invite(
        &pool,
        &by,
        "newcomer@taskel.test",
        UserKind::Staff,
        UserRole::Member,
        None,
    )
    .await;
    let app = app(pool.clone());

    let mut holder = pool.begin().await.expect("a transaction");
    users::lock_row(&mut holder, newcomer)
        .await
        .expect("the account is locked");
    let accept = spawn_send(
        &app,
        json(
            "POST",
            "/api/v1/auth/invites/accept",
            None,
            &json!({ "token": link, "password": "a fresh password for me" }),
        ),
    );

    wait_for_a_waiting_statement(&pool).await;
    let probe: Result<Uuid, sqlx::Error> =
        sqlx::query_scalar("SELECT id FROM invites WHERE token_hash = $1 FOR NO KEY UPDATE NOWAIT")
            .bind(tokens::hash(&link))
            .fetch_one(&pool)
            .await;
    assert!(
        probe.is_ok(),
        "the link must not be claimed while the account is locked: {probe:?}"
    );
    holder.rollback().await.expect("the lock is released");
    let reply = accept.await.expect("the request ran");
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
}

/// Creates of tasks in one project at the same moment take distinct consecutive numbers (milestone M2, key allocation).
/// Each create locks the project row before it takes the next number, so no two creates read the same counter. The
/// requests are sent together and each one must answer 201; the numbers then form the set 1 to 24 exactly.
#[sqlx::test(migrations = "./migrations")]
async fn concurrent_task_creates_in_one_project_get_distinct_consecutive_numbers(pool: PgPool) {
    let member = seed::bare_user(
        &pool,
        "member@taskel.test",
        UserKind::Staff,
        UserRole::Member,
        None,
    )
    .await;
    let session = seed::session_for(&pool, member).await;
    let app = app(pool.clone());
    let project = send(
        app.clone(),
        json(
            "POST",
            "/api/v1/projects",
            Some(&session),
            &json!({ "key": "WEB", "name": "Web" }),
        ),
    )
    .await;
    assert_eq!(project.status, StatusCode::CREATED, "{}", project.text());

    const CREATES: usize = 24;
    let requests: Vec<JoinHandle<Reply>> = (0..CREATES)
        .map(|index| {
            spawn_send(
                &app,
                json(
                    "POST",
                    "/api/v1/tasks",
                    Some(&session),
                    &json!({ "project": "WEB", "title": format!("Task {index}") }),
                ),
            )
        })
        .collect();
    let mut numbers = Vec::with_capacity(CREATES);
    for request in requests {
        let reply = request.await.expect("the request ran");
        assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
        numbers.push(reply.json()["number"].as_i64().expect("a number"));
    }
    numbers.sort_unstable();
    assert_eq!(numbers, (1..=CREATES as i64).collect::<Vec<i64>>());

    let next: i32 = sqlx::query_scalar("SELECT next_task_number FROM projects WHERE key = 'WEB'")
        .fetch_one(&pool)
        .await
        .expect("the counter");
    assert_eq!(next, CREATES as i32 + 1, "the counter moved once per task");
}

/// A stop that waits for a delete of its timer answers `conflict`, and the deleted timer is never ended (M3-0, carried over from
/// M2). The stop locks the running entry before it reads it, so a delete that commits first leaves no running timer to find.
/// Without the lock the stop ends the deleted entry and answers 200.
#[sqlx::test(migrations = "./migrations")]
async fn a_stop_that_waits_for_a_delete_finds_no_timer(pool: PgPool) {
    let member = seed::staff(&pool, "member@taskel.test", UserRole::Member).await;
    let session = seed::session_for(&pool, member).await;
    let app = app(pool.clone());
    work::project(&app, &session, "WEB", None).await;
    work::task(&app, &session, "WEB", "Build the board").await;
    let started = work::call(
        &app,
        "POST",
        "/api/v1/timer/start",
        Some(&session),
        Some(json!({ "task": "WEB-1" })),
    )
    .await;
    assert_eq!(started.status, StatusCode::CREATED, "{}", started.text());
    let entry: Uuid = started.json()["id"]
        .as_str()
        .expect("an id")
        .parse()
        .expect("a UUID");

    // A delete, as the domain runs it, holds the entry until the test commits it.
    let mut deleting = pool.begin().await.expect("a transaction");
    sqlx::query("SELECT id FROM time_entries WHERE id = $1 FOR NO KEY UPDATE")
        .bind(entry)
        .execute(&mut *deleting)
        .await
        .expect("the entry is locked");
    sqlx::query("UPDATE time_entries SET deleted_at = now() WHERE id = $1")
        .bind(entry)
        .execute(&mut *deleting)
        .await
        .expect("the entry is marked deleted");
    let stop = spawn_send(&app, bare("POST", "/api/v1/timer/stop", Some(&session)));

    wait_for_a_waiting_statement(&pool).await;
    assert!(!stop.is_finished(), "the stop must wait for the delete");
    deleting.commit().await.expect("the delete is committed");
    let reply = stop.await.expect("the request ran");
    assert_eq!(reply.status, StatusCode::CONFLICT, "{}", reply.text());
    let still_running: bool =
        sqlx::query_scalar("SELECT ended_at IS NULL FROM time_entries WHERE id = $1")
            .bind(entry)
            .fetch_one(&pool)
            .await
            .expect("the entry");
    assert!(still_running, "a deleted timer is never ended");
}

/// A manual entry waits for an archiving of its project that is under way, and then answers `conflict` (M3-0, carried over from
/// M2). The archived flag is read under the lock that archiving takes. Without the lock the entry is written at once, to a
/// project that is being archived.
#[sqlx::test(migrations = "./migrations")]
async fn a_manual_entry_waits_for_an_archiving_under_way(pool: PgPool) {
    let member = seed::staff(&pool, "member@taskel.test", UserRole::Member).await;
    let session = seed::session_for(&pool, member).await;
    let app = app(pool.clone());
    work::project(&app, &session, "WEB", None).await;
    work::task(&app, &session, "WEB", "Build the board").await;

    // An archiving holds the project row, as `projects::update` does, until the test commits it.
    let mut archiving = pool.begin().await.expect("a transaction");
    sqlx::query("SELECT id FROM projects WHERE key = 'WEB' FOR NO KEY UPDATE")
        .execute(&mut *archiving)
        .await
        .expect("the project is locked");
    sqlx::query("UPDATE projects SET is_archived = true WHERE key = 'WEB'")
        .execute(&mut *archiving)
        .await
        .expect("the project is marked archived");
    let entry = spawn_send(
        &app,
        json(
            "POST",
            "/api/v1/time-entries",
            Some(&session),
            &json!({ "task": "WEB-1", "date": "2026-11-10", "minutes": 30 }),
        ),
    );

    wait_for_a_waiting_statement(&pool).await;
    assert!(
        !entry.is_finished(),
        "the entry must wait for the archiving"
    );
    archiving
        .commit()
        .await
        .expect("the archiving is committed");
    let reply = entry.await.expect("the request ran");
    assert_eq!(reply.status, StatusCode::CONFLICT, "{}", reply.text());
    let written: i64 = sqlx::query_scalar("SELECT count(*) FROM time_entries")
        .fetch_one(&pool)
        .await
        .expect("the count");
    assert_eq!(written, 0, "no entry is written to an archived project");
}

/// A timer start waits for an archiving of its project that is under way, and then answers `conflict` (M3-0, carried over from
/// M2). The start reads the archived flag under the lock that archiving takes, as a manual entry does.
#[sqlx::test(migrations = "./migrations")]
async fn a_timer_start_waits_for_an_archiving_under_way(pool: PgPool) {
    let member = seed::staff(&pool, "member@taskel.test", UserRole::Member).await;
    let session = seed::session_for(&pool, member).await;
    let app = app(pool.clone());
    work::project(&app, &session, "WEB", None).await;
    work::task(&app, &session, "WEB", "Build the board").await;

    let mut archiving = pool.begin().await.expect("a transaction");
    sqlx::query("SELECT id FROM projects WHERE key = 'WEB' FOR NO KEY UPDATE")
        .execute(&mut *archiving)
        .await
        .expect("the project is locked");
    sqlx::query("UPDATE projects SET is_archived = true WHERE key = 'WEB'")
        .execute(&mut *archiving)
        .await
        .expect("the project is marked archived");
    let start = spawn_send(
        &app,
        json(
            "POST",
            "/api/v1/timer/start",
            Some(&session),
            &json!({ "task": "WEB-1" }),
        ),
    );

    wait_for_a_waiting_statement(&pool).await;
    assert!(
        !start.is_finished(),
        "the start must wait for the archiving"
    );
    archiving
        .commit()
        .await
        .expect("the archiving is committed");
    let reply = start.await.expect("the request ran");
    assert_eq!(reply.status, StatusCode::CONFLICT, "{}", reply.text());
    let timers: i64 = sqlx::query_scalar("SELECT count(*) FROM time_entries")
        .fetch_one(&pool)
        .await
        .expect("the count");
    assert_eq!(timers, 0, "no timer starts on an archived project");
}
