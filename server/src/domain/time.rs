//! Time tracking (milestone M2-B: rules Timer, Manual entries, Duration, Deleting and Activity). A time entry is one period of
//! one person's work on one task. A running timer has no end yet. A finished entry has whole minutes, and its `work_date`
//! and `timezone` freeze the day it counts for: reports group by `work_date`, so a later change of the person's time zone
//! never moves an entry to another day. Staff only: everyone reads every entry, a member writes only their own entries,
//! and an admin writes any. Each change writes its activity row in the same transaction. The HTTP handlers in `http::time`
//! are thin adapters over these functions. The clock is a parameter, so no rule depends on the moment it runs.

use std::collections::BTreeMap;

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveTime, TimeZone, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, PgConnection, PgPool};
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    actor::Actor,
    domain::{
        access::{self, Permission},
        activity::{self, Changes, Entry, logged_text},
        common::Page,
        projects,
        tasks::TaskKey,
        users, validation,
    },
    error::{AppError, unique_violation},
};

/// The SQL of the minutes of a finished entry, where `te` is the alias of `time_entries`: its length in whole minutes,
/// floored, and at least 1 (milestone M2, rule Duration). The task totals and the entries both use this one expression,
/// so they always agree.
pub const ENTRY_MINUTES_SQL: &str =
    "GREATEST(1, FLOOR(EXTRACT(EPOCH FROM (te.ended_at - te.started_at)) / 60))::bigint";

/// The start hour of a manual entry that gives no start time: 09:00.
const DEFAULT_START_HOUR: u32 = 9;

/// The years a work date may fall in (M3-0, carried over from M2): a manual entry or a move outside them is a validation
/// error on `date`, so no entry lands far in the future or the past.
const FIRST_WORK_YEAR: i32 = 2000;
const LAST_WORK_YEAR: i32 = 2100;
const WORK_YEAR_MESSAGE: &str = "Use a date from 2000 to 2100.";

const TASK_KEY_MESSAGE: &str = "Use a task key such as WEB-12.";
const CHOOSE_TASK_MESSAGE: &str = "Choose an existing task, such as WEB-12.";
const ARCHIVED_MESSAGE: &str = "This project is archived, so it takes no new time.";
const RUNNING_RECORD_MESSAGE: &str =
    "A running timer takes only the task, the note and billable. Stop it to change its time.";
const NO_TIMER_MESSAGE: &str = "No timer is running, so there is nothing to stop.";
const RUNNING_CONFLICT: &str = "A timer is already running for this person.";
const SKIPPED_TIME_MESSAGE: &str = "This local time does not exist on that day in the time zone of the entry: the clocks \
     skip it at a daylight-saving change. Choose another time or day.";

/// How a time entry was made: with the timer, or typed in as a manual entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum TimeSource {
    Timer,
    Manual,
}

/// A time entry as the API shows it. `minutes` is null while the timer runs, and `running` is then true. `timezone` is
/// the zone the entry was written in: its `work_date` is the day in that zone, and its times read best in that zone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, sqlx::FromRow)]
#[ts(export)]
pub struct TimeEntryDto {
    pub id: Uuid,
    pub task_key: String,
    pub task_title: String,
    pub project_key: String,
    pub user_id: Uuid,
    pub user_name: String,
    pub started_at: DateTime<Utc>,
    pub ended_at: Option<DateTime<Utc>>,
    pub work_date: NaiveDate,
    pub timezone: String,
    pub minutes: Option<i64>,
    pub running: bool,
    pub source: TimeSource,
    pub note: String,
    pub billable: bool,
}

/// A page of [`TimeEntryDto`]. `total` counts every entry of the filter, and `total_minutes` sums the finished entries of
/// the filter, not only those of the page. Exported to `app/src/types/api` by `scripts/gen-types.sh`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TimeEntryList {
    pub items: Vec<TimeEntryDto>,
    pub total: i64,
    pub total_minutes: i64,
}

/// Body of `POST /timer/start`. Only `task` is required. `stop_running` ends a timer that already runs.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct StartTimer {
    pub task: String,
    #[ts(optional = nullable)]
    pub note: Option<String>,
    #[ts(optional = nullable)]
    pub stop_running: Option<bool>,
}

/// Body of `POST /timer/stop`. An empty body stops the timer and keeps its note.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct StopTimer {
    #[ts(optional = nullable)]
    pub note: Option<String>,
}

/// Body of `POST /time-entries`. `date` is the local work date. `user_id` names the person the entry is for; only an admin
/// may name someone else, and the default is the caller.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct CreateTimeEntry {
    pub task: String,
    pub date: NaiveDate,
    pub minutes: i64,
    #[ts(optional = nullable)]
    pub start_time: Option<String>,
    #[ts(optional = nullable)]
    pub note: Option<String>,
    #[ts(optional = nullable)]
    pub billable: Option<bool>,
    #[ts(optional = nullable)]
    pub user_id: Option<Uuid>,
}

/// Body of `PATCH /time-entries/{id}`: any field that is sent changes. A running timer takes only `task`, `note` and
/// `billable`. Unknown fields are refused.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct UpdateTimeEntry {
    #[ts(optional = nullable)]
    pub task: Option<String>,
    #[ts(optional = nullable)]
    pub date: Option<NaiveDate>,
    #[ts(optional = nullable)]
    pub minutes: Option<i64>,
    #[ts(optional = nullable)]
    pub start_time: Option<String>,
    #[ts(optional = nullable)]
    pub note: Option<String>,
    #[ts(optional = nullable)]
    pub billable: Option<bool>,
}

/// The person that owns a time entry: the id and the name, as [`owner_of`] reads them.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct EntryOwner {
    pub user_id: Uuid,
    pub user_name: String,
}

/// Whose entries a list shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum OwnerFilter {
    /// The caller's own entries. The default.
    #[default]
    Me,
    /// Every person's entries.
    Everyone,
    /// The entries of one team member.
    User(Uuid),
}

impl OwnerFilter {
    /// Reads `user_id` as the API spells it: `me` (the default), `all`, or the id of a team member.
    pub fn parse(raw: &str) -> Result<Self, AppError> {
        match raw.trim() {
            "me" => Ok(Self::Me),
            "all" => Ok(Self::Everyone),
            other => Uuid::parse_str(other)
                .map(Self::User)
                .map_err(|_| AppError::field("user_id", "Use me, all or the id of a team member.")),
        }
    }
}

/// Filters of `GET /time-entries`. They combine with AND. `project` and `task` are keys; an unknown project matches
/// nothing, and an unknown task too. `from` and `to` bound the work date, both days included.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EntryFilter {
    pub owner: OwnerFilter,
    pub project: Option<String>,
    pub task: Option<String>,
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
}

/// An entry to insert, already checked by the caller. `ended_at` is `None` for a running timer.
#[derive(Debug, Clone, PartialEq)]
pub struct NewEntry {
    pub task_id: Uuid,
    pub user_id: Uuid,
    pub started_at: DateTime<Utc>,
    pub ended_at: Option<DateTime<Utc>>,
    pub work_date: NaiveDate,
    pub timezone: String,
    pub source: TimeSource,
    pub note: String,
    pub billable: bool,
}

/// The columns of a time entry as its readers see it, followed by `tail`. Every answer and every list is built from this
/// select, so the names, the minutes and the running flag always come out the same way.
fn entry_query(tail: &str) -> AssertSqlSafe<String> {
    AssertSqlSafe(format!(
        "SELECT te.id, p.key || '-' || t.number::text AS task_key, t.title AS task_title, p.key AS project_key, \
                te.user_id, u.name AS user_name, te.started_at, te.ended_at, te.work_date, te.timezone, \
                CASE WHEN te.ended_at IS NULL THEN NULL ELSE {ENTRY_MINUTES_SQL} END AS minutes, \
                te.ended_at IS NULL AS running, te.source, te.note, te.billable \
         FROM time_entries te \
         JOIN tasks t ON t.id = te.task_id \
         JOIN projects p ON p.id = t.project_id \
         JOIN users u ON u.id = te.user_id \
         {tail}"
    ))
}

/// The WHERE of the entry list, with one bind per filter (`$1` to `$5`). Each filter is optional: a NULL bind matches
/// every row. Deleted entries never match.
const ENTRY_FILTERS: &str = "te.deleted_at IS NULL \
     AND ($1::uuid IS NULL OR te.user_id = $1) \
     AND ($2::text IS NULL OR p.key = $2) \
     AND ($3::uuid IS NULL OR te.task_id = $3) \
     AND ($4::date IS NULL OR te.work_date >= $4) \
     AND ($5::date IS NULL OR te.work_date <= $5)";

/// The stored columns that a change reads, with the row locked until the end of the transaction, so that two changes of one
/// entry cannot overwrite each other.
#[derive(sqlx::FromRow)]
struct LockedEntry {
    task_id: Uuid,
    user_id: Uuid,
    started_at: DateTime<Utc>,
    work_date: NaiveDate,
    timezone: String,
}

/// The id named by a path. Text that is not a UUID names no entry: `not_found`.
fn entry_id(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw).map_err(|_| AppError::NotFound)
}

/// A task key from a body. A key that is not one is a validation error on `task`.
fn body_task_key(raw: &str) -> Result<TaskKey, AppError> {
    TaskKey::parse(raw).ok_or_else(|| AppError::field("task", TASK_KEY_MESSAGE))
}

/// The start of a manual entry that gives none: 09:00.
fn default_start() -> NaiveTime {
    NaiveTime::from_hms_opt(DEFAULT_START_HOUR, 0, 0).unwrap_or(NaiveTime::MIN)
}

/// A work date from a request: it must fall in 2000 to 2100 (M3-0). Any other year is a validation error on `date`.
fn ensure_work_date(date: NaiveDate) -> Result<NaiveDate, AppError> {
    if (FIRST_WORK_YEAR..=LAST_WORK_YEAR).contains(&date.year()) {
        Ok(date)
    } else {
        Err(AppError::field("date", WORK_YEAR_MESSAGE))
    }
}

/// The end of an entry that starts at `started_at` and lasts `minutes`. The sum is checked: an end outside the range of the
/// clock is a validation error on `date`, never a panic.
fn checked_end(started_at: DateTime<Utc>, minutes: i64) -> Result<DateTime<Utc>, AppError> {
    started_at
        .checked_add_signed(Duration::minutes(minutes))
        .ok_or_else(|| AppError::field("date", WORK_YEAR_MESSAGE))
}

/// Reads a stored time zone name. The database holds only valid names, so an unknown one is an internal error.
fn parse_zone(raw: &str) -> Result<Tz, AppError> {
    raw.parse::<Tz>()
        .map_err(|_| AppError::Internal(format!("stored time zone {raw:?} is unknown")))
}

/// The time zone that `user_id` has now (`users.timezone`).
async fn zone_of(conn: &mut PgConnection, user_id: Uuid) -> Result<Tz, AppError> {
    let raw: String = sqlx::query_scalar("SELECT timezone FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_one(conn)
        .await?;
    parse_zone(&raw)
}

/// The instant of `time` on `date` in `zone`. A local time that the clocks skip at a daylight-saving change has no instant,
/// so it is a validation error on `field`. A local time that happens twice (the clocks go back) takes its first instant.
pub fn instant_at(
    zone: Tz,
    date: NaiveDate,
    time: NaiveTime,
    field: &str,
) -> Result<DateTime<Utc>, AppError> {
    zone.from_local_datetime(&date.and_time(time))
        .earliest()
        .map(|local| local.with_timezone(&Utc))
        .ok_or_else(|| AppError::field(field, SKIPPED_TIME_MESSAGE))
}

/// `at` cut to whole microseconds, the precision PostgreSQL keeps.
fn micros(at: DateTime<Utc>) -> DateTime<Utc> {
    DateTime::<Utc>::from_timestamp_micros(at.timestamp_micros()).unwrap_or(at)
}

/// The SQL condition of the entries that `actor` sees: the ones of the projects `p` of its scope, its own entries included.
fn seen(actor: &Actor) -> String {
    access::sees(actor, "p.client_id", "p.id")
}

/// The id of the task `key`, and whether its project is archived. `None` when no task that `actor` sees has the key.
async fn find_task(
    conn: &mut PgConnection,
    actor: &Actor,
    key: &TaskKey,
) -> Result<Option<(Uuid, bool)>, AppError> {
    Ok(sqlx::query_as::<_, (Uuid, bool)>(AssertSqlSafe(format!(
        "SELECT t.id, p.is_archived FROM tasks t JOIN projects p ON p.id = t.project_id \
         WHERE p.key = $1 AND t.number = $2 AND {}",
        seen(actor)
    )))
    .bind(&key.project)
    .bind(key.number)
    .fetch_optional(conn)
    .await?)
}

/// The id of the task `key` and whether its project is archived, read under the row lock of the project: the lock that
/// archiving takes (`projects::update`). A time write that reads the flag and then writes waits for an archiving that is
/// under way, and then sees its result. `None` when no task that `actor` sees has the key.
async fn find_task_locked(
    conn: &mut PgConnection,
    actor: &Actor,
    key: &TaskKey,
) -> Result<Option<(Uuid, bool)>, AppError> {
    Ok(sqlx::query_as::<_, (Uuid, bool)>(AssertSqlSafe(format!(
        "SELECT t.id, p.is_archived FROM tasks t JOIN projects p ON p.id = t.project_id \
         WHERE p.key = $1 AND t.number = $2 AND {} FOR NO KEY UPDATE OF p",
        seen(actor)
    )))
    .bind(&key.project)
    .bind(key.number)
    .fetch_optional(conn)
    .await?)
}

/// The task that new time is written on. It must exist, and its project must not be archived.
async fn task_taking_time(
    conn: &mut PgConnection,
    actor: &Actor,
    key: &TaskKey,
) -> Result<Uuid, AppError> {
    let (id, archived) = find_task_locked(conn, actor, key)
        .await?
        .ok_or_else(|| AppError::field("task", CHOOSE_TASK_MESSAGE))?;
    if archived {
        Err(AppError::Conflict(ARCHIVED_MESSAGE.to_owned()))
    } else {
        Ok(id)
    }
}

/// The new entry's person must be an active staff member who sees the task, so that the entry is in their own timesheet.
async fn ensure_sees_task(
    conn: &mut PgConnection,
    user_id: Uuid,
    task_id: Uuid,
) -> Result<(), AppError> {
    let sees: Option<bool> = sqlx::query_scalar(
        "SELECT u.is_active AND staff_sees(u.id, p.client_id, p.id) \
         FROM users u, tasks t JOIN projects p ON p.id = t.project_id WHERE u.id = $1 AND t.id = $2",
    )
    .bind(user_id)
    .bind(task_id)
    .fetch_optional(conn)
    .await?;
    if sees == Some(true) {
        Ok(())
    } else {
        Err(AppError::field(
            "user_id",
            "Choose an active team member who sees this task.",
        ))
    }
}

/// Whoever works tasks writes their own time. Another person's time needs [`Permission::TimeManage`].
fn ensure_may_change(actor: &Actor, owner: Uuid) -> Result<(), AppError> {
    actor.require(if owner == actor.user_id {
        Permission::TasksWork
    } else {
        Permission::TimeManage
    })
}

/// A running timer takes no new date, start time or minutes: its time is set by stopping it.
fn ensure_running_fields(input: &UpdateTimeEntry) -> Result<(), AppError> {
    let mut refused = BTreeMap::new();
    if input.date.is_some() {
        refused.insert("date".to_owned(), RUNNING_RECORD_MESSAGE.to_owned());
    }
    if input.start_time.is_some() {
        refused.insert("start_time".to_owned(), RUNNING_RECORD_MESSAGE.to_owned());
    }
    if input.minutes.is_some() {
        refused.insert("minutes".to_owned(), RUNNING_RECORD_MESSAGE.to_owned());
    }
    if refused.is_empty() {
        Ok(())
    } else {
        Err(AppError::Validation(refused))
    }
}

/// Inserts an entry and returns its id. It writes no activity row: the caller records the change. The database refuses a
/// second running timer of one person, which is reported as a `conflict`.
pub async fn insert(
    conn: &mut PgConnection,
    new: &NewEntry,
    now: DateTime<Utc>,
) -> Result<Uuid, AppError> {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO time_entries (id, task_id, user_id, started_at, ended_at, work_date, timezone, source, note, \
                                   billable, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $11)",
    )
    .bind(id)
    .bind(new.task_id)
    .bind(new.user_id)
    .bind(new.started_at)
    .bind(new.ended_at)
    .bind(new.work_date)
    .bind(&new.timezone)
    .bind(new.source)
    .bind(&new.note)
    .bind(new.billable)
    .bind(now)
    .execute(conn)
    .await
    .map_err(|err| unique_violation(err, RUNNING_CONFLICT))?;
    Ok(id)
}

/// Reads one entry as the API shows it. `None` when no entry has the id.
async fn find_dto(conn: &mut PgConnection, id: Uuid) -> Result<Option<TimeEntryDto>, AppError> {
    Ok(
        sqlx::query_as::<_, TimeEntryDto>(entry_query("WHERE te.id = $1"))
            .bind(id)
            .fetch_optional(conn)
            .await?,
    )
}

/// The timer that `user_id` has running, if any.
async fn running_of(
    conn: &mut PgConnection,
    user_id: Uuid,
) -> Result<Option<TimeEntryDto>, AppError> {
    Ok(sqlx::query_as::<_, TimeEntryDto>(entry_query(
        "WHERE te.user_id = $1 AND te.ended_at IS NULL AND te.deleted_at IS NULL",
    ))
    .bind(user_id)
    .fetch_optional(conn)
    .await?)
}

/// The timer that `user_id` has running, locked until the end of the transaction. A delete or a second stop of that entry
/// waits for this change; a delete that committed first leaves no running timer to find, so the answer is `None`.
async fn running_locked(
    conn: &mut PgConnection,
    user_id: Uuid,
) -> Result<Option<TimeEntryDto>, AppError> {
    Ok(sqlx::query_as::<_, TimeEntryDto>(entry_query(
        "WHERE te.user_id = $1 AND te.ended_at IS NULL AND te.deleted_at IS NULL FOR NO KEY UPDATE OF te",
    ))
    .bind(user_id)
    .fetch_optional(conn)
    .await?)
}

/// Locks an entry that is not deleted. `None` when the entry does not exist, is deleted or is outside what `actor` sees.
async fn lock_entry(
    conn: &mut PgConnection,
    actor: &Actor,
    id: Uuid,
) -> Result<Option<LockedEntry>, AppError> {
    Ok(sqlx::query_as::<_, LockedEntry>(AssertSqlSafe(format!(
        "SELECT te.task_id, te.user_id, te.started_at, te.work_date, te.timezone \
         FROM time_entries te JOIN tasks t ON t.id = te.task_id JOIN projects p ON p.id = t.project_id \
         WHERE te.id = $1 AND te.deleted_at IS NULL AND {} FOR NO KEY UPDATE OF te",
        seen(actor)
    )))
    .bind(id)
    .fetch_optional(conn)
    .await?)
}

/// Writes the activity row of one change of a time entry, with the channel and the client label of the request.
async fn record(
    conn: &mut PgConnection,
    actor: &Actor,
    entry_id: Uuid,
    action: &str,
    data: Value,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    activity::record(
        conn,
        Entry {
            actor_id: Some(actor.user_id),
            via: actor.via,
            client_label: actor.client_label.as_deref(),
            entity_type: "time_entry",
            entity_id: Some(entry_id),
            action,
            data,
        },
        now,
    )
    .await
}

/// Ends the running timer `running` at `now`, and sets its note when `note` is given. The end is never at or before the
/// start: a timer stopped in the instant it started ends one microsecond later, so it still counts one minute.
async fn end_running(
    conn: &mut PgConnection,
    actor: &Actor,
    running: &TimeEntryDto,
    note: Option<&str>,
    now: DateTime<Utc>,
) -> Result<TimeEntryDto, AppError> {
    let ended_at = micros(now).max(running.started_at + Duration::microseconds(1));
    sqlx::query(
        "UPDATE time_entries SET ended_at = $2, note = COALESCE($3::text, note), updated_at = $4 WHERE id = $1",
    )
    .bind(running.id)
    .bind(ended_at)
    .bind(note)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    let stopped = find_dto(conn, running.id).await?.ok_or_else(|| {
        AppError::Internal("a timer stopped in this transaction is missing".to_owned())
    })?;
    record(
        conn,
        actor,
        stopped.id,
        "time.stopped",
        json!({ "key": stopped.task_key, "minutes": stopped.minutes }),
        now,
    )
    .await?;
    Ok(stopped)
}

/// Starts the caller's timer on a task. One timer runs per person. A second start is a `conflict` that names the task of
/// the running timer, unless `stop_running` ends that timer first, in the same transaction. The work date is the day of
/// `now` in the zone of the person, and that zone is kept with the entry.
pub async fn start(
    db: &PgPool,
    actor: &Actor,
    input: StartTimer,
    now: DateTime<Utc>,
) -> Result<TimeEntryDto, AppError> {
    actor.require(Permission::TasksWork)?;
    let key = body_task_key(&input.task)?;
    let note = validation::entry_note(input.note.as_deref().unwrap_or(""))?;
    let stop_running = input.stop_running.unwrap_or(false);

    let mut tx = db.begin().await?;
    // The row of the person is locked first, so two starts of one person run one after the other.
    users::lock_row(&mut tx, actor.user_id).await?;
    let task_id = task_taking_time(&mut tx, actor, &key).await?;
    if let Some(running) = running_locked(&mut tx, actor.user_id).await? {
        if !stop_running {
            return Err(AppError::Conflict(format!(
                "A timer is already running on {}. Stop it first, or start again with stop_running set to true.",
                running.task_key
            )));
        }
        end_running(&mut tx, actor, &running, None, now).await?;
    }
    let zone = zone_of(&mut tx, actor.user_id).await?;
    let started_at = micros(now);
    let id = insert(
        &mut tx,
        &NewEntry {
            task_id,
            user_id: actor.user_id,
            started_at,
            ended_at: None,
            work_date: started_at.with_timezone(&zone).date_naive(),
            timezone: zone.name().to_owned(),
            source: TimeSource::Timer,
            note,
            billable: true,
        },
        now,
    )
    .await?;
    let entry = find_dto(&mut tx, id).await?.ok_or_else(|| {
        AppError::Internal("a timer started in this transaction is missing".to_owned())
    })?;
    record(
        &mut tx,
        actor,
        id,
        "time.started",
        json!({ "key": entry.task_key }),
        now,
    )
    .await?;
    tx.commit().await?;
    Ok(entry)
}

/// The caller's running timer, or `None` when none runs. It shows wherever it runs, so that a person whose access changed can stop it.
pub async fn current(db: &PgPool, actor: &Actor) -> Result<Option<TimeEntryDto>, AppError> {
    actor.require_staff()?;
    let mut conn = db.acquire().await?;
    running_of(&mut conn, actor.user_id).await
}

/// The owner of a time entry of the caller's scope. Staff only. An entry that does not exist, is deleted or is outside the scope is
/// `not_found`, and another person's needs the permission to read everybody's time. The MCP tools ask this before they change or delete an entry, so that a
/// change of another person's entry is confirmed first.
pub async fn owner_of(db: &PgPool, actor: &Actor, raw_id: &str) -> Result<EntryOwner, AppError> {
    actor.require_staff()?;
    let id = entry_id(raw_id)?;
    let owner = sqlx::query_as::<_, EntryOwner>(AssertSqlSafe(format!(
        "SELECT te.user_id, u.name AS user_name FROM time_entries te JOIN users u ON u.id = te.user_id \
         JOIN tasks t ON t.id = te.task_id JOIN projects p ON p.id = t.project_id \
         WHERE te.id = $1 AND te.deleted_at IS NULL AND {}",
        seen(actor)
    )))
    .bind(id)
    .fetch_optional(db)
    .await?
    .ok_or(AppError::NotFound)?;
    if owner.user_id != actor.user_id {
        ensure_reads_everybody(actor)?;
    }
    Ok(owner)
}

/// The time of other people is read by whoever reads the reports, and by whoever corrects it.
fn ensure_reads_everybody(actor: &Actor) -> Result<(), AppError> {
    if actor.can(Permission::ReportsView) || actor.can(Permission::TimeManage) {
        Ok(())
    } else {
        Err(AppError::Forbidden)
    }
}

/// The confirmation that the MCP changes of a time entry need when the entry belongs to someone else (milestone M3-0). A change or
/// delete of another person's entry, by somebody who may make it, is refused, with a validation error on `confirm_other_user`
/// that names the owner, unless the call sends `confirmed` as true. One's own entry needs no confirmation, and somebody
/// who may not change it and asks for another person's entry is left to the change itself, which answers `forbidden` whatever the call says. The
/// owner comes from [`owner_of`], so an entry that does not exist is `not_found`.
pub async fn ensure_other_owner_confirmed(
    db: &PgPool,
    actor: &Actor,
    raw_id: &str,
    confirmed: Option<bool>,
) -> Result<(), AppError> {
    let owner = owner_of(db, actor, raw_id).await?;
    if owner.user_id == actor.user_id
        || confirmed == Some(true)
        || !actor.can(Permission::TimeManage)
    {
        return Ok(());
    }
    Err(AppError::field(
        "confirm_other_user",
        &format!(
            "This entry belongs to {}. Send confirm_other_user as true to change or delete it on their behalf.",
            owner.user_name
        ),
    ))
}

/// Stops the caller's running timer now. A note, when given, replaces the one the timer had. With no timer running this
/// is a `conflict`.
pub async fn stop(
    db: &PgPool,
    actor: &Actor,
    input: StopTimer,
    now: DateTime<Utc>,
) -> Result<TimeEntryDto, AppError> {
    actor.require_staff()?;
    let note = input
        .note
        .as_deref()
        .map(validation::entry_note)
        .transpose()?;
    let mut tx = db.begin().await?;
    users::lock_row(&mut tx, actor.user_id).await?;
    let running = running_locked(&mut tx, actor.user_id)
        .await?
        .ok_or_else(|| AppError::Conflict(NO_TIMER_MESSAGE.to_owned()))?;
    let stopped = end_running(&mut tx, actor, &running, note.as_deref(), now).await?;
    tx.commit().await?;
    Ok(stopped)
}

/// Writes a finished entry of `minutes` on `date`, starting at `start_time` (09:00 when not given), in the zone of the
/// person it is for. That is the caller, unless somebody who corrects everybody's time names another team member. The work date is `date` itself.
pub async fn log(
    db: &PgPool,
    actor: &Actor,
    input: CreateTimeEntry,
    now: DateTime<Utc>,
) -> Result<TimeEntryDto, AppError> {
    let owner = input.user_id.unwrap_or(actor.user_id);
    ensure_may_change(actor, owner)?;
    let key = body_task_key(&input.task)?;
    let minutes = validation::entry_minutes(input.minutes)?;
    let start = match input.start_time.as_deref() {
        Some(raw) => validation::time_of_day(raw)?,
        None => default_start(),
    };
    let note = validation::entry_note(input.note.as_deref().unwrap_or(""))?;
    ensure_work_date(input.date)?;

    let mut tx = db.begin().await?;
    let task_id = task_taking_time(&mut tx, actor, &key).await?;
    if owner != actor.user_id {
        ensure_sees_task(&mut tx, owner, task_id).await?;
    }
    let zone = zone_of(&mut tx, owner).await?;
    let field = if input.start_time.is_some() {
        "start_time"
    } else {
        "date"
    };
    let started_at = instant_at(zone, input.date, start, field)?;
    let ended_at = checked_end(started_at, minutes)?;
    let id = insert(
        &mut tx,
        &NewEntry {
            task_id,
            user_id: owner,
            started_at,
            ended_at: Some(ended_at),
            work_date: input.date,
            timezone: zone.name().to_owned(),
            source: TimeSource::Manual,
            note,
            billable: input.billable.unwrap_or(true),
        },
        now,
    )
    .await?;
    let entry = find_dto(&mut tx, id).await?.ok_or_else(|| {
        AppError::Internal("an entry written in this transaction is missing".to_owned())
    })?;
    record(
        &mut tx,
        actor,
        id,
        "time.logged",
        json!({ "key": entry.task_key, "minutes": entry.minutes, "work_date": entry.work_date }),
        now,
    )
    .await?;
    tx.commit().await?;
    Ok(entry)
}

/// Lists time entries, newest work date first, one page at a time, with the number of entries that match and the minutes
/// of the finished ones. Staff only, in the caller's scope. The entries of other people need the permission to read them.
pub async fn list(
    db: &PgPool,
    actor: &Actor,
    filter: EntryFilter,
    page: Page,
) -> Result<TimeEntryList, AppError> {
    actor.require_staff()?;
    if let (Some(from), Some(to)) = (filter.from, filter.to)
        && to < from
    {
        return Err(AppError::field("to", "Use a date on or after from."));
    }
    if !matches!(filter.owner, OwnerFilter::Me)
        && !matches!(filter.owner, OwnerFilter::User(id) if id == actor.user_id)
    {
        ensure_reads_everybody(actor)?;
    }
    let owner = match filter.owner {
        OwnerFilter::Me => Some(actor.user_id),
        OwnerFilter::Everyone => None,
        OwnerFilter::User(id) => Some(id),
    };
    let project = filter
        .project
        .as_deref()
        .map(normalise_filter_project)
        .transpose()?;
    let task_id = match filter.task.as_deref() {
        None => None,
        Some(raw) => {
            let key =
                TaskKey::parse(raw).ok_or_else(|| AppError::field("task", TASK_KEY_MESSAGE))?;
            let mut conn = db.acquire().await?;
            match find_task(&mut conn, actor, &key).await? {
                Some((id, _)) => Some(id),
                None => {
                    return Ok(TimeEntryList {
                        items: Vec::new(),
                        total: 0,
                        total_minutes: 0,
                    });
                }
            }
        }
    };

    let totals_sql = format!(
        "SELECT count(*)::bigint, \
                COALESCE(SUM(CASE WHEN te.ended_at IS NULL THEN 0 ELSE {ENTRY_MINUTES_SQL} END), 0)::bigint \
         FROM time_entries te JOIN tasks t ON t.id = te.task_id JOIN projects p ON p.id = t.project_id \
         WHERE {ENTRY_FILTERS} AND {seen}",
        seen = seen(actor)
    );
    let (total, total_minutes): (i64, i64) = sqlx::query_as(AssertSqlSafe(totals_sql))
        .bind(owner)
        .bind(project.as_deref())
        .bind(task_id)
        .bind(filter.from)
        .bind(filter.to)
        .fetch_one(db)
        .await?;

    let tail = format!(
        "WHERE {ENTRY_FILTERS} AND {seen} ORDER BY te.work_date DESC, te.started_at DESC, te.id DESC LIMIT $6 OFFSET $7",
        seen = seen(actor)
    );
    let items = sqlx::query_as::<_, TimeEntryDto>(entry_query(&tail))
        .bind(owner)
        .bind(project.as_deref())
        .bind(task_id)
        .bind(filter.from)
        .bind(filter.to)
        .bind(page.limit)
        .bind(page.offset)
        .fetch_all(db)
        .await?;
    Ok(TimeEntryList {
        items,
        total,
        total_minutes,
    })
}

/// A project key given as a filter: a key that breaks the rule is a validation error on `project`.
fn normalise_filter_project(raw: &str) -> Result<String, AppError> {
    projects::normalise_key(raw)
        .map_err(|_| AppError::field("project", "Use a project key such as WEB."))
}

/// Changes an entry of the caller's scope: one's own, or anybody's with [`Permission::TimeManage`]. The fields that are sent change; the rest
/// keep their value. A new date takes the zone of the person as it is now, so the entry counts for that day in that zone.
/// A new start time keeps the zone of the entry. Without a new start time, a new date keeps the time the entry showed in its
/// own zone. The end moves with the start, or with the minutes, and keeps the whole-minute length. A running timer takes only
/// the task, the note and billable. Moving an entry to a task of an archived project is a `conflict`; the other changes stay
/// allowed there. Each change writes one `time.updated` row that names the fields and their old and new values.
pub async fn update(
    db: &PgPool,
    actor: &Actor,
    raw_id: &str,
    input: UpdateTimeEntry,
    now: DateTime<Utc>,
) -> Result<TimeEntryDto, AppError> {
    actor.require_staff()?;
    let id = entry_id(raw_id)?;
    if let Some(date) = input.date {
        ensure_work_date(date)?;
    }

    let mut tx = db.begin().await?;
    let locked = lock_entry(&mut tx, actor, id)
        .await?
        .ok_or(AppError::NotFound)?;
    ensure_may_change(actor, locked.user_id)?;
    let before = find_dto(&mut tx, id).await?.ok_or(AppError::NotFound)?;

    let task = input.task.as_deref().map(body_task_key).transpose()?;
    let minutes = input.minutes.map(validation::entry_minutes).transpose()?;
    let start = input
        .start_time
        .as_deref()
        .map(validation::time_of_day)
        .transpose()?;
    let note = input
        .note
        .as_deref()
        .map(validation::entry_note)
        .transpose()?;
    if before.ended_at.is_none() {
        ensure_running_fields(&input)?;
    }

    let task_id = match task {
        None => locked.task_id,
        Some(key) => {
            let (found, archived) = find_task_locked(&mut tx, actor, &key)
                .await?
                .ok_or_else(|| AppError::field("task", CHOOSE_TASK_MESSAGE))?;
            if archived && key.to_string() != before.task_key {
                return Err(AppError::Conflict(ARCHIVED_MESSAGE.to_owned()));
            }
            if found != locked.task_id && locked.user_id != actor.user_id {
                ensure_sees_task(&mut tx, locked.user_id, found).await?;
            }
            found
        }
    };

    let stored_zone = parse_zone(&locked.timezone)?;
    let date_changed = input.date.is_some_and(|date| date != locked.work_date);
    let wall_clock_changed = date_changed || start.is_some();
    let (timezone, work_date, started_at) = if wall_clock_changed {
        let zone = if date_changed {
            zone_of(&mut tx, locked.user_id).await?
        } else {
            stored_zone
        };
        let work_date = input.date.unwrap_or(locked.work_date);
        // Without a new start time, the entry keeps the time it shows in its own zone.
        let time = start.unwrap_or_else(|| locked.started_at.with_timezone(&stored_zone).time());
        let field = if start.is_some() {
            "start_time"
        } else {
            "date"
        };
        let started_at = instant_at(zone, work_date, time, field)?;
        (zone.name().to_owned(), work_date, started_at)
    } else {
        (locked.timezone.clone(), locked.work_date, locked.started_at)
    };

    let ended_at = match before.ended_at {
        None => None,
        Some(_) if wall_clock_changed || minutes.is_some() => {
            let length = minutes.or(before.minutes).unwrap_or(1);
            Some(checked_end(started_at, length)?)
        }
        Some(ended) => Some(ended),
    };
    let note = note.unwrap_or_else(|| before.note.clone());
    let billable = input.billable.unwrap_or(before.billable);

    sqlx::query(
        "UPDATE time_entries SET task_id = $2, started_at = $3, ended_at = $4, work_date = $5, timezone = $6, \
                                 note = $7, billable = $8, updated_at = $9 \
         WHERE id = $1",
    )
    .bind(id)
    .bind(task_id)
    .bind(started_at)
    .bind(ended_at)
    .bind(work_date)
    .bind(&timezone)
    .bind(&note)
    .bind(billable)
    .bind(now)
    .execute(&mut *tx)
    .await?;

    let after = find_dto(&mut tx, id).await?.ok_or_else(|| {
        AppError::Internal("an entry updated in this transaction is missing".to_owned())
    })?;
    let mut changes = Changes::default();
    record_change(&mut changes, "task", &before.task_key, &after.task_key);
    record_change(
        &mut changes,
        "started_at",
        &before.started_at,
        &after.started_at,
    );
    record_change(&mut changes, "ended_at", &before.ended_at, &after.ended_at);
    record_change(
        &mut changes,
        "work_date",
        &before.work_date,
        &after.work_date,
    );
    record_change(&mut changes, "timezone", &before.timezone, &after.timezone);
    record_change(&mut changes, "minutes", &before.minutes, &after.minutes);
    record_change(&mut changes, "billable", &before.billable, &after.billable);
    if before.note != after.note {
        changes.record(
            "note",
            json!(logged_text(&before.note)),
            json!(logged_text(&after.note)),
        );
    }
    if !changes.is_empty() {
        let mut data = changes.into_data();
        data["key"] = json!(after.task_key);
        record(&mut tx, actor, id, "time.updated", data, now).await?;
    }
    tx.commit().await?;
    Ok(after)
}

/// Records a change of one field in `changes`, when its value differs.
fn record_change<T: PartialEq + Serialize>(
    changes: &mut Changes,
    field: &str,
    before: &T,
    after: &T,
) {
    if before != after {
        changes.record(field, json!(before), json!(after));
    }
}

/// Deletes an entry. It is a soft delete: the entry leaves every list and total, and its rows stay in the activity log. The
/// rules of a change apply. Deleting a running timer discards it.
pub async fn delete(
    db: &PgPool,
    actor: &Actor,
    raw_id: &str,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    actor.require_staff()?;
    let id = entry_id(raw_id)?;
    let mut tx = db.begin().await?;
    let locked = lock_entry(&mut tx, actor, id)
        .await?
        .ok_or(AppError::NotFound)?;
    ensure_may_change(actor, locked.user_id)?;
    let entry = find_dto(&mut tx, id).await?.ok_or(AppError::NotFound)?;
    sqlx::query("UPDATE time_entries SET deleted_at = $2, updated_at = $2 WHERE id = $1")
        .bind(id)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    record(
        &mut tx,
        actor,
        id,
        "time.deleted",
        json!({ "key": entry.task_key, "work_date": entry.work_date, "minutes": entry.minutes }),
        now,
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .expect("a timestamp")
            .with_timezone(&Utc)
    }

    fn day(text: &str) -> NaiveDate {
        NaiveDate::parse_from_str(text, "%Y-%m-%d").expect("a date")
    }

    fn clock(hour: u32, minute: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(hour, minute, 0).expect("a time")
    }

    fn zone(name: &str) -> Tz {
        name.parse::<Tz>().expect("a zone")
    }

    #[test]
    fn local_times_convert_on_both_sides_of_a_daylight_saving_change() {
        let new_york = zone("America/New_York");
        // 2026-03-08: the clocks go forward from 02:00 EST to 03:00 EDT.
        assert_eq!(
            instant_at(new_york, day("2026-03-07"), clock(9, 0), "start_time").expect("valid"),
            utc("2026-03-07T14:00:00Z")
        );
        assert_eq!(
            instant_at(new_york, day("2026-03-09"), clock(9, 0), "start_time").expect("valid"),
            utc("2026-03-09T13:00:00Z")
        );
        // 2026-11-01: the clocks go back from 02:00 EDT to 01:00 EST.
        assert_eq!(
            instant_at(new_york, day("2026-10-31"), clock(9, 0), "start_time").expect("valid"),
            utc("2026-10-31T13:00:00Z")
        );
        assert_eq!(
            instant_at(new_york, day("2026-11-02"), clock(9, 0), "start_time").expect("valid"),
            utc("2026-11-02T14:00:00Z")
        );
    }

    #[test]
    fn a_local_time_the_clocks_skip_is_refused_and_a_repeated_one_takes_its_first_instant() {
        let new_york = zone("America/New_York");
        // 02:30 does not exist on 2026-03-08 in New York.
        assert!(matches!(
            instant_at(new_york, day("2026-03-08"), clock(2, 30), "start_time"),
            Err(AppError::Validation(fields)) if fields.contains_key("start_time")
        ));
        // 01:30 happens twice on 2026-11-01: the first instant is the EDT one, 05:30 UTC.
        assert_eq!(
            instant_at(new_york, day("2026-11-01"), clock(1, 30), "start_time").expect("valid"),
            utc("2026-11-01T05:30:00Z")
        );
    }

    #[test]
    fn the_default_zone_has_no_offset_change() {
        assert_eq!(
            instant_at(
                zone("America/Costa_Rica"),
                day("2026-03-07"),
                clock(23, 30),
                "start_time"
            )
            .expect("valid"),
            utc("2026-03-08T05:30:00Z")
        );
    }

    #[test]
    fn start_times_are_hours_and_minutes_on_a_24_hour_clock() {
        assert_eq!(time_of_day_for_test("09:30"), Some(clock(9, 30)));
        assert_eq!(time_of_day_for_test("00:00"), Some(clock(0, 0)));
        assert_eq!(time_of_day_for_test("23:59"), Some(clock(23, 59)));
        for bad in [
            "9:30", "24:00", "09:60", "0930", "09:30:00", " 09:30", "+9:30", "09-30", "ab:cd", "",
        ] {
            assert_eq!(
                time_of_day_for_test(bad),
                None,
                "{bad:?} is not a start time"
            );
        }
    }

    fn time_of_day_for_test(raw: &str) -> Option<NaiveTime> {
        validation::time_of_day(raw).ok()
    }

    #[test]
    fn an_entry_lasts_one_to_one_thousand_four_hundred_forty_minutes() {
        assert_eq!(validation::entry_minutes(1).expect("valid"), 1);
        assert_eq!(validation::entry_minutes(1_440).expect("valid"), 1_440);
        assert!(validation::entry_minutes(0).is_err());
        assert!(validation::entry_minutes(1_441).is_err());
    }

    #[test]
    fn notes_are_kept_as_written_and_limited_to_two_thousand_characters() {
        assert_eq!(validation::entry_note("  kept ").expect("valid"), "  kept ");
        assert!(validation::entry_note(&"n".repeat(2_000)).is_ok());
        assert!(validation::entry_note(&"n".repeat(2_001)).is_err());
    }

    #[test]
    fn owners_are_me_all_or_a_user_id() {
        assert_eq!(OwnerFilter::parse("me").expect("valid"), OwnerFilter::Me);
        assert_eq!(
            OwnerFilter::parse("all").expect("valid"),
            OwnerFilter::Everyone
        );
        let id = Uuid::from_u128(9);
        assert_eq!(
            OwnerFilter::parse(&id.to_string()).expect("valid"),
            OwnerFilter::User(id)
        );
        assert!(OwnerFilter::parse("everyone").is_err());
    }

    #[test]
    fn work_dates_are_kept_from_2000_to_2100_only() {
        assert!(ensure_work_date(day("2000-01-01")).is_ok());
        assert!(ensure_work_date(day("2100-12-31")).is_ok());
        for outside in ["1999-12-31", "2101-01-01", "9999-12-31"] {
            assert!(
                matches!(
                    ensure_work_date(day(outside)),
                    Err(AppError::Validation(fields)) if fields.contains_key("date")
                ),
                "{outside} must be refused"
            );
        }
    }

    #[test]
    fn an_end_past_the_range_of_the_clock_is_refused_and_never_panics() {
        assert!(checked_end(utc("2026-11-14T09:00:00Z"), 1_440).is_ok());
        assert!(matches!(
            checked_end(DateTime::<Utc>::MAX_UTC, 1),
            Err(AppError::Validation(fields)) if fields.contains_key("date")
        ));
    }

    #[test]
    fn the_duration_rule_text_is_the_one_both_queries_use() {
        assert!(ENTRY_MINUTES_SQL.contains("GREATEST(1, FLOOR("));
        assert!(ENTRY_MINUTES_SQL.ends_with("::bigint"));
    }
}
