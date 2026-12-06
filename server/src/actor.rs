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

    /// Only admins pass.
    pub fn require_admin(&self) -> Result<(), AppError> {
        if self.kind == UserKind::Staff && self.role == UserRole::Admin {
            Ok(())
        } else {
            Err(AppError::Forbidden)
        }
    }

    /// The id of the session that made the request. A personal token and an OAuth token are `forbidden`: credential management
    /// and consent need a session, so a leaked token cannot mint or outlive itself.
    pub fn require_session(&self) -> Result<Uuid, AppError> {
        match self.credential {
            Credential::Session(id) => Ok(id),
            Credential::PersonalToken(_) | Credential::OAuth(_) => Err(AppError::Forbidden),
        }
    }

    /// The administration panel (milestone M6-S): an administrator with a session. A personal token is refused even for an
    /// administrator, and so is every member and client user.
    pub fn require_admin_session(&self) -> Result<(), AppError> {
        self.require_session()?;
        self.require_admin()
    }

    /// True when the caller may see `client_id`: every staff member, and the users of that client.
    pub fn can_access_client(&self, client_id: Uuid) -> bool {
        self.kind == UserKind::Staff || self.client_id == Some(client_id)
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
    fn only_admins_pass_the_admin_check() {
        let admin = actor(UserKind::Staff, UserRole::Admin, None, session());
        let member = actor(UserKind::Staff, UserRole::Member, None, session());

        assert!(admin.require_admin().is_ok());
        assert!(matches!(member.require_admin(), Err(AppError::Forbidden)));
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

    #[test]
    fn client_users_see_their_own_client_and_staff_see_every_client() {
        let acme = Uuid::from_u128(1);
        let globex = Uuid::from_u128(2);
        let client_admin = actor(
            UserKind::Client,
            UserRole::ClientAdmin,
            Some(acme),
            session(),
        );
        let member = actor(UserKind::Staff, UserRole::Member, None, session());

        assert!(client_admin.can_access_client(acme));
        assert!(!client_admin.can_access_client(globex));
        assert!(member.can_access_client(acme));
        assert!(member.can_access_client(globex));
    }
}
