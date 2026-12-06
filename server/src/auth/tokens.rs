//! Opaque tokens of milestone M1: 32 random bytes, base64url without padding, behind a kind prefix. Only the SHA-256
//! hex of the whole token is stored, so a copy of the database holds no usable token. Comparison is a hash lookup.

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};

/// Random bytes behind every token.
pub const TOKEN_BYTES: usize = 32;

/// Length of the base64url text of [`TOKEN_BYTES`] without padding.
const BODY_LEN: usize = 43;

/// The kinds of token. The prefix tells them apart before the database is asked anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    /// A web or desktop session (`qds_`).
    Session,
    /// A personal access token of a staff member (`qdp_`).
    Personal,
    /// An invitation or password reset link (`qdi_`).
    Invite,
    /// An authorization code of the OAuth flow (`qdc_`), handed to a client once and used once (milestone M5-A).
    Code,
    /// An OAuth access token (`qda_`), accepted by the MCP endpoint only (milestone M5-B).
    Access,
    /// An OAuth refresh token (`qdr_`), accepted by the token endpoint only; a new one replaces it at every use (milestone M5-B).
    Refresh,
}

impl TokenKind {
    /// Every kind, in the order the lookups try them. The MCP call log reads it to redact the tokens of every kind.
    pub const ALL: [Self; 6] = [
        Self::Session,
        Self::Personal,
        Self::Invite,
        Self::Code,
        Self::Access,
        Self::Refresh,
    ];

    /// The prefix of tokens of this kind.
    pub const fn prefix(self) -> &'static str {
        match self {
            Self::Session => "qds_",
            Self::Personal => "qdp_",
            Self::Invite => "qdi_",
            Self::Code => "qdc_",
            Self::Access => "qda_",
            Self::Refresh => "qdr_",
        }
    }
}

/// A new random token of `kind`. The caller stores [`hash`] of it and shows the token only once.
pub fn generate(kind: TokenKind) -> String {
    let mut bytes = [0_u8; TOKEN_BYTES];
    rand::fill(&mut bytes);
    format!("{}{}", kind.prefix(), URL_SAFE_NO_PAD.encode(bytes))
}

/// The kind of `token` when it has a known prefix and a well-formed body. Anything else is `None`, so a malformed
/// bearer value never reaches the database.
pub fn kind_of(token: &str) -> Option<TokenKind> {
    TokenKind::ALL.into_iter().find(|kind| {
        token
            .strip_prefix(kind.prefix())
            .is_some_and(is_well_formed_body)
    })
}

fn is_well_formed_body(body: &str) -> bool {
    body.len() == BODY_LEN
        && body
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// SHA-256 of the whole token as lowercase hex. This is what the database stores and compares.
pub fn hash(token: &str) -> String {
    Sha256::digest(token.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The last four characters of a token. The API shows them so that a user can tell personal tokens apart.
pub fn hint(token: &str) -> String {
    let chars: Vec<char> = token.chars().collect();
    chars[chars.len().saturating_sub(4)..].iter().collect()
}

/// The token of an `Authorization` header value `Bearer <token>`. The scheme name is case-insensitive.
pub fn from_authorization(value: &str) -> Option<&str> {
    let (scheme, token) = value.trim().split_once(' ')?;
    let token = token.trim();
    (scheme.eq_ignore_ascii_case("bearer") && !token.is_empty()).then_some(token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_tokens_have_the_prefix_and_the_full_body() {
        for kind in TokenKind::ALL {
            let token = generate(kind);

            assert!(token.starts_with(kind.prefix()), "{token}");
            assert_eq!(token.len(), kind.prefix().len() + BODY_LEN, "{token}");
            assert_eq!(kind_of(&token), Some(kind), "{token}");
        }
    }

    #[test]
    fn generated_tokens_differ() {
        let first = generate(TokenKind::Session);
        let second = generate(TokenKind::Session);

        assert_ne!(first, second);
    }

    #[test]
    fn malformed_tokens_have_no_kind() {
        let valid = generate(TokenKind::Personal);
        let short = &valid[..valid.len() - 1];
        let bad_char = format!("qdp_{}", "+".repeat(BODY_LEN));

        assert_eq!(kind_of("qds_short"), None);
        assert_eq!(kind_of(""), None);
        assert_eq!(
            kind_of("xyz_abcdefghijklmnopqrstuvwxyzABCDEFGHIJ1234567"),
            None
        );
        assert_eq!(kind_of(short), None);
        assert_eq!(kind_of(&bad_char), None);
        // The prefix decides the kind: a well-formed body under the session prefix is a session.
        assert_eq!(
            kind_of(&valid.replacen("qdp_", "qds_", 1)),
            Some(TokenKind::Session)
        );
    }

    #[test]
    fn hash_is_sha256_hex_and_never_the_token() {
        let token = generate(TokenKind::Session);
        let digest = hash(&token);

        assert_eq!(digest.len(), 64);
        assert!(
            digest
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        );
        assert_eq!(digest, hash(&token));
        assert!(!digest.contains(&token));
        // The published SHA-256 test vector for "abc".
        assert_eq!(
            hash("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn hint_is_the_last_four_characters() {
        assert_eq!(hint("qdp_abcdefwxyz"), "wxyz");
        assert_eq!(hint("ab"), "ab");
    }

    #[test]
    fn bearer_values_are_parsed_leniently_but_only_for_bearer() {
        assert_eq!(from_authorization("Bearer qds_x"), Some("qds_x"));
        assert_eq!(from_authorization("bearer   qds_x  "), Some("qds_x"));
        assert_eq!(from_authorization("Basic dXNlcjpwYXNz"), None);
        assert_eq!(from_authorization("Bearer"), None);
        assert_eq!(from_authorization("Bearer "), None);
        assert_eq!(from_authorization(""), None);
    }
}
