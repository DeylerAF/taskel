//! The time tools: the caller's timer, manual entries, lists of entries with their total, and the changes of an entry. The
//! titles of the tasks and the notes are written by staff, so they come back fenced under `user_content` (see `reply::fence`).

use axum::http::request::Parts;
use chrono::Utc;
use rmcp::{
    handler::server::{tool::Extension, wrapper::Parameters},
    model::CallToolResult,
    tool, tool_router,
};
use serde_json::{Value, json};
use sqlx::PgPool;

use super::{caller, date};
use crate::{
    actor::Actor,
    domain::time::{
        self, CreateTimeEntry, EntryFilter, OwnerFilter, StartTimer, StopTimer, TimeEntryDto,
        UpdateTimeEntry,
    },
    error::AppError,
    mcp::{
        input::{
            DeleteTimeEntryArgs, ListTimeEntriesArgs, LogTimeArgs, StartTimerArgs, StopTimerArgs,
            UpdateTimeEntryArgs,
        },
        reply::{self, Paging},
        server::TaskelMcp,
    },
};

/// The text fields of an entry: the title of its task and its note, both written by staff.
const ENTRY_TEXT: &[&str] = &["task_title", "note"];

/// An entry as a tool answers it, with its text fenced. The timer answer of `get_me` uses it too.
pub(super) fn entry_value(entry: &TimeEntryDto) -> Result<Value, AppError> {
    reply::fenced(entry, ENTRY_TEXT)
}

#[tool_router(router = time_router, vis = "pub(crate)")]
impl TaskelMcp {
    #[tool(
        description = "Starts the caller's timer on a task. A timer that already runs makes the call a conflict, unless \
                       stop_running is true, which stops it first. It answers with the new entry.",
        annotations(
            title = "Start timer",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn start_timer(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<StartTimerArgs>,
    ) -> CallToolResult {
        reply::outcome(match caller(&parts) {
            Ok(caller) => start_answer(&self.state.db, &caller, args).await,
            Err(error) => Err(error),
        })
    }

    #[tool(
        description = "Stops the caller's running timer and answers with the finished entry. A note sent here replaces the \
                       note of the entry.",
        annotations(
            title = "Stop timer",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn stop_timer(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<StopTimerArgs>,
    ) -> CallToolResult {
        reply::outcome(match caller(&parts) {
            Ok(caller) => stop_answer(&self.state.db, &caller, args).await,
            Err(error) => Err(error),
        })
    }

    #[tool(
        description = "Logs time that was worked, as a finished entry on a task: a work date from 2000 to 2100, a length in \
                       minutes, an optional local start time, and a note. It answers with the new entry.",
        annotations(
            title = "Log time",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn log_time(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<LogTimeArgs>,
    ) -> CallToolResult {
        reply::outcome(match caller(&parts) {
            Ok(caller) => log_answer(&self.state.db, &caller, args).await,
            Err(error) => Err(error),
        })
    }

    #[tool(
        description = "Time entries by work date, person, project and task, newest first, with the total of the finished \
                       entries of the whole filter (total_minutes).",
        annotations(
            title = "List time entries",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn list_time_entries(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<ListTimeEntriesArgs>,
    ) -> CallToolResult {
        reply::outcome(match caller(&parts) {
            Ok(caller) => list_answer(&self.state.db, &caller, args).await,
            Err(error) => Err(error),
        })
    }

    #[tool(
        description = "Changes an entry that is sent: task, date, length, start time, note and billable. A running timer takes \
                       only the task, the note and billable. An entry of another team member needs confirm_other_user set to \
                       true; without it the call is refused and the error names the owner.",
        annotations(
            title = "Update time entry",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn update_time_entry(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<UpdateTimeEntryArgs>,
    ) -> CallToolResult {
        reply::outcome(match caller(&parts) {
            Ok(caller) => update_answer(&self.state.db, &caller, args).await,
            Err(error) => Err(error),
        })
    }

    #[tool(
        description = "Deletes a time entry. The entry leaves every list and total and stays in the activity log. Deleting a \
                       running timer discards it. An entry of another team member needs confirm_other_user set to true; without \
                       it the call is refused and the error names the owner.",
        annotations(
            title = "Delete time entry",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn delete_time_entry(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<DeleteTimeEntryArgs>,
    ) -> CallToolResult {
        reply::outcome(match caller(&parts) {
            Ok(caller) => delete_answer(&self.state.db, &caller, args).await,
            Err(error) => Err(error),
        })
    }
}

async fn start_answer(
    db: &PgPool,
    caller: &Actor,
    args: StartTimerArgs,
) -> Result<Value, AppError> {
    let input = StartTimer {
        task: args.task,
        note: args.note,
        stop_running: args.stop_running,
    };
    let entry = time::start(db, caller, input, Utc::now()).await?;
    entry_value(&entry)
}

async fn stop_answer(db: &PgPool, caller: &Actor, args: StopTimerArgs) -> Result<Value, AppError> {
    let entry = time::stop(db, caller, StopTimer { note: args.note }, Utc::now()).await?;
    entry_value(&entry)
}

async fn log_answer(db: &PgPool, caller: &Actor, args: LogTimeArgs) -> Result<Value, AppError> {
    let input = CreateTimeEntry {
        task: args.task,
        date: date("date", &args.date)?,
        minutes: args.minutes,
        start_time: args.start_time,
        note: args.note,
        billable: args.billable,
        user_id: None,
    };
    let entry = time::log(db, caller, input, Utc::now()).await?;
    entry_value(&entry)
}

async fn list_answer(
    db: &PgPool,
    caller: &Actor,
    args: ListTimeEntriesArgs,
) -> Result<Value, AppError> {
    let paging = Paging::new(args.limit, args.offset)?;
    let filter = EntryFilter {
        owner: args
            .user_id
            .as_deref()
            .map(OwnerFilter::parse)
            .transpose()?
            .unwrap_or_default(),
        project: args.project,
        task: args.task,
        from: args
            .from
            .as_deref()
            .map(|raw| date("from", raw))
            .transpose()?,
        to: args.to.as_deref().map(|raw| date("to", raw)).transpose()?,
    };
    let list = time::list(db, caller, filter, paging.page()).await?;
    let items: Vec<Value> = list
        .items
        .iter()
        .map(entry_value)
        .collect::<Result<_, _>>()?;
    let mut answer = paging.answer(&items, list.total);
    answer["total_minutes"] = json!(list.total_minutes);
    Ok(answer)
}

async fn update_answer(
    db: &PgPool,
    caller: &Actor,
    args: UpdateTimeEntryArgs,
) -> Result<Value, AppError> {
    time::ensure_other_owner_confirmed(db, caller, &args.id, args.confirm_other_user).await?;
    let input = UpdateTimeEntry {
        task: args.task,
        date: args
            .date
            .as_deref()
            .map(|raw| date("date", raw))
            .transpose()?,
        minutes: args.minutes,
        start_time: args.start_time,
        note: args.note,
        billable: args.billable,
    };
    let entry = time::update(db, caller, &args.id, input, Utc::now()).await?;
    entry_value(&entry)
}

async fn delete_answer(
    db: &PgPool,
    caller: &Actor,
    args: DeleteTimeEntryArgs,
) -> Result<Value, AppError> {
    time::ensure_other_owner_confirmed(db, caller, &args.id, args.confirm_other_user).await?;
    time::delete(db, caller, &args.id, Utc::now()).await?;
    Ok(json!({ "deleted": true, "id": args.id }))
}
