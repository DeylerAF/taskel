//! The caller of a request (SPEC section 3, milestone M1 rules: Actor). The extractor reads the bearer token, lets the
//! domain check it, and yields this value. Service functions take an `&Actor` and decide for themselves what it may do.

use axum::{
    extract::FromRequestParts,
    http::{header, request::Parts},
};
use chrono::Utc;
use chrono_tz::Tz;
use uuid::Uuid;

use crate::{
    auth::tokens,
    domain::{
        access::Permission,
        auth,
        common::{Locale, UserKind, UserRole, Via},
    },
    error::AppError,
    state::AppState,
};

/// The kind of token a request carried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Credential {
    /// A web or desktop session, by its id.
    Session(Uuid),
    /// A personal access token, by its id.
    PersonalToken(Uuid),
    /// An OAuth access token of a connected application (milestone M5-B), by the id of its grant. It acts on the MCP endpoint
    /// only, and it is no session: credential management and consent need one.
    OAuth(Uuid),
}

/// Who is calling, as resolved from a valid, open token and an active account.
#[derive(Debug, Clone, PartialEq)]
pub struct Actor {
    pub user_id: Uuid,
    pub kind: UserKind,
    pub role: UserRole,
    /// The client of a client user; `None` for staff.
    pub client_id: Option<Uuid>,
    /// What the profile of a person of the team allows (docs/permissions.md). Empty for a client user.
    pub permissions: Vec<Permission>,
    /// True when a person of the team sees the whole company. When false, `access::sees` says what it sees.
    pub scope_all: bool,
    pub via: Via,
    /// The name of the MCP client, when the call comes from one (milestone M2).
    pub client_label: Option<String>,
    pub locale: Locale,
    pub tz: Tz,
    pub credential: Credential,
}

impl Actor {
    /// Admins and members pass; client users are `forbidden`.
    pub fn require_staff(&self) -> Result<(), AppError> {
        if self.kind == UserKind::Staff {
            Ok(())
        } else {
            Err(AppError::Forbidden)
        }
    }

    /// True when the profile of the caller allows `permission`.
    pub fn can(&self, permission: Permission) -> bool {
        self.kind == UserKind::Staff && self.permissions.contains(&permission)
    }

    /// Passes when the profile of the caller allows `permission`; a client user never does.
    pub fn require(&self, permission: Permission) -> Result<(), AppError> {
        if self.can(permission) {
            Ok(())
        } else {
            Err(AppError::Forbidden)
        }
    }

    /// Passes when the caller may do everything in `permissions`: nobody gives, or takes over, more than they have.
    pub fn require_all(&self, permissions: &[Permission]) -> Result<(), AppError> {
        permissions.iter().try_for_each(|one| self.require(*one))
    }

    /// The id of the session that made the request. A personal token and an OAuth token are `forbidden`: credential management
    /// and consent need a session, so a leaked token cannot mint or outlive itself.
    pub fn require_session(&self) -> Result<Uuid, AppError> {
        match self.credential {
            Credential::Session(id) => Ok(id),
            Credential::PersonalToken(_) | Credential::OAuth(_) => Err(AppError::Forbidden),
        }
    }

    /// `permission`, asked from a session. A personal token is refused whatever the profile of its person: the administration panel
    /// and the access of the team are changed by somebody who signed in (milestone M6-S).
    pub fn require_in_session(&self, permission: Permission) -> Result<(), AppError> {
        self.require_session()?;
        self.require(permission)
    }
}

impl FromRequestParts<AppState> for Actor {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let value = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .ok_or(AppError::Unauthorized)?;
        let token = tokens::from_authorization(value).ok_or(AppError::Unauthorized)?;
        auth::authenticate(&state.db, token, Utc::now()).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn actor(
        kind: UserKind,
        role: UserRole,
        client_id: Option<Uuid>,
        credential: Credential,
    ) -> Actor {
        Actor {
            user_id: Uuid::nil(),
            kind,
            role,
            client_id,
            permissions: Permission::of_role(role),
            scope_all: true,
            via: Via::Web,
            client_label: None,
            locale: Locale::Es,
            tz: chrono_tz::UTC,
            credential,
        }
    }

    fn session() -> Credential {
        Credential::Session(Uuid::nil())
    }

    #[test]
    fn only_staff_pass_the_staff_check() {
        let staff = actor(UserKind::Staff, UserRole::Member, None, session());
        let client = actor(
            UserKind::Client,
            UserRole::ClientAdmin,
            Some(Uuid::nil()),
            session(),
        );

        assert!(staff.require_staff().is_ok());
        assert!(matches!(client.require_staff(), Err(AppError::Forbidden)));
    }

    #[test]
    fn a_permission_comes_from_the_profile_and_never_from_being_a_client() {
        let admin = actor(UserKind::Staff, UserRole::Admin, None, session());
        let member = actor(UserKind::Staff, UserRole::Member, None, session());
        let mut client = actor(
            UserKind::Client,
            UserRole::ClientAdmin,
            Some(Uuid::nil()),
            session(),
        );
        client.permissions = Permission::ALL.to_vec();

        assert!(admin.require(Permission::TeamManage).is_ok());
        assert!(member.require(Permission::TicketsWork).is_ok());
        assert!(matches!(
            member.require(Permission::TeamManage),
            Err(AppError::Forbidden)
        ));
        assert!(client.require(Permission::TicketsWork).is_err());
        assert!(admin.require_all(&member.permissions).is_ok());
        assert!(member.require_all(&admin.permissions).is_err());
    }

    #[test]
    fn a_personal_token_has_no_session_to_manage() {
        let session_actor = actor(UserKind::Staff, UserRole::Admin, None, session());
        let token_actor = actor(
            UserKind::Staff,
            UserRole::Admin,
            None,
            Credential::PersonalToken(Uuid::nil()),
        );

        assert_eq!(session_actor.require_session().ok(), Some(Uuid::nil()));
        assert!(matches!(
            token_actor.require_session(),
            Err(AppError::Forbidden)
        ));
    }

    #[test]
    fn an_oauth_caller_has_no_session_either() {
        let oauth_actor = actor(
            UserKind::Staff,
            UserRole::Admin,
            None,
            Credential::OAuth(Uuid::nil()),
        );

        assert!(matches!(
            oauth_actor.require_session(),
            Err(AppError::Forbidden)
        ));
        assert!(
            oauth_actor.require_staff().is_ok(),
            "the staff member's own rights"
        );
    }
}
