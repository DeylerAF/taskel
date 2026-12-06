//! The conversations of the ticket assistant (milestone M6-A, docs/milestones/M6-assistant.md, "Rules of the assistant" and the session
//! endpoints). A session belongs to one client user: nobody else can read it or write to it, and the answer for another user is
//! `not_found`. This module reads a session, builds its visible transcript, and links a session to the ticket made from it. The
//! exchange with the model is in `domain::assistant_exchange`.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{PgConnection, PgPool, types::Json};
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    actor::Actor,
    domain::{assistant_draft::AssistantDraft, model_connections::ModelProvider, tickets},
    error::AppError,
};

/// A session unused for this long is closed: it takes no message and makes no ticket (milestone M6-A).
pub fn idle_limit() -> Duration {
    Duration::hours(24)
}

/// Most transcript items one answer holds. The newest ones are kept, and the answer says that it cut the rest (SPEC, bounded answers).
pub const TRANSCRIPT_ITEMS: usize = 200;

/// Where a session stands. `closed` is not stored: an open session unused for [`idle_limit`] reads as closed (see
/// [`effective_status`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum AssistantSessionStatus {
    Open,
    Submitted,
    Closed,
}

/// Whose text a transcript item holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum TranscriptRole {
    User,
    Assistant,
}

/// One visible message of a session: the user's own text or the text of an assistant turn. Reasoning, tool blocks and the context
/// that the application adds to a user's message are never part of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TranscriptItem {
    pub id: Uuid,
    pub role: TranscriptRole,
    pub text: String,
}

/// One conversation as the app restores it: its draft, its visible transcript and the limits it has used.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AssistantSessionDto {
    pub id: Uuid,
    pub status: AssistantSessionStatus,
    pub draft: AssistantDraft,
    /// The provider the conversation answers with: fixed when it opened, whatever the settings say now (milestone M6-S).
    pub provider: ModelProvider,
    /// Whether the conversation's model trains on the content it receives. The chat's notice follows it, not the settings
    /// (milestone M6, security review).
    pub trains_on_content: bool,
    /// The newest [`TRANSCRIPT_ITEMS`] visible messages, oldest first.
    pub transcript: Vec<TranscriptItem>,
    pub transcript_truncated: bool,
    /// The user's messages that the session has stored.
    pub user_messages: i64,
    pub max_turns: i64,
    /// The key of the ticket made from the session, such as TK-1001.
    pub ticket_key: Option<String>,
}

/// One session row, as it is stored.
#[derive(Debug, sqlx::FromRow)]
pub struct SessionRow {
    pub id: Uuid,
    pub user_id: Uuid,
    pub client_id: Uuid,
    pub status: AssistantSessionStatus,
    pub draft: Json<AssistantDraft>,
    pub connection_id: Option<Uuid>,
    pub provider: ModelProvider,
    pub model: String,
    pub language: String,
    pub user_messages: i32,
    pub ticket_id: Option<Uuid>,
    pub updated_at: DateTime<Utc>,
}

/// The session of `user_id` with `id`, locked for the rest of the transaction when `lock` is set. A session of another user, and an
/// unknown id, are both `not_found`.
pub async fn owned(
    conn: &mut PgConnection,
    user_id: Uuid,
    id: Uuid,
    lock: bool,
) -> Result<SessionRow, AppError> {
    let row = if lock {
        sqlx::query_as::<_, SessionRow>(
            "SELECT id, user_id, client_id, status, draft, connection_id, provider, model, language, user_messages, ticket_id, \
             updated_at FROM assistant_sessions WHERE id = $1 AND user_id = $2 FOR UPDATE",
        )
        .bind(id)
        .bind(user_id)
        .fetch_optional(&mut *conn)
        .await?
    } else {
        sqlx::query_as::<_, SessionRow>(
            "SELECT id, user_id, client_id, status, draft, connection_id, provider, model, language, user_messages, ticket_id, \
             updated_at FROM assistant_sessions WHERE id = $1 AND user_id = $2",
        )
        .bind(id)
        .bind(user_id)
        .fetch_optional(&mut *conn)
        .await?
    };
    row.ok_or(AppError::NotFound)
}

/// The status a session shows at `now`: an open session unused for [`idle_limit`] is closed. A submitted session stays submitted.
pub fn effective_status(row: &SessionRow, now: DateTime<Utc>) -> AssistantSessionStatus {
    match row.status {
        AssistantSessionStatus::Open if is_idle(row.updated_at, now) => {
            AssistantSessionStatus::Closed
        }
        other => other,
    }
}

/// True when a session last used at `updated_at` is idle at `now`.
pub fn is_idle(updated_at: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    now - updated_at > idle_limit()
}

/// The visible message that a stored message of `role` holds, if it holds any text the user or the app should see.
///
/// A user's message holds the context or a note of the application first and the user's own text last, so the user's text is its
/// last text block. An assistant turn shows its text blocks; its tool blocks and its reasoning are never shown. A tool result holds no
/// text the user sees, and yields nothing.
pub fn visible(id: Uuid, role: &str, content: &Value) -> Option<TranscriptItem> {
    let blocks = content.as_array()?;
    let (role, text) = match role {
        "user" => {
            let last = blocks.iter().rev().find_map(text_block)?;
            (TranscriptRole::User, last.to_owned())
        }
        "assistant" => {
            let texts: Vec<&str> = blocks.iter().filter_map(text_block).collect();
            (TranscriptRole::Assistant, texts.join("\n\n"))
        }
        _ => return None,
    };
    if text.trim().is_empty() {
        return None;
    }
    Some(TranscriptItem { id, role, text })
}

/// The text of a text block, read by its type.
pub fn text_block(block: &Value) -> Option<&str> {
    if block.get("type").and_then(Value::as_str) != Some("text") {
        return None;
    }
    block.get("text").and_then(Value::as_str)
}

/// The session as the app restores it: the draft, the newest visible messages, the turns used and the ticket made from it.
pub async fn dto(
    conn: &mut PgConnection,
    row: &SessionRow,
    max_turns: i64,
    now: DateTime<Utc>,
) -> Result<AssistantSessionDto, AppError> {
    let stored: Vec<(Uuid, String, Json<Value>)> = sqlx::query_as(
        "SELECT id, role, content FROM assistant_messages WHERE session_id = $1 ORDER BY seq",
    )
    .bind(row.id)
    .fetch_all(&mut *conn)
    .await?;
    let mut transcript: Vec<TranscriptItem> = stored
        .iter()
        .filter_map(|(id, role, content)| visible(*id, role, &content.0))
        .collect();
    let transcript_truncated = transcript.len() > TRANSCRIPT_ITEMS;
    if transcript_truncated {
        let cut = transcript.len() - TRANSCRIPT_ITEMS;
        transcript.drain(..cut);
    }
    let ticket_key = match row.ticket_id {
        Some(ticket) => {
            let number: Option<i32> =
                sqlx::query_scalar("SELECT number FROM tickets WHERE id = $1")
                    .bind(ticket)
                    .fetch_optional(&mut *conn)
                    .await?;
            number.map(tickets::key_of)
        }
        None => None,
    };
    Ok(AssistantSessionDto {
        id: row.id,
        status: effective_status(row, now),
        draft: row.draft.0.clone(),
        provider: row.provider,
        trains_on_content: row.provider.trains_on_content(&row.model),
        transcript,
        transcript_truncated,
        user_messages: i64::from(row.user_messages),
        max_turns,
        ticket_key,
    })
}

/// `GET /assistant/sessions/{id}`: a client user's own session. Staff hold no session, so they get `not_found` as well.
pub async fn read(
    db: &PgPool,
    actor: &Actor,
    id: Uuid,
    max_turns: i64,
    now: DateTime<Utc>,
) -> Result<AssistantSessionDto, AppError> {
    actor.require_session()?;
    let mut conn = db.acquire().await?;
    let row = owned(&mut conn, actor.user_id, id, false).await?;
    dto(&mut conn, &row, max_turns, now).await
}

/// Locks the session of `actor` that a ticket is made from, and checks that it may still make one: the session is the caller's own
/// (`not_found`), open (`conflict` when it already made a ticket or is closed). The lock lasts until the ticket's transaction ends, so
/// two tickets cannot be made from one session.
pub async fn lock_for_ticket(
    conn: &mut PgConnection,
    actor: &Actor,
    id: Uuid,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    let row = owned(conn, actor.user_id, id, true).await?;
    match effective_status(&row, now) {
        AssistantSessionStatus::Open => Ok(()),
        AssistantSessionStatus::Submitted => Err(AppError::Conflict(
            "This conversation already made a ticket.".to_owned(),
        )),
        AssistantSessionStatus::Closed => Err(AppError::Conflict(
            "This conversation is closed.".to_owned(),
        )),
    }
}

/// Links a session to the ticket made from it, in the ticket's transaction (milestone M6-A: "the session becomes `submitted`").
pub async fn mark_submitted(
    conn: &mut PgConnection,
    id: Uuid,
    ticket_id: Uuid,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    sqlx::query(
        "UPDATE assistant_sessions SET status = 'submitted', ticket_id = $2, updated_at = $3 WHERE id = $1",
    )
    .bind(id)
    .bind(ticket_id)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_user_message_shows_its_own_text_and_not_the_context_before_it() {
        let content = json!([
            { "type": "text", "text": "Context from the application: Today: 2026-11-14." },
            { "type": "text", "text": "The export fails." }
        ]);
        let item = visible(Uuid::nil(), "user", &content).expect("a visible message");
        assert_eq!(item.role, TranscriptRole::User);
        assert_eq!(item.text, "The export fails.");
    }

    #[test]
    fn an_assistant_turn_shows_its_text_and_no_tool_or_reasoning_block() {
        let content = json!([
            { "type": "thinking", "thinking": "private", "signature": "s" },
            { "type": "text", "text": "Which browser?" },
            { "type": "tool_use", "id": "t", "name": "update_ticket_draft", "input": {} }
        ]);
        let item = visible(Uuid::nil(), "assistant", &content).expect("a visible message");
        assert_eq!(item.role, TranscriptRole::Assistant);
        assert_eq!(item.text, "Which browser?");

        let tool_only = json!([{ "type": "tool_use", "id": "t", "name": "x", "input": {} }]);
        assert!(
            visible(Uuid::nil(), "assistant", &tool_only).is_none(),
            "a turn of tool calls shows nothing"
        );
    }

    #[test]
    fn a_tool_result_shows_nothing() {
        let content = json!([{ "type": "tool_result", "tool_use_id": "t", "content": "{}" }]);
        assert!(visible(Uuid::nil(), "user", &content).is_none());
    }

    #[test]
    fn an_open_session_unused_for_a_day_reads_as_closed() {
        let now = Utc::now();
        assert!(!is_idle(now - Duration::hours(23), now));
        assert!(is_idle(now - Duration::hours(25), now));
    }
}
