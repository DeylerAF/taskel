//! The arguments of the tools. Each struct is what a client sends and what its schema shows: unknown fields are refused,
//! and the enumerations are the values the API accepts. Keys, dates, instants and ids stay strings here; `tools` parses
//! them and names the field when one is wrong.

use schemars::JsonSchema;
use serde::Deserialize;

use crate::domain::{
    tasks::{TaskKind, TaskPriority, TaskStatus},
    tickets::{TicketKind, TicketPriority, TicketStatus},
};

/// A task status.
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StatusArg {
    Backlog,
    Todo,
    InProgress,
    InReview,
    Done,
    Canceled,
}

impl From<StatusArg> for TaskStatus {
    fn from(value: StatusArg) -> Self {
        match value {
            StatusArg::Backlog => Self::Backlog,
            StatusArg::Todo => Self::Todo,
            StatusArg::InProgress => Self::InProgress,
            StatusArg::InReview => Self::InReview,
            StatusArg::Done => Self::Done,
            StatusArg::Canceled => Self::Canceled,
        }
    }
}

/// How urgent a task is.
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PriorityArg {
    Low,
    Medium,
    High,
    Urgent,
}

impl From<PriorityArg> for TaskPriority {
    fn from(value: PriorityArg) -> Self {
        match value {
            PriorityArg::Low => Self::Low,
            PriorityArg::Medium => Self::Medium,
            PriorityArg::High => Self::High,
            PriorityArg::Urgent => Self::Urgent,
        }
    }
}

/// What kind of work a task is.
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum KindArg {
    Task,
    Bug,
    Improvement,
}

impl From<KindArg> for TaskKind {
    fn from(value: KindArg) -> Self {
        match value {
            KindArg::Task => Self::Task,
            KindArg::Bug => Self::Bug,
            KindArg::Improvement => Self::Improvement,
        }
    }
}

/// A ticket's status.
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TicketStatusArg {
    New,
    Triaged,
    InProgress,
    WaitingClient,
    Resolved,
    Closed,
    Rejected,
}

impl From<TicketStatusArg> for TicketStatus {
    fn from(value: TicketStatusArg) -> Self {
        match value {
            TicketStatusArg::New => Self::New,
            TicketStatusArg::Triaged => Self::Triaged,
            TicketStatusArg::InProgress => Self::InProgress,
            TicketStatusArg::WaitingClient => Self::WaitingClient,
            TicketStatusArg::Resolved => Self::Resolved,
            TicketStatusArg::Closed => Self::Closed,
            TicketStatusArg::Rejected => Self::Rejected,
        }
    }
}

/// What a ticket is about.
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TicketKindArg {
    Bug,
    Improvement,
    Question,
}

impl From<TicketKindArg> for TicketKind {
    fn from(value: TicketKindArg) -> Self {
        match value {
            TicketKindArg::Bug => Self::Bug,
            TicketKindArg::Improvement => Self::Improvement,
            TicketKindArg::Question => Self::Question,
        }
    }
}

/// How urgent a ticket is.
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TicketPriorityArg {
    Low,
    Medium,
    High,
    Urgent,
}

impl From<TicketPriorityArg> for TicketPriority {
    fn from(value: TicketPriorityArg) -> Self {
        match value {
            TicketPriorityArg::Low => Self::Low,
            TicketPriorityArg::Medium => Self::Medium,
            TicketPriorityArg::High => Self::High,
            TicketPriorityArg::Urgent => Self::Urgent,
        }
    }
}

/// Arguments of `list_clients`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListClientsArgs {
    /// Text to find in the name or the slug of the client, without regard to case.
    pub q: Option<String>,
    /// true for the active clients only, false for the inactive ones. Leave it out for both.
    pub active: Option<bool>,
    /// How many clients to return: 1 to 50. Default 20.
    pub limit: Option<i64>,
    /// How many clients to skip before the first one returned. Default 0.
    pub offset: Option<i64>,
}

/// Arguments of `list_team_members`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListTeamMembersArgs {
    /// Text to find in the name or the e-mail address, without regard to case.
    pub q: Option<String>,
    /// How many members to return: 1 to 50. Default 20.
    pub limit: Option<i64>,
    /// How many members to skip before the first one returned. Default 0.
    pub offset: Option<i64>,
}

/// Arguments of `list_projects`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListProjectsArgs {
    /// Text to find in the name or the key of the project, without regard to case.
    pub q: Option<String>,
    /// Only the projects of this client, by the client's id (from list_clients). Leave it out for every project.
    pub client_id: Option<String>,
    /// true for the archived projects only, false for the others. Leave it out for both.
    pub archived: Option<bool>,
    /// How many projects to return: 1 to 50. Default 20.
    pub limit: Option<i64>,
    /// How many projects to skip before the first one returned. Default 0.
    pub offset: Option<i64>,
}

/// Arguments of `search_tasks`. The filters combine.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchTasksArgs {
    /// The project key, such as WEB. Only the tasks of that project.
    pub project: Option<String>,
    /// Keep only the tasks in these statuses. Leave it out for every status.
    pub status: Option<Vec<StatusArg>>,
    /// "me" for the caller's own tasks, "none" for the tasks nobody holds, or the id of a team member (from
    /// list_team_members).
    pub assignee: Option<String>,
    /// Keep only the tasks with this priority.
    pub priority: Option<PriorityArg>,
    /// Keep only the tasks of this kind.
    pub kind: Option<KindArg>,
    /// Text to find in the title or the key of the task, without regard to case.
    pub q: Option<String>,
    /// Only the tasks due strictly before this date (YYYY-MM-DD). A task without a due date is left out.
    pub due_before: Option<String>,
    /// Only the tasks updated at or after this instant, in RFC 3339 (such as 2026-11-01T00:00:00Z).
    pub updated_since: Option<String>,
    /// The order: key, title, status, priority, due_date, estimate_minutes, created_at or updated_at. A leading - sorts
    /// descending. Default -updated_at.
    pub sort: Option<String>,
    /// How many tasks to return: 1 to 50. Default 20.
    pub limit: Option<i64>,
    /// How many tasks to skip before the first one returned. Default 0.
    pub offset: Option<i64>,
}

/// Arguments of `get_project`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetProjectArgs {
    /// The project key, such as WEB. Lowercase is accepted.
    pub key: String,
}

/// Arguments of `get_task`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetTaskArgs {
    /// The task key, such as WEB-12. Lowercase is accepted.
    pub key: String,
}

/// Arguments of `create_task`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateTaskArgs {
    /// The key of the project the task goes into, such as WEB.
    pub project: String,
    /// The title: 1 to 200 characters.
    pub title: String,
    /// The description, in Markdown: up to 50 000 characters.
    pub description: Option<String>,
    /// The status. Default todo.
    pub status: Option<StatusArg>,
    /// The priority. Default medium.
    pub priority: Option<PriorityArg>,
    /// The kind. Default task.
    pub kind: Option<KindArg>,
    /// "me" for the caller, or the id of a team member. Leave it out for nobody.
    pub assignee: Option<String>,
    /// The estimate in whole minutes: 0 to 600000.
    pub estimate_minutes: Option<i32>,
    /// The due date (YYYY-MM-DD).
    pub due_date: Option<String>,
}

/// Arguments of `update_task`. Only the fields that are sent change.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateTaskArgs {
    /// The task key, such as WEB-12.
    pub key: String,
    /// A new title: 1 to 200 characters.
    pub title: Option<String>,
    /// A new description, in Markdown. An empty text clears it.
    pub description: Option<String>,
    /// A new status.
    pub status: Option<StatusArg>,
    /// A new priority.
    pub priority: Option<PriorityArg>,
    /// A new kind.
    pub kind: Option<KindArg>,
    /// "me" for the caller, "none" to leave the task unassigned, or the id of a team member.
    pub assignee: Option<String>,
    /// A new estimate in whole minutes: 0 to 600000. Do not send it with clear_estimate.
    pub estimate_minutes: Option<i32>,
    /// true clears the estimate. Do not send it with estimate_minutes.
    pub clear_estimate: Option<bool>,
    /// A new due date (YYYY-MM-DD). Do not send it with clear_due_date.
    pub due_date: Option<String>,
    /// true clears the due date. Do not send it with due_date.
    pub clear_due_date: Option<bool>,
}

/// Arguments of `add_task_comment`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddTaskCommentArgs {
    /// The task key, such as WEB-12.
    pub key: String,
    /// The comment: 1 to 20 000 characters after trimming.
    pub body: String,
}

/// Arguments of `start_timer`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StartTimerArgs {
    /// The task key the timer runs on, such as WEB-12.
    pub task: String,
    /// A note for the time entry: up to 2 000 characters.
    pub note: Option<String>,
    /// true stops the caller's running timer first. Without it a running timer makes this call a conflict.
    pub stop_running: Option<bool>,
}

/// Arguments of `stop_timer`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StopTimerArgs {
    /// A note that replaces the note of the entry. Leave it out to keep the note.
    pub note: Option<String>,
}

/// Arguments of `log_time`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LogTimeArgs {
    /// The task key, such as WEB-12.
    pub task: String,
    /// The work date in the caller's time zone (YYYY-MM-DD).
    pub date: String,
    /// The length in whole minutes: 1 to 1440.
    pub minutes: i64,
    /// The local start time, HH:MM on a 24-hour clock. Default 09:00.
    pub start_time: Option<String>,
    /// A note for the entry: up to 2 000 characters.
    pub note: Option<String>,
    /// Whether the time is billable. Default true.
    pub billable: Option<bool>,
}

/// Arguments of `list_time_entries`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListTimeEntriesArgs {
    /// "me" for the caller's entries (the default), "all" for everyone's, or the id of a team member.
    pub user_id: Option<String>,
    /// The project key, such as WEB. Only the entries of that project.
    pub project: Option<String>,
    /// The task key, such as WEB-12. Only the entries of that task.
    pub task: Option<String>,
    /// The first work date to include (YYYY-MM-DD).
    pub from: Option<String>,
    /// The last work date to include (YYYY-MM-DD).
    pub to: Option<String>,
    /// How many entries to return: 1 to 50. Default 20.
    pub limit: Option<i64>,
    /// How many entries to skip before the first one returned. Default 0.
    pub offset: Option<i64>,
}

/// Arguments of `update_time_entry`. Only the fields that are sent change. A running timer takes only task, note and
/// billable.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateTimeEntryArgs {
    /// The id of the entry, from list_time_entries or a time tool.
    pub id: String,
    /// Move the entry to this task (key).
    pub task: Option<String>,
    /// A new work date (YYYY-MM-DD).
    pub date: Option<String>,
    /// A new length in whole minutes: 1 to 1440.
    pub minutes: Option<i64>,
    /// A new local start time, HH:MM.
    pub start_time: Option<String>,
    /// A new note.
    pub note: Option<String>,
    /// Whether the time is billable.
    pub billable: Option<bool>,
    /// Send true to change an entry of another team member. Without it the call is refused and names the owner.
    pub confirm_other_user: Option<bool>,
}

/// Arguments of `delete_time_entry`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteTimeEntryArgs {
    /// The id of the entry to delete. The entry leaves every list and total, and stays in the activity log.
    pub id: String,
    /// Send true to delete an entry of another team member. Without it the call is refused and names the owner.
    pub confirm_other_user: Option<bool>,
}

/// Arguments of `search_tickets`. The filters combine. A client without AI consent is left out, and `excluded_clients` says
/// how many clients were left out.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchTicketsArgs {
    /// Keep only the tickets in these statuses. Leave it out for every status.
    pub status: Option<Vec<TicketStatusArg>>,
    /// Keep only the tickets of this kind.
    pub kind: Option<TicketKindArg>,
    /// Keep only the tickets with this priority.
    pub priority: Option<TicketPriorityArg>,
    /// The project key, such as ACM. Only the tickets of that project.
    pub project: Option<String>,
    /// Text to find in the title or the key of the ticket (such as TK-1001), without regard to case.
    pub q: Option<String>,
    /// true for the tickets with news for the caller, false for the others. Leave it out for both.
    pub unread: Option<bool>,
    /// Only the tickets of this client, by the client's id (from list_clients).
    pub client_id: Option<String>,
    /// "me" for the tickets assigned to the caller, "none" for the unassigned ones, or the id of a team member.
    pub assignee: Option<String>,
    /// The order: key, title, status, priority, created_at or updated_at. A leading - sorts descending. Default -updated_at.
    pub sort: Option<String>,
    /// How many tickets to return: 1 to 50. Default 20.
    pub limit: Option<i64>,
    /// How many tickets to skip before the first one returned. Default 0.
    pub offset: Option<i64>,
}

/// Arguments of `get_ticket`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetTicketArgs {
    /// The ticket key, such as TK-1001. Lowercase is accepted.
    pub key: String,
}

/// Arguments of `update_ticket`. Only the fields that are sent change. The tool has no field for a title, a description or any
/// other text that a client wrote, and a call that names one is refused.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateTicketArgs {
    /// The ticket key, such as TK-1001.
    pub key: String,
    /// A new status.
    pub status: Option<TicketStatusArg>,
    /// A new priority.
    pub priority: Option<TicketPriorityArg>,
    /// A new kind.
    pub kind: Option<TicketKindArg>,
    /// The key of a project of the ticket's client, such as ACM. Do not send it with clear_project.
    pub project: Option<String>,
    /// true clears the project. Do not send it with project.
    pub clear_project: Option<bool>,
    /// "me" for the caller, "lead" for the person in charge of the ticket's project, "none" to leave the ticket unassigned,
    /// or the id of a team member.
    pub assignee: Option<String>,
}

/// Arguments of `add_ticket_note`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddTicketNoteArgs {
    /// The ticket key, such as TK-1001.
    pub key: String,
    /// The note: 1 to 20 000 characters after trimming. Clients never see it.
    pub body: String,
}

/// Arguments of `reply_to_ticket`. The tool has no field that sends the reply: the domain publishes it when the caller is the agent
/// that holds the ticket, and makes it a draft otherwise (docs/agents.md).
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReplyToTicketArgs {
    /// The ticket key, such as TK-1001.
    pub key: String,
    /// The text of the reply: 1 to 20 000 characters after trimming.
    pub body: String,
    /// The finished version the client is asked to try, such as a commit or v1.4.2. Leave it out of any other reply.
    pub version: Option<String>,
    /// The http or https address where the client can try that version. It needs version.
    pub test_url: Option<String>,
}

/// Arguments of `create_task_from_ticket`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateTaskFromTicketArgs {
    /// The ticket key, such as TK-1001.
    pub key: String,
    /// The key of the project the task goes into, such as WEB.
    pub project: String,
    /// The title of the task, written for the task: 1 to 200 characters. It is not copied from the ticket, because the ticket's
    /// text is written by a client.
    pub title: String,
    /// The description, in Markdown: up to 50 000 characters.
    pub description: Option<String>,
}

/// A grouping of the time report (`group_by`, `split_by`). `day` and `week` list every date of the range; the others name a
/// person, a project, a client or a task. The words are the ones of the REST API.
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReportGroupArg {
    Day,
    Week,
    Project,
    Client,
    User,
    Task,
}

impl ReportGroupArg {
    /// The word of the grouping, as the report domain reads it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
            Self::Project => "project",
            Self::Client => "client",
            Self::User => "user",
            Self::Task => "task",
        }
    }

    /// Whether the grouping is a date: its values are dates, which are never text.
    pub fn is_date(self) -> bool {
        matches!(self, Self::Day | Self::Week)
    }
}

/// Arguments of `get_dashboard_summary`. Leave both ends out for the current week.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DashboardSummaryArgs {
    /// The first day of the range (YYYY-MM-DD), included. Leave both ends out for the current week, Monday to Sunday.
    pub from: Option<String>,
    /// The last day of the range (YYYY-MM-DD), included. A range holds at most 366 days.
    pub to: Option<String>,
}

/// Arguments of `get_time_report`. The rows come one page at a time.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TimeReportArgs {
    /// The first day of the range (YYYY-MM-DD), included. Leave both ends out for the current week, Monday to Sunday.
    pub from: Option<String>,
    /// The last day of the range (YYYY-MM-DD), included. A range holds at most 366 days.
    pub to: Option<String>,
    /// How the hours are grouped. day and week list every day or week of the range, empty ones too; the others list the
    /// largest rows first. Default day.
    pub group_by: Option<ReportGroupArg>,
    /// A second grouping inside each row, such as client inside project. Leave it out for no split.
    pub split_by: Option<ReportGroupArg>,
    /// The project key, such as WEB. Only the hours of that project.
    pub project: Option<String>,
    /// The id of a client (from list_clients). Only the hours of that client's projects.
    pub client_id: Option<String>,
    /// "me" for the caller's hours, or the id of a team member. Leave it out for everyone's hours.
    pub user_id: Option<String>,
    /// true for the billable hours only, false for the others. Leave it out for both.
    pub billable: Option<bool>,
    /// How many rows to return: 1 to 50. Default 20.
    pub limit: Option<i64>,
    /// How many rows to skip before the first one returned. Default 0.
    pub offset: Option<i64>,
}

/// Arguments of `get_ticket_report`. A client without AI consent is left out.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TicketReportArgs {
    /// The first day of the range (YYYY-MM-DD), included. Leave both ends out for the current week, Monday to Sunday.
    pub from: Option<String>,
    /// The last day of the range (YYYY-MM-DD), included. A range holds at most 366 days.
    pub to: Option<String>,
    /// The id of a client (from list_clients). Only the tickets of that client.
    pub client_id: Option<String>,
}

/// Arguments of the prompt `daily_standup`. Prompt arguments are text: the server checks each one before it writes it into the
/// prompt, and refuses a value it cannot check.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StandupArgs {
    /// The day the stand-up is about, as YYYY-MM-DD; the day before it is yesterday. Leave it out for the owner's today.
    pub date: Option<String>,
    /// The language of the answer: es or en. Leave it out for the owner's language.
    pub language: Option<String>,
}

/// Arguments of the prompt `weekly_timesheet`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TimesheetArgs {
    /// Any day of the week to review, as YYYY-MM-DD. Leave it out for the owner's current week.
    pub week: Option<String>,
    /// The language of the answer: es or en. Leave it out for the owner's language.
    pub language: Option<String>,
}

/// Arguments of the prompt `triage_new_tickets`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TriageArgs {
    /// The language of the answer: es or en. Leave it out for the owner's language.
    pub language: Option<String>,
}
