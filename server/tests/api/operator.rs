//! The operator's commands of milestone M1 (SPEC section 2). `seed` fills only an empty database, only behind a localhost
//! URL, and only with a seed password; it writes everything in one transaction. `create-admin` takes the same password
//! rules as a password a person chooses, and it writes nothing when they are not met.

use axum::http::StatusCode;
use chrono::Utc;
use sqlx::PgPool;
use taskel_server::{
    AppError,
    domain::{
        common::{Locale, UserKind, UserRole},
        users::{self, DEFAULT_TIMEZONE, NewUser},
    },
    seed::{self as devdata, ACCOUNTS, SeedError},
};

use crate::common::{app, app_with, config_with, files::DataDir, seed};

/// The seed password of these tests. It passes the rules for every development account.
const SEED_PASSWORD: &str = "seed-password-1";

const LOCAL: (&str, &str) = ("TASKEL_PUBLIC_URL", "http://localhost:8787");

async fn users_count(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(pool)
        .await
        .expect("the count")
}

async fn clients_count(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM clients")
        .fetch_one(pool)
        .await
        .expect("the count")
}

#[sqlx::test(migrations = "./migrations")]
async fn seed_refuses_a_public_url_that_is_not_localhost_and_writes_nothing(pool: PgPool) {
    let config = config_with(&[
        ("TASKEL_PUBLIC_URL", "https://desk.example"),
        ("TASKEL_SEED_PASSWORD", SEED_PASSWORD),
    ]);

    let refused = devdata::run(&pool, &config, Utc::now()).await;

    assert!(
        matches!(&refused, Err(SeedError::NotLocalhost(url)) if url == "https://desk.example"),
        "{refused:?}"
    );
    assert_eq!(users_count(&pool).await, 0);
    assert_eq!(clients_count(&pool).await, 0);
}

#[sqlx::test(migrations = "./migrations")]
async fn seed_refuses_without_a_password_and_with_one_that_breaks_the_rules(pool: PgPool) {
    let unset = config_with(&[LOCAL]);
    let missing = devdata::run(&pool, &unset, Utc::now()).await;
    assert!(
        matches!(missing, Err(SeedError::MissingPassword)),
        "{missing:?}"
    );

    let short = config_with(&[LOCAL, ("TASKEL_SEED_PASSWORD", "short")]);
    let weak = devdata::run(&pool, &short, Utc::now()).await;
    assert!(
        matches!(&weak, Err(SeedError::App(AppError::Validation(fields))) if fields.contains_key("password")),
        "{weak:?}"
    );

    // A password equal to one of the addresses breaks the rule that it must differ from the e-mail address.
    let same_as_address = config_with(&[LOCAL, ("TASKEL_SEED_PASSWORD", "admin@taskel.test")]);
    let clash = devdata::run(&pool, &same_as_address, Utc::now()).await;
    assert!(
        matches!(clash, Err(SeedError::App(AppError::Validation(_)))),
        "{clash:?}"
    );

    assert_eq!(users_count(&pool).await, 0);
    assert_eq!(clients_count(&pool).await, 0);
}

#[sqlx::test(migrations = "./migrations")]
async fn seed_refuses_a_database_that_already_has_users(pool: PgPool) {
    seed::bare_user(
        &pool,
        "existing@taskel.test",
        UserKind::Staff,
        UserRole::Admin,
        None,
    )
    .await;
    let config = config_with(&[LOCAL, ("TASKEL_SEED_PASSWORD", SEED_PASSWORD)]);

    let refused = devdata::run(&pool, &config, Utc::now()).await;

    assert!(matches!(refused, Err(SeedError::NotEmpty)), "{refused:?}");
    assert_eq!(users_count(&pool).await, 1, "nothing was added");
    assert_eq!(clients_count(&pool).await, 0, "nothing was added");
}

#[sqlx::test(migrations = "./migrations")]
async fn seed_creates_the_development_accounts_with_their_clients_and_logs_them(pool: PgPool) {
    let data = DataDir::new("seed-accounts");
    let config = config_with(&[
        LOCAL,
        ("TASKEL_SEED_PASSWORD", SEED_PASSWORD),
        ("TASKEL_DATA_DIR", data.as_str()),
    ]);

    let created = devdata::run(&pool, &config, Utc::now())
        .await
        .expect("the database is empty and the URL is local");

    assert_eq!(created.len(), 6);
    assert_eq!(users_count(&pool).await, 6);
    assert_eq!(clients_count(&pool).await, 2);
    for account in ACCOUNTS {
        let (role, kind, slug): (String, String, Option<String>) = sqlx::query_as(
            "SELECT u.role, u.kind, c.slug FROM users u LEFT JOIN clients c ON c.id = u.client_id \
             WHERE u.email = $1::citext",
        )
        .bind(account.email)
        .fetch_one(&pool)
        .await
        .expect("the account exists");
        let kind_name = match account.kind {
            UserKind::Staff => "staff",
            UserKind::Client => "client",
        };
        assert_eq!(role, devdata::role_label(account.role), "{}", account.email);
        assert_eq!(kind, kind_name, "{}", account.email);
        assert_eq!(slug.as_deref(), account.client, "{}", account.email);
    }
    let ai: Vec<(String, bool)> =
        sqlx::query_as("SELECT slug::text, ai_enabled FROM clients ORDER BY slug")
            .fetch_all(&pool)
            .await
            .expect("the clients");
    assert_eq!(
        ai,
        [("acme".to_owned(), true), ("globex".to_owned(), false)]
    );

    let with_password: i64 =
        sqlx::query_scalar("SELECT count(*) FROM users WHERE password_hash IS NOT NULL")
            .fetch_one(&pool)
            .await
            .expect("the count");
    assert_eq!(with_password, 6, "every development account can sign in");
    let logged_users: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM activity WHERE via = 'system' AND action = 'user.created'",
    )
    .fetch_one(&pool)
    .await
    .expect("the count");
    let logged_clients: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM activity WHERE via = 'system' AND action = 'client.created'",
    )
    .fetch_one(&pool)
    .await
    .expect("the count");
    assert_eq!((logged_users, logged_clients), (6, 2));

    // Milestone M2-B: six finished time entries in the default zone, none of them a timer still running, each logged. Milestone
    // M4-A adds 71 entries of the reports: 28 days with a member's and an administrator's entry, 14 afternoons with a second
    // entry of the administrator, and one 23:30 entry of the member (`seed::REPORT_DAYS`).
    const REPORT_ENTRIES: i64 = 71;
    let entries: (i64, i64, i64) = sqlx::query_as(
        "SELECT count(*), count(*) FILTER (WHERE ended_at IS NULL), \
                count(*) FILTER (WHERE timezone = 'America/Costa_Rica') FROM time_entries",
    )
    .fetch_one(&pool)
    .await
    .expect("the count");
    assert_eq!(
        entries,
        (6 + REPORT_ENTRIES, 0, 6 + REPORT_ENTRIES),
        "finished entries only, in the default zone"
    );
    let logged_time: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM activity WHERE via = 'system' AND action = 'time.logged'",
    )
    .fetch_one(&pool)
    .await
    .expect("the count");
    assert_eq!(logged_time, 6 + REPORT_ENTRIES);

    let again = devdata::run(&pool, &config, Utc::now()).await;
    assert!(
        matches!(again, Err(SeedError::NotEmpty)),
        "a second seed is refused"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_seeded_accounts_sign_in_with_the_seed_password(pool: PgPool) {
    let data = DataDir::new("seed-sign-in");
    let vars = [
        LOCAL,
        ("TASKEL_SEED_PASSWORD", SEED_PASSWORD),
        ("TASKEL_DATA_DIR", data.as_str()),
    ];
    devdata::run(&pool, &config_with(&vars), Utc::now())
        .await
        .expect("seeded");
    let app = app_with(pool, &vars);

    let staff = seed::attempt_sign_in(&app, "admin@taskel.test", SEED_PASSWORD).await;
    assert_eq!(staff.status, StatusCode::OK, "{}", staff.text());
    let client = seed::attempt_sign_in(&app, "user@globex.test", SEED_PASSWORD).await;
    assert_eq!(client.status, StatusCode::OK, "{}", client.text());
    assert_eq!(client.json()["user"]["client_name"], "Globex");
    let wrong = seed::attempt_sign_in(&app, "admin@taskel.test", "not the seed password").await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "./migrations")]
async fn create_admin_makes_an_administrator_who_signs_in_and_refuses_a_weak_password(
    pool: PgPool,
) {
    let account = |email: &str| NewUser {
        email: email.to_owned(),
        name: "Ada Admin".to_owned(),
        kind: UserKind::Staff,
        role: UserRole::Admin,
        client_id: None,
        locale: Locale::Es,
        timezone: DEFAULT_TIMEZONE.to_owned(),
    };
    users::bootstrap_with_password(
        &pool,
        account("ada@taskel.test"),
        "a long enough password",
        Utc::now(),
    )
    .await
    .expect("the administrator is created");
    let app = app(pool.clone());

    let signed_in = seed::attempt_sign_in(&app, "ada@taskel.test", "a long enough password").await;
    assert_eq!(signed_in.status, StatusCode::OK, "{}", signed_in.text());
    assert_eq!(signed_in.json()["user"]["role"], "admin");

    let weak =
        users::bootstrap_with_password(&pool, account("grace@taskel.test"), "short", Utc::now())
            .await;
    assert!(
        matches!(&weak, Err(AppError::Validation(fields)) if fields.contains_key("password")),
        "{weak:?}"
    );
    let grace: i64 =
        sqlx::query_scalar("SELECT count(*) FROM users WHERE email = 'grace@taskel.test'")
            .fetch_one(&pool)
            .await
            .expect("the count");
    assert_eq!(grace, 0, "a refused password writes no account");

    let taken = users::bootstrap_with_password(
        &pool,
        account("ada@taskel.test"),
        "another long password",
        Utc::now(),
    )
    .await;
    assert!(matches!(taken, Err(AppError::Conflict(_))), "{taken:?}");
}

/// The development seed of milestone M2: two projects (WEB for Acme, INT internal), their tasks with the numbers and
/// statuses they name, two comments, and the activity the system wrote for them.
#[sqlx::test(migrations = "./migrations")]
async fn seed_adds_the_work_projects_tasks_and_comments(pool: PgPool) {
    let data = DataDir::new("seed-work");
    let config = config_with(&[
        LOCAL,
        ("TASKEL_SEED_PASSWORD", SEED_PASSWORD),
        ("TASKEL_DATA_DIR", data.as_str()),
    ]);
    devdata::run(&pool, &config, Utc::now())
        .await
        .expect("the database is empty and the URL is local");

    let projects: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT p.key, c.slug::text FROM projects p LEFT JOIN clients c ON c.id = p.client_id ORDER BY p.key",
    )
    .fetch_all(&pool)
    .await
    .expect("the projects");
    assert_eq!(
        projects,
        vec![
            ("INT".to_owned(), None),
            ("WEB".to_owned(), Some("acme".to_owned()))
        ]
    );

    let tasks: Vec<(String, String)> = sqlx::query_as(
        "SELECT p.key || '-' || t.number::text, t.status FROM tasks t JOIN projects p ON p.id = t.project_id \
         ORDER BY p.key, t.number",
    )
    .fetch_all(&pool)
    .await
    .expect("the tasks");
    // Milestone M2 adds eight tasks; milestone M4-A adds six more (WEB-6 to WEB-9, INT-4 and INT-5), so the internal tasks are
    // INT-1 to INT-5 and the website's are WEB-1 to WEB-9.
    assert_eq!(
        tasks.len(),
        14,
        "five internal tasks and nine of the website"
    );
    assert_eq!(tasks[0], ("INT-1".to_owned(), "todo".to_owned()));
    assert_eq!(tasks[5], ("WEB-1".to_owned(), "done".to_owned()));
    assert_eq!(tasks[6], ("WEB-2".to_owned(), "in_progress".to_owned()));

    let done_with_moment: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM tasks WHERE status = 'done' AND completed_at IS NOT NULL",
    )
    .fetch_one(&pool)
    .await
    .expect("the count");
    assert_eq!(
        done_with_moment, 4,
        "the done tasks have their completion time: one of M2 and three of M4-A"
    );

    let comments: i64 = sqlx::query_scalar("SELECT count(*) FROM task_comments")
        .fetch_one(&pool)
        .await
        .expect("the count");
    assert_eq!(comments, 2);

    let logged: Vec<(String, i64)> = sqlx::query_as(
        "SELECT action, count(*) FROM activity WHERE via = 'system' AND entity_type IN ('project', 'task') \
         GROUP BY action ORDER BY action",
    )
    .fetch_all(&pool)
    .await
    .expect("the counts");
    assert_eq!(
        logged,
        vec![
            ("project.created".to_owned(), 2),
            ("task.commented".to_owned(), 2),
            ("task.created".to_owned(), 14)
        ]
    );
}

/// The development seed of milestone M3-B: six tickets of Acme and Globex in six states, each with its thread, one draft, two
/// internal notes, three files stored under the data directory, and one task linked to a ticket.
#[sqlx::test(migrations = "./migrations")]
async fn seed_adds_the_tickets_with_their_threads_drafts_and_files(pool: PgPool) {
    let data = DataDir::new("seed-tickets");
    let config = config_with(&[
        LOCAL,
        ("TASKEL_SEED_PASSWORD", SEED_PASSWORD),
        ("TASKEL_DATA_DIR", data.as_str()),
    ]);
    devdata::run(&pool, &config, Utc::now())
        .await
        .expect("the database is empty and the URL is local");

    let tickets: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT 'TK-' || t.number::text, c.slug::text, t.status::text FROM tickets t \
         JOIN clients c ON c.id = t.client_id ORDER BY t.number",
    )
    .fetch_all(&pool)
    .await
    .expect("the tickets");
    let state = |key: &str, client: &str, status: &str| {
        (key.to_owned(), client.to_owned(), status.to_owned())
    };
    assert_eq!(
        tickets,
        vec![
            state("TK-1001", "acme", "in_progress"),
            state("TK-1002", "acme", "triaged"),
            state("TK-1003", "acme", "waiting_client"),
            state("TK-1004", "acme", "closed"),
            state("TK-1005", "globex", "in_progress"),
            state("TK-1006", "globex", "rejected"),
            state("TK-1007", "globex", "closed"),
            state("TK-1008", "globex", "resolved"),
            state("TK-1009", "globex", "rejected"),
            state("TK-1010", "globex", "waiting_client"),
            state("TK-1011", "globex", "in_progress"),
            state("TK-1012", "globex", "triaged"),
            state("TK-1013", "globex", "resolved"),
            state("TK-1014", "globex", "new"),
            state("TK-1015", "globex", "new"),
        ]
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM ticket_messages WHERE state = 'draft'"
        )
        .await,
        1
    );
    // Two internal notes of M3-B, and one of the reports' tickets (milestone M4-A).
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM ticket_messages WHERE visibility = 'internal'"
        )
        .await,
        3
    );
    assert_eq!(count(&pool, "SELECT count(*) FROM attachments").await, 3);
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM tasks WHERE ticket_id IS NOT NULL"
        )
        .await,
        1,
        "one task is linked to a ticket"
    );
    assert_eq!(data.stored_files().len(), 3, "each attachment has its file");
    for file in data.stored_files() {
        let bytes = std::fs::read(&file).expect("a stored file");
        assert!(!bytes.is_empty());
    }

    // A client of Acme reads TK-1003 as the seed made it: its public thread, and no draft nor draft file.
    let app = app_with(pool.clone(), &[LOCAL, ("TASKEL_DATA_DIR", data.as_str())]);
    let signed = seed::attempt_sign_in(&app, "user@acme.test", SEED_PASSWORD).await;
    assert_eq!(signed.status, StatusCode::OK, "{}", signed.text());
    let token = signed.json()["token"]
        .as_str()
        .expect("a session token")
        .to_owned();
    let detail =
        crate::common::work::call(&app, "GET", "/api/v1/tickets/TK-1003", Some(&token), None).await;
    assert_eq!(detail.status, StatusCode::OK, "{}", detail.text());
    assert!(
        !detail.text().contains("Draft: ask whether"),
        "a client never reads a draft"
    );
    assert!(
        !detail.text().contains("draft-notes.txt"),
        "a draft's file stays hidden"
    );
    assert!(
        detail.text().contains("Which version of Chrome"),
        "the public reply is shown"
    );
}

/// The number of rows of `sql`, a count query.
async fn count(pool: &PgPool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(pool)
        .await
        .expect("a count")
}
