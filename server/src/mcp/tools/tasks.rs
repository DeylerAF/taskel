//! The task tools: search, read, create, update and comment. Keys (WEB-12) address the tasks. The titles, descriptions and
//! comment bodies are written by staff, so they come back fenced under `user_content` (see `reply::fence`).

use axum::http::request::Parts;
use chrono::{DateTime, NaiveDate, Utc};
use rmcp::{
    handler::server::{tool::Extension, wrapper::Parameters},
    model::CallToolResult,
    tool, tool_router,
};
use serde::Serialize;
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

use super::{assignee, caller, clearable, date, instant};
use crate::{
    actor::Actor,
    domain::{
        common::Clearable,
        tasks::{
            self, AssigneeFilter, CreateTask, CreateTaskComment, TaskDetailDto, TaskDto,
            TaskFilter, TaskKind, TaskPriority, TaskSort, TaskStatus, UpdateTask,
        },
    },
    error::AppError,
    mcp::{
        input::{AddTaskCommentArgs, CreateTaskArgs, GetTaskArgs, SearchTasksArgs, UpdateTaskArgs},
        reply::{self, Item, Paging},
        server::TaskelMcp,
    },
};

/// The text fields of a task: its title and its description. A task answer that lacks one of them simply has none of it.
const TASK_TEXT: &[&str] = &["title", "description"];

/// The text field of a comment: its body.
const COMMENT_TEXT: &[&str] = &["body"];

/// A task with its text fenced: the title and the description, and the body of each comment it shows.
fn detail_value(detail: &TaskDetailDto) -> Result<Value, AppError> {
    let mut answer = reply::fenced(detail, TASK_TEXT)?;
    if let Some(comments) = answer.get_mut("comments").and_then(Value::as_array_mut) {
        for comment in comments {
            reply::fence(comment, COMMENT_TEXT);
        }
    }
    Ok(answer)
}

/// One task in a search. The full task, with its description and comments, is what `get_task` answers.
#[derive(Serialize)]
struct TaskRow {
    key: String,
    title: String,
    status: TaskStatus,
    priority: TaskPriority,
    kind: TaskKind,
    project_key: String,
    assignee_id: Option<Uuid>,
    assignee_name: Option<String>,
    due_date: Option<NaiveDate>,
    estimate_minutes: Option<i32>,
    logged_minutes: i64,
    updated_at: DateTime<Utc>,
}

impl From<TaskDto> for TaskRow {
    fn from(task: TaskDto) -> Self {
        Self {
            key: task.key,
            title: task.title,
            status: task.status,
            priority: task.priority,
            kind: task.kind,
            project_key: task.project_key,
            assignee_id: task.assignee_id,
            assignee_name: task.assignee_name,
            due_date: task.due_date,
            estimate_minutes: task.estimate_minutes,
            logged_minutes: task.logged_minutes,
            updated_at: task.updated_at,
        }
    }
}

#[tool_router(router = tasks_router, vis = "pub(crate)")]
impl TaskelMcp {
    #[tool(
        description = "Tasks, filtered by project, status, assignee, priority, kind, text, due date or last update, sorted by \
                       the chosen field. Each row has its key, which the other task tools take.",
        annotations(
            title = "Search tasks",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn search_tasks(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<SearchTasksArgs>,
    ) -> CallToolResult {
        reply::outcome_for(
            Item::Task,
            match caller(&parts) {
                Ok(caller) => search_answer(&self.state.db, &caller, args).await,
                Err(error) => Err(error),
            },
        )
    }

    #[tool(
        description = "One task by key: its description, its newest 50 comments (comments_total and comments_truncated give the \
                       whole count) and its time summary (logged minutes, entries, and who has a timer running on it).",
        annotations(
            title = "Get task",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn get_task(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<GetTaskArgs>,
    ) -> CallToolResult {
        reply::outcome_for(
            Item::Task,
            match caller(&parts) {
                Ok(caller) => get_answer(&self.state.db, &caller, &args.key).await,
                Err(error) => Err(error),
            },
        )
    }

    #[tool(
        description = "Creates a task in a project. It answers with the new task, whose key is the one for later calls.",
        annotations(
            title = "Create task",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn create_task(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<CreateTaskArgs>,
    ) -> CallToolResult {
        reply::outcome_for(
            Item::Task,
            match caller(&parts) {
                Ok(caller) => create_answer(&self.state.db, &caller, args).await,
                Err(error) => Err(error),
            },
        )
    }

    #[tool(
        description = "Changes the fields of a task that are sent: title, description, status, priority, kind, assignee, \
                       estimate and due date. A cleared estimate or due date is named by its clear flag, and an unassigned \
                       task by the assignee \"none\".",
        annotations(
            title = "Update task",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn update_task(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<UpdateTaskArgs>,
    ) -> CallToolResult {
        reply::outcome_for(
            Item::Task,
            match caller(&parts) {
                Ok(caller) => update_answer(&self.state.db, &caller, args).await,
                Err(error) => Err(error),
            },
        )
    }

    #[tool(
        description = "Adds a comment to a task. It answers with the comment, as the task's comments show it.",
        annotations(
            title = "Add task comment",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn add_task_comment(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<AddTaskCommentArgs>,
    ) -> CallToolResult {
        reply::outcome_for(
            Item::Task,
            match caller(&parts) {
                Ok(caller) => comment_answer(&self.state.db, &caller, args).await,
                Err(error) => Err(error),
            },
        )
    }
}

async fn search_answer(
    db: &PgPool,
    caller: &Actor,
    args: SearchTasksArgs,
) -> Result<Value, AppError> {
    let paging = Paging::new(args.limit, args.offset)?;
    let filter = TaskFilter {
        project: args.project,
        statuses: args
            .status
            .unwrap_or_default()
            .into_iter()
            .map(TaskStatus::from)
            .collect(),
        assignee: args
            .assignee
            .as_deref()
            .map(AssigneeFilter::parse)
            .transpose()?,
        priority: args.priority.map(TaskPriority::from),
        kind: args.kind.map(TaskKind::from),
        q: args.q,
        due_before: args
            .due_before
            .as_deref()
            .map(|raw| date("due_before", raw))
            .transpose()?,
        updated_since: args
            .updated_since
            .as_deref()
            .map(|raw| instant("updated_since", raw))
            .transpose()?,
        sort: args
            .sort
            .as_deref()
            .map(TaskSort::parse)
            .transpose()?
            .unwrap_or_default(),
    };
    let list = tasks::list(db, caller, filter, paging.page()).await?;
    let rows: Vec<Value> = list
        .items
        .into_iter()
        .map(|task| reply::fenced(&TaskRow::from(task), TASK_TEXT))
        .collect::<Result<_, _>>()?;
    Ok(paging.answer(&rows, list.total))
}

/// One task with its description, comments and time summary, read by key.
async fn get_answer(db: &PgPool, caller: &Actor, key: &str) -> Result<Value, AppError> {
    let detail = tasks::read(db, caller, key).await?;
    detail_value(&detail)
}

async fn create_answer(
    db: &PgPool,
    caller: &Actor,
    args: CreateTaskArgs,
) -> Result<Value, AppError> {
    let input = CreateTask {
        project: args.project,
        title: args.title,
        description: args.description,
        status: args.status.map(TaskStatus::from),
        priority: args.priority.map(TaskPriority::from),
        kind: args.kind.map(TaskKind::from),
        assignee_id: args
            .assignee
            .as_deref()
            .map(|raw| assignee(raw, caller))
            .transpose()?
            .flatten(),
        estimate_minutes: args.estimate_minutes,
        due_date: args
            .due_date
            .as_deref()
            .map(|raw| date("due_date", raw))
            .transpose()?,
    };
    let task = tasks::create(db, caller, input, Utc::now()).await?;
    reply::fenced(&task, TASK_TEXT)
}

async fn update_answer(
    db: &PgPool,
    caller: &Actor,
    args: UpdateTaskArgs,
) -> Result<Value, AppError> {
    let assignee_id = match args.assignee.as_deref() {
        None => Clearable::Keep,
        Some(raw) => match assignee(raw, caller)? {
            Some(id) => Clearable::Set(id),
            None => Clearable::Clear,
        },
    };
    let due_date = args
        .due_date
        .as_deref()
        .map(|raw| date("due_date", raw))
        .transpose()?;
    let input = UpdateTask {
        title: args.title,
        description: args.description,
        status: args.status.map(TaskStatus::from),
        priority: args.priority.map(TaskPriority::from),
        kind: args.kind.map(TaskKind::from),
        assignee_id,
        estimate_minutes: clearable(
            "estimate_minutes",
            args.estimate_minutes,
            args.clear_estimate,
        )?,
        due_date: clearable("due_date", due_date, args.clear_due_date)?,
    };
    let detail = tasks::update(db, caller, &args.key, input, Utc::now()).await?;
    detail_value(&detail)
}

async fn comment_answer(
    db: &PgPool,
    caller: &Actor,
    args: AddTaskCommentArgs,
) -> Result<Value, AppError> {
    let input = CreateTaskComment { body: args.body };
    let comment = tasks::comment(db, caller, &args.key, input, Utc::now()).await?;
    reply::fenced(&comment, COMMENT_TEXT)
}
