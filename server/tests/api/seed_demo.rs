//! `seed --demo` (milestone M7-A; decisions in `docs/milestones/M7-closing.md`): the demo data is the same for the same day, it fills
//! only an empty database behind a localhost URL, its accounts sign in with the demo password, and the dashboard's default range
//! is not empty for it. The second database of the first test is the same kind of database as the first one, made beside it.

use axum::http::StatusCode;
use chrono::{DateTime, Datelike, Duration, TimeZone, Utc};
use serde_json::Value;
use sqlx::{AssertSqlSafe, PgPool, postgres::PgPoolOptions};
use taskel_server::{
    config::Config,
    domain::common::UserRole,
    migrate,
    seed::{
        SeedError,
        demo::{self, DemoOutcome, DemoPassword},
    },
};
use uuid::Uuid;

use crate::common::{app_with, bare, config_with, files::DataDir, seed as fixtures, send};

const LOCAL: (&str, &str) = ("TASKEL_PUBLIC_URL", "http://localhost:8787");
const DEMO_PASSWORD: &str = "demo-password-1";

/// A run instant on a Monday morning in Costa Rica, the zone of the demo accounts: the current week starts with the run's day.
fn monday() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 16, 15, 0, 0)
        .single()
        .expect("a valid instant")
}

/// 09:00 in Costa Rica (UTC-6) on the Monday of the current week. The server's default range is the current week of the real
/// clock, so a test of that range must fill the demo around today, not around the fixed day of [`monday`].
fn this_monday() -> DateTime<Utc> {
    let local_today = (Utc::now() - Duration::hours(6)).date_naive();
    let monday =
        local_today - Duration::days(i64::from(local_today.weekday().num_days_from_monday()));
    Utc.from_utc_datetime(&monday.and_hms_opt(15, 0, 0).expect("a valid time"))
}

/// A second database beside the first one, migrated and empty. Its name starts with `_sqlx_test_`, so the gate's cleanup of
/// leftover test databases drops it too when a test panics. The caller drops it with [`drop_database`].
async fn twin_database(pool: &PgPool) -> (PgPool, String) {
    let name = format!("_sqlx_test_twin_{}", Uuid::now_v7().simple());
    sqlx::query(AssertSqlSafe(format!("CREATE DATABASE \"{name}\"")))
        .execute(pool)
        .await
        .expect("the twin database is created");
    let options = (*pool.connect_options()).clone().database(&name);
    let twin = PgPoolOptions::new()
        .max_connections(4)
        .connect_with(options)
        .await
        .expect("the twin database accepts connections");
    migrate(&twin).await.expect("the twin database is migrated");
    (twin, name)
}

async fn drop_database(pool: &PgPool, twin: PgPool, name: &str) {
    twin.close().await;
    sqlx::query(AssertSqlSafe(format!(
        "DROP DATABASE IF EXISTS \"{name}\" WITH (FORCE)"
    )))
    .execute(pool)
    .await
    .expect("the twin database is dropped");
}

async fn count(pool: &PgPool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(pool)
        .await
        .expect("a count")
}

/// The demo with the given password, the data folder of `data` and the run instant `now`.
async fn fill(
    pool: &PgPool,
    data: &DataDir,
    now: DateTime<Utc>,
    password: Option<&str>,
) -> Result<DemoOutcome, SeedError> {
    let mut vars = vec![LOCAL, ("TASKEL_DATA_DIR", data.as_str())];
    if let Some(password) = password {
        vars.push(("TASKEL_DEMO_PASSWORD", password));
    }
    let config: Config = config_with(&vars);
    demo::run(pool, &config, now).await
}

#[sqlx::test(migrations = "./migrations")]
async fn two_empty_databases_filled_on_the_same_day_hold_the_same_counts(pool: PgPool) {
    let first_data = DataDir::new("demo-first");
    let first = fill(&pool, &first_data, monday(), Some(DEMO_PASSWORD))
        .await
        .expect("the demo fills the first database");

    let (twin, name) = twin_database(&pool).await;
    let second_data = DataDir::new("demo-second");
    let second = fill(&twin, &second_data, monday(), Some(DEMO_PASSWORD))
        .await
        .expect("the demo fills the second database");
    drop_database(&pool, twin, &name).await;

    assert_eq!(
        first.counts, second.counts,
        "the same day gives the same rows"
    );
    assert_eq!(first.accounts, second.accounts);

    // The shape of the data: the team, the clients, the projects, the work and the tickets the milestone lists.
    let counts = first.counts;
    assert_eq!(
        counts.users, 11,
        "five team members and two users per client"
    );
    assert_eq!(counts.clients, 3);
    assert_eq!(
        counts.projects, 4,
        "a project per client and one internal project"
    );
    assert_eq!(
        counts.tasks, 62,
        "sixty tasks and the two that Claude creates"
    );
    assert_eq!(counts.task_comments, 8);
    assert_eq!(counts.tickets, 25);
    assert_eq!(counts.drafts, 1, "one draft written with Claude");
    assert_eq!(counts.attachments, 3, "a few small files");
    assert!(
        counts.time_entries >= 250,
        "six weeks of time: {}",
        counts.time_entries
    );
    assert!(
        counts.mcp_calls > 0,
        "changes made through MCP are in the call log"
    );
    assert!(
        counts.api_tokens >= 2,
        "Claude has a personal token for each MCP user"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_demo_covers_every_status_and_the_consent_and_the_changes_through_claude(pool: PgPool) {
    let data = DataDir::new("demo-shape");
    fill(&pool, &data, monday(), Some(DEMO_PASSWORD))
        .await
        .expect("the demo fills the database");

    let ticket_statuses: i64 = count(&pool, "SELECT count(DISTINCT status) FROM tickets").await;
    assert_eq!(ticket_statuses, 7, "every ticket status has tickets");
    let task_statuses: i64 = count(&pool, "SELECT count(DISTINCT status) FROM tasks").await;
    assert_eq!(task_statuses, 6, "every task status has tasks");
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM users WHERE kind = 'staff' AND role = 'admin'"
        )
        .await,
        2
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM users WHERE kind = 'staff'").await,
        5
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM clients WHERE ai_enabled").await,
        2,
        "AI consent is on for two clients and off for one"
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM (SELECT c.id FROM clients c JOIN users u ON u.client_id = c.id \
             GROUP BY c.id HAVING count(*) = 2) AS pairs"
        )
        .await,
        3,
        "every client has two users"
    );
    assert!(
        count(
            &pool,
            "SELECT count(*) FROM activity WHERE via = 'mcp' AND client_label = 'Claude'"
        )
        .await
            > 0
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM ticket_messages WHERE state = 'draft' AND drafted_via = 'mcp'"
        )
        .await,
        1,
        "the draft is marked as written with Claude"
    );
    assert!(count(&pool, "SELECT count(*) FROM time_entries WHERE billable").await > 0);
    assert!(
        count(
            &pool,
            "SELECT count(*) FROM time_entries WHERE NOT billable"
        )
        .await
            > 0
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM time_entries WHERE ended_at IS NULL"
        )
        .await,
        1,
        "one timer runs"
    );
    assert!(
        count(&pool, "SELECT count(*) FROM ticket_reads").await > 0,
        "some tickets are read"
    );
    assert!(
        count(
            &pool,
            "SELECT count(*) FROM ticket_messages WHERE visibility = 'internal'"
        )
        .await
            > 0
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_demo_refuses_a_database_that_has_users_and_writes_nothing(pool: PgPool) {
    fixtures::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let data = DataDir::new("demo-refused");
    let refused = fill(&pool, &data, monday(), Some(DEMO_PASSWORD)).await;
    assert!(matches!(refused, Err(SeedError::NotEmpty)), "{refused:?}");
    assert_eq!(count(&pool, "SELECT count(*) FROM clients").await, 0);
    assert_eq!(count(&pool, "SELECT count(*) FROM tasks").await, 0);
    assert_eq!(count(&pool, "SELECT count(*) FROM users").await, 1);
}

#[sqlx::test(migrations = "./migrations")]
async fn the_demo_refuses_a_public_address(pool: PgPool) {
    let data = DataDir::new("demo-public");
    let config = config_with(&[
        ("TASKEL_PUBLIC_URL", "https://desk.example.test"),
        ("TASKEL_DEMO_PASSWORD", DEMO_PASSWORD),
        ("TASKEL_DATA_DIR", data.as_str()),
    ]);
    let refused = demo::run(&pool, &config, monday()).await;
    assert!(
        matches!(refused, Err(SeedError::NotLocalhost(_))),
        "{refused:?}"
    );
    assert_eq!(count(&pool, "SELECT count(*) FROM users").await, 0);
}

#[sqlx::test(migrations = "./migrations")]
async fn the_demo_accounts_sign_in_with_the_demo_password(pool: PgPool) {
    let data = DataDir::new("demo-sign-in");
    fill(&pool, &data, monday(), Some(DEMO_PASSWORD))
        .await
        .expect("the demo fills the database");
    let vars = [LOCAL, ("TASKEL_DATA_DIR", data.as_str())];
    let app = app_with(pool, &vars);

    let staff = fixtures::attempt_sign_in(&app, "jane.doe@demo.test", DEMO_PASSWORD).await;
    assert_eq!(staff.status, StatusCode::OK, "{}", staff.text());
    let client = fixtures::attempt_sign_in(&app, "dave.miller@initech.test", DEMO_PASSWORD).await;
    assert_eq!(client.status, StatusCode::OK, "{}", client.text());
    assert_eq!(client.json()["user"]["client_name"], "Initech");
    let wrong =
        fixtures::attempt_sign_in(&app, "jane.doe@demo.test", "not the demo password").await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_generated_demo_password_is_returned_once_and_signs_in(pool: PgPool) {
    let data = DataDir::new("demo-generated");
    let outcome = fill(&pool, &data, monday(), None)
        .await
        .expect("the demo fills the database");
    let DemoPassword::Generated(password) = outcome.password else {
        panic!("without TASKEL_DEMO_PASSWORD the password is generated");
    };
    assert_eq!(password.len(), 24, "18 random bytes in URL-safe base64");

    let vars = [LOCAL, ("TASKEL_DATA_DIR", data.as_str())];
    let app = app_with(pool, &vars);
    let signed_in = fixtures::attempt_sign_in(&app, "alice.smith@demo.test", &password).await;
    assert_eq!(signed_in.status, StatusCode::OK, "{}", signed_in.text());
}

#[sqlx::test(migrations = "./migrations")]
async fn the_dashboard_figures_of_the_default_range_are_not_empty_for_the_demo(pool: PgPool) {
    let data = DataDir::new("demo-dashboard");
    fill(&pool, &data, this_monday(), Some(DEMO_PASSWORD))
        .await
        .expect("the demo fills the database");
    let admin: Uuid = sqlx::query_scalar("SELECT id FROM users WHERE email = 'jane.doe@demo.test'")
        .fetch_one(&pool)
        .await
        .expect("the administrator");
    let token = fixtures::session_for(&pool, admin).await;
    let app = app_with(pool, &[LOCAL, ("TASKEL_DATA_DIR", data.as_str())]);

    // No range in the request: the server's default is the current week, which starts on the run's Monday.
    let reply = send(app, bare("GET", "/api/v1/reports/summary", Some(&token))).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let body: Value = reply.json();
    assert!(
        body["team_minutes"].as_i64().unwrap_or_default() > 0,
        "{body}"
    );
    assert!(
        body["billable_minutes"].as_i64().unwrap_or_default() > 0,
        "{body}"
    );
    assert!(
        body["people_with_time"].as_i64().unwrap_or_default() >= 1,
        "{body}"
    );
}
