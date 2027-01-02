//! What a person of the team may do and where (docs/permissions.md). A person has one profile, a named set of [`Permission`]s,
//! and a scope: the whole company, or some clients and projects. This module holds the vocabulary, the SQL condition that keeps
//! a caller inside its scope, and the changes of a person's access. The profiles themselves are in `profiles`.
//!
//! Seeing the tickets, projects and tasks of the scope needs no permission: every person of the team has it. A client user has
//! no profile: it is confined to its client, as always.

use std::collections::{BTreeSet, HashMap};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    actor::Actor,
    domain::common::{UserKind, UserRole},
    error::AppError,
};

/// The Administrator profile (migration 0019). Whoever holds it is an `admin`, and nobody else is.
pub const ADMIN_PROFILE: Uuid = Uuid::from_u128(0x0000_0000_0000_7000_8000_0000_0000_0001);
/// The Member profile (migration 0019): what a member could do before there were profiles. An agent holds it.
pub const MEMBER_PROFILE: Uuid = Uuid::from_u128(0x0000_0000_0000_7000_8000_0000_0000_0005);

/// Something a profile allows.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS, sqlx::Type,
)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum Permission {
    /// Change tickets, assign them and write internal notes and drafts.
    TicketsWork,
    /// Publish to the client: replies, files and versions to try.
    TicketsReply,
    /// Create, change and comment tasks, and log one's own time.
    TasksWork,
    /// Create and change projects.
    ProjectsManage,
    /// Read the reports and everybody's time.
    ReportsView,
    /// Log, change and delete other people's time.
    TimeManage,
    /// Create, change and invite the users of the clients.
    ClientAccounts,
    /// Create and change clients.
    ClientsManage,
    /// Authorize the release of a version that a client accepted.
    ReleasesAuthorize,
    /// Manage the accounts of the team, their access and the profiles.
    TeamManage,
    /// Manage the agents, the webhooks and the AI models.
    IntegrationsManage,
}

impl Permission {
    /// Every permission, in the order the screens list them.
    pub const ALL: [Self; 11] = [
        Self::TicketsWork,
        Self::TicketsReply,
        Self::TasksWork,
        Self::ProjectsManage,
        Self::ReportsView,
        Self::TimeManage,
        Self::ClientAccounts,
        Self::ClientsManage,
        Self::ReleasesAuthorize,
        Self::TeamManage,
        Self::IntegrationsManage,
    ];

    /// What the Member profile holds (migration 0019; a test compares the two).
    pub const MEMBER: [Self; 5] = [
        Self::TicketsWork,
        Self::TicketsReply,
        Self::TasksWork,
        Self::ProjectsManage,
        Self::ReportsView,
    ];

    /// The name of the permission as the API and the database spell it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TicketsWork => "tickets_work",
            Self::TicketsReply => "tickets_reply",
            Self::TasksWork => "tasks_work",
            Self::ProjectsManage => "projects_manage",
            Self::ReportsView => "reports_view",
            Self::TimeManage => "time_manage",
            Self::ClientAccounts => "client_accounts",
            Self::ClientsManage => "clients_manage",
            Self::ReleasesAuthorize => "releases_authorize",
            Self::TeamManage => "team_manage",
            Self::IntegrationsManage => "integrations_manage",
        }
    }

    /// True for a permission that reaches the whole company, so that it goes only with the whole scope: the team holds every
    /// scope, a webhook reports the tickets of every client, and an agent may work for any of them.
    pub fn needs_whole_scope(self) -> bool {
        matches!(self, Self::TeamManage | Self::IntegrationsManage)
    }

    /// The permissions an account of `role` has when it holds the profile its role starts with.
    pub fn of_role(role: UserRole) -> Vec<Self> {
        match role {
            UserRole::Admin => Self::ALL.to_vec(),
            UserRole::Member => Self::MEMBER.to_vec(),
            UserRole::ClientAdmin | UserRole::ClientUser => Vec::new(),
        }
    }
}

/// `permissions` in order and without repeats.
pub fn normalised(permissions: &[Permission]) -> Vec<Permission> {
    permissions
        .iter()
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// The profile an account of `role` starts with: none for a client user.
pub fn starting_profile(role: UserRole) -> Option<Uuid> {
    match role {
        UserRole::Admin => Some(ADMIN_PROFILE),
        UserRole::Member => Some(MEMBER_PROFILE),
        UserRole::ClientAdmin | UserRole::ClientUser => None,
    }
}

/// The SQL condition that keeps a row inside what `actor` sees. `client` and `project` are SQL expressions of the row (a column, or
/// `NULL`), always constants of the caller. The ids are written into the text: an [`Uuid`] prints only hexadecimal digits and hyphens,
/// so no text of a request can reach the statement. Whoever has the whole scope gets `true`, and its queries stay as they were.
pub fn sees(actor: &Actor, client: &str, project: &str) -> String {
    match actor.kind {
        UserKind::Client => format!("({client} = '{}')", actor.client_id.unwrap_or(Uuid::nil())),
        UserKind::Staff if actor.scope_all => "true".to_owned(),
        UserKind::Staff => format!("staff_sees('{}', {client}, {project})", actor.user_id),
    }
}

/// The SQL condition of the clients that `actor` may know: the ones of its scope and the ones of a project of its scope.
pub fn sees_client(actor: &Actor, client: &str) -> String {
    match actor.kind {
        UserKind::Client => format!("({client} = '{}')", actor.client_id.unwrap_or(Uuid::nil())),
        UserKind::Staff if actor.scope_all => "true".to_owned(),
        UserKind::Staff => format!("staff_sees_client('{}', {client})", actor.user_id),
    }
}

/// True when something of `client` (`None`: internal) in `project` (`None`: in no project) is inside what `actor` sees.
pub async fn actor_sees(
    conn: &mut PgConnection,
    actor: &Actor,
    client: Option<Uuid>,
    project: Option<Uuid>,
) -> Result<bool, AppError> {
    match actor.kind {
        UserKind::Client => Ok(client.is_some() && client == actor.client_id),
        UserKind::Staff if actor.scope_all => Ok(true),
        UserKind::Staff => person_sees(conn, actor.user_id, client, project).await,
    }
}

/// True when something of `client` in `project` is inside the scope of `person`. An account that is not of the team sees nothing.
pub async fn person_sees(
    conn: &mut PgConnection,
    person: Uuid,
    client: Option<Uuid>,
    project: Option<Uuid>,
) -> Result<bool, AppError> {
    Ok(sqlx::query_scalar("SELECT staff_sees($1, $2, $3)")
        .bind(person)
        .bind(client)
        .bind(project)
        .fetch_one(conn)
        .await?)
}

/// True when `person` is active, of the team, sees something of `client` in `project` and may do `permission`: who can be given the
/// work there.
pub async fn can_work(
    conn: &mut PgConnection,
    person: Uuid,
    permission: Permission,
    client: Option<Uuid>,
    project: Option<Uuid>,
) -> Result<bool, AppError> {
    let can: Option<bool> = sqlx::query_scalar(
        "SELECT u.is_active AND staff_may(u.id, $2) AND staff_sees(u.id, $3, $4) FROM users u WHERE u.id = $1",
    )
    .bind(person)
    .bind(permission)
    .bind(client)
    .bind(project)
    .fetch_optional(conn)
    .await?;
    Ok(can == Some(true))
}

/// A client of a scope, by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::FromRow)]
#[ts(export)]
pub struct ScopeClient {
    pub id: Uuid,
    pub name: String,
}

/// A project of a scope, by key and name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::FromRow)]
#[ts(export)]
pub struct ScopeProject {
    pub id: Uuid,
    pub key: String,
    pub name: String,
}

/// Where a person works: the whole company (`all`), or everything of some clients and some projects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ScopeDto {
    pub all: bool,
    pub clients: Vec<ScopeClient>,
    pub projects: Vec<ScopeProject>,
}

/// The access of a person of the team, as whoever manages the team reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AccessDto {
    pub profile_id: Uuid,
    /// The builtin profile (`admin`, `support`, `developer`, `reader` or `member`), which the app names in its language.
    pub profile_builtin: Option<String>,
    pub profile_name: String,
    pub scope: ScopeDto,
}

/// The scope of a request. With `all`, the lists must be empty. Without it, at least one client or project. Unknown fields are refused.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct ScopeInput {
    pub all: bool,
    #[serde(default)]
    #[ts(optional, as = "Option<Vec<Uuid>>")]
    pub clients: Vec<Uuid>,
    #[serde(default)]
    #[ts(optional, as = "Option<Vec<Uuid>>")]
    pub projects: Vec<Uuid>,
}

/// A scope as it is stored: sorted ids, so that two of them compare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    pub all: bool,
    pub clients: BTreeSet<Uuid>,
    pub projects: BTreeSet<Uuid>,
}

impl Scope {
    /// The whole company.
    pub fn whole() -> Self {
        Self {
            all: true,
            clients: BTreeSet::new(),
            projects: BTreeSet::new(),
        }
    }
}

const SCOPE_MESSAGE: &str = "Choose everything, or at least one client or project.";

/// Checks a requested scope: its shape, and that every client and project exists.
pub async fn checked_scope(conn: &mut PgConnection, input: &ScopeInput) -> Result<Scope, AppError> {
    let scope = Scope {
        all: input.all,
        clients: input.clients.iter().copied().collect(),
        projects: input.projects.iter().copied().collect(),
    };
    if scope.all != (scope.clients.is_empty() && scope.projects.is_empty()) {
        return Err(AppError::field("scope", SCOPE_MESSAGE));
    }
    let clients: Vec<Uuid> = scope.clients.iter().copied().collect();
    let projects: Vec<Uuid> = scope.projects.iter().copied().collect();
    let (known_clients, known_projects): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM clients WHERE id = ANY($1)), (SELECT count(*) FROM projects WHERE id = ANY($2))",
    )
    .bind(&clients)
    .bind(&projects)
    .fetch_one(conn)
    .await?;
    let missing = |known: i64, wanted: usize| i64::try_from(wanted) != Ok(known);
    if missing(known_clients, clients.len()) || missing(known_projects, projects.len()) {
        return Err(AppError::field(
            "scope",
            "Choose existing clients and projects.",
        ));
    }
    Ok(scope)
}

/// The scope of an account.
pub async fn scope_of(conn: &mut PgConnection, user_id: Uuid) -> Result<Scope, AppError> {
    let all: bool = sqlx::query_scalar("SELECT scope_all FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or(AppError::NotFound)?;
    let clients: Vec<Uuid> =
        sqlx::query_scalar("SELECT client_id FROM staff_scope_clients WHERE user_id = $1")
            .bind(user_id)
            .fetch_all(&mut *conn)
            .await?;
    let projects: Vec<Uuid> =
        sqlx::query_scalar("SELECT project_id FROM staff_scope_projects WHERE user_id = $1")
            .bind(user_id)
            .fetch_all(&mut *conn)
            .await?;
    Ok(Scope {
        all,
        clients: clients.into_iter().collect(),
        projects: projects.into_iter().collect(),
    })
}

/// The access of the accounts of `ids` that are of the team, by account. A client user has none.
pub async fn access_of(
    conn: &mut PgConnection,
    ids: &[Uuid],
) -> Result<HashMap<Uuid, AccessDto>, AppError> {
    let rows: Vec<(Uuid, Uuid, Option<String>, String, bool)> = sqlx::query_as(
        "SELECT u.id, p.id, p.builtin, p.name::text, u.scope_all FROM users u JOIN profiles p ON p.id = u.profile_id \
         WHERE u.id = ANY($1)",
    )
    .bind(ids)
    .fetch_all(&mut *conn)
    .await?;
    let mut access: HashMap<Uuid, AccessDto> = rows
        .into_iter()
        .map(|(id, profile_id, profile_builtin, profile_name, all)| {
            let scope = ScopeDto {
                all,
                clients: Vec::new(),
                projects: Vec::new(),
            };
            let access = AccessDto {
                profile_id,
                profile_builtin,
                profile_name,
                scope,
            };
            (id, access)
        })
        .collect();
    let clients: Vec<(Uuid, Uuid, String)> = sqlx::query_as(
        "SELECT s.user_id, c.id, c.name FROM staff_scope_clients s JOIN clients c ON c.id = s.client_id \
         WHERE s.user_id = ANY($1) ORDER BY lower(c.name), c.id",
    )
    .bind(ids)
    .fetch_all(&mut *conn)
    .await?;
    for (user, id, name) in clients {
        if let Some(access) = access.get_mut(&user) {
            access.scope.clients.push(ScopeClient { id, name });
        }
    }
    let projects: Vec<(Uuid, Uuid, String, String)> = sqlx::query_as(
        "SELECT s.user_id, p.id, p.key, p.name FROM staff_scope_projects s JOIN projects p ON p.id = s.project_id \
         WHERE s.user_id = ANY($1) ORDER BY p.key",
    )
    .bind(ids)
    .fetch_all(conn)
    .await?;
    for (user, id, key, name) in projects {
        if let Some(access) = access.get_mut(&user) {
            access.scope.projects.push(ScopeProject { id, key, name });
        }
    }
    Ok(access)
}

/// What a profile allows, with its row locked so that it cannot change or go before the caller's transaction ends. `None` when no
/// profile has the id.
pub async fn lock_profile(
    conn: &mut PgConnection,
    id: Uuid,
) -> Result<Option<Vec<Permission>>, AppError> {
    Ok(
        sqlx::query_scalar("SELECT permissions FROM profiles WHERE id = $1 FOR SHARE")
            .bind(id)
            .fetch_optional(conn)
            .await?,
    )
}

/// What an account may do now.
pub async fn permissions_of(
    conn: &mut PgConnection,
    user_id: Uuid,
) -> Result<Vec<Permission>, AppError> {
    let permissions: Option<Vec<Permission>> = sqlx::query_scalar(
        "SELECT p.permissions FROM users u JOIN profiles p ON p.id = u.profile_id WHERE u.id = $1",
    )
    .bind(user_id)
    .fetch_optional(conn)
    .await?;
    Ok(permissions.unwrap_or_default())
}

/// A profile and a scope that go together: the administrator, and whoever manages the team or the integrations, have the whole scope.
pub fn ensure_fit(
    profile: Uuid,
    permissions: &[Permission],
    scope: &Scope,
) -> Result<(), AppError> {
    let whole = profile == ADMIN_PROFILE || permissions.iter().any(|one| one.needs_whole_scope());
    if whole && !scope.all {
        return Err(AppError::field(
            "scope",
            "This profile manages the whole company, so its scope is everything.",
        ));
    }
    Ok(())
}

/// Writes the profile and the scope of an account of the team, with the role that goes with the profile.
pub async fn write(
    conn: &mut PgConnection,
    user_id: Uuid,
    profile: Uuid,
    scope: &Scope,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    let role = if profile == ADMIN_PROFILE {
        UserRole::Admin
    } else {
        UserRole::Member
    };
    sqlx::query(
        "UPDATE users SET profile_id = $2, role = $3, scope_all = $4, updated_at = $5 WHERE id = $1",
    )
    .bind(user_id)
    .bind(profile)
    .bind(role)
    .bind(scope.all)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    write_scope_rows(conn, user_id, scope).await
}

/// Writes the clients and the projects of a scope in place of the ones the account had.
async fn write_scope_rows(
    conn: &mut PgConnection,
    user_id: Uuid,
    scope: &Scope,
) -> Result<(), AppError> {
    for table in ["staff_scope_clients", "staff_scope_projects"] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE user_id = $1"
        )))
        .bind(user_id)
        .execute(&mut *conn)
        .await?;
    }
    let clients: Vec<Uuid> = scope.clients.iter().copied().collect();
    sqlx::query(
        "INSERT INTO staff_scope_clients (user_id, client_id) SELECT $1, id FROM unnest($2::uuid[]) AS id",
    )
    .bind(user_id)
    .bind(&clients)
    .execute(&mut *conn)
    .await?;
    let projects: Vec<Uuid> = scope.projects.iter().copied().collect();
    sqlx::query(
        "INSERT INTO staff_scope_projects (user_id, project_id) SELECT $1, id FROM unnest($2::uuid[]) AS id",
    )
    .bind(user_id)
    .bind(&projects)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_permission_is_listed_once_and_spelled_like_the_api() {
        assert_eq!(normalised(&Permission::ALL).len(), Permission::ALL.len());
        for permission in Permission::ALL {
            assert_eq!(
                serde_json::to_value(permission).expect("text"),
                permission.as_str()
            );
        }
    }

    #[test]
    fn a_profile_that_manages_the_company_needs_the_whole_scope() {
        let some = Scope {
            all: false,
            clients: BTreeSet::from([Uuid::from_u128(1)]),
            projects: BTreeSet::new(),
        };
        let custom = Uuid::from_u128(9);
        assert!(ensure_fit(custom, &[Permission::TicketsWork], &some).is_ok());
        assert!(ensure_fit(custom, &[Permission::TeamManage], &some).is_err());
        assert!(ensure_fit(custom, &[Permission::IntegrationsManage], &some).is_err());
        assert!(ensure_fit(custom, &[Permission::TeamManage], &Scope::whole()).is_ok());
        assert!(ensure_fit(ADMIN_PROFILE, &[], &some).is_err());
    }
}
