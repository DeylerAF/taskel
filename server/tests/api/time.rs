//! Time tracking of milestone M2-B: the timer, manual entries, their edits and soft deletes, the owner rules, the time zones
//! (a daylight-saving change, a zone that changes later, the day that stays frozen), archived projects, the activity rows and
//! the totals. The rules that depend on the clock are tested through the domain with a clock passed in, so nothing sleeps.

use axum::{Router, http::StatusCode};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde_json::{Value, json};
use sqlx::PgPool;
use taskel_server::{
    domain::{
        common::{UserKind, UserRole},
        tasks,
        time::{self, CreateTimeEntry, StartTimer, StopTimer},
    },
    error::AppError,
};
use uuid::Uuid;

use crate::common::{Reply, app, seed, work};

/// The callers of these tests: an admin, two members, and a client admin and a client user of Acme. Each staff caller has a
/// session, as a sign-in gives. The projects are `WEB` (tasks `WEB-1`, `WEB-2`) and `INT` (task `INT-1`).
struct World {
    app: Router,
    admin: String,
    member: String,
    member_id: Uuid,
    teammate: String,
    teammate_id: Uuid,
    client_admin: String,
    client_user: String,
}

async fn world(pool: &PgPool) -> World {
    let admin = seed::bare_user(
        pool,
        "admin@taskel.test",
        UserKind::Staff,
        UserRole::Admin,
        None,
    )
    .await;
    let member_id = seed::bare_user(
        pool,
        "member@taskel.test",
        UserKind::Staff,
        UserRole::Member,
        None,
    )
    .await;
    let teammate_id = seed::bare_user(
        pool,
        "teammate@taskel.test",
        UserKind::Staff,
        UserRole::Member,
        None,
    )
    .await;
    let acme = seed::client(pool, "Acme", "acme").await;
    let client_admin = seed::bare_user(
        pool,
        "admin@acme.test",
        UserKind::Client,
        UserRole::ClientAdmin,
        Some(acme),
    )
    .await;
    let client_user = seed::bare_user(
        pool,
        "user@acme.test",
        UserKind::Client,
        UserRole::ClientUser,
        Some(acme),
    )
    .await;
    let app = app(pool.clone());
    let admin_token = seed::session_for(pool, admin).await;
    work::project(&app, &admin_token, "WEB", None).await;
    work::project(&app, &admin_token, "INT", None).await;
    work::task(&app, &admin_token, "WEB", "Build the board").await;
    work::task(&app, &admin_token, "WEB", "Write the docs").await;
    work::task(&app, &admin_token, "INT", "Plan the week").await;
    World {
        app,
        admin: admin_token,
        member: seed::session_for(pool, member_id).await,
        member_id,
        teammate: seed::session_for(pool, teammate_id).await,
        teammate_id,
        client_admin: seed::session_for(pool, client_admin).await,
        client_user: seed::session_for(pool, client_user).await,
    }
}

/// One request to the API as `token`, answered whatever its status.
async fn call(w: &World, method: &str, uri: &str, token: &str, body: Option<Value>) -> Reply {
    work::call(&w.app, method, uri, Some(token), body).await
}

/// Starts a timer and returns its entry. The start must be created (201).
async fn start(w: &World, token: &str, body: Value) -> Value {
    let reply = call(w, "POST", "/api/v1/timer/start", token, Some(body)).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
    reply.json()
}

/// Logs a manual entry and returns it. The entry must be created (201).
async fn log(w: &World, token: &str, body: Value) -> Value {
    let reply = call(w, "POST", "/api/v1/time-entries", token, Some(body)).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
    reply.json()
}

/// Lists the time entries under `query` (for example `?user_id=all`), which must answer 200.
async fn list(w: &World, token: &str, query: &str) -> Value {
    let reply = call(
        w,
        "GET",
        &format!("/api/v1/time-entries{query}"),
        token,
        None,
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    reply.json()
}

/// Sets the time zone of the caller through the profile endpoint.
async fn set_zone(w: &World, token: &str, zone: &str) {
    let reply = call(
        w,
        "PATCH",
        "/api/v1/auth/me",
        token,
        Some(json!({ "timezone": zone })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
}

/// The day of `instant` (RFC 3339) in `zone`, written as the API writes a date.
fn day_in(instant: &str, zone: &str) -> String {
    let zone: chrono_tz::Tz = zone.parse().expect("a time zone");
    DateTime::parse_from_rfc3339(instant)
        .expect("a timestamp")
        .with_timezone(&zone)
        .date_naive()
        .to_string()
}

fn utc(text: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(text)
        .expect("a timestamp")
        .with_timezone(&Utc)
}

fn date(text: &str) -> NaiveDate {
    NaiveDate::parse_from_str(text, "%Y-%m-%d").expect("a date")
}

/// The names of the fields that a validation answer reports. An answer without fields gives none.
fn error_fields(reply: &Reply) -> Vec<String> {
    reply.json()["error"]["fields"]
        .as_object()
        .map(|fields| fields.keys().cloned().collect())
        .unwrap_or_default()
}

#[sqlx::test(migrations = "./migrations")]
async fn clients_are_refused_on_every_endpoint_and_the_anonymous_get_a_401(pool: PgPool) {
    let w = world(&pool).await;
    let entry = log(
        &w,
        &w.admin,
        json!({ "task": "WEB-1", "date": "2026-03-07", "minutes": 30 }),
    )
    .await;
    let entry_id = entry["id"].as_str().expect("an id").to_owned();
    let requests: [(&str, String, Option<Value>); 7] = [
        ("GET", "/api/v1/timer".to_owned(), None),
        (
            "POST",
            "/api/v1/timer/start".to_owned(),
            Some(json!({ "task": "WEB-1" })),
        ),
        ("POST", "/api/v1/timer/stop".to_owned(), None),
        ("GET", "/api/v1/time-entries".to_owned(), None),
        (
            "POST",
            "/api/v1/time-entries".to_owned(),
            Some(json!({ "task": "WEB-1", "date": "2026-03-07", "minutes": 30 })),
        ),
        (
            "PATCH",
            format!("/api/v1/time-entries/{entry_id}"),
            Some(json!({ "note": "changed" })),
        ),
        ("DELETE", format!("/api/v1/time-entries/{entry_id}"), None),
    ];
    for (method, uri, body) in requests {
        for token in [&w.client_user, &w.client_admin] {
            let refused = call(&w, method, &uri, token, body.clone()).await;
            assert_eq!(
                refused.status,
                StatusCode::FORBIDDEN,
                "{method} {uri} for a client account: {}",
                refused.text()
            );
        }
        let anonymous = work::call(&w.app, method, &uri, None, body).await;
        assert_eq!(
            anonymous.status,
            StatusCode::UNAUTHORIZED,
            "{method} {uri} without a token"
        );
    }
    // Nothing a client user sent changed the entry.
    let listed = list(&w, &w.admin, "?user_id=all").await;
    assert_eq!(listed["total"], 1);
    assert_eq!(listed["items"][0]["note"], "");
    // Staff of both roles, and a personal token (the MCP credential), pass.
    let token = work::personal_token(&pool, w.member_id).await;
    assert_eq!(
        call(&w, "GET", "/api/v1/timer", &token, None).await.status,
        StatusCode::OK
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_timer_runs_one_at_a_time_and_stops_with_its_note(pool: PgPool) {
    let w = world(&pool).await;
    let none = call(&w, "GET", "/api/v1/timer", &w.member, None).await;
    assert_eq!(none.status, StatusCode::OK);
    assert!(none.json().is_null(), "no timer runs yet");

    let first = start(
        &w,
        &w.member,
        json!({ "task": "WEB-1", "note": "first pass" }),
    )
    .await;
    assert_eq!(first["running"], true);
    assert!(first["minutes"].is_null(), "a running timer has no minutes");
    assert!(first["ended_at"].is_null());
    assert_eq!(first["source"], "timer");
    assert_eq!(first["task_key"], "WEB-1");
    assert_eq!(first["note"], "first pass");
    assert_eq!(first["billable"], true);
    assert_eq!(first["timezone"], "America/Costa_Rica");
    assert_eq!(
        first["work_date"].as_str().expect("a date"),
        day_in(
            first["started_at"].as_str().expect("an instant"),
            "America/Costa_Rica"
        )
    );

    // A second timer is refused, the answer names the running task, and the first timer is still the one running.
    let refused = call(
        &w,
        "POST",
        "/api/v1/timer/start",
        &w.member,
        Some(json!({ "task": "WEB-2" })),
    )
    .await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text());
    assert!(
        refused.json()["error"]["message"]
            .as_str()
            .expect("a message")
            .contains("WEB-1")
    );
    let running = call(&w, "GET", "/api/v1/timer", &w.member, None)
        .await
        .json();
    assert_eq!(running["id"], first["id"]);

    // stop_running ends the first timer in the same step and starts the second one.
    let second = start(
        &w,
        &w.member,
        json!({ "task": "WEB-2", "stop_running": true }),
    )
    .await;
    assert_eq!(second["task_key"], "WEB-2");
    let entries = list(&w, &w.member, "").await;
    let ended = entries["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["id"] == first["id"])
        .expect("the first timer is listed");
    assert_eq!(ended["running"], false);
    assert!(ended["minutes"].as_i64().expect("minutes") >= 1);

    // A stop with a note sets the note; a stop with nothing running is a conflict.
    let done = call(
        &w,
        "POST",
        "/api/v1/timer/stop",
        &w.member,
        Some(json!({ "note": "wrapped up" })),
    )
    .await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.text());
    assert_eq!(done.json()["id"], second["id"]);
    assert_eq!(done.json()["note"], "wrapped up");
    assert_eq!(done.json()["running"], false);
    let nothing = call(&w, "POST", "/api/v1/timer/stop", &w.member, None).await;
    assert_eq!(nothing.status, StatusCode::CONFLICT, "{}", nothing.text());

    // The timer rows reach the activity log of their task, through the session channel.
    let activity = call(
        &w,
        "GET",
        "/api/v1/activity?entity_key=WEB-1",
        &w.admin,
        None,
    )
    .await
    .json();
    let rows: Vec<(String, String)> = activity["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|row| {
            (
                row["action"].as_str().expect("an action").to_owned(),
                row["via"].as_str().expect("a channel").to_owned(),
            )
        })
        .collect();
    assert!(rows.contains(&("time.started".to_owned(), "web".to_owned())));
    assert!(rows.contains(&("time.stopped".to_owned(), "web".to_owned())));
}

#[sqlx::test(migrations = "./migrations")]
async fn racing_starts_of_one_person_leave_exactly_one_timer(pool: PgPool) {
    let w = world(&pool).await;
    for round in 0..4 {
        let (first, second) = tokio::join!(
            call(
                &w,
                "POST",
                "/api/v1/timer/start",
                &w.member,
                Some(json!({ "task": "WEB-1" }))
            ),
            call(
                &w,
                "POST",
                "/api/v1/timer/start",
                &w.member,
                Some(json!({ "task": "WEB-2" }))
            ),
        );
        let statuses = [first.status, second.status];
        assert_eq!(
            statuses
                .iter()
                .filter(|status| **status == StatusCode::CREATED)
                .count(),
            1,
            "round {round}: exactly one start passes ({statuses:?})"
        );
        assert_eq!(
            statuses
                .iter()
                .filter(|status| **status == StatusCode::CONFLICT)
                .count(),
            1,
            "round {round}: the other is a conflict ({statuses:?})"
        );
        let stop = call(&w, "POST", "/api/v1/timer/stop", &w.member, None).await;
        assert_eq!(stop.status, StatusCode::OK, "{}", stop.text());
    }
    assert_eq!(list(&w, &w.member, "").await["total"], 4);
}

#[sqlx::test(migrations = "./migrations")]
async fn the_minutes_of_an_entry_are_whole_minutes_and_at_least_one(pool: PgPool) {
    let w = world(&pool).await;
    let actor = seed::actor(&pool, &w.member).await;
    let origin = utc("2026-03-07T15:00:00Z");
    // Each timer starts and stops at explicit instants, one after the other: no test sleeps.
    let cases: [(i64, i64); 5] = [
        (90 * 60 + 30, 90), // 90 minutes and 30 seconds: floored to 90
        (20, 1),            // less than a minute still counts as one minute
        (3 * 60 + 59, 3),
        (60, 1),
        (0, 1), // stopped in the instant it started: one minute, and the end is after the start
    ];
    let mut expected_total = 0;
    for (index, (seconds, minutes)) in cases.into_iter().enumerate() {
        let started = origin + Duration::hours(index as i64);
        time::start(
            &pool,
            &actor,
            StartTimer {
                task: "WEB-1".to_owned(),
                note: None,
                stop_running: None,
            },
            started,
        )
        .await
        .expect("the timer starts");
        let stopped = time::stop(
            &pool,
            &actor,
            StopTimer::default(),
            started + Duration::seconds(seconds),
        )
        .await
        .expect("the timer stops");
        assert_eq!(stopped.minutes, Some(minutes), "{seconds} seconds");
        assert!(!stopped.running);
        expected_total += minutes;
    }
    // The task counts the same minutes as its entries do.
    let task = tasks::read(&pool, &actor, "WEB-1").await.expect("the task");
    assert_eq!(task.time.logged_minutes, expected_total);
    assert_eq!(task.time.entries_count, 5);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_timer_counts_for_the_day_of_its_start_when_the_zone_of_its_person_changes(pool: PgPool) {
    let w = world(&pool).await;
    let actor = seed::actor(&pool, &w.member).await;
    // 03:00 UTC on the 7th is 21:00 on the 6th in Costa Rica (UTC-6): the timer counts for the 6th.
    let started = utc("2026-03-07T03:00:00Z");
    let timer = time::start(
        &pool,
        &actor,
        StartTimer {
            task: "WEB-1".to_owned(),
            note: None,
            stop_running: None,
        },
        started,
    )
    .await
    .expect("the timer starts");
    assert_eq!(timer.work_date, date("2026-03-06"));
    assert_eq!(timer.timezone, "America/Costa_Rica");

    // The person moves to Tokyo while the timer runs. Stopping it keeps the day of its start.
    set_zone(&w, &w.member, "Asia/Tokyo").await;
    let stopped = time::stop(
        &pool,
        &actor,
        StopTimer::default(),
        started + Duration::minutes(45),
    )
    .await
    .expect("the timer stops");
    assert_eq!(stopped.work_date, date("2026-03-06"));
    assert_eq!(stopped.timezone, "America/Costa_Rica");
    assert_eq!(stopped.minutes, Some(45));

    // A timer started after the change counts in the new zone: 05:00 UTC is 14:00 on the 7th in Tokyo.
    let later = time::start(
        &pool,
        &actor,
        StartTimer {
            task: "WEB-1".to_owned(),
            note: None,
            stop_running: None,
        },
        started + Duration::hours(2),
    )
    .await
    .expect("the timer starts");
    assert_eq!(later.work_date, date("2026-03-07"));
    assert_eq!(later.timezone, "Asia/Tokyo");
}

#[sqlx::test(migrations = "./migrations")]
async fn manual_entries_convert_local_time_on_both_sides_of_a_daylight_saving_change(pool: PgPool) {
    let w = world(&pool).await;
    set_zone(&w, &w.member, "America/New_York").await;

    // Standard time (EST, UTC-5) before the change on 2026-03-08.
    let before = log(
        &w,
        &w.member,
        json!({ "task": "WEB-1", "date": "2026-03-07", "minutes": 90, "start_time": "09:00" }),
    )
    .await;
    assert_eq!(before["started_at"], "2026-03-07T14:00:00Z");
    assert_eq!(before["ended_at"], "2026-03-07T15:30:00Z");
    assert_eq!(before["minutes"], 90);
    assert_eq!(before["work_date"], "2026-03-07");
    assert_eq!(before["timezone"], "America/New_York");

    // Daylight time (EDT, UTC-4) after it.
    let after = log(
        &w,
        &w.member,
        json!({ "task": "WEB-1", "date": "2026-03-09", "minutes": 60, "start_time": "09:00" }),
    )
    .await;
    assert_eq!(after["started_at"], "2026-03-09T13:00:00Z");

    // With no start time given, 09:00 is the start. The clocks go back on 2026-11-01, so 2026-11-02 is standard time again.
    let defaulted = log(
        &w,
        &w.member,
        json!({ "task": "WEB-1", "date": "2026-11-02", "minutes": 30 }),
    )
    .await;
    assert_eq!(defaulted["started_at"], "2026-11-02T14:00:00Z");

    // 01:30 happens twice on 2026-11-01: the first instant is the daylight one.
    let repeated = log(
        &w,
        &w.member,
        json!({ "task": "WEB-1", "date": "2026-11-01", "minutes": 30, "start_time": "01:30" }),
    )
    .await;
    assert_eq!(repeated["started_at"], "2026-11-01T05:30:00Z");

    // 02:30 does not exist on 2026-03-08: the clocks skip it. The answer names the start time.
    let skipped = call(
        &w,
        "POST",
        "/api/v1/time-entries",
        &w.member,
        Some(
            json!({ "task": "WEB-1", "date": "2026-03-08", "minutes": 30, "start_time": "02:30" }),
        ),
    )
    .await;
    assert_eq!(
        skipped.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        skipped.text()
    );
    assert_eq!(error_fields(&skipped), vec!["start_time".to_owned()]);

    // The listing by work date finds the entries of both sides of the change.
    let listed = list(&w, &w.member, "?from=2026-03-07&to=2026-03-09").await;
    assert_eq!(listed["total"], 2);
}

#[sqlx::test(migrations = "./migrations")]
async fn the_work_date_of_an_entry_stays_when_the_zone_of_its_person_changes(pool: PgPool) {
    let w = world(&pool).await;
    // 23:30 in Costa Rica on the 7th is 05:30 UTC on the 8th: the entry counts for the 7th.
    let entry = log(
        &w,
        &w.member,
        json!({ "task": "WEB-1", "date": "2026-03-07", "minutes": 60, "start_time": "23:30" }),
    )
    .await;
    assert_eq!(entry["started_at"], "2026-03-08T05:30:00Z");
    assert_eq!(entry["work_date"], "2026-03-07");
    let id = entry["id"].as_str().expect("an id").to_owned();

    set_zone(&w, &w.member, "Asia/Tokyo").await;
    let same_day = list(&w, &w.member, "?from=2026-03-07&to=2026-03-07").await;
    assert_eq!(same_day["total"], 1, "the entry still counts for the 7th");
    assert_eq!(same_day["items"][0]["work_date"], "2026-03-07");
    assert_eq!(same_day["items"][0]["timezone"], "America/Costa_Rica");
    assert_eq!(same_day["items"][0]["started_at"], "2026-03-08T05:30:00Z");

    // A note changes neither the day nor the zone.
    let edited = call(
        &w,
        "PATCH",
        &format!("/api/v1/time-entries/{id}"),
        &w.member,
        Some(json!({ "note": "reviewed" })),
    )
    .await;
    assert_eq!(edited.status, StatusCode::NO_CONTENT, "{}", edited.text());
    let kept = list(&w, &w.member, "").await;
    assert_eq!(kept["items"][0]["work_date"], "2026-03-07");
    assert_eq!(kept["items"][0]["timezone"], "America/Costa_Rica");
    assert_eq!(kept["items"][0]["note"], "reviewed");

    // A new date is a new day in the zone the person has now: the entry keeps its wall-clock time, 23:30 in Tokyo.
    let moved = call(
        &w,
        "PATCH",
        &format!("/api/v1/time-entries/{id}"),
        &w.member,
        Some(json!({ "date": "2026-03-10" })),
    )
    .await;
    assert_eq!(moved.status, StatusCode::NO_CONTENT, "{}", moved.text());
    let reanchored = list(&w, &w.member, "").await;
    assert_eq!(reanchored["items"][0]["work_date"], "2026-03-10");
    assert_eq!(reanchored["items"][0]["timezone"], "Asia/Tokyo");
    assert_eq!(reanchored["items"][0]["started_at"], "2026-03-10T14:30:00Z");
}

#[sqlx::test(migrations = "./migrations")]
async fn members_change_their_own_entries_and_admins_change_any(pool: PgPool) {
    let w = world(&pool).await;
    let entry = log(
        &w,
        &w.member,
        json!({ "task": "WEB-1", "date": "2026-03-07", "minutes": 30 }),
    )
    .await;
    let uri = format!(
        "/api/v1/time-entries/{}",
        entry["id"].as_str().expect("an id")
    );

    // A teammate reads the entry, because everyone on staff reads every entry, but may not change or delete it.
    let read = list(&w, &w.teammate, "?user_id=all").await;
    assert_eq!(read["total"], 1);
    let edit = call(
        &w,
        "PATCH",
        &uri,
        &w.teammate,
        Some(json!({ "note": "not mine" })),
    )
    .await;
    assert_eq!(edit.status, StatusCode::FORBIDDEN, "{}", edit.text());
    let delete = call(&w, "DELETE", &uri, &w.teammate, None).await;
    assert_eq!(delete.status, StatusCode::FORBIDDEN, "{}", delete.text());

    // A member cannot write an entry for a teammate.
    let for_teammate = call(
        &w,
        "POST",
        "/api/v1/time-entries",
        &w.member,
        Some(json!({ "task": "WEB-1", "date": "2026-03-07", "minutes": 20, "user_id": w.teammate_id })),
    )
    .await;
    assert_eq!(
        for_teammate.status,
        StatusCode::FORBIDDEN,
        "{}",
        for_teammate.text()
    );

    // An admin changes the entry of a member, and writes one for a teammate.
    let admin_edit = call(
        &w,
        "PATCH",
        &uri,
        &w.admin,
        Some(json!({ "note": "fixed by admin" })),
    )
    .await;
    assert_eq!(
        admin_edit.status,
        StatusCode::NO_CONTENT,
        "{}",
        admin_edit.text()
    );
    let written = log(
        &w,
        &w.admin,
        json!({ "task": "WEB-1", "date": "2026-03-07", "minutes": 20, "user_id": w.teammate_id }),
    )
    .await;
    assert_eq!(written["user_id"], w.teammate_id.to_string());

    // The admin deletes the member's entry: the entry leaves the list.
    let admin_delete = call(&w, "DELETE", &uri, &w.admin, None).await;
    assert_eq!(
        admin_delete.status,
        StatusCode::NO_CONTENT,
        "{}",
        admin_delete.text()
    );
    let left = list(&w, &w.member, "?user_id=me").await;
    assert_eq!(left["total"], 0);
}

#[sqlx::test(migrations = "./migrations")]
async fn deleting_an_entry_is_soft_and_the_totals_forget_it(pool: PgPool) {
    let w = world(&pool).await;
    let entry = log(
        &w,
        &w.member,
        json!({ "task": "WEB-1", "date": "2026-03-07", "minutes": 60 }),
    )
    .await;
    let uri = format!(
        "/api/v1/time-entries/{}",
        entry["id"].as_str().expect("an id")
    );
    let before = call(&w, "GET", "/api/v1/tasks/WEB-1", &w.admin, None)
        .await
        .json();
    assert_eq!(before["time"]["logged_minutes"], 60);
    assert_eq!(before["time"]["entries_count"], 1);

    let deleted = call(&w, "DELETE", &uri, &w.member, None).await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.text());
    assert_eq!(list(&w, &w.member, "").await["total"], 0);
    let after = call(&w, "GET", "/api/v1/tasks/WEB-1", &w.admin, None)
        .await
        .json();
    assert_eq!(after["time"]["logged_minutes"], 0);
    assert_eq!(after["time"]["entries_count"], 0);

    // A deleted entry is gone for every call, and its rows stay in the activity log of the task.
    assert_eq!(
        call(&w, "DELETE", &uri, &w.member, None).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(
            &w,
            "PATCH",
            &uri,
            &w.member,
            Some(json!({ "note": "late" }))
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    let activity = call(
        &w,
        "GET",
        "/api/v1/activity?entity_key=WEB-1",
        &w.admin,
        None,
    )
    .await
    .json();
    let actions: Vec<&str> = activity["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|row| row["action"].as_str().expect("an action"))
        .collect();
    assert!(actions.contains(&"time.logged"));
    assert!(actions.contains(&"time.deleted"));
}

#[sqlx::test(migrations = "./migrations")]
async fn every_change_writes_one_activity_row_that_names_the_fields_it_changed(pool: PgPool) {
    let w = world(&pool).await;
    let entry = log(
        &w,
        &w.member,
        json!({ "task": "WEB-1", "date": "2026-03-07", "minutes": 60, "start_time": "09:00" }),
    )
    .await;
    let uri = format!(
        "/api/v1/time-entries/{}",
        entry["id"].as_str().expect("an id")
    );
    let shorter = call(
        &w,
        "PATCH",
        &uri,
        &w.member,
        Some(json!({ "minutes": 45, "note": "shorter" })),
    )
    .await;
    assert_eq!(shorter.status, StatusCode::NO_CONTENT, "{}", shorter.text());
    // Sending the values the entry already has changes nothing, so it writes no row.
    let same = call(
        &w,
        "PATCH",
        &uri,
        &w.member,
        Some(json!({ "minutes": 45, "note": "shorter", "billable": true })),
    )
    .await;
    assert_eq!(same.status, StatusCode::NO_CONTENT, "{}", same.text());

    let activity = call(
        &w,
        "GET",
        "/api/v1/activity?entity_key=WEB-1",
        &w.admin,
        None,
    )
    .await
    .json();
    let updates: Vec<&Value> = activity["items"]
        .as_array()
        .expect("items")
        .iter()
        .filter(|row| row["action"] == "time.updated")
        .collect();
    assert_eq!(updates.len(), 1, "only the real change is logged");
    assert_eq!(updates[0]["via"], "web");
    assert_eq!(updates[0]["data"]["key"], "WEB-1");
    let changes = &updates[0]["data"]["changes"];
    assert_eq!(changes["minutes"], json!({ "old": 60, "new": 45 }));
    assert_eq!(changes["note"], json!({ "old": "", "new": "shorter" }));
    assert!(
        changes.get("ended_at").is_some(),
        "the end moved with the minutes"
    );
    assert!(
        changes.get("started_at").is_none(),
        "the start did not move"
    );
    assert!(changes.get("billable").is_none(), "billable did not change");
}

#[sqlx::test(migrations = "./migrations")]
async fn archived_projects_take_no_new_time_but_keep_their_entries(pool: PgPool) {
    let w = world(&pool).await;
    let on_web = log(
        &w,
        &w.member,
        json!({ "task": "WEB-1", "date": "2026-03-07", "minutes": 30 }),
    )
    .await;
    let on_int = log(
        &w,
        &w.member,
        json!({ "task": "INT-1", "date": "2026-03-07", "minutes": 30 }),
    )
    .await;
    start(&w, &w.member, json!({ "task": "INT-1" })).await;

    let archived = call(
        &w,
        "PATCH",
        "/api/v1/projects/WEB",
        &w.admin,
        Some(json!({ "is_archived": true })),
    )
    .await;
    assert_eq!(archived.status, StatusCode::OK, "{}", archived.text());

    // No new entry and no new timer on the archived project.
    let manual = call(
        &w,
        "POST",
        "/api/v1/time-entries",
        &w.member,
        Some(json!({ "task": "WEB-1", "date": "2026-03-07", "minutes": 10 })),
    )
    .await;
    assert_eq!(manual.status, StatusCode::CONFLICT, "{}", manual.text());
    let timer = call(
        &w,
        "POST",
        "/api/v1/timer/start",
        &w.member,
        Some(json!({ "task": "WEB-1", "stop_running": true })),
    )
    .await;
    assert_eq!(timer.status, StatusCode::CONFLICT, "{}", timer.text());
    // The refused start did not stop the timer that runs on INT-1.
    let running = call(&w, "GET", "/api/v1/timer", &w.member, None)
        .await
        .json();
    assert_eq!(running["task_key"], "INT-1");

    // An existing entry on the archived project can still be edited, but not moved onto it.
    let note = call(
        &w,
        "PATCH",
        &format!(
            "/api/v1/time-entries/{}",
            on_web["id"].as_str().expect("an id")
        ),
        &w.member,
        Some(json!({ "note": "after the archive" })),
    )
    .await;
    assert_eq!(note.status, StatusCode::NO_CONTENT, "{}", note.text());
    let moved_onto = call(
        &w,
        "PATCH",
        &format!(
            "/api/v1/time-entries/{}",
            on_int["id"].as_str().expect("an id")
        ),
        &w.member,
        Some(json!({ "task": "WEB-1" })),
    )
    .await;
    assert_eq!(
        moved_onto.status,
        StatusCode::CONFLICT,
        "{}",
        moved_onto.text()
    );
    // Moving an entry off the archived project is fine.
    let moved_off = call(
        &w,
        "PATCH",
        &format!(
            "/api/v1/time-entries/{}",
            on_web["id"].as_str().expect("an id")
        ),
        &w.member,
        Some(json!({ "task": "INT-1" })),
    )
    .await;
    assert_eq!(
        moved_off.status,
        StatusCode::NO_CONTENT,
        "{}",
        moved_off.text()
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_running_timer_takes_only_its_task_note_and_billable_flag(pool: PgPool) {
    let w = world(&pool).await;
    start(&w, &w.member, json!({ "task": "WEB-1" })).await;
    let running = call(&w, "GET", "/api/v1/timer", &w.member, None)
        .await
        .json();
    let uri = format!(
        "/api/v1/time-entries/{}",
        running["id"].as_str().expect("an id")
    );

    for (body, field) in [
        (json!({ "minutes": 30 }), "minutes"),
        (json!({ "date": "2026-03-07" }), "date"),
        (json!({ "start_time": "10:00" }), "start_time"),
    ] {
        let refused = call(&w, "PATCH", &uri, &w.member, Some(body)).await;
        assert_eq!(
            refused.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            refused.text()
        );
        assert_eq!(error_fields(&refused), vec![field.to_owned()]);
    }

    let edited = call(
        &w,
        "PATCH",
        &uri,
        &w.member,
        Some(json!({ "task": "WEB-2", "note": "switched", "billable": false })),
    )
    .await;
    assert_eq!(edited.status, StatusCode::NO_CONTENT, "{}", edited.text());
    let now = call(&w, "GET", "/api/v1/timer", &w.member, None)
        .await
        .json();
    assert_eq!(now["task_key"], "WEB-2");
    assert_eq!(now["note"], "switched");
    assert_eq!(now["billable"], false);
    assert_eq!(now["running"], true, "the edit did not stop the timer");
}

#[sqlx::test(migrations = "./migrations")]
async fn bad_time_fields_are_refused_with_the_field_named(pool: PgPool) {
    let w = world(&pool).await;
    let long_note = "n".repeat(2_001);
    let cases: [(Value, &str); 6] = [
        (
            json!({ "task": "WEB-1", "date": "2026-03-07", "minutes": 0 }),
            "minutes",
        ),
        (
            json!({ "task": "WEB-1", "date": "2026-03-07", "minutes": 1_441 }),
            "minutes",
        ),
        (
            json!({ "task": "WEB-1", "date": "2026-03-07", "minutes": 30, "start_time": "9:00" }),
            "start_time",
        ),
        (
            json!({ "task": "WEB-1", "date": "2026-03-07", "minutes": 30, "note": long_note }),
            "note",
        ),
        (
            json!({ "task": "nope", "date": "2026-03-07", "minutes": 30 }),
            "task",
        ),
        (
            json!({ "task": "WEB-99", "date": "2026-03-07", "minutes": 30 }),
            "task",
        ),
    ];
    for (body, field) in cases {
        let refused = call(
            &w,
            "POST",
            "/api/v1/time-entries",
            &w.member,
            Some(body.clone()),
        )
        .await;
        assert_eq!(
            refused.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{body}: {}",
            refused.text()
        );
        assert_eq!(error_fields(&refused), vec![field.to_owned()], "{body}");
    }
    // A missing field and an unknown field are both refused as a whole.
    let missing = call(
        &w,
        "POST",
        "/api/v1/time-entries",
        &w.member,
        Some(json!({ "task": "WEB-1", "date": "2026-03-07" })),
    )
    .await;
    assert_eq!(missing.status, StatusCode::UNPROCESSABLE_ENTITY);
    let unknown = call(
        &w,
        "POST",
        "/api/v1/time-entries",
        &w.member,
        Some(json!({ "task": "WEB-1", "date": "2026-03-07", "minutes": 30, "rate": 9 })),
    )
    .await;
    assert_eq!(unknown.status, StatusCode::UNPROCESSABLE_ENTITY);
    // An admin naming someone who is not an active team member is refused on user_id.
    let stranger = call(&w, "POST", "/api/v1/time-entries", &w.admin, Some(json!({ "task": "WEB-1", "date": "2026-03-07", "minutes": 30, "user_id": Uuid::from_u128(77) }))).await;
    assert_eq!(
        stranger.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        stranger.text()
    );
    assert_eq!(error_fields(&stranger), vec!["user_id".to_owned()]);
    // A start with a note over the limit is refused on note, and an id that is not a UUID names no entry.
    let long = call(
        &w,
        "POST",
        "/api/v1/timer/start",
        &w.member,
        Some(json!({ "task": "WEB-1", "note": "n".repeat(2_001) })),
    )
    .await;
    assert_eq!(error_fields(&long), vec!["note".to_owned()]);
    let no_entry = call(
        &w,
        "PATCH",
        "/api/v1/time-entries/not-an-id",
        &w.member,
        Some(json!({ "note": "x" })),
    )
    .await;
    assert_eq!(no_entry.status, StatusCode::NOT_FOUND);
    // The listing refuses a user that is not a user id and a range that ends before it starts.
    let bad_user = call(
        &w,
        "GET",
        "/api/v1/time-entries?user_id=nobody",
        &w.member,
        None,
    )
    .await;
    assert_eq!(error_fields(&bad_user), vec!["user_id".to_owned()]);
    let backwards = call(
        &w,
        "GET",
        "/api/v1/time-entries?from=2026-03-07&to=2026-03-06",
        &w.member,
        None,
    )
    .await;
    assert_eq!(error_fields(&backwards), vec!["to".to_owned()]);
}

#[sqlx::test(migrations = "./migrations")]
async fn totals_count_finished_minutes_and_the_page_keeps_the_whole_filter(pool: PgPool) {
    let w = world(&pool).await;
    for (date_text, minutes) in [("2026-03-05", 60), ("2026-03-06", 30), ("2026-03-07", 15)] {
        log(
            &w,
            &w.member,
            json!({ "task": "WEB-1", "date": date_text, "minutes": minutes }),
        )
        .await;
    }
    // A timer that runs counts in the total of entries, but has no minutes yet.
    start(&w, &w.member, json!({ "task": "WEB-2" })).await;
    log(
        &w,
        &w.teammate,
        json!({ "task": "INT-1", "date": "2026-03-07", "minutes": 500 }),
    )
    .await;

    let mine = list(&w, &w.member, "").await;
    assert_eq!(mine["total"], 4);
    assert_eq!(mine["total_minutes"], 105);
    let page = list(&w, &w.member, "?limit=2&offset=1").await;
    assert_eq!(page["items"].as_array().expect("items").len(), 2);
    assert_eq!(page["total"], 4, "the total is the whole filter");
    assert_eq!(page["total_minutes"], 105);
    // Newest work date first. The running timer is dated today, so the order is checked, not its first value.
    let dates: Vec<&str> = mine["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["work_date"].as_str().expect("a date"))
        .collect();
    assert!(dates.windows(2).all(|pair| pair[0] >= pair[1]), "{dates:?}");

    // The filters: a project, a task, a range, and everyone.
    assert_eq!(list(&w, &w.member, "?project=INT").await["total"], 0);
    assert_eq!(list(&w, &w.member, "?project=WEB").await["total"], 4);
    let running_only = list(&w, &w.member, "?task=WEB-2").await;
    assert_eq!(running_only["total"], 1);
    assert_eq!(running_only["total_minutes"], 0);
    assert_eq!(
        list(&w, &w.member, "?task=WEB-9").await["total"],
        0,
        "an unknown task matches nothing"
    );
    assert_eq!(
        list(&w, &w.member, "?from=2026-03-06&to=2026-03-06").await["total"],
        1
    );
    assert_eq!(list(&w, &w.member, "?user_id=all").await["total"], 5);
    assert_eq!(
        list(&w, &w.member, "?user_id=all&project=INT").await["total_minutes"],
        500
    );

    // The task shows who runs a timer on it.
    let task = call(&w, "GET", "/api/v1/tasks/WEB-2", &w.admin, None)
        .await
        .json();
    assert_eq!(
        task["time"]["running_users"][0]["user_id"],
        w.member_id.to_string()
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_personal_token_writes_rows_through_the_api_channel(pool: PgPool) {
    let w = world(&pool).await;
    let token = work::personal_token(&pool, w.member_id).await;
    let entry = log(
        &w,
        &token,
        json!({ "task": "WEB-1", "date": "2026-03-07", "minutes": 25 }),
    )
    .await;
    let activity = call(
        &w,
        "GET",
        "/api/v1/activity?entity_key=WEB-1",
        &w.admin,
        None,
    )
    .await
    .json();
    let logged = activity["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|row| row["action"] == "time.logged")
        .expect("the entry is logged");
    assert_eq!(logged["via"], "api");
    assert_eq!(logged["entity_id"], entry["id"]);
    assert_eq!(logged["data"]["minutes"], 25);
}

/// Work dates are kept from 2000 to 2100 (M3-0, carried over from M2): an entry, or a move of one, outside those years is a
/// validation error on `date`, and the entry keeps its day. Without the check the far-future entries are written.
#[sqlx::test(migrations = "./migrations")]
async fn work_dates_outside_2000_to_2100_are_refused_on_date(pool: PgPool) {
    let w = world(&pool).await;
    for (day, accepted) in [
        ("1999-12-31", false),
        ("2000-01-01", true),
        ("2100-12-31", true),
        ("2101-01-01", false),
        ("9999-12-31", false),
    ] {
        let reply = call(
            &w,
            "POST",
            "/api/v1/time-entries",
            &w.member,
            Some(json!({ "task": "WEB-1", "date": day, "minutes": 30 })),
        )
        .await;
        if accepted {
            assert_eq!(reply.status, StatusCode::CREATED, "{day}: {}", reply.text());
        } else {
            assert_eq!(
                reply.status,
                StatusCode::UNPROCESSABLE_ENTITY,
                "{day}: {}",
                reply.text()
            );
            assert_eq!(error_fields(&reply), vec!["date".to_owned()], "{day}");
        }
    }

    let entry = log(
        &w,
        &w.member,
        json!({ "task": "WEB-1", "date": "2026-03-07", "minutes": 30 }),
    )
    .await;
    let id = entry["id"].as_str().expect("an id");
    let moved = call(
        &w,
        "PATCH",
        &format!("/api/v1/time-entries/{id}"),
        &w.member,
        Some(json!({ "date": "2101-01-01" })),
    )
    .await;
    assert_eq!(
        moved.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        moved.text()
    );
    assert_eq!(error_fields(&moved), vec!["date".to_owned()]);
    let kept = list(&w, &w.member, "?from=2026-03-07&to=2026-03-07").await;
    assert_eq!(kept["total"], 1, "{kept}");
}

/// The last and the first day of the calendar are refused with a validation error on `date`, with or without a start time:
/// the clock cannot hold the end of such an entry, and that must never panic (M3-0). The check runs before any end is added.
#[sqlx::test(migrations = "./migrations")]
async fn the_ends_of_the_calendar_are_refused_without_a_panic(pool: PgPool) {
    let w = world(&pool).await;
    let actor = seed::actor(&pool, &w.member).await;
    for date in [NaiveDate::MAX, NaiveDate::MIN] {
        for start_time in [None, Some("23:59".to_owned())] {
            let input = CreateTimeEntry {
                task: "WEB-1".to_owned(),
                date,
                minutes: 1_440,
                start_time,
                note: None,
                billable: None,
                user_id: None,
            };
            let result = time::log(&pool, &actor, input, Utc::now()).await;
            assert!(
                matches!(
                    result,
                    Err(AppError::Validation(fields)) if fields.contains_key("date")
                ),
                "{date} must be refused on date"
            );
        }
    }
}
