//! The tools of the MCP endpoint, grouped by area. Each tool reads its arguments, calls the domain function that REST uses with
//! the caller's actor, and shapes the answer. No SQL and no permission rule lives here. The answers of the tools are the
//! domain DTOs, or compact rows of them when a list would otherwise repeat the same fields.

mod people;
mod projects;
mod reports;
mod tasks;
mod tickets;
mod time;

use axum::http::request::Parts;
use chrono::{DateTime, NaiveDate, Utc};
use uuid::Uuid;

use crate::{actor::Actor, domain::common::Clearable, error::AppError};

/// The caller of a call, as the middleware put it in the request parts. The prompts read it the same way.
pub(super) fn caller(parts: &Parts) -> Result<Actor, AppError> {
    parts
        .extensions
        .get::<Actor>()
        .cloned()
        .ok_or_else(|| AppError::Internal("the request carries no caller".to_owned()))
}

/// An ISO date (YYYY-MM-DD). Any other text is a validation error on `field`.
fn date(field: &str, raw: &str) -> Result<NaiveDate, AppError> {
    NaiveDate::parse_from_str(raw.trim(), "%Y-%m-%d")
        .map_err(|_| AppError::field(field, "Use an ISO date such as 2026-11-14."))
}

/// An instant in RFC 3339, such as 2026-11-01T00:00:00Z. Any other text is a validation error on `field`.
fn instant(field: &str, raw: &str) -> Result<DateTime<Utc>, AppError> {
    DateTime::parse_from_rfc3339(raw.trim())
        .map(|at| at.with_timezone(&Utc))
        .map_err(|_| AppError::field(field, "Use a time such as 2026-11-01T00:00:00Z."))
}

/// The id of a row, a UUID. Any other text is a validation error on `field`.
fn id(field: &str, raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw.trim())
        .map_err(|_| AppError::field(field, "Use the id from an earlier answer."))
}

/// The person a task is assigned to, as an argument names it: `me` is the caller, `none` nobody, and anything else the id
/// of a team member. `None` means nobody.
fn assignee(raw: &str, caller: &Actor) -> Result<Option<Uuid>, AppError> {
    match raw.trim() {
        "me" => Ok(Some(caller.user_id)),
        "none" => Ok(None),
        other => Uuid::parse_str(other)
            .map(Some)
            .map_err(|_| AppError::field("assignee", "Use me, none or the id of a team member.")),
    }
}

/// A field that a call sets, clears or keeps. A value sets it, the clear flag clears it, and neither keeps it. Both at
/// once is refused, so a client cannot ask for two results in one field.
fn clearable<T>(
    field: &str,
    value: Option<T>,
    clear: Option<bool>,
) -> Result<Clearable<T>, AppError> {
    match (value, clear.unwrap_or(false)) {
        (Some(_), true) => Err(AppError::field(
            field,
            "Send either a value or the clear flag for this field, not both.",
        )),
        (Some(value), false) => Ok(Clearable::Set(value)),
        (None, true) => Ok(Clearable::Clear),
        (None, false) => Ok(Clearable::Keep),
    }
}
