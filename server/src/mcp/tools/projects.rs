//! The project tools: the projects that tasks and time go to, by key. A project's name and description are written by staff,
//! so they come back fenced under `user_content` (see `reply::fence`).

use axum::http::request::Parts;
use rmcp::{
    handler::server::{tool::Extension, wrapper::Parameters},
    model::CallToolResult,
    tool, tool_router,
};
use serde::Serialize;
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

use super::{caller, id};
use crate::{
    actor::Actor,
    domain::projects::{self, ProjectFilter},
    error::AppError,
    mcp::{
        input::{GetProjectArgs, ListProjectsArgs},
        reply::{self, Paging},
        server::TaskelMcp,
    },
};

/// The text fields of a project. They are written by staff, so they are fenced in every answer that carries them.
const PROJECT_TEXT: &[&str] = &["name", "description"];

/// One project in a list. The description is its first 500 characters when `description_truncated` is true.
#[derive(Serialize)]
struct ProjectRow {
    key: String,
    name: String,
    description: String,
    description_truncated: bool,
    client_id: Option<Uuid>,
    client_name: Option<String>,
    lead_id: Option<Uuid>,
    lead_name: Option<String>,
    is_archived: bool,
    open_tasks: i64,
}

#[tool_router(router = projects_router, vis = "pub(crate)")]
impl TaskelMcp {
    #[tool(
        description = "Projects, by key, with their client, the person in charge (lead) and their open task count. Archived projects take no new tasks \
                       or time; is_archived says which they are. A description is cut to 500 characters in a row, and \
                       description_truncated says so.",
        annotations(
            title = "List projects",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn list_projects(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<ListProjectsArgs>,
    ) -> CallToolResult {
        reply::outcome(match caller(&parts) {
            Ok(caller) => projects_answer(&self.state.db, &caller, args).await,
            Err(error) => Err(error),
        })
    }

    #[tool(
        description = "One project by key, with its whole description (a list cuts long ones to 500 characters). Its \
                       open task count and whether it is archived come with it; an archived project takes no new tasks or time.",
        annotations(
            title = "Get project",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn get_project(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<GetProjectArgs>,
    ) -> CallToolResult {
        reply::outcome(match caller(&parts) {
            Ok(caller) => project_answer(&self.state.db, &caller, args).await,
            Err(error) => Err(error),
        })
    }
}

/// One project, read by its key, with its name and description fenced.
async fn project_answer(
    db: &PgPool,
    caller: &Actor,
    args: GetProjectArgs,
) -> Result<Value, AppError> {
    let project = projects::read(db, caller, &args.key).await?;
    reply::fenced(&project, PROJECT_TEXT)
}

async fn projects_answer(
    db: &PgPool,
    caller: &Actor,
    args: ListProjectsArgs,
) -> Result<Value, AppError> {
    let paging = Paging::new(args.limit, args.offset)?;
    let filter = ProjectFilter {
        q: args.q,
        client_id: args
            .client_id
            .as_deref()
            .map(|raw| id("client_id", raw))
            .transpose()?,
        archived: args.archived,
    };
    let list = projects::list(db, caller, filter, paging.page()).await?;
    let rows: Vec<Value> = list
        .items
        .into_iter()
        .map(|project| {
            reply::fenced(
                &ProjectRow {
                    key: project.key,
                    name: project.name,
                    description: project.description,
                    description_truncated: project.description_truncated,
                    client_id: project.client_id,
                    client_name: project.client_name,
                    lead_id: project.lead_id,
                    lead_name: project.lead_name,
                    is_archived: project.is_archived,
                    open_tasks: project.open_tasks,
                },
                PROJECT_TEXT,
            )
        })
        .collect::<Result<_, _>>()?;
    Ok(paging.answer(&rows, list.total))
}
