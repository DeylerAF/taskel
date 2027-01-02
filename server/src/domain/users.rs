//! Users (milestone M1: data model, rules and permission table). This module holds the account rows, the DTOs the API
//! shows, the checks that decide whether a credential may act, and every change to an account. Each change writes its
//! activity rows in the same transaction. The HTTP handlers in `http::users` are thin adapters over these functions.

use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{PgConnection, PgPool};
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    actor::{Actor, Credential},
    auth::passwords,
    domain::{
        access::{self, AccessDto, Permission, Scope, ScopeInput},
        activity::{self, Entry},
        agents::AgentAutonomy,
        auth, clients,
        common::{InvitePurpose, Locale, Page, UserKind, UserRole, Via, search_pattern},
        invites, validation,
    },
    error::{AppError, unique_violation},
};

/// Time zone of a user who does not name one: the company's (the column default of `0002_identity.sql`).
pub const DEFAULT_TIMEZONE: &str = "America/Costa_Rica";

/// A user as the API shows it. It never carries the password hash.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UserDto {
    pub id: Uuid,
    pub email: String,
    pub name: String,
    pub kind: UserKind,
    pub role: UserRole,
    pub client_id: Option<Uuid>,
    pub client_name: Option<String>,
    pub locale: Locale,
    pub timezone: String,
    pub is_active: bool,
    pub has_password: bool,
    /// The autonomy of an agent (docs/agents.md); `None` for a person. People see an agent named as one.
    pub agent: Option<AgentAutonomy>,
    /// What the person may do and where (docs/permissions.md). Only whoever manages the team reads it; `None` for a client user.
    pub access: Option<AccessDto>,
    pub last_login_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

/// Body of `POST /users`. Unknown fields are refused. `profile_id` and `scope` are for the team: without them a member gets the
/// Member profile, and everybody the whole scope.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct CreateUser {
    pub email: String,
    pub name: String,
    pub kind: UserKind,
    pub role: UserRole,
    #[ts(optional = nullable)]
    pub client_id: Option<Uuid>,
    #[ts(optional = nullable)]
    pub locale: Option<Locale>,
    #[ts(optional = nullable)]
    pub timezone: Option<String>,
    #[ts(optional = nullable)]
    pub profile_id: Option<Uuid>,
    #[ts(optional = nullable)]
    pub scope: Option<ScopeInput>,
}

/// Answer of `POST /users`. The invitation link is shown once, to the person who created the user.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CreatedUser {
    pub user: UserDto,
    pub invite_url: String,
}

/// Body of `PATCH /users/{id}`. Every field is optional. `kind` and `client_id` never change, so they are not here.
/// Unknown fields are refused.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct UpdateUser {
    #[ts(optional = nullable)]
    pub name: Option<String>,
    #[ts(optional = nullable)]
    pub role: Option<UserRole>,
    #[ts(optional = nullable)]
    pub is_active: Option<bool>,
    #[ts(optional = nullable)]
    pub locale: Option<Locale>,
    #[ts(optional = nullable)]
    pub timezone: Option<String>,
    #[ts(optional = nullable)]
    pub profile_id: Option<Uuid>,
    #[ts(optional = nullable)]
    pub scope: Option<ScopeInput>,
}

/// A page of [`UserDto`]. Exported to `app/src/types/api` by `scripts/gen-types.sh`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UserList {
    pub items: Vec<UserDto>,
    pub total: i64,
}

/// Answer of `POST /users/{id}/invite`. The link is shown once, to the person who asked for it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct InviteLink {
    pub invite_url: String,
}

/// Filters of `GET /users`. They combine with AND. A client admin's list is always its own client's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UserFilter {
    pub kind: Option<UserKind>,
    pub client_id: Option<Uuid>,
    pub active: Option<bool>,
    /// Free text, matched against the name and the e-mail address without regard to case.
    pub q: Option<String>,
    /// `Some(false)` lists people only, `Some(true)` agents only (docs/agents.md), `None` both. The accounts page asks for people:
    /// agents are managed in `/admin/agents`. A choice of an assignee lists both.
    pub agent: Option<bool>,
}

/// A user to insert, already checked by the caller or by [`prepare`].
#[derive(Debug, Clone, PartialEq)]
pub struct NewUser {
    pub email: String,
    pub name: String,
    pub kind: UserKind,
    pub role: UserRole,
    pub client_id: Option<Uuid>,
    pub locale: Locale,
    pub timezone: String,
}

/// An account row with what the services need. It holds the password hash, so it is never serialised, and it has no
/// `Debug` output for the same reason.
#[derive(sqlx::FromRow)]
pub struct UserRow {
    pub id: Uuid,
    pub email: String,
    pub name: String,
    pub password_hash: Option<String>,
    pub kind: UserKind,
    pub role: UserRole,
    pub client_id: Option<Uuid>,
    pub client_name: Option<String>,
    pub client_active: Option<bool>,
    pub locale: Locale,
    pub timezone: String,
    pub is_active: bool,
    pub agent_autonomy: Option<AgentAutonomy>,
    pub last_login_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

impl UserRow {
    /// True when the account is active and, for a client user, its client is active too.
    pub fn can_sign_in(&self) -> bool {
        self.is_active && client_open(self.client_active)
    }
}

/// The columns that decide whether a credential may act. Credential queries flatten them into their own rows.
#[derive(sqlx::FromRow)]
pub struct AuthUser {
    pub user_id: Uuid,
    pub kind: UserKind,
    pub role: UserRole,
    pub client_id: Option<Uuid>,
    pub locale: Locale,
    pub timezone: String,
    pub user_active: bool,
    pub client_active: Option<bool>,
    pub scope_all: bool,
    /// What the profile of a person of the team allows; `None` for a client user.
    pub permissions: Option<Vec<Permission>>,
}

impl AuthUser {
    /// True when the account is active and, for a client user, its client is active too.
    pub fn may_act(&self) -> bool {
        self.user_active && client_open(self.client_active)
    }

    /// The actor of a request made with `credential`, reached through `via`.
    pub fn into_actor(self, via: Via, credential: Credential) -> Result<Actor, AppError> {
        let tz = self.timezone.parse::<Tz>().map_err(|_| {
            AppError::Internal(format!("stored time zone {:?} is unknown", self.timezone))
        })?;
        Ok(Actor {
            user_id: self.user_id,
            kind: self.kind,
            role: self.role,
            client_id: self.client_id,
            permissions: self.permissions.unwrap_or_default(),
            scope_all: self.scope_all,
            via,
            client_label: None,
            locale: self.locale,
            tz,
            credential,
        })
    }
}

/// A client that is missing (`None`) or active is open. Only an inactive client closes its users.
fn client_open(client_active: Option<bool>) -> bool {
    client_active != Some(false)
}

/// Reads an account by id. `None` when it does not exist.
pub async fn find_row(conn: &mut PgConnection, id: Uuid) -> Result<Option<UserRow>, AppError> {
    sqlx::query_as::<_, UserRow>(
        "SELECT u.id, u.email::text AS email, u.name, u.password_hash, u.kind, u.role, u.client_id, \
                c.name AS client_name, c.is_active AS client_active, u.locale, u.timezone, u.is_active, \
                u.agent_autonomy, u.last_login_at, u.created_at \
         FROM users u LEFT JOIN clients c ON c.id = u.client_id \
         WHERE u.id = $1",
    )
    .bind(id)
    .fetch_optional(conn)
    .await
    .map_err(AppError::from)
}

/// Reads an account by e-mail address, ignoring case. `None` when no account has it.
pub async fn find_row_by_email(
    conn: &mut PgConnection,
    email: &str,
) -> Result<Option<UserRow>, AppError> {
    sqlx::query_as::<_, UserRow>(
        "SELECT u.id, u.email::text AS email, u.name, u.password_hash, u.kind, u.role, u.client_id, \
                c.name AS client_name, c.is_active AS client_active, u.locale, u.timezone, u.is_active, \
                u.agent_autonomy, u.last_login_at, u.created_at \
         FROM users u LEFT JOIN clients c ON c.id = u.client_id \
         WHERE u.email = $1::citext",
    )
    .bind(email)
    .fetch_optional(conn)
    .await
    .map_err(AppError::from)
}

impl From<UserRow> for UserDto {
    fn from(row: UserRow) -> Self {
        Self {
            has_password: row.password_hash.is_some(),
            id: row.id,
            email: row.email,
            name: row.name,
            kind: row.kind,
            role: row.role,
            client_id: row.client_id,
            client_name: row.client_name,
            locale: row.locale,
            timezone: row.timezone,
            is_active: row.is_active,
            agent: row.agent_autonomy,
            access: None,
            last_login_at: row.last_login_at,
            created_at: row.created_at,
        }
    }
}

/// The API view of an account. `None` when it does not exist.
pub async fn find_dto(conn: &mut PgConnection, id: Uuid) -> Result<Option<UserDto>, AppError> {
    Ok(find_row(conn, id).await?.map(UserDto::from))
}

/// The API view of accounts for `actor`: whoever manages the team also reads the access of its people.
async fn shown(
    conn: &mut PgConnection,
    actor: &Actor,
    rows: Vec<UserRow>,
) -> Result<Vec<UserDto>, AppError> {
    let mut users: Vec<UserDto> = rows.into_iter().map(UserDto::from).collect();
    if actor.can(Permission::TeamManage) {
        let ids: Vec<Uuid> = users.iter().map(|user| user.id).collect();
        let mut access = access::access_of(conn, &ids).await?;
        for user in &mut users {
            user.access = access.remove(&user.id);
        }
    }
    Ok(users)
}

/// [`shown`] for one account that exists.
async fn shown_one(conn: &mut PgConnection, actor: &Actor, id: Uuid) -> Result<UserDto, AppError> {
    let row = find_row(&mut *conn, id).await?.into_iter().collect();
    shown(conn, actor, row)
        .await?
        .pop()
        .ok_or_else(|| AppError::Internal("a user of this transaction is missing".to_owned()))
}

/// Checks and normalises the input of a user: trimmed e-mail and name, a canonical time zone, and a role and client that
/// belong together.
pub fn prepare(new: NewUser) -> Result<NewUser, AppError> {
    check_kind_role_client(new.kind, new.role, new.client_id)?;
    Ok(NewUser {
        email: validation::email(&new.email)?,
        name: validation::name(&new.name)?,
        timezone: validation::timezone(&new.timezone)?.name().to_owned(),
        ..new
    })
}

/// A role must belong to the kind of user, and a client user needs a client while staff have none.
pub fn check_kind_role_client(
    kind: UserKind,
    role: UserRole,
    client_id: Option<Uuid>,
) -> Result<(), AppError> {
    if !role.fits(kind) {
        return Err(AppError::field(
            "role",
            "This role does not belong to this kind of user.",
        ));
    }
    match (kind, client_id) {
        (UserKind::Staff, None) | (UserKind::Client, Some(_)) => Ok(()),
        (UserKind::Staff, Some(_)) => Err(AppError::field(
            "client_id",
            "Staff users do not belong to a client.",
        )),
        (UserKind::Client, None) => Err(AppError::field(
            "client_id",
            "Choose the client of this user.",
        )),
    }
}

/// Inserts a user with the given password hash (`None` for no password yet) and returns its id. A person of the team starts with the
/// profile of its role and the whole scope. The e-mail address must
/// be free (a `conflict` otherwise).
async fn insert(
    conn: &mut PgConnection,
    new: &NewUser,
    password_hash: Option<&str>,
    now: DateTime<Utc>,
) -> Result<Uuid, AppError> {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO users (id, email, name, password_hash, kind, role, client_id, locale, timezone, \
                            is_active, created_at, updated_at, profile_id) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, true, $10, $10, $11)",
    )
    .bind(id)
    .bind(&new.email)
    .bind(&new.name)
    .bind(password_hash)
    .bind(new.kind)
    .bind(new.role)
    .bind(new.client_id)
    .bind(new.locale)
    .bind(&new.timezone)
    .bind(now)
    .bind(access::starting_profile(new.role))
    .execute(conn)
    .await
    .map_err(|err| unique_violation(err, "A user with this e-mail address already exists."))?;
    Ok(id)
}

/// Creates a user with no actor, on `conn`, and records `user.created` with the `system` via. The caller chooses the
/// transaction, so the operator's commands can create several accounts atomically. Checks the input with [`prepare`].
pub async fn bootstrap_on(
    conn: &mut PgConnection,
    new: NewUser,
    password_hash: Option<&str>,
    now: DateTime<Utc>,
) -> Result<Uuid, AppError> {
    let new = prepare(new)?;
    let id = insert(conn, &new, password_hash, now).await?;
    activity::record(
        conn,
        Entry {
            actor_id: None,
            via: Via::System,
            client_label: None,
            entity_type: "user",
            entity_id: Some(id),
            action: "user.created",
            data: json!({ "kind": new.kind, "role": new.role, "client_id": new.client_id }),
        },
        now,
    )
    .await?;
    Ok(id)
}

/// Locks the `users` table until the end of the transaction on `conn`, and returns how many accounts it holds. The
/// operator's `seed` checks emptiness with it, so two seeds cannot race.
pub async fn lock_and_count(conn: &mut PgConnection) -> Result<i64, AppError> {
    sqlx::query("LOCK TABLE users IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *conn)
        .await?;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(&mut *conn)
        .await?;
    Ok(count)
}

/// Creates a user with no actor and no password, in its own transaction (see [`bootstrap_on`]). Tests use it.
pub async fn bootstrap(db: &PgPool, new: NewUser, now: DateTime<Utc>) -> Result<Uuid, AppError> {
    let mut tx = db.begin().await?;
    let id = bootstrap_on(&mut tx, new, None, now).await?;
    tx.commit().await?;
    Ok(id)
}

/// Creates a user with a password, with no actor, in one transaction: the operator's `create-admin` command. The password
/// must pass the rules a person's own password passes, checked against the e-mail address before anything is written.
pub async fn bootstrap_with_password(
    db: &PgPool,
    new: NewUser,
    password: &str,
    now: DateTime<Utc>,
) -> Result<Uuid, AppError> {
    let new = prepare(new)?;
    validation::new_password("password", password, &new.email)?;
    let hash = passwords::hash_blocking(password.to_owned()).await?;
    let mut tx = db.begin().await?;
    let id = bootstrap_on(&mut tx, new, Some(&hash), now).await?;
    tx.commit().await?;
    Ok(id)
}

/// Creates a user on behalf of `actor` and issues the invitation that lets the user set a password.
///
/// Whoever manages the team creates its people, with a profile that allows nothing the caller may not do. Whoever manages the accounts
/// of the clients creates the users of the clients of their scope. A client admin creates client users in their own client and cannot
/// touch another client (`not_found`, so the other client does not show). Nobody else creates users. The invitation is a
/// credential, so the call needs a session: a personal token gets `forbidden`, whatever the role, so a leaked token
/// cannot add an account that signs in with a session of its own.
pub async fn create(
    db: &PgPool,
    actor: &Actor,
    input: CreateUser,
    web_url: &str,
    now: DateTime<Utc>,
) -> Result<CreatedUser, AppError> {
    actor.require_session()?;
    authorize_create(actor, input.kind, input.role, input.client_id)?;
    let (profile_id, scope) = (input.profile_id, input.scope);
    let new = prepare(NewUser {
        email: input.email,
        name: input.name,
        kind: input.kind,
        role: input.role,
        client_id: input.client_id,
        locale: input.locale.unwrap_or(Locale::Es),
        timezone: input
            .timezone
            .unwrap_or_else(|| DEFAULT_TIMEZONE.to_owned()),
    })?;

    let mut tx = db.begin().await?;
    if let Some(client_id) = new.client_id {
        let exists = clients::find(&mut tx, client_id).await?.is_some();
        // A client outside the scope of the caller is the same as one that does not exist.
        if !exists || !access::actor_sees(&mut tx, actor, Some(client_id), None).await? {
            return Err(AppError::field("client_id", "Choose an existing client."));
        }
    }
    let given = match access::starting_profile(new.role) {
        Some(starting) => {
            let profile = profile_for(Some(new.role), profile_id, starting)?;
            let scope = match &scope {
                Some(scope) => access::checked_scope(&mut tx, scope).await?,
                None => Scope::whole(),
            };
            check_given(&mut tx, actor, profile, &scope).await?;
            Some((profile, scope))
        }
        None => {
            refuse_access(profile_id, scope.as_ref())?;
            None
        }
    };
    let user_id = insert(&mut tx, &new, None, now).await?;
    let mut data = json!({ "kind": new.kind, "role": new.role, "client_id": new.client_id });
    if let Some((profile, scope)) = &given {
        access::write(&mut tx, user_id, *profile, scope, now).await?;
        data["access"] = json!(
            access::access_of(&mut tx, &[user_id])
                .await?
                .remove(&user_id)
        );
    }
    let invite = invites::issue(&mut tx, user_id, Some(actor.user_id), web_url, now).await?;
    activity::record(
        &mut tx,
        Entry {
            actor_id: Some(actor.user_id),
            via: actor.via,
            client_label: actor.client_label.as_deref(),
            entity_type: "user",
            entity_id: Some(user_id),
            action: "user.created",
            data,
        },
        now,
    )
    .await?;
    activity::record(
        &mut tx,
        Entry {
            actor_id: Some(actor.user_id),
            via: actor.via,
            client_label: actor.client_label.as_deref(),
            entity_type: "user",
            entity_id: Some(user_id),
            action: "user.invited",
            data: json!({ "purpose": invite.purpose, "expires_at": invite.expires_at }),
        },
        now,
    )
    .await?;
    let user = shown_one(&mut tx, actor, user_id).await?;
    tx.commit().await?;
    Ok(CreatedUser {
        user,
        invite_url: invite.url,
    })
}

/// The creation rules of the permission matrix (milestone M1).
fn authorize_create(
    actor: &Actor,
    kind: UserKind,
    role: UserRole,
    client_id: Option<Uuid>,
) -> Result<(), AppError> {
    match (actor.kind, actor.role) {
        (UserKind::Staff, _) => actor.require(managing(kind)),
        (UserKind::Client, UserRole::ClientAdmin) => {
            if kind != UserKind::Client || role != UserRole::ClientUser {
                return Err(AppError::Forbidden);
            }
            match client_id {
                Some(id) if actor.client_id != Some(id) => Err(AppError::NotFound),
                _ => Ok(()),
            }
        }
        (UserKind::Client, _) => Err(AppError::Forbidden),
    }
}

/// What a person of the team needs to manage the accounts of `kind`.
fn managing(kind: UserKind) -> Permission {
    match kind {
        UserKind::Staff => Permission::TeamManage,
        UserKind::Client => Permission::ClientAccounts,
    }
}

/// The profile of a request about a person of the team: the one it names, or `otherwise`. A role in the same request must be the one of
/// the profile: `admin` is the Administrator profile, and `member` any other.
fn profile_for(
    role: Option<UserRole>,
    profile: Option<Uuid>,
    otherwise: Uuid,
) -> Result<Uuid, AppError> {
    let profile = profile.unwrap_or(otherwise);
    if role.is_some_and(|role| (role == UserRole::Admin) != (profile == access::ADMIN_PROFILE)) {
        return Err(AppError::field(
            "role",
            "This role does not go with this profile.",
        ));
    }
    Ok(profile)
}

/// A client user has no profile and no scope: its client and its role decide.
fn refuse_access(profile: Option<Uuid>, scope: Option<&ScopeInput>) -> Result<(), AppError> {
    let field = if profile.is_some() {
        "profile_id"
    } else if scope.is_some() {
        "scope"
    } else {
        return Ok(());
    };
    Err(AppError::field(field, "This is only for the team."))
}

/// Checks the profile and the scope that `actor` gives to somebody: the profile exists, goes with the scope and allows nothing that the
/// actor may not do. The actor manages the team, so its own scope is the whole company and holds any other.
async fn check_given(
    conn: &mut PgConnection,
    actor: &Actor,
    profile: Uuid,
    scope: &Scope,
) -> Result<(), AppError> {
    let permissions = access::lock_profile(conn, profile)
        .await?
        .ok_or_else(|| AppError::field("profile_id", "Choose an existing profile."))?;
    actor.require_all(&permissions)?;
    access::ensure_fit(profile, &permissions, scope)
}

/// The clients a user list covers. Staff see the team and the users of the clients of their scope, optionally one client. A client admin sees its own client only:
/// asking for another client is `not_found`. A client user may not list users at all.
fn list_scope(actor: &Actor, requested: Option<Uuid>) -> Result<Option<Uuid>, AppError> {
    match (actor.kind, actor.role) {
        (UserKind::Staff, _) => Ok(requested),
        (UserKind::Client, UserRole::ClientAdmin) => match requested {
            Some(client_id) if Some(client_id) != actor.client_id => Err(AppError::NotFound),
            _ => Ok(actor.client_id),
        },
        (UserKind::Client, _) => Err(AppError::Forbidden),
    }
}

/// A client actor sees the accounts of its own client only. Staff see the team and the users of the clients of their scope. Any other
/// account is `not_found`.
async fn ensure_visible(
    conn: &mut PgConnection,
    actor: &Actor,
    target: &UserRow,
) -> Result<(), AppError> {
    match (actor.kind, target.client_id) {
        (UserKind::Staff, Some(client_id)) => clients::ensure_visible(conn, actor, client_id).await,
        (UserKind::Staff, None) => Ok(()),
        (UserKind::Client, client_id) if client_id == actor.client_id => Ok(()),
        (UserKind::Client, _) => Err(AppError::NotFound),
    }
}

/// A person of the team may change, or issue a link for, the account of `target`: a client user with [`Permission::ClientAccounts`] and
/// its whole client in the scope, and a person of the team with [`Permission::TeamManage`] and everything that person may do.
async fn ensure_manages(
    conn: &mut PgConnection,
    actor: &Actor,
    target: &UserRow,
) -> Result<(), AppError> {
    actor.require(managing(target.kind))?;
    match target.client_id {
        Some(client_id) => clients::ensure_whole(conn, actor, client_id).await,
        None => actor.require_all(&access::permissions_of(conn, target.id).await?),
    }
}

/// The active staff accounts, for choosing an assignee (`list_team_members`). Staff only: a client account gets
/// `forbidden` whatever its role, because the staff of the company are not a client's business. `q` narrows the list.
pub async fn team_members(
    db: &PgPool,
    actor: &Actor,
    q: Option<String>,
    page: Page,
) -> Result<UserList, AppError> {
    actor.require_staff()?;
    list(
        db,
        actor,
        UserFilter {
            kind: Some(UserKind::Staff),
            client_id: None,
            active: Some(true),
            q,
            agent: None,
        },
        page,
    )
    .await
}

/// Lists accounts, ordered by name, one page at a time. Staff see the team and the users of the clients of their scope. A client admin sees its own client's
/// accounts. A client user gets `forbidden`.
pub async fn list(
    db: &PgPool,
    actor: &Actor,
    filter: UserFilter,
    page: Page,
) -> Result<UserList, AppError> {
    let client_scope = list_scope(actor, filter.client_id)?;
    let search = search_pattern(filter.q.as_deref())?;
    let sees = format!(
        "(u.client_id IS NULL OR {})",
        access::sees_client(actor, "u.client_id")
    );
    let total: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT count(*) FROM users u \
         WHERE ($1::uuid IS NULL OR u.client_id = $1) \
           AND ($2::text IS NULL OR u.kind = $2) \
           AND ($3::bool IS NULL OR u.is_active = $3) \
           AND ($4::text IS NULL OR u.name ILIKE $4 OR u.email::text ILIKE $4) \
           AND ($5::bool IS NULL OR (u.agent_autonomy IS NOT NULL) = $5) AND {sees}"
    )))
    .bind(client_scope)
    .bind(filter.kind)
    .bind(filter.active)
    .bind(search.as_deref())
    .bind(filter.agent)
    .fetch_one(db)
    .await?;
    let rows = sqlx::query_as::<_, UserRow>(sqlx::AssertSqlSafe(format!(
        "SELECT u.id, u.email::text AS email, u.name, u.password_hash, u.kind, u.role, u.client_id, \
                c.name AS client_name, c.is_active AS client_active, u.locale, u.timezone, u.is_active, \
                u.agent_autonomy, u.last_login_at, u.created_at \
         FROM users u LEFT JOIN clients c ON c.id = u.client_id \
         WHERE ($1::uuid IS NULL OR u.client_id = $1) \
           AND ($2::text IS NULL OR u.kind = $2) \
           AND ($3::bool IS NULL OR u.is_active = $3) \
           AND ($4::text IS NULL OR u.name ILIKE $4 OR u.email::text ILIKE $4) \
           AND ($7::bool IS NULL OR (u.agent_autonomy IS NOT NULL) = $7) AND {sees} \
         ORDER BY u.name, u.id \
         LIMIT $5 OFFSET $6"
    )))
    .bind(client_scope)
    .bind(filter.kind)
    .bind(filter.active)
    .bind(search.as_deref())
    .bind(page.limit)
    .bind(page.offset)
    .bind(filter.agent)
    .fetch_all(db)
    .await?;
    Ok(UserList {
        items: shown(&mut *db.acquire().await?, actor, rows).await?,
        total,
    })
}

/// Reads one account. Staff read the team and the users of the clients of their scope, and a client admin reads its own client's accounts. Anything else in
/// scope is `not_found`. A client user may not read accounts: its own account is `/auth/me`, so it gets `forbidden`
/// for an account of its own client.
pub async fn read(db: &PgPool, actor: &Actor, id: Uuid) -> Result<UserDto, AppError> {
    let mut conn = db.acquire().await?;
    let row = find_row(&mut conn, id).await?.ok_or(AppError::NotFound)?;
    ensure_visible(&mut conn, actor, &row).await?;
    if actor.kind == UserKind::Client && actor.role == UserRole::ClientUser {
        return Err(AppError::Forbidden);
    }
    shown_one(&mut conn, actor, id).await
}

/// Edits an account. Whoever manages the team changes the account of a person who may do nothing more than they may, and whoever manages
/// the accounts of the clients the ones of their scope, within the safety rails below. A client admin changes only the name and the
/// active flag of a client user of its own client. Everyone else gets `forbidden`, and an account outside the caller's scope is
/// `not_found`. A new role, profile or scope of a person of the team needs a session.
///
/// Safety rails (`conflict`): nobody deactivates their own account or changes their own access, and the last active admin cannot be
/// deactivated or demoted. Deactivating an account revokes its sessions and personal tokens in the same transaction.
/// Only the fields that really change are written, and each kind of change is recorded once.
pub async fn update(
    db: &PgPool,
    actor: &Actor,
    id: Uuid,
    input: UpdateUser,
    now: DateTime<Utc>,
) -> Result<UserDto, AppError> {
    let mut tx = db.begin().await?;
    // Before the account is read: every change that could leave no active admin takes this lock first, so two of them
    // cannot both count the other admins before either one commits.
    lock_active_admins(&mut tx).await?;
    let current = find_row(&mut tx, id).await?.ok_or(AppError::NotFound)?;
    ensure_visible(&mut tx, actor, &current).await?;
    // An agent is changed in `/admin/agents` (docs/agents.md), so the account endpoints do not find it.
    if current.agent_autonomy.is_some() {
        return Err(AppError::NotFound);
    }
    authorize_update(&mut tx, actor, &current, &input).await?;

    let name = input.name.as_deref().map(validation::name).transpose()?;
    let timezone = input
        .timezone
        .as_deref()
        .map(validation::timezone)
        .transpose()?
        .map(|zone| zone.name().to_owned());
    if input.role.is_some_and(|role| !role.fits(current.kind)) {
        return Err(AppError::field(
            "role",
            "This role does not belong to this kind of user.",
        ));
    }
    let next_name = name.unwrap_or_else(|| current.name.clone());
    let access = match current.kind {
        UserKind::Staff => AccessChange::read(&mut tx, actor, &current, &input).await?,
        UserKind::Client => {
            refuse_access(input.profile_id, input.scope.as_ref())?;
            None
        }
    };
    let next_role = match &access {
        Some(change) => change.role(),
        None if current.kind == UserKind::Client => input.role.unwrap_or(current.role),
        None => current.role,
    };
    let next_locale = input.locale.unwrap_or(current.locale);
    let next_timezone = timezone.unwrap_or_else(|| current.timezone.clone());
    let next_active = input.is_active.unwrap_or(current.is_active);

    if id == actor.user_id {
        if !next_active {
            return Err(AppError::Conflict(
                "You cannot deactivate your own account.".to_owned(),
            ));
        }
        if access.is_some() {
            return Err(AppError::Conflict(
                "You cannot change your own access.".to_owned(),
            ));
        }
    }
    let is_active_admin =
        current.kind == UserKind::Staff && current.role == UserRole::Admin && current.is_active;
    let loses_admin_rights = is_active_admin && (!next_active || next_role != UserRole::Admin);
    if loses_admin_rights && other_active_admins(&mut tx, id).await? == 0 {
        return Err(AppError::Conflict(
            "At least one active admin must remain.".to_owned(),
        ));
    }

    let mut changed = Vec::new();
    if next_name != current.name {
        changed.push("name");
    }
    if next_role != current.role {
        changed.push("role");
    }
    if next_locale != current.locale {
        changed.push("locale");
    }
    if next_timezone != current.timezone {
        changed.push("timezone");
    }
    let mut data = json!({});
    if let Some(change) = access {
        change.push_fields(&mut changed);
        let before = access::access_of(&mut tx, &[id]).await?.remove(&id);
        access::write(&mut tx, id, change.profile, &change.scope, now).await?;
        let after = access::access_of(&mut tx, &[id]).await?.remove(&id);
        data["access"] = json!({ "old": before, "new": after });
    }
    data["fields"] = json!(changed);
    if !changed.is_empty() {
        sqlx::query(
            "UPDATE users SET name = $2, role = $3, locale = $4, timezone = $5, updated_at = $6 WHERE id = $1",
        )
        .bind(id)
        .bind(&next_name)
        .bind(next_role)
        .bind(next_locale)
        .bind(&next_timezone)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        activity::record(
            &mut tx,
            Entry {
                actor_id: Some(actor.user_id),
                via: actor.via,
                client_label: actor.client_label.as_deref(),
                entity_type: "user",
                entity_id: Some(id),
                action: "user.updated",
                data,
            },
            now,
        )
        .await?;
    }
    if next_active != current.is_active {
        sqlx::query("UPDATE users SET is_active = $2, updated_at = $3 WHERE id = $1")
            .bind(id)
            .bind(next_active)
            .bind(now)
            .execute(&mut *tx)
            .await?;
        let action = if next_active {
            "user.activated"
        } else {
            auth::revoke_user_credentials(&mut tx, id, now).await?;
            "user.deactivated"
        };
        activity::record(
            &mut tx,
            Entry {
                actor_id: Some(actor.user_id),
                via: actor.via,
                client_label: actor.client_label.as_deref(),
                entity_type: "user",
                entity_id: Some(id),
                action,
                data: json!({}),
            },
            now,
        )
        .await?;
    }
    let user = shown_one(&mut tx, actor, id).await?;
    tx.commit().await?;
    Ok(user)
}

/// The profile and the scope that a request gives to a person of the team, when they are not the ones the person has.
struct AccessChange {
    profile: Uuid,
    scope: Scope,
    /// The ones the person has now.
    old_profile: Uuid,
    old_scope: Scope,
}

impl AccessChange {
    /// Reads and checks the change that `input` asks for; `None` when the access stays as it is. Without a profile, the role
    /// `admin` is the Administrator profile, and `member` takes an administrator to the Member profile and leaves anybody else. The
    /// Administrator profile brings the whole scope.
    async fn read(
        conn: &mut PgConnection,
        actor: &Actor,
        current: &UserRow,
        input: &UpdateUser,
    ) -> Result<Option<Self>, AppError> {
        let old_profile: Uuid = sqlx::query_scalar("SELECT profile_id FROM users WHERE id = $1")
            .bind(current.id)
            .fetch_one(&mut *conn)
            .await?;
        let old_scope = access::scope_of(&mut *conn, current.id).await?;
        let otherwise = match input.role {
            Some(role) if role != current.role => {
                access::starting_profile(role).unwrap_or(old_profile)
            }
            _ => old_profile,
        };
        let profile = profile_for(input.role, input.profile_id, otherwise)?;
        let scope = match &input.scope {
            Some(scope) => access::checked_scope(&mut *conn, scope).await?,
            None if profile == access::ADMIN_PROFILE => Scope::whole(),
            None => old_scope.clone(),
        };
        if profile == old_profile && scope == old_scope {
            return Ok(None);
        }
        actor.require_session()?;
        check_given(conn, actor, profile, &scope).await?;
        Ok(Some(Self {
            profile,
            scope,
            old_profile,
            old_scope,
        }))
    }

    fn role(&self) -> UserRole {
        if self.profile == access::ADMIN_PROFILE {
            UserRole::Admin
        } else {
            UserRole::Member
        }
    }

    /// Names what changes, for the activity log.
    fn push_fields(&self, changed: &mut Vec<&'static str>) {
        if self.profile != self.old_profile {
            changed.push("profile");
        }
        if self.scope != self.old_scope {
            changed.push("scope");
        }
    }
}

/// The update rules of the permission table, decided before any value is read.
async fn authorize_update(
    conn: &mut PgConnection,
    actor: &Actor,
    target: &UserRow,
    input: &UpdateUser,
) -> Result<(), AppError> {
    match (actor.kind, actor.role) {
        (UserKind::Staff, _) => ensure_manages(conn, actor, target).await,
        (UserKind::Client, UserRole::ClientAdmin) => {
            let only_name_and_active = input.role.is_none()
                && input.locale.is_none()
                && input.timezone.is_none()
                && input.profile_id.is_none()
                && input.scope.is_none();
            if target.role == UserRole::ClientUser && only_name_and_active {
                Ok(())
            } else {
                Err(AppError::Forbidden)
            }
        }
        _ => Err(AppError::Forbidden),
    }
}

/// Locks the rows of the active staff admins until the end of the transaction on `conn`. They are locked in id order, so
/// two transactions that lock them never wait for each other in a cycle. `FOR NO KEY UPDATE` rather than `FOR UPDATE`:
/// the rows change only in non-key columns, and a plain `FOR UPDATE` would block the foreign-key checks (`FOR KEY SHARE`)
/// of every activity row that names an admin, which can deadlock with a request that holds an account row.
async fn lock_active_admins(conn: &mut PgConnection) -> Result<(), AppError> {
    sqlx::query(
        "SELECT id FROM users WHERE kind = 'staff' AND role = 'admin' AND is_active \
         ORDER BY id FOR NO KEY UPDATE",
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Locks the row of one account until the end of the transaction on `conn`, so that the decisions that depend on the
/// account (issuing or accepting its links, changing it) cannot interleave. The same lock mode as [`lock_active_admins`].
pub async fn lock_row(conn: &mut PgConnection, id: Uuid) -> Result<(), AppError> {
    sqlx::query("SELECT id FROM users WHERE id = $1 FOR NO KEY UPDATE")
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

/// The number of active staff admins other than `id`.
async fn other_active_admins(conn: &mut PgConnection, id: Uuid) -> Result<i64, AppError> {
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM users WHERE kind = 'staff' AND role = 'admin' AND is_active AND id <> $1",
    )
    .bind(id)
    .fetch_one(conn)
    .await?;
    Ok(count)
}

/// Issues a new invitation or reset link for an account and cancels its earlier unused links, so only the newest one
/// works. Whoever may change the account may do it (see [`update`]). A client admin may do it for a client user of its own client who has no
/// password yet. A reset (for an account that has a password) is for staff only: its link signs the holder in as the
/// account, so a client admin could otherwise take over a colleague's account. Anyone else gets `forbidden`, and an
/// account outside the caller's scope is `not_found`. The link is a credential, so the call needs a session.
pub async fn invite(
    db: &PgPool,
    actor: &Actor,
    id: Uuid,
    web_url: &str,
    now: DateTime<Utc>,
) -> Result<InviteLink, AppError> {
    actor.require_session()?;
    let mut tx = db.begin().await?;
    // The account is locked before it is read, so the decision below and the link that follows see one state, and two
    // invitations for one account run one after the other (the second one replaces the first).
    lock_row(&mut tx, id).await?;
    let target = find_row(&mut tx, id).await?.ok_or(AppError::NotFound)?;
    ensure_visible(&mut tx, actor, &target).await?;
    // An agent has no password and never signs in, so it gets no link (docs/agents.md).
    if target.agent_autonomy.is_some() {
        return Err(AppError::NotFound);
    }
    match (actor.kind, actor.role) {
        (UserKind::Staff, _) => ensure_manages(&mut tx, actor, &target).await?,
        (UserKind::Client, UserRole::ClientAdmin)
            if target.role == UserRole::ClientUser && target.password_hash.is_none() => {}
        _ => return Err(AppError::Forbidden),
    }
    let invite = invites::issue(&mut tx, id, Some(actor.user_id), web_url, now).await?;
    activity::record(
        &mut tx,
        Entry {
            actor_id: Some(actor.user_id),
            via: actor.via,
            client_label: actor.client_label.as_deref(),
            entity_type: "user",
            entity_id: Some(id),
            action: "user.invited",
            data: json!({ "purpose": invite.purpose, "expires_at": invite.expires_at }),
        },
        now,
    )
    .await?;
    tx.commit().await?;
    Ok(InviteLink {
        invite_url: invite.url,
    })
}

/// Stores a new password hash and the time of the change.
pub async fn set_password_hash(
    conn: &mut PgConnection,
    id: Uuid,
    hash: &str,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    sqlx::query("UPDATE users SET password_hash = $2, updated_at = $3 WHERE id = $1")
        .bind(id)
        .bind(hash)
        .bind(now)
        .execute(conn)
        .await?;
    Ok(())
}

/// Records a successful sign-in.
pub async fn touch_last_login(
    conn: &mut PgConnection,
    id: Uuid,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    sqlx::query("UPDATE users SET last_login_at = $2 WHERE id = $1")
        .bind(id)
        .bind(now)
        .execute(conn)
        .await?;
    Ok(())
}

/// Stores the name, language and time zone of an account.
pub async fn update_profile(
    conn: &mut PgConnection,
    id: Uuid,
    name: &str,
    locale: Locale,
    timezone: &str,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    sqlx::query(
        "UPDATE users SET name = $2, locale = $3, timezone = $4, updated_at = $5 WHERE id = $1",
    )
    .bind(id)
    .bind(name)
    .bind(locale)
    .bind(timezone)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

/// The purpose a new invitation of `user` gets: a first password for a user without one, a reset otherwise.
pub fn purpose_for(has_password: bool) -> InvitePurpose {
    if has_password {
        InvitePurpose::Reset
    } else {
        InvitePurpose::Invite
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn purpose_follows_whether_the_user_has_a_password() {
        assert_eq!(purpose_for(false), InvitePurpose::Invite);
        assert_eq!(purpose_for(true), InvitePurpose::Reset);
    }

    #[test]
    fn a_client_must_have_a_client_and_staff_must_not() {
        let acme = Some(Uuid::nil());

        assert!(check_kind_role_client(UserKind::Staff, UserRole::Member, None).is_ok());
        assert!(check_kind_role_client(UserKind::Client, UserRole::ClientUser, acme).is_ok());
        assert!(check_kind_role_client(UserKind::Staff, UserRole::Admin, acme).is_err());
        assert!(check_kind_role_client(UserKind::Client, UserRole::ClientUser, None).is_err());
        assert!(check_kind_role_client(UserKind::Staff, UserRole::ClientUser, None).is_err());
    }

    #[test]
    fn prepare_normalises_the_input() {
        let prepared = prepare(NewUser {
            email: " ana@acme.test ".to_owned(),
            name: " Ana Mora ".to_owned(),
            kind: UserKind::Staff,
            role: UserRole::Member,
            client_id: None,
            locale: Locale::En,
            timezone: "America/Costa_Rica".to_owned(),
        })
        .expect("valid");

        assert_eq!(prepared.email, "ana@acme.test");
        assert_eq!(prepared.name, "Ana Mora");
        assert_eq!(prepared.timezone, "America/Costa_Rica");
    }

    #[test]
    fn a_closed_client_closes_its_users_and_a_missing_one_does_not() {
        assert!(client_open(None));
        assert!(client_open(Some(true)));
        assert!(!client_open(Some(false)));
    }
}
