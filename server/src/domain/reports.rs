//! Reports (milestone M4-A; docs/milestones/M4-dashboard.md, Rules and API). The staff read the summary, the time, task and
//! ticket reports and the time CSV; a client user reads its portal summary. No table holds a report: every figure is computed
//! on read from the records of M2 and M3.
//!
//! A range is inclusive local dates. Time is placed by its `work_date`, which the entry froze when it was written. Tasks and
//! tickets are placed by their timestamps converted to the caller's zone. Deleted entries and running timers never count. AI
//! consent follows the credential (`tickets::ai_facing`): an AI-facing caller sees no ticket figure of a client without consent,
//! and `excluded_clients` says how many clients were left out. A rule that depends on the day or the moment takes `now`. The
//! HTTP handlers in `http::reports` and `http::portal` are thin adapters over these functions.

use std::collections::BTreeMap;

use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{AssertSqlSafe, FromRow, PgPool};
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    actor::Actor,
    domain::{
        access::{self, Permission},
        common::{Locale, UserKind},
        projects,
        tasks::TaskStatus,
        tickets::{self, TicketKind, TicketPriority, TicketStatus, UNREAD},
        time::ENTRY_MINUTES_SQL,
    },
    error::AppError,
};

/// Most days a range may hold, both ends included (milestone M4-A, Rules: Ranges).
pub const MAX_RANGE_DAYS: i64 = 366;

/// Most rows a time report answers (Rules: Bounded answers). Totals always cover the whole range.
pub const MAX_REPORT_ROWS: usize = 500;

/// Rows the time report query fetches: one more than it answers, so the caller can tell that the answer is cut. Every grouping
/// fetches with this limit (milestone M6-0S, item 3).
const FETCHED_REPORT_ROWS: usize = MAX_REPORT_ROWS + 1;

/// Most entries a CSV export holds. A larger range is refused with `validation`, never cut.
pub const MAX_CSV_ENTRIES: i64 = 50_000;

/// Largest rendered CSV file in bytes (milestone M6-0S, item 4). The entries are capped in number, and a file of long notes can
/// still be large, so a rendered file above this size is refused with `validation` as well, never cut.
pub const MAX_CSV_BYTES: usize = 20 * 1024 * 1024;

/// Rows of the overdue list and of the over-estimate list of the task report.
pub const TOP_TASKS: i64 = 20;

/// Clients in the top list of the ticket report.
pub const TOP_CLIENTS: i64 = 10;

/// Days that make a portal ticket recently updated.
pub const RECENT_DAYS: i64 = 7;

/// The years a range may use: the same years as a work date (`domain::time`).
const FIRST_YEAR: i32 = 2000;
const LAST_YEAR: i32 = 2100;
const YEARS_MESSAGE: &str = "Use a date from 2000 to 2100.";
const ORDER_MESSAGE: &str = "Use a date on or after the start of the range.";
const LENGTH_MESSAGE: &str = "Use a range of at most 366 days.";
const GROUP_MESSAGE: &str = "Use day, week, project, client, user or task.";
const SEPARATOR_MESSAGE: &str = "Use comma or semicolon.";
const PROJECT_MESSAGE: &str = "Use a project key such as WEB.";
const CLIENT_MESSAGE: &str = "Use the id of a client.";
const PERSON_MESSAGE: &str = "Use the id of a team member.";
const CSV_LIMIT_MESSAGE: &str = "A file holds at most 50000 entries: narrow the range.";
const CSV_SIZE_MESSAGE: &str = "A file holds at most 20 MiB: narrow the range.";

/// Statuses in the order the reports list them.
const TICKET_STATUSES: [TicketStatus; 7] = [
    TicketStatus::New,
    TicketStatus::Triaged,
    TicketStatus::InProgress,
    TicketStatus::WaitingClient,
    TicketStatus::Resolved,
    TicketStatus::Closed,
    TicketStatus::Rejected,
];
const TICKET_KINDS: [TicketKind; 3] = [
    TicketKind::Bug,
    TicketKind::Improvement,
    TicketKind::Question,
];
const TICKET_PRIORITIES: [TicketPriority; 4] = [
    TicketPriority::Low,
    TicketPriority::Medium,
    TicketPriority::High,
    TicketPriority::Urgent,
];
const TASK_STATUSES: [TaskStatus; 6] = [
    TaskStatus::Backlog,
    TaskStatus::Todo,
    TaskStatus::InProgress,
    TaskStatus::InReview,
    TaskStatus::Done,
    TaskStatus::Canceled,
];

/// A range of local dates, both ends included. `from` is never after `to`, and the range holds at most
/// [`MAX_RANGE_DAYS`] days.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Period {
    pub from: NaiveDate,
    pub to: NaiveDate,
}

impl Period {
    /// The range of a request. Missing both ends is the current week, Monday to Sunday, of `today` (the caller's day). A
    /// missing end follows the given one by six days, so a range is always a week or more: `from` alone gives `from` to
    /// `from + 6`, and `to` alone gives `to - 6` to `to`. A range that ends before it starts, that holds more than 366 days,
    /// or that uses a year outside 2000 to 2100 is a validation error.
    pub fn resolve(
        from: Option<NaiveDate>,
        to: Option<NaiveDate>,
        today: NaiveDate,
    ) -> Result<Self, AppError> {
        // The years of the ends that were given come first, so the arithmetic below never starts from a date near the limits
        // of the calendar (milestone M6-0S, item 6): a `from` or a `to` out of the years is named as it was sent.
        for (field, day) in [("from", from), ("to", to)] {
            if day.is_some_and(|day| !(FIRST_YEAR..=LAST_YEAR).contains(&day.year())) {
                return Err(AppError::field(field, YEARS_MESSAGE));
            }
        }
        let (from, to) = match (from, to) {
            (Some(from), Some(to)) => (from, to),
            (Some(from), None) => (from, shifted(from, 6, "to")?),
            (None, Some(to)) => (shifted(to, -6, "from")?, to),
            (None, None) => {
                let monday = week_start(today);
                (monday, shifted(monday, 6, "to")?)
            }
        };
        for (field, day) in [("from", from), ("to", to)] {
            if !(FIRST_YEAR..=LAST_YEAR).contains(&day.year()) {
                return Err(AppError::field(field, YEARS_MESSAGE));
            }
        }
        if to < from {
            return Err(AppError::field("to", ORDER_MESSAGE));
        }
        if (to - from).num_days() >= MAX_RANGE_DAYS {
            return Err(AppError::field("to", LENGTH_MESSAGE));
        }
        Ok(Self { from, to })
    }

    /// Every day of the range, in order.
    fn days(self) -> Vec<NaiveDate> {
        self.from
            .iter_days()
            .take_while(|day| *day <= self.to)
            .collect()
    }

    /// The Monday of every week the range touches, in order.
    fn weeks(self) -> Vec<NaiveDate> {
        let mut weeks = Vec::new();
        let mut monday = week_start(self.from);
        while monday <= self.to {
            weeks.push(monday);
            monday += Duration::days(7);
        }
        weeks
    }
}

/// `day` moved by `days` days. A date the calendar cannot hold is a validation error on `field`, never a panic.
fn shifted(day: NaiveDate, days: i64, field: &str) -> Result<NaiveDate, AppError> {
    day.checked_add_signed(Duration::days(days))
        .ok_or_else(|| AppError::field(field, YEARS_MESSAGE))
}

/// The Monday of the week of `day` (weeks run Monday to Sunday).
pub fn week_start(day: NaiveDate) -> NaiveDate {
    day - Duration::days(i64::from(day.weekday().num_days_from_monday()))
}

/// The caller's today: the day of `now` in the caller's zone.
fn today_of(actor: &Actor, now: DateTime<Utc>) -> NaiveDate {
    now.with_timezone(&actor.tz).date_naive()
}

/// A query text without surrounding blanks; a blank text is no filter.
fn present(raw: Option<&str>) -> Option<&str> {
    raw.map(str::trim).filter(|text| !text.is_empty())
}

/// A project key given as a filter. A key that breaks the rule is a validation error on `project`.
fn project_filter(raw: Option<&str>) -> Result<Option<String>, AppError> {
    match present(raw) {
        None => Ok(None),
        Some(key) => projects::normalise_key(key)
            .map(Some)
            .map_err(|_| AppError::field("project", PROJECT_MESSAGE)),
    }
}

/// An id given as a filter: a UUID, or a validation error on `field`.
fn id_filter(field: &str, raw: Option<&str>, message: &str) -> Result<Option<Uuid>, AppError> {
    match present(raw) {
        None => Ok(None),
        Some(text) => Uuid::parse_str(text)
            .map(Some)
            .map_err(|_| AppError::field(field, message)),
    }
}

/// The percentile of response times in minutes, rounded to two decimals. Absent for an empty set.
fn minutes_of(seconds: Option<f64>) -> Option<f64> {
    seconds.map(|value| (value / 60.0 * 100.0).round() / 100.0)
}

/// Grouping of the time report. `day` and `week` are the date groupings: their series is zero-filled and chronological.
/// The others list the largest rows first. Each one maps to fixed SQL (see [`ReportGroup::time_sql`]); a request never adds
/// text to a query.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ReportGroup {
    Day,
    Week,
    Project,
    Client,
    User,
    Task,
}

impl ReportGroup {
    /// Reads a grouping as the API spells it. Any other text is a validation error on `field`.
    pub fn parse(field: &str, raw: &str) -> Result<Self, AppError> {
        match raw.trim() {
            "day" => Ok(Self::Day),
            "week" => Ok(Self::Week),
            "project" => Ok(Self::Project),
            "client" => Ok(Self::Client),
            "user" => Ok(Self::User),
            "task" => Ok(Self::Task),
            _ => Err(AppError::field(field, GROUP_MESSAGE)),
        }
    }

    fn is_date(self) -> bool {
        matches!(self, Self::Day | Self::Week)
    }

    /// The key and the label of a time entry in this grouping, as SQL over the joined tables of [`ENTRY_FROM`]. A client
    /// group without a client is the key `none`, labelled `Internal`. A date is written `YYYY-MM-DD`, and a week is named
    /// by its Monday.
    fn time_sql(self) -> (&'static str, &'static str) {
        match self {
            Self::Day => (
                "to_char(te.work_date, 'YYYY-MM-DD')",
                "to_char(te.work_date, 'YYYY-MM-DD')",
            ),
            Self::Week => (
                "to_char(te.work_date - (EXTRACT(ISODOW FROM te.work_date)::int - 1), 'YYYY-MM-DD')",
                "to_char(te.work_date - (EXTRACT(ISODOW FROM te.work_date)::int - 1), 'YYYY-MM-DD')",
            ),
            Self::Project => ("p.key", "p.name"),
            Self::Client => (
                "COALESCE(p.client_id::text, 'none')",
                "COALESCE(c.name, 'Internal')",
            ),
            Self::User => ("te.user_id::text", "u.name"),
            Self::Task => ("p.key || '-' || t.number::text", "t.title"),
        }
    }
}

/// The filters of the time reports and of the CSV. They combine with AND. `project` is a key of a project; `client_id` is the
/// client of the entry's project, so an internal entry matches no client; `user_id` is the person; `billable` keeps the billable
/// (true) or the non-billable (false) entries.
#[derive(Debug, Clone, Deserialize)]
pub struct TimeQuery {
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    pub group_by: Option<String>,
    pub split_by: Option<String>,
    pub project: Option<String>,
    pub client_id: Option<String>,
    pub user_id: Option<String>,
    pub billable: Option<bool>,
}

/// The query of the time CSV: the same filters as [`TimeQuery`], and `separator` (`comma`, the default, or `semicolon`).
#[derive(Debug, Clone, Deserialize)]
pub struct TimeCsvQuery {
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    pub project: Option<String>,
    pub client_id: Option<String>,
    pub user_id: Option<String>,
    pub billable: Option<bool>,
    pub separator: Option<String>,
}

/// The query of the summary (`GET /reports/summary`): a range and the filters of the time reports. `project` is a project key,
/// `client_id` a client and `user_id` a team member. They narrow the team, task and ticket figures (see [`SummaryDto`]). A blank
/// value is no filter, and the checks are the ones of [`TimeQuery`].
#[derive(Debug, Clone, Deserialize)]
pub struct SummaryQuery {
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    pub project: Option<String>,
    pub client_id: Option<String>,
    pub user_id: Option<String>,
}

/// The query of the task report: a range and a project key.
#[derive(Debug, Clone, Deserialize)]
pub struct TasksQuery {
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    pub project: Option<String>,
}

/// The query of the ticket report: a range and a client.
#[derive(Debug, Clone, Deserialize)]
pub struct TicketsQuery {
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    pub client_id: Option<String>,
}

/// The totals of a time report: they cover the whole range, not only the rows that are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TimeTotals {
    pub minutes: i64,
    pub billable_minutes: i64,
    pub entries: i64,
}

/// One row of the time report. A row of a split report carries the split key and label; without a split they are null. In a
/// date grouping a day or a week with no entries has one row with no split and zero minutes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, FromRow)]
#[ts(export)]
pub struct TimeReportRow {
    pub key: String,
    pub label: String,
    pub split_key: Option<String>,
    pub split_label: Option<String>,
    pub minutes: i64,
    pub billable_minutes: i64,
    pub entries: i64,
}

/// The time report (`GET /reports/time`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TimeReportDto {
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub group_by: ReportGroup,
    pub split_by: Option<ReportGroup>,
    pub totals: TimeTotals,
    pub rows: Vec<TimeReportRow>,
    /// True when the range has more rows than the answer holds (`MAX_REPORT_ROWS`).
    pub truncated: bool,
}

/// A count per task status, in the order the reports list them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TaskStatusCount {
    pub status: TaskStatus,
    pub count: i64,
}

/// A count per ticket status, in the order the reports list them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TicketStatusCount {
    pub status: TicketStatus,
    pub count: i64,
}

/// A count per ticket kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TicketKindCount {
    pub kind: TicketKind,
    pub count: i64,
}

/// A count per ticket priority.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TicketPriorityCount {
    pub priority: TicketPriority,
    pub count: i64,
}

/// A response time of tickets: the median and the 90th percentile in minutes (PostgreSQL `percentile_cont`, see
/// [`response_stats`]), and how many tickets the figures are based on. The figures are null when `count` is 0.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ResponseStats {
    pub median_minutes: Option<f64>,
    pub p90_minutes: Option<f64>,
    pub count: i64,
}

/// The created and completed tasks of one week (the Monday it starts on). A week at the edge of the range counts only its days
/// inside the range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TaskWeek {
    pub week: NaiveDate,
    pub created: i64,
    pub completed: i64,
}

/// A task of the overdue list: open, and due before today.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, FromRow)]
#[ts(export)]
pub struct OverdueTask {
    pub key: String,
    pub title: String,
    pub project_key: String,
    pub status: TaskStatus,
    pub assignee_name: Option<String>,
    pub due_date: NaiveDate,
    pub days_overdue: i64,
}

/// A completed task of the over-estimate list. `logged_minutes` is what the task has cost in all its finished entries, and
/// `overrun_minutes` is that minus the estimate (negative for a task under its estimate).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, FromRow)]
#[ts(export)]
pub struct OverEstimateTask {
    pub key: String,
    pub title: String,
    pub project_key: String,
    pub estimate_minutes: i64,
    pub logged_minutes: i64,
    pub overrun_minutes: i64,
}

/// The task report (`GET /reports/tasks`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TaskReportDto {
    pub from: NaiveDate,
    pub to: NaiveDate,
    /// The tasks now, per status. Not limited by the range.
    pub by_status: Vec<TaskStatusCount>,
    /// The tasks created and completed in each week of the range.
    pub per_week: Vec<TaskWeek>,
    /// Open tasks whose due date is before today, the most overdue first, `TOP_TASKS` of them.
    pub overdue_total: i64,
    pub overdue: Vec<OverdueTask>,
    /// Tasks completed in the range that have an estimate, the largest overrun first, `TOP_TASKS` of them.
    pub over_estimate: Vec<OverEstimateTask>,
}

/// One week of the ticket report: the tickets created and resolved in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TicketWeek {
    pub week: NaiveDate,
    pub created: i64,
    pub resolved: i64,
}

/// A client of the top list of the ticket report and how many of its tickets were created in the range.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, FromRow)]
#[ts(export)]
pub struct ClientTickets {
    pub client_id: Uuid,
    pub client_name: String,
    pub tickets: i64,
}

/// The ticket report (`GET /reports/tickets`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TicketReportDto {
    pub from: NaiveDate,
    pub to: NaiveDate,
    /// Clients without AI consent that have tickets, for an AI-facing caller; 0 for a session.
    pub excluded_clients: i64,
    /// The tickets now, per status, kind and priority. Not limited by the range.
    pub by_status: Vec<TicketStatusCount>,
    pub by_kind: Vec<TicketKindCount>,
    pub by_priority: Vec<TicketPriorityCount>,
    pub per_week: Vec<TicketWeek>,
    /// Tickets created in the range: from their creation to their first public reply by staff.
    pub first_response: ResponseStats,
    /// Tickets created in the range: from their creation to their resolution.
    pub resolution: ResponseStats,
    pub top_clients: Vec<ClientTickets>,
}

/// The tasks of the summary: the open, overdue and completed-in-range counts, for the caller (`mine`: assigned to the caller),
/// which never change with the filters, and for every task (`all`), which follow the filters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SummaryTasks {
    pub open_mine: i64,
    pub open_all: i64,
    pub overdue_mine: i64,
    pub overdue_all: i64,
    pub completed_mine: i64,
    pub completed_all: i64,
}

/// The tickets of the summary. Every figure follows the filters, except `unread_for_me`, which is the caller's own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SummaryTickets {
    /// The open statuses (new, triaged, in progress, waiting for the client), now.
    pub open_by_status: Vec<TicketStatusCount>,
    pub created: i64,
    pub resolved: i64,
    /// Tickets with something new for the caller (the unread filter of the ticket list), now. Not limited by the filters.
    pub unread_for_me: i64,
    pub first_response: ResponseStats,
    pub resolution: ResponseStats,
}

/// The summary (`GET /reports/summary`). The day and week figures of the caller are fixed to the caller's today and week, and
/// the caller's own task figures never change with the filters. The team figures, the `all` task figures and the ticket figures
/// follow the range and the filters: `project` (of a task or a ticket), `client_id` (of the project or of the ticket) and
/// `user_id` (the assignee of a task or a ticket, and the person of the time). `excluded_clients` counts without the filters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SummaryDto {
    pub from: NaiveDate,
    pub to: NaiveDate,
    /// The caller's today and the Monday to Sunday week of it.
    pub today: NaiveDate,
    pub week_from: NaiveDate,
    pub week_to: NaiveDate,
    pub my_minutes_today: i64,
    pub my_minutes_this_week: i64,
    pub team_minutes: i64,
    pub billable_minutes: i64,
    /// The people with a counted entry in the range.
    pub people_with_time: i64,
    pub tasks: SummaryTasks,
    pub tickets: SummaryTickets,
    pub excluded_clients: i64,
}

/// The portal counters of a client user (`GET /portal/summary`): its client's tickets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PortalSummaryDto {
    pub by_status: Vec<TicketStatusCount>,
    /// The open statuses together.
    pub open: i64,
    pub waiting_on_client: i64,
    /// Tickets updated in the last `recent_days` days.
    pub updated_recently: i64,
    pub recent_days: i64,
    /// Tickets with something new for the caller (the same rule as the unread filter of the portal list).
    pub unread: i64,
}

/// A file of entries: the name it is saved under and its text (UTF-8 with a byte order mark, CRLF line ends).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntriesFile {
    pub name: String,
    pub body: String,
}

/// The entries a time figure counts, joined to their task, project, client and person. Binds: `$1` from, `$2` to, `$3`
/// project key, `$4` client id, `$5` person id, `$6` billable. Deleted entries and running timers never match.
const ENTRY_FROM: &str = "FROM time_entries te \
     JOIN tasks t ON t.id = te.task_id \
     JOIN projects p ON p.id = t.project_id \
     LEFT JOIN clients c ON c.id = p.client_id \
     JOIN users u ON u.id = te.user_id";
const ENTRY_WHERE: &str = "te.deleted_at IS NULL AND te.ended_at IS NOT NULL \
     AND te.work_date BETWEEN $1 AND $2 \
     AND ($3::text IS NULL OR p.key = $3) \
     AND ($4::uuid IS NULL OR p.client_id = $4) \
     AND ($5::uuid IS NULL OR te.user_id = $5) \
     AND ($6::bool IS NULL OR te.billable = $6)";

/// The filters of the entry queries, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
struct EntryScope {
    period: Period,
    project: Option<String>,
    client_id: Option<Uuid>,
    user_id: Option<Uuid>,
    billable: Option<bool>,
    /// The SQL condition of the projects `p` that the caller sees.
    seen: String,
}

impl EntryScope {
    fn new(
        actor: &Actor,
        period: Period,
        project: Option<&str>,
        client_id: Option<&str>,
        user_id: Option<&str>,
        billable: Option<bool>,
    ) -> Result<Self, AppError> {
        Ok(Self {
            period,
            project: project_filter(project)?,
            client_id: id_filter("client_id", client_id, CLIENT_MESSAGE)?,
            user_id: id_filter("user_id", user_id, PERSON_MESSAGE)?,
            billable,
            seen: access::sees(actor, "p.client_id", "p.id"),
        })
    }
}

/// The totals of the entries of `scope`: minutes, billable minutes and the number of entries.
async fn entry_totals(db: &PgPool, scope: &EntryScope) -> Result<TimeTotals, AppError> {
    let seen = &scope.seen;
    let sql = format!(
        "SELECT COALESCE(SUM({ENTRY_MINUTES_SQL}), 0)::bigint, \
                COALESCE(SUM(CASE WHEN te.billable THEN {ENTRY_MINUTES_SQL} ELSE 0 END), 0)::bigint, \
                COUNT(*)::bigint \
         {ENTRY_FROM} WHERE {ENTRY_WHERE} AND {seen}"
    );
    let (minutes, billable_minutes, entries): (i64, i64, i64) = sqlx::query_as(AssertSqlSafe(sql))
        .bind(scope.period.from)
        .bind(scope.period.to)
        .bind(scope.project.as_deref())
        .bind(scope.client_id)
        .bind(scope.user_id)
        .bind(scope.billable)
        .fetch_one(db)
        .await?;
    Ok(TimeTotals {
        minutes,
        billable_minutes,
        entries,
    })
}

/// The SQL of the rows of a time report (see [`time_rows`]). Every grouping fetches at most [`FETCHED_REPORT_ROWS`] rows. A date
/// grouping is in date order, so its cut keeps the earliest days; the zero fill and `truncated` of [`time`] then stay as they are.
/// Any other grouping is largest first, so its cut keeps the largest rows.
fn time_rows_sql(group: ReportGroup, split: Option<ReportGroup>, seen: &str) -> String {
    let (key, label) = group.time_sql();
    let (split_key, split_label) =
        split.map_or(("NULL::text", "NULL::text"), ReportGroup::time_sql);
    let order = if group.is_date() {
        "1, 3"
    } else {
        "minutes DESC, 1, 3"
    };
    format!(
        "SELECT {key} AS key, {label} AS label, {split_key} AS split_key, {split_label} AS split_label, \
                COALESCE(SUM({ENTRY_MINUTES_SQL}), 0)::bigint AS minutes, \
                COALESCE(SUM(CASE WHEN te.billable THEN {ENTRY_MINUTES_SQL} ELSE 0 END), 0)::bigint AS billable_minutes, \
                COUNT(*)::bigint AS entries \
         {ENTRY_FROM} WHERE {ENTRY_WHERE} AND {seen} \
         GROUP BY 1, 2, 3, 4 ORDER BY {order} LIMIT {FETCHED_REPORT_ROWS}"
    )
}

/// The rows of a time report, grouped by `group` and, when given, split by `split`. A date grouping lists every row in date
/// order (a row per split key that has entries); any other grouping lists the largest rows first. Both fetch at most one row more
/// than the answer holds, so the caller can tell that the answer is cut.
async fn time_rows(
    db: &PgPool,
    scope: &EntryScope,
    group: ReportGroup,
    split: Option<ReportGroup>,
) -> Result<Vec<TimeReportRow>, AppError> {
    let rows =
        sqlx::query_as::<_, TimeReportRow>(AssertSqlSafe(time_rows_sql(group, split, &scope.seen)))
            .bind(scope.period.from)
            .bind(scope.period.to)
            .bind(scope.project.as_deref())
            .bind(scope.client_id)
            .bind(scope.user_id)
            .bind(scope.billable)
            .fetch_all(db)
            .await?;
    Ok(rows)
}

/// Zero-fills a date series: every key of `keys` appears in order, with the rows of its split keys, or with one empty row when
/// it has none. Rows of keys outside `keys` are kept at the end, so nothing is dropped.
fn fill_dates(keys: &[String], rows: Vec<TimeReportRow>) -> Vec<TimeReportRow> {
    let mut rows = rows.into_iter().peekable();
    let mut filled = Vec::with_capacity(keys.len());
    for key in keys {
        let mut any = false;
        while let Some(row) = rows.next_if(|row| row.key == *key) {
            filled.push(row);
            any = true;
        }
        if !any {
            filled.push(TimeReportRow {
                key: key.clone(),
                label: key.clone(),
                split_key: None,
                split_label: None,
                minutes: 0,
                billable_minutes: 0,
                entries: 0,
            });
        }
    }
    filled.extend(rows);
    filled
}

/// The keys of the zero-filled series of a date grouping: every day or every week of the range.
fn date_keys(group: ReportGroup, period: Period) -> Vec<String> {
    match group {
        ReportGroup::Day => period.days().iter().map(ToString::to_string).collect(),
        ReportGroup::Week => period.weeks().iter().map(ToString::to_string).collect(),
        _ => Vec::new(),
    }
}

/// The time report: entries of the range grouped by `group_by` (default `day`) and optionally split by `split_by`.
pub async fn time(
    db: &PgPool,
    actor: &Actor,
    query: TimeQuery,
    now: DateTime<Utc>,
) -> Result<TimeReportDto, AppError> {
    actor.require(Permission::ReportsView)?;
    let period = Period::resolve(query.from, query.to, today_of(actor, now))?;
    let group = match present(query.group_by.as_deref()) {
        Some(raw) => ReportGroup::parse("group_by", raw)?,
        None => ReportGroup::Day,
    };
    let split = present(query.split_by.as_deref())
        .map(|raw| ReportGroup::parse("split_by", raw))
        .transpose()?;
    let scope = EntryScope::new(
        actor,
        period,
        query.project.as_deref(),
        query.client_id.as_deref(),
        query.user_id.as_deref(),
        query.billable,
    )?;
    let totals = entry_totals(db, &scope).await?;
    let mut rows = time_rows(db, &scope, group, split).await?;
    if group.is_date() {
        rows = fill_dates(&date_keys(group, period), rows);
    }
    let truncated = rows.len() > MAX_REPORT_ROWS;
    rows.truncate(MAX_REPORT_ROWS);
    Ok(TimeReportDto {
        from: period.from,
        to: period.to,
        group_by: group,
        split_by: split,
        totals,
        rows,
        truncated,
    })
}

/// One entry of the CSV, as the file names it.
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
struct CsvEntry {
    work_date: NaiveDate,
    person: String,
    client: Option<String>,
    project: String,
    task_key: String,
    task_title: String,
    minutes: i64,
    billable: bool,
    note: String,
}

/// The entries of `scope`, in date order, for the CSV.
async fn csv_entries(db: &PgPool, scope: &EntryScope) -> Result<Vec<CsvEntry>, AppError> {
    let seen = &scope.seen;
    let sql = format!(
        "SELECT te.work_date, u.name AS person, c.name AS client, p.key AS project, \
                p.key || '-' || t.number::text AS task_key, t.title AS task_title, \
                {ENTRY_MINUTES_SQL} AS minutes, te.billable, te.note \
         {ENTRY_FROM} WHERE {ENTRY_WHERE} AND {seen} ORDER BY te.work_date, te.started_at, te.id"
    );
    let rows = sqlx::query_as::<_, CsvEntry>(AssertSqlSafe(sql))
        .bind(scope.period.from)
        .bind(scope.period.to)
        .bind(scope.project.as_deref())
        .bind(scope.client_id)
        .bind(scope.user_id)
        .bind(scope.billable)
        .fetch_all(db)
        .await?;
    Ok(rows)
}

/// One cell of a CSV line. A text that starts with `=`, `+`, `-`, `@`, a tab or a carriage return gets a `'` in front, so a
/// spreadsheet reads it as text and not as a formula. A cell with the separator, a quote or a line break is quoted, and its
/// quotes are doubled.
fn csv_cell(text: &str, separator: char) -> String {
    let guarded = if text.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{text}")
    } else {
        text.to_owned()
    };
    if guarded.contains([separator, '"', '\r', '\n']) {
        format!("\"{}\"", guarded.replace('"', "\"\""))
    } else {
        guarded
    }
}

/// One CSV line with its cells and the CRLF line end.
fn csv_line(cells: &[String], separator: char) -> String {
    let cells: Vec<String> = cells.iter().map(|cell| csv_cell(cell, separator)).collect();
    let mut line = cells.join(&separator.to_string());
    line.push_str("\r\n");
    line
}

/// The CSV text: a byte order mark, the header in the caller's language, and one line per entry. The renderer stops as soon as the
/// text passes `cap` bytes and gives `None`: the entries after that point are not read (milestone M5-0S, item 3).
fn render_csv<'a>(
    locale: Locale,
    separator: char,
    entries: impl Iterator<Item = &'a CsvEntry>,
    cap: usize,
) -> Option<String> {
    let (header, yes, no) = match locale {
        Locale::Es => (
            [
                "Fecha",
                "Persona",
                "Cliente",
                "Proyecto",
                "Tarea",
                "Título de la tarea",
                "Minutos",
                "Facturable",
                "Nota",
            ],
            "sí",
            "no",
        ),
        Locale::En => (
            [
                "Date",
                "Person",
                "Client",
                "Project",
                "Task",
                "Task title",
                "Minutes",
                "Billable",
                "Note",
            ],
            "yes",
            "no",
        ),
    };
    let mut out = String::from('\u{feff}');
    let header: Vec<String> = header.iter().map(|label| (*label).to_owned()).collect();
    out.push_str(&csv_line(&header, separator));
    if out.len() > cap {
        return None;
    }
    for entry in entries {
        let billable = if entry.billable { yes } else { no };
        let cells = [
            entry.work_date.to_string(),
            entry.person.clone(),
            entry.client.clone().unwrap_or_default(),
            entry.project.clone(),
            entry.task_key.clone(),
            entry.task_title.clone(),
            entry.minutes.to_string(),
            billable.to_owned(),
            entry.note.clone(),
        ];
        out.push_str(&csv_line(&cells, separator));
        if out.len() > cap {
            return None;
        }
    }
    Some(out)
}

/// The time CSV (`GET /reports/time.csv`): one row per counted entry of the range and the filters. A range of more than
/// [`MAX_CSV_ENTRIES`] entries is a validation error on `to`, so no file is ever cut.
pub async fn time_csv(
    db: &PgPool,
    actor: &Actor,
    query: TimeCsvQuery,
    now: DateTime<Utc>,
) -> Result<EntriesFile, AppError> {
    actor.require(Permission::ReportsView)?;
    let period = Period::resolve(query.from, query.to, today_of(actor, now))?;
    let separator = match present(query.separator.as_deref()) {
        None | Some("comma") => ',',
        Some("semicolon") => ';',
        Some(_) => return Err(AppError::field("separator", SEPARATOR_MESSAGE)),
    };
    let scope = EntryScope::new(
        actor,
        period,
        query.project.as_deref(),
        query.client_id.as_deref(),
        query.user_id.as_deref(),
        query.billable,
    )?;
    let totals = entry_totals(db, &scope).await?;
    if totals.entries > MAX_CSV_ENTRIES {
        return Err(AppError::field("to", CSV_LIMIT_MESSAGE));
    }
    let entries = csv_entries(db, &scope).await?;
    // The entries are capped in number, not in bytes: long notes can make a file that is too large to send (milestone M6-0S,
    // item 4). The renderer stops as soon as the file passes the cap (M5-0S, item 3), and the file is refused whole, like a range
    // with too many entries.
    let body = render_csv(actor.locale, separator, entries.iter(), MAX_CSV_BYTES)
        .ok_or_else(|| AppError::field("to", CSV_SIZE_MESSAGE))?;
    Ok(EntriesFile {
        name: format!("time-report-{}-{}.csv", period.from, period.to),
        body,
    })
}

/// The number of tasks per status, now, in the order of [`TASK_STATUSES`] (zero for a status with none).
async fn task_status_counts(
    db: &PgPool,
    project: Option<&str>,
    seen: &str,
) -> Result<Vec<TaskStatusCount>, AppError> {
    let rows: Vec<(TaskStatus, i64)> = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT t.status, COUNT(*)::bigint FROM tasks t JOIN projects p ON p.id = t.project_id \
         WHERE ($1::text IS NULL OR p.key = $1) AND {seen} GROUP BY t.status"
    )))
    .bind(project)
    .fetch_all(db)
    .await?;
    Ok(TASK_STATUSES
        .iter()
        .map(|status| TaskStatusCount {
            status: *status,
            count: count_of(&rows, status),
        })
        .collect())
}

/// The count of `wanted` in grouped rows; zero when no row has it.
fn count_of<T: PartialEq>(rows: &[(T, i64)], wanted: &T) -> i64 {
    rows.iter()
        .find(|(known, _)| known == wanted)
        .map_or(0, |(_, count)| *count)
}

/// The tasks created or completed in each week of `period`, by the local day of `column` in `tz` (`t.created_at` or
/// `t.completed_at`). Only the days of the range count.
async fn tasks_per_week(
    db: &PgPool,
    project: Option<&str>,
    seen: &str,
    column: &'static str,
    tz: &str,
    period: Period,
) -> Result<BTreeMap<NaiveDate, i64>, AppError> {
    let sql = format!(
        "SELECT x.d - (EXTRACT(ISODOW FROM x.d)::int - 1) AS week, COUNT(*)::bigint AS n \
         FROM (SELECT ({column} AT TIME ZONE $2)::date AS d FROM tasks t JOIN projects p ON p.id = t.project_id \
               WHERE ($1::text IS NULL OR p.key = $1) AND {seen} AND {column} IS NOT NULL) x \
         WHERE x.d BETWEEN $3 AND $4 GROUP BY 1"
    );
    let rows: Vec<(NaiveDate, i64)> = sqlx::query_as(AssertSqlSafe(sql))
        .bind(project)
        .bind(tz)
        .bind(period.from)
        .bind(period.to)
        .fetch_all(db)
        .await?;
    Ok(rows.into_iter().collect())
}

/// The number of open tasks due before `today`, for the project filter.
async fn overdue_total(
    db: &PgPool,
    project: Option<&str>,
    seen: &str,
    today: NaiveDate,
) -> Result<i64, AppError> {
    let total: i64 = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT COUNT(*)::bigint FROM tasks t JOIN projects p ON p.id = t.project_id \
         WHERE t.status NOT IN ('done', 'canceled') AND t.due_date < $1 AND ($2::text IS NULL OR p.key = $2) AND {seen}"
    )))
    .bind(today)
    .bind(project)
    .fetch_one(db)
    .await?;
    Ok(total)
}

/// The open tasks due before `today`, the most overdue first (the oldest due date first), `TOP_TASKS` of them.
async fn overdue_tasks(
    db: &PgPool,
    project: Option<&str>,
    seen: &str,
    today: NaiveDate,
) -> Result<Vec<OverdueTask>, AppError> {
    let rows = sqlx::query_as::<_, OverdueTask>(AssertSqlSafe(format!(
        "SELECT p.key || '-' || t.number::text AS key, t.title, p.key AS project_key, t.status, \
                a.name AS assignee_name, t.due_date, ($1::date - t.due_date)::bigint AS days_overdue \
         FROM tasks t JOIN projects p ON p.id = t.project_id LEFT JOIN users a ON a.id = t.assignee_id \
         WHERE t.status NOT IN ('done', 'canceled') AND t.due_date < $1 AND ($2::text IS NULL OR p.key = $2) AND {seen} \
         ORDER BY t.due_date, p.key, t.number LIMIT $3"
    )))
    .bind(today)
    .bind(project)
    .bind(TOP_TASKS)
    .fetch_all(db)
    .await?;
    Ok(rows)
}

/// The tasks completed in the range (by the local day of `completed_at` in `tz`) that have an estimate, the largest overrun
/// first, `TOP_TASKS` of them. The logged minutes are the finished entries of the task, in all time.
async fn over_estimate_tasks(
    db: &PgPool,
    project: Option<&str>,
    seen: &str,
    tz: &str,
    period: Period,
) -> Result<Vec<OverEstimateTask>, AppError> {
    let sql = format!(
        "SELECT x.key, x.title, x.project_key, x.estimate_minutes, x.logged_minutes, \
                (x.logged_minutes - x.estimate_minutes)::bigint AS overrun_minutes \
         FROM (SELECT p.key || '-' || t.number::text AS key, t.title, p.key AS project_key, \
                      t.estimate_minutes::bigint AS estimate_minutes, \
                      COALESCE((SELECT SUM({ENTRY_MINUTES_SQL}) FROM time_entries te \
                                WHERE te.task_id = t.id AND te.deleted_at IS NULL AND te.ended_at IS NOT NULL), 0)::bigint \
                          AS logged_minutes \
               FROM tasks t JOIN projects p ON p.id = t.project_id \
               WHERE t.estimate_minutes IS NOT NULL AND t.completed_at IS NOT NULL \
                 AND (t.completed_at AT TIME ZONE $1)::date BETWEEN $2 AND $3 \
                 AND ($4::text IS NULL OR p.key = $4) AND {seen}) x \
         ORDER BY overrun_minutes DESC, x.key LIMIT $5"
    );
    let rows = sqlx::query_as::<_, OverEstimateTask>(AssertSqlSafe(sql))
        .bind(tz)
        .bind(period.from)
        .bind(period.to)
        .bind(project)
        .bind(TOP_TASKS)
        .fetch_all(db)
        .await?;
    Ok(rows)
}

/// The task report (`GET /reports/tasks`).
pub async fn tasks(
    db: &PgPool,
    actor: &Actor,
    query: TasksQuery,
    now: DateTime<Utc>,
) -> Result<TaskReportDto, AppError> {
    actor.require(Permission::ReportsView)?;
    let today = today_of(actor, now);
    let period = Period::resolve(query.from, query.to, today)?;
    let project = project_filter(present(query.project.as_deref()))?;
    let project = project.as_deref();
    let seen = access::sees(actor, "p.client_id", "p.id");
    let seen = seen.as_str();
    let tz = actor.tz.name();
    let created = tasks_per_week(db, project, seen, "t.created_at", tz, period).await?;
    let completed = tasks_per_week(db, project, seen, "t.completed_at", tz, period).await?;
    let per_week = period
        .weeks()
        .into_iter()
        .map(|week| TaskWeek {
            week,
            created: created.get(&week).copied().unwrap_or(0),
            completed: completed.get(&week).copied().unwrap_or(0),
        })
        .collect();
    Ok(TaskReportDto {
        from: period.from,
        to: period.to,
        by_status: task_status_counts(db, project, seen).await?,
        per_week,
        overdue_total: overdue_total(db, project, seen, today).await?,
        overdue: overdue_tasks(db, project, seen, today).await?,
        over_estimate: over_estimate_tasks(db, project, seen, tz, period).await?,
    })
}

/// The tickets a figure counts. `client` is the client of the filter (`None`: every client), `project` the key of the project of
/// the filter and `assignee` the person of the filter (both `None` for every project and every assignee), and `ai` says that the
/// caller is AI-facing, which leaves out the clients without consent. The ticket report sets only the client and `ai`; the
/// summary takes the filters of its entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TicketScope<'a> {
    client: Option<Uuid>,
    project: Option<&'a str>,
    assignee: Option<Uuid>,
    ai: bool,
    /// The SQL condition of the tickets `t` that the caller sees.
    seen: &'a str,
}

impl<'a> TicketScope<'a> {
    /// The scope of the ticket report: the client filter and the consent rule.
    fn for_report(client: Option<Uuid>, ai: bool, seen: &'a str) -> Self {
        Self {
            client,
            project: None,
            assignee: None,
            ai,
            seen,
        }
    }

    /// The scope of the summary's ticket figures: the filters of its entries (the client, the project key and the person as
    /// the assignee) and the consent rule.
    fn for_summary(scope: &'a EntryScope, ai: bool, seen: &'a str) -> Self {
        Self {
            client: scope.client_id,
            project: scope.project.as_deref(),
            assignee: scope.user_id,
            ai,
            seen,
        }
    }
}

/// The tickets of a scope, with one bind per filter: `$1` the client, `$2` the AI rule, `$3` the project key and `$4` the assignee.
/// A ticket with no project has no key, so only an absent project filter matches it. Every ticket figure reads these tables.
const TICKET_FROM: &str = "FROM tickets t JOIN clients c ON c.id = t.client_id LEFT JOIN projects p ON p.id = t.project_id";
const TICKET_WHERE: &str = "($1::uuid IS NULL OR t.client_id = $1) AND (NOT $2::bool OR c.ai_enabled) \
     AND ($3::text IS NULL OR p.key = $3) AND ($4::uuid IS NULL OR t.assignee_id = $4)";

/// The number of tickets per status, now, under `scope`, in the order of [`TICKET_STATUSES`].
async fn ticket_status_counts(
    db: &PgPool,
    scope: TicketScope<'_>,
) -> Result<Vec<TicketStatusCount>, AppError> {
    let seen = scope.seen;
    let sql = format!(
        "SELECT t.status, COUNT(*)::bigint {TICKET_FROM} WHERE {TICKET_WHERE} AND {seen} GROUP BY t.status"
    );
    let rows: Vec<(TicketStatus, i64)> = sqlx::query_as(AssertSqlSafe(sql))
        .bind(scope.client)
        .bind(scope.ai)
        .bind(scope.project)
        .bind(scope.assignee)
        .fetch_all(db)
        .await?;
    Ok(TICKET_STATUSES
        .iter()
        .map(|status| TicketStatusCount {
            status: *status,
            count: count_of(&rows, status),
        })
        .collect())
}

/// The number of tickets per kind, now, under `scope`, in the order of [`TICKET_KINDS`].
async fn ticket_kind_counts(
    db: &PgPool,
    scope: TicketScope<'_>,
) -> Result<Vec<TicketKindCount>, AppError> {
    let seen = scope.seen;
    let sql = format!(
        "SELECT t.kind, COUNT(*)::bigint {TICKET_FROM} WHERE {TICKET_WHERE} AND {seen} GROUP BY t.kind"
    );
    let rows: Vec<(TicketKind, i64)> = sqlx::query_as(AssertSqlSafe(sql))
        .bind(scope.client)
        .bind(scope.ai)
        .bind(scope.project)
        .bind(scope.assignee)
        .fetch_all(db)
        .await?;
    Ok(TICKET_KINDS
        .iter()
        .map(|kind| TicketKindCount {
            kind: *kind,
            count: count_of(&rows, kind),
        })
        .collect())
}

/// The number of tickets per priority, now, under `scope`, in the order of [`TICKET_PRIORITIES`].
async fn ticket_priority_counts(
    db: &PgPool,
    scope: TicketScope<'_>,
) -> Result<Vec<TicketPriorityCount>, AppError> {
    let seen = scope.seen;
    let sql = format!(
        "SELECT t.priority, COUNT(*)::bigint {TICKET_FROM} WHERE {TICKET_WHERE} AND {seen} GROUP BY t.priority"
    );
    let rows: Vec<(TicketPriority, i64)> = sqlx::query_as(AssertSqlSafe(sql))
        .bind(scope.client)
        .bind(scope.ai)
        .bind(scope.project)
        .bind(scope.assignee)
        .fetch_all(db)
        .await?;
    Ok(TICKET_PRIORITIES
        .iter()
        .map(|priority| TicketPriorityCount {
            priority: *priority,
            count: count_of(&rows, priority),
        })
        .collect())
}

/// The tickets per week of `period`, by the local day of `column` in `tz` (`t.created_at` or `t.resolved_at`). Only the days of
/// the range count, and a ticket without the stamp is not counted.
async fn tickets_per_week(
    db: &PgPool,
    scope: TicketScope<'_>,
    column: &'static str,
    tz: &str,
    period: Period,
) -> Result<BTreeMap<NaiveDate, i64>, AppError> {
    let seen = scope.seen;
    let sql = format!(
        "SELECT x.d - (EXTRACT(ISODOW FROM x.d)::int - 1) AS week, COUNT(*)::bigint AS n \
         FROM (SELECT ({column} AT TIME ZONE $5)::date AS d {TICKET_FROM} \
               WHERE {TICKET_WHERE} AND {seen} AND {column} IS NOT NULL) x \
         WHERE x.d BETWEEN $6 AND $7 GROUP BY 1"
    );
    let rows: Vec<(NaiveDate, i64)> = sqlx::query_as(AssertSqlSafe(sql))
        .bind(scope.client)
        .bind(scope.ai)
        .bind(scope.project)
        .bind(scope.assignee)
        .bind(tz)
        .bind(period.from)
        .bind(period.to)
        .fetch_all(db)
        .await?;
    Ok(rows.into_iter().collect())
}

/// The response time of the tickets created in `period`: from their creation to `reply_column` (`t.first_response_at` or
/// `t.resolved_at`), in minutes. The median and the 90th percentile are PostgreSQL's `percentile_cont` (linear interpolation
/// between the two closest values, over the times in seconds, then divided by 60). A set of one value is that value; an empty
/// set has no percentile and a count of 0. The tickets without the stamp are not counted.
async fn response_stats(
    db: &PgPool,
    scope: TicketScope<'_>,
    tz: &str,
    period: Period,
    reply_column: &'static str,
) -> Result<ResponseStats, AppError> {
    let seen = scope.seen;
    let sql = format!(
        "SELECT percentile_cont(0.5) WITHIN GROUP (ORDER BY x.s) AS median, \
                percentile_cont(0.9) WITHIN GROUP (ORDER BY x.s) AS p90, \
                COUNT(x.s)::bigint AS n \
         FROM (SELECT EXTRACT(EPOCH FROM ({reply_column} - t.created_at))::float8 AS s {TICKET_FROM} \
               WHERE {TICKET_WHERE} AND {seen} AND {reply_column} IS NOT NULL \
                 AND (t.created_at AT TIME ZONE $5)::date BETWEEN $6 AND $7) x"
    );
    let (median, p90, count): (Option<f64>, Option<f64>, i64) = sqlx::query_as(AssertSqlSafe(sql))
        .bind(scope.client)
        .bind(scope.ai)
        .bind(scope.project)
        .bind(scope.assignee)
        .bind(tz)
        .bind(period.from)
        .bind(period.to)
        .fetch_one(db)
        .await?;
    Ok(ResponseStats {
        median_minutes: minutes_of(median),
        p90_minutes: minutes_of(p90),
        count,
    })
}

/// The clients with the most tickets created in `period`, the largest first (ties by name), `TOP_CLIENTS` of them.
async fn top_clients(
    db: &PgPool,
    scope: TicketScope<'_>,
    tz: &str,
    period: Period,
) -> Result<Vec<ClientTickets>, AppError> {
    let seen = scope.seen;
    let sql = format!(
        "SELECT c.id AS client_id, c.name AS client_name, COUNT(*)::bigint AS tickets {TICKET_FROM} \
         WHERE {TICKET_WHERE} AND {seen} AND (t.created_at AT TIME ZONE $5)::date BETWEEN $6 AND $7 \
         GROUP BY c.id, c.name ORDER BY tickets DESC, c.name, c.id LIMIT $8"
    );
    let rows = sqlx::query_as::<_, ClientTickets>(AssertSqlSafe(sql))
        .bind(scope.client)
        .bind(scope.ai)
        .bind(scope.project)
        .bind(scope.assignee)
        .bind(tz)
        .bind(period.from)
        .bind(period.to)
        .bind(TOP_CLIENTS)
        .fetch_all(db)
        .await?;
    Ok(rows)
}

/// The ticket report (`GET /reports/tickets`).
pub async fn tickets(
    db: &PgPool,
    actor: &Actor,
    query: TicketsQuery,
    now: DateTime<Utc>,
) -> Result<TicketReportDto, AppError> {
    actor.require(Permission::ReportsView)?;
    let period = Period::resolve(query.from, query.to, today_of(actor, now))?;
    let client = id_filter(
        "client_id",
        present(query.client_id.as_deref()),
        CLIENT_MESSAGE,
    )?;
    let tz = actor.tz.name();
    let seen = tickets::seen(actor);
    let scope = TicketScope::for_report(client, tickets::ai_facing(actor), &seen);
    let created = tickets_per_week(db, scope, "t.created_at", tz, period).await?;
    let resolved = tickets_per_week(db, scope, "t.resolved_at", tz, period).await?;
    let per_week = period
        .weeks()
        .into_iter()
        .map(|week| TicketWeek {
            week,
            created: created.get(&week).copied().unwrap_or(0),
            resolved: resolved.get(&week).copied().unwrap_or(0),
        })
        .collect();
    Ok(TicketReportDto {
        from: period.from,
        to: period.to,
        excluded_clients: tickets::ai_excluded_clients(db, actor).await?,
        by_status: ticket_status_counts(db, scope).await?,
        by_kind: ticket_kind_counts(db, scope).await?,
        by_priority: ticket_priority_counts(db, scope).await?,
        per_week,
        first_response: response_stats(db, scope, tz, period, "t.first_response_at").await?,
        resolution: response_stats(db, scope, tz, period, "t.resolved_at").await?,
        top_clients: top_clients(db, scope, tz, period).await?,
    })
}

/// The minutes of the caller today and in the given week (Monday to Sunday).
async fn my_minutes(
    db: &PgPool,
    me: Uuid,
    seen: &str,
    today: NaiveDate,
    week: Period,
) -> Result<(i64, i64), AppError> {
    let sql = format!(
        "SELECT COALESCE(SUM(CASE WHEN te.work_date = $2 THEN {ENTRY_MINUTES_SQL} END), 0)::bigint, \
                COALESCE(SUM({ENTRY_MINUTES_SQL}), 0)::bigint \
         {ENTRY_FROM} \
         WHERE te.user_id = $1 AND te.deleted_at IS NULL AND te.ended_at IS NOT NULL \
           AND te.work_date BETWEEN $3 AND $4 AND {seen}"
    );
    Ok(sqlx::query_as(AssertSqlSafe(sql))
        .bind(me)
        .bind(today)
        .bind(week.from)
        .bind(week.to)
        .fetch_one(db)
        .await?)
}

/// The people with a counted entry under `scope`: the people of the team's entries that the filters keep.
async fn people_with_entries(db: &PgPool, scope: &EntryScope) -> Result<i64, AppError> {
    let seen = &scope.seen;
    let sql = format!(
        "SELECT COUNT(DISTINCT te.user_id)::bigint {ENTRY_FROM} WHERE {ENTRY_WHERE} AND {seen}"
    );
    let people: i64 = sqlx::query_scalar(AssertSqlSafe(sql))
        .bind(scope.period.from)
        .bind(scope.period.to)
        .bind(scope.project.as_deref())
        .bind(scope.client_id)
        .bind(scope.user_id)
        .bind(scope.billable)
        .fetch_one(db)
        .await?;
    Ok(people)
}

/// The task filter of the summary's `all` figures, with binds `$6` the project key, `$7` the client of the project and `$8` the
/// assignee. The caller's own figures (`mine`) never take it.
const TASK_SCOPE: &str = "($6::text IS NULL OR p.key = $6) AND ($7::uuid IS NULL OR p.client_id = $7) \
     AND ($8::uuid IS NULL OR t.assignee_id = $8)";

/// The open, overdue and completed-in-range task counts: for the caller (`mine`, which never follows the filters) and for every
/// task the filters keep (`all`). Binds `$1` the caller, `$2` today, `$3` the caller's zone, `$4` and `$5` the range.
async fn summary_tasks(
    db: &PgPool,
    me: Uuid,
    today: NaiveDate,
    tz: &str,
    scope: &EntryScope,
) -> Result<SummaryTasks, AppError> {
    let period = scope.period;
    let sql = format!(
        "SELECT \
           COUNT(*) FILTER (WHERE t.status NOT IN ('done', 'canceled') AND t.assignee_id = $1)::bigint, \
           COUNT(*) FILTER (WHERE t.status NOT IN ('done', 'canceled') AND {TASK_SCOPE})::bigint, \
           COUNT(*) FILTER (WHERE t.status NOT IN ('done', 'canceled') AND t.due_date < $2 AND t.assignee_id = $1)::bigint, \
           COUNT(*) FILTER (WHERE t.status NOT IN ('done', 'canceled') AND t.due_date < $2 AND {TASK_SCOPE})::bigint, \
           COUNT(*) FILTER (WHERE t.completed_at IS NOT NULL AND t.assignee_id = $1 \
                              AND (t.completed_at AT TIME ZONE $3)::date BETWEEN $4 AND $5)::bigint, \
           COUNT(*) FILTER (WHERE t.completed_at IS NOT NULL AND (t.completed_at AT TIME ZONE $3)::date BETWEEN $4 AND $5 \
                              AND {TASK_SCOPE})::bigint \
         FROM tasks t JOIN projects p ON p.id = t.project_id WHERE {seen}",
        seen = scope.seen
    );
    let (open_mine, open_all, overdue_mine, overdue_all, completed_mine, completed_all): (
        i64,
        i64,
        i64,
        i64,
        i64,
        i64,
    ) = sqlx::query_as(AssertSqlSafe(sql))
        .bind(me)
        .bind(today)
        .bind(tz)
        .bind(period.from)
        .bind(period.to)
        .bind(scope.project.as_deref())
        .bind(scope.client_id)
        .bind(scope.user_id)
        .fetch_one(db)
        .await?;
    Ok(SummaryTasks {
        open_mine,
        open_all,
        overdue_mine,
        overdue_all,
        completed_mine,
        completed_all,
    })
}

/// The tickets created and resolved in the range, under `scope`: the filters of the summary and the consent rule.
async fn summary_ticket_counts(
    db: &PgPool,
    tz: &str,
    period: Period,
    scope: TicketScope<'_>,
) -> Result<(i64, i64), AppError> {
    let seen = scope.seen;
    let sql = format!(
        "SELECT COUNT(*) FILTER (WHERE (t.created_at AT TIME ZONE $5)::date BETWEEN $6 AND $7)::bigint, \
                COUNT(*) FILTER (WHERE t.resolved_at IS NOT NULL AND (t.resolved_at AT TIME ZONE $5)::date BETWEEN $6 AND $7)::bigint \
         {TICKET_FROM} WHERE {TICKET_WHERE} AND {seen}"
    );
    Ok(sqlx::query_as(AssertSqlSafe(sql))
        .bind(scope.client)
        .bind(scope.ai)
        .bind(scope.project)
        .bind(scope.assignee)
        .bind(tz)
        .bind(period.from)
        .bind(period.to)
        .fetch_one(db)
        .await?)
}

/// The tickets unread for the caller, over every ticket the AI rule lets it see: the unread filter of the ticket list. The
/// filters of the summary never change it. Binds `$1` the caller, `$2` true (internal messages count), `$3` the AI rule.
async fn unread_for_caller(db: &PgPool, me: Uuid, ai: bool, seen: &str) -> Result<i64, AppError> {
    let sql = format!(
        "SELECT COUNT(*) FILTER (WHERE {UNREAD})::bigint FROM tickets t JOIN clients c ON c.id = t.client_id \
         WHERE (NOT $3::bool OR c.ai_enabled) AND {seen}"
    );
    Ok(sqlx::query_scalar(AssertSqlSafe(sql))
        .bind(me)
        .bind(true)
        .bind(ai)
        .fetch_one(db)
        .await?)
}

/// The summary (`GET /reports/summary`). Staff only, over what the caller sees. The time figures of the team are everybody's only for
/// whoever reads the reports; for anybody else they are the caller's own. The filters are checked as the time report checks them; an unknown value
/// matches nothing, as it does there.
pub async fn summary(
    db: &PgPool,
    actor: &Actor,
    query: SummaryQuery,
    now: DateTime<Utc>,
) -> Result<SummaryDto, AppError> {
    actor.require_staff()?;
    let today = today_of(actor, now);
    let period = Period::resolve(query.from, query.to, today)?;
    let scope = EntryScope::new(
        actor,
        period,
        query.project.as_deref(),
        query.client_id.as_deref(),
        query.user_id.as_deref(),
        None,
    )?;
    let week = Period {
        from: week_start(today),
        to: week_start(today) + Duration::days(6),
    };
    let tz = actor.tz.name();
    let ai = tickets::ai_facing(actor);
    let me = actor.user_id;
    let (my_minutes_today, my_minutes_this_week) =
        my_minutes(db, me, &scope.seen, today, week).await?;
    let time_scope = if actor.can(Permission::ReportsView) {
        scope.clone()
    } else {
        EntryScope {
            user_id: Some(me),
            ..scope.clone()
        }
    };
    let team = entry_totals(db, &time_scope).await?;
    let people_with_time = people_with_entries(db, &time_scope).await?;
    let seen = tickets::seen(actor);
    let ticket_scope = TicketScope::for_summary(&scope, ai, &seen);
    let open_by_status = ticket_status_counts(db, ticket_scope)
        .await?
        .into_iter()
        .filter(|count| count.status.is_open())
        .collect();
    let (created, resolved) = summary_ticket_counts(db, tz, period, ticket_scope).await?;
    Ok(SummaryDto {
        from: period.from,
        to: period.to,
        today,
        week_from: week.from,
        week_to: week.to,
        my_minutes_today,
        my_minutes_this_week,
        team_minutes: team.minutes,
        billable_minutes: team.billable_minutes,
        people_with_time,
        tasks: summary_tasks(db, me, today, tz, &scope).await?,
        tickets: SummaryTickets {
            open_by_status,
            created,
            resolved,
            unread_for_me: unread_for_caller(db, me, ai, &seen).await?,
            first_response: response_stats(db, ticket_scope, tz, period, "t.first_response_at")
                .await?,
            resolution: response_stats(db, ticket_scope, tz, period, "t.resolved_at").await?,
        },
        excluded_clients: tickets::ai_excluded_clients(db, actor).await?,
    })
}

/// The portal counters of a client user (`GET /portal/summary`). Only client users read it: staff are `forbidden`. The
/// counts cover the caller's client.
pub async fn portal_summary(
    db: &PgPool,
    actor: &Actor,
    now: DateTime<Utc>,
) -> Result<PortalSummaryDto, AppError> {
    if actor.kind != UserKind::Client {
        return Err(AppError::Forbidden);
    }
    let client = actor.client_id.unwrap_or(Uuid::nil());
    let by_status = ticket_status_counts(
        db,
        TicketScope::for_report(Some(client), false, &tickets::seen(actor)),
    )
    .await?;
    let open = by_status
        .iter()
        .filter(|count| count.status.is_open())
        .map(|count| count.count)
        .sum::<i64>();
    let waiting_on_client = by_status
        .iter()
        .find(|count| count.status == TicketStatus::WaitingClient)
        .map_or(0, |count| count.count);
    let cutoff = now - Duration::days(RECENT_DAYS);
    let (updated_recently, unread): (i64, i64) = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT COUNT(*) FILTER (WHERE t.updated_at >= $4)::bigint, \
                COUNT(*) FILTER (WHERE {UNREAD})::bigint \
         FROM tickets t WHERE t.client_id = $3"
    )))
    .bind(actor.user_id)
    .bind(false)
    .bind(client)
    .bind(cutoff)
    .fetch_one(db)
    .await?;
    Ok(PortalSummaryDto {
        by_status,
        open,
        waiting_on_client,
        updated_recently,
        recent_days: RECENT_DAYS,
        unread,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(text: &str) -> NaiveDate {
        text.parse().expect("a date")
    }

    #[test]
    fn the_renderer_stops_as_soon_as_the_file_passes_its_cap() {
        // Entries of one kilobyte of note each: with a cap of 5 000 bytes the file passes it after a few lines, and the renderer must
        // not read the rest (milestone M5-0S, item 3). A counting iterator shows how many entries it read.
        let entries: Vec<CsvEntry> = (0..100)
            .map(|index| CsvEntry {
                work_date: day("2026-03-02"),
                person: format!("Person {index}"),
                client: Some("Acme".to_owned()),
                project: "WEB".to_owned(),
                task_key: format!("WEB-{}", index + 1),
                task_title: "Build the board".to_owned(),
                minutes: 30,
                billable: true,
                note: "n".repeat(1024),
            })
            .collect();
        let read = std::cell::Cell::new(0_usize);
        let counted = entries.iter().inspect(|_| read.set(read.get() + 1));

        assert!(render_csv(Locale::En, ',', counted, 5_000).is_none());
        assert!(
            read.get() < entries.len(),
            "the renderer read {} of {} entries",
            read.get(),
            entries.len()
        );

        let small = entries.iter().take(2);
        let body = render_csv(Locale::En, ',', small, MAX_CSV_BYTES).expect("two entries fit");
        assert!(body.starts_with('\u{feff}'), "a byte order mark leads");
        assert_eq!(body.matches("\r\n").count(), 3, "a header and two lines");
    }

    /// The names of the fields a validation error refuses, joined with commas.
    fn refused_on(err: AppError) -> String {
        match err {
            AppError::Validation(fields) => fields.keys().cloned().collect::<Vec<_>>().join(","),
            other => format!("not a validation error: {other}"),
        }
    }

    #[test]
    fn a_date_at_the_limits_of_the_calendar_is_refused_by_name_and_never_panics() {
        let today = day("2026-11-14");
        // The largest and the smallest date the calendar holds: the years of the given end are checked before any day is added.
        assert_eq!(
            refused_on(Period::resolve(Some(NaiveDate::MAX), None, today).unwrap_err()),
            "from"
        );
        assert_eq!(
            refused_on(Period::resolve(None, Some(NaiveDate::MIN), today).unwrap_err()),
            "to"
        );
        assert_eq!(
            refused_on(
                Period::resolve(Some(NaiveDate::MAX), Some(NaiveDate::MAX), today).unwrap_err()
            ),
            "from"
        );
        // A `from` in the last year gives an end in the year after: the computed end is named.
        assert_eq!(
            refused_on(Period::resolve(Some(day("2100-12-31")), None, today).unwrap_err()),
            "to"
        );
        // A `to` in the first year gives a start in the year before.
        assert_eq!(
            refused_on(Period::resolve(None, Some(day("2000-01-03")), today).unwrap_err()),
            "from"
        );
        // Inside the years the rules are unchanged: a week from `from` ends on the last day of 2100.
        assert!(Period::resolve(Some(day("2100-12-25")), None, today).is_ok());
        assert!(Period::resolve(None, Some(day("2000-01-07")), today).is_ok());
    }

    #[test]
    fn every_grouping_fetches_one_row_more_than_the_answer_holds() {
        // Day and week are the date groupings: before this, they fetched every day and split pair before the cut (milestone
        // M6-0S, item 3).
        let fetch = format!("LIMIT {}", MAX_REPORT_ROWS + 1);
        for group in [ReportGroup::Day, ReportGroup::Week, ReportGroup::Project] {
            for split in [None, Some(ReportGroup::Task)] {
                assert!(
                    time_rows_sql(group, split, "true").ends_with(&fetch),
                    "{group:?} split {split:?} must fetch with the same limit"
                );
            }
        }
    }

    #[test]
    fn the_default_range_is_the_current_week_monday_to_sunday() {
        // 2026-11-14 is a Saturday: its week starts on Monday 2026-11-09.
        let period = Period::resolve(None, None, day("2026-11-14")).expect("valid");
        assert_eq!(period.from, day("2026-11-09"));
        assert_eq!(period.to, day("2026-11-15"));
        assert_eq!(period.from.weekday(), chrono::Weekday::Mon);
    }

    #[test]
    fn a_single_end_gives_a_week_from_or_to_it() {
        let today = day("2026-11-14");
        let from = Period::resolve(Some(day("2026-11-02")), None, today).expect("valid");
        assert_eq!((from.from, from.to), (day("2026-11-02"), day("2026-11-08")));
        let to = Period::resolve(None, Some(day("2026-11-08")), today).expect("valid");
        assert_eq!((to.from, to.to), (day("2026-11-02"), day("2026-11-08")));
    }

    #[test]
    fn a_range_of_366_days_is_kept_and_367_is_refused() {
        let today = day("2026-11-14");
        // 2026 is not a leap year: 2026-01-01 to 2026-12-31 holds 365 days.
        let year = Period::resolve(Some(day("2026-01-01")), Some(day("2026-12-31")), today)
            .expect("365 days are allowed");
        assert_eq!((year.to - year.from).num_days() + 1, 365);
        // 2028 is a leap year: 2028-01-01 to 2028-12-31 holds 366 days, which is the most a range may hold.
        let leap = Period::resolve(Some(day("2028-01-01")), Some(day("2028-12-31")), today)
            .expect("366 days are allowed");
        assert_eq!((leap.to - leap.from).num_days() + 1, 366);
        let too_long = Period::resolve(Some(day("2028-01-01")), Some(day("2029-01-01")), today);
        assert!(
            matches!(too_long, Err(AppError::Validation(ref fields)) if fields.contains_key("to")),
            "367 days are refused on to"
        );
    }

    #[test]
    fn a_range_that_ends_before_it_starts_is_refused_on_to() {
        let refused = Period::resolve(
            Some(day("2026-11-10")),
            Some(day("2026-11-09")),
            day("2026-11-14"),
        );
        assert!(
            matches!(refused, Err(AppError::Validation(ref fields)) if fields.contains_key("to"))
        );
    }

    #[test]
    fn a_year_outside_2000_to_2100_is_refused_on_its_end() {
        let refused = Period::resolve(
            Some(day("1999-12-31")),
            Some(day("2000-01-02")),
            day("2026-11-14"),
        );
        assert!(
            matches!(refused, Err(AppError::Validation(ref fields)) if fields.contains_key("from"))
        );
    }

    #[test]
    fn weeks_start_on_monday() {
        assert_eq!(week_start(day("2026-11-09")), day("2026-11-09"));
        assert_eq!(week_start(day("2026-11-15")), day("2026-11-09"));
        assert_eq!(week_start(day("2026-11-08")), day("2026-11-02"));
    }

    #[test]
    fn the_week_series_holds_every_monday_the_range_touches() {
        // Wednesday to the next Tuesday: two weeks, starting on the Mondays of 11-04 and 11-11.
        let period = Period {
            from: day("2026-11-06"),
            to: day("2026-11-10"),
        };
        assert_eq!(period.weeks(), vec![day("2026-11-02"), day("2026-11-09")]);
        assert_eq!(period.days().len(), 5);
    }

    #[test]
    fn a_zero_filled_day_series_keeps_empty_days() {
        let keys = vec![
            "2026-11-02".to_owned(),
            "2026-11-03".to_owned(),
            "2026-11-04".to_owned(),
        ];
        let row = |key: &str, minutes: i64| TimeReportRow {
            key: key.to_owned(),
            label: key.to_owned(),
            split_key: None,
            split_label: None,
            minutes,
            billable_minutes: minutes,
            entries: 1,
        };
        let filled = fill_dates(&keys, vec![row("2026-11-03", 90)]);
        let minutes: Vec<(String, i64)> =
            filled.iter().map(|r| (r.key.clone(), r.minutes)).collect();
        assert_eq!(
            minutes,
            vec![
                ("2026-11-02".to_owned(), 0),
                ("2026-11-03".to_owned(), 90),
                ("2026-11-04".to_owned(), 0),
            ]
        );
    }

    #[test]
    fn a_grouping_is_read_only_from_its_fixed_names() {
        assert_eq!(
            ReportGroup::parse("group_by", " week ").expect("valid"),
            ReportGroup::Week
        );
        assert!(matches!(
            ReportGroup::parse("group_by", "day; drop table users"),
            Err(AppError::Validation(ref fields)) if fields.contains_key("group_by")
        ));
    }

    #[test]
    fn a_cell_that_starts_like_a_formula_is_guarded() {
        assert_eq!(csv_cell("=SUM(A1)", ','), "'=SUM(A1)");
        assert_eq!(csv_cell("+1", ','), "'+1");
        assert_eq!(csv_cell("-2", ';'), "'-2");
        assert_eq!(csv_cell("@cmd", ','), "'@cmd");
        assert_eq!(csv_cell("plain", ','), "plain");
    }

    #[test]
    fn a_cell_with_the_separator_a_quote_or_a_line_break_is_quoted() {
        assert_eq!(csv_cell("a,b", ','), "\"a,b\"");
        assert_eq!(csv_cell("a,b", ';'), "a,b");
        assert_eq!(csv_cell("say \"hi\"", ','), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_cell("one\ntwo", ','), "\"one\ntwo\"");
        assert_eq!(csv_cell("a;b", ';'), "\"a;b\"");
    }

    #[test]
    fn a_line_ends_with_crlf_and_the_file_starts_with_a_byte_order_mark() {
        let entry = CsvEntry {
            work_date: day("2026-11-10"),
            person: "=Ana".to_owned(),
            client: None,
            project: "WEB".to_owned(),
            task_key: "WEB-1".to_owned(),
            task_title: "Set up; the server".to_owned(),
            minutes: 135,
            billable: false,
            note: String::new(),
        };
        let text = render_csv(Locale::En, ';', [&entry].into_iter(), MAX_CSV_BYTES)
            .expect("one entry fits");
        assert!(text.starts_with('\u{feff}'));
        let lines: Vec<&str> = text.trim_start_matches('\u{feff}').split("\r\n").collect();
        assert_eq!(
            lines[0],
            "Date;Person;Client;Project;Task;Task title;Minutes;Billable;Note"
        );
        assert_eq!(
            lines[1],
            "2026-11-10;'=Ana;;WEB;WEB-1;\"Set up; the server\";135;no;"
        );
        assert_eq!(lines[2], "");
    }

    #[test]
    fn the_minutes_of_a_percentile_are_rounded_to_two_decimals() {
        assert_eq!(minutes_of(Some(5400.0)), Some(90.0));
        assert_eq!(minutes_of(Some(2760.0 / 1.0)), Some(46.0));
        assert_eq!(minutes_of(Some(100.0)), Some(1.67));
        assert_eq!(minutes_of(None), None);
    }
}
