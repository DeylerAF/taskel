//! The report endpoints of milestone M4-A through the router, against the standard fixture of `common::reports`. The
//! expected figures are the hand table below: they follow from the rows of the fixture (see its comments for the local day
//! of every entry), and are never computed by the code under test. The ranges are fixed dates, so the answers do not depend
//! on the day the tests run, except where a test says so (the default range, the staff-only checks).
//!
//! Hand table, range 2026-11-02 to 2026-11-15 (week A is 11-02 to 11-08, week B is 11-09 to 11-15):
//! - Counted entries: 12, 871 minutes, 721 billable. By day: 11-02 195 (2 entries, all billable), 11-03 45, 11-04 240,
//!   11-05 90 (not billable), 11-06 135 (2), 11-07 30 (not billable), 11-08 30 (not billable), 11-09 60, 11-10 1, 11-11 to
//!   11-14 nothing, 11-15 45. Week A 765 minutes (615 billable, 9 entries), week B 106 minutes (106 billable, 3 entries).
//! - Ana 361 minutes (241 billable, 6 entries); Ben 510 (480 billable, 6 entries).
//! - Project WEB (Acme) 571 (541 billable, 7), INT 240 (120 billable, 4), GLX (Globex) 60 (60 billable, 1).
//! - Tasks: INT-1 240, WEB-4 240, WEB-1 181, WEB-2 90, GLX-1 60, WEB-3 60 (a tie of 240 and of 60 is ordered by key).
//! - Tickets (8 created in the range): 150 minutes median, 2520 at the 90th percentile, of 6 first replies; 2880 and 4032
//!   of 3 resolutions. For a personal token Globex is left out: 120 and 168 of 3 first replies, 2160 and 2736 of 2 resolutions.
//! - The summary under the filters (M4-E; the projects and assignees of the tickets are in `common::reports`). Project WEB: team
//!   571 minutes (541 billable, 2 people); tasks open 2, overdue 1, completed 1; tickets T1, T2 and T4: 3 created, 2 resolved, 1
//!   waiting; first replies 120 and 168 of 3, resolutions 2160 and 2736 of 2. Person Ben: team 510 (480 billable, 1 person); tasks
//!   open 1, overdue 1, completed 1 (INT-1); tickets T1, T4 and G3: 3 created, 3 resolved, none open; first replies 60 and 156 of 3,
//!   resolutions 2880 and 4032 of 3. Client Globex: team 60 (60 billable, 1 person); tasks open 1, overdue 1, completed 0; tickets
//!   G1, G2 and G3: 3 created, 1 resolved, 1 in progress; first replies 720 and 3600 of 3, resolution 4320 of 1. Project WEB with
//!   person Ana: team 181 (181 billable, 1 person); tasks open 0, overdue 0, completed 1; ticket T2: 1 created, 0 resolved, 1
//!   waiting, first reply 120 of 1, no resolution. Under every filter the caller's own figures and the 6 tickets unread for Ana stay.

use axum::{Router, http::StatusCode};
use chrono::{Datelike, Duration, Utc};
use serde_json::{Value, json};

use crate::common::{
    self, Reply,
    reports::{self as fixture, Fixture},
};

/// A UUID that names no client, no team member and no project of the fixture.
const NOBODY: &str = "9b1c0e52-7d3a-4f6e-8a51-2c6d0e4f7a10";

/// A request with a token (a session or a personal token) and no body.
async fn get(app: &Router, token: &str, uri: &str) -> Reply {
    common::send(app.clone(), common::bare("GET", uri, Some(token))).await
}

/// A GET that must answer 200, and its JSON body.
async fn json_of(app: &Router, token: &str, uri: &str) -> Value {
    let reply = get(app, token, uri).await;
    assert_eq!(reply.status, StatusCode::OK, "{uri}: {}", reply.text());
    reply.json()
}

/// The expected row of a day or week of the time report, without a split.
fn period_row(key: &str, minutes: i64, billable: i64, entries: i64) -> Value {
    json!({
        "key": key,
        "label": key,
        "split_key": null,
        "split_label": null,
        "minutes": minutes,
        "billable_minutes": billable,
        "entries": entries
    })
}

/// The expected row of a grouping that has a label of its own (a person, a project, a client, a task).
fn named_row(key: &str, label: &str, minutes: i64, billable: i64, entries: i64) -> Value {
    json!({
        "key": key,
        "label": label,
        "split_key": null,
        "split_label": null,
        "minutes": minutes,
        "billable_minutes": billable,
        "entries": entries
    })
}

/// The expected row of a split report: a day and a project of it.
fn split_row(
    key: &str,
    split_key: &str,
    split_label: &str,
    minutes: i64,
    billable: i64,
    entries: i64,
) -> Value {
    json!({
        "key": key,
        "label": key,
        "split_key": split_key,
        "split_label": split_label,
        "minutes": minutes,
        "billable_minutes": billable,
        "entries": entries
    })
}

/// The 14 days of the fixture range, in order, with the expected figures of each day (the hand table of the module).
fn fixture_days() -> Vec<Value> {
    vec![
        period_row("2026-11-02", 195, 195, 2),
        period_row("2026-11-03", 45, 45, 1),
        period_row("2026-11-04", 240, 240, 1),
        period_row("2026-11-05", 90, 0, 1),
        period_row("2026-11-06", 135, 135, 2),
        period_row("2026-11-07", 30, 0, 1),
        period_row("2026-11-08", 30, 0, 1),
        period_row("2026-11-09", 60, 60, 1),
        period_row("2026-11-10", 1, 1, 1),
        period_row("2026-11-11", 0, 0, 0),
        period_row("2026-11-12", 0, 0, 0),
        period_row("2026-11-13", 0, 0, 0),
        period_row("2026-11-14", 0, 0, 0),
        period_row("2026-11-15", 45, 45, 1),
    ]
}

/// The paths of the report routes, each with a query that a staff member may send.
const REPORT_PATHS: [&str; 5] = [
    "/api/v1/reports/summary",
    "/api/v1/reports/time?group_by=day",
    "/api/v1/reports/time.csv",
    "/api/v1/reports/tasks",
    "/api/v1/reports/tickets",
];

const RANGE: &str = "from=2026-11-02&to=2026-11-15";

#[sqlx::test(migrations = "./migrations")]
async fn staff_only_routes_refuse_client_users_and_anonymous_callers(pool: sqlx::PgPool) {
    let f: Fixture = fixture::standard(&pool).await;
    let app = common::app(pool.clone());
    let acme_user = fixture::session(&pool, f.acme_user).await;
    let globex_user = fixture::session(&pool, f.globex_user).await;
    for path in REPORT_PATHS {
        assert_eq!(
            get(&app, &acme_user, path).await.status,
            StatusCode::FORBIDDEN,
            "{path}"
        );
        assert_eq!(
            get(&app, &globex_user, path).await.status,
            StatusCode::FORBIDDEN,
            "{path}"
        );
        let anonymous = common::send(app.clone(), common::bare("GET", path, None)).await;
        assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED, "{path}");
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn the_portal_summary_is_for_client_users_only(pool: sqlx::PgPool) {
    let f = fixture::standard(&pool).await;
    let app = common::app(pool.clone());
    let ana = fixture::session(&pool, f.ana).await;
    let forbidden = get(&app, &ana, "/api/v1/portal/summary").await;
    assert_eq!(
        forbidden.status,
        StatusCode::FORBIDDEN,
        "{}",
        forbidden.text()
    );
    assert_eq!(forbidden.json()["error"]["code"], "forbidden");
    let anonymous = common::send(
        app.clone(),
        common::bare("GET", "/api/v1/portal/summary", None),
    )
    .await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "./migrations")]
async fn the_summary_of_the_fixture_is_the_hand_table(pool: sqlx::PgPool) {
    let f = fixture::standard(&pool).await;
    let app = common::app(pool.clone());
    let ana = fixture::session(&pool, f.ana).await;
    let body = json_of(&app, &ana, &format!("/api/v1/reports/summary?{RANGE}")).await;
    assert_eq!(body["from"], "2026-11-02");
    assert_eq!(body["to"], "2026-11-15");
    assert_eq!(body["team_minutes"], 871);
    assert_eq!(body["billable_minutes"], 721);
    assert_eq!(body["people_with_time"], 2);
    // Tasks: open are WEB-2, WEB-3, INT-2 and GLX-1; GLX-1 is Ana's. Overdue are WEB-2 (due 11-05) and GLX-1 (due 11-03).
    // Completed in the range are WEB-1 (11-03, Ana's) and INT-1 (11-05); WEB-4 was completed before the range.
    assert_eq!(
        body["tasks"],
        json!({
            "open_mine": 1, "open_all": 4,
            "overdue_mine": 1, "overdue_all": 2,
            "completed_mine": 1, "completed_all": 2
        })
    );
    // Tickets, all sessions see every client: 8 created in the range, 3 resolved (T1 on 11-04, T4 on 11-07, G3 on 11-12).
    // Unread for Ana: all but T1 and G1, which she has read.
    assert_eq!(
        body["tickets"]["open_by_status"],
        json!([
            {"status": "new", "count": 2},
            {"status": "triaged", "count": 0},
            {"status": "in_progress", "count": 1},
            {"status": "waiting_client", "count": 1}
        ])
    );
    assert_eq!(body["tickets"]["created"], 8);
    assert_eq!(body["tickets"]["resolved"], 3);
    assert_eq!(body["tickets"]["unread_for_me"], 6);
    // First replies of the eight tickets: 60, 60, 120, 180, 720, 4320 minutes (T3 and T5 have none): the median is the mean of
    // 120 and 180, and the 90th percentile lies 0.5 of the way from 720 to 4320.
    assert_eq!(
        body["tickets"]["first_response"],
        json!({"median_minutes": 150.0, "p90_minutes": 2520.0, "count": 6})
    );
    // Resolutions of the three tickets: 2880 (T1), 1440 (T4) and 4320 (G3) minutes.
    assert_eq!(
        body["tickets"]["resolution"],
        json!({"median_minutes": 2880.0, "p90_minutes": 4032.0, "count": 3})
    );
    assert_eq!(body["excluded_clients"], 0);
    // The caller's own day and week follow the clock, so the test checks only their shape.
    let today = body["today"].as_str().expect("a date");
    assert_eq!(
        body["week_from"].as_str().map(str::len),
        Some(10),
        "{today}"
    );
    assert!(body["my_minutes_today"].is_i64() && body["my_minutes_this_week"].is_i64());
}

#[sqlx::test(migrations = "./migrations")]
async fn the_summary_for_a_personal_token_leaves_out_the_client_without_ai_consent(
    pool: sqlx::PgPool,
) {
    let f = fixture::standard(&pool).await;
    let app = common::app(pool.clone());
    let token = fixture::token(&pool, f.ana).await;
    let body = json_of(&app, &token, &format!("/api/v1/reports/summary?{RANGE}")).await;
    // The team's own records are not limited by consent: the time and the tasks are the same as for a session.
    assert_eq!(body["team_minutes"], 871);
    assert_eq!(body["tasks"]["open_all"], 4);
    // Globex (no consent) has three tickets: they are left out, and the answer says that one client was left out.
    assert_eq!(body["excluded_clients"], 1);
    assert_eq!(
        body["tickets"]["open_by_status"],
        json!([
            {"status": "new", "count": 2},
            {"status": "triaged", "count": 0},
            {"status": "in_progress", "count": 0},
            {"status": "waiting_client", "count": 1}
        ])
    );
    assert_eq!(body["tickets"]["created"], 5);
    assert_eq!(body["tickets"]["resolved"], 2);
    assert_eq!(body["tickets"]["unread_for_me"], 4);
    assert_eq!(
        body["tickets"]["first_response"],
        json!({"median_minutes": 120.0, "p90_minutes": 168.0, "count": 3})
    );
    assert_eq!(
        body["tickets"]["resolution"],
        json!({"median_minutes": 2160.0, "p90_minutes": 2736.0, "count": 2})
    );
}

/// The summary of the fixture range under `filters` (a query string that starts with `&`, or empty), as `token` signs in.
async fn summary_with(app: &Router, token: &str, filters: &str) -> Value {
    json_of(
        app,
        token,
        &format!("/api/v1/reports/summary?{RANGE}{filters}"),
    )
    .await
}

#[sqlx::test(migrations = "./migrations")]
async fn the_summary_filters_narrow_the_team_task_and_ticket_figures(pool: sqlx::PgPool) {
    let f = fixture::standard(&pool).await;
    let app = common::app(pool.clone());
    let ana = fixture::session(&pool, f.ana).await;

    // Project WEB (Acme): 571 minutes, 541 billable, of Ana (135, 45 and 1 minutes) and Ben (60, 240, 30 and 60 minutes). Its tasks:
    // WEB-2 and WEB-3 are open, WEB-2 is overdue (due 11-05), WEB-1 was completed in the range and WEB-4 before it. Its tickets are
    // T1, T2 and T4: T1 and T4 are resolved, T2 waits for the client.
    let web = summary_with(&app, &ana, "&project=WEB").await;
    assert_eq!(web["team_minutes"], 571);
    assert_eq!(web["billable_minutes"], 541);
    assert_eq!(web["people_with_time"], 2);
    assert_eq!(
        web["tasks"],
        json!({
            "open_mine": 1, "open_all": 2,
            "overdue_mine": 1, "overdue_all": 1,
            "completed_mine": 1, "completed_all": 1
        })
    );
    assert_eq!(
        web["tickets"]["open_by_status"],
        json!([
            {"status": "new", "count": 0},
            {"status": "triaged", "count": 0},
            {"status": "in_progress", "count": 0},
            {"status": "waiting_client", "count": 1}
        ])
    );
    assert_eq!(web["tickets"]["created"], 3);
    assert_eq!(web["tickets"]["resolved"], 2);
    // First replies of T1, T2 and T4: 180, 120 and 60 minutes. The median is 120; the 90th percentile lies 0.8 of the way from 120
    // to 180, which is 168.
    assert_eq!(
        web["tickets"]["first_response"],
        json!({"median_minutes": 120.0, "p90_minutes": 168.0, "count": 3})
    );
    // Resolutions of T1 and T4: 2880 and 1440 minutes. The median is 2160; the 90th percentile lies 0.9 of the way from 1440 to 2880.
    assert_eq!(
        web["tickets"]["resolution"],
        json!({"median_minutes": 2160.0, "p90_minutes": 2736.0, "count": 2})
    );

    // Ben: 510 minutes, 480 billable, six entries and no other person. His tasks are WEB-2 (open and overdue), INT-1 (completed in
    // the range) and WEB-4 (completed before it). His tickets are T1, T4 and G3, and none of them is open.
    let ben = summary_with(&app, &ana, &format!("&user_id={}", f.ben)).await;
    assert_eq!(ben["team_minutes"], 510);
    assert_eq!(ben["billable_minutes"], 480);
    assert_eq!(ben["people_with_time"], 1);
    assert_eq!(
        ben["tasks"],
        json!({
            "open_mine": 1, "open_all": 1,
            "overdue_mine": 1, "overdue_all": 1,
            "completed_mine": 1, "completed_all": 1
        })
    );
    assert_eq!(
        ben["tickets"]["open_by_status"],
        json!([
            {"status": "new", "count": 0},
            {"status": "triaged", "count": 0},
            {"status": "in_progress", "count": 0},
            {"status": "waiting_client", "count": 0}
        ])
    );
    assert_eq!(ben["tickets"]["created"], 3);
    assert_eq!(ben["tickets"]["resolved"], 3);
    // First replies of T1, T4 and G3: 180, 60 and 60 minutes. The median is 60; the 90th percentile lies 0.8 of the way from 60
    // to 180, which is 156.
    assert_eq!(
        ben["tickets"]["first_response"],
        json!({"median_minutes": 60.0, "p90_minutes": 156.0, "count": 3})
    );
    // Resolutions of T1, T4 and G3: 2880, 1440 and 4320 minutes. The median is 2880; the 90th percentile lies 0.8 of the way from
    // 2880 to 4320, which is 4032.
    assert_eq!(
        ben["tickets"]["resolution"],
        json!({"median_minutes": 2880.0, "p90_minutes": 4032.0, "count": 3})
    );

    // Client Globex: 60 minutes of Ana's E4, billable, one person. Its tasks are GLX-1 (open and overdue) and GLX-2 (canceled).
    // Its tickets are G1 (in progress), G2 (rejected) and G3 (resolved in the range).
    let globex = summary_with(&app, &ana, &format!("&client_id={}", f.globex)).await;
    assert_eq!(globex["team_minutes"], 60);
    assert_eq!(globex["billable_minutes"], 60);
    assert_eq!(globex["people_with_time"], 1);
    assert_eq!(
        globex["tasks"],
        json!({
            "open_mine": 1, "open_all": 1,
            "overdue_mine": 1, "overdue_all": 1,
            "completed_mine": 1, "completed_all": 0
        })
    );
    assert_eq!(
        globex["tickets"]["open_by_status"],
        json!([
            {"status": "new", "count": 0},
            {"status": "triaged", "count": 0},
            {"status": "in_progress", "count": 1},
            {"status": "waiting_client", "count": 0}
        ])
    );
    assert_eq!(globex["tickets"]["created"], 3);
    assert_eq!(globex["tickets"]["resolved"], 1);
    // First replies of G1, G2 and G3: 720, 4320 and 60 minutes. The median is 720; the 90th percentile lies 0.8 of the way from 720
    // to 4320, which is 3600.
    assert_eq!(
        globex["tickets"]["first_response"],
        json!({"median_minutes": 720.0, "p90_minutes": 3600.0, "count": 3})
    );
    assert_eq!(
        globex["tickets"]["resolution"],
        json!({"median_minutes": 4320.0, "p90_minutes": 4320.0, "count": 1})
    );

    // Project WEB with person Ana: 181 minutes (E1, E2 and E8: 135, 45 and 1), all billable, one person. Her WEB task WEB-1 was
    // completed in the range and no WEB task of hers is open. Her WEB ticket is T2, which waits for the client.
    let both = summary_with(&app, &ana, &format!("&project=WEB&user_id={}", f.ana)).await;
    assert_eq!(both["team_minutes"], 181);
    assert_eq!(both["billable_minutes"], 181);
    assert_eq!(both["people_with_time"], 1);
    assert_eq!(
        both["tasks"],
        json!({
            "open_mine": 1, "open_all": 0,
            "overdue_mine": 1, "overdue_all": 0,
            "completed_mine": 1, "completed_all": 1
        })
    );
    assert_eq!(
        both["tickets"]["open_by_status"],
        json!([
            {"status": "new", "count": 0},
            {"status": "triaged", "count": 0},
            {"status": "in_progress", "count": 0},
            {"status": "waiting_client", "count": 1}
        ])
    );
    assert_eq!(both["tickets"]["created"], 1);
    assert_eq!(both["tickets"]["resolved"], 0);
    assert_eq!(
        both["tickets"]["first_response"],
        json!({"median_minutes": 120.0, "p90_minutes": 120.0, "count": 1})
    );
    assert_eq!(
        both["tickets"]["resolution"],
        json!({"median_minutes": null, "p90_minutes": null, "count": 0})
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_filters_leave_the_callers_own_figures_and_the_unread_count_as_they_are(
    pool: sqlx::PgPool,
) {
    let f = fixture::standard(&pool).await;
    let app = common::app(pool.clone());
    let ana = fixture::session(&pool, f.ana).await;
    let plain = summary_with(&app, &ana, "").await;
    assert_eq!(plain["tickets"]["unread_for_me"], 6);
    for filters in [
        "&project=WEB".to_owned(),
        format!("&client_id={}", f.globex),
        format!("&user_id={}", f.ben),
        "&project=ZZZ".to_owned(),
    ] {
        let filtered = summary_with(&app, &ana, &filters).await;
        // The day, the week, the caller's minutes, the caller's own tasks and the unread count do not move with the filters, and
        // neither does the consent count, which is counted without them.
        for field in [
            "today",
            "week_from",
            "week_to",
            "my_minutes_today",
            "my_minutes_this_week",
            "excluded_clients",
        ] {
            assert_eq!(filtered[field], plain[field], "{filters}: {field}");
        }
        for field in ["open_mine", "overdue_mine", "completed_mine"] {
            assert_eq!(
                filtered["tasks"][field], plain["tasks"][field],
                "{filters}: {field}"
            );
        }
        assert_eq!(
            filtered["tickets"]["unread_for_me"], plain["tickets"]["unread_for_me"],
            "{filters}"
        );
        assert_eq!(filtered["from"], "2026-11-02", "{filters}");
    }

    // A personal token sees no ticket of Globex, which gave no consent, though the filter asks for it. The team's time and tasks
    // are not limited by consent, and the count of excluded clients does not follow the filter.
    let token = fixture::token(&pool, f.ana).await;
    let refused = summary_with(&app, &token, &format!("&client_id={}", f.globex)).await;
    assert_eq!(refused["team_minutes"], 60);
    assert_eq!(refused["tasks"]["open_all"], 1);
    assert_eq!(refused["tickets"]["created"], 0);
    assert_eq!(refused["tickets"]["resolved"], 0);
    assert_eq!(
        refused["tickets"]["open_by_status"],
        json!([
            {"status": "new", "count": 0},
            {"status": "triaged", "count": 0},
            {"status": "in_progress", "count": 0},
            {"status": "waiting_client", "count": 0}
        ])
    );
    assert_eq!(
        refused["tickets"]["first_response"],
        json!({"median_minutes": null, "p90_minutes": null, "count": 0})
    );
    assert_eq!(refused["excluded_clients"], 1);
}

#[sqlx::test(migrations = "./migrations")]
async fn an_unknown_summary_filter_matches_nothing_as_the_time_report_does(pool: sqlx::PgPool) {
    let f = fixture::standard(&pool).await;
    let app = common::app(pool.clone());
    let ana = fixture::session(&pool, f.ana).await;
    // A well-formed project key and ids that name nothing are no error: they match no row, as they do on the time report.
    for filters in [
        "&project=ZZZ".to_owned(),
        format!("&client_id={}", NOBODY),
        format!("&user_id={}", NOBODY),
    ] {
        let summary = summary_with(&app, &ana, &filters).await;
        let time = json_of(
            &app,
            &ana,
            &format!("/api/v1/reports/time?{RANGE}{filters}"),
        )
        .await;
        assert_eq!(
            time["totals"],
            json!({"minutes": 0, "billable_minutes": 0, "entries": 0}),
            "{filters}"
        );
        assert_eq!(summary["team_minutes"], 0, "{filters}");
        assert_eq!(summary["billable_minutes"], 0, "{filters}");
        assert_eq!(summary["people_with_time"], 0, "{filters}");
        assert_eq!(summary["tasks"]["open_all"], 0, "{filters}");
        assert_eq!(summary["tasks"]["overdue_all"], 0, "{filters}");
        assert_eq!(summary["tasks"]["completed_all"], 0, "{filters}");
        assert_eq!(summary["tickets"]["created"], 0, "{filters}");
        assert_eq!(summary["tickets"]["resolved"], 0, "{filters}");
        assert_eq!(
            summary["tickets"]["first_response"]["count"], 0,
            "{filters}"
        );
        assert_eq!(summary["tickets"]["resolution"]["count"], 0, "{filters}");
        assert_eq!(
            summary["tickets"]["unread_for_me"], 6,
            "{filters}: the caller's own count stays"
        );
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn the_summary_agrees_with_the_time_task_and_ticket_reports_under_the_same_filters(
    pool: sqlx::PgPool,
) {
    let f = fixture::standard(&pool).await;
    let app = common::app(pool.clone());
    let ana = fixture::session(&pool, f.ana).await;
    // The team's minutes of the summary are the totals of the time report, for the same filters.
    for filters in [
        "&project=WEB".to_owned(),
        format!("&client_id={}", f.globex),
        format!("&user_id={}", f.ben),
        format!("&project=WEB&user_id={}", f.ana),
    ] {
        let summary = summary_with(&app, &ana, &filters).await;
        let time = json_of(
            &app,
            &ana,
            &format!("/api/v1/reports/time?{RANGE}{filters}"),
        )
        .await;
        assert_eq!(
            summary["team_minutes"], time["totals"]["minutes"],
            "{filters}"
        );
        assert_eq!(
            summary["billable_minutes"], time["totals"]["billable_minutes"],
            "{filters}"
        );
    }
    // The open and overdue tasks of a project are the task report's counts of that project.
    let summary = summary_with(&app, &ana, "&project=WEB").await;
    let tasks = json_of(
        &app,
        &ana,
        &format!("/api/v1/reports/tasks?{RANGE}&project=WEB"),
    )
    .await;
    let open: i64 = tasks["by_status"]
        .as_array()
        .expect("a list")
        .iter()
        .filter(|row| !matches!(row["status"].as_str(), Some("done") | Some("canceled")))
        .map(|row| row["count"].as_i64().expect("a count"))
        .sum();
    assert_eq!(summary["tasks"]["open_all"], open);
    assert_eq!(summary["tasks"]["overdue_all"], tasks["overdue_total"]);
    // The tickets of a client are the ticket report's figures of that client, for the same range.
    let globex = summary_with(&app, &ana, &format!("&client_id={}", f.globex)).await;
    let report = json_of(
        &app,
        &ana,
        &format!("/api/v1/reports/tickets?{RANGE}&client_id={}", f.globex),
    )
    .await;
    assert_eq!(
        globex["tickets"]["first_response"],
        report["first_response"]
    );
    assert_eq!(globex["tickets"]["resolution"], report["resolution"]);
    let created: i64 = report["per_week"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|week| week["created"].as_i64().expect("a count"))
        .sum();
    assert_eq!(globex["tickets"]["created"], created);
}

#[sqlx::test(migrations = "./migrations")]
async fn the_time_report_by_day_fills_every_day_and_counts_the_hand_table(pool: sqlx::PgPool) {
    let f = fixture::standard(&pool).await;
    let app = common::app(pool.clone());
    let ana = fixture::session(&pool, f.ana).await;
    let body = json_of(
        &app,
        &ana,
        &format!("/api/v1/reports/time?{RANGE}&group_by=day"),
    )
    .await;
    assert_eq!(body["group_by"], "day");
    assert_eq!(body["split_by"], Value::Null);
    assert_eq!(
        body["rows"],
        Value::Array(fixture_days()),
        "every day of the range, zero where there is no entry"
    );
    assert_eq!(
        body["totals"],
        json!({"minutes": 871, "billable_minutes": 721, "entries": 12})
    );
    assert_eq!(body["truncated"], false);
}

#[sqlx::test(migrations = "./migrations")]
async fn the_time_report_by_week_fills_every_week_of_the_range(pool: sqlx::PgPool) {
    let f = fixture::standard(&pool).await;
    let app = common::app(pool.clone());
    let ana = fixture::session(&pool, f.ana).await;
    // 2026-10-26 is a Monday with no entries: its week is zero-filled. The range starts on Monday 10-26 and holds three weeks.
    let body = json_of(
        &app,
        &ana,
        "/api/v1/reports/time?from=2026-10-26&to=2026-11-15&group_by=week",
    )
    .await;
    assert_eq!(
        body["rows"],
        json!([
            period_row("2026-10-26", 0, 0, 0),
            period_row("2026-11-02", 765, 615, 9),
            period_row("2026-11-09", 106, 106, 3)
        ])
    );
    assert_eq!(
        body["totals"],
        json!({"minutes": 871, "billable_minutes": 721, "entries": 12})
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_time_report_lists_people_projects_clients_and_tasks_largest_first(pool: sqlx::PgPool) {
    let f = fixture::standard(&pool).await;
    let app = common::app(pool.clone());
    let ana = fixture::session(&pool, f.ana).await;

    let users = json_of(
        &app,
        &ana,
        &format!("/api/v1/reports/time?{RANGE}&group_by=user"),
    )
    .await;
    assert_eq!(
        users["rows"],
        json!([
            named_row(&f.ben.to_string(), "Ben Member", 510, 480, 6),
            named_row(&f.ana.to_string(), "Ana Admin", 361, 241, 6)
        ])
    );

    let projects = json_of(
        &app,
        &ana,
        &format!("/api/v1/reports/time?{RANGE}&group_by=project"),
    )
    .await;
    assert_eq!(
        projects["rows"],
        json!([
            named_row("WEB", "Acme website", 571, 541, 7),
            named_row("INT", "Internal work", 240, 120, 4),
            named_row("GLX", "Globex integration", 60, 60, 1)
        ])
    );

    // An internal entry has no client: its key is `none` and its label `Internal`.
    let clients = json_of(
        &app,
        &ana,
        &format!("/api/v1/reports/time?{RANGE}&group_by=client"),
    )
    .await;
    assert_eq!(
        clients["rows"],
        json!([
            named_row(&f.acme.to_string(), "Acme", 571, 541, 7),
            named_row("none", "Internal", 240, 120, 4),
            named_row(&f.globex.to_string(), "Globex", 60, 60, 1)
        ])
    );

    // Equal minutes are ordered by key: INT-1 before WEB-4, and GLX-1 before WEB-3.
    let tasks = json_of(
        &app,
        &ana,
        &format!("/api/v1/reports/time?{RANGE}&group_by=task"),
    )
    .await;
    assert_eq!(
        tasks["rows"],
        json!([
            named_row("INT-1", "Backup review", 240, 120, 4),
            named_row("WEB-4", "Migrate posts", 240, 240, 1),
            named_row("WEB-1", "Set up staging", 181, 181, 3),
            named_row("WEB-2", "Fix the form", 90, 60, 2),
            named_row("GLX-1", "Export fix", 60, 60, 1),
            named_row("WEB-3", "Write copy", 60, 60, 1)
        ])
    );
    assert_eq!(tasks["truncated"], false);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_split_report_lists_each_split_key_inside_its_day_and_fills_empty_days(
    pool: sqlx::PgPool,
) {
    let f = fixture::standard(&pool).await;
    let app = common::app(pool.clone());
    let ana = fixture::session(&pool, f.ana).await;

    // Week A split by project. Day 11-06 has two projects, GLX (60) and INT (75), and they keep the order of their keys.
    let body = json_of(
        &app,
        &ana,
        "/api/v1/reports/time?from=2026-11-02&to=2026-11-08&group_by=day&split_by=project",
    )
    .await;
    assert_eq!(body["split_by"], "project");
    assert_eq!(
        body["rows"],
        json!([
            split_row("2026-11-02", "WEB", "Acme website", 195, 195, 2),
            split_row("2026-11-03", "WEB", "Acme website", 45, 45, 1),
            split_row("2026-11-04", "WEB", "Acme website", 240, 240, 1),
            split_row("2026-11-05", "INT", "Internal work", 90, 0, 1),
            split_row("2026-11-06", "GLX", "Globex integration", 60, 60, 1),
            split_row("2026-11-06", "INT", "Internal work", 75, 75, 1),
            split_row("2026-11-07", "WEB", "Acme website", 30, 0, 1),
            split_row("2026-11-08", "INT", "Internal work", 30, 0, 1)
        ])
    );
    assert_eq!(
        body["totals"],
        json!({"minutes": 765, "billable_minutes": 615, "entries": 9})
    );

    // Week B has a day with no entry on each of 11-11 to 11-14: each keeps one row, with no split and no minutes.
    let body = json_of(
        &app,
        &ana,
        "/api/v1/reports/time?from=2026-11-09&to=2026-11-15&group_by=day&split_by=project",
    )
    .await;
    assert_eq!(
        body["rows"],
        json!([
            split_row("2026-11-09", "WEB", "Acme website", 60, 60, 1),
            split_row("2026-11-10", "WEB", "Acme website", 1, 1, 1),
            period_row("2026-11-11", 0, 0, 0),
            period_row("2026-11-12", 0, 0, 0),
            period_row("2026-11-13", 0, 0, 0),
            period_row("2026-11-14", 0, 0, 0),
            split_row("2026-11-15", "INT", "Internal work", 45, 45, 1)
        ])
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_filters_combine_and_bound_the_counted_entries(pool: sqlx::PgPool) {
    let f = fixture::standard(&pool).await;
    let app = common::app(pool.clone());
    let ana = fixture::session(&pool, f.ana).await;
    let total = |uri: String| {
        let app = app.clone();
        let ana = ana.clone();
        async move {
            let body = json_of(&app, &ana, &uri).await;
            body["totals"].clone()
        }
    };
    let ben = f.ben;
    assert_eq!(
        total(format!("/api/v1/reports/time?{RANGE}&user_id={ben}")).await,
        json!({"minutes": 510, "billable_minutes": 480, "entries": 6})
    );
    assert_eq!(
        total(format!("/api/v1/reports/time?{RANGE}&billable=false")).await,
        json!({"minutes": 150, "billable_minutes": 0, "entries": 3})
    );
    assert_eq!(
        total(format!("/api/v1/reports/time?{RANGE}&billable=true")).await,
        json!({"minutes": 721, "billable_minutes": 721, "entries": 9})
    );
    assert_eq!(
        total(format!(
            "/api/v1/reports/time?{RANGE}&project=int&billable=true"
        ))
        .await,
        json!({"minutes": 120, "billable_minutes": 120, "entries": 2})
    );
    assert_eq!(
        total(format!("/api/v1/reports/time?{RANGE}&client_id={}", f.acme)).await,
        json!({"minutes": 571, "billable_minutes": 541, "entries": 7})
    );
    assert_eq!(
        total(format!(
            "/api/v1/reports/time?{RANGE}&client_id={}",
            f.globex
        ))
        .await,
        json!({"minutes": 60, "billable_minutes": 60, "entries": 1})
    );
    assert_eq!(
        total(format!(
            "/api/v1/reports/time?{RANGE}&user_id={}&billable=false",
            f.ana
        ))
        .await,
        json!({"minutes": 120, "billable_minutes": 0, "entries": 2})
    );
    // An internal entry matches no client.
    assert_eq!(
        total(format!(
            "/api/v1/reports/time?{RANGE}&client_id={}&project=INT",
            f.acme
        ))
        .await,
        json!({"minutes": 0, "billable_minutes": 0, "entries": 0})
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_ranges_place_entries_on_their_work_date_and_skip_deleted_and_running_ones(
    pool: sqlx::PgPool,
) {
    let f = fixture::standard(&pool).await;
    let app = common::app(pool.clone());
    let ana = fixture::session(&pool, f.ana).await;
    let totals = |from: &str, to: &str| {
        let uri = format!("/api/v1/reports/time?from={from}&to={to}");
        let app = app.clone();
        let ana = ana.clone();
        async move { json_of(&app, &ana, &uri).await["totals"].clone() }
    };
    // E2 started at 2026-11-04 05:30 UTC, which is 11-03 23:30 in Costa Rica. It is a 11-03 entry: the 11-04 range has only
    // Ben's 240 minutes.
    assert_eq!(
        totals("2026-11-04", "2026-11-04").await,
        json!({"minutes": 240, "billable_minutes": 240, "entries": 1})
    );
    assert_eq!(
        totals("2026-11-03", "2026-11-03").await,
        json!({"minutes": 45, "billable_minutes": 45, "entries": 1}),
        "the deleted 100-minute entry of 11-03 is not counted"
    );
    // B1 started at 2026-11-01 10:30 UTC, which is 11-02 00:30 in Kiritimati: it is not on 11-01.
    assert_eq!(
        totals("2026-11-01", "2026-11-01").await,
        json!({"minutes": 0, "billable_minutes": 0, "entries": 0})
    );
    // The deleted 120-minute entry of 11-06 is not counted; the other two are.
    assert_eq!(
        totals("2026-11-06", "2026-11-06").await,
        json!({"minutes": 135, "billable_minutes": 135, "entries": 2})
    );
    // The running timer of 11-12 is not counted.
    assert_eq!(
        totals("2026-11-12", "2026-11-12").await,
        json!({"minutes": 0, "billable_minutes": 0, "entries": 0})
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_time_csv_has_a_bom_crlf_the_caller_language_and_the_formula_guard(pool: sqlx::PgPool) {
    let f = fixture::standard(&pool).await;
    let app = common::app(pool.clone());
    let ana = fixture::session(&pool, f.ana).await;
    let reply = get(
        &app,
        &ana,
        "/api/v1/reports/time.csv?from=2026-11-02&to=2026-11-08",
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    assert_eq!(
        reply.header(axum::http::header::CONTENT_TYPE).as_deref(),
        Some("text/csv; charset=utf-8")
    );
    assert_eq!(
        reply
            .header(axum::http::header::CONTENT_DISPOSITION)
            .as_deref(),
        Some("attachment; filename=\"time-report-2026-11-02-2026-11-08.csv\"")
    );
    assert_eq!(
        reply.header(axum::http::header::CACHE_CONTROL).as_deref(),
        Some("private, no-store")
    );
    // The order is the date and then the start instant. Each formula-like cell has a quote in front; a cell with a comma or a
    // quote or a line break is quoted, and its quotes are doubled. The client of an internal entry is empty.
    let expected = "\u{feff}\
Fecha,Persona,Cliente,Proyecto,Tarea,Título de la tarea,Minutos,Facturable,Nota\r\n\
2026-11-02,Ben Member,Acme,WEB,WEB-2,Fix the form,60,sí,\"Call, then \"\"write\"\"\"\r\n\
2026-11-02,Ana Admin,Acme,WEB,WEB-1,Set up staging,135,sí,Kick-off\r\n\
2026-11-03,Ana Admin,Acme,WEB,WEB-1,Set up staging,45,sí,\r\n\
2026-11-04,Ben Member,Acme,WEB,WEB-4,Migrate posts,240,sí,'+ 240 min\r\n\
2026-11-05,Ana Admin,,INT,INT-1,Backup review,90,no,Planning; weekly\r\n\
2026-11-06,Ben Member,,INT,INT-1,Backup review,75,sí,\r\n\
2026-11-06,Ana Admin,Globex,GLX,GLX-1,Export fix,60,sí,'=1+1\r\n\
2026-11-07,Ben Member,Acme,WEB,WEB-2,Fix the form,30,no,\"'-x\nsecond\"\r\n\
2026-11-08,Ana Admin,,INT,INT-1,Backup review,30,no,'@team review\r\n";
    assert_eq!(reply.text(), expected);
}

#[sqlx::test(migrations = "./migrations")]
async fn the_semicolon_separator_quotes_the_cells_that_hold_it(pool: sqlx::PgPool) {
    let f = fixture::standard(&pool).await;
    let app = common::app(pool.clone());
    let ana = fixture::session(&pool, f.ana).await;
    let reply = get(
        &app,
        &ana,
        "/api/v1/reports/time.csv?from=2026-11-05&to=2026-11-05&separator=semicolon",
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    assert_eq!(
        reply.text(),
        "\u{feff}Fecha;Persona;Cliente;Proyecto;Tarea;Título de la tarea;Minutos;Facturable;Nota\r\n\
2026-11-05;Ana Admin;;INT;INT-1;Backup review;90;no;\"Planning; weekly\"\r\n"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_task_report_counts_the_fixture_by_status_week_overdue_and_estimate(
    pool: sqlx::PgPool,
) {
    let f = fixture::standard(&pool).await;
    let app = common::app(pool.clone());
    let ana = fixture::session(&pool, f.ana).await;
    let body = json_of(&app, &ana, &format!("/api/v1/reports/tasks?{RANGE}")).await;
    // Tasks now: backlog INT-2, todo WEB-3, in progress WEB-2, in review GLX-1, done WEB-1, WEB-4 and INT-1, canceled GLX-2.
    assert_eq!(
        body["by_status"],
        json!([
            {"status": "backlog", "count": 1},
            {"status": "todo", "count": 1},
            {"status": "in_progress", "count": 1},
            {"status": "in_review", "count": 1},
            {"status": "done", "count": 3},
            {"status": "canceled", "count": 1}
        ])
    );
    // Week A: WEB-2 (11-02), INT-1 (11-04) and GLX-1 (11-06) were created; WEB-1 (11-03) and INT-1 (11-05) were completed.
    // Week B: WEB-3 (11-09) and INT-2 (11-11) were created.
    assert_eq!(
        body["per_week"],
        json!([
            {"week": "2026-11-02", "created": 3, "completed": 2},
            {"week": "2026-11-09", "created": 2, "completed": 0}
        ])
    );
    // Overdue: GLX-1 (due 11-03) and WEB-2 (due 11-05), the most overdue first. WEB-3 is due in 2099.
    assert_eq!(body["overdue_total"], 2);
    let overdue = body["overdue"].as_array().expect("a list");
    assert_eq!(overdue.len(), 2);
    assert_eq!(overdue[0]["key"], "GLX-1");
    assert_eq!(overdue[0]["title"], "Export fix");
    assert_eq!(overdue[0]["project_key"], "GLX");
    assert_eq!(overdue[0]["status"], "in_review");
    assert_eq!(overdue[0]["assignee_name"], "Ana Admin");
    assert_eq!(overdue[0]["due_date"], "2026-11-03");
    assert_eq!(overdue[1]["key"], "WEB-2");
    assert_eq!(overdue[1]["assignee_name"], "Ben Member");
    assert_eq!(overdue[1]["due_date"], "2026-11-05");
    // The days overdue count from the caller's today, which follows the clock: they are checked in the clock tests.
    // Over the estimate: INT-1 (60 estimated, 240 logged: 180 over) and WEB-1 (120 estimated, 181 logged: 61 over). WEB-4
    // was completed before the range.
    assert_eq!(
        body["over_estimate"],
        json!([
            {"key": "INT-1", "title": "Backup review", "project_key": "INT", "estimate_minutes": 60, "logged_minutes": 240, "overrun_minutes": 180},
            {"key": "WEB-1", "title": "Set up staging", "project_key": "WEB", "estimate_minutes": 120, "logged_minutes": 181, "overrun_minutes": 61}
        ])
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_task_report_filters_by_project_and_places_edges_by_the_range(pool: sqlx::PgPool) {
    let f = fixture::standard(&pool).await;
    let app = common::app(pool.clone());
    let ana = fixture::session(&pool, f.ana).await;
    let body = json_of(
        &app,
        &ana,
        &format!("/api/v1/reports/tasks?{RANGE}&project=WEB"),
    )
    .await;
    assert_eq!(
        body["by_status"],
        json!([
            {"status": "backlog", "count": 0},
            {"status": "todo", "count": 1},
            {"status": "in_progress", "count": 1},
            {"status": "in_review", "count": 0},
            {"status": "done", "count": 2},
            {"status": "canceled", "count": 0}
        ])
    );
    assert_eq!(
        body["per_week"],
        json!([
            {"week": "2026-11-02", "created": 1, "completed": 1},
            {"week": "2026-11-09", "created": 1, "completed": 0}
        ])
    );
    assert_eq!(body["overdue_total"], 1);
    assert_eq!(body["over_estimate"].as_array().map(Vec::len), Some(1));

    // From 11-04 the Monday of week A is partly outside the range: WEB-2 (created 11-02) and WEB-1 (completed 11-03) are not
    // counted, and INT-1 (created 11-04, completed 11-05) and GLX-1 (created 11-06) are counted.
    let edges = json_of(
        &app,
        &ana,
        "/api/v1/reports/tasks?from=2026-11-04&to=2026-11-15",
    )
    .await;
    assert_eq!(
        edges["per_week"],
        json!([
            {"week": "2026-11-02", "created": 2, "completed": 1},
            {"week": "2026-11-09", "created": 2, "completed": 0}
        ])
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_ticket_report_for_a_session_counts_every_client(pool: sqlx::PgPool) {
    let f = fixture::standard(&pool).await;
    let app = common::app(pool.clone());
    let ana = fixture::session(&pool, f.ana).await;
    let body = json_of(&app, &ana, &format!("/api/v1/reports/tickets?{RANGE}")).await;
    assert_eq!(body["excluded_clients"], 0);
    assert_eq!(
        body["by_status"],
        json!([
            {"status": "new", "count": 2},
            {"status": "triaged", "count": 0},
            {"status": "in_progress", "count": 1},
            {"status": "waiting_client", "count": 1},
            {"status": "resolved", "count": 2},
            {"status": "closed", "count": 1},
            {"status": "rejected", "count": 1}
        ])
    );
    assert_eq!(
        body["by_kind"],
        json!([
            {"kind": "bug", "count": 4},
            {"kind": "improvement", "count": 2},
            {"kind": "question", "count": 2}
        ])
    );
    assert_eq!(
        body["by_priority"],
        json!([
            {"priority": "low", "count": 3},
            {"priority": "medium", "count": 2},
            {"priority": "high", "count": 2},
            {"priority": "urgent", "count": 1}
        ])
    );
    assert_eq!(
        body["per_week"],
        json!([
            {"week": "2026-11-02", "created": 6, "resolved": 2},
            {"week": "2026-11-09", "created": 2, "resolved": 1}
        ])
    );
    assert_eq!(
        body["first_response"],
        json!({"median_minutes": 150.0, "p90_minutes": 2520.0, "count": 6})
    );
    assert_eq!(
        body["resolution"],
        json!({"median_minutes": 2880.0, "p90_minutes": 4032.0, "count": 3})
    );
    assert_eq!(
        body["top_clients"],
        json!([
            {"client_id": f.acme, "client_name": "Acme", "tickets": 5},
            {"client_id": f.globex, "client_name": "Globex", "tickets": 3}
        ])
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_ticket_report_for_a_personal_token_counts_only_clients_with_consent(
    pool: sqlx::PgPool,
) {
    let f = fixture::standard(&pool).await;
    let app = common::app(pool.clone());
    let token = fixture::token(&pool, f.ana).await;
    let body = json_of(&app, &token, &format!("/api/v1/reports/tickets?{RANGE}")).await;
    assert_eq!(body["excluded_clients"], 1);
    assert_eq!(
        body["by_status"],
        json!([
            {"status": "new", "count": 2},
            {"status": "triaged", "count": 0},
            {"status": "in_progress", "count": 0},
            {"status": "waiting_client", "count": 1},
            {"status": "resolved", "count": 1},
            {"status": "closed", "count": 1},
            {"status": "rejected", "count": 0}
        ])
    );
    assert_eq!(
        body["by_kind"],
        json!([
            {"kind": "bug", "count": 3},
            {"kind": "improvement", "count": 1},
            {"kind": "question", "count": 1}
        ])
    );
    assert_eq!(
        body["per_week"],
        json!([
            {"week": "2026-11-02", "created": 4, "resolved": 2},
            {"week": "2026-11-09", "created": 1, "resolved": 0}
        ])
    );
    assert_eq!(
        body["first_response"],
        json!({"median_minutes": 120.0, "p90_minutes": 168.0, "count": 3})
    );
    assert_eq!(
        body["resolution"],
        json!({"median_minutes": 2160.0, "p90_minutes": 2736.0, "count": 2})
    );
    assert_eq!(
        body["top_clients"],
        json!([{"client_id": f.acme, "client_name": "Acme", "tickets": 5}])
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_ticket_report_places_weeks_by_the_range_edges_and_by_the_callers_zone(
    pool: sqlx::PgPool,
) {
    let f = fixture::standard(&pool).await;
    let app = common::app(pool.clone());
    let ana = fixture::session(&pool, f.ana).await;
    let ben = fixture::session(&pool, f.ben).await;

    // From 11-04, the Monday of week A is outside the range: T1 (11-02) and G1 (11-02) and T2 (11-03) are not counted.
    let edges = json_of(
        &app,
        &ana,
        "/api/v1/reports/tickets?from=2026-11-04&to=2026-11-15",
    )
    .await;
    assert_eq!(
        edges["per_week"],
        json!([
            {"week": "2026-11-02", "created": 3, "resolved": 2},
            {"week": "2026-11-09", "created": 2, "resolved": 1}
        ])
    );

    // The single day 11-03. T2 was created at 18:00 UTC, which is 12:00 in Costa Rica (11-03) and 08:00 on 11-04 in Kiritimati.
    // G1 was created at 21:00 UTC on 11-02, which is 11-03 at 11:00 in Kiritimati.
    let for_ana = json_of(
        &app,
        &ana,
        "/api/v1/reports/tickets?from=2026-11-03&to=2026-11-03",
    )
    .await;
    assert_eq!(
        for_ana["per_week"],
        json!([{"week": "2026-11-02", "created": 1, "resolved": 0}])
    );
    assert_eq!(
        for_ana["top_clients"],
        json!([{"client_id": f.acme, "client_name": "Acme", "tickets": 1}])
    );
    // For Ben, T1 (created 11-02 15:00 UTC) is on 11-03 at 05:00 in Kiritimati, next to G1: two tickets, one of each client.
    let for_ben = json_of(
        &app,
        &ben,
        "/api/v1/reports/tickets?from=2026-11-03&to=2026-11-03",
    )
    .await;
    assert_eq!(
        for_ben["per_week"],
        json!([{"week": "2026-11-02", "created": 2, "resolved": 0}])
    );
    assert_eq!(
        for_ben["top_clients"],
        json!([
            {"client_id": f.acme, "client_name": "Acme", "tickets": 1},
            {"client_id": f.globex, "client_name": "Globex", "tickets": 1}
        ])
    );

    // The tasks follow the same zone rule: WEB-1 was completed at 18:00 UTC on 11-03. Ana completes it on 11-03; for Ben it is
    // 11-04 at 08:00 in Kiritimati, so Ben's report of 11-03 has no completion.
    let tasks_ana = json_of(
        &app,
        &ana,
        "/api/v1/reports/tasks?from=2026-11-03&to=2026-11-03",
    )
    .await;
    assert_eq!(
        tasks_ana["per_week"],
        json!([{"week": "2026-11-02", "created": 0, "completed": 1}])
    );
    let tasks_ben = json_of(
        &app,
        &ben,
        "/api/v1/reports/tasks?from=2026-11-03&to=2026-11-03",
    )
    .await;
    assert_eq!(
        tasks_ben["per_week"],
        json!([{"week": "2026-11-02", "created": 1, "completed": 0}])
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_ticket_report_filters_by_client(pool: sqlx::PgPool) {
    let f = fixture::standard(&pool).await;
    let app = common::app(pool.clone());
    let ana = fixture::session(&pool, f.ana).await;
    let body = json_of(
        &app,
        &ana,
        &format!("/api/v1/reports/tickets?{RANGE}&client_id={}", f.globex),
    )
    .await;
    assert_eq!(
        body["by_status"],
        json!([
            {"status": "new", "count": 0},
            {"status": "triaged", "count": 0},
            {"status": "in_progress", "count": 1},
            {"status": "waiting_client", "count": 0},
            {"status": "resolved", "count": 1},
            {"status": "closed", "count": 0},
            {"status": "rejected", "count": 1}
        ])
    );
    assert_eq!(
        body["top_clients"],
        json!([{"client_id": f.globex, "client_name": "Globex", "tickets": 3}])
    );
    assert_eq!(
        body["resolution"],
        json!({"median_minutes": 4320.0, "p90_minutes": 4320.0, "count": 1})
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_portal_summary_counts_the_clients_own_tickets(pool: sqlx::PgPool) {
    let f = fixture::standard(&pool).await;
    let app = common::app(pool.clone());
    let acme_user = fixture::session(&pool, f.acme_user).await;
    let body = json_of(&app, &acme_user, "/api/v1/portal/summary").await;
    // Acme's five tickets: new 2 (T3, T5), waiting for the client 1 (T2), resolved 1 (T1), closed 1 (T4). Globex's are not here.
    assert_eq!(
        body["by_status"],
        json!([
            {"status": "new", "count": 2},
            {"status": "triaged", "count": 0},
            {"status": "in_progress", "count": 0},
            {"status": "waiting_client", "count": 1},
            {"status": "resolved", "count": 1},
            {"status": "closed", "count": 1},
            {"status": "rejected", "count": 0}
        ])
    );
    assert_eq!(body["open"], 3);
    assert_eq!(body["waiting_on_client"], 1);
    // T1, T2 and T3 were updated 1, 2 and 3 days ago; T4 and T5 long before the last week.
    assert_eq!(body["updated_recently"], 3);
    assert_eq!(body["recent_days"], 7);
    // T1 has a public reply that came after the user's read mark, and T2 was never opened by this user.
    assert_eq!(body["unread"], 2);

    let globex_user = fixture::session(&pool, f.globex_user).await;
    let body = json_of(&app, &globex_user, "/api/v1/portal/summary").await;
    assert_eq!(body["open"], 1);
    assert_eq!(body["updated_recently"], 2);
    assert_eq!(body["unread"], 0);
}

#[sqlx::test(migrations = "./migrations")]
async fn the_default_range_is_the_current_week_in_the_callers_zone(pool: sqlx::PgPool) {
    let f = fixture::standard(&pool).await;
    let app = common::app(pool.clone());
    let ana = fixture::session(&pool, f.ana).await;
    // The caller's today, in Costa Rica, and the Monday of its week: the range runs from that Monday to the Sunday.
    let today = Utc::now()
        .with_timezone(&chrono_tz::America::Costa_Rica)
        .date_naive();
    let monday = today - Duration::days(i64::from(today.weekday().num_days_from_monday()));
    let sunday = monday + Duration::days(6);
    let body = json_of(&app, &ana, "/api/v1/reports/time").await;
    assert_eq!(body["from"], monday.to_string());
    assert_eq!(body["to"], sunday.to_string());
    assert_eq!(body["group_by"], "day");
    assert_eq!(body["rows"].as_array().map(Vec::len), Some(7));
    let summary = json_of(&app, &ana, "/api/v1/reports/summary").await;
    assert_eq!(summary["from"], monday.to_string());
    assert_eq!(summary["to"], sunday.to_string());
}

#[sqlx::test(migrations = "./migrations")]
async fn bad_queries_name_their_field(pool: sqlx::PgPool) {
    let f = fixture::standard(&pool).await;
    let app = common::app(pool.clone());
    let ana = fixture::session(&pool, f.ana).await;
    let refused = |uri: &str, field: &str| {
        let app = app.clone();
        let ana = ana.clone();
        let uri = uri.to_owned();
        let field = field.to_owned();
        async move {
            let reply = get(&app, &ana, &uri).await;
            assert_eq!(
                reply.status,
                StatusCode::UNPROCESSABLE_ENTITY,
                "{uri}: {}",
                reply.text()
            );
            assert_eq!(reply.json()["error"]["code"], "validation", "{uri}");
            assert!(
                reply.json()["error"]["fields"].get(&field).is_some(),
                "{uri} names {field}: {}",
                reply.text()
            );
        }
    };
    refused("/api/v1/reports/time?group_by=weekly", "group_by").await;
    refused(
        "/api/v1/reports/time?group_by=day&split_by=task;drop",
        "split_by",
    )
    .await;
    refused("/api/v1/reports/time?project=1X", "project").await;
    refused("/api/v1/reports/time?client_id=not-a-client", "client_id").await;
    refused("/api/v1/reports/time?user_id=me", "user_id").await;
    refused("/api/v1/reports/time?from=2026-11-10&to=2026-11-09", "to").await;
    refused("/api/v1/reports/time?from=2028-01-01&to=2029-01-01", "to").await;
    refused("/api/v1/reports/time?from=1999-12-31&to=2000-01-02", "from").await;
    refused("/api/v1/reports/tickets?client_id=zero", "client_id").await;
    refused("/api/v1/reports/summary?project=1X", "project").await;
    refused(
        "/api/v1/reports/summary?client_id=not-a-client",
        "client_id",
    )
    .await;
    refused("/api/v1/reports/summary?user_id=me", "user_id").await;
    refused("/api/v1/reports/time.csv?separator=tab", "separator").await;
    // A value that does not parse (a boolean, or the date 2026-02-30) is refused without a field name, as every query is.
    for uri in [
        "/api/v1/reports/time?billable=maybe",
        "/api/v1/reports/tasks?from=2026-02-30",
    ] {
        let reply = get(&app, &ana, uri).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{uri}");
        assert_eq!(reply.json()["error"]["code"], "validation", "{uri}");
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn the_range_holds_366_days_at_most_and_the_default_is_a_week(pool: sqlx::PgPool) {
    let f = fixture::standard(&pool).await;
    let app = common::app(pool.clone());
    let ana = fixture::session(&pool, f.ana).await;
    // 2028 is a leap year: 366 days are allowed, 367 are not.
    let allowed = get(
        &app,
        &ana,
        "/api/v1/reports/tasks?from=2028-01-01&to=2028-12-31",
    )
    .await;
    assert_eq!(allowed.status, StatusCode::OK, "{}", allowed.text());
    let refused = get(
        &app,
        &ana,
        "/api/v1/reports/tasks?from=2028-01-01&to=2029-01-01",
    )
    .await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(refused.json()["error"]["fields"].get("to").is_some());
    // `from` alone is the week from it, and `to` alone is the week that ends on it.
    let from_only = json_of(&app, &ana, "/api/v1/reports/time?from=2026-11-02").await;
    assert_eq!(from_only["to"], "2026-11-08");
    let to_only = json_of(&app, &ana, "/api/v1/reports/time?to=2026-11-08").await;
    assert_eq!(to_only["from"], "2026-11-02");
}
