//! The people tools: the caller, the clients and the team members. They give the keys and ids that the other tools take.

use axum::http::request::Parts;
use rmcp::{
    handler::server::{tool::Extension, wrapper::Parameters},
    model::CallToolResult,
    tool, tool_router,
};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use super::caller;
use crate::{
    actor::Actor,
    domain::{
        auth,
        clients::{self, ClientFilter},
        common::UserRole,
        time, users,
    },
    error::AppError,
    mcp::{
        input::{ListClientsArgs, ListTeamMembersArgs},
        reply::{self, Paging},
        server::TaskelMcp,
    },
};

/// One client in a list.
#[derive(Serialize)]
struct ClientRow {
    id: Uuid,
    name: String,
    is_active: bool,
}

/// One team member in a list.
#[derive(Serialize)]
struct MemberRow {
    id: Uuid,
    name: String,
    role: UserRole,
}

#[tool_router(router = people_router, vis = "pub(crate)")]
impl TaskelMcp {
    #[tool(
        description = "The caller: the account of this token, with its role, time zone and running timer. Its id is the \
                       value of \"me\" in the other tools.",
        annotations(
            title = "Get me",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn get_me(&self, Extension(parts): Extension<Parts>) -> CallToolResult {
        reply::outcome(match caller(&parts) {
            Ok(caller) => my_answer(&self.state.db, &caller).await,
            Err(error) => Err(error),
        })
    }

    #[tool(
        description = "Client organisations, by name, with their ids and whether they are active. A project belongs to one \
                       of them, or to none.",
        annotations(
            title = "List clients",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn list_clients(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<ListClientsArgs>,
    ) -> CallToolResult {
        reply::outcome(match caller(&parts) {
            Ok(caller) => clients_answer(&self.state.db, &caller, args).await,
            Err(error) => Err(error),
        })
    }

    #[tool(
        description = "Active staff members, with their ids and roles. Their ids are the assignees of tasks and the owners \
                       of time entries.",
        annotations(
            title = "List team members",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn list_team_members(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<ListTeamMembersArgs>,
    ) -> CallToolResult {
        reply::outcome(match caller(&parts) {
            Ok(caller) => members_answer(&self.state.db, &caller, args).await,
            Err(error) => Err(error),
        })
    }
}

/// The caller's account, with the running timer.
async fn my_answer(db: &PgPool, caller: &Actor) -> Result<Value, AppError> {
    let me = auth::me(db, caller).await?;
    let timer = match time::current(db, caller).await? {
        Some(entry) => Some(super::time::entry_value(&entry)?),
        None => None,
    };
    Ok(json!({
        "id": me.user.id,
        "name": me.user.name,
        "email": me.user.email,
        "kind": me.user.kind,
        "role": me.user.role,
        "timezone": me.user.timezone,
        "locale": me.user.locale,
        "running_timer": timer,
    }))
}

async fn clients_answer(
    db: &PgPool,
    caller: &Actor,
    args: ListClientsArgs,
) -> Result<Value, AppError> {
    let paging = Paging::new(args.limit, args.offset)?;
    let filter = ClientFilter {
        q: args.q,
        active: args.active,
    };
    let list = clients::list(db, caller, filter, paging.page()).await?;
    let rows: Vec<ClientRow> = list
        .items
        .into_iter()
        .map(|client| ClientRow {
            id: client.id,
            name: client.name,
            is_active: client.is_active,
        })
        .collect();
    Ok(paging.answer(&rows, list.total))
}

async fn members_answer(
    db: &PgPool,
    caller: &Actor,
    args: ListTeamMembersArgs,
) -> Result<Value, AppError> {
    let paging = Paging::new(args.limit, args.offset)?;
    let list = users::team_members(db, caller, args.q, paging.page()).await?;
    let rows: Vec<MemberRow> = list
        .items
        .into_iter()
        .map(|user| MemberRow {
            id: user.id,
            name: user.name,
            role: user.role,
        })
        .collect();
    Ok(paging.answer(&rows, list.total))
}
