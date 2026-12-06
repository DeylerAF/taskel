//! Fixtures of the report tests (milestone M4-A). The rows are written with SQL, exactly as the table in
//! `tests/api/reports.rs` names them: no domain rule places a row here, so the expected figures are computed by hand from
//! the table and never from the code under test. Times are written in UTC; the comments give the local time of each row, in
//! the zone of its person, so a reader can check the expected day of every figure.
//!
//! Zones: Ana (the caller of most tests) is in America/Costa_Rica, UTC-6 all year. Ben is in Pacific/Kiritimati, UTC+14, so
//! his local day and his UTC day differ. Acme has AI consent; Globex does not.

use chrono::{DateTime, Utc};
use sqlx::PgPool;
use uuid::Uuid;

use taskel_server::domain::common::{UserKind, UserRole};

use super::{seed, tickets, work};

/// The ids of the standard fixture (see [`standard`]).
pub struct Fixture {
    pub ana: Uuid,
    pub ben: Uuid,
    pub acme_user: Uuid,
    pub globex_user: Uuid,
    pub acme: Uuid,
    pub globex: Uuid,
}

/// A UTC instant written as RFC 3339, such as `2026-11-02T15:00:00Z`.
pub fn at(text: &str) -> DateTime<Utc> {
    text.parse().expect("an RFC 3339 instant")
}

/// The id of the task `key` such as `WEB-1`.
pub async fn task_id(pool: &PgPool, key: &str) -> Uuid {
    let (project, number) = key.split_once('-').expect("a task key");
    sqlx::query_scalar(
        "SELECT t.id FROM tasks t JOIN projects p ON p.id = t.project_id WHERE p.key = $1 AND t.number = $2",
    )
    .bind(project)
    .bind(number.parse::<i32>().expect("a number"))
    .fetch_one(pool)
    .await
    .expect("the task exists")
}

/// Sets the zone of a user.
pub async fn set_zone(pool: &PgPool, user: Uuid, zone: &str) {
    sqlx::query("UPDATE users SET timezone = $2 WHERE id = $1")
        .bind(user)
        .bind(zone)
        .execute(pool)
        .await
        .expect("the zone is set");
}

/// Creates an account named `name` in `zone`. Its e-mail address is `email`, and it has no password (the tests sign in with
/// a session or a personal token made by the fixture helpers).
async fn account(
    pool: &PgPool,
    email: &str,
    name: &str,
    zone: &str,
    kind: UserKind,
    role: UserRole,
    client: Option<Uuid>,
) -> Uuid {
    let id = seed::bare_user(pool, email, kind, role, client).await;
    tickets::name_user(pool, id, name).await;
    set_zone(pool, id, zone).await;
    id
}

/// Inserts a project through SQL.
async fn project(
    pool: &PgPool,
    key: &str,
    name: &str,
    client: Option<Uuid>,
    created_by: Uuid,
) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO projects (id, key, name, description, client_id, created_by, created_at, updated_at) \
         VALUES ($1, $2, $3, '', $4, $5, now(), now())",
    )
    .bind(id)
    .bind(key)
    .bind(name)
    .bind(client)
    .bind(created_by)
    .execute(pool)
    .await
    .expect("the project is stored");
    id
}

/// One task row of the standard fixture: its project id, number, title, status, kind, assignee, estimate, due date, the
/// instant it was completed (if it was) and the instant it was created.
pub struct TaskRow<'a> {
    pub project: Uuid,
    pub number: i32,
    pub title: &'a str,
    pub status: &'a str,
    pub assignee: Option<Uuid>,
    pub estimate_minutes: Option<i32>,
    pub due_date: Option<&'a str>,
    pub completed_at: Option<&'a str>,
    pub created_at: &'a str,
}

/// Inserts a task through SQL.
pub async fn task(pool: &PgPool, row: TaskRow<'_>) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO tasks (id, project_id, number, title, status, assignee_id, estimate_minutes, due_date, completed_at, \
                            created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8::date, $9::timestamptz, $10::timestamptz, $10::timestamptz)",
    )
    .bind(id)
    .bind(row.project)
    .bind(row.number)
    .bind(row.title)
    .bind(row.status)
    .bind(row.assignee)
    .bind(row.estimate_minutes)
    .bind(row.due_date)
    .bind(row.completed_at)
    .bind(row.created_at)
    .execute(pool)
    .await
    .expect("the task is stored");
    id
}

/// One time entry: the task, the person, the start and end instants (`end` is `None` for a running timer), the work date
/// and zone the entry froze, the billable flag, and whether it was deleted.
pub struct EntryRow<'a> {
    pub task: Uuid,
    pub user: Uuid,
    pub started_at: &'a str,
    pub ended_at: Option<&'a str>,
    pub work_date: &'a str,
    pub zone: &'a str,
    pub billable: bool,
    pub note: &'a str,
    pub deleted: bool,
}

/// Inserts a time entry through SQL. A running timer has `ended_at` null and source `timer`; a finished entry is `manual`.
pub async fn entry(pool: &PgPool, row: EntryRow<'_>) -> Uuid {
    let id = Uuid::now_v7();
    let source = if row.ended_at.is_some() {
        "manual"
    } else {
        "timer"
    };
    sqlx::query(
        "INSERT INTO time_entries (id, task_id, user_id, started_at, ended_at, work_date, timezone, source, note, billable, \
                                   deleted_at, created_at, updated_at) \
         VALUES ($1, $2, $3, $4::timestamptz, $5::timestamptz, $6::date, $7, $8, $9, $10, \
                 CASE WHEN $11 THEN now() END, $4::timestamptz, $4::timestamptz)",
    )
    .bind(id)
    .bind(row.task)
    .bind(row.user)
    .bind(row.started_at)
    .bind(row.ended_at)
    .bind(row.work_date)
    .bind(row.zone)
    .bind(source)
    .bind(row.note)
    .bind(row.billable)
    .bind(row.deleted)
    .execute(pool)
    .await
    .expect("the entry is stored");
    id
}

/// One ticket row: its client, its project (`None`: no project), its assignee (`None`: nobody), its reporter, its kind, priority and
/// status, the stamps the reports read, its creation and its last update (`updated_ago_days`, counted back from the database
/// clock, so the recent-update rule keeps its meaning).
pub struct TicketRow<'a> {
    pub client: Uuid,
    pub project: Option<Uuid>,
    pub assignee: Option<Uuid>,
    pub reporter: Uuid,
    pub kind: &'a str,
    pub priority: &'a str,
    pub status: &'a str,
    pub created_at: &'a str,
    pub first_response_at: Option<&'a str>,
    pub resolved_at: Option<&'a str>,
    pub closed_at: Option<&'a str>,
    pub updated_ago_days: i64,
}

/// Inserts a ticket through SQL and returns its id and number.
pub async fn ticket(pool: &PgPool, row: TicketRow<'_>) -> (Uuid, i32) {
    let id = Uuid::now_v7();
    let number: i32 = sqlx::query_scalar(
        "INSERT INTO tickets (id, client_id, project_id, assignee_id, kind, title, description, status, priority, reporter_id, \
                              source, first_response_at, resolved_at, closed_at, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, 'A ticket of the report fixture', 'Described for the report tests.', $6, $7, $8, 'form', \
                 $9::timestamptz, $10::timestamptz, $11::timestamptz, $12::timestamptz, \
                 now() - make_interval(days => $13::int)) \
         RETURNING number",
    )
    .bind(id)
    .bind(row.client)
    .bind(row.project)
    .bind(row.assignee)
    .bind(row.kind)
    .bind(row.status)
    .bind(row.priority)
    .bind(row.reporter)
    .bind(row.first_response_at)
    .bind(row.resolved_at)
    .bind(row.closed_at)
    .bind(row.created_at)
    .bind(row.updated_ago_days as i32)
    .fetch_one(pool)
    .await
    .expect("the ticket is stored");
    // The reporter has read its own ticket when it was made, as the API records it.
    read_mark(pool, id, row.reporter, row.created_at).await;
    (id, number)
}

/// Sets the read mark of `user` on `ticket` to `at`.
pub async fn read_mark(pool: &PgPool, ticket: Uuid, user: Uuid, at: &str) {
    sqlx::query(
        "INSERT INTO ticket_reads (ticket_id, user_id, last_read_at) VALUES ($1, $2, $3::timestamptz) \
         ON CONFLICT (ticket_id, user_id) DO UPDATE SET last_read_at = EXCLUDED.last_read_at",
    )
    .bind(ticket)
    .bind(user)
    .bind(at)
    .execute(pool)
    .await
    .expect("the read mark is stored");
}

/// Stores a sent public message of `author` on `ticket` at `sent_at`.
pub async fn public_message(pool: &PgPool, ticket: Uuid, author: Uuid, body: &str, sent_at: &str) {
    sqlx::query(
        "INSERT INTO ticket_messages (id, ticket_id, author_id, body, visibility, state, sent_by, sent_at, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, 'public', 'sent', $3, $5::timestamptz, $5::timestamptz, $5::timestamptz)",
    )
    .bind(Uuid::now_v7())
    .bind(ticket)
    .bind(author)
    .bind(body)
    .bind(sent_at)
    .execute(pool)
    .await
    .expect("the message is stored");
}

/// The standard fixture of the report tests: two staff members, two client organisations (Acme with AI consent, Globex
/// without), three projects, eight tasks, twelve counted entries and three deleted or running ones, and eight tickets.
/// Every expected figure of `tests/api/reports.rs` follows from these rows; the comments of this function and of the
/// expectation table are the only place where the rows are explained.
pub async fn standard(pool: &PgPool) -> Fixture {
    let ana = account(
        pool,
        "ana@taskel.test",
        "Ana Admin",
        "America/Costa_Rica",
        UserKind::Staff,
        UserRole::Admin,
        None,
    )
    .await;
    let ben = account(
        pool,
        "ben@taskel.test",
        "Ben Member",
        "Pacific/Kiritimati",
        UserKind::Staff,
        UserRole::Member,
        None,
    )
    .await;
    let acme = seed::client(pool, "Acme", "acme").await;
    let globex = seed::client(pool, "Globex", "globex").await;
    tickets::set_ai_consent(pool, acme, true).await;
    let acme_admin = account(
        pool,
        "acme.admin@acme.test",
        "Acme Admin",
        "America/Costa_Rica",
        UserKind::Client,
        UserRole::ClientAdmin,
        Some(acme),
    )
    .await;
    let acme_user = account(
        pool,
        "acme.user@acme.test",
        "Acme User",
        "America/Costa_Rica",
        UserKind::Client,
        UserRole::ClientUser,
        Some(acme),
    )
    .await;
    let globex_user = account(
        pool,
        "globex.user@globex.test",
        "Globex User",
        "America/Costa_Rica",
        UserKind::Client,
        UserRole::ClientUser,
        Some(globex),
    )
    .await;

    let web = project(pool, "WEB", "Acme website", Some(acme), ana).await;
    let glx = project(pool, "GLX", "Globex integration", Some(globex), ana).await;
    let int = project(pool, "INT", "Internal work", None, ana).await;

    // The tasks. WEB-1 and INT-1 are completed inside the range of the tests (11-02 to 11-15), WEB-4 before it. WEB-2 and
    // GLX-1 are open and due before any test day; WEB-3 is due far in the future and so is not overdue.
    task(
        pool,
        TaskRow {
            project: web,
            number: 1,
            title: "Set up staging",
            status: "done",
            assignee: Some(ana),
            estimate_minutes: Some(120),
            due_date: None,
            completed_at: Some("2026-11-03T18:00:00Z"),
            created_at: "2026-10-28T10:00:00Z",
        },
    )
    .await;
    task(
        pool,
        TaskRow {
            project: web,
            number: 2,
            title: "Fix the form",
            status: "in_progress",
            assignee: Some(ben),
            estimate_minutes: Some(60),
            due_date: Some("2026-11-05"),
            completed_at: None,
            created_at: "2026-11-02T15:00:00Z",
        },
    )
    .await;
    task(
        pool,
        TaskRow {
            project: web,
            number: 3,
            title: "Write copy",
            status: "todo",
            assignee: None,
            estimate_minutes: None,
            due_date: Some("2099-01-01"),
            completed_at: None,
            created_at: "2026-11-09T16:00:00Z",
        },
    )
    .await;
    task(
        pool,
        TaskRow {
            project: web,
            number: 4,
            title: "Migrate posts",
            status: "done",
            assignee: Some(ben),
            estimate_minutes: Some(60),
            due_date: None,
            completed_at: Some("2026-10-20T10:00:00Z"),
            created_at: "2026-10-15T10:00:00Z",
        },
    )
    .await;
    task(
        pool,
        TaskRow {
            project: glx,
            number: 1,
            title: "Export fix",
            status: "in_review",
            assignee: Some(ana),
            estimate_minutes: Some(90),
            due_date: Some("2026-11-03"),
            completed_at: None,
            created_at: "2026-11-06T15:00:00Z",
        },
    )
    .await;
    task(
        pool,
        TaskRow {
            project: glx,
            number: 2,
            title: "Old sync",
            status: "canceled",
            assignee: None,
            estimate_minutes: Some(30),
            due_date: None,
            completed_at: None,
            created_at: "2026-10-30T10:00:00Z",
        },
    )
    .await;
    task(
        pool,
        TaskRow {
            project: int,
            number: 1,
            title: "Backup review",
            status: "done",
            assignee: Some(ben),
            estimate_minutes: Some(60),
            due_date: None,
            completed_at: Some("2026-11-05T20:00:00Z"),
            created_at: "2026-11-04T12:00:00Z",
        },
    )
    .await;
    task(
        pool,
        TaskRow {
            project: int,
            number: 2,
            title: "Handbook",
            status: "backlog",
            assignee: None,
            estimate_minutes: None,
            due_date: None,
            completed_at: None,
            created_at: "2026-11-11T12:00:00Z",
        },
    )
    .await;

    let set_up = task_id(pool, "WEB-1").await;
    let fix_form = task_id(pool, "WEB-2").await;
    let write_copy = task_id(pool, "WEB-3").await;
    let migrate = task_id(pool, "WEB-4").await;
    let export = task_id(pool, "GLX-1").await;
    let backup = task_id(pool, "INT-1").await;
    let handbook = task_id(pool, "INT-2").await;

    // The entries, in the order of the expectation table (E = Ana, B = Ben). Each row's local time is in its own comment.
    // E1: 2026-11-02 09:00 local (Costa Rica), 135 minutes, billable.
    entry(
        pool,
        EntryRow {
            task: set_up,
            user: ana,
            started_at: "2026-11-02T15:00:00Z",
            ended_at: Some("2026-11-02T17:15:00Z"),
            work_date: "2026-11-02",
            zone: "America/Costa_Rica",
            billable: true,
            note: "Kick-off",
            deleted: false,
        },
    )
    .await;
    // B1: 2026-11-02 00:30 local (Kiritimati, UTC+14), which is 2026-11-01 10:30 UTC: its day is 11-02, not the UTC day.
    entry(
        pool,
        EntryRow {
            task: fix_form,
            user: ben,
            started_at: "2026-11-01T10:30:00Z",
            ended_at: Some("2026-11-01T11:30:00Z"),
            work_date: "2026-11-02",
            zone: "Pacific/Kiritimati",
            billable: true,
            note: "Call, then \"write\"",
            deleted: false,
        },
    )
    .await;
    // E2: 2026-11-03 23:30 local (Costa Rica), which is 2026-11-04 05:30 UTC: it counts on 11-03, not on the UTC day.
    entry(
        pool,
        EntryRow {
            task: set_up,
            user: ana,
            started_at: "2026-11-04T05:30:00Z",
            ended_at: Some("2026-11-04T06:15:00Z"),
            work_date: "2026-11-03",
            zone: "America/Costa_Rica",
            billable: true,
            note: "",
            deleted: false,
        },
    )
    .await;
    // B2: 2026-11-04 08:00 local (Kiritimati), 240 minutes, billable.
    entry(
        pool,
        EntryRow {
            task: migrate,
            user: ben,
            started_at: "2026-11-03T18:00:00Z",
            ended_at: Some("2026-11-03T22:00:00Z"),
            work_date: "2026-11-04",
            zone: "Pacific/Kiritimati",
            billable: true,
            note: "+ 240 min",
            deleted: false,
        },
    )
    .await;
    // E3: 2026-11-05 14:00 local (Costa Rica), 90 minutes, not billable.
    entry(
        pool,
        EntryRow {
            task: backup,
            user: ana,
            started_at: "2026-11-05T20:00:00Z",
            ended_at: Some("2026-11-05T21:30:00Z"),
            work_date: "2026-11-05",
            zone: "America/Costa_Rica",
            billable: false,
            note: "Planning; weekly",
            deleted: false,
        },
    )
    .await;
    // B3: 2026-11-06 09:00:00 to 10:15:30 local (Kiritimati): 75 minutes and 30 seconds, which counts 75 whole minutes.
    entry(
        pool,
        EntryRow {
            task: backup,
            user: ben,
            started_at: "2026-11-05T19:00:00Z",
            ended_at: Some("2026-11-05T20:15:30Z"),
            work_date: "2026-11-06",
            zone: "Pacific/Kiritimati",
            billable: true,
            note: "",
            deleted: false,
        },
    )
    .await;
    // E4: 2026-11-06 10:00 local (Costa Rica), 60 minutes, billable, on the Globex project.
    entry(
        pool,
        EntryRow {
            task: export,
            user: ana,
            started_at: "2026-11-06T16:00:00Z",
            ended_at: Some("2026-11-06T17:00:00Z"),
            work_date: "2026-11-06",
            zone: "America/Costa_Rica",
            billable: true,
            note: "=1+1",
            deleted: false,
        },
    )
    .await;
    // B4: 2026-11-07 23:30 local (Kiritimati), 30 minutes, not billable. The note starts with a dash and holds a line break.
    entry(
        pool,
        EntryRow {
            task: fix_form,
            user: ben,
            started_at: "2026-11-07T09:30:00Z",
            ended_at: Some("2026-11-07T10:00:00Z"),
            work_date: "2026-11-07",
            zone: "Pacific/Kiritimati",
            billable: false,
            note: "-x\nsecond",
            deleted: false,
        },
    )
    .await;
    // E7: 2026-11-08 08:00 local (Costa Rica), 30 minutes, not billable, on a Sunday.
    entry(
        pool,
        EntryRow {
            task: backup,
            user: ana,
            started_at: "2026-11-08T14:00:00Z",
            ended_at: Some("2026-11-08T14:30:00Z"),
            work_date: "2026-11-08",
            zone: "America/Costa_Rica",
            billable: false,
            note: "@team review",
            deleted: false,
        },
    )
    .await;
    // E8: 2026-11-10 09:00 local (Costa Rica), 20 seconds: it counts as one whole minute.
    entry(
        pool,
        EntryRow {
            task: set_up,
            user: ana,
            started_at: "2026-11-10T15:00:00Z",
            ended_at: Some("2026-11-10T15:00:20Z"),
            work_date: "2026-11-10",
            zone: "America/Costa_Rica",
            billable: true,
            note: "",
            deleted: false,
        },
    )
    .await;
    // B5: 2026-11-09 10:00 local (Kiritimati), 60 minutes, billable, on WEB-3.
    entry(
        pool,
        EntryRow {
            task: write_copy,
            user: ben,
            started_at: "2026-11-08T20:00:00Z",
            ended_at: Some("2026-11-08T21:00:00Z"),
            work_date: "2026-11-09",
            zone: "Pacific/Kiritimati",
            billable: true,
            note: "",
            deleted: false,
        },
    )
    .await;
    // B7: 2026-11-15 20:00 local (Kiritimati), 45 minutes, billable, the last day of the range.
    entry(
        pool,
        EntryRow {
            task: backup,
            user: ben,
            started_at: "2026-11-15T06:00:00Z",
            ended_at: Some("2026-11-15T06:45:00Z"),
            work_date: "2026-11-15",
            zone: "Pacific/Kiritimati",
            billable: true,
            note: "",
            deleted: false,
        },
    )
    .await;
    // Not counted: E5 (deleted, 120 minutes on 11-06), B6 (deleted, 100 minutes on 11-03), E6 (a running timer on 11-12).
    entry(
        pool,
        EntryRow {
            task: set_up,
            user: ana,
            started_at: "2026-11-06T18:00:00Z",
            ended_at: Some("2026-11-06T20:00:00Z"),
            work_date: "2026-11-06",
            zone: "America/Costa_Rica",
            billable: true,
            note: "deleted",
            deleted: true,
        },
    )
    .await;
    entry(
        pool,
        EntryRow {
            task: fix_form,
            user: ben,
            started_at: "2026-11-03T04:00:00Z",
            ended_at: Some("2026-11-03T05:40:00Z"),
            work_date: "2026-11-03",
            zone: "Pacific/Kiritimati",
            billable: true,
            note: "deleted",
            deleted: true,
        },
    )
    .await;
    entry(
        pool,
        EntryRow {
            task: handbook,
            user: ana,
            started_at: "2026-11-12T15:00:00Z",
            ended_at: None,
            work_date: "2026-11-12",
            zone: "America/Costa_Rica",
            billable: true,
            note: "running",
            deleted: false,
        },
    )
    .await;

    // The tickets, all created inside the range of the tests. T = Acme, G = Globex. Their projects and assignees serve the filtered
    // summaries only, and no unfiltered figure reads them: T1, T2 and T4 are on WEB (T1 and T4 with Ben, T2 with Ana), G1 and G2 are
    // on GLX (G1 with Ana, G2 with nobody), G3 is with Ben and has no project, and T3 and T5 have neither.
    // T1: a bug, resolved; first answered 3 hours after its creation (by Ben) and resolved 48 hours after it.
    let (t1, _) = ticket(
        pool,
        TicketRow {
            client: acme,
            project: Some(web),
            assignee: Some(ben),
            reporter: acme_user,
            kind: "bug",
            priority: "high",
            status: "resolved",
            created_at: "2026-11-02T15:00:00Z",
            first_response_at: Some("2026-11-02T18:00:00Z"),
            resolved_at: Some("2026-11-04T15:00:00Z"),
            closed_at: None,
            updated_ago_days: 1,
        },
    )
    .await;
    public_message(
        pool,
        t1,
        ben,
        "We are looking at the form.",
        "2026-11-02T18:00:00Z",
    )
    .await;
    // T2: a question waiting for the client; first answered 2 hours after its creation, never resolved.
    ticket(
        pool,
        TicketRow {
            client: acme,
            project: Some(web),
            assignee: Some(ana),
            reporter: acme_admin,
            kind: "question",
            priority: "low",
            status: "waiting_client",
            created_at: "2026-11-03T18:00:00Z",
            first_response_at: Some("2026-11-03T20:00:00Z"),
            resolved_at: None,
            closed_at: None,
            updated_ago_days: 2,
        },
    )
    .await;
    // T3: an improvement, new and unanswered.
    ticket(
        pool,
        TicketRow {
            client: acme,
            project: None,
            assignee: None,
            reporter: acme_user,
            kind: "improvement",
            priority: "medium",
            status: "new",
            created_at: "2026-11-05T15:00:00Z",
            first_response_at: None,
            resolved_at: None,
            closed_at: None,
            updated_ago_days: 3,
        },
    )
    .await;
    // T4: a bug, closed; first answered 1 hour after its creation, resolved 24 hours after it.
    ticket(
        pool,
        TicketRow {
            client: acme,
            project: Some(web),
            assignee: Some(ben),
            reporter: acme_user,
            kind: "bug",
            priority: "urgent",
            status: "closed",
            created_at: "2026-11-06T14:00:00Z",
            first_response_at: Some("2026-11-06T15:00:00Z"),
            resolved_at: Some("2026-11-07T14:00:00Z"),
            closed_at: Some("2026-11-08T14:00:00Z"),
            updated_ago_days: 30,
        },
    )
    .await;
    // T5: a bug, new and unanswered, created on 11-10.
    ticket(
        pool,
        TicketRow {
            client: acme,
            project: None,
            assignee: None,
            reporter: acme_user,
            kind: "bug",
            priority: "low",
            status: "new",
            created_at: "2026-11-10T15:00:00Z",
            first_response_at: None,
            resolved_at: None,
            closed_at: None,
            updated_ago_days: 10,
        },
    )
    .await;
    // G1: a bug in progress; first answered 12 hours after its creation.
    let (g1, _) = ticket(
        pool,
        TicketRow {
            client: globex,
            project: Some(glx),
            assignee: Some(ana),
            reporter: globex_user,
            kind: "bug",
            priority: "high",
            status: "in_progress",
            created_at: "2026-11-02T21:00:00Z",
            first_response_at: Some("2026-11-03T09:00:00Z"),
            resolved_at: None,
            closed_at: None,
            updated_ago_days: 1,
        },
    )
    .await;
    // G2: an improvement, rejected after 72 hours; a rejected ticket has no resolution.
    ticket(
        pool,
        TicketRow {
            client: globex,
            project: Some(glx),
            assignee: None,
            reporter: globex_user,
            kind: "improvement",
            priority: "low",
            status: "rejected",
            created_at: "2026-11-04T15:00:00Z",
            first_response_at: Some("2026-11-07T15:00:00Z"),
            resolved_at: None,
            closed_at: Some("2026-11-07T15:00:00Z"),
            updated_ago_days: 9,
        },
    )
    .await;
    // G3: a question, resolved on 11-12 after 72 hours; first answered 1 hour after its creation.
    ticket(
        pool,
        TicketRow {
            client: globex,
            project: None,
            assignee: Some(ben),
            reporter: globex_user,
            kind: "question",
            priority: "medium",
            status: "resolved",
            created_at: "2026-11-09T15:00:00Z",
            first_response_at: Some("2026-11-09T16:00:00Z"),
            resolved_at: Some("2026-11-12T15:00:00Z"),
            closed_at: None,
            updated_ago_days: 3,
        },
    )
    .await;

    // Ana has read T1 and G1 after their last message, so only the others are unread for her.
    read_mark(pool, t1, ana, "2026-11-12T00:00:00Z").await;
    read_mark(pool, g1, ana, "2026-11-12T00:00:00Z").await;

    Fixture {
        ana,
        ben,
        acme_user,
        globex_user,
        acme,
        globex,
    }
}

/// A personal token of `user`, the credential an MCP client or a script holds (AI-facing calls).
pub async fn token(pool: &PgPool, user: Uuid) -> String {
    work::personal_token(pool, user).await
}

/// A web session of `user`.
pub async fn session(pool: &PgPool, user: Uuid) -> String {
    seed::session_for(pool, user).await
}
