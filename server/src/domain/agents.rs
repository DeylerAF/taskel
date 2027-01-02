//! Agents (docs/agents.md): staff accounts that an AI works through, such as the ticket agent of Fragua. An agent is a member
//! that has no password and never signs in: it acts only with the personal token an administrator gives it, so every call it
//! makes is AI-facing and keeps the AI consent of the clients. Only an administrator with a session may read or change an agent.
//!
//! These rules make an agent different from a person (enforced in `tickets`, `ticket_messages` and `ticket_solutions`):
//! - it publishes to a client, at once, only on a ticket it holds and with [`AgentReplies::Direct`]; otherwise its public reply is a
//!   draft;
//! - the version it offered and the client accepted is released as [`AgentReleases`] says;
//! - it takes a ticket for itself only when nobody holds it and its autonomy is [`AgentAutonomy::All`]. With
//!   [`AgentAutonomy::Delegated`] it works the tickets a person assigns to it. It never takes a ticket from someone else.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    actor::Actor,
    domain::{
        access::{self, MEMBER_PROFILE, Permission, Scope, ScopeDto, ScopeInput},
        activity::{self, Entry},
        api_tokens::{self, ApiTokenDto, Asker, CreateToken},
        auth,
        common::{Page, UserKind, UserRole},
        users::DEFAULT_TIMEZONE,
        validation,
    },
    error::AppError,
};

/// Which tickets an agent may take for itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum AgentAutonomy {
    /// Any ticket that nobody holds.
    All,
    /// None: a person assigns the tickets it works.
    Delegated,
}

/// How an agent replies to the client of a ticket it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum AgentReplies {
    /// At once.
    Direct,
    /// With a draft that a person sends.
    Draft,
}

/// Who releases the version that an agent offered and its client accepted (docs/solutions.md).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum AgentReleases {
    /// The agent: the client's yes is enough.
    Alone,
    /// The agent, once a person with `releases_authorize` authorizes that version.
    Confirm,
    /// A person, outside the agent.
    Never,
}

/// The name of an agent's token, as the token list and the activity log show it.
const TOKEN_NAME: &str = "agent";

/// The domain of an agent's address. `.invalid` is reserved (RFC 2606): no mail can reach it, and no person can hold it.
const ADDRESS_DOMAIN: &str = "agents.invalid";

/// An agent as the administration page shows it. Its token is never part of it, only the live token's list entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AgentDto {
    pub id: Uuid,
    pub name: String,
    pub autonomy: AgentAutonomy,
    pub replies: AgentReplies,
    pub releases: AgentReleases,
    pub scope: ScopeDto,
    pub is_active: bool,
    /// The token that works now, if any.
    pub token: Option<ApiTokenDto>,
    pub created_at: DateTime<Utc>,
}

/// A page of [`AgentDto`], ordered by name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AgentList {
    pub items: Vec<AgentDto>,
    pub total: i64,
}

/// Body of `POST /admin/agents`. Unknown fields are refused.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct CreateAgent {
    pub name: String,
    pub autonomy: AgentAutonomy,
    /// `direct` when absent.
    #[ts(optional = nullable)]
    pub replies: Option<AgentReplies>,
    /// `confirm` when absent.
    #[ts(optional = nullable)]
    pub releases: Option<AgentReleases>,
    /// Everything when absent.
    #[ts(optional = nullable)]
    pub scope: Option<ScopeInput>,
    /// Days the token works: 1 to 365, 90 when absent.
    #[ts(optional = nullable)]
    pub expires_in_days: Option<i64>,
}

/// Body of `PATCH /admin/agents/{id}`. An absent field is kept. Unknown fields are refused.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct UpdateAgent {
    #[ts(optional = nullable)]
    pub name: Option<String>,
    #[ts(optional = nullable)]
    pub autonomy: Option<AgentAutonomy>,
    #[ts(optional = nullable)]
    pub replies: Option<AgentReplies>,
    #[ts(optional = nullable)]
    pub releases: Option<AgentReleases>,
    #[ts(optional = nullable)]
    pub scope: Option<ScopeInput>,
    #[ts(optional = nullable)]
    pub is_active: Option<bool>,
}

/// Body of `POST /admin/agents/{id}/token`. Unknown fields are refused.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct IssueAgentToken {
    #[ts(optional = nullable)]
    pub expires_in_days: Option<i64>,
}

/// Answer of `POST /admin/agents` and `POST /admin/agents/{id}/token`: the agent and its new token, shown this once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CreatedAgent {
    pub agent: AgentDto,
    pub token: String,
}

#[derive(sqlx::FromRow)]
struct AgentRow {
    id: Uuid,
    name: String,
    agent_autonomy: AgentAutonomy,
    agent_replies: AgentReplies,
    agent_releases: AgentReleases,
    is_active: bool,
    created_at: DateTime<Utc>,
    token_id: Option<Uuid>,
    token_name: Option<String>,
    token_hint: Option<String>,
    token_last_used_at: Option<DateTime<Utc>>,
    token_expires_at: Option<DateTime<Utc>>,
    token_created_at: Option<DateTime<Utc>>,
}

impl AgentRow {
    fn into_dto(self, scope: ScopeDto) -> AgentDto {
        let token = match (
            self.token_id,
            self.token_name,
            self.token_hint,
            self.token_created_at,
        ) {
            (Some(id), Some(name), Some(token_hint), Some(created_at)) => Some(ApiTokenDto {
                id,
                name,
                token_hint,
                last_used_at: self.token_last_used_at,
                expires_at: self.token_expires_at,
                created_at,
            }),
            _ => None,
        };
        AgentDto {
            id: self.id,
            name: self.name,
            autonomy: self.agent_autonomy,
            replies: self.agent_replies,
            releases: self.agent_releases,
            scope,
            is_active: self.is_active,
            token,
            created_at: self.created_at,
        }
    }
}

/// An agent with its newest live token. `$1` is now: a token past its end is not live.
const AGENT_SELECT: &str = "SELECT u.id, u.name, u.agent_autonomy, u.agent_replies, u.agent_releases, u.is_active, \
        u.created_at, \
        t.id AS token_id, t.name AS token_name, t.token_hint, t.last_used_at AS token_last_used_at, \
        t.expires_at AS token_expires_at, t.created_at AS token_created_at \
     FROM users u \
     LEFT JOIN LATERAL (SELECT * FROM api_tokens k WHERE k.user_id = u.id AND k.revoked_at IS NULL \
                          AND (k.expires_at IS NULL OR k.expires_at > $1) \
                        ORDER BY k.created_at DESC, k.id DESC LIMIT 1) t ON true \
     WHERE u.agent_autonomy IS NOT NULL";

/// The autonomy of `user_id` when it is an agent, read in the caller's transaction. `None` for a person.
pub async fn autonomy_of(
    conn: &mut PgConnection,
    user_id: Uuid,
) -> Result<Option<AgentAutonomy>, AppError> {
    let autonomy: Option<Option<AgentAutonomy>> =
        sqlx::query_scalar("SELECT agent_autonomy FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_optional(conn)
            .await?;
    Ok(autonomy.flatten())
}

/// True when `user_id` is an agent that replies to clients at once.
pub async fn replies_directly(conn: &mut PgConnection, user_id: Uuid) -> Result<bool, AppError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM users WHERE id = $1 AND agent_replies = $2)",
    )
    .bind(user_id)
    .bind(AgentReplies::Direct)
    .fetch_one(conn)
    .await?)
}

/// The agents of `rows` with the scope of each.
async fn with_scopes(
    conn: &mut PgConnection,
    rows: Vec<AgentRow>,
) -> Result<Vec<AgentDto>, AppError> {
    let ids: Vec<Uuid> = rows.iter().map(|row| row.id).collect();
    let mut access = access::access_of(conn, &ids).await?;
    rows.into_iter()
        .map(|row| {
            let scope = access
                .remove(&row.id)
                .ok_or_else(|| AppError::Internal("an agent has no profile".to_owned()))?
                .scope;
            Ok(row.into_dto(scope))
        })
        .collect()
}

async fn find(
    conn: &mut PgConnection,
    id: Uuid,
    now: DateTime<Utc>,
) -> Result<Option<AgentDto>, AppError> {
    let row =
        sqlx::query_as::<_, AgentRow>(sqlx::AssertSqlSafe(format!("{AGENT_SELECT} AND u.id = $2")))
            .bind(now)
            .bind(id)
            .fetch_optional(&mut *conn)
            .await?;
    Ok(with_scopes(conn, row.into_iter().collect()).await?.pop())
}

/// The settings of an agent that an administrator changes.
#[derive(sqlx::FromRow)]
struct Settings {
    name: String,
    agent_autonomy: AgentAutonomy,
    agent_replies: AgentReplies,
    agent_releases: AgentReleases,
    is_active: bool,
}

/// Locks an agent's row for the rest of the transaction. Anything that is not an agent is `not_found`.
async fn lock(conn: &mut PgConnection, id: Uuid) -> Result<Settings, AppError> {
    let row: Option<Settings> = sqlx::query_as(
        "SELECT name, agent_autonomy, agent_replies, agent_releases, is_active FROM users WHERE id = $1 AND agent_autonomy IS NOT NULL \
         FOR NO KEY UPDATE",
    )
    .bind(id)
    .fetch_optional(conn)
    .await?;
    row.ok_or(AppError::NotFound)
}

async fn record(
    conn: &mut PgConnection,
    actor: &Actor,
    id: Uuid,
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
            entity_type: "agent",
            entity_id: Some(id),
            action,
            data,
        },
        now,
    )
    .await
}

/// The scope of an agent, with the names, as its activity rows keep it.
async fn scope_dto(conn: &mut PgConnection, id: Uuid) -> Result<Option<ScopeDto>, AppError> {
    let mut access = access::access_of(conn, &[id]).await?;
    Ok(access.remove(&id).map(|access| access.scope))
}

/// Revokes the live tokens of an agent. True when one was live.
async fn revoke_tokens(
    conn: &mut PgConnection,
    id: Uuid,
    now: DateTime<Utc>,
) -> Result<bool, AppError> {
    let revoked = sqlx::query(
        "UPDATE api_tokens SET revoked_at = $2 WHERE user_id = $1 AND revoked_at IS NULL",
    )
    .bind(id)
    .bind(now)
    .execute(conn)
    .await?
    .rows_affected();
    Ok(revoked > 0)
}

/// Gives an agent a new token, after revoking the ones it had: an agent holds one token at a time.
async fn issue_token(
    conn: &mut PgConnection,
    actor: &Actor,
    id: Uuid,
    expires_in_days: Option<i64>,
    now: DateTime<Utc>,
) -> Result<String, AppError> {
    revoke_tokens(conn, id, now).await?;
    let created = api_tokens::issue(
        conn,
        id,
        CreateToken {
            name: TOKEN_NAME.to_owned(),
            expires_in_days,
        },
        Asker {
            actor_id: Some(actor.user_id),
            via: actor.via,
            client_label: actor.client_label.as_deref(),
        },
        now,
    )
    .await?;
    Ok(created.token)
}

/// Lists the agents, ordered by name, one page. Administrators with a session only.
pub async fn list(
    db: &PgPool,
    actor: &Actor,
    page: Page,
    now: DateTime<Utc>,
) -> Result<AgentList, AppError> {
    actor.require_in_session(Permission::IntegrationsManage)?;
    let mut conn = db.acquire().await?;
    let total: i64 =
        sqlx::query_scalar("SELECT count(*) FROM users WHERE agent_autonomy IS NOT NULL")
            .fetch_one(&mut *conn)
            .await?;
    let rows = sqlx::query_as::<_, AgentRow>(sqlx::AssertSqlSafe(format!(
        "{AGENT_SELECT} ORDER BY u.name, u.id LIMIT $2 OFFSET $3"
    )))
    .bind(now)
    .bind(page.limit)
    .bind(page.offset)
    .fetch_all(&mut *conn)
    .await?;
    Ok(AgentList {
        items: with_scopes(&mut conn, rows).await?,
        total,
    })
}

/// Whoever manages the integrations changes the agents from a session, and gives them nothing that they may not do themselves: a token of
/// an agent acts with everything the agent may do.
fn ensure_manages(actor: &Actor) -> Result<(), AppError> {
    actor.require_in_session(Permission::IntegrationsManage)?;
    actor.require_all(&Permission::MEMBER)
}

/// An agent releases alone only when somebody who may authorize a release says so.
fn ensure_may_release(actor: &Actor, releases: AgentReleases) -> Result<(), AppError> {
    if releases == AgentReleases::Alone && !actor.can(Permission::ReleasesAuthorize) {
        return Err(AppError::field(
            "releases",
            "Only somebody who may authorize releases lets an agent release alone.",
        ));
    }
    Ok(())
}

/// Creates an agent and its first token, which is answered this once.
pub async fn create(
    db: &PgPool,
    actor: &Actor,
    input: CreateAgent,
    now: DateTime<Utc>,
) -> Result<CreatedAgent, AppError> {
    ensure_manages(actor)?;
    let name = validation::name(&input.name)?;
    validation::token_days(input.expires_in_days)?;
    let replies = input.replies.unwrap_or(AgentReplies::Direct);
    let releases = input.releases.unwrap_or(AgentReleases::Confirm);
    ensure_may_release(actor, releases)?;
    let id = Uuid::now_v7();
    let mut tx = db.begin().await?;
    let scope = match &input.scope {
        Some(scope) => access::checked_scope(&mut tx, scope).await?,
        None => Scope::whole(),
    };
    sqlx::query(
        "INSERT INTO users (id, email, name, password_hash, kind, role, client_id, timezone, agent_autonomy, \
                            created_at, updated_at, profile_id, agent_replies, agent_releases) \
         VALUES ($1, $2, $3, NULL, $4, $5, NULL, $6, $7, $8, $8, $9, $10, $11)",
    )
    .bind(id)
    .bind(format!("agent-{id}@{ADDRESS_DOMAIN}"))
    .bind(&name)
    .bind(UserKind::Staff)
    .bind(UserRole::Member)
    .bind(DEFAULT_TIMEZONE)
    .bind(input.autonomy)
    .bind(now)
    .bind(MEMBER_PROFILE)
    .bind(replies)
    .bind(releases)
    .execute(&mut *tx)
    .await?;
    access::write(&mut tx, id, MEMBER_PROFILE, &scope, now).await?;
    let scope = scope_dto(&mut tx, id).await?;
    record(
        &mut tx,
        actor,
        id,
        "agent.created",
        json!({
            "name": name, "autonomy": input.autonomy, "replies": replies, "releases": releases, "scope": scope,
        }),
        now,
    )
    .await?;
    let token = issue_token(&mut tx, actor, id, input.expires_in_days, now).await?;
    let agent = find(&mut tx, id, now).await?.ok_or_else(|| {
        AppError::Internal("an agent created in this transaction is missing".to_owned())
    })?;
    tx.commit().await?;
    Ok(CreatedAgent { agent, token })
}

/// Changes an agent. Only the fields that really change are written, and only then is `agent.updated` recorded. Deactivating an
/// agent revokes its token, as it does for a person; an agent that is active again needs a new one.
pub async fn update(
    db: &PgPool,
    actor: &Actor,
    id: Uuid,
    input: UpdateAgent,
    now: DateTime<Utc>,
) -> Result<AgentDto, AppError> {
    ensure_manages(actor)?;
    let name = input.name.as_deref().map(validation::name).transpose()?;
    let mut tx = db.begin().await?;
    let current = lock(&mut tx, id).await?;
    let next = Settings {
        name: name.unwrap_or_else(|| current.name.clone()),
        agent_autonomy: input.autonomy.unwrap_or(current.agent_autonomy),
        agent_replies: input.replies.unwrap_or(current.agent_replies),
        agent_releases: input.releases.unwrap_or(current.agent_releases),
        is_active: input.is_active.unwrap_or(current.is_active),
    };
    if next.agent_releases != current.agent_releases {
        ensure_may_release(actor, next.agent_releases)?;
    }

    let mut changes = serde_json::Map::new();
    for (field, from, to) in [
        ("name", json!(current.name), json!(next.name)),
        (
            "autonomy",
            json!(current.agent_autonomy),
            json!(next.agent_autonomy),
        ),
        (
            "replies",
            json!(current.agent_replies),
            json!(next.agent_replies),
        ),
        (
            "releases",
            json!(current.agent_releases),
            json!(next.agent_releases),
        ),
        ("is_active", json!(current.is_active), json!(next.is_active)),
    ] {
        if from != to {
            changes.insert(field.to_owned(), json!({ "from": from, "to": to }));
        }
    }
    if let Some(wanted) = &input.scope {
        let wanted = access::checked_scope(&mut tx, wanted).await?;
        if wanted != access::scope_of(&mut tx, id).await? {
            let from = scope_dto(&mut tx, id).await?;
            access::write(&mut tx, id, MEMBER_PROFILE, &wanted, now).await?;
            let to = scope_dto(&mut tx, id).await?;
            changes.insert("scope".to_owned(), json!({ "from": from, "to": to }));
        }
    }
    if !changes.is_empty() {
        sqlx::query(
            "UPDATE users SET name = $2, agent_autonomy = $3, is_active = $4, updated_at = $5, agent_replies = $6, \
             agent_releases = $7 WHERE id = $1",
        )
        .bind(id)
        .bind(&next.name)
        .bind(next.agent_autonomy)
        .bind(next.is_active)
        .bind(now)
        .bind(next.agent_replies)
        .bind(next.agent_releases)
        .execute(&mut *tx)
        .await?;
        if current.is_active && !next.is_active {
            auth::revoke_user_credentials(&mut tx, id, now).await?;
        }
        record(
            &mut tx,
            actor,
            id,
            "agent.updated",
            Value::Object(changes),
            now,
        )
        .await?;
    }
    let agent = find(&mut tx, id, now)
        .await?
        .ok_or_else(|| AppError::Internal("a locked agent is missing".to_owned()))?;
    tx.commit().await?;
    Ok(agent)
}

/// Gives an active agent a new token and revokes the one it had. The token is answered this once.
pub async fn new_token(
    db: &PgPool,
    actor: &Actor,
    id: Uuid,
    input: IssueAgentToken,
    now: DateTime<Utc>,
) -> Result<CreatedAgent, AppError> {
    ensure_manages(actor)?;
    validation::token_days(input.expires_in_days)?;
    let mut tx = db.begin().await?;
    if !lock(&mut tx, id).await?.is_active {
        return Err(AppError::Conflict(
            "This agent is off. Turn it on before you give it a token.".to_owned(),
        ));
    }
    let token = issue_token(&mut tx, actor, id, input.expires_in_days, now).await?;
    record(&mut tx, actor, id, "agent.token_issued", json!({}), now).await?;
    let agent = find(&mut tx, id, now)
        .await?
        .ok_or_else(|| AppError::Internal("a locked agent is missing".to_owned()))?;
    tx.commit().await?;
    Ok(CreatedAgent { agent, token })
}

/// Revokes an agent's token. The agent stops acting until it gets a new one. Revoking when no token works succeeds.
pub async fn revoke_token(
    db: &PgPool,
    actor: &Actor,
    id: Uuid,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    ensure_manages(actor)?;
    let mut tx = db.begin().await?;
    lock(&mut tx, id).await?;
    if revoke_tokens(&mut tx, id, now).await? {
        record(&mut tx, actor, id, "agent.token_revoked", json!({}), now).await?;
    }
    tx.commit().await?;
    Ok(())
}
