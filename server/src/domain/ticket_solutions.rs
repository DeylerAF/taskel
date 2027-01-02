//! Solutions (docs/solutions.md): a public reply may offer a version to try, and the client answers it with "it works" or "it is
//! still wrong". The answer names the message that offered the version, so nobody accepts one version by answering another. A
//! comment is never an answer.

use chrono::{DateTime, Utc};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{AssertSqlSafe, PgConnection, PgPool, types::Json};
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    actor::Actor,
    domain::{
        access::Permission,
        activity::{self, Changes, Entry},
        agents::AgentReleases,
        common::{UserKind, UserRole},
        ticket_messages::{self, MessageState, MessageVisibility, NewMessage},
        tickets::{self, CurrentTicket, StatusStamps, TicketAnswer, TicketStatus, key_of},
        validation,
    },
    error::AppError,
};

/// Longest version, in characters (the CHECK of `ticket_solutions`).
const VERSION_MAX_CHARS: usize = 64;

/// Longest address of a test environment, in characters.
const TEST_URL_MAX_CHARS: usize = 500;

/// What the client said of a solution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum SolutionVerdict {
    /// It works.
    Accepted,
    /// It is still wrong.
    Rejected,
}

/// Whether the version that a client accepted may be released.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum SolutionRelease {
    /// Now.
    Authorized,
    /// Once a person with `releases_authorize` authorizes it.
    Waiting,
    /// Never by the agent that offered it: a person releases it.
    Never,
}

/// A solution, as staff and the client see it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SolutionDto {
    /// The public reply that offers it.
    pub message_id: Uuid,
    pub version: String,
    /// Where the client can try it.
    pub test_url: Option<String>,
    /// The client's answer; empty while it waits for one.
    pub verdict: Option<SolutionVerdict>,
    pub answered_by_name: Option<String>,
    pub answered_at: Option<DateTime<Utc>>,
    /// Empty until the client accepts it, and always for a client user: how the team releases is its own business.
    pub release: Option<SolutionRelease>,
    /// Who authorized the release of a version that waited for it.
    pub authorized_by_name: Option<String>,
}

impl SolutionDto {
    /// The solution as a client user reads it.
    pub fn for_client(self) -> Self {
        Self {
            release: None,
            authorized_by_name: None,
            ..self
        }
    }
}

/// The part of `POST /tickets/{key}/messages` that makes a public reply a solution. Unknown fields are refused.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct NewSolution {
    /// What the client will try: a commit, a tag or a release.
    pub version: String,
    #[ts(optional = nullable)]
    pub test_url: Option<String>,
}

/// Body of `POST /tickets/{key}/solutions/{message_id}/answer`. Unknown fields are refused.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct AnswerSolution {
    pub verdict: SolutionVerdict,
    /// What is still wrong. Required for `rejected`, and refused for `accepted`.
    #[ts(optional = nullable)]
    pub body: Option<String>,
}

/// The columns of a [`SolutionDto`] as one JSON value, and null for a message that offers none. It needs the joins of [`JOINS`].
pub const SOLUTION_JSON: &str = "CASE WHEN so.message_id IS NULL THEN NULL ELSE jsonb_build_object(\
     'message_id', so.message_id, 'version', so.version, 'test_url', so.test_url, 'verdict', so.verdict, \
     'answered_by_name', sa.name, 'answered_at', so.answered_at, 'release', so.release, \
     'authorized_by_name', sr.name) END";

/// The solution of the message `m`, the person who answered it and the one who authorized its release.
pub const JOINS: &str = "LEFT JOIN ticket_solutions so ON so.message_id = m.id LEFT JOIN users sa ON sa.id = so.answered_by \
     LEFT JOIN users sr ON sr.id = so.authorized_by";

impl NewSolution {
    /// The solution with its texts checked and trimmed.
    pub fn checked(self) -> Result<Self, AppError> {
        let version = self.version.trim();
        let plain = |ch: char| ch.is_ascii_alphanumeric() || "._+/-".contains(ch);
        if !version.starts_with(|ch: char| ch.is_ascii_alphanumeric())
            || version.len() > VERSION_MAX_CHARS
            || !version.chars().all(plain)
        {
            return Err(AppError::field(
                "version",
                "Use 1 to 64 letters, digits and . _ + / -, such as a commit or v1.4.2.",
            ));
        }
        let test_url = match self.test_url.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(raw) => Some(checked_url(raw)?),
        };
        Ok(Self {
            version: version.to_owned(),
            test_url,
        })
    }
}

/// An address a client may follow: `http` or `https`, with a host and no credentials.
fn checked_url(raw: &str) -> Result<String, AppError> {
    let refusal = || {
        AppError::field(
            "test_url",
            "Use an http or https address of at most 500 characters, without a user or a password.",
        )
    };
    let url = Url::parse(raw).map_err(|_| refusal())?;
    let allowed = matches!(url.scheme(), "http" | "https")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
        && url.as_str().chars().count() <= TEST_URL_MAX_CHARS;
    if allowed {
        Ok(url.into())
    } else {
        Err(refusal())
    }
}

/// Writes the solution of a message that was just written. The caller has checked it with [`NewSolution::checked`].
pub async fn insert(
    conn: &mut PgConnection,
    message_id: Uuid,
    solution: &NewSolution,
) -> Result<(), AppError> {
    sqlx::query("INSERT INTO ticket_solutions (message_id, version, test_url) VALUES ($1, $2, $3)")
        .bind(message_id)
        .bind(&solution.version)
        .bind(&solution.test_url)
        .execute(conn)
        .await?;
    Ok(())
}

/// True when the message offers a solution.
pub async fn offers(conn: &mut PgConnection, message_id: Uuid) -> Result<bool, AppError> {
    Ok(
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM ticket_solutions WHERE message_id = $1)")
            .bind(message_id)
            .fetch_one(conn)
            .await?,
    )
}

/// The status of a ticket after a solution is sent on it: it waits for the client. A closed or rejected ticket takes none.
pub fn status_when_offered(from: TicketStatus) -> Result<TicketStatus, AppError> {
    if from.is_closed() {
        Err(AppError::Conflict(
            "This ticket is closed. Reopen it before you offer a solution.".to_owned(),
        ))
    } else {
        Ok(TicketStatus::WaitingClient)
    }
}

/// The solution that counts now: the newest one that was sent, unless the ticket was resolved, closed or rejected after it. An
/// earlier solution, answered or not, no longer counts once a newer one is sent.
pub async fn current(
    conn: &mut PgConnection,
    ticket_id: Uuid,
) -> Result<Option<SolutionDto>, AppError> {
    let sql = format!(
        "SELECT CASE WHEN so.settled_at IS NULL THEN {SOLUTION_JSON} END \
         FROM ticket_messages m {JOINS} \
         WHERE m.ticket_id = $1 AND m.state = 'sent' AND so.message_id IS NOT NULL \
         ORDER BY m.sent_at DESC, m.id DESC LIMIT 1"
    );
    let found: Option<Option<Json<SolutionDto>>> = sqlx::query_scalar(AssertSqlSafe(sql))
        .bind(ticket_id)
        .fetch_optional(conn)
        .await?;
    Ok(found.flatten().map(|Json(solution)| solution))
}

/// Ends the round of a ticket that is resolved, closed or rejected: a ticket that is reopened needs a new solution.
pub async fn settle(
    conn: &mut PgConnection,
    ticket_id: Uuid,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    sqlx::query(
        "UPDATE ticket_solutions so SET settled_at = $2 FROM ticket_messages m \
         WHERE m.id = so.message_id AND m.ticket_id = $1 AND m.state = 'sent' AND so.settled_at IS NULL",
    )
    .bind(ticket_id)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

/// True when the caller may answer the solutions of a ticket: whoever reported it, and an administrator of its client.
pub fn may_answer(actor: &Actor, client_id: Uuid, reporter_id: Option<Uuid>) -> bool {
    actor.kind == UserKind::Client
        && actor.client_id == Some(client_id)
        && (actor.role == UserRole::ClientAdmin || reporter_id == Some(actor.user_id))
}

/// Moves a locked ticket to `status` with its timestamps, and records the change when there is one. `updated_at` moves always: the
/// callers do something the client can see.
pub async fn move_ticket(
    tx: &mut PgConnection,
    actor: &Actor,
    ticket: &CurrentTicket,
    status: TicketStatus,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    let stamps = tickets::stamps_after(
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
    if status != ticket.status {
        let mut changes = Changes::default();
        changes.record("status", json!(ticket.status), json!(status));
        let mut data = changes.into_data();
        data["key"] = json!(key_of(ticket.number));
        record(tx, actor, ticket.id, "ticket.updated", data, now).await?;
    }
    Ok(())
}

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

/// What becomes of the version that message `message_id` offers, once its client accepts it. The setting of the agent that wrote it
/// decides, as it is now; an agent that was turned off releases nothing alone. What a person offered is authorized when that person
/// may authorize releases, and waits for somebody who may otherwise.
async fn release_of(
    conn: &mut PgConnection,
    message_id: Uuid,
) -> Result<SolutionRelease, AppError> {
    let (agent, active, allowed): (Option<AgentReleases>, bool, bool) = sqlx::query_as(
        "SELECT a.agent_releases, COALESCE(a.is_active, false), COALESCE(staff_may(m.sent_by, $2), false) \
         FROM ticket_messages m LEFT JOIN users a ON a.id = m.author_id WHERE m.id = $1",
    )
    .bind(message_id)
    .bind(Permission::ReleasesAuthorize.as_str())
    .fetch_one(conn)
    .await?;
    Ok(match agent {
        Some(AgentReleases::Never) => SolutionRelease::Never,
        Some(AgentReleases::Alone) if active => SolutionRelease::Authorized,
        None if allowed => SolutionRelease::Authorized,
        _ => SolutionRelease::Waiting,
    })
}

/// A person authorizes the release of the version that message `message_id` offers
/// (`POST /tickets/{key}/solutions/{message_id}/release`), from a session and with `releases_authorize`. It is the current solution,
/// accepted and waiting for this; anything else is `conflict`.
pub async fn authorize_release(
    db: &PgPool,
    actor: &Actor,
    raw_key: &str,
    message_id: Uuid,
    now: DateTime<Utc>,
) -> Result<TicketAnswer, AppError> {
    actor.require_in_session(Permission::ReleasesAuthorize)?;
    let mut tx = db.begin().await?;
    let ticket = tickets::lock_visible(&mut tx, actor, raw_key).await?;
    let solution = current(&mut tx, ticket.id)
        .await?
        .filter(|solution| {
            solution.message_id == message_id && solution.release == Some(SolutionRelease::Waiting)
        })
        .ok_or_else(|| {
            AppError::Conflict(
                "This version does not wait for an authorization. Open the ticket again to see the current one."
                    .to_owned(),
            )
        })?;
    sqlx::query(
        "UPDATE ticket_solutions SET release = $2, authorized_by = $3, authorized_at = $4 WHERE message_id = $1",
    )
    .bind(message_id)
    .bind(SolutionRelease::Authorized)
    .bind(actor.user_id)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    let data = json!({
        "key": key_of(ticket.number), "message_id": message_id, "version": solution.version,
        "release": SolutionRelease::Authorized,
    });
    record(
        &mut tx,
        actor,
        ticket.id,
        "ticket.release_authorized",
        data,
        now,
    )
    .await?;
    let answer = tickets::view(&mut tx, actor, ticket.id).await?;
    tx.commit().await?;
    Ok(answer)
}

/// The client's answer to a solution (`POST /tickets/{key}/solutions/{message_id}/answer`).
///
/// Only whoever reported the ticket and an administrator of its client may answer (`forbidden`). The solution must be the current
/// one and have no answer yet: a newer version, an answer that somebody gave first and a ticket that ended are `conflict`. Either
/// answer moves the ticket to `in_progress`: an accepted version is still to be published, and a rejected one to be corrected.
/// What is still wrong is written as the client's message.
pub async fn answer(
    db: &PgPool,
    actor: &Actor,
    raw_key: &str,
    message_id: Uuid,
    input: AnswerSolution,
    now: DateTime<Utc>,
) -> Result<TicketAnswer, AppError> {
    let mut tx = db.begin().await?;
    let ticket = tickets::lock_visible(&mut tx, actor, raw_key).await?;
    if !may_answer(actor, ticket.client_id, ticket.reporter_id) {
        return Err(AppError::Forbidden);
    }
    let body = match (input.verdict, input.body.as_deref()) {
        (SolutionVerdict::Rejected, body) => {
            Some(validation::message_body(body.unwrap_or_default())?)
        }
        (SolutionVerdict::Accepted, None) => None,
        (SolutionVerdict::Accepted, Some(_)) => {
            return Err(AppError::field(
                "body",
                "An accepted solution takes no text. Write a comment instead.",
            ));
        }
    };
    let belongs: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM ticket_solutions so JOIN ticket_messages m ON m.id = so.message_id \
         WHERE m.id = $1 AND m.ticket_id = $2 AND m.state = 'sent')",
    )
    .bind(message_id)
    .bind(ticket.id)
    .fetch_one(&mut *tx)
    .await?;
    if !belongs {
        return Err(AppError::NotFound);
    }
    let solution = current(&mut tx, ticket.id)
        .await?
        .filter(|solution| solution.message_id == message_id && solution.verdict.is_none())
        .ok_or_else(|| {
            AppError::Conflict(
                "This version no longer waits for an answer. Open the ticket again to see the current one."
                    .to_owned(),
            )
        })?;

    let release = match input.verdict {
        SolutionVerdict::Accepted => Some(release_of(&mut tx, message_id).await?),
        SolutionVerdict::Rejected => None,
    };
    sqlx::query(
        "UPDATE ticket_solutions SET verdict = $2, answered_by = $3, answered_at = $4, release = $5 WHERE message_id = $1",
    )
    .bind(message_id)
    .bind(input.verdict)
    .bind(actor.user_id)
    .bind(now)
    .bind(release)
    .execute(&mut *tx)
    .await?;
    move_ticket(&mut tx, actor, &ticket, TicketStatus::InProgress, now).await?;
    if let Some(body) = body {
        let comment = ticket_messages::insert(
            &mut tx,
            &NewMessage {
                ticket_id: ticket.id,
                author_id: Some(actor.user_id),
                body,
                visibility: MessageVisibility::Public,
                state: MessageState::Sent,
                drafted_via: None,
                sent_by: Some(actor.user_id),
                sent_at: Some(now),
                created_at: now,
            },
        )
        .await?;
        let data = json!({ "key": key_of(ticket.number), "message_id": comment, "visibility": MessageVisibility::Public });
        record(&mut tx, actor, ticket.id, "ticket.message_added", data, now).await?;
    }
    let action = match input.verdict {
        SolutionVerdict::Accepted => "ticket.solution_accepted",
        SolutionVerdict::Rejected => "ticket.solution_rejected",
    };
    let mut data = json!({ "key": key_of(ticket.number), "message_id": message_id, "version": solution.version });
    if let Some(release) = release {
        data["release"] = json!(release);
    }
    record(&mut tx, actor, ticket.id, action, data, now).await?;
    let answer = tickets::view(&mut tx, actor, ticket.id).await?;
    tx.commit().await?;
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solution(version: &str, test_url: Option<&str>) -> Result<NewSolution, AppError> {
        NewSolution {
            version: version.to_owned(),
            test_url: test_url.map(str::to_owned),
        }
        .checked()
    }

    #[test]
    fn a_version_is_a_name_and_never_a_sentence() {
        for version in ["8ab4908", " v1.4.2 ", "release/2026-12", &"a".repeat(64)] {
            assert!(solution(version, None).is_ok(), "{version}");
        }
        for version in ["", "the new one", "-v1", "vérsion", &"a".repeat(65)] {
            assert!(solution(version, None).is_err(), "{version}");
        }
        assert_eq!(solution(" v1\n", None).expect("trimmed").version, "v1");
    }

    #[test]
    fn a_test_address_is_one_a_client_may_follow() {
        for url in ["https://test.example.com/a?b=c", "http://10.0.0.4:8080/"] {
            assert_eq!(
                solution("v1", Some(url))
                    .expect("valid")
                    .test_url
                    .as_deref(),
                Some(url)
            );
        }
        assert_eq!(solution("v1", Some("  ")).expect("valid").test_url, None);
        for url in [
            "javascript:alert(1)",
            "data:text/html,x",
            "test.example.com",
            "https://user:secret@test.example.com/",
        ] {
            assert!(solution("v1", Some(url)).is_err(), "{url}");
        }
    }
}
