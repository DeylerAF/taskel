//! Messages of a ticket (milestone M3: data model, rules and API). A client user writes public messages, sent at once. Staff
//! write internal notes and public replies, sent at once, or public drafts: a draft stays staff only until a staff member
//! sends it. Only a public sent message reaches a client, and a client gets the `ClientMessageDto` shape, which names no staff
//! field. The services take the ticket by key and check what the caller may see (`tickets::lock_visible`) before anything
//! else. Each change writes its activity row in the same transaction.

use std::path::Path;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{AssertSqlSafe, PgConnection, PgPool};
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    actor::Actor,
    domain::{
        access::Permission,
        activity::{self, Changes, Entry},
        agents, attachments,
        common::{UserKind, Via},
        ticket_solutions::{self, JOINS, NewSolution, SOLUTION_JSON, SolutionDto},
        tickets::{self, StatusStamps, TicketStatus, key_of, stamps_after},
        validation,
    },
    error::AppError,
};

/// Whether a message is for clients too (`public`) or for staff only (`internal`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum MessageVisibility {
    Public,
    Internal,
}

/// A message is a draft until a staff member sends it; then it is sent for good.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum MessageState {
    Draft,
    Sent,
}

/// The channel a draft was written through. The assistant and the system have no channel here, so their drafts have none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum DraftedVia {
    Web,
    Desktop,
    Api,
    Mcp,
}

impl DraftedVia {
    /// The channel of a request, when it has one that drafts record.
    pub fn of(via: Via) -> Option<Self> {
        match via {
            Via::Web => Some(Self::Web),
            Via::Desktop => Some(Self::Desktop),
            Via::Api => Some(Self::Api),
            Via::Mcp => Some(Self::Mcp),
            Via::Assistant | Via::System => None,
        }
    }
}

/// A message as staff see it: any visibility and state. `sent_by_name` is the person who sent it, which is empty for a draft.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, sqlx::FromRow)]
#[ts(export)]
pub struct TicketMessageDto {
    pub id: Uuid,
    pub visibility: MessageVisibility,
    pub state: MessageState,
    pub drafted_via: Option<DraftedVia>,
    pub author_id: Option<Uuid>,
    pub author_name: Option<String>,
    pub author_is_staff: bool,
    /// The author is an agent (docs/agents.md), which people see named as one.
    pub author_is_agent: bool,
    pub sent_by_name: Option<String>,
    pub sent_at: Option<DateTime<Utc>>,
    pub body: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// The version this reply asks the client to try (docs/solutions.md), when it asks for that.
    #[sqlx(json(nullable))]
    pub solution: Option<SolutionDto>,
}

/// A public message as a client sees it. It names the author, whether the author is staff and whether it is an agent (an AI,
/// docs/agents.md), and nothing else about staff.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, sqlx::FromRow)]
#[ts(export)]
pub struct ClientMessageDto {
    pub id: Uuid,
    pub author_name: Option<String>,
    pub author_is_staff: bool,
    pub author_is_agent: bool,
    pub body: String,
    pub sent_at: DateTime<Utc>,
    #[sqlx(json(nullable))]
    pub solution: Option<SolutionDto>,
}

/// Body of `POST /tickets/{key}/messages`. A client user gives `body` only. Staff give `body` and `visibility`, and may give
/// `draft: true` for a public reply that stays a draft, and `solution` for one that asks the client to try a version. Unknown fields are refused.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct CreateTicketMessage {
    pub body: String,
    #[ts(optional = nullable)]
    pub visibility: Option<MessageVisibility>,
    #[ts(optional = nullable)]
    pub draft: Option<bool>,
    #[ts(optional = nullable)]
    pub solution: Option<NewSolution>,
}

/// Body of `PATCH /tickets/{key}/messages/{id}`: the new text of a draft. Unknown fields are refused.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct UpdateTicketMessage {
    pub body: String,
}

/// What `POST /tickets/{key}/messages` answers: the new message as the caller may see it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(untagged)]
#[ts(export)]
pub enum MessageAnswer {
    Staff(TicketMessageDto),
    Client(ClientMessageDto),
}

impl MessageAnswer {
    /// The staff message. A client's answer is `forbidden`, as for `TicketAnswer::into_staff`: the MCP tools that write
    /// messages are staff tools, and the refusal for a client is the domain's (milestone M3-C).
    pub fn into_staff(self) -> Result<TicketMessageDto, AppError> {
        match self {
            Self::Staff(message) => Ok(message),
            Self::Client(_) => Err(AppError::Forbidden),
        }
    }
}

/// A page of the sent messages of a ticket as staff see them (`GET /tickets/{key}/messages`), oldest first. Exported to
/// `app/src/types/api` by `scripts/gen-types.sh`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TicketMessageList {
    pub items: Vec<TicketMessageDto>,
    pub total: i64,
}

/// A page of the public sent messages of a ticket as a client sees them, oldest first. Exported to `app/src/types/api` by
/// `scripts/gen-types.sh`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ClientMessageList {
    pub items: Vec<ClientMessageDto>,
    pub total: i64,
}

/// What `GET /tickets/{key}/messages` answers: the page in the caller's shape.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(untagged)]
#[ts(export)]
pub enum MessageListAnswer {
    Staff(TicketMessageList),
    Client(ClientMessageList),
}

/// The columns of a message as staff see it. The author and the sender are joined from `users`.
fn staff_message_select() -> String {
    format!(
        "SELECT m.id, m.visibility, m.state, m.drafted_via, m.author_id, \
     a.name AS author_name, COALESCE(a.kind = 'staff', false) AS author_is_staff, \
     COALESCE(a.agent_autonomy IS NOT NULL, false) AS author_is_agent, s.name AS sent_by_name, \
     m.sent_at, m.body, m.created_at, m.updated_at, {SOLUTION_JSON} AS solution \
     FROM ticket_messages m \
     LEFT JOIN users a ON a.id = m.author_id \
     LEFT JOIN users s ON s.id = m.sent_by {JOINS}"
    )
}

/// The columns of a public message as a client sees it. The send time is `sent_at`; a sent message always has it, and
/// the creation time stands in if it were ever missing.
fn client_message_select() -> String {
    format!(
        "SELECT m.id, a.name AS author_name, COALESCE(a.kind = 'staff', false) AS author_is_staff, \
     COALESCE(a.agent_autonomy IS NOT NULL, false) AS author_is_agent, m.body, COALESCE(m.sent_at, m.created_at) AS sent_at, \
     ({SOLUTION_JSON}) - '{{release,authorized_by_name}}'::text[] AS solution \
     FROM ticket_messages m \
     LEFT JOIN users a ON a.id = m.author_id {JOINS}"
    )
}

/// Where a page of older messages starts: the send time and the id of the sent message that `before` names (milestone M4-0S,
/// item 6). The order of a thread is the send time, then the id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Before {
    at: DateTime<Utc>,
    id: Uuid,
}

/// The position of the sent message `message_id` of `ticket_id`, which a page of older messages names. Staff may name any sent
/// message of the ticket, internal notes included; a client only a public one. Any other message is `not_found`.
pub(crate) async fn position_of(
    conn: &mut PgConnection,
    ticket_id: Uuid,
    message_id: Uuid,
    staff: bool,
) -> Result<Before, AppError> {
    let sent: Option<Option<DateTime<Utc>>> = sqlx::query_scalar(
        "SELECT m.sent_at FROM ticket_messages m \
         WHERE m.id = $1 AND m.ticket_id = $2 AND m.state = 'sent' AND ($3 OR m.visibility = 'public')",
    )
    .bind(message_id)
    .bind(ticket_id)
    .bind(staff)
    .fetch_optional(conn)
    .await?;
    let at = sent.flatten().ok_or(AppError::NotFound)?;
    Ok(Before { at, id: message_id })
}

/// The sent messages of a ticket for staff: the newest `limit` of them that are older than `before` (all of them without it),
/// oldest first, and how many sent messages are older than `before` in all (every sent message without it). Internal notes
/// are included.
pub async fn sent_for_staff(
    conn: &mut PgConnection,
    ticket_id: Uuid,
    before: Option<&Before>,
    limit: i64,
) -> Result<(Vec<TicketMessageDto>, i64), AppError> {
    let (before_at, before_id) = before.map_or((None, None), |b| (Some(b.at), Some(b.id)));
    let total: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM ticket_messages m WHERE m.ticket_id = $1 AND m.state = 'sent' \
         AND ($2::timestamptz IS NULL OR (m.sent_at, m.id) < ($2::timestamptz, $3::uuid))",
    )
    .bind(ticket_id)
    .bind(before_at)
    .bind(before_id)
    .fetch_one(&mut *conn)
    .await?;
    let sql = format!(
        "SELECT * FROM ({select} WHERE m.ticket_id = $1 AND m.state = 'sent' \
         AND ($2::timestamptz IS NULL OR (m.sent_at, m.id) < ($2::timestamptz, $3::uuid)) \
         ORDER BY m.sent_at DESC, m.id DESC LIMIT $4) recent \
         ORDER BY recent.sent_at, recent.id",
        select = staff_message_select()
    );
    let messages = sqlx::query_as::<_, TicketMessageDto>(AssertSqlSafe(sql))
        .bind(ticket_id)
        .bind(before_at)
        .bind(before_id)
        .bind(limit)
        .fetch_all(conn)
        .await?;
    Ok((messages, total))
}

/// The drafts of a ticket, oldest first. Only staff see them.
pub async fn drafts_for_staff(
    conn: &mut PgConnection,
    ticket_id: Uuid,
) -> Result<Vec<TicketMessageDto>, AppError> {
    let sql = format!(
        "{select} WHERE m.ticket_id = $1 AND m.state = 'draft' ORDER BY m.created_at, m.id",
        select = staff_message_select()
    );
    Ok(sqlx::query_as::<_, TicketMessageDto>(AssertSqlSafe(sql))
        .bind(ticket_id)
        .fetch_all(conn)
        .await?)
}

/// The public sent messages of a ticket for a client: the newest `limit` of them that are older than `before` (all of them
/// without it), oldest first, and how many public sent messages are older than `before` in all. Drafts and internal notes are
/// never selected here.
pub async fn public_for_client(
    conn: &mut PgConnection,
    ticket_id: Uuid,
    before: Option<&Before>,
    limit: i64,
) -> Result<(Vec<ClientMessageDto>, i64), AppError> {
    let (before_at, before_id) = before.map_or((None, None), |b| (Some(b.at), Some(b.id)));
    let total: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM ticket_messages m WHERE m.ticket_id = $1 AND m.state = 'sent' AND m.visibility = 'public' \
         AND ($2::timestamptz IS NULL OR (m.sent_at, m.id) < ($2::timestamptz, $3::uuid))",
    )
    .bind(ticket_id)
    .bind(before_at)
    .bind(before_id)
    .fetch_one(&mut *conn)
    .await?;
    let sql = format!(
        "SELECT * FROM ({select} WHERE m.ticket_id = $1 AND m.state = 'sent' AND m.visibility = 'public' \
         AND ($2::timestamptz IS NULL OR (m.sent_at, m.id) < ($2::timestamptz, $3::uuid)) \
         ORDER BY COALESCE(m.sent_at, m.created_at) DESC, m.id DESC LIMIT $4) recent \
         ORDER BY recent.sent_at, recent.id",
        select = client_message_select()
    );
    let messages = sqlx::query_as::<_, ClientMessageDto>(AssertSqlSafe(sql))
        .bind(ticket_id)
        .bind(before_at)
        .bind(before_id)
        .bind(limit)
        .fetch_all(conn)
        .await?;
    Ok((messages, total))
}

/// The state of message `message_id` when it belongs to `ticket_id`. `not_found` for a message of another ticket.
async fn state_of(
    conn: &mut PgConnection,
    ticket_id: Uuid,
    message_id: Uuid,
) -> Result<MessageState, AppError> {
    sqlx::query_scalar("SELECT state FROM ticket_messages WHERE id = $1 AND ticket_id = $2")
        .bind(message_id)
        .bind(ticket_id)
        .fetch_optional(conn)
        .await?
        .ok_or(AppError::NotFound)
}

/// One message as staff see it.
async fn staff_message(conn: &mut PgConnection, id: Uuid) -> Result<TicketMessageDto, AppError> {
    let sql = format!("{select} WHERE m.id = $1", select = staff_message_select());
    Ok(sqlx::query_as::<_, TicketMessageDto>(AssertSqlSafe(sql))
        .bind(id)
        .fetch_one(conn)
        .await?)
}

/// One public message as a client sees it.
async fn client_message(conn: &mut PgConnection, id: Uuid) -> Result<ClientMessageDto, AppError> {
    let sql = format!("{select} WHERE m.id = $1", select = client_message_select());
    Ok(sqlx::query_as::<_, ClientMessageDto>(AssertSqlSafe(sql))
        .bind(id)
        .fetch_one(conn)
        .await?)
}

/// Writes one activity row for the ticket `key`.
async fn record(
    tx: &mut PgConnection,
    actor: &Actor,
    ticket_id: Uuid,
    action: &str,
    data: serde_json::Value,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    activity::record(
        tx,
        Entry {
            actor_id: Some(actor.user_id),
            via: actor.via,
            client_label: actor.client_label.as_deref(),
            entity_type: "ticket",
            entity_id: Some(ticket_id),
            action,
            data,
        },
        now,
    )
    .await
}

/// A message row to insert. The development seed writes its messages with it; `add` checks and writes its own row.
#[derive(Debug, Clone, PartialEq)]
pub struct NewMessage {
    pub ticket_id: Uuid,
    pub author_id: Option<Uuid>,
    pub body: String,
    pub visibility: MessageVisibility,
    pub state: MessageState,
    pub drafted_via: Option<DraftedVia>,
    pub sent_by: Option<Uuid>,
    pub sent_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

/// Inserts a message and returns its id. `updated_at` starts at `created_at`. A sent message needs its `sent_at`, as the CHECK
/// of `ticket_messages` says.
pub async fn insert(conn: &mut PgConnection, new: &NewMessage) -> Result<Uuid, AppError> {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO ticket_messages (id, ticket_id, author_id, body, visibility, state, drafted_via, sent_by, sent_at, \
                                      created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $10)",
    )
    .bind(id)
    .bind(new.ticket_id)
    .bind(new.author_id)
    .bind(&new.body)
    .bind(new.visibility)
    .bind(new.state)
    .bind(new.drafted_via)
    .bind(new.sent_by)
    .bind(new.sent_at)
    .bind(new.created_at)
    .execute(conn)
    .await?;
    Ok(id)
}

/// The refusal of a public reply sent at once by a caller who may not publish.
pub const NOT_PUBLISHER_MESSAGE: &str = "With a token, a public reply is a draft that a person sends. The agent that holds \
     this ticket publishes at once, unless its settings ask for drafts.";

/// The refusal of a public reply sent at once by a person whose profile does not reply to clients.
pub const NO_REPLY_MESSAGE: &str =
    "Your profile does not reply to clients. Leave a draft, and somebody who does will send it.";

/// True when a staff caller may send a public reply to `ticket`, or send a draft of it (docs/agents.md). The profile must allow
/// replies to clients ([`Permission::TicketsReply`]). A person in a session then may. An AI-facing call (a personal token, or MCP) may
/// only when its account is an agent that replies at once (`agents::AgentReplies`) and the ticket is assigned to it.
pub async fn may_publish(
    conn: &mut PgConnection,
    actor: &Actor,
    ticket: &tickets::CurrentTicket,
) -> Result<bool, AppError> {
    if !actor.can(Permission::TicketsReply) {
        return Ok(false);
    }
    if !tickets::ai_facing(actor) {
        return Ok(true);
    }
    Ok(ticket.assignee_id == Some(actor.user_id)
        && agents::replies_directly(conn, actor.user_id).await?)
}

/// Posts a message to a ticket (`POST /tickets/{key}/messages`).
///
/// A client user posts a public message, sent at once. A client message on a `waiting_client` or `resolved` ticket moves it to
/// `in_progress`. A client cannot post on a `closed` or `rejected` ticket: `conflict`. Whoever works tickets posts an internal note
/// or a public draft, and a public reply sent at once when [`may_publish`] says so. A public reply may offer a solution (docs/solutions.md): once it is sent, the ticket is
/// `waiting_client`, and on a closed or rejected ticket it is `conflict`. The first public reply sent by staff sets `first_response_at`. A message that is
/// sent makes the ticket's `updated_at` move; an internal note and a draft do not, because a client can see that timestamp.
pub async fn add(
    db: &PgPool,
    actor: &Actor,
    raw_key: &str,
    input: CreateTicketMessage,
    now: DateTime<Utc>,
) -> Result<MessageAnswer, AppError> {
    let mut tx = db.begin().await?;
    let ticket = tickets::lock_visible(&mut tx, actor, raw_key).await?;
    let staff = actor.kind == UserKind::Staff;
    if staff {
        actor.require(Permission::TicketsWork)?;
    }
    if !staff && (input.visibility.is_some() || input.draft.is_some() || input.solution.is_some()) {
        return Err(AppError::Forbidden);
    }
    let (visibility, draft) = if staff {
        let visibility = input
            .visibility
            .ok_or_else(|| AppError::field("visibility", "Choose public or internal."))?;
        let publishes = may_publish(&mut tx, actor, &ticket).await?;
        // A public reply that names no choice is sent when the caller may publish, and is a draft otherwise (docs/agents.md).
        let draft = input
            .draft
            .unwrap_or(visibility == MessageVisibility::Public && !publishes);
        if draft && visibility == MessageVisibility::Internal {
            return Err(AppError::field(
                "draft",
                "Only a public reply can be a draft.",
            ));
        }
        if visibility == MessageVisibility::Public && !draft && !publishes {
            let refusal = if actor.can(Permission::TicketsReply) {
                NOT_PUBLISHER_MESSAGE
            } else {
                NO_REPLY_MESSAGE
            };
            return Err(AppError::field("draft", refusal));
        }
        (visibility, draft)
    } else {
        (MessageVisibility::Public, false)
    };
    if input.solution.is_some() && visibility == MessageVisibility::Internal {
        return Err(AppError::field(
            "solution",
            "Only a public reply can offer a solution.",
        ));
    }
    let solution = input.solution.map(NewSolution::checked).transpose()?;
    let body = validation::message_body(&input.body)?;
    // A public message that an AI model writes names only this client's tickets and projects (milestone M3, security review).
    if tickets::ai_facing(actor) && visibility == MessageVisibility::Public {
        tickets::ensure_no_other_client_reference(&mut tx, ticket.client_id, &body).await?;
        if let Some(solution) = &solution {
            let named = format!(
                "{} {}",
                solution.version,
                solution.test_url.as_deref().unwrap_or_default()
            );
            tickets::ensure_no_other_client_reference(&mut tx, ticket.client_id, &named).await?;
        }
    }
    if !staff && ticket.status.is_closed() {
        return Err(AppError::Conflict(
            "This ticket is closed, so it takes no new messages.".to_owned(),
        ));
    }

    let id = Uuid::now_v7();
    let sent = !draft;
    let state = if draft {
        MessageState::Draft
    } else {
        MessageState::Sent
    };
    let drafted_via = if draft {
        DraftedVia::of(actor.via)
    } else {
        None
    };
    sqlx::query(
        "INSERT INTO ticket_messages (id, ticket_id, author_id, body, visibility, state, drafted_via, sent_by, sent_at, \
                                      created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $10)",
    )
    .bind(id)
    .bind(ticket.id)
    .bind(actor.user_id)
    .bind(&body)
    .bind(visibility)
    .bind(state)
    .bind(drafted_via)
    .bind(sent.then_some(actor.user_id))
    .bind(sent.then_some(now))
    .bind(now)
    .execute(&mut *tx)
    .await?;

    if let Some(solution) = &solution {
        ticket_solutions::insert(&mut tx, id, solution).await?;
    }

    let public_sent = sent && visibility == MessageVisibility::Public;
    let status = if !staff
        && matches!(
            ticket.status,
            TicketStatus::WaitingClient | TicketStatus::Resolved
        ) {
        TicketStatus::InProgress
    } else if public_sent && solution.is_some() {
        ticket_solutions::status_when_offered(ticket.status)?
    } else {
        ticket.status
    };
    let stamps = stamps_after(
        ticket.status,
        status,
        StatusStamps {
            resolved_at: ticket.resolved_at,
            closed_at: ticket.closed_at,
        },
        now,
    );
    let first_response_at = if staff && public_sent {
        ticket.first_response_at.or(Some(now))
    } else {
        ticket.first_response_at
    };
    let updated_at = if public_sent { now } else { ticket.updated_at };
    sqlx::query(
        "UPDATE tickets SET status = $2, resolved_at = $3, closed_at = $4, first_response_at = $5, updated_at = $6 \
         WHERE id = $1",
    )
    .bind(ticket.id)
    .bind(status)
    .bind(stamps.resolved_at)
    .bind(stamps.closed_at)
    .bind(first_response_at)
    .bind(updated_at)
    .execute(&mut *tx)
    .await?;

    let key = key_of(ticket.number);
    if status != ticket.status {
        let mut changes = Changes::default();
        changes.record("status", json!(ticket.status), json!(status));
        let mut data = changes.into_data();
        data["key"] = json!(key);
        record(&mut tx, actor, ticket.id, "ticket.updated", data, now).await?;
    }
    if draft {
        record(
            &mut tx,
            actor,
            ticket.id,
            "ticket.draft_created",
            json!({ "key": key, "message_id": id, "drafted_via": drafted_via }),
            now,
        )
        .await?;
    } else {
        record(
            &mut tx,
            actor,
            ticket.id,
            "ticket.message_added",
            json!({ "key": key, "message_id": id, "visibility": visibility }),
            now,
        )
        .await?;
    }

    let answer = if staff {
        MessageAnswer::Staff(staff_message(&mut tx, id).await?)
    } else {
        MessageAnswer::Client(client_message(&mut tx, id).await?)
    };
    tx.commit().await?;
    Ok(answer)
}

/// Edits the text of a draft (`PATCH /tickets/{key}/messages/{id}`). Whoever works tickets. A message that is already sent is `conflict`.
/// Writing the draft leaves a client-visible timestamp alone, and writes no activity row, as the activity list has none
/// for an edit.
pub async fn edit_draft(
    db: &PgPool,
    actor: &Actor,
    raw_key: &str,
    message_id: Uuid,
    input: UpdateTicketMessage,
    now: DateTime<Utc>,
) -> Result<TicketMessageDto, AppError> {
    let mut tx = db.begin().await?;
    let ticket = tickets::lock_visible(&mut tx, actor, raw_key).await?;
    actor.require(Permission::TicketsWork)?;
    let state = state_of(&mut tx, ticket.id, message_id).await?;
    let body = validation::message_body(&input.body)?;
    // A draft is public, so a draft that an AI model writes names only this client's tickets and projects (security review).
    if tickets::ai_facing(actor) {
        tickets::ensure_no_other_client_reference(&mut tx, ticket.client_id, &body).await?;
    }
    if state != MessageState::Draft {
        return Err(AppError::Conflict("Only a draft can be edited.".to_owned()));
    }
    sqlx::query("UPDATE ticket_messages SET body = $2, updated_at = $3 WHERE id = $1")
        .bind(message_id)
        .bind(&body)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    let message = staff_message(&mut tx, message_id).await?;
    tx.commit().await?;
    Ok(message)
}

/// Sends a draft (`POST /tickets/{key}/messages/{id}/send`). Whoever may publish ([`may_publish`]). A draft that offers a solution moves the ticket to
/// `waiting_client`, as one sent at once does. It stamps `sent_by` and `sent_at`, and the first
/// public reply sent by staff sets `first_response_at`. A message that is not a draft is `conflict`.
pub async fn send_draft(
    db: &PgPool,
    actor: &Actor,
    raw_key: &str,
    message_id: Uuid,
    now: DateTime<Utc>,
) -> Result<TicketMessageDto, AppError> {
    let mut tx = db.begin().await?;
    let ticket = tickets::lock_visible(&mut tx, actor, raw_key).await?;
    actor.require(Permission::TicketsWork)?;
    if !may_publish(&mut tx, actor, &ticket).await? {
        return Err(AppError::Forbidden);
    }
    if state_of(&mut tx, ticket.id, message_id).await? != MessageState::Draft {
        return Err(AppError::Conflict("Only a draft can be sent.".to_owned()));
    }
    sqlx::query(
        "UPDATE ticket_messages SET state = 'sent', sent_by = $2, sent_at = $3, updated_at = $3 WHERE id = $1",
    )
    .bind(message_id)
    .bind(actor.user_id)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    let status = if ticket_solutions::offers(&mut tx, message_id).await? {
        ticket_solutions::status_when_offered(ticket.status)?
    } else {
        ticket.status
    };
    ticket_solutions::move_ticket(&mut tx, actor, &ticket, status, now).await?;
    sqlx::query(
        "UPDATE tickets SET first_response_at = COALESCE(first_response_at, $2) WHERE id = $1",
    )
    .bind(ticket.id)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    record(
        &mut tx,
        actor,
        ticket.id,
        "ticket.draft_sent",
        json!({ "key": key_of(ticket.number), "message_id": message_id }),
        now,
    )
    .await?;
    let message = staff_message(&mut tx, message_id).await?;
    tx.commit().await?;
    Ok(message)
}

/// Discards a draft (`DELETE /tickets/{key}/messages/{id}`). Whoever works tickets. The attachments of the draft go with it: their rows are
/// deleted first, because the foreign key would otherwise leave them on the ticket, where clients see them, and their files are
/// removed after the commit (milestone M3-B). A message that is not a draft is `conflict`.
pub async fn discard_draft(
    db: &PgPool,
    data_dir: &Path,
    actor: &Actor,
    raw_key: &str,
    message_id: Uuid,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    let mut tx = db.begin().await?;
    let ticket = tickets::lock_visible(&mut tx, actor, raw_key).await?;
    actor.require(Permission::TicketsWork)?;
    if state_of(&mut tx, ticket.id, message_id).await? != MessageState::Draft {
        return Err(AppError::Conflict(
            "Only a draft can be discarded.".to_owned(),
        ));
    }
    let files: Vec<String> =
        sqlx::query_scalar("DELETE FROM attachments WHERE message_id = $1 RETURNING storage_key")
            .bind(message_id)
            .fetch_all(&mut *tx)
            .await?;
    sqlx::query("DELETE FROM ticket_messages WHERE id = $1")
        .bind(message_id)
        .execute(&mut *tx)
        .await?;
    record(
        &mut tx,
        actor,
        ticket.id,
        "ticket.draft_discarded",
        json!({ "key": key_of(ticket.number), "message_id": message_id }),
        now,
    )
    .await?;
    tx.commit().await?;
    // The rows are gone for good now, so their files go too (milestone M3-B).
    attachments::remove_stored(data_dir, &files).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draft_records_the_channel_of_its_request() {
        assert_eq!(DraftedVia::of(Via::Web), Some(DraftedVia::Web));
        assert_eq!(DraftedVia::of(Via::Desktop), Some(DraftedVia::Desktop));
        assert_eq!(DraftedVia::of(Via::Api), Some(DraftedVia::Api));
        assert_eq!(DraftedVia::of(Via::Mcp), Some(DraftedVia::Mcp));
        assert_eq!(DraftedVia::of(Via::Assistant), None);
        assert_eq!(DraftedVia::of(Via::System), None);
    }
}
