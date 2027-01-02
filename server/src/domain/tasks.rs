//! Tasks and their comments (milestone M2: data model, rules and API). A task belongs to a project and has the key
//! `<project key>-<number>`, numbered from the project's own counter. Staff only, each in the projects of its scope: whoever works
//! tasks creates and edits them and comments, and a client user gets `forbidden`. An archived project takes no new task. Each change writes its
//! activity row in the same transaction. The HTTP handlers in `http::tasks` are thin adapters over these functions.

use std::fmt;

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{AssertSqlSafe, PgConnection, PgPool};
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    actor::Actor,
    domain::{
        access::{self, Permission},
        activity::{self, Changes, Entry, logged_text},
        common::{Clearable, Page, search_pattern},
        projects, tickets, time, validation,
    },
    error::AppError,
};

/// Where a task stands. The status moves freely between the values (milestone M2 rules).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum TaskStatus {
    Backlog,
    Todo,
    InProgress,
    InReview,
    Done,
    Canceled,
}

impl TaskStatus {
    /// Reads a status as the API spells it. Any other text is a validation error on `status`.
    pub fn parse(raw: &str) -> Result<Self, AppError> {
        match raw {
            "backlog" => Ok(Self::Backlog),
            "todo" => Ok(Self::Todo),
            "in_progress" => Ok(Self::InProgress),
            "in_review" => Ok(Self::InReview),
            "done" => Ok(Self::Done),
            "canceled" => Ok(Self::Canceled),
            _ => Err(AppError::field(
                "status",
                "Use backlog, todo, in_progress, in_review, done or canceled.",
            )),
        }
    }

    /// The spelling the API and the database use.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Backlog => "backlog",
            Self::Todo => "todo",
            Self::InProgress => "in_progress",
            Self::InReview => "in_review",
            Self::Done => "done",
            Self::Canceled => "canceled",
        }
    }
}

/// How urgent a task is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum TaskPriority {
    Low,
    Medium,
    High,
    Urgent,
}

/// What kind of work a task is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum TaskKind {
    Task,
    Bug,
    Improvement,
}

/// The key of a task, `<project key>-<number>` (`WEB-12`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskKey {
    pub project: String,
    pub number: i32,
}

impl TaskKey {
    /// Reads a key from a path or a filter. Lowercase is accepted, so `web-12` is `WEB-12`. `None` when the text is not a
    /// task key: a project key, a dash, and a number of at least 1 written without sign or leading zeros.
    pub fn parse(raw: &str) -> Option<Self> {
        let (project, digits) = raw.trim().split_once('-')?;
        let project = project.to_ascii_uppercase();
        if !projects::is_key(&project) {
            return None;
        }
        let number: i32 = digits.parse().ok()?;
        (number >= 1 && number.to_string() == digits).then_some(Self { project, number })
    }
}

impl fmt::Display for TaskKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.project, self.number)
    }
}

/// A task as the API shows it in lists. `logged_minutes` sums the finished time entries of the task (see `TASK_SELECT`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TaskDto {
    pub id: Uuid,
    pub key: String,
    pub project_key: String,
    pub project_name: String,
    pub number: i32,
    pub title: String,
    pub status: TaskStatus,
    pub priority: TaskPriority,
    pub kind: TaskKind,
    pub assignee_id: Option<Uuid>,
    pub assignee_name: Option<String>,
    pub reporter_id: Option<Uuid>,
    pub reporter_name: Option<String>,
    /// The key of the ticket this task is linked to (`TK-1001`), when it is linked.
    pub ticket_key: Option<String>,
    pub estimate_minutes: Option<i32>,
    pub logged_minutes: i64,
    pub due_date: Option<NaiveDate>,
    pub completed_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// How many comments a task detail carries: the newest ones. `comments_total` says how many the task has in all (M2 security
/// review: an answer must not grow with what clients write).
pub const DETAIL_COMMENTS: i64 = 50;

/// A task with its description, comments and time summary: what `GET /tasks/{key}` and the answer of a PATCH show.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TaskDetailDto {
    #[serde(flatten)]
    #[ts(flatten)]
    pub task: TaskDto,
    pub description: String,
    /// The newest comments of the task, oldest first: at most 50 of them.
    pub comments: Vec<TaskCommentDto>,
    /// How many comments the task has in all.
    pub comments_total: i64,
    /// True when `comments` leaves some of the task's comments out.
    pub comments_truncated: bool,
    pub time: TaskTimeSummary,
}

/// The time on a task: the minutes of its finished entries, how many entries it has, and who has a timer running on it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TaskTimeSummary {
    pub logged_minutes: i64,
    /// The entries that are not deleted, finished or running.
    pub entries_count: i64,
    pub running_users: Vec<RunningUser>,
}

/// A person whose timer is running on a task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::FromRow)]
#[ts(export)]
pub struct RunningUser {
    pub user_id: Uuid,
    pub user_name: String,
}

/// A comment on a task, as the API shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, sqlx::FromRow)]
#[ts(export)]
pub struct TaskCommentDto {
    pub id: Uuid,
    pub author_id: Option<Uuid>,
    pub author_name: Option<String>,
    pub body: String,
    pub created_at: DateTime<Utc>,
}

/// A page of the comments of a task, oldest first (`GET /tasks/{key}/comments`). Exported to `app/src/types/api` by
/// `scripts/gen-types.sh`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TaskCommentList {
    pub items: Vec<TaskCommentDto>,
    pub total: i64,
}

/// A page of [`TaskDto`]. Exported to `app/src/types/api` by `scripts/gen-types.sh`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TaskList {
    pub items: Vec<TaskDto>,
    pub total: i64,
}

/// Body of `POST /tasks`. Only `project` and `title` are required. An unknown field is refused.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct CreateTask {
    pub project: String,
    pub title: String,
    #[ts(optional = nullable)]
    pub description: Option<String>,
    #[ts(optional = nullable)]
    pub status: Option<TaskStatus>,
    #[ts(optional = nullable)]
    pub priority: Option<TaskPriority>,
    #[ts(optional = nullable)]
    pub kind: Option<TaskKind>,
    #[ts(optional = nullable)]
    pub assignee_id: Option<Uuid>,
    #[ts(optional = nullable)]
    pub estimate_minutes: Option<i32>,
    #[ts(optional = nullable)]
    pub due_date: Option<NaiveDate>,
}

/// Body of `PATCH /tasks/{key}`: any field of the create body except `project`. A field that can be cleared takes
/// `null` (the assignee, the estimate and the due date). Unknown fields are refused.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct UpdateTask {
    #[ts(optional = nullable)]
    pub title: Option<String>,
    #[ts(optional = nullable)]
    pub description: Option<String>,
    #[ts(optional = nullable)]
    pub status: Option<TaskStatus>,
    #[ts(optional = nullable)]
    pub priority: Option<TaskPriority>,
    #[ts(optional = nullable)]
    pub kind: Option<TaskKind>,
    #[serde(default)]
    #[ts(optional, type = "string | null")]
    pub assignee_id: Clearable<Uuid>,
    #[serde(default)]
    #[ts(optional, type = "number | null")]
    pub estimate_minutes: Clearable<i32>,
    #[serde(default)]
    #[ts(optional, type = "string | null")]
    pub due_date: Clearable<NaiveDate>,
}

/// Body of `POST /tasks/{key}/comments`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct CreateTaskComment {
    pub body: String,
}

/// Who a task list is filtered to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssigneeFilter {
    /// The caller's own tasks.
    Me,
    /// Tasks nobody is assigned to.
    Unassigned,
    /// The tasks of one team member.
    User(Uuid),
}

impl AssigneeFilter {
    /// Reads `assignee` as the API spells it: `me`, `none`, or the id of a user.
    pub fn parse(raw: &str) -> Result<Self, AppError> {
        match raw.trim() {
            "me" => Ok(Self::Me),
            "none" => Ok(Self::Unassigned),
            other => Uuid::parse_str(other).map(Self::User).map_err(|_| {
                AppError::field("assignee", "Use me, none or the id of a team member.")
            }),
        }
    }
}

/// The columns a task list can be sorted by. Nothing else reaches the SQL (see [`TaskSort::order_by`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortField {
    Key,
    Title,
    Status,
    Priority,
    DueDate,
    EstimateMinutes,
    CreatedAt,
    UpdatedAt,
}

/// The sort of a task list: one column, ascending or descending. Without a sort the newest update comes first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskSort {
    pub field: SortField,
    pub descending: bool,
}

impl Default for TaskSort {
    fn default() -> Self {
        Self {
            field: SortField::UpdatedAt,
            descending: true,
        }
    }
}

const SORT_MESSAGE: &str = "Sort by key, title, status, priority, due_date, estimate_minutes, created_at or updated_at; \
     add a leading - for descending.";

impl TaskSort {
    /// Reads `sort` as the API spells it: a field name, with a leading `-` for descending. Any other name is refused.
    pub fn parse(raw: &str) -> Result<Self, AppError> {
        let raw = raw.trim();
        let (descending, name) = match raw.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, raw),
        };
        let field = match name {
            "key" => SortField::Key,
            "title" => SortField::Title,
            "status" => SortField::Status,
            "priority" => SortField::Priority,
            "due_date" => SortField::DueDate,
            "estimate_minutes" => SortField::EstimateMinutes,
            "created_at" => SortField::CreatedAt,
            "updated_at" => SortField::UpdatedAt,
            _ => return Err(AppError::field("sort", SORT_MESSAGE)),
        };
        Ok(Self { field, descending })
    }

    /// The `ORDER BY` terms of this sort. Every term is a constant of this module: the field and the direction choose one
    /// of them, so no text from the client reaches the SQL. Ties are broken by the task id, and missing dates and
    /// estimates go last in both directions.
    fn order_by(self) -> &'static str {
        match (self.field, self.descending) {
            (SortField::Key, false) => "p.key ASC, t.number ASC, t.id ASC",
            (SortField::Key, true) => "p.key DESC, t.number DESC, t.id DESC",
            (SortField::Title, false) => "lower(t.title) ASC, t.id ASC",
            (SortField::Title, true) => "lower(t.title) DESC, t.id DESC",
            (SortField::Status, false) => {
                "CASE t.status WHEN 'backlog' THEN 0 WHEN 'todo' THEN 1 WHEN 'in_progress' THEN 2 \
                 WHEN 'in_review' THEN 3 WHEN 'done' THEN 4 ELSE 5 END ASC, t.id ASC"
            }
            (SortField::Status, true) => {
                "CASE t.status WHEN 'backlog' THEN 0 WHEN 'todo' THEN 1 WHEN 'in_progress' THEN 2 \
                 WHEN 'in_review' THEN 3 WHEN 'done' THEN 4 ELSE 5 END DESC, t.id DESC"
            }
            (SortField::Priority, false) => {
                "CASE t.priority WHEN 'low' THEN 0 WHEN 'medium' THEN 1 WHEN 'high' THEN 2 ELSE 3 END ASC, t.id ASC"
            }
            (SortField::Priority, true) => {
                "CASE t.priority WHEN 'low' THEN 0 WHEN 'medium' THEN 1 WHEN 'high' THEN 2 ELSE 3 END DESC, t.id DESC"
            }
            (SortField::DueDate, false) => "t.due_date ASC NULLS LAST, t.id ASC",
            (SortField::DueDate, true) => "t.due_date DESC NULLS LAST, t.id DESC",
            (SortField::EstimateMinutes, false) => "t.estimate_minutes ASC NULLS LAST, t.id ASC",
            (SortField::EstimateMinutes, true) => "t.estimate_minutes DESC NULLS LAST, t.id DESC",
            (SortField::CreatedAt, false) => "t.created_at ASC, t.id ASC",
            (SortField::CreatedAt, true) => "t.created_at DESC, t.id DESC",
            (SortField::UpdatedAt, false) => "t.updated_at ASC, t.id ASC",
            (SortField::UpdatedAt, true) => "t.updated_at DESC, t.id DESC",
        }
    }
}

/// Filters of `GET /tasks`. They combine with AND.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TaskFilter {
    /// A project key. An unknown key matches no task.
    pub project: Option<String>,
    /// The statuses to keep; empty keeps every status.
    pub statuses: Vec<TaskStatus>,
    pub assignee: Option<AssigneeFilter>,
    pub priority: Option<TaskPriority>,
    pub kind: Option<TaskKind>,
    /// Free text, matched against the title and the key without regard to case.
    pub q: Option<String>,
    /// Tasks due strictly before this date. A task without a due date is not matched.
    pub due_before: Option<NaiveDate>,
    /// Tasks updated at or after this instant.
    pub updated_since: Option<DateTime<Utc>>,
    pub sort: TaskSort,
}

/// A task to insert, already checked by the caller.
#[derive(Debug, Clone, PartialEq)]
pub struct NewTask {
    pub title: String,
    pub description: String,
    pub status: TaskStatus,
    pub priority: TaskPriority,
    pub kind: TaskKind,
    pub assignee_id: Option<Uuid>,
    pub estimate_minutes: Option<i32>,
    pub due_date: Option<NaiveDate>,
    /// The ticket the task is linked to (M3-B), or `None`.
    pub ticket_id: Option<Uuid>,
}

/// A task that was just inserted: its id and its key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskRef {
    pub id: Uuid,
    pub key: TaskKey,
}

/// The columns of a task with what a list shows: its project, its people and the minutes logged on it. The minutes are
/// the rule of milestone M2 (Duration), the same expression the time entries use (`time::ENTRY_MINUTES_SQL`): each
/// finished, not deleted time entry counts its length in whole minutes, floored and at least 1. Every task query starts
/// with it, so the rows always convert the same way.
fn task_select(actor: &Actor) -> String {
    format!(
        "SELECT t.id, p.key AS project_key, p.name AS project_name, t.number, t.title, t.status, \
         t.priority, t.kind, t.assignee_id, a.name AS assignee_name, t.reporter_id, r.name AS reporter_name, \
         t.estimate_minutes, \
         (SELECT COALESCE(SUM({minutes}), 0)::bigint \
            FROM time_entries te \
            WHERE te.task_id = t.id AND te.deleted_at IS NULL AND te.ended_at IS NOT NULL) AS logged_minutes, \
         t.due_date, t.completed_at, t.created_at, t.updated_at, \
         CASE WHEN tk.number IS NULL THEN NULL ELSE 'TK-' || tk.number::text END AS ticket_key, \
         tc.ai_enabled AS ticket_ai_enabled, \
         tk.id IS NOT NULL AND {ticket_seen} AS ticket_seen \
         FROM tasks t \
         JOIN projects p ON p.id = t.project_id \
         LEFT JOIN users a ON a.id = t.assignee_id \
         LEFT JOIN users r ON r.id = t.reporter_id \
         LEFT JOIN tickets tk ON tk.id = t.ticket_id \
         LEFT JOIN clients tc ON tc.id = tk.client_id",
        minutes = time::ENTRY_MINUTES_SQL,
        ticket_seen = access::sees(actor, "tk.client_id", "tk.project_id")
    )
}

/// `task_select()` followed by `tail`. Both parts are constants of this module, or a fragment that [`TaskSort::order_by`]
/// chose from its whitelist, so the statement contains no client text.
fn task_query(actor: &Actor, tail: &str) -> AssertSqlSafe<String> {
    AssertSqlSafe(format!("{} {tail}", task_select(actor)))
}

/// The WHERE of the task list, with one bind per filter (`$1` to `$9`). Each filter is optional: a NULL or an empty bind
/// matches every row.
const TASK_FILTERS: &str = "($1::text IS NULL OR p.key = $1) \
     AND (cardinality($2::text[]) = 0 OR t.status = ANY($2::text[])) \
     AND ($3::uuid IS NULL OR t.assignee_id = $3) \
     AND (NOT $4::bool OR t.assignee_id IS NULL) \
     AND ($5::text IS NULL OR t.priority = $5) \
     AND ($6::text IS NULL OR t.kind = $6) \
     AND ($7::text IS NULL OR t.title ILIKE $7 OR (p.key || '-' || t.number::text) ILIKE $7) \
     AND ($8::date IS NULL OR t.due_date < $8) \
     AND ($9::timestamptz IS NULL OR t.updated_at >= $9)";

#[derive(sqlx::FromRow)]
struct TaskRow {
    id: Uuid,
    project_key: String,
    project_name: String,
    number: i32,
    title: String,
    status: TaskStatus,
    priority: TaskPriority,
    kind: TaskKind,
    assignee_id: Option<Uuid>,
    assignee_name: Option<String>,
    reporter_id: Option<Uuid>,
    reporter_name: Option<String>,
    ticket_key: Option<String>,
    /// The AI consent of the client of the linked ticket (`None` without a ticket). It decides the ticket key of an AI-facing
    /// caller and is never part of the answer.
    ticket_ai_enabled: Option<bool>,
    /// True when the linked ticket is inside the caller's scope.
    ticket_seen: bool,
    estimate_minutes: Option<i32>,
    logged_minutes: i64,
    due_date: Option<NaiveDate>,
    completed_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl TaskRow {
    /// The task as `actor` may see it. A linked ticket outside the caller's scope gives a `null` key. An AI-facing caller (`tickets::ai_facing`) gets a `null` ticket key when the linked
    /// ticket's client has no AI consent: the key would name a ticket the caller may not read (milestone M6-0S, item 7). A session
    /// still sees the key, and so does an AI-facing caller whose client gave its consent.
    fn into_dto(self, actor: &Actor) -> TaskDto {
        let ticket_key = match self.ticket_ai_enabled {
            _ if !self.ticket_seen => None,
            Some(false) if tickets::ai_facing(actor) => None,
            _ => self.ticket_key,
        };
        TaskDto {
            key: format!("{}-{}", self.project_key, self.number),
            id: self.id,
            project_key: self.project_key,
            project_name: self.project_name,
            number: self.number,
            title: self.title,
            status: self.status,
            priority: self.priority,
            kind: self.kind,
            assignee_id: self.assignee_id,
            assignee_name: self.assignee_name,
            reporter_id: self.reporter_id,
            reporter_name: self.reporter_name,
            ticket_key,
            estimate_minutes: self.estimate_minutes,
            logged_minutes: self.logged_minutes,
            due_date: self.due_date,
            completed_at: self.completed_at,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

/// The fields an update compares, read with the task row locked until the end of the transaction.
#[derive(sqlx::FromRow)]
struct CurrentTask {
    id: Uuid,
    project_id: Uuid,
    client_id: Option<Uuid>,
    title: String,
    description: String,
    status: TaskStatus,
    priority: TaskPriority,
    kind: TaskKind,
    assignee_id: Option<Uuid>,
    estimate_minutes: Option<i32>,
    due_date: Option<NaiveDate>,
    completed_at: Option<DateTime<Utc>>,
}

/// The SQL condition of the tasks that `actor` sees: the ones of the projects `p` of its scope.
fn seen(actor: &Actor) -> String {
    access::sees(actor, "p.client_id", "p.id")
}

/// The id of the task with `key`. `None` when no task has it, or when `actor` does not see it.
pub async fn find_id(
    conn: &mut PgConnection,
    actor: &Actor,
    key: &TaskKey,
) -> Result<Option<Uuid>, AppError> {
    Ok(sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT t.id FROM tasks t JOIN projects p ON p.id = t.project_id WHERE p.key = $1 AND t.number = $2 AND {}",
        seen(actor)
    )))
    .bind(&key.project)
    .bind(key.number)
    .fetch_optional(conn)
    .await?)
}

/// Reads one task as the list shows it, after a write made in the caller's transaction. A task that is missing then is an
/// internal error.
pub async fn read_dto(
    conn: &mut PgConnection,
    actor: &Actor,
    id: Uuid,
) -> Result<TaskDto, AppError> {
    find_dto(conn, actor, id).await?.ok_or_else(|| {
        AppError::Internal("a task written in this transaction is missing".to_owned())
    })
}

/// Reads one task as the list shows it. `None` when it does not exist.
async fn find_dto(
    conn: &mut PgConnection,
    actor: &Actor,
    id: Uuid,
) -> Result<Option<TaskDto>, AppError> {
    Ok(
        sqlx::query_as::<_, TaskRow>(task_query(actor, "WHERE t.id = $1"))
            .bind(id)
            .fetch_optional(conn)
            .await?
            .map(|row| row.into_dto(actor)),
    )
}

/// Reads one task with its description, comments and time summary. `None` when it does not exist or `actor` does not see it.
async fn detail(
    conn: &mut PgConnection,
    actor: &Actor,
    key: &TaskKey,
) -> Result<Option<TaskDetailDto>, AppError> {
    let tail = format!("WHERE p.key = $1 AND t.number = $2 AND {}", seen(actor));
    let Some(row) = sqlx::query_as::<_, TaskRow>(task_query(actor, &tail))
        .bind(&key.project)
        .bind(key.number)
        .fetch_optional(&mut *conn)
        .await?
    else {
        return Ok(None);
    };
    let id = row.id;
    let logged_minutes = row.logged_minutes;
    let description: String = sqlx::query_scalar("SELECT description FROM tasks WHERE id = $1")
        .bind(id)
        .fetch_one(&mut *conn)
        .await?;
    let comments_total: i64 =
        sqlx::query_scalar("SELECT count(*) FROM task_comments WHERE task_id = $1")
            .bind(id)
            .fetch_one(&mut *conn)
            .await?;
    // The newest comments are taken from the end and put back in order, so the answer still reads oldest first.
    let comments = sqlx::query_as::<_, TaskCommentDto>(
        "SELECT recent.id, recent.author_id, recent.author_name, recent.body, recent.created_at \
         FROM (SELECT c.id, c.author_id, u.name AS author_name, c.body, c.created_at \
               FROM task_comments c LEFT JOIN users u ON u.id = c.author_id \
               WHERE c.task_id = $1 \
               ORDER BY c.created_at DESC, c.id DESC \
               LIMIT $2) recent \
         ORDER BY recent.created_at, recent.id",
    )
    .bind(id)
    .bind(DETAIL_COMMENTS)
    .fetch_all(&mut *conn)
    .await?;
    let comments_truncated = comments_total > DETAIL_COMMENTS;
    let entries_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM time_entries WHERE task_id = $1 AND deleted_at IS NULL",
    )
    .bind(id)
    .fetch_one(&mut *conn)
    .await?;
    let running_users = sqlx::query_as::<_, RunningUser>(
        "SELECT te.user_id, u.name AS user_name \
         FROM time_entries te JOIN users u ON u.id = te.user_id \
         WHERE te.task_id = $1 AND te.deleted_at IS NULL AND te.ended_at IS NULL \
         ORDER BY u.name, te.user_id",
    )
    .bind(id)
    .fetch_all(&mut *conn)
    .await?;
    Ok(Some(TaskDetailDto {
        task: row.into_dto(actor),
        description,
        comments,
        comments_total,
        comments_truncated,
        time: TaskTimeSummary {
            logged_minutes,
            entries_count,
            running_users,
        },
    }))
}

/// The assignee of a task or a ticket of `client_id` in `project_id` must be an active staff member who sees it and may work on it,
/// which `permission` says.
pub async fn ensure_assignable(
    conn: &mut PgConnection,
    user_id: Uuid,
    permission: Permission,
    client_id: Option<Uuid>,
    project_id: Option<Uuid>,
) -> Result<(), AppError> {
    if access::can_work(conn, user_id, permission, client_id, project_id).await? {
        Ok(())
    } else {
        Err(AppError::field(
            "assignee_id",
            "Choose an active team member who sees this and works on it.",
        ))
    }
}

/// Inserts a task in the project `project_key` and returns its id and key. The project row is locked first, so the
/// archived check and the number see one state. The number comes from the project's counter, incremented in the same
/// transaction as the insert, so concurrent creates in one project get distinct consecutive numbers. An unknown project is
/// a validation error on `project`, an archived one a `conflict`. This writes no activity row: the caller records
/// `task.created`.
pub async fn insert(
    conn: &mut PgConnection,
    project_key: &str,
    new: &NewTask,
    reporter_id: Option<Uuid>,
    now: DateTime<Utc>,
) -> Result<TaskRef, AppError> {
    let (project_id, client_id, archived): (Uuid, Option<Uuid>, bool) = sqlx::query_as(
        "SELECT id, client_id, is_archived FROM projects WHERE key = $1 FOR NO KEY UPDATE",
    )
    .bind(project_key)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or_else(|| AppError::field("project", "Choose an existing project."))?;
    if archived {
        return Err(AppError::Conflict(
            "This project is archived, so it takes no new tasks.".to_owned(),
        ));
    }
    if let Some(assignee) = new.assignee_id {
        ensure_assignable(
            &mut *conn,
            assignee,
            Permission::TasksWork,
            client_id,
            Some(project_id),
        )
        .await?;
    }
    let number: i32 = sqlx::query_scalar(
        "UPDATE projects SET next_task_number = next_task_number + 1 WHERE id = $1 \
         RETURNING next_task_number - 1",
    )
    .bind(project_id)
    .fetch_one(&mut *conn)
    .await?;

    let id = Uuid::now_v7();
    let completed_at = (new.status == TaskStatus::Done).then_some(now);
    sqlx::query(
        "INSERT INTO tasks (id, project_id, number, title, description, status, priority, kind, assignee_id, \
                            reporter_id, estimate_minutes, due_date, completed_at, created_at, updated_at, ticket_id) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $14, $15)",
    )
    .bind(id)
    .bind(project_id)
    .bind(number)
    .bind(&new.title)
    .bind(&new.description)
    .bind(new.status)
    .bind(new.priority)
    .bind(new.kind)
    .bind(new.assignee_id)
    .bind(reporter_id)
    .bind(new.estimate_minutes)
    .bind(new.due_date)
    .bind(completed_at)
    .bind(now)
    .bind(new.ticket_id)
    .execute(&mut *conn)
    .await?;
    Ok(TaskRef {
        id,
        key: TaskKey {
            project: project_key.to_owned(),
            number,
        },
    })
}

/// Inserts a comment on the task `task_id` and returns its id. This writes no activity row: the caller records
/// `task.commented`.
pub async fn insert_comment(
    conn: &mut PgConnection,
    task_id: Uuid,
    author_id: Option<Uuid>,
    body: &str,
    now: DateTime<Utc>,
) -> Result<Uuid, AppError> {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO task_comments (id, task_id, author_id, body, created_at) VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(id)
    .bind(task_id)
    .bind(author_id)
    .bind(body)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(id)
}

/// Lists the tasks of the caller's scope, one page at a time. Staff only: a client user gets `forbidden`. A `me` assignee is the caller.
pub async fn list(
    db: &PgPool,
    actor: &Actor,
    filter: TaskFilter,
    page: Page,
) -> Result<TaskList, AppError> {
    actor.require_staff()?;
    let project = filter
        .project
        .as_deref()
        .map(normalise_filter_project)
        .transpose()?;
    let (assignee_id, unassigned) = match filter.assignee {
        None => (None, false),
        Some(AssigneeFilter::Me) => (Some(actor.user_id), false),
        Some(AssigneeFilter::User(id)) => (Some(id), false),
        Some(AssigneeFilter::Unassigned) => (None, true),
    };
    let statuses: Vec<String> = filter
        .statuses
        .iter()
        .map(|status| status.as_str().to_owned())
        .collect();
    let search = search_pattern(filter.q.as_deref())?;

    let count_sql = format!(
        "SELECT count(*) FROM tasks t JOIN projects p ON p.id = t.project_id \
         WHERE {TASK_FILTERS} AND {seen}",
        seen = seen(actor)
    );
    let total: i64 = sqlx::query_scalar(AssertSqlSafe(count_sql))
        .bind(project.as_deref())
        .bind(statuses.clone())
        .bind(assignee_id)
        .bind(unassigned)
        .bind(filter.priority)
        .bind(filter.kind)
        .bind(search.as_deref())
        .bind(filter.due_before)
        .bind(filter.updated_since)
        .fetch_one(db)
        .await?;

    let tail = format!(
        "WHERE {TASK_FILTERS} AND {} ORDER BY {} LIMIT $10 OFFSET $11",
        seen(actor),
        filter.sort.order_by()
    );
    let rows = sqlx::query_as::<_, TaskRow>(task_query(actor, &tail))
        .bind(project.as_deref())
        .bind(statuses)
        .bind(assignee_id)
        .bind(unassigned)
        .bind(filter.priority)
        .bind(filter.kind)
        .bind(search.as_deref())
        .bind(filter.due_before)
        .bind(filter.updated_since)
        .bind(page.limit)
        .bind(page.offset)
        .fetch_all(db)
        .await?;
    Ok(TaskList {
        items: rows.into_iter().map(|row| row.into_dto(actor)).collect(),
        total,
    })
}

/// A project key given as a filter: a key that breaks the rule is a validation error on `project`.
fn normalise_filter_project(raw: &str) -> Result<String, AppError> {
    projects::normalise_key(raw)
        .map_err(|_| AppError::field("project", "Use a project key such as WEB."))
}

/// Reads one task with its description, comments and time. Staff only; an unknown key, or one outside the caller's scope, is `not_found`.
pub async fn read(db: &PgPool, actor: &Actor, raw_key: &str) -> Result<TaskDetailDto, AppError> {
    actor.require_staff()?;
    let key = TaskKey::parse(raw_key).ok_or(AppError::NotFound)?;
    let mut conn = db.acquire().await?;
    detail(&mut conn, actor, &key)
        .await?
        .ok_or(AppError::NotFound)
}

/// Creates a task in a project of the caller's scope. Whoever works tasks. The status is `todo`, the priority `medium` and the kind `task`, unless given.
pub async fn create(
    db: &PgPool,
    actor: &Actor,
    input: CreateTask,
    now: DateTime<Utc>,
) -> Result<TaskDto, AppError> {
    actor.require(Permission::TasksWork)?;
    let project = projects::normalise_key(&input.project)
        .map_err(|_| AppError::field("project", "Choose an existing project."))?;
    let new = NewTask {
        title: validation::task_title(&input.title)?,
        description: validation::task_description(input.description.as_deref().unwrap_or(""))?,
        status: input.status.unwrap_or(TaskStatus::Todo),
        priority: input.priority.unwrap_or(TaskPriority::Medium),
        kind: input.kind.unwrap_or(TaskKind::Task),
        assignee_id: input.assignee_id,
        estimate_minutes: input
            .estimate_minutes
            .map(validation::estimate_minutes)
            .transpose()?,
        due_date: input.due_date,
        ticket_id: None,
    };

    let mut tx = db.begin().await?;
    projects::ensure_named(&mut tx, actor, &project).await?;
    let task = insert(&mut tx, &project, &new, Some(actor.user_id), now).await?;
    activity::record(
        &mut tx,
        Entry {
            actor_id: Some(actor.user_id),
            via: actor.via,
            client_label: actor.client_label.as_deref(),
            entity_type: "task",
            entity_id: Some(task.id),
            action: "task.created",
            data: json!({ "key": task.key.to_string(), "title": new.title.as_str() }),
        },
        now,
    )
    .await?;
    let dto = find_dto(&mut tx, actor, task.id).await?.ok_or_else(|| {
        AppError::Internal("a task created in this transaction is missing".to_owned())
    })?;
    tx.commit().await?;
    Ok(dto)
}

/// Edits a task: any field but its project. Whoever works tasks. Status moves freely; entering `done` sets `completed_at`
/// and leaving it clears it. A new assignee must be able to work on it. Only the fields that really change are written,
/// and `task.updated` records each one with its old and new value. An archived project does not block the edit.
pub async fn update(
    db: &PgPool,
    actor: &Actor,
    raw_key: &str,
    input: UpdateTask,
    now: DateTime<Utc>,
) -> Result<TaskDetailDto, AppError> {
    actor.require(Permission::TasksWork)?;
    let key = TaskKey::parse(raw_key).ok_or(AppError::NotFound)?;
    let title = input
        .title
        .as_deref()
        .map(validation::task_title)
        .transpose()?;
    let description = input
        .description
        .as_deref()
        .map(validation::task_description)
        .transpose()?;

    let mut tx = db.begin().await?;
    // The task row is locked before it is read, so two edits cannot overwrite each other.
    let current = sqlx::query_as::<_, CurrentTask>(AssertSqlSafe(format!(
        "SELECT t.id, t.project_id, p.client_id, t.title, t.description, t.status, t.priority, t.kind, t.assignee_id, t.estimate_minutes, \
                t.due_date, t.completed_at \
         FROM tasks t JOIN projects p ON p.id = t.project_id \
         WHERE p.key = $1 AND t.number = $2 AND {} \
         FOR NO KEY UPDATE OF t",
        seen(actor)
    )))
    .bind(&key.project)
    .bind(key.number)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(AppError::NotFound)?;

    let next_title = title.unwrap_or_else(|| current.title.clone());
    let next_description = description.unwrap_or_else(|| current.description.clone());
    let next_status = input.status.unwrap_or(current.status);
    let next_priority = input.priority.unwrap_or(current.priority);
    let next_kind = input.kind.unwrap_or(current.kind);
    let next_assignee = input.assignee_id.apply(current.assignee_id);
    let next_estimate = input.estimate_minutes.apply(current.estimate_minutes);
    if let Some(minutes) = next_estimate {
        validation::estimate_minutes(minutes)?;
    }
    let next_due = input.due_date.apply(current.due_date);
    let next_completed_at = match (
        current.status == TaskStatus::Done,
        next_status == TaskStatus::Done,
    ) {
        (false, true) => Some(now),
        (true, true) => current.completed_at.or(Some(now)),
        (_, false) => None,
    };
    if next_assignee != current.assignee_id
        && let Some(assignee) = next_assignee
    {
        ensure_assignable(
            &mut tx,
            assignee,
            Permission::TasksWork,
            current.client_id,
            Some(current.project_id),
        )
        .await?;
    }

    let mut changes = Changes::default();
    if next_title != current.title {
        changes.record("title", json!(current.title), json!(next_title));
    }
    if next_description != current.description {
        changes.record(
            "description",
            json!(logged_text(&current.description)),
            json!(logged_text(&next_description)),
        );
    }
    if next_status != current.status {
        changes.record("status", json!(current.status), json!(next_status));
    }
    if next_priority != current.priority {
        changes.record("priority", json!(current.priority), json!(next_priority));
    }
    if next_kind != current.kind {
        changes.record("kind", json!(current.kind), json!(next_kind));
    }
    if next_assignee != current.assignee_id {
        changes.record(
            "assignee_id",
            json!(current.assignee_id),
            json!(next_assignee),
        );
    }
    if next_estimate != current.estimate_minutes {
        changes.record(
            "estimate_minutes",
            json!(current.estimate_minutes),
            json!(next_estimate),
        );
    }
    if next_due != current.due_date {
        changes.record("due_date", json!(current.due_date), json!(next_due));
    }
    if !changes.is_empty() {
        sqlx::query(
            "UPDATE tasks SET title = $2, description = $3, status = $4, priority = $5, kind = $6, \
                              assignee_id = $7, estimate_minutes = $8, due_date = $9, completed_at = $10, \
                              updated_at = $11 \
             WHERE id = $1",
        )
        .bind(current.id)
        .bind(&next_title)
        .bind(&next_description)
        .bind(next_status)
        .bind(next_priority)
        .bind(next_kind)
        .bind(next_assignee)
        .bind(next_estimate)
        .bind(next_due)
        .bind(next_completed_at)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        activity::record(
            &mut tx,
            Entry {
                actor_id: Some(actor.user_id),
                via: actor.via,
                client_label: actor.client_label.as_deref(),
                entity_type: "task",
                entity_id: Some(current.id),
                action: "task.updated",
                data: changes.into_data(),
            },
            now,
        )
        .await?;
    }
    let task = detail(&mut tx, actor, &key)
        .await?
        .ok_or_else(|| AppError::Internal("an updated task is missing".to_owned()))?;
    tx.commit().await?;
    Ok(task)
}

/// One page of the comments of a task, older than `before` (`GET /tasks/{key}/comments`, milestone M4-0S, item 6): the newest
/// `limit` comments that are older than it, oldest first, and how many comments are older than it (all of them without `before`).
/// Staff only. The task must exist, then `limit` is checked (1 to 50), and `before` must name a comment of this task (`not_found`
/// otherwise).
pub async fn comments(
    db: &PgPool,
    actor: &Actor,
    raw_key: &str,
    before: Option<Uuid>,
    limit: Option<i64>,
) -> Result<TaskCommentList, AppError> {
    actor.require_staff()?;
    let key = TaskKey::parse(raw_key).ok_or(AppError::NotFound)?;
    let mut conn = db.acquire().await?;
    let task_id = find_id(&mut conn, actor, &key)
        .await?
        .ok_or(AppError::NotFound)?;
    let limit = validation::thread_page_size(limit)?;
    let before = match before {
        Some(comment) => Some(position_of_comment(&mut conn, task_id, comment).await?),
        None => None,
    };
    let (before_at, before_id) = before.map_or((None, None), |(at, id)| (Some(at), Some(id)));
    let total: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM task_comments c WHERE c.task_id = $1 \
         AND ($2::timestamptz IS NULL OR (c.created_at, c.id) < ($2::timestamptz, $3::uuid))",
    )
    .bind(task_id)
    .bind(before_at)
    .bind(before_id)
    .fetch_one(&mut *conn)
    .await?;
    let items = sqlx::query_as::<_, TaskCommentDto>(
        "SELECT recent.id, recent.author_id, recent.author_name, recent.body, recent.created_at \
         FROM (SELECT c.id, c.author_id, u.name AS author_name, c.body, c.created_at \
               FROM task_comments c LEFT JOIN users u ON u.id = c.author_id \
               WHERE c.task_id = $1 \
                 AND ($2::timestamptz IS NULL OR (c.created_at, c.id) < ($2::timestamptz, $3::uuid)) \
               ORDER BY c.created_at DESC, c.id DESC LIMIT $4) recent \
         ORDER BY recent.created_at, recent.id",
    )
    .bind(task_id)
    .bind(before_at)
    .bind(before_id)
    .bind(limit)
    .fetch_all(&mut *conn)
    .await?;
    Ok(TaskCommentList { items, total })
}

/// The position of comment `comment_id` of `task_id` (its creation time and its id), which a page of older comments names.
/// A comment of another task is `not_found`.
async fn position_of_comment(
    conn: &mut PgConnection,
    task_id: Uuid,
    comment_id: Uuid,
) -> Result<(DateTime<Utc>, Uuid), AppError> {
    let at: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT created_at FROM task_comments WHERE id = $1 AND task_id = $2")
            .bind(comment_id)
            .bind(task_id)
            .fetch_optional(conn)
            .await?;
    Ok((at.ok_or(AppError::NotFound)?, comment_id))
}

/// Adds a comment to a task. Whoever works tasks. The body is trimmed and must hold 1 to 20 000 characters.
pub async fn comment(
    db: &PgPool,
    actor: &Actor,
    raw_key: &str,
    input: CreateTaskComment,
    now: DateTime<Utc>,
) -> Result<TaskCommentDto, AppError> {
    actor.require(Permission::TasksWork)?;
    let key = TaskKey::parse(raw_key).ok_or(AppError::NotFound)?;
    let body = validation::comment_body(&input.body)?;

    let mut tx = db.begin().await?;
    let task_id = find_id(&mut tx, actor, &key)
        .await?
        .ok_or(AppError::NotFound)?;
    let comment_id = insert_comment(&mut tx, task_id, Some(actor.user_id), &body, now).await?;
    activity::record(
        &mut tx,
        Entry {
            actor_id: Some(actor.user_id),
            via: actor.via,
            client_label: actor.client_label.as_deref(),
            entity_type: "task",
            entity_id: Some(task_id),
            action: "task.commented",
            data: json!({ "key": key.to_string(), "comment_id": comment_id }),
        },
        now,
    )
    .await?;
    let created = sqlx::query_as::<_, TaskCommentDto>(
        "SELECT c.id, c.author_id, u.name AS author_name, c.body, c.created_at \
         FROM task_comments c LEFT JOIN users u ON u.id = c.author_id \
         WHERE c.id = $1",
    )
    .bind(comment_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| {
        AppError::Internal("a comment written in this transaction is missing".to_owned())
    })?;
    tx.commit().await?;
    Ok(created)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_keys_read_project_and_number_and_nothing_else() {
        assert_eq!(
            TaskKey::parse("WEB-12"),
            Some(TaskKey {
                project: "WEB".to_owned(),
                number: 12
            })
        );
        assert_eq!(
            TaskKey::parse(" int-7 ").map(|key| key.to_string()),
            Some("INT-7".to_owned())
        );
        for bad in [
            "WEB12",
            "WEB-0",
            "WEB-07",
            "WEB-+5",
            "WEB-",
            "-5",
            "W-5",
            "WEB-1-2",
            "WEB-x",
            "WEB-99999999999",
        ] {
            assert_eq!(TaskKey::parse(bad), None, "{bad:?} is not a task key");
        }
    }

    #[test]
    fn sorts_come_only_from_the_whitelist() {
        assert_eq!(
            TaskSort::parse("-due_date").expect("valid"),
            TaskSort {
                field: SortField::DueDate,
                descending: true
            }
        );
        assert_eq!(
            TaskSort::parse("priority").expect("valid").field,
            SortField::Priority
        );
        for bad in [
            "",
            "updated_at desc",
            "id",
            "title;drop table tasks",
            "-",
            "--title",
            "t.id",
        ] {
            let refused = TaskSort::parse(bad);
            assert!(
                matches!(refused, Err(AppError::Validation(ref fields)) if fields.contains_key("sort")),
                "{bad:?} must be refused"
            );
        }
    }

    #[test]
    fn every_sort_names_a_fixed_order_with_a_tie_break() {
        for field in [
            SortField::Key,
            SortField::Title,
            SortField::Status,
            SortField::Priority,
            SortField::DueDate,
            SortField::EstimateMinutes,
            SortField::CreatedAt,
            SortField::UpdatedAt,
        ] {
            for descending in [false, true] {
                let order = TaskSort { field, descending }.order_by();
                assert!(
                    order.ends_with("t.id ASC") || order.ends_with("t.id DESC"),
                    "{order}"
                );
            }
        }
    }

    #[test]
    fn statuses_are_read_as_the_api_spells_them() {
        for name in [
            "backlog",
            "todo",
            "in_progress",
            "in_review",
            "done",
            "canceled",
        ] {
            assert_eq!(TaskStatus::parse(name).expect("valid").as_str(), name);
        }
        assert!(matches!(
            TaskStatus::parse("Done"),
            Err(AppError::Validation(fields)) if fields.contains_key("status")
        ));
    }

    #[test]
    fn assignees_are_me_none_or_a_user_id() {
        assert_eq!(
            AssigneeFilter::parse("me").expect("valid"),
            AssigneeFilter::Me
        );
        assert_eq!(
            AssigneeFilter::parse("none").expect("valid"),
            AssigneeFilter::Unassigned
        );
        let id = Uuid::from_u128(7);
        assert_eq!(
            AssigneeFilter::parse(&id.to_string()).expect("valid"),
            AssigneeFilter::User(id)
        );
        assert!(AssigneeFilter::parse("everyone").is_err());
    }
}
