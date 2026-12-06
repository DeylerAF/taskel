//! Vocabulary shared by the identity services and their DTOs (milestone M1). Each enum is a `text` column with a CHECK
//! constraint in `0002_identity.sql` (SPEC section 3) and serialises to the same string the API uses.

use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

use crate::{domain::validation, error::AppError};

/// Company staff or the users of one client organisation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum UserKind {
    Staff,
    Client,
}

/// Roles. Staff hold `admin` or `member`; client users hold `client_admin` or `client_user`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum UserRole {
    Admin,
    Member,
    ClientAdmin,
    ClientUser,
}

impl UserRole {
    /// True when the role belongs to `kind`: staff roles for staff, client roles for client users.
    pub fn fits(self, kind: UserKind) -> bool {
        matches!(
            (kind, self),
            (UserKind::Staff, Self::Admin | Self::Member)
                | (UserKind::Client, Self::ClientAdmin | Self::ClientUser)
        )
    }
}

/// Languages of the interface and of the e-mails (`es` is the default).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum Locale {
    Es,
    En,
}

/// How a session is opened: from the web app or from the desktop app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum SessionVia {
    Web,
    Desktop,
}

/// How a request reached the server. The activity log records it for every row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum Via {
    Web,
    Desktop,
    Api,
    Mcp,
    Assistant,
    System,
}

impl From<SessionVia> for Via {
    fn from(via: SessionVia) -> Self {
        match via {
            SessionVia::Web => Self::Web,
            SessionVia::Desktop => Self::Desktop,
        }
    }
}

/// What an invitation link is for: a first password (`invite`) or a new one (`reset`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum InvitePurpose {
    Invite,
    Reset,
}

/// Largest page a list returns (SPEC section 3). A larger `limit` is reduced to this.
pub const MAX_LIMIT: i64 = 200;

/// Page size of a list request without `limit`.
pub const DEFAULT_LIMIT: i64 = 50;

/// A page of a list: `limit` rows after `offset`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Page {
    pub limit: i64,
    pub offset: i64,
}

impl Page {
    /// Builds the page of a list request. A missing limit is 50 and a limit above 200 becomes 200. A limit below 1
    /// and a negative offset are validation errors.
    pub fn new(limit: Option<i64>, offset: Option<i64>) -> Result<Self, AppError> {
        let limit = limit.unwrap_or(DEFAULT_LIMIT);
        if limit < 1 {
            return Err(AppError::field("limit", "Use a number from 1 to 200."));
        }
        let offset = offset.unwrap_or(0);
        if offset < 0 {
            return Err(AppError::field("offset", "Use a number from 0 up."));
        }
        Ok(Self {
            limit: limit.min(MAX_LIMIT),
            offset,
        })
    }
}

/// A field of a PATCH body that can be cleared (milestone M2). An absent field is `Keep`: leave it as it is. A `null` is
/// `Clear`. A value is `Set`. Serde's own `Option` reads `null` as absent, so these fields use this type, with
/// `#[serde(default)]` for the absent case.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Clearable<T> {
    #[default]
    Keep,
    Clear,
    Set(T),
}

impl<T> Clearable<T> {
    /// The value after the update: the current one when kept, nothing when cleared, the new value when set.
    pub fn apply(self, current: Option<T>) -> Option<T> {
        match self {
            Self::Keep => current,
            Self::Clear => None,
            Self::Set(value) => Some(value),
        }
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Clearable<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match Option::<T>::deserialize(deserializer)? {
            Some(value) => Self::Set(value),
            None => Self::Clear,
        })
    }
}

/// The `ILIKE` pattern of a free-text filter: the text, trimmed, with `\`, `%` and `_` escaped and wrapped in `%` on both
/// sides. `None` when the text is missing or blank, so the filter does not apply. A search text with a control character
/// (other than tab, line feed and carriage return) is `validation` on `q` (milestone M4-0S, item 2).
pub fn search_pattern(raw: Option<&str>) -> Result<Option<String>, AppError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    validation::no_control_characters("q", raw)?;
    let text = raw.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let mut pattern = String::with_capacity(text.len() + 2);
    pattern.push('%');
    for ch in text.chars() {
        if matches!(ch, '\\' | '%' | '_') {
            pattern.push('\\');
        }
        pattern.push(ch);
    }
    pattern.push('%');
    Ok(Some(pattern))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_text_is_trimmed_escaped_and_blank_means_no_filter() {
        assert_eq!(search_pattern(None).expect("valid"), None);
        assert_eq!(search_pattern(Some("   ")).expect("valid"), None);
        assert_eq!(
            search_pattern(Some(" a_b%\\c ")).expect("valid").as_deref(),
            Some("%a\\_b\\%\\\\c%")
        );
    }

    #[test]
    fn a_search_text_with_a_control_character_is_refused_on_q() {
        // A tab is a blank, which is no filter; NUL is refused on `q`.
        assert_eq!(search_pattern(Some("\t")).expect("valid"), None);
        let refused = search_pattern(Some("ab\0")).expect_err("refused");
        assert!(
            matches!(refused, AppError::Validation(ref fields) if fields.contains_key("q")),
            "{refused}"
        );
    }

    #[test]
    fn a_missing_limit_is_fifty_and_a_large_one_is_capped() {
        assert_eq!(
            Page::new(None, None).expect("valid"),
            Page {
                limit: 50,
                offset: 0
            }
        );
        assert_eq!(Page::new(Some(500), Some(10)).expect("valid").limit, 200);
        assert_eq!(Page::new(Some(7), None).expect("valid").limit, 7);
    }

    #[test]
    fn a_zero_limit_and_a_negative_offset_are_refused() {
        assert!(matches!(
            Page::new(Some(0), None),
            Err(AppError::Validation(fields)) if fields.contains_key("limit")
        ));
        assert!(matches!(
            Page::new(None, Some(-1)),
            Err(AppError::Validation(fields)) if fields.contains_key("offset")
        ));
    }

    #[test]
    fn a_role_fits_only_its_own_kind() {
        assert!(UserRole::Admin.fits(UserKind::Staff));
        assert!(UserRole::Member.fits(UserKind::Staff));
        assert!(UserRole::ClientAdmin.fits(UserKind::Client));
        assert!(UserRole::ClientUser.fits(UserKind::Client));
        assert!(!UserRole::Admin.fits(UserKind::Client));
        assert!(!UserRole::ClientUser.fits(UserKind::Staff));
    }

    #[test]
    fn session_vias_map_to_the_activity_vias() {
        assert_eq!(Via::from(SessionVia::Desktop), Via::Desktop);
        assert_eq!(Via::from(SessionVia::Web), Via::Web);
    }
}
