//! Tickets (milestone M3: data model, rules and API). A client user reports bugs and asks for improvements; staff triage them.
//! A caller sees the tickets of its own client (a client user) or every ticket (staff). A ticket of another client answers
//! `not_found` on every endpoint. Staff get `TicketDto` and `TicketDetailDto`. A client user gets the separate client types
//! (`ClientTicketDto`, `ClientTicketDetailDto`), built from queries of their own, so staff-only columns are never read for a
//! client. Messages live in `ticket_messages`, attachments in `attachments`. Every service takes `&Actor` and checks in this
//! order: the ticket is visible (`not_found`), the role (`forbidden`), the values (`validation`), the state (`conflict`).
//! Each change writes its activity row in the same transaction. The HTTP handlers in `http::tickets` are thin adapters.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{AssertSqlSafe, PgConnection, PgPool};
use ts_rs::TS;
use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;

use crate::{
    actor::{Actor, Credential},
    domain::{
        access::{self, Permission},
        activity::{self, Changes, Entry, logged_text},
        agents::{self, AgentAutonomy},
        assistant_session,
        attachments::{self, AttachmentDto, ClientAttachmentDto},
        clients,
        common::{Clearable, Page, UserKind, Via, search_pattern},
        projects,
        tasks::{self, AssigneeFilter, TaskDto, TaskKind, TaskPriority, TaskStatus},
        ticket_messages::{
            self, ClientMessageDto, ClientMessageList, MessageListAnswer, TicketMessageDto,
            TicketMessageList,
        },
        ticket_solutions::{self, SolutionDto},
        validation,
    },
    error::AppError,
};

/// What a ticket is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum TicketKind {
    Bug,
    Improvement,
    Question,
}

/// Where a ticket stands. Staff set any status; a client user may only close a ticket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum TicketStatus {
    New,
    Triaged,
    InProgress,
    WaitingClient,
    Resolved,
    Closed,
    Rejected,
}

impl TicketStatus {
    /// Reads a status as the API spells it, for a query filter. Any other text is a validation error on `status`.
    pub fn parse(raw: &str) -> Result<Self, AppError> {
        match raw.trim() {
            "new" => Ok(Self::New),
            "triaged" => Ok(Self::Triaged),
            "in_progress" => Ok(Self::InProgress),
            "waiting_client" => Ok(Self::WaitingClient),
            "resolved" => Ok(Self::Resolved),
            "closed" => Ok(Self::Closed),
            "rejected" => Ok(Self::Rejected),
            _ => Err(AppError::field(
                "status",
                "Use new, triaged, in_progress, waiting_client, resolved, closed or rejected.",
            )),
        }
    }

    /// The spelling the API and the database use.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Triaged => "triaged",
            Self::InProgress => "in_progress",
            Self::WaitingClient => "waiting_client",
            Self::Resolved => "resolved",
            Self::Closed => "closed",
            Self::Rejected => "rejected",
        }
    }

    /// The statuses of a ticket that is still being worked on. A move to one of them from `resolved`, `closed` or
    /// `rejected` reopens the ticket.
    pub fn is_open(self) -> bool {
        matches!(
            self,
            Self::New | Self::Triaged | Self::InProgress | Self::WaitingClient
        )
    }

    /// The two statuses that end a ticket. They take no new client messages.
    pub fn is_closed(self) -> bool {
        matches!(self, Self::Closed | Self::Rejected)
    }
}

/// How urgent a ticket is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum TicketPriority {
    Low,
    Medium,
    High,
    Urgent,
}

/// How a ticket was made: from the client form, by the ticket assistant, or by staff for a client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum TicketSource {
    Form,
    Assistant,
    Staff,
}

/// The key of a ticket as its number: `TK-1001` is 1001. Lowercase `tk-1001` is accepted, and a number must be written
/// without sign or leading zeros, and be at least 1. `None` for any other text.
pub fn number_of_key(raw: &str) -> Option<i32> {
    let (prefix, digits) = raw.trim().split_once('-')?;
    if !prefix.eq_ignore_ascii_case("TK") {
        return None;
    }
    let number: i32 = digits.parse().ok()?;
    (number >= 1 && number.to_string() == digits).then_some(number)
}

/// The key of a ticket from its number, `TK-1001`.
pub fn key_of(number: i32) -> String {
    format!("TK-{number}")
}

/// The refusal of an AI-facing call on a client without AI consent (milestone M3-C). The model reads it, so it says what to do.
pub const AI_CONSENT_REFUSED: &str = "AI consent is off for this client, so its tickets are not available to AI tools such as \
     Claude. An administrator can turn it on for the client.";

/// True for the calls an AI model makes: every call made with a personal token, through MCP (`Via::Mcp`) or through REST
/// (`Via::Api`). A session, which the web and desktop apps use, is not AI-facing. The AI consent of the client
/// (`clients.ai_enabled`) decides whether such a call may see or change a ticket. Consent follows the credential and not the
/// transport: a token that reads over REST gives a model the same data as one that reads over MCP (milestone M3-C, security
/// review).
pub(crate) fn ai_facing(actor: &Actor) -> bool {
    actor.via == Via::Mcp || matches!(actor.credential, Credential::PersonalToken(_))
}

/// Refuses an AI-facing call on a ticket whose client has not given AI consent. Every other caller passes.
pub(crate) fn ensure_ai_consent(actor: &Actor, ai_enabled: bool) -> Result<(), AppError> {
    if ai_facing(actor) && !ai_enabled {
        Err(AppError::Conflict(AI_CONSENT_REFUSED.to_owned()))
    } else {
        Ok(())
    }
}

/// The two timestamps that a status change moves (milestone M3, rules: Status).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StatusStamps {
    pub resolved_at: Option<DateTime<Utc>>,
    pub closed_at: Option<DateTime<Utc>>,
}

/// The stamps after a ticket moves from `from` to `to` at `now`. Entering `resolved` sets `resolved_at` again. A move to an
/// open status clears it. Entering `closed` or `rejected` sets `closed_at`, unless the ticket was already closed or rejected.
/// Any move to a status that is not closed clears `closed_at`. A move between `resolved` and a closed status keeps the
/// `resolved_at` it has. A status that does not change changes nothing.
pub fn stamps_after(
    from: TicketStatus,
    to: TicketStatus,
    current: StatusStamps,
    now: DateTime<Utc>,
) -> StatusStamps {
    if from == to {
        return current;
    }
    let resolved_at = match to {
        TicketStatus::Resolved => Some(now),
        TicketStatus::Closed | TicketStatus::Rejected => current.resolved_at,
        _ => None,
    };
    let closed_at = if to.is_closed() {
        if from.is_closed() {
            current.closed_at
        } else {
            Some(now)
        }
    } else {
        None
    };
    StatusStamps {
        resolved_at,
        closed_at,
    }
}

/// The visible columns of a ticket for staff: the list row of `GET /tickets` and the header of the detail.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, sqlx::FromRow)]
#[ts(export)]
pub struct TicketDto {
    pub id: Uuid,
    pub key: String,
    pub kind: TicketKind,
    pub title: String,
    pub status: TicketStatus,
    pub priority: TicketPriority,
    pub source: TicketSource,
    pub client_id: Uuid,
    pub client_name: String,
    pub project_key: Option<String>,
    pub project_name: Option<String>,
    pub reporter_id: Option<Uuid>,
    pub reporter_name: Option<String>,
    pub assignee_id: Option<Uuid>,
    pub assignee_name: Option<String>,
    /// True when something the caller may see was added by someone else since the caller last opened the ticket.
    pub unread: bool,
    pub first_response_at: Option<DateTime<Utc>>,
    pub resolved_at: Option<DateTime<Utc>>,
    pub closed_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A ticket in a list as a client user sees it. The description is cut to 500 characters in a list, and
/// `description_truncated` says so; the detail answers the whole text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, sqlx::FromRow)]
#[ts(export)]
pub struct ClientTicketDto {
    pub key: String,
    pub kind: TicketKind,
    pub title: String,
    pub description: String,
    pub description_truncated: bool,
    pub status: TicketStatus,
    pub priority: TicketPriority,
    pub project_key: Option<String>,
    pub project_name: Option<String>,
    pub reporter_name: Option<String>,
    pub unread: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// How many messages a ticket detail carries: the newest sent ones. `messages_total` says how many the ticket has in all
/// (the bounded answers of SPEC section 3). Drafts are listed apart, so a draft is never cut away by newer messages.
pub const DETAIL_MESSAGES: i64 = 50;

/// A ticket with its whole text, its thread and its attachments, as staff see it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TicketDetailDto {
    #[serde(flatten)]
    #[ts(flatten)]
    pub ticket: TicketDto,
    pub description: String,
    pub steps_to_reproduce: String,
    pub expected_behavior: String,
    pub actual_behavior: String,
    pub environment: String,
    /// The newest sent messages of every visibility, oldest first: at most 50 of them.
    pub messages: Vec<TicketMessageDto>,
    /// How many sent messages the ticket has in all, internal notes included.
    pub messages_total: i64,
    /// True when `messages` leaves some sent messages out.
    pub messages_truncated: bool,
    /// Every draft of the ticket, oldest first. Drafts are staff only until a staff member sends them.
    pub drafts: Vec<TicketMessageDto>,
    /// The version that waits for the client's answer or got it (docs/solutions.md), until the ticket ends or a newer one is sent.
    pub solution: Option<SolutionDto>,
    pub attachments: Vec<AttachmentDto>,
    pub linked_tasks: Vec<LinkedTaskDto>,
    /// The minutes logged on the linked tasks, in all.
    pub logged_minutes: i64,
}

/// A task linked to a ticket, as the staff ticket view shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::FromRow)]
#[ts(export)]
pub struct LinkedTaskDto {
    pub id: Uuid,
    pub key: String,
    pub title: String,
    pub status: TaskStatus,
    pub logged_minutes: i64,
}

/// A ticket with its whole text, its thread and its attachments, as a client user sees it. It has no staff fields: no
/// assignee, no response times, no internal notes, no drafts, no linked tasks and no logged time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ClientTicketDetailDto {
    pub key: String,
    pub kind: TicketKind,
    pub title: String,
    pub description: String,
    pub steps_to_reproduce: String,
    pub expected_behavior: String,
    pub actual_behavior: String,
    pub environment: String,
    pub status: TicketStatus,
    pub priority: TicketPriority,
    pub project_key: Option<String>,
    pub project_name: Option<String>,
    pub reporter_name: Option<String>,
    pub unread: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// The newest public sent messages, oldest first: at most 50 of them.
    pub messages: Vec<ClientMessageDto>,
    /// How many public sent messages the ticket has in all.
    pub messages_total: i64,
    /// True when `messages` leaves some public messages out.
    pub messages_truncated: bool,
    /// The version that waits for an answer or got it (docs/solutions.md), until the ticket ends or a newer one is sent.
    pub solution: Option<SolutionDto>,
    /// True when the caller may answer `solution` now.
    pub can_answer_solution: bool,
    pub attachments: Vec<ClientAttachmentDto>,
}

/// What `GET /tickets/{key}`, `POST /tickets` and `PATCH /tickets/{key}` answer: the detail the caller may see.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(untagged)]
#[ts(export)]
pub enum TicketAnswer {
    Staff(Box<TicketDetailDto>),
    Client(Box<ClientTicketDetailDto>),
}

impl TicketAnswer {
    /// The staff detail. A client's answer is `forbidden`: the MCP ticket tools are staff tools, so the refusal for a client
    /// belongs to the domain, and an adapter only asks for the staff shape (milestone M3-C, rule 1 of SPEC section 1).
    pub fn into_staff(self) -> Result<TicketDetailDto, AppError> {
        match self {
            Self::Staff(detail) => Ok(*detail),
            Self::Client(_) => Err(AppError::Forbidden),
        }
    }
}

/// A page of [`TicketDto`]. Exported to `app/src/types/api` by `scripts/gen-types.sh`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TicketList {
    pub items: Vec<TicketDto>,
    pub total: i64,
}

/// A page of [`ClientTicketDto`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ClientTicketList {
    pub items: Vec<ClientTicketDto>,
    pub total: i64,
}

/// What `GET /tickets` answers: a page of the rows the caller may see.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(untagged)]
#[ts(export)]
pub enum TicketListAnswer {
    Staff(TicketList),
    Client(ClientTicketList),
}

impl TicketListAnswer {
    /// The staff page of rows. A client's answer is `forbidden`, as for [`TicketAnswer::into_staff`].
    pub fn into_staff(self) -> Result<TicketList, AppError> {
        match self {
            Self::Staff(list) => Ok(list),
            Self::Client(_) => Err(AppError::Forbidden),
        }
    }
}

/// Body of `POST /tickets/{key}/tasks` (milestone M3-B): a task in `project`, linked to the ticket. The title is required (it is
/// the staff's own text, never the ticket's; milestone M3 security review), and the description defaults to an empty text.
/// Unknown fields are refused.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct CreateTicketTask {
    /// The key of the project, such as WEB.
    pub project: String,
    /// The task's own title. Required: a blank or missing one is `validation` on `title`.
    #[ts(optional = nullable)]
    pub title: Option<String>,
    #[ts(optional = nullable)]
    pub description: Option<String>,
}

/// A ticket that is similar to the one a client is writing (`GET /tickets/similar`). Every field is one a client may see.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, sqlx::FromRow)]
#[ts(export)]
pub struct SimilarTicketDto {
    pub key: String,
    pub kind: TicketKind,
    pub title: String,
    pub status: TicketStatus,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Most similar tickets one search answers.
pub const SIMILAR_LIMIT: i64 = 5;

/// What `GET /tickets/similar` answers: up to five similar tickets, most similar first, and how many similar tickets the client
/// has in all.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SimilarTicketList {
    pub items: Vec<SimilarTicketDto>,
    pub total: i64,
}

/// Body of `POST /tickets`. Every client user gives `kind`, `title` and `description`, and may give the rest. Staff also give
/// `client_id` (required) and may give `reporter_id`, a user of that client. Unknown fields are refused.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct CreateTicket {
    #[ts(optional = nullable)]
    pub client_id: Option<Uuid>,
    #[ts(optional = nullable)]
    pub reporter_id: Option<Uuid>,
    pub kind: TicketKind,
    pub title: String,
    pub description: String,
    /// The key of a project of the ticket's client, such as ACM.
    #[ts(optional = nullable)]
    pub project: Option<String>,
    #[ts(optional = nullable)]
    pub steps_to_reproduce: Option<String>,
    #[ts(optional = nullable)]
    pub expected_behavior: Option<String>,
    #[ts(optional = nullable)]
    pub actual_behavior: Option<String>,
    #[ts(optional = nullable)]
    pub environment: Option<String>,
    #[ts(optional = nullable)]
    pub priority: Option<TicketPriority>,
    /// The assistant session that the ticket is made from (milestone M6-A). The ticket gets `source = assistant` and the session
    /// becomes `submitted`. Only the session's own user may name it; another user's session is `not_found`.
    #[ts(optional = nullable)]
    pub assistant_session_id: Option<Uuid>,
}

/// Body of `PATCH /tickets/{key}`. Staff may change any of these fields. A client user may send `status` set to `closed`
/// and nothing else; any other field or status is `forbidden`. A field that can be cleared takes `null`: the project and
/// the assignee. Unknown fields are refused.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct UpdateTicket {
    #[ts(optional = nullable)]
    pub status: Option<TicketStatus>,
    #[ts(optional = nullable)]
    pub priority: Option<TicketPriority>,
    #[ts(optional = nullable)]
    pub kind: Option<TicketKind>,
    #[ts(optional = nullable)]
    pub title: Option<String>,
    #[ts(optional = nullable)]
    pub description: Option<String>,
    #[ts(optional = nullable)]
    pub steps_to_reproduce: Option<String>,
    #[ts(optional = nullable)]
    pub expected_behavior: Option<String>,
    #[ts(optional = nullable)]
    pub actual_behavior: Option<String>,
    #[ts(optional = nullable)]
    pub environment: Option<String>,
    #[serde(default)]
    #[ts(optional, type = "string | null")]
    pub project: Clearable<String>,
    #[serde(default)]
    #[ts(optional, type = "string | null")]
    pub assignee_id: Clearable<Uuid>,
}

impl UpdateTicket {
    /// True when the body names a field other than `status`, the only field a client user may send.
    fn names_a_field_besides_status(&self) -> bool {
        self.priority.is_some()
            || self.kind.is_some()
            || self.title.is_some()
            || self.description.is_some()
            || self.steps_to_reproduce.is_some()
            || self.expected_behavior.is_some()
            || self.actual_behavior.is_some()
            || self.environment.is_some()
            || !matches!(self.project, Clearable::Keep)
            || !matches!(self.assignee_id, Clearable::Keep)
    }
}

/// The sort of a ticket list: a field and a direction, as `TaskSort`. Without a sort the newest update comes first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TicketSortField {
    Key,
    Title,
    Status,
    Priority,
    CreatedAt,
    UpdatedAt,
}

/// The sort of a ticket list: one field, ascending or descending.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TicketSort {
    pub field: TicketSortField,
    pub descending: bool,
}

impl Default for TicketSort {
    fn default() -> Self {
        Self {
            field: TicketSortField::UpdatedAt,
            descending: true,
        }
    }
}

const SORT_MESSAGE: &str = "Sort by key, title, status, priority, created_at or updated_at; add a leading - for descending.";

impl TicketSort {
    /// Reads `sort` as the API spells it. Any other name is a validation error on `sort`.
    pub fn parse(raw: &str) -> Result<Self, AppError> {
        let raw = raw.trim();
        let (descending, name) = match raw.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, raw),
        };
        let field = match name {
            "key" => TicketSortField::Key,
            "title" => TicketSortField::Title,
            "status" => TicketSortField::Status,
            "priority" => TicketSortField::Priority,
            "created_at" => TicketSortField::CreatedAt,
            "updated_at" => TicketSortField::UpdatedAt,
            _ => return Err(AppError::field("sort", SORT_MESSAGE)),
        };
        Ok(Self { field, descending })
    }

    /// The `ORDER BY` terms of this sort. Every term is a constant of this module, so no client text reaches the SQL.
    /// Ties are broken by the ticket id.
    fn order_by(self) -> &'static str {
        match (self.field, self.descending) {
            (TicketSortField::Key, false) => "t.number ASC, t.id ASC",
            (TicketSortField::Key, true) => "t.number DESC, t.id DESC",
            (TicketSortField::Title, false) => "lower(t.title) ASC, t.id ASC",
            (TicketSortField::Title, true) => "lower(t.title) DESC, t.id DESC",
            (TicketSortField::Status, false) => {
                "CASE t.status WHEN 'new' THEN 0 WHEN 'triaged' THEN 1 WHEN 'in_progress' THEN 2 \
                 WHEN 'waiting_client' THEN 3 WHEN 'resolved' THEN 4 WHEN 'closed' THEN 5 ELSE 6 END ASC, t.id ASC"
            }
            (TicketSortField::Status, true) => {
                "CASE t.status WHEN 'new' THEN 0 WHEN 'triaged' THEN 1 WHEN 'in_progress' THEN 2 \
                 WHEN 'waiting_client' THEN 3 WHEN 'resolved' THEN 4 WHEN 'closed' THEN 5 ELSE 6 END DESC, t.id DESC"
            }
            (TicketSortField::Priority, false) => {
                "CASE t.priority WHEN 'low' THEN 0 WHEN 'medium' THEN 1 WHEN 'high' THEN 2 ELSE 3 END ASC, t.id ASC"
            }
            (TicketSortField::Priority, true) => {
                "CASE t.priority WHEN 'low' THEN 0 WHEN 'medium' THEN 1 WHEN 'high' THEN 2 ELSE 3 END DESC, t.id DESC"
            }
            (TicketSortField::CreatedAt, false) => "t.created_at ASC, t.id ASC",
            (TicketSortField::CreatedAt, true) => "t.created_at DESC, t.id DESC",
            (TicketSortField::UpdatedAt, false) => "t.updated_at ASC, t.id ASC",
            (TicketSortField::UpdatedAt, true) => "t.updated_at DESC, t.id DESC",
        }
    }
}

/// Filters of `GET /tickets`. They combine with AND. `client_id` and `assignee` are staff filters.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TicketFilter {
    /// The statuses to keep; empty keeps every status.
    pub statuses: Vec<TicketStatus>,
    pub kind: Option<TicketKind>,
    pub priority: Option<TicketPriority>,
    /// A project key. An unknown key matches no ticket.
    pub project: Option<String>,
    /// Free text, matched against the title and the key without regard to case.
    pub q: Option<String>,
    /// `Some(true)` keeps the unread tickets, `Some(false)` the read ones.
    pub unread: Option<bool>,
    pub client_id: Option<Uuid>,
    pub assignee: Option<AssigneeFilter>,
    pub sort: TicketSort,
}

/// The unread flag of a ticket for the user bound as `$1`; `$2` is true for staff. A ticket is unread for a user who has no
/// read mark of it (someone else created it, or the user has never opened it: the creator's mark is written at creation).
/// It is also unread when a message the user may see was sent by someone else after the user's read mark. Staff see every
/// sent message; a client user sees public ones only, so a draft or an internal note never makes a client's ticket unread.
/// A file counts the same way (milestone M3-B): a file uploaded by someone else after the mark, which the user may see, that
/// is a file on the ticket itself or on a public sent message for a client, and any file for staff. So does the answer that
/// someone else gave to a solution (docs/solutions.md).
pub(crate) const UNREAD: &str = "(NOT EXISTS (SELECT 1 FROM ticket_reads rd WHERE rd.ticket_id = t.id AND rd.user_id = $1) \
     OR EXISTS (SELECT 1 FROM ticket_reads rd JOIN ticket_messages m ON m.ticket_id = rd.ticket_id \
         WHERE rd.ticket_id = t.id AND rd.user_id = $1 AND m.state = 'sent' \
           AND ($2::bool OR m.visibility = 'public') \
           AND m.author_id IS DISTINCT FROM $1 AND m.sent_at > rd.last_read_at) \
     OR EXISTS (SELECT 1 FROM ticket_reads rd JOIN attachments a ON a.ticket_id = rd.ticket_id \
         WHERE rd.ticket_id = t.id AND rd.user_id = $1 \
           AND ($2::bool OR a.message_id IS NULL OR EXISTS (SELECT 1 FROM ticket_messages vm \
                WHERE vm.id = a.message_id AND vm.state = 'sent' AND vm.visibility = 'public')) \
           AND a.uploader_id IS DISTINCT FROM $1 AND a.created_at > rd.last_read_at) \
     OR EXISTS (SELECT 1 FROM ticket_reads rd JOIN ticket_messages m ON m.ticket_id = rd.ticket_id \
         JOIN ticket_solutions so ON so.message_id = m.id \
         WHERE rd.ticket_id = t.id AND rd.user_id = $1 \
           AND so.answered_by IS DISTINCT FROM $1 AND so.answered_at > rd.last_read_at))";

/// The WHERE of the ticket lists, with one bind per filter, `$1` to `$12`. Each filter is optional: a NULL or an empty bind
/// matches every row. `$3` is the client filter of staff. `$12` is true for an
/// AI-facing call, which keeps only the clients with AI consent (milestone M3-C). The lists join `clients` as `c`. Only the tickets
/// that the caller sees are left.
fn filters(actor: &Actor) -> String {
    format!(
        "($3::uuid IS NULL OR t.client_id = $3) \
         AND (cardinality($4::text[]) = 0 OR t.status = ANY($4::text[])) \
         AND ($5::text IS NULL OR t.kind = $5) \
         AND ($6::text IS NULL OR t.priority = $6) \
         AND ($7::text IS NULL OR p.key = $7) \
         AND ($8::text IS NULL OR t.title ILIKE $8 OR ('TK-' || t.number::text) ILIKE $8) \
         AND ($9::bool IS NULL OR ({unread}) = $9::bool) \
         AND ($10::uuid IS NULL OR t.assignee_id = $10) \
         AND (NOT $11::bool OR t.assignee_id IS NULL) \
         AND (NOT $12::bool OR c.ai_enabled) AND {seen}",
        unread = UNREAD,
        seen = seen(actor)
    )
}

/// The SQL condition of the tickets `t` that the caller sees: a client user the ones of its client, staff the ones of their scope.
pub(crate) fn seen(actor: &Actor) -> String {
    access::sees(actor, "t.client_id", "t.project_id")
}

/// The columns of a staff row, from the joined tables. `$1` is the caller and `$2` is true (staff).
fn staff_columns() -> String {
    format!(
        "SELECT 'TK-' || t.number::text AS key, t.id, t.kind, t.title, t.status, t.priority, t.source, t.client_id, \
         c.name AS client_name, p.key AS project_key, p.name AS project_name, t.reporter_id, r.name AS reporter_name, \
         t.assignee_id, a.name AS assignee_name, ({unread}) AS unread, t.first_response_at, t.resolved_at, t.closed_at, \
         t.created_at, t.updated_at \
         FROM tickets t \
         JOIN clients c ON c.id = t.client_id \
         LEFT JOIN projects p ON p.id = t.project_id AND p.client_id = t.client_id \
         LEFT JOIN users r ON r.id = t.reporter_id \
         LEFT JOIN users a ON a.id = t.assignee_id",
        unread = UNREAD
    )
}

/// The list columns of a client row. The description is cut to the list length (`$13`). `$1` is the caller, `$2` false.
fn client_list_columns() -> String {
    format!(
        "SELECT 'TK-' || t.number::text AS key, t.kind, t.title, LEFT(t.description, $13) AS description, \
         length(t.description) > $13 AS description_truncated, t.status, t.priority, p.key AS project_key, \
         p.name AS project_name, r.name AS reporter_name, ({unread}) AS unread, t.created_at, t.updated_at \
         FROM tickets t \
         JOIN clients c ON c.id = t.client_id \
         LEFT JOIN projects p ON p.id = t.project_id AND p.client_id = t.client_id \
         LEFT JOIN users r ON r.id = t.reporter_id",
        unread = UNREAD
    )
}

/// The id, and the AI consent of the client, of the ticket with `number` when the caller may see it. `None` when it does not
/// exist, belongs to another client or is outside the caller's scope.
async fn visible_id(
    conn: &mut PgConnection,
    actor: &Actor,
    number: i32,
) -> Result<Option<(Uuid, bool)>, AppError> {
    Ok(sqlx::query_as::<_, (Uuid, bool)>(AssertSqlSafe(format!(
        "SELECT t.id, c.ai_enabled FROM tickets t JOIN clients c ON c.id = t.client_id WHERE t.number = $1 AND {}",
        seen(actor)
    )))
    .bind(number)
    .fetch_optional(conn)
    .await?)
}

/// The id of the ticket that `raw_key` names and the caller may see. `not_found` for a malformed key, an unknown ticket and
/// a ticket of another client, which the caller cannot tell apart. An AI-facing call also needs the client's AI consent.
async fn resolve(conn: &mut PgConnection, actor: &Actor, raw_key: &str) -> Result<Uuid, AppError> {
    let number = number_of_key(raw_key).ok_or(AppError::NotFound)?;
    let (id, ai_enabled) = visible_id(conn, actor, number)
        .await?
        .ok_or(AppError::NotFound)?;
    ensure_ai_consent(actor, ai_enabled)?;
    Ok(id)
}

/// The fields a write compares, read with the ticket row locked until the end of the transaction.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct CurrentTicket {
    pub id: Uuid,
    pub number: i32,
    pub client_id: Uuid,
    pub project_id: Option<Uuid>,
    pub project_key: Option<String>,
    pub kind: TicketKind,
    pub title: String,
    pub description: String,
    pub steps_to_reproduce: String,
    pub expected_behavior: String,
    pub actual_behavior: String,
    pub environment: String,
    pub status: TicketStatus,
    pub priority: TicketPriority,
    pub reporter_id: Option<Uuid>,
    pub assignee_id: Option<Uuid>,
    pub first_response_at: Option<DateTime<Utc>>,
    pub resolved_at: Option<DateTime<Utc>>,
    pub closed_at: Option<DateTime<Utc>>,
    pub updated_at: DateTime<Utc>,
    /// The AI consent of the ticket's client. An AI-facing call on a client without it is refused (milestone M3-C).
    pub ai_enabled: bool,
}

/// Locks the row of the ticket that `raw_key` names and the caller may see, and reads it. Every write of a ticket or of its
/// messages starts here, so two writes to one ticket run one after the other. An AI-facing call also needs the client's AI
/// consent, and that is checked under the same lock.
pub async fn lock_visible(
    conn: &mut PgConnection,
    actor: &Actor,
    raw_key: &str,
) -> Result<CurrentTicket, AppError> {
    let number = number_of_key(raw_key).ok_or(AppError::NotFound)?;
    let current = sqlx::query_as::<_, CurrentTicket>(AssertSqlSafe(format!(
        "SELECT t.id, t.number, t.client_id, t.project_id, p.key AS project_key, t.kind, t.title, t.description, \
                t.steps_to_reproduce, t.expected_behavior, t.actual_behavior, t.environment, t.status, t.priority, \
                t.reporter_id, t.assignee_id, t.first_response_at, t.resolved_at, t.closed_at, t.updated_at, c.ai_enabled \
         FROM tickets t JOIN clients c ON c.id = t.client_id LEFT JOIN projects p ON p.id = t.project_id AND p.client_id = t.client_id \
         WHERE t.number = $1 AND {} \
         FOR NO KEY UPDATE OF t",
        seen(actor)
    )))
    .bind(number)
    .fetch_optional(conn)
    .await?
    .ok_or(AppError::NotFound)?;
    ensure_ai_consent(actor, current.ai_enabled)?;
    Ok(current)
}

/// The active project `key` of `client_id`, locked for the rest of the transaction. An unknown project, one of another
/// client and an archived one give the same answer, so a client cannot learn which projects exist.
pub async fn active_project(
    conn: &mut PgConnection,
    key: &str,
    client_id: Uuid,
) -> Result<Uuid, AppError> {
    let project: Option<(Uuid, bool)> = sqlx::query_as(
        "SELECT id, is_archived FROM projects WHERE key = $1 AND client_id = $2 FOR NO KEY UPDATE",
    )
    .bind(key)
    .bind(client_id)
    .fetch_optional(conn)
    .await?;
    match project {
        Some((id, false)) => Ok(id),
        _ => Err(AppError::field(
            "project",
            "Choose an active project of this client.",
        )),
    }
}

/// Reads the staff detail of a visible ticket.
async fn staff_detail(
    conn: &mut PgConnection,
    actor: &Actor,
    id: Uuid,
) -> Result<TicketDetailDto, AppError> {
    let ticket = sqlx::query_as::<_, TicketDto>(AssertSqlSafe(format!(
        "{} WHERE t.id = $3 AND {}",
        staff_columns(),
        seen(actor)
    )))
    .bind(actor.user_id)
    .bind(true)
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(AppError::NotFound)?;
    let texts: TicketTexts = sqlx::query_as(
        "SELECT description, steps_to_reproduce, expected_behavior, actual_behavior, environment \
         FROM tickets WHERE id = $1",
    )
    .bind(id)
    .fetch_one(&mut *conn)
    .await?;
    let (messages, messages_total) =
        ticket_messages::sent_for_staff(conn, id, None, DETAIL_MESSAGES).await?;
    let drafts = ticket_messages::drafts_for_staff(conn, id).await?;
    let solution = ticket_solutions::current(conn, id).await?;
    let attachments = attachments::for_staff(conn, id).await?;
    let linked_tasks = linked_tasks(conn, actor, id).await?;
    let logged_minutes = linked_tasks.iter().map(|task| task.logged_minutes).sum();
    Ok(TicketDetailDto {
        ticket,
        description: texts.description,
        steps_to_reproduce: texts.steps_to_reproduce,
        expected_behavior: texts.expected_behavior,
        actual_behavior: texts.actual_behavior,
        environment: texts.environment,
        messages_truncated: messages_total > DETAIL_MESSAGES,
        messages,
        messages_total,
        drafts,
        solution,
        attachments,
        linked_tasks,
        logged_minutes,
    })
}

/// The long text fields of a ticket, read apart from the list columns so that lists never carry them.
#[derive(sqlx::FromRow)]
struct TicketTexts {
    description: String,
    steps_to_reproduce: String,
    expected_behavior: String,
    actual_behavior: String,
    environment: String,
}

/// The client detail of a visible ticket: its client-visible columns and text, the public messages and the attachments
/// a client may see.
#[derive(sqlx::FromRow)]
struct ClientDetailRow {
    key: String,
    kind: TicketKind,
    title: String,
    description: String,
    steps_to_reproduce: String,
    expected_behavior: String,
    actual_behavior: String,
    environment: String,
    status: TicketStatus,
    priority: TicketPriority,
    project_key: Option<String>,
    project_name: Option<String>,
    client_id: Uuid,
    reporter_id: Option<Uuid>,
    reporter_name: Option<String>,
    unread: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

async fn client_detail(
    conn: &mut PgConnection,
    actor: &Actor,
    id: Uuid,
) -> Result<ClientTicketDetailDto, AppError> {
    let row = sqlx::query_as::<_, ClientDetailRow>(AssertSqlSafe(format!(
        "SELECT 'TK-' || t.number::text AS key, t.kind, t.title, t.description, t.steps_to_reproduce, \
         t.expected_behavior, t.actual_behavior, t.environment, t.status, t.priority, p.key AS project_key, \
         p.name AS project_name, t.client_id, t.reporter_id, r.name AS reporter_name, ({unread}) AS unread, t.created_at, t.updated_at \
         FROM tickets t \
         LEFT JOIN projects p ON p.id = t.project_id AND p.client_id = t.client_id \
         LEFT JOIN users r ON r.id = t.reporter_id \
         WHERE t.id = $3 AND {seen}",
        unread = UNREAD,
        seen = seen(actor)
    )))
    .bind(actor.user_id)
    .bind(false)
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(AppError::NotFound)?;
    let (messages, messages_total) =
        ticket_messages::public_for_client(conn, id, None, DETAIL_MESSAGES).await?;
    let attachments = attachments::for_client(conn, id).await?;
    let solution = ticket_solutions::current(conn, id)
        .await?
        .map(SolutionDto::for_client);
    let can_answer_solution = solution
        .as_ref()
        .is_some_and(|solution| solution.verdict.is_none())
        && ticket_solutions::may_answer(actor, row.client_id, row.reporter_id);
    Ok(ClientTicketDetailDto {
        key: row.key,
        kind: row.kind,
        title: row.title,
        description: row.description,
        steps_to_reproduce: row.steps_to_reproduce,
        expected_behavior: row.expected_behavior,
        actual_behavior: row.actual_behavior,
        environment: row.environment,
        status: row.status,
        priority: row.priority,
        project_key: row.project_key,
        project_name: row.project_name,
        reporter_name: row.reporter_name,
        unread: row.unread,
        created_at: row.created_at,
        updated_at: row.updated_at,
        messages_truncated: messages_total > DETAIL_MESSAGES,
        messages,
        messages_total,
        solution,
        can_answer_solution,
        attachments,
    })
}

/// The detail of a visible ticket for the caller: the staff detail for staff, the client detail for a client user.
pub async fn view(
    conn: &mut PgConnection,
    actor: &Actor,
    id: Uuid,
) -> Result<TicketAnswer, AppError> {
    match actor.kind {
        UserKind::Staff => Ok(TicketAnswer::Staff(Box::new(
            staff_detail(conn, actor, id).await?,
        ))),
        UserKind::Client => Ok(TicketAnswer::Client(Box::new(
            client_detail(conn, actor, id).await?,
        ))),
    }
}

/// The tasks linked to a ticket that the caller sees, with the minutes logged on each. The minutes use the same rule as the time entries
/// (`time::ENTRY_MINUTES_SQL`).
async fn linked_tasks(
    conn: &mut PgConnection,
    actor: &Actor,
    ticket_id: Uuid,
) -> Result<Vec<LinkedTaskDto>, AppError> {
    let sql = format!(
        "SELECT t.id, p.key || '-' || t.number::text AS key, t.title, t.status, \
         (SELECT COALESCE(SUM({minutes}), 0)::bigint FROM time_entries te \
           WHERE te.task_id = t.id AND te.deleted_at IS NULL AND te.ended_at IS NOT NULL) AS logged_minutes \
         FROM tasks t JOIN projects p ON p.id = t.project_id \
         WHERE t.ticket_id = $1 AND {seen} \
         ORDER BY t.created_at, t.id",
        minutes = crate::domain::time::ENTRY_MINUTES_SQL,
        seen = access::sees(actor, "p.client_id", "p.id")
    );
    Ok(sqlx::query_as::<_, LinkedTaskDto>(AssertSqlSafe(sql))
        .bind(ticket_id)
        .fetch_all(conn)
        .await?)
}

/// Lists tickets, one page at a time. The caller sees what `UNREAD` and the client scope allow. A client user may not pass
/// `client_id` or `assignee`: `forbidden`.
pub async fn list(
    db: &PgPool,
    actor: &Actor,
    filter: TicketFilter,
    page: Page,
) -> Result<TicketListAnswer, AppError> {
    let staff = actor.kind == UserKind::Staff;
    if !staff && (filter.client_id.is_some() || filter.assignee.is_some()) {
        return Err(AppError::Forbidden);
    }
    let project = filter
        .project
        .as_deref()
        .map(normalise_filter_project)
        .transpose()?;
    let statuses: Vec<String> = filter
        .statuses
        .iter()
        .map(|status| status.as_str().to_owned())
        .collect();
    let search = search_pattern(filter.q.as_deref())?;
    let (assignee, unassigned) = match filter.assignee {
        None => (None, false),
        Some(AssigneeFilter::Me) => (Some(actor.user_id), false),
        Some(AssigneeFilter::User(id)) => (Some(id), false),
        Some(AssigneeFilter::Unassigned) => (None, true),
    };
    let client = filter.client_id;
    let order = filter.sort.order_by();

    let count_sql = format!(
        "SELECT count(*) FROM tickets t JOIN clients c ON c.id = t.client_id \
         LEFT JOIN projects p ON p.id = t.project_id AND p.client_id = t.client_id WHERE {filters}",
        filters = filters(actor)
    );
    let total: i64 = sqlx::query_scalar(AssertSqlSafe(count_sql))
        .bind(actor.user_id)
        .bind(staff)
        .bind(client)
        .bind(statuses.clone())
        .bind(filter.kind)
        .bind(filter.priority)
        .bind(project.as_deref())
        .bind(search.as_deref())
        .bind(filter.unread)
        .bind(assignee)
        .bind(unassigned)
        .bind(ai_facing(actor))
        .fetch_one(db)
        .await?;

    if staff {
        let sql = format!(
            "{columns} WHERE {filters} ORDER BY {order} LIMIT $13 OFFSET $14",
            columns = staff_columns(),
            filters = filters(actor),
            order = order
        );
        let rows = sqlx::query_as::<_, TicketDto>(AssertSqlSafe(sql))
            .bind(actor.user_id)
            .bind(staff)
            .bind(client)
            .bind(statuses)
            .bind(filter.kind)
            .bind(filter.priority)
            .bind(project.as_deref())
            .bind(search.as_deref())
            .bind(filter.unread)
            .bind(assignee)
            .bind(unassigned)
            .bind(ai_facing(actor))
            .bind(page.limit)
            .bind(page.offset)
            .fetch_all(db)
            .await?;
        Ok(TicketListAnswer::Staff(TicketList { items: rows, total }))
    } else {
        let sql = format!(
            "{columns} WHERE {filters} ORDER BY {order} LIMIT $14 OFFSET $15",
            columns = client_list_columns(),
            filters = filters(actor),
            order = order
        );
        let rows = sqlx::query_as::<_, ClientTicketDto>(AssertSqlSafe(sql))
            .bind(actor.user_id)
            .bind(staff)
            .bind(client)
            .bind(statuses)
            .bind(filter.kind)
            .bind(filter.priority)
            .bind(project.as_deref())
            .bind(search.as_deref())
            .bind(filter.unread)
            .bind(assignee)
            .bind(unassigned)
            .bind(ai_facing(actor))
            .bind(projects::LIST_DESCRIPTION_CHARS)
            .bind(page.limit)
            .bind(page.offset)
            .fetch_all(db)
            .await?;
        Ok(TicketListAnswer::Client(ClientTicketList {
            items: rows,
            total,
        }))
    }
}

/// How many clients without AI consent have any ticket (`search_tickets`, milestone M3-C). An AI-facing search leaves their
/// tickets out and says how many clients it left out. The count does not follow the search's filters: a count that did would
/// tell a query whether a refused client's ticket matches its text, a yes or no about refused data (security review). Any
/// other caller gets 0, because its search is not limited by consent. Only the tickets of the caller's scope count.
pub async fn ai_excluded_clients(db: &PgPool, actor: &Actor) -> Result<i64, AppError> {
    if !ai_facing(actor) {
        return Ok(0);
    }
    let excluded: i64 = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT count(DISTINCT t.client_id) FROM tickets t JOIN clients c ON c.id = t.client_id WHERE NOT c.ai_enabled AND {}",
        seen(actor)
    )))
    .fetch_one(db)
    .await?;
    Ok(excluded)
}

/// The pairs `(prefix, digits)` of a text that could be a key: a word of letters and digits, a hyphen and a run of digits, such as
/// `web-12` or `TK-1001`. Every hyphen is looked at, so `x-TK-12` holds the pair `TK` and `12`. A word that holds no such pair
/// holds no key.
fn key_candidates(text: &str) -> Vec<(&str, &str)> {
    let mut pairs = Vec::new();
    for word in text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-')) {
        let parts: Vec<&str> = word.split('-').collect();
        for pair in parts.windows(2) {
            let (prefix, digits) = (pair[0], pair[1]);
            let letters_and_digits =
                !prefix.is_empty() && prefix.bytes().all(|b| b.is_ascii_alphanumeric());
            let numbers = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
            if letters_and_digits && numbers {
                pairs.push((prefix, digits));
            }
        }
    }
    pairs
}

/// Dashes that a reader takes for the hyphen of a key: the Unicode dash punctuation and the minus sign (milestone M5-0S, item 2).
fn is_dash(ch: char) -> bool {
    matches!(
        ch,
        '-' | '\u{058A}' | '\u{05BE}' | '\u{1400}' | '\u{1806}' | '\u{2010}'
            ..='\u{2015}'
                | '\u{2212}'
                | '\u{2E17}'
                | '\u{2E1A}'
                | '\u{2E3A}'
                | '\u{2E3B}'
                | '\u{2E40}'
                | '\u{301C}'
                | '\u{3030}'
                | '\u{30A0}'
                | '\u{FE31}'
                | '\u{FE32}'
                | '\u{FE58}'
                | '\u{FE63}'
                | '\u{FF0D}'
    )
}

/// Characters that a reader does not see: the soft hyphen, the zero-width characters, the bidirectional controls and the byte
/// order mark. They are dropped before a key is read (milestone M5-0S, item 2).
fn is_invisible(ch: char) -> bool {
    matches!(
        ch,
        '\u{00AD}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206F}'
            | '\u{FEFF}'
    )
}

/// The text a key is read from, as a reader reads it: NFKC first (full-width letters, digits and hyphens become their ASCII forms),
/// then every dash as `-`, then the invisible characters dropped. So `TK\u{2011}1001`, `ＴＫ－１００１` and `TK\u{200B}-1001` all
/// read as `TK-1001` (milestone M5-0S, item 2).
fn key_text(text: &str) -> String {
    text.nfkc()
        .filter(|ch| !is_invisible(*ch))
        .map(|ch| if is_dash(ch) { '-' } else { ch })
        .collect()
}

/// Refuses an AI-facing public message that names a ticket or a task of another client by its key (milestone M3, security
/// review; M4-0S item 1; M6-0S item 1). An AI model may have read another client's ticket in the same session, and a reply could
/// carry that client's keys to this one. Every key-shaped reference of `text` is read both ways: as a ticket key (`TK-1001`, in any
/// case), and as a task key (`WEB-12`, `web-12`, in any case) whose project is named in upper case. A ticket of another client, or a
/// project of another client or of no client, is `validation` on `body`. So a project whose key is `TK` cannot hide its tasks
/// behind the ticket reading. A bare project key (`WEB`) is a word and is not looked up, so `the WEB API` passes. A key of this
/// client, or one that names nothing, passes too. Only keys are checked: the words of the text are not, so this guards the
/// references and not every leak.
pub(crate) async fn ensure_no_other_client_reference(
    conn: &mut PgConnection,
    client_id: Uuid,
    text: &str,
) -> Result<(), AppError> {
    let mut numbers: Vec<i32> = Vec::new();
    let mut keys: Vec<String> = Vec::new();
    // The keys are read from the text as a reader sees it, not as its bytes are (milestone M5-0S, item 2).
    let read = key_text(text);
    for (prefix, digits) in key_candidates(&read) {
        // A number of a key is at least 1, as in both key parsers; a larger one names no row and is left out.
        let Some(number) = digits.parse::<i32>().ok().filter(|number| *number >= 1) else {
            continue;
        };
        if prefix.eq_ignore_ascii_case("TK") {
            numbers.push(number);
        }
        let project = prefix.to_ascii_uppercase();
        if projects::is_key(&project) {
            keys.push(project);
        }
    }
    numbers.sort_unstable();
    numbers.dedup();
    keys.sort_unstable();
    keys.dedup();

    let refusal = AppError::field(
        "body",
        "The text names a ticket or a project of another client. Remove that reference: a reply goes to one client only.",
    );
    if !numbers.is_empty() {
        let foreign: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM tickets WHERE number = ANY($1) AND client_id <> $2)",
        )
        .bind(&numbers)
        .bind(client_id)
        .fetch_one(&mut *conn)
        .await?;
        if foreign {
            return Err(refusal);
        }
    }
    if !keys.is_empty() {
        let foreign: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM projects WHERE key = ANY($1) AND client_id IS DISTINCT FROM $2)",
        )
        .bind(&keys)
        .bind(client_id)
        .fetch_one(&mut *conn)
        .await?;
        if foreign {
            return Err(refusal);
        }
    }
    Ok(())
}

/// A project key given as a filter: a key that breaks the rule is a validation error on `project`.
fn normalise_filter_project(raw: &str) -> Result<String, AppError> {
    projects::normalise_key(raw)
        .map_err(|_| AppError::field("project", "Use a project key such as ACM."))
}

/// Reads one ticket as the caller may see it. Reading does not mark it read: the app asks for that with `mark_read`.
pub async fn read(db: &PgPool, actor: &Actor, raw_key: &str) -> Result<TicketAnswer, AppError> {
    let mut conn = db.acquire().await?;
    let id = resolve(&mut conn, actor, raw_key).await?;
    view(&mut conn, actor, id).await
}

/// One page of the messages of a ticket, older than `before` (`GET /tickets/{key}/messages`, milestone M4-0S, item 6): the newest
/// `limit` messages that are older than it, oldest first, and how many messages are older than it (all of them without `before`).
/// Staff get the sent messages, internal notes included; a client gets the public sent ones. Drafts are never listed here, they
/// stay in the detail. The ticket must be visible to the caller and, for an AI-facing call, its client must have AI consent.
/// Then `limit` is checked, and `before` must name a sent message of the ticket that the caller may see (`not_found` otherwise).
pub async fn messages(
    db: &PgPool,
    actor: &Actor,
    raw_key: &str,
    before: Option<Uuid>,
    limit: Option<i64>,
) -> Result<MessageListAnswer, AppError> {
    let mut conn = db.acquire().await?;
    let id = resolve(&mut conn, actor, raw_key).await?;
    let limit = validation::thread_page_size(limit)?;
    let staff = actor.kind == UserKind::Staff;
    let before = match before {
        Some(message) => Some(ticket_messages::position_of(&mut conn, id, message, staff).await?),
        None => None,
    };
    if staff {
        let (items, total) =
            ticket_messages::sent_for_staff(&mut conn, id, before.as_ref(), limit).await?;
        Ok(MessageListAnswer::Staff(TicketMessageList { items, total }))
    } else {
        let (items, total) =
            ticket_messages::public_for_client(&mut conn, id, before.as_ref(), limit).await?;
        Ok(MessageListAnswer::Client(ClientMessageList {
            items,
            total,
        }))
    }
}

/// A ticket row to insert. `create` and the development seed write it; their checks and activity rows stay with the caller.
#[derive(Debug, Clone, PartialEq)]
pub struct NewTicket {
    pub client_id: Uuid,
    pub project_id: Option<Uuid>,
    pub kind: TicketKind,
    pub title: String,
    pub description: String,
    pub steps_to_reproduce: String,
    pub expected_behavior: String,
    pub actual_behavior: String,
    pub environment: String,
    pub status: TicketStatus,
    pub priority: TicketPriority,
    pub reporter_id: Option<Uuid>,
    pub assignee_id: Option<Uuid>,
    pub source: TicketSource,
    pub first_response_at: Option<DateTime<Utc>>,
    pub resolved_at: Option<DateTime<Utc>>,
    pub closed_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Inserts a ticket and returns its id and its number (the `1001` of `TK-1001`), taken from `ticket_number_seq`.
pub async fn insert(conn: &mut PgConnection, new: &NewTicket) -> Result<(Uuid, i32), AppError> {
    let id = Uuid::now_v7();
    let number: i32 = sqlx::query_scalar(
        "INSERT INTO tickets (id, client_id, project_id, kind, title, description, steps_to_reproduce, \
                              expected_behavior, actual_behavior, environment, status, priority, reporter_id, \
                              assignee_id, source, first_response_at, resolved_at, closed_at, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19, $20) \
         RETURNING number",
    )
    .bind(id)
    .bind(new.client_id)
    .bind(new.project_id)
    .bind(new.kind)
    .bind(&new.title)
    .bind(&new.description)
    .bind(&new.steps_to_reproduce)
    .bind(&new.expected_behavior)
    .bind(&new.actual_behavior)
    .bind(&new.environment)
    .bind(new.status)
    .bind(new.priority)
    .bind(new.reporter_id)
    .bind(new.assignee_id)
    .bind(new.source)
    .bind(new.first_response_at)
    .bind(new.resolved_at)
    .bind(new.closed_at)
    .bind(new.created_at)
    .bind(new.updated_at)
    .fetch_one(conn)
    .await?;
    Ok((id, number))
}

/// Sets the read mark of `user_id` on the ticket to `at`. The mark only moves forward.
pub async fn set_read_mark(
    conn: &mut PgConnection,
    ticket_id: Uuid,
    user_id: Uuid,
    at: DateTime<Utc>,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO ticket_reads (ticket_id, user_id, last_read_at) VALUES ($1, $2, $3) \
         ON CONFLICT (ticket_id, user_id) \
         DO UPDATE SET last_read_at = GREATEST(ticket_reads.last_read_at, EXCLUDED.last_read_at)",
    )
    .bind(ticket_id)
    .bind(user_id)
    .bind(at)
    .execute(conn)
    .await?;
    Ok(())
}

/// Most open tickets one client may hold (milestone M3, security review). The open statuses are the ones `TicketStatus::is_open`
/// names. Without a cap a client user could file without limit and fill the database.
pub const MAX_OPEN_TICKETS_PER_CLIENT: i64 = 500;

/// Refuses a new ticket of a client user when its client already holds the most open tickets. The client row is locked until
/// the end of the transaction, so two filings of one client cannot both pass the count. Staff are not capped.
async fn ensure_open_room(conn: &mut PgConnection, client_id: Uuid) -> Result<(), AppError> {
    sqlx::query("SELECT 1 FROM clients WHERE id = $1 FOR NO KEY UPDATE")
        .bind(client_id)
        .fetch_optional(&mut *conn)
        .await?;
    let open: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM tickets WHERE client_id = $1 AND status IN ('new', 'triaged', 'in_progress', 'waiting_client')",
    )
    .bind(client_id)
    .fetch_one(&mut *conn)
    .await?;
    if open >= MAX_OPEN_TICKETS_PER_CLIENT {
        return Err(AppError::Conflict(format!(
            "This client already has {MAX_OPEN_TICKETS_PER_CLIENT} open tickets. Close some before filing more."
        )));
    }
    Ok(())
}

/// Creates a ticket. A client user makes a ticket for its own client, in a project of that client that is not archived,
/// with `source` `form` and itself as the reporter. Whoever works tickets makes one for the client they
/// name, where their scope reaches, with `source` `staff`.
/// Its status is `new`. The creator's read mark is written at once, so the creator does not see its own ticket as unread.
pub async fn create(
    db: &PgPool,
    actor: &Actor,
    input: CreateTicket,
    now: DateTime<Utc>,
) -> Result<TicketAnswer, AppError> {
    let staff = actor.kind == UserKind::Staff;
    if staff {
        actor.require(Permission::TicketsWork)?;
    } else if input.client_id.is_some() || input.reporter_id.is_some() {
        return Err(AppError::Forbidden);
    }
    let client_id = if staff {
        input
            .client_id
            .ok_or_else(|| AppError::field("client_id", "Choose the client of this ticket."))?
    } else {
        actor.client_id.ok_or(AppError::Forbidden)?
    };
    let title = validation::ticket_title(&input.title)?;
    let description = validation::ticket_description(&input.description)?;
    let steps = validation::ticket_text(
        "steps_to_reproduce",
        input.steps_to_reproduce.as_deref().unwrap_or(""),
        validation::TICKET_STEP_MAX_CHARS,
    )?;
    let expected = validation::ticket_text(
        "expected_behavior",
        input.expected_behavior.as_deref().unwrap_or(""),
        validation::TICKET_STEP_MAX_CHARS,
    )?;
    let actual = validation::ticket_text(
        "actual_behavior",
        input.actual_behavior.as_deref().unwrap_or(""),
        validation::TICKET_STEP_MAX_CHARS,
    )?;
    let environment = validation::ticket_text(
        "environment",
        input.environment.as_deref().unwrap_or(""),
        validation::TICKET_ENVIRONMENT_MAX_CHARS,
    )?;
    let project_key = input
        .project
        .as_deref()
        .map(projects::normalise_key)
        .transpose()?;
    let priority = input.priority.unwrap_or(TicketPriority::Medium);

    let mut tx = db.begin().await?;
    let (reporter_id, source) = if staff {
        // A client that the caller does not see is the same as one that does not exist.
        match clients::ensure_visible(&mut tx, actor, client_id).await {
            Ok(()) if clients::find(&mut tx, client_id).await?.is_some() => {}
            Ok(()) | Err(AppError::NotFound) => {
                return Err(AppError::field("client_id", "Choose an existing client."));
            }
            Err(error) => return Err(error),
        }
        if let Some(reporter) = input.reporter_id {
            let reporter_client: Option<Option<Uuid>> =
                sqlx::query_scalar("SELECT client_id FROM users WHERE id = $1")
                    .bind(reporter)
                    .fetch_optional(&mut *tx)
                    .await?;
            if reporter_client != Some(Some(client_id)) {
                return Err(AppError::field(
                    "reporter_id",
                    "Choose a user of this client.",
                ));
            }
        }
        (input.reporter_id, TicketSource::Staff)
    } else {
        (Some(actor.user_id), TicketSource::Form)
    };
    let project_id = match project_key.as_deref() {
        Some(key) => Some(active_project(&mut tx, key, client_id).await?),
        None => None,
    };
    ensure_in_scope(&mut tx, actor, client_id, project_id).await?;
    if !staff {
        ensure_open_room(&mut tx, client_id).await?;
    }
    let session = match input.assistant_session_id {
        Some(session) => {
            assistant_session::lock_for_ticket(&mut tx, actor, session, now).await?;
            Some(session)
        }
        None => None,
    };
    let source = if session.is_some() {
        TicketSource::Assistant
    } else {
        source
    };

    let (id, number) = insert(
        &mut tx,
        &NewTicket {
            client_id,
            project_id,
            kind: input.kind,
            title: title.clone(),
            description,
            steps_to_reproduce: steps,
            expected_behavior: expected,
            actual_behavior: actual,
            environment,
            status: TicketStatus::New,
            priority,
            reporter_id,
            assignee_id: None,
            source,
            first_response_at: None,
            resolved_at: None,
            closed_at: None,
            created_at: now,
            updated_at: now,
        },
    )
    .await?;
    set_read_mark(&mut tx, id, actor.user_id, now).await?;
    if let Some(session) = session {
        assistant_session::mark_submitted(&mut tx, session, id, now).await?;
    }
    activity::record(
        &mut tx,
        Entry {
            actor_id: Some(actor.user_id),
            via: actor.via,
            client_label: actor.client_label.as_deref(),
            entity_type: "ticket",
            entity_id: Some(id),
            action: "ticket.created",
            data: json!({
                "key": key_of(number),
                "kind": input.kind,
                "source": source,
                "title": logged_text(&title),
            }),
        },
        now,
    )
    .await?;
    let answer = view(&mut tx, actor, id).await?;
    tx.commit().await?;
    Ok(answer)
}

/// A ticket must stay where its writer sees it: in a client of the scope, or in one of its projects.
async fn ensure_in_scope(
    conn: &mut PgConnection,
    actor: &Actor,
    client_id: Uuid,
    project_id: Option<Uuid>,
) -> Result<(), AppError> {
    if access::actor_sees(conn, actor, Some(client_id), project_id).await? {
        Ok(())
    } else {
        Err(AppError::field(
            "project",
            "Choose an active project of this client.",
        ))
    }
}

/// The assignment an agent may make (docs/agents.md). It hands a ticket it holds to anyone, or back to nobody. It takes a ticket
/// that nobody holds only when its autonomy is `all`. It never takes a ticket that someone else holds, and never gives one it does
/// not hold.
pub fn agent_may_assign(
    autonomy: AgentAutonomy,
    agent: Uuid,
    from: Option<Uuid>,
    to: Option<Uuid>,
) -> Result<(), AppError> {
    if from == Some(agent) {
        return Ok(());
    }
    match (from, to) {
        (None, Some(taker)) if taker == agent && autonomy == AgentAutonomy::All => Ok(()),
        (None, Some(taker)) if taker == agent => Err(AppError::field(
            "assignee_id",
            "This agent works only the tickets a person assigns to it.",
        )),
        _ => Err(AppError::field(
            "assignee_id",
            "An agent changes the assignee only of a ticket it holds, or takes one that nobody holds.",
        )),
    }
}

/// The person in charge of the project of a ticket, for a caller that hands the ticket to them without knowing who they are
/// (docs/agents.md). `project` is the change the same call makes: the new project counts, not the one the ticket had. Staff
/// only. A ticket with no project and a project with nobody in charge are `validation` on `assignee`.
pub async fn project_lead(
    db: &PgPool,
    actor: &Actor,
    raw_key: &str,
    project: &Clearable<String>,
) -> Result<Uuid, AppError> {
    actor.require_staff()?;
    let mut conn = db.acquire().await?;
    let id = resolve(&mut conn, actor, raw_key).await?;
    let key = match project {
        Clearable::Keep => {
            sqlx::query_scalar(
                "SELECT p.key FROM tickets t JOIN projects p ON p.id = t.project_id AND p.client_id = t.client_id \
                 WHERE t.id = $1",
            )
            .bind(id)
            .fetch_optional(&mut *conn)
            .await?
        }
        Clearable::Clear => None,
        Clearable::Set(raw) => Some(projects::normalise_key(raw)?),
    }
    .ok_or_else(|| {
        AppError::field(
            "assignee",
            "The ticket has no project, so nobody is in charge of it. Choose a project first, or name a team member.",
        )
    })?;
    let lead: Option<Uuid> = sqlx::query_scalar("SELECT lead_id FROM projects WHERE key = $1")
        .bind(&key)
        .fetch_optional(&mut *conn)
        .await?
        .flatten();
    lead.ok_or_else(|| {
        AppError::field(
            "assignee",
            "The project has nobody in charge. A person chooses them when they edit the project.",
        )
    })
}

/// Edits a ticket. Whoever works tickets changes any field of `UpdateTicket`; a client user may only close the ticket. A new project
/// must leave the ticket in the scope of the caller and of its assignee.
///
/// The order is: the ticket is visible (`not_found`), a client user names only `status: closed` (`forbidden`), the values
/// are valid (`validation`). A status change runs through `stamps_after`. Only the fields that really change are written,
/// and `ticket.updated` records each one. `updated_at` moves only for a change a client can see; an assignee change leaves
/// it alone, so a client cannot read staff work from it.
pub async fn update(
    db: &PgPool,
    actor: &Actor,
    raw_key: &str,
    input: UpdateTicket,
    now: DateTime<Utc>,
) -> Result<TicketAnswer, AppError> {
    let mut tx = db.begin().await?;
    let current = lock_visible(&mut tx, actor, raw_key).await?;
    let staff = actor.kind == UserKind::Staff;
    if staff {
        actor.require(Permission::TicketsWork)?;
    }
    if !staff
        && (input.names_a_field_besides_status()
            || input
                .status
                .is_some_and(|status| status != TicketStatus::Closed))
    {
        return Err(AppError::Forbidden);
    }

    let title = input
        .title
        .as_deref()
        .map(validation::ticket_title)
        .transpose()?;
    let description = input
        .description
        .as_deref()
        .map(validation::ticket_description)
        .transpose()?;
    let steps = optional_text(
        "steps_to_reproduce",
        input.steps_to_reproduce.as_deref(),
        validation::TICKET_STEP_MAX_CHARS,
    )?;
    let expected = optional_text(
        "expected_behavior",
        input.expected_behavior.as_deref(),
        validation::TICKET_STEP_MAX_CHARS,
    )?;
    let actual = optional_text(
        "actual_behavior",
        input.actual_behavior.as_deref(),
        validation::TICKET_STEP_MAX_CHARS,
    )?;
    let environment = optional_text(
        "environment",
        input.environment.as_deref(),
        validation::TICKET_ENVIRONMENT_MAX_CHARS,
    )?;
    let (project_id, project_key) = match &input.project {
        Clearable::Keep => (current.project_id, current.project_key.clone()),
        Clearable::Clear => (None, None),
        Clearable::Set(raw) => {
            let key = projects::normalise_key(raw)?;
            if current.project_key.as_deref() == Some(key.as_str()) {
                (current.project_id, current.project_key.clone())
            } else {
                (
                    Some(active_project(&mut tx, &key, current.client_id).await?),
                    Some(key),
                )
            }
        }
    };
    if project_id != current.project_id {
        ensure_in_scope(&mut tx, actor, current.client_id, project_id).await?;
    }
    let assignee_id = match &input.assignee_id {
        Clearable::Keep => current.assignee_id,
        Clearable::Clear => None,
        Clearable::Set(user) => {
            if Some(*user) != current.assignee_id {
                tasks::ensure_assignable(
                    &mut tx,
                    *user,
                    Permission::TicketsWork,
                    Some(current.client_id),
                    project_id,
                )
                .await?;
            }
            Some(*user)
        }
    };
    if project_id != current.project_id
        && assignee_id == current.assignee_id
        && let Some(assignee) = assignee_id
        && !access::person_sees(&mut tx, assignee, Some(current.client_id), project_id).await?
    {
        return Err(AppError::field(
            "project",
            "The assignee does not see this project. Choose another assignee too.",
        ));
    }
    if assignee_id != current.assignee_id
        && let Some(autonomy) = agents::autonomy_of(&mut tx, actor.user_id).await?
    {
        agent_may_assign(autonomy, actor.user_id, current.assignee_id, assignee_id)?;
    }

    let status = input.status.unwrap_or(current.status);
    let stamps = stamps_after(
        current.status,
        status,
        StatusStamps {
            resolved_at: current.resolved_at,
            closed_at: current.closed_at,
        },
        now,
    );
    let kind = input.kind.unwrap_or(current.kind);
    let priority = input.priority.unwrap_or(current.priority);
    let next_title = title.unwrap_or_else(|| current.title.clone());
    let next_description = description.unwrap_or_else(|| current.description.clone());
    let next_steps = steps.unwrap_or_else(|| current.steps_to_reproduce.clone());
    let next_expected = expected.unwrap_or_else(|| current.expected_behavior.clone());
    let next_actual = actual.unwrap_or_else(|| current.actual_behavior.clone());
    let next_environment = environment.unwrap_or_else(|| current.environment.clone());

    let mut changes = Changes::default();
    let mut visible = false;
    if kind != current.kind {
        changes.record("kind", json!(current.kind), json!(kind));
        visible = true;
    }
    if priority != current.priority {
        changes.record("priority", json!(current.priority), json!(priority));
        visible = true;
    }
    if status != current.status {
        changes.record("status", json!(current.status), json!(status));
        visible = true;
    }
    if project_id != current.project_id {
        changes.record("project", json!(current.project_key), json!(project_key));
        visible = true;
    }
    if next_title != current.title {
        changes.record("title", json!(current.title), json!(next_title));
        visible = true;
    }
    if next_description != current.description {
        changes.record(
            "description",
            json!(logged_text(&current.description)),
            json!(logged_text(&next_description)),
        );
        visible = true;
    }
    if next_steps != current.steps_to_reproduce {
        changes.record(
            "steps_to_reproduce",
            json!(logged_text(&current.steps_to_reproduce)),
            json!(logged_text(&next_steps)),
        );
        visible = true;
    }
    if next_expected != current.expected_behavior {
        changes.record(
            "expected_behavior",
            json!(logged_text(&current.expected_behavior)),
            json!(logged_text(&next_expected)),
        );
        visible = true;
    }
    if next_actual != current.actual_behavior {
        changes.record(
            "actual_behavior",
            json!(logged_text(&current.actual_behavior)),
            json!(logged_text(&next_actual)),
        );
        visible = true;
    }
    if next_environment != current.environment {
        changes.record(
            "environment",
            json!(logged_text(&current.environment)),
            json!(logged_text(&next_environment)),
        );
        visible = true;
    }
    if assignee_id != current.assignee_id {
        changes.record(
            "assignee_id",
            json!(current.assignee_id),
            json!(assignee_id),
        );
    }

    if !changes.is_empty() {
        let updated_at = if visible { now } else { current.updated_at };
        sqlx::query(
            "UPDATE tickets SET kind = $2, priority = $3, status = $4, project_id = $5, title = $6, description = $7, \
                                steps_to_reproduce = $8, expected_behavior = $9, actual_behavior = $10, \
                                environment = $11, assignee_id = $12, resolved_at = $13, closed_at = $14, \
                                updated_at = $15 \
             WHERE id = $1",
        )
        .bind(current.id)
        .bind(kind)
        .bind(priority)
        .bind(status)
        .bind(project_id)
        .bind(&next_title)
        .bind(&next_description)
        .bind(&next_steps)
        .bind(&next_expected)
        .bind(&next_actual)
        .bind(&next_environment)
        .bind(assignee_id)
        .bind(stamps.resolved_at)
        .bind(stamps.closed_at)
        .bind(updated_at)
        .execute(&mut *tx)
        .await?;
        if status != current.status && !status.is_open() {
            ticket_solutions::settle(&mut tx, current.id, now).await?;
        }
        let mut data = changes.into_data();
        data["key"] = json!(key_of(current.number));
        activity::record(
            &mut tx,
            Entry {
                actor_id: Some(actor.user_id),
                via: actor.via,
                client_label: actor.client_label.as_deref(),
                entity_type: "ticket",
                entity_id: Some(current.id),
                action: "ticket.updated",
                data,
            },
            now,
        )
        .await?;
    }
    let answer = view(&mut tx, actor, current.id).await?;
    tx.commit().await?;
    Ok(answer)
}

/// An optional text field of a ticket: `None` keeps the current text, a value is trimmed and checked against `max`.
fn optional_text(field: &str, raw: Option<&str>, max: usize) -> Result<Option<String>, AppError> {
    raw.map(|text| validation::ticket_text(field, text, max))
        .transpose()
}

/// Marks a ticket read for the caller, at `now`. The read mark only moves forward. A ticket the caller may not see is
/// `not_found`.
pub async fn mark_read(
    db: &PgPool,
    actor: &Actor,
    raw_key: &str,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    let mut conn = db.acquire().await?;
    let id = resolve(&mut conn, actor, raw_key).await?;
    set_read_mark(&mut conn, id, actor.user_id, now).await
}

/// Finds tickets of one client whose titles are similar to `title` (trigram similarity, `GET /tickets/similar`), most similar
/// first, at most five. A client user searches its own client and may not name one (`forbidden`); staff must name the client
/// (`validation` on `client_id`). The text is trimmed and cut to the title length, and a blank text finds nothing.
pub async fn similar(
    db: &PgPool,
    actor: &Actor,
    title: &str,
    client_id: Option<Uuid>,
) -> Result<SimilarTicketList, AppError> {
    let client = match actor.kind {
        UserKind::Client => {
            if client_id.is_some() {
                return Err(AppError::Forbidden);
            }
            actor.client_id.ok_or(AppError::Forbidden)?
        }
        UserKind::Staff => client_id
            .ok_or_else(|| AppError::field("client_id", "Choose the client to search in."))?,
    };
    validation::no_control_characters("title", title)?;
    let text: String = title
        .trim()
        .chars()
        .take(validation::TICKET_TITLE_MAX_CHARS)
        .collect();
    if text.is_empty() {
        return Ok(SimilarTicketList {
            items: Vec::new(),
            total: 0,
        });
    }
    // The answer shows the titles of the client's tickets, so an AI-facing search needs the client's AI consent (milestone M3-C,
    // security review). A client that does not exist has no tickets, so it has nothing to refuse.
    // The same for a client that the caller does not see.
    let consent: Option<bool> = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT ai_enabled FROM clients c WHERE c.id = $1 AND {}",
        access::sees_client(actor, "c.id")
    )))
    .bind(client)
    .fetch_optional(db)
    .await?;
    if let Some(ai_enabled) = consent {
        ensure_ai_consent(actor, ai_enabled)?;
    }
    let seen = seen(actor);
    let total: i64 = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT count(*) FROM tickets t WHERE t.client_id = $1 AND t.title % $2::text AND {seen}"
    )))
    .bind(client)
    .bind(&text)
    .fetch_one(db)
    .await?;
    let items = sqlx::query_as::<_, SimilarTicketDto>(AssertSqlSafe(format!(
        "SELECT 'TK-' || t.number::text AS key, t.kind, t.title, t.status, t.created_at, t.updated_at \
         FROM tickets t \
         WHERE t.client_id = $1 AND t.title % $2::text AND {seen} \
         ORDER BY similarity(t.title, $2::text) DESC, t.number DESC \
         LIMIT $3"
    )))
    .bind(client)
    .bind(&text)
    .bind(SIMILAR_LIMIT)
    .fetch_all(db)
    .await?;
    Ok(SimilarTicketList { items, total })
}

/// Creates a task in `input.project` from a ticket (`POST /tickets/{key}/tasks`, milestone M3-B). Whoever works tasks. The task is linked
/// to the ticket through `tasks.ticket_id`, and several tasks may link to one ticket. A `new` ticket becomes `triaged`; that move
/// is a status change, so it moves `updated_at` as a client can see it. The task takes the defaults of a new task (status `todo`,
/// priority `medium`, kind `task`, no assignee). The title is required: the ticket's title is a client's text, so it is never
/// copied into a task (milestone M3, security review; before it defaulted to the ticket's title). Order of the checks: the
/// ticket is visible (`not_found`), the caller works tasks (`forbidden`), the project and the values (`validation`), and the project
/// is not archived (`conflict`, as for any task).
pub async fn create_task(
    db: &PgPool,
    actor: &Actor,
    raw_key: &str,
    input: CreateTicketTask,
    now: DateTime<Utc>,
) -> Result<TaskDto, AppError> {
    let mut tx = db.begin().await?;
    let ticket = lock_visible(&mut tx, actor, raw_key).await?;
    actor.require(Permission::TasksWork)?;
    let project = projects::normalise_key(&input.project)
        .map_err(|_| AppError::field("project", "Choose an existing project."))?;
    let title = match input.title.as_deref() {
        Some(raw) => validation::task_title(raw)?,
        None => {
            return Err(AppError::field(
                "title",
                "Give the task its own title. A ticket's title is the client's text, so it is not copied.",
            ));
        }
    };
    let description = validation::task_description(input.description.as_deref().unwrap_or(""))?;
    let new = tasks::NewTask {
        title: title.clone(),
        description,
        status: TaskStatus::Todo,
        priority: TaskPriority::Medium,
        kind: TaskKind::Task,
        assignee_id: None,
        estimate_minutes: None,
        due_date: None,
        ticket_id: Some(ticket.id),
    };
    projects::ensure_named(&mut tx, actor, &project).await?;
    let task = tasks::insert(&mut tx, &project, &new, Some(actor.user_id), now).await?;
    activity::record(
        &mut tx,
        Entry {
            actor_id: Some(actor.user_id),
            via: actor.via,
            client_label: actor.client_label.as_deref(),
            entity_type: "task",
            entity_id: Some(task.id),
            action: "task.created",
            data: json!({ "key": task.key.to_string(), "title": title }),
        },
        now,
    )
    .await?;

    let key = key_of(ticket.number);
    let status = if ticket.status == TicketStatus::New {
        TicketStatus::Triaged
    } else {
        ticket.status
    };
    if status != ticket.status {
        let stamps = stamps_after(
            ticket.status,
            status,
            StatusStamps {
                resolved_at: ticket.resolved_at,
                closed_at: ticket.closed_at,
            },
            now,
        );
        sqlx::query(
            "UPDATE tickets SET status = $2, resolved_at = $3, closed_at = $4, updated_at = $5 WHERE id = $1",
        )
        .bind(ticket.id)
        .bind(status)
        .bind(stamps.resolved_at)
        .bind(stamps.closed_at)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        let mut changes = Changes::default();
        changes.record("status", json!(ticket.status), json!(status));
        let mut data = changes.into_data();
        data["key"] = json!(key);
        activity::record(
            &mut tx,
            Entry {
                actor_id: Some(actor.user_id),
                via: actor.via,
                client_label: actor.client_label.as_deref(),
                entity_type: "ticket",
                entity_id: Some(ticket.id),
                action: "ticket.updated",
                data,
            },
            now,
        )
        .await?;
    }
    activity::record(
        &mut tx,
        Entry {
            actor_id: Some(actor.user_id),
            via: actor.via,
            client_label: actor.client_label.as_deref(),
            entity_type: "ticket",
            entity_id: Some(ticket.id),
            action: "ticket.task_created",
            data: json!({ "key": key, "task": task.key.to_string() }),
        },
        now,
    )
    .await?;
    let dto = tasks::read_dto(&mut tx, actor, task.id).await?;
    tx.commit().await?;
    Ok(dto)
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    fn at(second: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 11, 14, 10, 0, second)
            .single()
            .expect("a valid instant")
    }

    #[test]
    fn ticket_keys_read_the_number_only() {
        assert_eq!(number_of_key("TK-1001"), Some(1001));
        assert_eq!(number_of_key(" tk-1002 "), Some(1002));
        assert_eq!(key_of(1001), "TK-1001");
        for bad in [
            "1001",
            "TK1001",
            "TK-",
            "TK-0",
            "TK-01",
            "TK-+5",
            "TK-1-2",
            "WEB-5",
            "TK-x",
            "TK-99999999999",
        ] {
            assert_eq!(number_of_key(bad), None, "{bad:?} is not a ticket key");
        }
    }

    #[test]
    fn entering_resolved_sets_it_and_reopening_clears_it() {
        let resolved = stamps_after(
            TicketStatus::InProgress,
            TicketStatus::Resolved,
            StatusStamps::default(),
            at(1),
        );
        assert_eq!(resolved.resolved_at, Some(at(1)));
        assert_eq!(resolved.closed_at, None);

        let reopened = stamps_after(
            TicketStatus::Resolved,
            TicketStatus::InProgress,
            resolved,
            at(2),
        );
        assert_eq!(reopened, StatusStamps::default());
    }

    #[test]
    fn closing_keeps_the_resolved_moment_and_sets_the_closed_one() {
        let resolved = StatusStamps {
            resolved_at: Some(at(1)),
            closed_at: None,
        };
        let closed = stamps_after(
            TicketStatus::Resolved,
            TicketStatus::Closed,
            resolved,
            at(5),
        );
        assert_eq!(closed.resolved_at, Some(at(1)));
        assert_eq!(closed.closed_at, Some(at(5)));
    }

    #[test]
    fn moving_between_the_two_closed_statuses_keeps_the_first_closed_moment() {
        let closed = StatusStamps {
            resolved_at: None,
            closed_at: Some(at(3)),
        };
        assert_eq!(
            stamps_after(TicketStatus::Closed, TicketStatus::Rejected, closed, at(9)).closed_at,
            Some(at(3))
        );
    }

    #[test]
    fn reopening_a_closed_ticket_clears_its_closed_moment() {
        let closed = StatusStamps {
            resolved_at: None,
            closed_at: Some(at(3)),
        };
        assert_eq!(
            stamps_after(
                TicketStatus::Closed,
                TicketStatus::WaitingClient,
                closed,
                at(9)
            ),
            StatusStamps::default()
        );
    }

    #[test]
    fn a_status_that_does_not_change_changes_no_stamp() {
        let stamps = StatusStamps {
            resolved_at: Some(at(1)),
            closed_at: None,
        };
        assert_eq!(
            stamps_after(
                TicketStatus::Resolved,
                TicketStatus::Resolved,
                stamps,
                at(7)
            ),
            stamps
        );
    }

    #[test]
    fn open_and_closed_statuses_never_overlap() {
        for status in [
            TicketStatus::New,
            TicketStatus::Triaged,
            TicketStatus::InProgress,
            TicketStatus::WaitingClient,
            TicketStatus::Resolved,
            TicketStatus::Closed,
            TicketStatus::Rejected,
        ] {
            assert!(!(status.is_open() && status.is_closed()), "{status:?}");
        }
        assert!(TicketStatus::Rejected.is_closed());
        assert!(!TicketStatus::Resolved.is_open());
        assert!(!TicketStatus::Resolved.is_closed());
    }

    #[test]
    fn sorts_come_only_from_the_whitelist() {
        assert_eq!(
            TicketSort::parse("-updated_at").expect("valid"),
            TicketSort {
                field: TicketSortField::UpdatedAt,
                descending: true
            }
        );
        for bad in [
            "",
            "id",
            "updated_at desc",
            "title;drop table tickets",
            "-",
            "t.id",
        ] {
            assert!(
                matches!(TicketSort::parse(bad), Err(AppError::Validation(ref fields)) if fields.contains_key("sort")),
                "{bad:?} must be refused"
            );
        }
    }

    #[test]
    fn every_sort_names_a_fixed_order_with_a_tie_break() {
        for field in [
            TicketSortField::Key,
            TicketSortField::Title,
            TicketSortField::Status,
            TicketSortField::Priority,
            TicketSortField::CreatedAt,
            TicketSortField::UpdatedAt,
        ] {
            for descending in [false, true] {
                let order = TicketSort { field, descending }.order_by();
                assert!(
                    order.ends_with("t.id ASC") || order.ends_with("t.id DESC"),
                    "{order}"
                );
            }
        }
    }

    #[test]
    fn a_key_is_read_inside_a_word_and_in_any_case() {
        assert_eq!(
            key_candidates("see web-12, TK-1001."),
            vec![("web", "12"), ("TK", "1001")]
        );
        // The pair holds the hyphen the word joins to the key before it.
        assert_eq!(key_candidates("x-TK-12"), vec![("TK", "12")]);
        // Leading zeros are the same number, so they are read too.
        assert_eq!(key_candidates("TK-0012"), vec![("TK", "0012")]);
        assert!(key_candidates("the WEB API").is_empty());
        assert!(key_candidates("TK-12abc and TK--12").is_empty());
    }

    #[test]
    fn only_a_personal_token_call_is_refused_on_a_client_without_ai_consent() {
        use crate::domain::common::{Locale, UserRole};

        let caller = |via: Via, credential: Credential| Actor {
            user_id: Uuid::nil(),
            kind: UserKind::Staff,
            role: UserRole::Member,
            client_id: None,
            permissions: Permission::MEMBER.to_vec(),
            scope_all: true,
            via,
            client_label: None,
            locale: Locale::Es,
            tz: chrono_tz::UTC,
            credential,
        };
        let token = Credential::PersonalToken(Uuid::nil());
        let session = Credential::Session(Uuid::nil());
        let mcp = caller(Via::Mcp, token);
        let rest_token = caller(Via::Api, token);
        let web = caller(Via::Web, session);
        let desktop = caller(Via::Desktop, session);

        // An MCP call and a REST call with a personal token are AI-facing; a session of the web or desktop app is not.
        assert!(ai_facing(&mcp));
        assert!(ai_facing(&rest_token));
        assert!(!ai_facing(&web));
        assert!(!ai_facing(&desktop));
        assert!(matches!(
            ensure_ai_consent(&mcp, false),
            Err(AppError::Conflict(ref message)) if message == AI_CONSENT_REFUSED
        ));
        assert!(matches!(
            ensure_ai_consent(&rest_token, false),
            Err(AppError::Conflict(ref message)) if message == AI_CONSENT_REFUSED
        ));
        assert!(ensure_ai_consent(&mcp, true).is_ok());
        assert!(ensure_ai_consent(&web, false).is_ok());
        assert!(ensure_ai_consent(&desktop, false).is_ok());
    }

    #[test]
    fn a_key_is_read_from_the_text_a_reader_sees() {
        // A non-breaking hyphen, a figure dash, a minus sign and full-width characters read as the ASCII key (milestone M5-0S, item 2).
        assert_eq!(key_text("TK\u{2011}1001"), "TK-1001");
        assert_eq!(key_text("web\u{2013}12"), "web-12");
        assert_eq!(key_text("WEB\u{2212}12"), "WEB-12");
        assert_eq!(key_text("ＴＫ－１００１"), "TK-1001");
        assert_eq!(key_text("ＷＥＢ\u{FE63}１２"), "WEB-12");
        // Zero-width and soft-hyphen characters inside a key are dropped; a letter is kept.
        assert_eq!(key_text("TK\u{200B}-\u{00AD}1001"), "TK-1001");
        assert_eq!(key_text("W\u{2060}E\u{FEFF}B-12"), "WEB-12");
        assert_eq!(key_text("plain text"), "plain text");
        assert_eq!(
            key_candidates(&key_text("see TK\u{2011}1001 and web\u{200B}-12")),
            vec![("TK", "1001"), ("web", "12")]
        );
    }

    #[test]
    fn a_task_key_names_its_project_and_a_bare_word_names_none() {
        assert_eq!(key_candidates("WEB-12"), vec![("WEB", "12")]);
        assert_eq!(key_candidates("ACM2-7"), vec![("ACM2", "7")]);
        // A bare project key is an ordinary word for this check: `WEB` in `the WEB API` names no task (milestone M4-0S).
        for word in [
            "WEB",
            "API",
            "web",
            "Web",
            "I",
            "a-b",
            "WEB-x",
            "WEB-",
            "-12",
            "ABCDEFGHIJK",
        ] {
            assert!(
                key_candidates(word).is_empty(),
                "{word:?} names no task's project"
            );
        }
    }

    #[test]
    fn only_a_staff_list_answer_is_a_staff_answer() {
        let staff = TicketListAnswer::Staff(TicketList {
            items: Vec::new(),
            total: 3,
        });
        assert!(matches!(staff.into_staff(), Ok(list) if list.total == 3));

        let client = TicketListAnswer::Client(ClientTicketList {
            items: Vec::new(),
            total: 3,
        });
        assert!(matches!(client.into_staff(), Err(AppError::Forbidden)));
    }
}
