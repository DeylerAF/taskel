//! The `seed` command (SPEC section 2; milestone M1). It fills an empty database with development data: one administrator,
//! one member, two client organisations ("Acme", whose ticket text may go to an AI model, and "Globex", whose may not), and
//! a client admin and a client user in each. Tests and the end-to-end suite use the same accounts. Milestone M2 adds the
//! projects `WEB` (Acme) and `INT` (internal), their tasks and two comments, and six finished time entries of the three days
//! before the seed (M2-B). No timer runs after the seed.
//!
//! `seed` refuses to run when `TASKEL_PUBLIC_URL` is not a localhost URL, when `TASKEL_SEED_PASSWORD` is not set, and when the
//! database already has a user. Everything it writes is one transaction, so a refusal or a failure leaves nothing behind.
//!
//! Milestone M3-B adds six tickets of Acme and Globex in six states, with public replies, an internal note, a draft and
//! files. The files are stored under `TASKEL_DATA_DIR/attachments/` before the transaction commits, and removed again if the
//! seed fails.
//!
//! Milestone M4-A adds the data the dashboard shows (`docs/milestones/M4-dashboard.md`): six tasks, two of them completed in the
//! last weeks and four open ones that are overdue, nine tickets of Globex in the last 26 days with their first replies and
//! resolutions, and time entries on every one of the last 28 days. The dates are counted back from the day `seed` runs, so the
//! same run date gives the same data. Tickets of Acme are left as they were: the portal's tests count them.

use std::path::Path;

use chrono::{DateTime, Duration, NaiveTime, Utc};
use serde_json::json;
use sqlx::{PgConnection, PgPool};
use thiserror::Error;
use uuid::Uuid;

pub mod demo;

use crate::{
    auth::passwords,
    config::Config,
    domain::{
        activity::{self, Entry},
        attachments::{self, NewAttachment},
        clients,
        common::{Locale, UserKind, UserRole, Via},
        file_check,
        projects::{self, NewProject},
        tasks::{self, NewTask, TaskKind, TaskPriority, TaskStatus},
        ticket_messages::{self, DraftedVia, MessageState, MessageVisibility, NewMessage},
        tickets::{self, NewTicket, TicketKind, TicketPriority, TicketSource, TicketStatus},
        time::{self, NewEntry, TimeSource},
        users::{self, DEFAULT_TIMEZONE, NewUser},
        validation,
    },
    error::AppError,
};

/// A development account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Account {
    pub email: &'static str,
    pub name: &'static str,
    pub kind: UserKind,
    pub role: UserRole,
    /// The slug of the client of a client user; `None` for staff.
    pub client: Option<&'static str>,
}

/// The development accounts, in the order `seed` creates them. The e-mail addresses are `<role>@<org>.test`.
pub const ACCOUNTS: [Account; 6] = [
    Account {
        email: "admin@taskel.test",
        name: "Taskel Admin",
        kind: UserKind::Staff,
        role: UserRole::Admin,
        client: None,
    },
    Account {
        email: "member@taskel.test",
        name: "Taskel Member",
        kind: UserKind::Staff,
        role: UserRole::Member,
        client: None,
    },
    Account {
        email: "admin@acme.test",
        name: "Acme Admin",
        kind: UserKind::Client,
        role: UserRole::ClientAdmin,
        client: Some("acme"),
    },
    Account {
        email: "user@acme.test",
        name: "Acme User",
        kind: UserKind::Client,
        role: UserRole::ClientUser,
        client: Some("acme"),
    },
    Account {
        email: "admin@globex.test",
        name: "Globex Admin",
        kind: UserKind::Client,
        role: UserRole::ClientAdmin,
        client: Some("globex"),
    },
    Account {
        email: "user@globex.test",
        name: "Globex User",
        kind: UserKind::Client,
        role: UserRole::ClientUser,
        client: Some("globex"),
    },
];

/// A development client: its slug, its name and whether its ticket text may be sent to an AI model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SeedClient {
    slug: &'static str,
    name: &'static str,
    ai_enabled: bool,
}

const CLIENTS: [SeedClient; 2] = [
    SeedClient {
        slug: "acme",
        name: "Acme",
        ai_enabled: true,
    },
    SeedClient {
        slug: "globex",
        name: "Globex",
        ai_enabled: false,
    },
];

/// The seeded screenshot: a 1x1 PNG of 70 bytes, a valid file.
const SEED_PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0x64, 0x60, 0xf8, 0x5f,
    0x0f, 0x00, 0x02, 0x87, 0x01, 0x80, 0xeb, 0x47, 0xba, 0x92, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

/// The seeded plain-text note of a draft.
const SEED_NOTE: &[u8] = b"Check the March export log before answering the client.\n";

/// A message of a seeded ticket, written `hours_after` hours after the ticket by `author` (an e-mail address). It is internal
/// or public, sent or a draft, and it may carry one file.
#[derive(Debug, Clone, Copy)]
struct SeedMessage {
    author: &'static str,
    internal: bool,
    draft: bool,
    body: &'static str,
    hours_after: i64,
    file: Option<(&'static str, &'static [u8])>,
}

/// A development ticket of milestone M3-B: its client slug, its reporter (an e-mail address), its project key, its kind,
/// priority and status, its text, how many days ago it was made, how many days ago it was resolved and closed (if it was),
/// a file on the ticket itself, and its thread in time order.
#[derive(Debug, Clone, Copy)]
struct SeedTicket {
    client: &'static str,
    reporter: &'static str,
    project: Option<&'static str>,
    kind: TicketKind,
    priority: TicketPriority,
    status: TicketStatus,
    title: &'static str,
    description: &'static str,
    days_ago: i64,
    resolved_days_ago: Option<i64>,
    closed_days_ago: Option<i64>,
    file: Option<(&'static str, &'static [u8])>,
    thread: &'static [SeedMessage],
}

/// The development tickets: two of Acme and two of Globex, plus one of Acme and one of Globex that are closed or rejected.
const SEED_TICKETS: [SeedTicket; 6] = [
    SeedTicket {
        client: "acme",
        reporter: "user@acme.test",
        project: Some("WEB"),
        kind: TicketKind::Bug,
        priority: TicketPriority::High,
        status: TicketStatus::InProgress,
        title: "The contact form goes blank",
        description: "After I press Send on the contact form, the page turns blank and no message is sent.",
        days_ago: 5,
        resolved_days_ago: None,
        closed_days_ago: None,
        file: Some(("contact-form-blank.png", SEED_PNG)),
        thread: &[SeedMessage {
            author: "member@taskel.test",
            internal: false,
            draft: false,
            body: "Thank you for the screenshot. We are fixing the validation of the form.",
            hours_after: 30,
            file: None,
        }],
    },
    SeedTicket {
        client: "acme",
        reporter: "admin@acme.test",
        project: None,
        kind: TicketKind::Improvement,
        priority: TicketPriority::Low,
        status: TicketStatus::Triaged,
        title: "A dark theme for the portal",
        description: "Please add a dark theme to the client portal, like the one in the staff app.",
        days_ago: 3,
        resolved_days_ago: None,
        closed_days_ago: None,
        file: None,
        thread: &[SeedMessage {
            author: "member@taskel.test",
            internal: true,
            draft: false,
            body: "Ask design whether the portal palette is ready before we commit to a date.",
            hours_after: 5,
            file: None,
        }],
    },
    SeedTicket {
        client: "acme",
        reporter: "user@acme.test",
        project: None,
        kind: TicketKind::Question,
        priority: TicketPriority::Low,
        status: TicketStatus::WaitingClient,
        title: "Which browsers can our staff use?",
        description: "Which browsers does the portal support for our staff?",
        days_ago: 4,
        resolved_days_ago: None,
        closed_days_ago: None,
        file: None,
        thread: &[
            SeedMessage {
                author: "member@taskel.test",
                internal: false,
                draft: false,
                body: "Which version of Chrome or Safari do your people use?",
                hours_after: 20,
                file: None,
            },
            SeedMessage {
                author: "member@taskel.test",
                internal: false,
                draft: true,
                body: "Draft: ask whether the reports also come from Safari.",
                hours_after: 40,
                file: Some(("draft-notes.txt", SEED_NOTE)),
            },
        ],
    },
    SeedTicket {
        client: "acme",
        reporter: "user@acme.test",
        project: Some("WEB"),
        kind: TicketKind::Bug,
        priority: TicketPriority::Medium,
        status: TicketStatus::Closed,
        title: "Wrong price on the second product",
        description: "The product list shows the old price for the second item.",
        days_ago: 12,
        resolved_days_ago: Some(7),
        closed_days_ago: Some(6),
        file: None,
        thread: &[
            SeedMessage {
                author: "member@taskel.test",
                internal: false,
                draft: false,
                body: "Fixed in release 2.3. Could you check it and tell us?",
                hours_after: 48,
                file: None,
            },
            SeedMessage {
                author: "user@acme.test",
                internal: false,
                draft: false,
                body: "It works now, thank you.",
                hours_after: 96,
                file: Some(("product-list.png", SEED_PNG)),
            },
        ],
    },
    SeedTicket {
        client: "globex",
        reporter: "user@globex.test",
        project: None,
        kind: TicketKind::Bug,
        priority: TicketPriority::High,
        status: TicketStatus::InProgress,
        title: "The March invoice export is empty",
        description: "The monthly invoice export contains no rows for March.",
        days_ago: 2,
        resolved_days_ago: None,
        closed_days_ago: None,
        file: None,
        thread: &[
            SeedMessage {
                author: "admin@taskel.test",
                internal: true,
                draft: false,
                body: "Reproduced with the March data set: the export skips rows without a tax code.",
                hours_after: 6,
                file: None,
            },
            SeedMessage {
                author: "admin@taskel.test",
                internal: false,
                draft: false,
                body: "We are looking into the empty export and will update you tomorrow.",
                hours_after: 8,
                file: None,
            },
        ],
    },
    SeedTicket {
        client: "globex",
        reporter: "admin@globex.test",
        project: None,
        kind: TicketKind::Improvement,
        priority: TicketPriority::Low,
        status: TicketStatus::Rejected,
        title: "API access for our ERP",
        description: "Please give our ERP system read access to the tickets through an API.",
        days_ago: 7,
        resolved_days_ago: None,
        closed_days_ago: Some(2),
        file: None,
        thread: &[SeedMessage {
            author: "admin@taskel.test",
            internal: false,
            draft: false,
            body: "Thank you for the idea. API access for ERP systems is not on the roadmap, so we are closing this request.",
            hours_after: 72,
            file: None,
        }],
    },
];

/// The seeded task linked to a ticket: the title of the task and the index of its ticket in `SEED_TICKETS`.
const TICKET_TASKS: [(&str, usize); 1] = [("Fix the contact form validation", 0)];

/// Why `seed` did not run. Nothing was written in any of these cases.
#[derive(Debug, Error)]
pub enum SeedError {
    #[error("TASKEL_SEED_PASSWORD is not set: seed needs the password of its accounts")]
    MissingPassword,
    #[error("TASKEL_PUBLIC_URL must be a localhost URL for seed, but it is {0}")]
    NotLocalhost(String),
    #[error(
        "the database already has users: seed fills an empty database only. Create an empty database (drop and create it, or use a new name) and run it again"
    )]
    NotEmpty,
    /// `seed --demo` wrote part of the demo data and then failed: the database is not empty any more (milestone M7-A).
    #[error(
        "seed --demo stopped after it had written part of the demo data: {reason}. The database holds those rows now: drop it and create it again before running seed --demo once more"
    )]
    DemoStopped { reason: String },
    #[error("{}", .0.describe())]
    App(#[from] AppError),
    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),
}

/// True when `url` names this machine: its host is `localhost`, `127.0.0.1` or `[::1]`, with any port and path. A URL
/// with user information is refused, so a host cannot hide behind `@`.
pub fn is_localhost_url(url: &str) -> bool {
    let Some(rest) = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
    else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.contains('@') {
        return false;
    }
    let host = match authority.strip_prefix('[') {
        Some(bracketed) => match bracketed.split_once(']') {
            Some((host, after)) if after.is_empty() || after.starts_with(':') => host,
            _ => return false,
        },
        None => authority.split(':').next().unwrap_or_default(),
    };
    matches!(
        host.to_ascii_lowercase().as_str(),
        "localhost" | "127.0.0.1" | "::1"
    )
}

/// The name of a role as the API spells it.
pub fn role_label(role: UserRole) -> &'static str {
    match role {
        UserRole::Admin => "admin",
        UserRole::Member => "member",
        UserRole::ClientAdmin => "client_admin",
        UserRole::ClientUser => "client_user",
    }
}

/// A development project: its key, name, the slug of its client (`None`: internal) and its description.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SeedProject {
    key: &'static str,
    name: &'static str,
    client: Option<&'static str>,
    description: &'static str,
}

/// The development projects of milestone M2: `WEB` belongs to Acme, `INT` is internal.
const PROJECTS: [SeedProject; 2] = [
    SeedProject {
        key: "WEB",
        name: "Acme website",
        client: Some("acme"),
        description: "The public website of Acme and its contact form.",
    },
    SeedProject {
        key: "INT",
        name: "Internal",
        client: None,
        description: "Work of the company itself.",
    },
];

/// A development task: its project key, title, status, priority, kind, the e-mail of its assignee (`None`: nobody), its
/// estimate in minutes, and its due date in days from the day of the seed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SeedTask {
    project: &'static str,
    title: &'static str,
    status: TaskStatus,
    priority: TaskPriority,
    kind: TaskKind,
    assignee: Option<&'static str>,
    estimate_minutes: Option<i32>,
    due_in_days: Option<i64>,
}

/// The development tasks, numbered by their project in this order (`WEB-1` is the first `WEB` row).
const TASKS: [SeedTask; 8] = [
    SeedTask {
        project: "WEB",
        title: "Set up the staging server",
        status: TaskStatus::Done,
        priority: TaskPriority::High,
        kind: TaskKind::Task,
        assignee: Some("member@taskel.test"),
        estimate_minutes: Some(180),
        due_in_days: None,
    },
    SeedTask {
        project: "WEB",
        title: "Fix the contact form validation",
        status: TaskStatus::InProgress,
        priority: TaskPriority::Urgent,
        kind: TaskKind::Bug,
        assignee: Some("member@taskel.test"),
        estimate_minutes: Some(90),
        due_in_days: Some(2),
    },
    SeedTask {
        project: "WEB",
        title: "Write the onboarding copy",
        status: TaskStatus::Todo,
        priority: TaskPriority::Medium,
        kind: TaskKind::Task,
        assignee: None,
        estimate_minutes: None,
        due_in_days: Some(7),
    },
    SeedTask {
        project: "WEB",
        title: "Make the navigation work on phones",
        status: TaskStatus::Backlog,
        priority: TaskPriority::Low,
        kind: TaskKind::Improvement,
        assignee: None,
        estimate_minutes: Some(240),
        due_in_days: None,
    },
    SeedTask {
        project: "WEB",
        title: "Migrate the old blog posts",
        status: TaskStatus::InReview,
        priority: TaskPriority::Medium,
        kind: TaskKind::Task,
        assignee: Some("admin@taskel.test"),
        estimate_minutes: Some(300),
        due_in_days: Some(5),
    },
    SeedTask {
        project: "INT",
        title: "Review the backup routine",
        status: TaskStatus::Todo,
        priority: TaskPriority::High,
        kind: TaskKind::Task,
        assignee: Some("admin@taskel.test"),
        estimate_minutes: Some(60),
        due_in_days: Some(3),
    },
    SeedTask {
        project: "INT",
        title: "Update the team handbook",
        status: TaskStatus::Backlog,
        priority: TaskPriority::Low,
        kind: TaskKind::Improvement,
        assignee: Some("member@taskel.test"),
        estimate_minutes: None,
        due_in_days: None,
    },
    SeedTask {
        project: "INT",
        title: "Try the new invoice tool",
        status: TaskStatus::Canceled,
        priority: TaskPriority::Medium,
        kind: TaskKind::Task,
        assignee: None,
        estimate_minutes: None,
        due_in_days: None,
    },
];

/// The development comments: (task key, author e-mail, body).
const COMMENTS: [(&str, &str, &str); 2] = [
    (
        "WEB-2",
        "member@taskel.test",
        "Reproduced in Safari: the message disappears after the second try.",
    ),
    (
        "WEB-5",
        "admin@taskel.test",
        "The export of the old posts is in the shared folder.",
    ),
];

/// A development time entry (milestone M2-B): a finished entry on a day before the seed, in the default time zone. `start`
/// is the local start as (hour, minute). Entries of the seed never run, so the first timer of a fresh database starts clean.
struct SeedEntry {
    task: &'static str,
    owner: &'static str,
    days_ago: i64,
    start: (u32, u32),
    minutes: i64,
    note: &'static str,
}

const TIME_ENTRIES: [SeedEntry; 6] = [
    SeedEntry {
        task: "WEB-1",
        owner: "member@taskel.test",
        days_ago: 3,
        start: (9, 0),
        minutes: 135,
        note: "Kick-off and scope",
    },
    SeedEntry {
        task: "WEB-2",
        owner: "member@taskel.test",
        days_ago: 3,
        start: (11, 30),
        minutes: 95,
        note: "",
    },
    SeedEntry {
        task: "INT-1",
        owner: "admin@taskel.test",
        days_ago: 2,
        start: (8, 45),
        minutes: 60,
        note: "Weekly planning",
    },
    SeedEntry {
        task: "WEB-1",
        owner: "member@taskel.test",
        days_ago: 2,
        start: (9, 15),
        minutes: 240,
        note: "Layout of the board",
    },
    SeedEntry {
        task: "INT-2",
        owner: "admin@taskel.test",
        days_ago: 1,
        start: (14, 0),
        minutes: 45,
        note: "",
    },
    SeedEntry {
        task: "WEB-3",
        owner: "member@taskel.test",
        days_ago: 1,
        start: (10, 0),
        minutes: 180,
        note: "Review of the first draft",
    },
];

/// A development task of the reports (milestone M4-A): its project, title, status, priority, kind, the e-mail of its assignee,
/// its estimate in minutes, the days ago it was due (`None`: no due date), the days ago it was completed (`None`: not completed)
/// and the days ago it was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ReportTask {
    project: &'static str,
    title: &'static str,
    status: TaskStatus,
    priority: TaskPriority,
    kind: TaskKind,
    assignee: Option<&'static str>,
    estimate_minutes: Option<i32>,
    due_days_ago: Option<i64>,
    completed_days_ago: Option<i64>,
    created_days_ago: i64,
}

/// The development tasks of the reports (M4-A), after `TASKS`: WEB-6 to WEB-9, INT-4 and INT-5. Four are open and overdue,
/// three were completed in the last weeks, and two of the completed ones have an estimate the entries of the seed overrun or keep.
const REPORT_TASKS: [ReportTask; 6] = [
    ReportTask {
        project: "WEB",
        title: "Revise the footer",
        status: TaskStatus::InProgress,
        priority: TaskPriority::High,
        kind: TaskKind::Task,
        assignee: Some("member@taskel.test"),
        estimate_minutes: Some(120),
        due_days_ago: Some(4),
        completed_days_ago: None,
        created_days_ago: 20,
    },
    ReportTask {
        project: "WEB",
        title: "Check the sitemap",
        status: TaskStatus::InReview,
        priority: TaskPriority::Medium,
        kind: TaskKind::Task,
        assignee: Some("admin@taskel.test"),
        estimate_minutes: None,
        due_days_ago: Some(2),
        completed_days_ago: None,
        created_days_ago: 12,
    },
    ReportTask {
        project: "WEB",
        title: "Publish the spring offer",
        status: TaskStatus::Done,
        priority: TaskPriority::Medium,
        kind: TaskKind::Improvement,
        assignee: Some("admin@taskel.test"),
        estimate_minutes: Some(120),
        due_days_ago: None,
        completed_days_ago: Some(6),
        created_days_ago: 15,
    },
    ReportTask {
        project: "WEB",
        title: "Rewrite the FAQ",
        status: TaskStatus::Done,
        priority: TaskPriority::Low,
        kind: TaskKind::Task,
        assignee: Some("member@taskel.test"),
        estimate_minutes: Some(90),
        due_days_ago: None,
        completed_days_ago: Some(13),
        created_days_ago: 18,
    },
    ReportTask {
        project: "INT",
        title: "Order the printer toner",
        status: TaskStatus::Todo,
        priority: TaskPriority::Low,
        kind: TaskKind::Task,
        assignee: Some("admin@taskel.test"),
        estimate_minutes: None,
        due_days_ago: Some(9),
        completed_days_ago: None,
        created_days_ago: 14,
    },
    ReportTask {
        project: "INT",
        title: "Renew the domain",
        status: TaskStatus::Done,
        priority: TaskPriority::Medium,
        kind: TaskKind::Task,
        assignee: Some("member@taskel.test"),
        estimate_minutes: None,
        due_days_ago: None,
        completed_days_ago: Some(20),
        created_days_ago: 25,
    },
];

/// The development tickets of the reports (M4-A): nine of Globex, made 0 to 26 days ago. Globex has no AI consent, so the
/// AI-facing reports leave them out, and the session reports count them. Their first public replies come 4 to 72 hours after
/// they were made, and three of them are resolved.
const REPORT_TICKETS: [SeedTicket; 9] = [
    SeedTicket {
        client: "globex",
        reporter: "user@globex.test",
        project: None,
        kind: TicketKind::Bug,
        priority: TicketPriority::High,
        status: TicketStatus::Closed,
        title: "The export stops at page two",
        description: "The monthly export ends after the second page of rows.",
        days_ago: 26,
        resolved_days_ago: Some(22),
        closed_days_ago: Some(21),
        file: None,
        thread: &[SeedMessage {
            author: "admin@taskel.test",
            internal: false,
            draft: false,
            body: "We reproduced it and are fixing the paging.",
            hours_after: 4,
            file: None,
        }],
    },
    SeedTicket {
        client: "globex",
        reporter: "admin@globex.test",
        project: None,
        kind: TicketKind::Improvement,
        priority: TicketPriority::Medium,
        status: TicketStatus::Resolved,
        title: "Add a total row to the invoice list",
        description: "The invoice list should show a total row at the bottom.",
        days_ago: 21,
        resolved_days_ago: Some(19),
        closed_days_ago: None,
        file: None,
        thread: &[SeedMessage {
            author: "member@taskel.test",
            internal: false,
            draft: false,
            body: "Added in the next release. Could you check the layout?",
            hours_after: 30,
            file: None,
        }],
    },
    SeedTicket {
        client: "globex",
        reporter: "user@globex.test",
        project: None,
        kind: TicketKind::Question,
        priority: TicketPriority::Low,
        status: TicketStatus::Rejected,
        title: "Can we get a copy of the audit log?",
        description: "We need a copy of the audit log of the last year.",
        days_ago: 17,
        resolved_days_ago: None,
        closed_days_ago: Some(15),
        file: None,
        thread: &[SeedMessage {
            author: "admin@taskel.test",
            internal: false,
            draft: false,
            body: "The audit log is kept for internal use only, so we are closing this request.",
            hours_after: 72,
            file: None,
        }],
    },
    SeedTicket {
        client: "globex",
        reporter: "admin@globex.test",
        project: None,
        kind: TicketKind::Bug,
        priority: TicketPriority::High,
        status: TicketStatus::WaitingClient,
        title: "Login fails with the new password",
        description: "After the password change, the login page says the password is wrong.",
        days_ago: 13,
        resolved_days_ago: None,
        closed_days_ago: None,
        file: None,
        thread: &[SeedMessage {
            author: "member@taskel.test",
            internal: false,
            draft: false,
            body: "Which browser are you using? We need its version.",
            hours_after: 8,
            file: None,
        }],
    },
    SeedTicket {
        client: "globex",
        reporter: "user@globex.test",
        project: None,
        kind: TicketKind::Bug,
        priority: TicketPriority::Urgent,
        status: TicketStatus::InProgress,
        title: "The reports page is slow",
        description: "The reports page takes more than a minute to open.",
        days_ago: 9,
        resolved_days_ago: None,
        closed_days_ago: None,
        file: None,
        thread: &[
            SeedMessage {
                author: "member@taskel.test",
                internal: true,
                draft: false,
                body: "Check the query plan of the reports before we answer.",
                hours_after: 2,
                file: None,
            },
            SeedMessage {
                author: "admin@taskel.test",
                internal: false,
                draft: false,
                body: "We are looking at the reports page today.",
                hours_after: 5,
                file: None,
            },
        ],
    },
    SeedTicket {
        client: "globex",
        reporter: "user@globex.test",
        project: None,
        kind: TicketKind::Improvement,
        priority: TicketPriority::Low,
        status: TicketStatus::Triaged,
        title: "Dark mode for the invoice view",
        description: "A dark theme for the invoice view would help at night.",
        days_ago: 6,
        resolved_days_ago: None,
        closed_days_ago: None,
        file: None,
        thread: &[],
    },
    SeedTicket {
        client: "globex",
        reporter: "admin@globex.test",
        project: None,
        kind: TicketKind::Question,
        priority: TicketPriority::Medium,
        status: TicketStatus::Resolved,
        title: "Where are the monthly reports stored?",
        description: "Please tell us where the monthly reports are kept.",
        days_ago: 3,
        resolved_days_ago: Some(1),
        closed_days_ago: None,
        file: None,
        thread: &[SeedMessage {
            author: "member@taskel.test",
            internal: false,
            draft: false,
            body: "They are in the reports folder of the portal.",
            hours_after: 10,
            file: None,
        }],
    },
    SeedTicket {
        client: "globex",
        reporter: "user@globex.test",
        project: None,
        kind: TicketKind::Bug,
        priority: TicketPriority::Low,
        status: TicketStatus::New,
        title: "Typo in the invoice footer",
        description: "The footer says Recieved instead of Received.",
        days_ago: 1,
        resolved_days_ago: None,
        closed_days_ago: None,
        file: None,
        thread: &[],
    },
    SeedTicket {
        client: "globex",
        reporter: "admin@globex.test",
        project: None,
        kind: TicketKind::Question,
        priority: TicketPriority::Low,
        status: TicketStatus::New,
        title: "Access for a new colleague",
        description: "Please create an account for our new colleague in finance.",
        days_ago: 0,
        resolved_days_ago: None,
        closed_days_ago: None,
        file: None,
        thread: &[],
    },
];

/// How many days of time entries the seed writes, today included (milestone M4-A).
const REPORT_DAYS: i64 = 28;

/// One finished time entry of the seed: its person and task, the local day and start (hour, minute) in the default zone, its
/// minutes and whether it is billable.
struct LoggedTime {
    owner: Uuid,
    task_id: Uuid,
    day: chrono::NaiveDate,
    start: (u32, u32),
    minutes: i64,
    billable: bool,
}

/// Logs one finished time entry of the seed in `zone`, with its activity row (the time service writes both).
async fn log_time(
    conn: &mut PgConnection,
    zone: chrono_tz::Tz,
    entry: LoggedTime,
    now: DateTime<Utc>,
) -> Result<(), SeedError> {
    let (hour, minute) = entry.start;
    let start_time = NaiveTime::from_hms_opt(hour, minute, 0)
        .ok_or_else(|| AppError::Internal("a seed start time is not a time".to_owned()))?;
    let started_at = time::instant_at(zone, entry.day, start_time, "start_time")?;
    let minutes = entry.minutes;
    let id = time::insert(
        conn,
        &NewEntry {
            task_id: entry.task_id,
            user_id: entry.owner,
            started_at,
            ended_at: Some(started_at + Duration::minutes(minutes)),
            work_date: entry.day,
            timezone: zone.name().to_owned(),
            source: TimeSource::Manual,
            note: String::new(),
            billable: entry.billable,
        },
        now,
    )
    .await?;
    activity::record(
        conn,
        Entry {
            actor_id: None,
            via: Via::System,
            client_label: None,
            entity_type: "time_entry",
            entity_id: Some(id),
            action: "time.logged",
            data: json!({ "minutes": minutes, "work_date": entry.day }),
        },
        now,
    )
    .await?;
    Ok(())
}

/// The id of the development account with `email`.
fn account_id(accounts: &[(&'static str, Uuid)], email: &str) -> Result<Uuid, AppError> {
    accounts
        .iter()
        .find(|(known, _)| *known == email)
        .map(|(_, id)| *id)
        .ok_or_else(|| AppError::Internal(format!("seed account {email} is missing")))
}

/// The id of the seed row `key` in `pairs`. A missing row is an internal error, because the seed writes every row it names.
fn lookup(pairs: &[(&'static str, Uuid)], key: &str) -> Result<Uuid, AppError> {
    pairs
        .iter()
        .find(|(known, _)| *known == key)
        .map(|(_, id)| *id)
        .ok_or_else(|| AppError::Internal(format!("seed row {key} is missing")))
}

/// True when the seed account `email` is a member of staff.
fn is_staff(email: &str) -> bool {
    ACCOUNTS
        .iter()
        .any(|account| account.email == email && account.kind == UserKind::Staff)
}

/// A file that the seed attaches: the ticket and the message it hangs on, the ticket's key, the uploader, the name and bytes
/// of the file, and the moment of the upload.
struct SeedUpload<'a> {
    ticket_id: Uuid,
    ticket_key: String,
    message: Option<Uuid>,
    uploader: Uuid,
    name: &'a str,
    bytes: &'static [u8],
    at: DateTime<Utc>,
}

/// Stores a seeded file under the data directory, writes its attachment row and its activity row. The storage key is added to
/// `stored` before the row is written, so a failed seed removes the file.
async fn attach(
    conn: &mut PgConnection,
    data_dir: &Path,
    stored: &mut Vec<String>,
    upload: SeedUpload<'_>,
    now: DateTime<Utc>,
) -> Result<(), SeedError> {
    let kind = file_check::detect(upload.bytes)
        .ok_or_else(|| AppError::Internal("a seed file has no accepted type".to_owned()))?;
    let storage_key = attachments::new_storage_key();
    attachments::store(data_dir, &storage_key, upload.bytes.to_vec()).await?;
    stored.push(storage_key.clone());
    let id = Uuid::now_v7();
    attachments::insert(
        conn,
        &NewAttachment {
            id,
            ticket_id: upload.ticket_id,
            message_id: upload.message,
            uploader_id: Some(upload.uploader),
            file_name: file_check::clean_file_name(upload.name, kind),
            content_type: kind.content_type().to_owned(),
            size_bytes: i64::try_from(upload.bytes.len()).unwrap_or(i64::MAX),
            storage_key,
            created_at: upload.at,
        },
    )
    .await?;
    activity::record(
        conn,
        Entry {
            actor_id: None,
            via: Via::System,
            client_label: None,
            entity_type: "ticket",
            entity_id: Some(upload.ticket_id),
            action: "ticket.attachment_added",
            data: json!({
                "key": upload.ticket_key,
                "attachment_id": id,
                "file_name": upload.name,
                "message_id": upload.message,
            }),
        },
        now,
    )
    .await?;
    Ok(())
}

/// Writes the development tickets into the seed's transaction and returns the id and the number of each one, in the order of
/// `SEED_TICKETS`. A ticket gets its creation row, its reporter's read mark, its thread with the sent times the seed sets, its
/// draft, its files and their activity rows. The thread is in time order, so the first public reply of staff is its first
/// response.
async fn seed_tickets(
    conn: &mut PgConnection,
    data_dir: &Path,
    stored: &mut Vec<String>,
    clients: &[(&'static str, Uuid)],
    accounts: &[(&'static str, Uuid)],
    projects: &[(&'static str, Uuid)],
    now: DateTime<Utc>,
) -> Result<Vec<(Uuid, i32)>, SeedError> {
    let mut made = Vec::with_capacity(SEED_TICKETS.len() + REPORT_TICKETS.len());
    for seed in SEED_TICKETS.into_iter().chain(REPORT_TICKETS) {
        let created_at = now - Duration::days(seed.days_ago);
        let resolved_at = seed
            .resolved_days_ago
            .map(|days| now - Duration::days(days));
        let closed_at = seed.closed_days_ago.map(|days| now - Duration::days(days));
        let client_id = lookup(clients, seed.client)?;
        let reporter = account_id(accounts, seed.reporter)?;
        let project_id = seed.project.map(|key| lookup(projects, key)).transpose()?;
        let mut first_response_at = None;
        let mut updated_at = created_at;
        for message in seed.thread.iter().filter(|message| !message.draft) {
            let at = created_at + Duration::hours(message.hours_after);
            if !message.internal {
                updated_at = updated_at.max(at);
                if is_staff(message.author) {
                    first_response_at = first_response_at.or(Some(at));
                }
            }
        }
        updated_at = updated_at
            .max(resolved_at.unwrap_or(created_at))
            .max(closed_at.unwrap_or(created_at));

        let (ticket_id, number) = tickets::insert(
            conn,
            &NewTicket {
                client_id,
                project_id,
                kind: seed.kind,
                title: seed.title.to_owned(),
                description: seed.description.to_owned(),
                steps_to_reproduce: String::new(),
                expected_behavior: String::new(),
                actual_behavior: String::new(),
                environment: String::new(),
                status: seed.status,
                priority: seed.priority,
                reporter_id: Some(reporter),
                assignee_id: None,
                source: TicketSource::Form,
                first_response_at,
                resolved_at,
                closed_at,
                created_at,
                updated_at,
            },
        )
        .await?;
        let key = tickets::key_of(number);
        activity::record(
            conn,
            Entry {
                actor_id: None,
                via: Via::System,
                client_label: None,
                entity_type: "ticket",
                entity_id: Some(ticket_id),
                action: "ticket.created",
                data: json!({
                    "key": key,
                    "kind": seed.kind,
                    "source": TicketSource::Form,
                    "title": seed.title,
                }),
            },
            now,
        )
        .await?;
        tickets::set_read_mark(conn, ticket_id, reporter, created_at).await?;
        if let Some((name, bytes)) = seed.file {
            let upload = SeedUpload {
                ticket_id,
                ticket_key: key.clone(),
                message: None,
                uploader: reporter,
                name,
                bytes,
                at: created_at,
            };
            attach(conn, data_dir, stored, upload, now).await?;
        }

        for message in seed.thread {
            let author = account_id(accounts, message.author)?;
            let at = created_at + Duration::hours(message.hours_after);
            let visibility = if message.internal {
                MessageVisibility::Internal
            } else {
                MessageVisibility::Public
            };
            let state = if message.draft {
                MessageState::Draft
            } else {
                MessageState::Sent
            };
            let message_id = ticket_messages::insert(
                conn,
                &NewMessage {
                    ticket_id,
                    author_id: Some(author),
                    body: message.body.to_owned(),
                    visibility,
                    state,
                    drafted_via: message.draft.then_some(DraftedVia::Web),
                    sent_by: (!message.draft).then_some(author),
                    sent_at: (!message.draft).then_some(at),
                    created_at: at,
                },
            )
            .await?;
            let action = if message.draft {
                "ticket.draft_created"
            } else {
                "ticket.message_added"
            };
            activity::record(
                conn,
                Entry {
                    actor_id: None,
                    via: Via::System,
                    client_label: None,
                    entity_type: "ticket",
                    entity_id: Some(ticket_id),
                    action,
                    data: json!({
                        "key": key,
                        "message_id": message_id,
                        "visibility": visibility,
                        "drafted_via": message.draft.then_some(DraftedVia::Web),
                    }),
                },
                now,
            )
            .await?;
            if let Some((name, bytes)) = message.file {
                let upload = SeedUpload {
                    ticket_id,
                    ticket_key: key.clone(),
                    message: Some(message_id),
                    uploader: author,
                    name,
                    bytes,
                    at,
                };
                attach(conn, data_dir, stored, upload, now).await?;
            }
        }
        made.push((ticket_id, number));
    }
    Ok(made)
}

/// Writes the development projects, tasks and comments into the seed's transaction. Every row gets its activity row, with
/// the system as the channel and no actor, as the seed writes its clients and accounts.
async fn seed_work(
    conn: &mut PgConnection,
    clients: &[(&'static str, Uuid)],
    accounts: &[(&'static str, Uuid)],
    data_dir: &Path,
    stored: &mut Vec<String>,
    now: DateTime<Utc>,
) -> Result<(), SeedError> {
    let admin = account_id(accounts, "admin@taskel.test")?;
    let mut project_ids: Vec<(&'static str, Uuid)> = Vec::with_capacity(PROJECTS.len());
    for project in PROJECTS {
        let client_id = project.client.and_then(|slug| {
            clients
                .iter()
                .find(|(known, _)| *known == slug)
                .map(|(_, id)| *id)
        });
        let id = projects::insert(
            conn,
            &NewProject {
                key: project.key.to_owned(),
                name: project.name.to_owned(),
                description: project.description.to_owned(),
                client_id,
                lead_id: None,
                created_by: Some(admin),
            },
            now,
        )
        .await?;
        project_ids.push((project.key, id));
        activity::record(
            conn,
            Entry {
                actor_id: None,
                via: Via::System,
                client_label: None,
                entity_type: "project",
                entity_id: Some(id),
                action: "project.created",
                data: json!({ "key": project.key }),
            },
            now,
        )
        .await?;
    }

    let tickets_made =
        seed_tickets(conn, data_dir, stored, clients, accounts, &project_ids, now).await?;
    let mut keys: Vec<(String, Uuid)> = Vec::with_capacity(TASKS.len());
    for task in TASKS {
        let assignee_id = task
            .assignee
            .map(|email| account_id(accounts, email))
            .transpose()?;
        let due_date = task
            .due_in_days
            .map(|days| now.date_naive() + Duration::days(days));
        let ticket = TICKET_TASKS
            .iter()
            .find(|(title, _)| *title == task.title)
            .map(|(_, index)| {
                tickets_made
                    .get(*index)
                    .copied()
                    .ok_or_else(|| AppError::Internal("a seed ticket is missing".to_owned()))
            })
            .transpose()?;
        let created = tasks::insert(
            conn,
            task.project,
            &NewTask {
                title: task.title.to_owned(),
                description: String::new(),
                status: task.status,
                priority: task.priority,
                kind: task.kind,
                assignee_id,
                estimate_minutes: task.estimate_minutes,
                due_date,
                ticket_id: ticket.map(|(id, _)| id),
            },
            Some(admin),
            now,
        )
        .await?;
        let key = created.key.to_string();
        activity::record(
            conn,
            Entry {
                actor_id: None,
                via: Via::System,
                client_label: None,
                entity_type: "task",
                entity_id: Some(created.id),
                action: "task.created",
                data: json!({ "key": key, "title": task.title }),
            },
            now,
        )
        .await?;
        if let Some((ticket_id, number)) = ticket {
            activity::record(
                conn,
                Entry {
                    actor_id: None,
                    via: Via::System,
                    client_label: None,
                    entity_type: "ticket",
                    entity_id: Some(ticket_id),
                    action: "ticket.task_created",
                    data: json!({ "key": tickets::key_of(number), "task": created.key.to_string() }),
                },
                now,
            )
            .await?;
        }
        keys.push((key, created.id));
    }

    let zone = validation::timezone(DEFAULT_TIMEZONE)?;
    let today = now.with_timezone(&zone).date_naive();
    for task in REPORT_TASKS {
        let assignee_id = task
            .assignee
            .map(|email| account_id(accounts, email))
            .transpose()?;
        let created_at = now - Duration::days(task.created_days_ago);
        let completed_at = task
            .completed_days_ago
            .map(|days| now - Duration::days(days));
        let at = completed_at.unwrap_or(created_at);
        let due_date = task.due_days_ago.map(|days| today - Duration::days(days));
        let created = tasks::insert(
            conn,
            task.project,
            &NewTask {
                title: task.title.to_owned(),
                description: String::new(),
                status: task.status,
                priority: task.priority,
                kind: task.kind,
                assignee_id,
                estimate_minutes: task.estimate_minutes,
                due_date,
                ticket_id: None,
            },
            Some(admin),
            at,
        )
        .await?;
        // A completed task keeps the day it was made, which `tasks::insert` cannot set: it stamps the creation with its `now`.
        sqlx::query("UPDATE tasks SET created_at = $2 WHERE id = $1")
            .bind(created.id)
            .bind(created_at)
            .execute(&mut *conn)
            .await?;
        let key = created.key.to_string();
        activity::record(
            conn,
            Entry {
                actor_id: None,
                via: Via::System,
                client_label: None,
                entity_type: "task",
                entity_id: Some(created.id),
                action: "task.created",
                data: json!({ "key": key, "title": task.title }),
            },
            at,
        )
        .await?;
        keys.push((key, created.id));
    }

    for (key, email, body) in COMMENTS {
        let task_id = keys
            .iter()
            .find(|(known, _)| known == key)
            .map(|(_, id)| *id)
            .ok_or_else(|| AppError::Internal(format!("seed task {key} is missing")))?;
        let author = account_id(accounts, email)?;
        let comment_id = tasks::insert_comment(conn, task_id, Some(author), body, now).await?;
        activity::record(
            conn,
            Entry {
                actor_id: None,
                via: Via::System,
                client_label: None,
                entity_type: "task",
                entity_id: Some(task_id),
                action: "task.commented",
                data: json!({ "key": key, "comment_id": comment_id }),
            },
            now,
        )
        .await?;
    }

    // The time entries are written through the time service, in the default zone of the accounts, on the three days
    // before `now`. Each one gets its activity row, with the system as the channel.
    for entry in TIME_ENTRIES {
        let task_id = keys
            .iter()
            .find(|(known, _)| known == entry.task)
            .map(|(_, id)| *id)
            .ok_or_else(|| AppError::Internal(format!("seed task {} is missing", entry.task)))?;
        let owner = account_id(accounts, entry.owner)?;
        let day = today - Duration::days(entry.days_ago);
        let (hour, minute) = entry.start;
        let start = NaiveTime::from_hms_opt(hour, minute, 0)
            .ok_or_else(|| AppError::Internal("a seed start time is not a time".to_owned()))?;
        let started_at = time::instant_at(zone, day, start, "start_time")?;
        let id = time::insert(
            conn,
            &NewEntry {
                task_id,
                user_id: owner,
                started_at,
                ended_at: Some(started_at + Duration::minutes(entry.minutes)),
                work_date: day,
                timezone: zone.name().to_owned(),
                source: TimeSource::Manual,
                note: entry.note.to_owned(),
                billable: true,
            },
            now,
        )
        .await?;
        activity::record(
            conn,
            Entry {
                actor_id: None,
                via: Via::System,
                client_label: None,
                entity_type: "time_entry",
                entity_id: Some(id),
                action: "time.logged",
                data: json!({ "key": entry.task, "minutes": entry.minutes, "work_date": day }),
            },
            now,
        )
        .await?;
    }
    // The entries of the reports (M4-A), on each of the last 28 days, today included. Every day has one entry of each member of
    // staff in the middle of the day, and every other day a second entry of the administrator in the afternoon. Minutes and
    // billable time vary by day. One day, five days ago, has a member's 45-minute entry that starts at 23:30 (the work date is the
    // day it starts). The task of an entry is taken from a fixed list, so the same run date gives the same rows.
    let admin_tasks = ["WEB-2", "INT-1", "WEB-8", "WEB-7", "INT-4", "WEB-1"];
    let member_tasks = ["WEB-6", "WEB-4", "INT-5", "WEB-9", "INT-2", "WEB-2"];
    let member = account_id(accounts, "member@taskel.test")?;
    for days_ago in 0..REPORT_DAYS {
        let day = today - Duration::days(days_ago);
        let step = usize::try_from(days_ago).unwrap_or(0);
        let mut plan = vec![
            (
                admin,
                admin_tasks[step % admin_tasks.len()],
                (10, 0),
                60 + 15 * (days_ago % 5),
                days_ago % 3 != 0,
            ),
            (
                member,
                member_tasks[step % member_tasks.len()],
                (13, 0),
                45 + 15 * (days_ago % 4),
                days_ago % 3 != 1,
            ),
        ];
        if days_ago % 2 == 0 {
            plan.push((
                admin,
                admin_tasks[(step + 1) % admin_tasks.len()],
                (15, 0),
                30,
                true,
            ));
        }
        if days_ago == 5 {
            plan.push((member, member_tasks[0], (23, 30), 45, true));
        }
        for (owner, task, start, minutes, billable) in plan {
            let task_id = keys
                .iter()
                .find(|(known, _)| known == task)
                .map(|(_, id)| *id)
                .ok_or_else(|| AppError::Internal(format!("seed task {task} is missing")))?;
            let logged = LoggedTime {
                owner,
                task_id,
                day,
                start,
                minutes,
                billable,
            };
            log_time(conn, zone, logged, now).await?;
        }
    }
    Ok(())
}

/// Creates the development data in one transaction and returns the accounts it created. It checks the refusals first:
/// the localhost URL, the seed password, and an empty `users` table (the table is locked, so two seeds cannot race).
pub async fn run(
    db: &PgPool,
    config: &Config,
    now: DateTime<Utc>,
) -> Result<Vec<Account>, SeedError> {
    if !is_localhost_url(&config.public_url) {
        return Err(SeedError::NotLocalhost(config.public_url.clone()));
    }
    let password = config
        .seed_password
        .as_deref()
        .ok_or(SeedError::MissingPassword)?;
    for account in &ACCOUNTS {
        validation::new_password("password", password, account.email)?;
    }
    let hash = passwords::hash_blocking(password.to_owned()).await?;

    let mut tx = db.begin().await?;
    // The files are stored before the rows that name them. A seed that fails, or cannot commit, removes its files again.
    let mut stored = Vec::new();
    match fill(&mut tx, config, &hash, &mut stored, now).await {
        Ok(()) => match tx.commit().await {
            Ok(()) => Ok(ACCOUNTS.to_vec()),
            Err(err) => {
                attachments::remove_stored(&config.data_dir, &stored).await;
                Err(err.into())
            }
        },
        Err(err) => {
            attachments::remove_stored(&config.data_dir, &stored).await;
            Err(err)
        }
    }
}

/// Writes the seed's rows into `conn`: the clients, the accounts and the work. It refuses a database that already has users.
async fn fill(
    conn: &mut PgConnection,
    config: &Config,
    hash: &str,
    stored: &mut Vec<String>,
    now: DateTime<Utc>,
) -> Result<(), SeedError> {
    if users::lock_and_count(conn).await? > 0 {
        return Err(SeedError::NotEmpty);
    }

    let mut client_ids: Vec<(&'static str, Uuid)> = Vec::with_capacity(CLIENTS.len());
    let mut account_ids: Vec<(&'static str, Uuid)> = Vec::with_capacity(ACCOUNTS.len());
    for client in CLIENTS {
        let id = clients::insert(conn, client.name, client.slug, client.ai_enabled, now).await?;
        activity::record(
            conn,
            Entry {
                actor_id: None,
                via: Via::System,
                client_label: None,
                entity_type: "client",
                entity_id: Some(id),
                action: "client.created",
                data: json!({ "slug": client.slug, "ai_enabled": client.ai_enabled }),
            },
            now,
        )
        .await?;
        client_ids.push((client.slug, id));
    }
    for account in ACCOUNTS {
        let client_id = account.client.and_then(|slug| {
            client_ids
                .iter()
                .find(|(known, _)| *known == slug)
                .map(|(_, id)| *id)
        });
        let id = users::bootstrap_on(
            conn,
            NewUser {
                email: account.email.to_owned(),
                name: account.name.to_owned(),
                kind: account.kind,
                role: account.role,
                client_id,
                locale: Locale::Es,
                timezone: DEFAULT_TIMEZONE.to_owned(),
            },
            Some(hash),
            now,
        )
        .await?;
        account_ids.push((account.email, id));
    }
    seed_work(
        conn,
        &client_ids,
        &account_ids,
        &config.data_dir,
        stored,
        now,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_three_local_hosts_are_localhost() {
        assert!(is_localhost_url("http://localhost:8787"));
        assert!(is_localhost_url("http://LOCALHOST"));
        assert!(is_localhost_url("https://localhost:3000/app"));
        assert!(is_localhost_url("http://127.0.0.1:8787"));
        assert!(is_localhost_url("http://[::1]:8787"));
        assert!(is_localhost_url("http://[::1]"));
    }

    #[test]
    fn other_hosts_and_tricks_are_not_localhost() {
        assert!(!is_localhost_url("https://desk.example"));
        assert!(!is_localhost_url("http://localhost.example.com"));
        assert!(!is_localhost_url("http://127.0.0.1.nip.io"));
        assert!(!is_localhost_url("http://localhost@desk.example"));
        assert!(!is_localhost_url("http://localhost\\@desk.example"));
        assert!(!is_localhost_url("http://[::1"));
        assert!(!is_localhost_url("http://[::1]x:8787"));
        assert!(!is_localhost_url("localhost:8787"));
        assert!(!is_localhost_url(""));
    }

    #[test]
    fn the_development_accounts_follow_the_naming_rule_and_the_roles() {
        for account in ACCOUNTS {
            let (local, org) = account.email.split_once('@').expect("an address");
            assert!(
                !local.is_empty() && org.ends_with(".test"),
                "{}",
                account.email
            );
            assert_eq!(
                account.kind == UserKind::Staff,
                account.client.is_none(),
                "{}",
                account.email
            );
        }
        assert_eq!(
            ACCOUNTS
                .iter()
                .filter(|account| account.kind == UserKind::Client)
                .count(),
            4
        );
        assert_eq!(role_label(UserRole::ClientUser), "client_user");
        assert_eq!(role_label(UserRole::Admin), "admin");
    }
}
