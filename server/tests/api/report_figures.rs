//! The figures of milestone M4-A that need their own data or a fixed clock: the percentiles of sets of 0, 1, 2 and 5 response
//! times, the cut of a time report above 500 rows, the refusal of a CSV above 50 000 entries, and the rules that depend on the
//! day or the moment (the caller's today and week, the days a task is overdue, the default range of each zone). The clock rules
//! call the domain functions with a fixed `now`; the HTTP answers use the real clock, so they are not compared with dates.

use axum::http::StatusCode;
use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use sqlx::PgPool;
use taskel_server::{
    AppState, build_app,
    domain::{
        common::{UserKind, UserRole},
        reports::{self, SummaryQuery, TasksQuery, TicketsQuery, TimeQuery},
    },
};
use uuid::Uuid;

use crate::common::{
    self,
    reports::{self as fixture, TicketRow},
    seed, work,
};

/// A GET with a session token that must answer 200, and its JSON body.
async fn json_of(app: &axum::Router, token: &str, uri: &str) -> Value {
    let reply = common::send(app.clone(), common::bare("GET", uri, Some(token))).await;
    assert_eq!(reply.status, StatusCode::OK, "{uri}: {}", reply.text());
    reply.json()
}

/// A ticket of `client` created at `created`, first answered `first_minutes` later and resolved `resolved_minutes` later.
async fn timed_ticket(
    pool: &PgPool,
    client: uuid::Uuid,
    reporter: uuid::Uuid,
    created: &str,
    first_minutes: i64,
    resolved_minutes: i64,
) {
    let created_at: DateTime<Utc> = fixture::at(created);
    let first = (created_at + Duration::minutes(first_minutes)).to_rfc3339();
    let resolved = (created_at + Duration::minutes(resolved_minutes)).to_rfc3339();
    fixture::ticket(
        pool,
        TicketRow {
            client,
            project: None,
            assignee: None,
            reporter,
            kind: "bug",
            priority: "low",
            status: "resolved",
            created_at: created,
            first_response_at: Some(&first),
            resolved_at: Some(&resolved),
            closed_at: None,
            updated_ago_days: 400,
        },
    )
    .await;
}

#[sqlx::test(migrations = "./migrations")]
async fn percentile_cont_of_sets_of_0_1_2_and_5_values(pool: PgPool) {
    // The standard fixture's tickets are made on and after 2026-11-02, so the October weeks below hold only the tickets this
    // test makes. Each set is one week, the tickets are made on its Tuesday, and each has a first reply and a resolution.
    let f = fixture::standard(&pool).await;
    let app = common::app(pool.clone());
    let ana = fixture::session(&pool, f.ana).await;
    let report = |from: &str, to: &str| format!("/api/v1/reports/tickets?from={from}&to={to}");

    // 0 values: no ticket in the week. The figures are null and the count is 0.
    let none = json_of(&app, &ana, &report("2026-10-05", "2026-10-11")).await;
    assert_eq!(
        none["first_response"],
        json!({"median_minutes": null, "p90_minutes": null, "count": 0})
    );
    assert_eq!(
        none["resolution"],
        json!({"median_minutes": null, "p90_minutes": null, "count": 0})
    );

    // 1 value: the median and the 90th percentile are that value.
    timed_ticket(&pool, f.acme, f.acme_user, "2026-10-13T12:00:00Z", 90, 300).await;
    let one = json_of(&app, &ana, &report("2026-10-12", "2026-10-18")).await;
    assert_eq!(
        one["first_response"],
        json!({"median_minutes": 90.0, "p90_minutes": 90.0, "count": 1})
    );
    assert_eq!(
        one["resolution"],
        json!({"median_minutes": 300.0, "p90_minutes": 300.0, "count": 1})
    );

    // 2 values: the median is their mean, and the 90th percentile lies 0.9 of the way from the lower to the higher.
    // First replies 60 and 120 minutes: median 90, p90 60 + 0.9 * 60 = 114. Resolutions 600 and 180 minutes (given in this
    // order, so the set is sorted by the code): median 180 + 0.5 * 420 = 390, p90 180 + 0.9 * 420 = 558.
    timed_ticket(&pool, f.acme, f.acme_user, "2026-10-20T12:00:00Z", 60, 600).await;
    timed_ticket(&pool, f.acme, f.acme_user, "2026-10-20T12:00:00Z", 120, 180).await;
    let two = json_of(&app, &ana, &report("2026-10-19", "2026-10-25")).await;
    assert_eq!(
        two["first_response"],
        json!({"median_minutes": 90.0, "p90_minutes": 114.0, "count": 2})
    );
    assert_eq!(
        two["resolution"],
        json!({"median_minutes": 390.0, "p90_minutes": 558.0, "count": 2})
    );

    // 5 values in an unsorted order. First replies 10, 100, 20, 40, 30 sort to 10, 20, 30, 40, 100: the median is 30, and the
    // 90th percentile sits at rank 3.6: 40 + 0.6 * 60 = 76. Resolutions 1000, 500, 1500, 2000, 800 sort to 500, 800, 1000, 1500,
    // 2000: the median is 1000, and the 90th percentile is 1500 + 0.6 * 500 = 1800.
    for (first, resolved) in [(10, 1000), (100, 500), (20, 1500), (40, 2000), (30, 800)] {
        timed_ticket(
            &pool,
            f.acme,
            f.acme_user,
            "2026-10-27T12:00:00Z",
            first,
            resolved,
        )
        .await;
    }
    let five = json_of(&app, &ana, &report("2026-10-26", "2026-11-01")).await;
    assert_eq!(
        five["first_response"],
        json!({"median_minutes": 30.0, "p90_minutes": 76.0, "count": 5})
    );
    assert_eq!(
        five["resolution"],
        json!({"median_minutes": 1000.0, "p90_minutes": 1800.0, "count": 5})
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_time_report_of_more_than_500_groups_is_cut_and_says_so(pool: PgPool) {
    // 501 tasks, each with one entry of 30 minutes on 2026-11-02: grouped by task they are 501 rows, and the answer holds 500.
    let ana = seed::bare_user(
        &pool,
        "ana@taskel.test",
        UserKind::Staff,
        UserRole::Admin,
        None,
    )
    .await;
    sqlx::query(
        "INSERT INTO projects (id, key, name, description, client_id, created_by) \
         VALUES (gen_random_uuid(), 'BULK', 'Bulk', '', NULL, $1)",
    )
    .bind(ana)
    .execute(&pool)
    .await
    .expect("the project is stored");
    sqlx::query(
        "INSERT INTO tasks (id, project_id, number, title, status, created_at, updated_at) \
         SELECT gen_random_uuid(), p.id, n, 'Bulk task ' || n, 'todo', now(), now() \
         FROM projects p, generate_series(1, 501) AS n WHERE p.key = 'BULK'",
    )
    .execute(&pool)
    .await
    .expect("the tasks are stored");
    sqlx::query(
        "INSERT INTO time_entries (id, task_id, user_id, started_at, ended_at, work_date, timezone, source, note, billable, \
                                   created_at, updated_at) \
         SELECT gen_random_uuid(), t.id, $1, '2026-11-02T15:00:00Z', '2026-11-02T15:30:00Z', '2026-11-02', \
                'America/Costa_Rica', 'manual', '', true, now(), now() \
         FROM tasks t JOIN projects p ON p.id = t.project_id WHERE p.key = 'BULK'",
    )
    .bind(ana)
    .execute(&pool)
    .await
    .expect("the entries are stored");

    let app = common::app(pool.clone());
    let token = seed::session_for(&pool, ana).await;
    let body = json_of(
        &app,
        &token,
        "/api/v1/reports/time?from=2026-11-02&to=2026-11-02&group_by=task",
    )
    .await;
    assert_eq!(body["rows"].as_array().map(Vec::len), Some(500));
    assert_eq!(body["truncated"], true);
    // The totals cover the whole range, not the rows that are shown.
    assert_eq!(
        body["totals"],
        json!({"minutes": 501 * 30, "billable_minutes": 501 * 30, "entries": 501})
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_csv_of_more_than_50000_entries_is_refused_on_to(pool: PgPool) {
    let ana = seed::bare_user(
        &pool,
        "ana@taskel.test",
        UserKind::Staff,
        UserRole::Admin,
        None,
    )
    .await;
    sqlx::query(
        "INSERT INTO projects (id, key, name, description, client_id, created_by) \
         VALUES (gen_random_uuid(), 'MANY', 'Many', '', NULL, $1)",
    )
    .bind(ana)
    .execute(&pool)
    .await
    .expect("the project is stored");
    sqlx::query(
        "INSERT INTO tasks (id, project_id, number, title, status, created_at, updated_at) \
         SELECT gen_random_uuid(), p.id, 1, 'One task', 'todo', now(), now() FROM projects p WHERE p.key = 'MANY'",
    )
    .execute(&pool)
    .await
    .expect("the task is stored");
    // 50 001 entries of one minute on 2026-11-02: one more than a file may hold.
    sqlx::query(
        "INSERT INTO time_entries (id, task_id, user_id, started_at, ended_at, work_date, timezone, source, note, billable, \
                                   created_at, updated_at) \
         SELECT gen_random_uuid(), t.id, $1, '2026-11-02T15:00:00Z', '2026-11-02T15:01:00Z', '2026-11-02', \
                'America/Costa_Rica', 'manual', '', true, now(), now() \
         FROM tasks t, generate_series(1, 50001) AS n",
    )
    .bind(ana)
    .execute(&pool)
    .await
    .expect("the entries are stored");

    let app = common::app(pool.clone());
    let token = seed::session_for(&pool, ana).await;
    let reply = common::send(
        app.clone(),
        common::bare(
            "GET",
            "/api/v1/reports/time.csv?from=2026-11-02&to=2026-11-02",
            Some(&token),
        ),
    )
    .await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        reply.text()
    );
    assert_eq!(reply.json()["error"]["code"], "validation");
    assert!(
        reply.json()["error"]["fields"].get("to").is_some(),
        "{}",
        reply.text()
    );
    // The time report of the same range is not limited: it counts the entries.
    let body = json_of(
        &app,
        &token,
        "/api/v1/reports/time?from=2026-11-02&to=2026-11-02",
    )
    .await;
    assert_eq!(body["totals"]["entries"], 50001);
}

#[sqlx::test(migrations = "./migrations")]
async fn the_callers_day_and_week_follow_the_clock_and_the_callers_zone(pool: PgPool) {
    let f = fixture::standard(&pool).await;
    // 2026-11-10 18:00 UTC is 12:00 on 11-10 in Costa Rica and 08:00 on 11-11 in Kiritimati.
    let now: DateTime<Utc> = fixture::at("2026-11-10T18:00:00Z");
    let ana_token = seed::session_for(&pool, f.ana).await;
    let ana = seed::actor(&pool, &ana_token).await;
    let summary = reports::summary(
        &pool,
        &ana,
        SummaryQuery {
            from: None,
            to: None,
            project: None,
            client_id: None,
            user_id: None,
        },
        now,
    )
    .await
    .expect("the summary answers");
    assert_eq!(summary.today.to_string(), "2026-11-10");
    assert_eq!(
        (summary.week_from.to_string(), summary.week_to.to_string()),
        ("2026-11-09".to_owned(), "2026-11-15".to_owned())
    );
    // Ana's only entry of the week is the 1-minute E8 of 11-10; the week's other rows are Ben's.
    assert_eq!(summary.my_minutes_today, 1);
    assert_eq!(summary.my_minutes_this_week, 1);

    let ben_token = seed::session_for(&pool, f.ben).await;
    let ben = seed::actor(&pool, &ben_token).await;
    let summary = reports::summary(
        &pool,
        &ben,
        SummaryQuery {
            from: None,
            to: None,
            project: None,
            client_id: None,
            user_id: None,
        },
        now,
    )
    .await
    .expect("the summary answers");
    assert_eq!(
        summary.today.to_string(),
        "2026-11-11",
        "Ben's day has already started"
    );
    assert_eq!(summary.my_minutes_today, 0);
    // Ben's week: B5 (60 minutes on 11-09) and B7 (45 minutes on 11-15).
    assert_eq!(summary.my_minutes_this_week, 105);
}

#[sqlx::test(migrations = "./migrations")]
async fn the_default_range_of_each_caller_is_the_week_of_its_own_day(pool: PgPool) {
    let f = fixture::standard(&pool).await;
    // 2026-11-08 20:00 UTC is still Sunday 11-08 in Costa Rica (14:00), but already Monday 11-09 in Kiritimati (10:00).
    let now: DateTime<Utc> = fixture::at("2026-11-08T20:00:00Z");
    let blank = || TimeQuery {
        from: None,
        to: None,
        group_by: None,
        split_by: None,
        project: None,
        client_id: None,
        user_id: None,
        billable: None,
    };
    let ana = seed::actor(&pool, &seed::session_for(&pool, f.ana).await).await;
    let body = reports::time(&pool, &ana, blank(), now)
        .await
        .expect("the report answers");
    assert_eq!(
        (body.from.to_string(), body.to.to_string()),
        ("2026-11-02".to_owned(), "2026-11-08".to_owned())
    );
    let ben = seed::actor(&pool, &seed::session_for(&pool, f.ben).await).await;
    let body = reports::time(&pool, &ben, blank(), now)
        .await
        .expect("the report answers");
    assert_eq!(
        (body.from.to_string(), body.to.to_string()),
        ("2026-11-09".to_owned(), "2026-11-15".to_owned())
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_overdue_days_count_from_the_callers_today_at_the_clock_given(pool: PgPool) {
    let f = fixture::standard(&pool).await;
    let now: DateTime<Utc> = fixture::at("2026-11-10T18:00:00Z");
    let ana = seed::actor(&pool, &seed::session_for(&pool, f.ana).await).await;
    let body = reports::tasks(
        &pool,
        &ana,
        TasksQuery {
            from: Some("2026-11-02".parse().expect("a date")),
            to: Some("2026-11-15".parse().expect("a date")),
            project: None,
        },
        now,
    )
    .await
    .expect("the report answers");
    // GLX-1 was due on 11-03 and WEB-2 on 11-05; today is 11-10 in Costa Rica.
    let days: Vec<(String, i64)> = body
        .overdue
        .iter()
        .map(|task| (task.key.clone(), task.days_overdue))
        .collect();
    assert_eq!(days, vec![("GLX-1".to_owned(), 7), ("WEB-2".to_owned(), 5)]);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_client_user_has_no_time_report_even_through_the_domain(pool: PgPool) {
    let f = fixture::standard(&pool).await;
    let now: DateTime<Utc> = fixture::at("2026-11-10T18:00:00Z");
    let acme = seed::actor(&pool, &seed::session_for(&pool, f.acme_user).await).await;
    let refused = reports::time(
        &pool,
        &acme,
        TimeQuery {
            from: None,
            to: None,
            group_by: None,
            split_by: None,
            project: None,
            client_id: None,
            user_id: None,
            billable: None,
        },
        now,
    )
    .await;
    assert!(
        matches!(refused, Err(taskel_server::AppError::Forbidden)),
        "{refused:?}"
    );
}

/// The percentile of PostgreSQL's `percentile_cont`, written apart from the SQL: the values around the rank `p * (n - 1)` of the
/// sorted set are interpolated linearly. `None` for an empty set.
fn control_percentile(sorted: &[f64], p: f64) -> Option<f64> {
    if sorted.is_empty() {
        return None;
    }
    let rank = p * (sorted.len() - 1) as f64;
    let low = rank.floor() as usize;
    let high = rank.ceil() as usize;
    Some(sorted[low] + (rank - low as f64) * (sorted[high] - sorted[low]))
}

/// A response-time control in minutes, rounded to two decimals as the report rounds it.
fn control_minutes(seconds: &[f64], p: f64) -> Option<f64> {
    let mut sorted = seconds.to_vec();
    sorted.sort_by(f64::total_cmp);
    control_percentile(&sorted, p).map(|value| (value / 60.0 * 100.0).round() / 100.0)
}

#[sqlx::test(migrations = "./migrations")]
async fn the_seeded_figures_equal_controls_computed_from_the_rows(pool: PgPool) {
    use chrono::NaiveDate;
    use std::collections::{BTreeMap, BTreeSet};
    use uuid::Uuid;

    /// A counted entry of the stored rows: its person, its start and end, its work date and its billable flag.
    type StoredEntry = (Uuid, DateTime<Utc>, DateTime<Utc>, NaiveDate, bool);
    /// A stored ticket's client, creation, first reply and resolution.
    type StoredTicket = (
        String,
        DateTime<Utc>,
        Option<DateTime<Utc>>,
        Option<DateTime<Utc>>,
    );

    // The seed runs on Wednesday 2026-11-11 at 12:00 UTC, which is 06:00 on 11-11 in Costa Rica.
    let data = crate::common::files::DataDir::new("reports-seed");
    let config = common::config_with(&[
        ("TASKEL_PUBLIC_URL", "http://localhost:8787"),
        ("TASKEL_SEED_PASSWORD", "seed-password-1"),
        ("TASKEL_DATA_DIR", data.as_str()),
    ]);
    let now: DateTime<Utc> = fixture::at("2026-11-11T12:00:00Z");
    taskel_server::seed::run(&pool, &config, now)
        .await
        .expect("the seed runs");
    let admin: Uuid = sqlx::query_scalar("SELECT id FROM users WHERE email = 'admin@taskel.test'")
        .fetch_one(&pool)
        .await
        .expect("the administrator exists");
    let ana = seed::actor(&pool, &seed::session_for(&pool, admin).await).await;
    let bot = seed::actor(&pool, &work::personal_token(&pool, admin).await).await;

    let zone = chrono_tz::America::Costa_Rica;
    let today: NaiveDate = now.with_timezone(&zone).date_naive();
    let from = today - Duration::days(27);
    let local = |at: DateTime<Utc>| at.with_timezone(&zone).date_naive();
    let inside = |day: NaiveDate| day >= from && day <= today;
    let days: Vec<NaiveDate> = (0..28).map(|step| from + Duration::days(step)).collect();

    // Time: the controls come from the stored entries, minutes counted as the rule says (whole minutes, at least 1).
    let entries: Vec<StoredEntry> = sqlx::query_as(
        "SELECT user_id, started_at, ended_at, work_date, billable FROM time_entries \
         WHERE deleted_at IS NULL AND ended_at IS NOT NULL",
    )
    .fetch_all(&pool)
    .await
    .expect("the entries");
    let mut per_day: BTreeMap<NaiveDate, (i64, i64, i64)> = BTreeMap::new();
    let mut people = BTreeSet::new();
    for (user, started, ended, day, billable) in &entries {
        if !inside(*day) {
            continue;
        }
        let minutes = ((*ended - *started).num_seconds() / 60).max(1);
        let slot = per_day.entry(*day).or_insert((0, 0, 0));
        slot.0 += minutes;
        if *billable {
            slot.1 += minutes;
        }
        slot.2 += 1;
        people.insert(*user);
    }
    let window = Some(from);
    let report = reports::time(
        &pool,
        &ana,
        TimeQuery {
            from: window,
            to: Some(today),
            group_by: None,
            split_by: None,
            project: None,
            client_id: None,
            user_id: None,
            billable: None,
        },
        now,
    )
    .await
    .expect("the time report answers");
    assert_eq!(report.rows.len(), 28, "every day of the window appears");
    for (row, day) in report.rows.iter().zip(&days) {
        let (minutes, billable, count) = per_day.get(day).copied().unwrap_or((0, 0, 0));
        assert_eq!(row.key, day.to_string());
        assert_eq!(
            (row.minutes, row.billable_minutes, row.entries),
            (minutes, billable, count),
            "the day {day}"
        );
        assert!(
            count > 0,
            "the seed writes entries on every one of the last 28 days: {day}"
        );
    }
    let total: (i64, i64, i64) = per_day.values().fold((0, 0, 0), |sum, day| {
        (sum.0 + day.0, sum.1 + day.1, sum.2 + day.2)
    });
    assert_eq!(
        (
            report.totals.minutes,
            report.totals.billable_minutes,
            report.totals.entries
        ),
        total
    );
    let summary = reports::summary(
        &pool,
        &ana,
        SummaryQuery {
            from: window,
            to: Some(today),
            project: None,
            client_id: None,
            user_id: None,
        },
        now,
    )
    .await
    .expect("the summary answers");
    assert_eq!(summary.team_minutes, total.0);
    assert_eq!(summary.billable_minutes, total.1);
    assert_eq!(summary.people_with_time, people.len() as i64);

    // Tickets: the controls come from the stored tickets. A personal token leaves out Globex, which has no AI consent.
    let tickets: Vec<StoredTicket> = sqlx::query_as(
        "SELECT c.slug::text, t.created_at, t.first_response_at, t.resolved_at FROM tickets t \
         JOIN clients c ON c.id = t.client_id",
    )
    .fetch_all(&pool)
    .await
    .expect("the tickets");
    for (label, actor, leaves_out_globex) in
        [("a session", &ana, false), ("a personal token", &bot, true)]
    {
        let kept: Vec<_> = tickets
            .iter()
            .filter(|(slug, created, _, _)| {
                inside(local(*created)) && !(leaves_out_globex && slug == "globex")
            })
            .collect();
        let first: Vec<f64> = kept
            .iter()
            .filter_map(|(_, created, first, _)| {
                first.map(|at| (at - *created).num_seconds() as f64)
            })
            .collect();
        let resolved: Vec<f64> = kept
            .iter()
            .filter_map(|(_, created, _, resolved)| {
                resolved.map(|at| (at - *created).num_seconds() as f64)
            })
            .collect();
        let tickets_report = reports::tickets(
            &pool,
            actor,
            TicketsQuery {
                from: window,
                to: Some(today),
                client_id: None,
            },
            now,
        )
        .await
        .expect("the ticket report answers");
        assert_eq!(
            tickets_report.first_response.count,
            first.len() as i64,
            "{label}"
        );
        assert_eq!(
            tickets_report.first_response.median_minutes,
            control_minutes(&first, 0.5),
            "{label}: first response, median"
        );
        assert_eq!(
            tickets_report.first_response.p90_minutes,
            control_minutes(&first, 0.9),
            "{label}: first response, 90th percentile"
        );
        assert_eq!(
            tickets_report.resolution.count,
            resolved.len() as i64,
            "{label}"
        );
        assert_eq!(
            tickets_report.resolution.median_minutes,
            control_minutes(&resolved, 0.5),
            "{label}: resolution, median"
        );
        assert_eq!(
            tickets_report.resolution.p90_minutes,
            control_minutes(&resolved, 0.9),
            "{label}: resolution, 90th percentile"
        );
        let created_control = kept.len() as i64;
        let summary = reports::summary(
            &pool,
            actor,
            SummaryQuery {
                from: window,
                to: Some(today),
                project: None,
                client_id: None,
                user_id: None,
            },
            now,
        )
        .await
        .expect("the summary answers");
        assert_eq!(summary.tickets.created, created_control, "{label}");
        assert_eq!(
            summary.excluded_clients,
            i64::from(leaves_out_globex),
            "{label}: Globex is counted as excluded only for a personal token"
        );
    }

    // Tasks: the overdue controls compare the stored due dates with today, and the completed ones the stored completion times.
    let tasks: Vec<(String, Option<NaiveDate>, Option<DateTime<Utc>>)> =
        sqlx::query_as("SELECT status::text, due_date, completed_at FROM tasks")
            .fetch_all(&pool)
            .await
            .expect("the tasks");
    let overdue = tasks
        .iter()
        .filter(|(status, due, _)| {
            !matches!(status.as_str(), "done" | "canceled") && due.is_some_and(|d| d < today)
        })
        .count() as i64;
    let completed = tasks
        .iter()
        .filter(|(_, _, done)| done.is_some_and(|at| inside(local(at))))
        .count() as i64;
    let tasks_report = reports::tasks(
        &pool,
        &ana,
        TasksQuery {
            from: window,
            to: Some(today),
            project: None,
        },
        now,
    )
    .await
    .expect("the task report answers");
    assert_eq!(tasks_report.overdue_total, overdue, "the overdue tasks");
    assert_eq!(overdue, 3, "WEB-6, WEB-7 and INT-4 are overdue in the seed");
    let completed_in_weeks: i64 = tasks_report
        .per_week
        .iter()
        .map(|week| week.completed)
        .sum();
    assert_eq!(
        completed_in_weeks, completed,
        "the tasks completed in the window"
    );
}

/// A staff member with a session, and a project `key` with the tasks `1` and `2` of it.
async fn staff_with_two_tasks(pool: &PgPool, key: &str) -> (Uuid, String) {
    let ana = seed::bare_user(
        pool,
        "ana@taskel.test",
        UserKind::Staff,
        UserRole::Admin,
        None,
    )
    .await;
    sqlx::query(
        "INSERT INTO projects (id, key, name, description, client_id, created_by) \
         VALUES (gen_random_uuid(), $1, 'Fixture', '', NULL, $2)",
    )
    .bind(key)
    .bind(ana)
    .execute(pool)
    .await
    .expect("the project is stored");
    sqlx::query(
        "INSERT INTO tasks (id, project_id, number, title, status, created_at, updated_at) \
         SELECT gen_random_uuid(), p.id, n, 'Fixture task ' || n, 'todo', now(), now() \
         FROM projects p, generate_series(1, 2) AS n WHERE p.key = $1",
    )
    .bind(key)
    .execute(pool)
    .await
    .expect("the tasks are stored");
    let token = seed::session_for(pool, ana).await;
    (ana, token)
}

#[sqlx::test(migrations = "./migrations")]
async fn a_time_report_grouped_by_day_and_split_is_cut_in_date_order_and_says_so(pool: PgPool) {
    // Two tasks with one entry of 30 minutes on each of 300 days: 600 rows of a day and a split, and the answer holds 500. The
    // cut keeps the earliest days whole, and a day that has entries never shows as a zero row (milestone M6-0S, item 3).
    let (ana, token) = staff_with_two_tasks(&pool, "SPL").await;
    sqlx::query(
        "INSERT INTO time_entries (id, task_id, user_id, started_at, ended_at, work_date, timezone, source, note, billable, \
                                   created_at, updated_at) \
         SELECT gen_random_uuid(), t.id, $1, \
                '2026-01-01T15:00:00Z'::timestamptz + make_interval(days => d.n), \
                '2026-01-01T15:30:00Z'::timestamptz + make_interval(days => d.n), \
                '2026-01-01'::date + d.n, 'America/Costa_Rica', 'manual', '', true, now(), now() \
         FROM tasks t JOIN projects p ON p.id = t.project_id, generate_series(0, 299) AS d(n) \
         WHERE p.key = 'SPL'",
    )
    .bind(ana)
    .execute(&pool)
    .await
    .expect("the entries are stored");

    let app = common::app(pool.clone());
    let body = json_of(
        &app,
        &token,
        "/api/v1/reports/time?from=2026-01-01&to=2026-10-27&group_by=day&split_by=task",
    )
    .await;
    let rows = body["rows"].as_array().expect("the rows");
    assert_eq!(rows.len(), 500);
    assert_eq!(body["truncated"], true);
    assert_eq!(rows[0]["key"], "2026-01-01");
    assert_eq!(rows[0]["split_key"], "SPL-1");
    // Index 499 is the second task of the 250th day: the cut falls between days, and no day inside it is a zero row.
    assert_eq!(rows[499]["key"], "2026-09-07");
    assert_eq!(rows[499]["split_key"], "SPL-2");
    assert!(rows.iter().all(|row| row["minutes"] == 30), "{body}");
    // The totals cover the whole range.
    assert_eq!(body["totals"]["entries"], 600);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_csv_above_twenty_mebibytes_is_refused_on_to_although_its_entries_are_few(pool: PgPool) {
    // 10 200 entries of one minute, each with a note of 2 000 characters: under the entry limit, but about 21 MB rendered
    // (milestone M6-0S, item 4).
    let (ana, token) = staff_with_two_tasks(&pool, "BIG").await;
    sqlx::query(
        "INSERT INTO time_entries (id, task_id, user_id, started_at, ended_at, work_date, timezone, source, note, billable, \
                                   created_at, updated_at) \
         SELECT gen_random_uuid(), t.id, $1, '2026-11-02T15:00:00Z', '2026-11-02T15:01:00Z', '2026-11-02', \
                'America/Costa_Rica', 'manual', repeat('n', 2000), true, now(), now() \
         FROM tasks t JOIN projects p ON p.id = t.project_id, generate_series(1, 5100) AS n \
         WHERE p.key = 'BIG' AND t.number = 1",
    )
    .bind(ana)
    .execute(&pool)
    .await
    .expect("the first entries are stored");
    sqlx::query(
        "INSERT INTO time_entries (id, task_id, user_id, started_at, ended_at, work_date, timezone, source, note, billable, \
                                   created_at, updated_at) \
         SELECT gen_random_uuid(), t.id, $1, '2026-11-02T16:00:00Z', '2026-11-02T16:01:00Z', '2026-11-02', \
                'America/Costa_Rica', 'manual', repeat('n', 2000), true, now(), now() \
         FROM tasks t JOIN projects p ON p.id = t.project_id, generate_series(1, 5100) AS n \
         WHERE p.key = 'BIG' AND t.number = 2",
    )
    .bind(ana)
    .execute(&pool)
    .await
    .expect("the second entries are stored");

    let app = common::app(pool.clone());
    let reply = common::send(
        app.clone(),
        common::bare(
            "GET",
            "/api/v1/reports/time.csv?from=2026-11-02&to=2026-11-02",
            Some(&token),
        ),
    )
    .await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        reply.text()
    );
    assert!(
        reply.json()["error"]["fields"].get("to").is_some(),
        "{}",
        reply.text()
    );
    let body = json_of(
        &app,
        &token,
        "/api/v1/reports/time?from=2026-11-02&to=2026-11-02",
    )
    .await;
    assert_eq!(body["totals"]["entries"], 10200);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_second_csv_export_of_one_user_waits_for_the_first(pool: PgPool) {
    // One export at a time for each user (milestone M6-0S, item 4): while one runs, the next answers `rate_limited`.
    let (ana, token) = staff_with_two_tasks(&pool, "ONE").await;
    let state = AppState::new(pool.clone(), common::config_with(&[]));
    let app = build_app(state.clone());
    let uri = "/api/v1/reports/time.csv?from=2026-11-02&to=2026-11-02";

    let running = state
        .exports
        .try_start(ana)
        .expect("the first export starts");
    let refused = common::send(app.clone(), common::bare("GET", uri, Some(&token))).await;
    assert_eq!(
        refused.status,
        StatusCode::TOO_MANY_REQUESTS,
        "{}",
        refused.text()
    );
    assert_eq!(refused.json()["error"]["code"], "rate_limited");
    drop(running);

    let served = common::send(app, common::bare("GET", uri, Some(&token))).await;
    assert_eq!(served.status, StatusCode::OK, "{}", served.text());
}

#[sqlx::test(migrations = "./migrations")]
async fn a_range_at_the_limits_of_the_calendar_is_refused_by_field_and_never_panics(pool: PgPool) {
    // The years of the given end are checked first, and the end that the range computes is checked too (milestone M6-0S, item 6).
    let (_ana, token) = staff_with_two_tasks(&pool, "EDGE").await;
    let app = common::app(pool.clone());
    // `+262142-12-31` is the largest date chrono 0.4.45 holds: a week from it has no date to land on.
    for (uri, field) in [
        ("/api/v1/reports/time?from=%2B262142-12-31", "from"),
        ("/api/v1/reports/time?to=%2B262142-12-31", "to"),
        ("/api/v1/reports/time?from=2100-12-31", "to"),
        ("/api/v1/reports/time?to=2000-01-03", "from"),
        ("/api/v1/reports/time.csv?from=%2B262142-12-31", "from"),
        ("/api/v1/reports/summary?from=%2B262142-12-31", "from"),
    ] {
        let reply = common::send(app.clone(), common::bare("GET", uri, Some(&token))).await;
        assert_eq!(
            reply.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{uri}: {}",
            reply.text()
        );
        assert!(
            reply.json()["error"]["fields"][field].is_string(),
            "{uri} names {field}: {}",
            reply.text()
        );
    }
    // A year chrono cannot hold does not parse: the query extractor refuses it as `validation`, as it refuses every value that
    // does not parse.
    let reply = common::send(
        app.clone(),
        common::bare(
            "GET",
            "/api/v1/reports/time?from=%2B262143-12-31",
            Some(&token),
        ),
    )
    .await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        reply.text()
    );
    assert_eq!(reply.json()["error"]["code"], "validation");
}
