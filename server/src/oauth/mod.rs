//! OAuth 2.1 for the Claude connectors (milestone M5, `docs/milestones/M5-oauth.md`): the mechanics that the domain and the HTTP
//! layer share. The rules of a client and of a consent are in `domain::oauth_clients` and `domain::oauth_requests`. This module
//! fetches and caches the client metadata documents, and makes the random values of the flow.

pub mod clients;
pub mod fetch;
pub mod limits;

use std::net::{IpAddr, Ipv6Addr};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};

/// Random bytes behind a consent request id: as many as a token has (`auth::tokens::TOKEN_BYTES`).
const REQUEST_ID_BYTES: usize = 32;

/// The source of a request that the server has no address for: a test, or a connection without one. Every such request shares it.
pub const UNKNOWN_SOURCE: &str = "unknown";

/// The bits of an IPv6 address that name its network. A source of IPv6 is its /64, since one network holds 2^64 addresses that one
/// client can change at will (milestone M5, review finding 1).
const IPV6_NETWORK_MASK: u128 = u128::MAX << 64;

/// The source of a request, as the OAuth limits count it (milestone M5, review finding 1): the address of its connection, an IPv4
/// address as it is and an IPv6 address as its /64. A connection from a loopback address comes from a reverse proxy on this machine,
/// which the server binds to, and then the source is the last address that the proxy appended to `X-Forwarded-For`. The header of any
/// other connection is not read, so a client cannot choose its source. A request without a connection address counts as
/// [`UNKNOWN_SOURCE`].
pub fn source_key(peer: Option<IpAddr>, forwarded_for: Option<&str>) -> String {
    let peer = peer.map(|address| address.to_canonical());
    let source = match (peer, forwarded_for) {
        (Some(address), Some(forwarded)) if address.is_loopback() => forwarded
            .rsplit(',')
            .next()
            .and_then(|last| last.trim().parse::<IpAddr>().ok())
            .map(|address| address.to_canonical())
            .or(Some(address)),
        (peer, _) => peer,
    };
    match source {
        Some(IpAddr::V4(address)) => address.to_string(),
        Some(IpAddr::V6(address)) => format!(
            "{}/64",
            Ipv6Addr::from(u128::from(address) & IPV6_NETWORK_MASK)
        ),
        None => UNKNOWN_SOURCE.to_owned(),
    }
}

/// A new consent request id: 256 random bits in base64url without padding. The consent page address carries it, and the server
/// keeps only its SHA-256 (`auth::tokens::hash`).
pub fn new_request_id() -> String {
    let mut bytes = [0_u8; REQUEST_ID_BYTES];
    rand::fill(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

/// A new binding of a consent request: 256 random bits in base64url, the value of the cookie that the browser of the request keeps
/// (milestone M5, review finding 2). The server keeps only its SHA-256 (`auth::tokens::hash`).
pub fn new_binding() -> String {
    let mut bytes = [0_u8; REQUEST_ID_BYTES];
    rand::fill(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

/// The protected resource of the MCP endpoint: the configured origin plus `/mcp`, exactly as a client enters it.
pub fn resource(public_url: &str) -> String {
    format!("{public_url}/mcp")
}

/// The address of the protected-resource metadata of the MCP endpoint (RFC 9728): the one a `401` on `/mcp` names, so that a
/// client finds the authorization server (milestone M5, checklist item 1).
pub fn protected_resource_metadata(public_url: &str) -> String {
    format!("{public_url}/.well-known/oauth-protected-resource/mcp")
}

/// Whether two byte strings are equal. Every byte is compared whatever the first difference is, so the time taken does not tell
/// where two secrets part. The lengths are not secret: the callers compare values of a length that is public (such as a PKCE
/// challenge of 43 characters).
pub fn same_bytes(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .fold(0_u8, |difference, (a, b)| difference | (a ^ b))
            == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_byte_strings_are_equal_only_when_every_byte_is() {
        assert!(same_bytes(b"abc", b"abc"));
        assert!(same_bytes(b"", b""));
        assert!(!same_bytes(b"abc", b"abd"), "the last byte differs");
        assert!(!same_bytes(b"abc", b"xbc"), "the first byte differs");
        assert!(
            !same_bytes(b"abc", b"ab"),
            "a shorter value is another value"
        );
        assert!(!same_bytes(b"", b"a"));
    }

    #[test]
    fn the_metadata_address_is_the_configured_origin_and_the_well_known_path() {
        assert_eq!(
            protected_resource_metadata("https://desk.example"),
            "https://desk.example/.well-known/oauth-protected-resource/mcp"
        );
    }

    #[test]
    fn request_ids_are_256_random_bits_and_differ() {
        let first = new_request_id();
        let second = new_request_id();

        assert_eq!(first.len(), 43, "32 bytes in base64url without padding");
        assert_ne!(first, second);
        assert!(
            first
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        );
    }

    #[test]
    fn bindings_are_256_random_bits_and_differ_from_request_ids() {
        let binding = new_binding();

        assert_eq!(binding.len(), 43, "32 bytes in base64url without padding");
        assert_ne!(binding, new_binding());
        assert_ne!(binding, new_request_id());
    }

    #[test]
    fn the_resource_is_the_mcp_address_of_the_configured_origin() {
        assert_eq!(resource("https://desk.example"), "https://desk.example/mcp");
    }

    fn address(text: &str) -> Option<IpAddr> {
        Some(text.parse().expect("an address"))
    }

    #[test]
    fn a_source_is_the_connection_address_and_an_ipv6_one_is_its_network() {
        assert_eq!(source_key(address("203.0.113.7"), None), "203.0.113.7");
        assert_eq!(
            source_key(address("2001:db8:1:2:aaaa:bbbb:cccc:dddd"), None),
            "2001:db8:1:2::/64",
            "one /64 is one source"
        );
        assert_eq!(
            source_key(address("::ffff:203.0.113.7"), None),
            "203.0.113.7",
            "an IPv4-mapped address is the IPv4 address"
        );
        assert_eq!(source_key(None, None), UNKNOWN_SOURCE);
    }

    #[test]
    fn a_forwarded_address_counts_only_from_a_loopback_connection() {
        // A reverse proxy on this machine appends the client's address: the last entry is the proxy's view of the client.
        assert_eq!(
            source_key(address("127.0.0.1"), Some("198.51.100.9")),
            "198.51.100.9"
        );
        assert_eq!(
            source_key(address("::1"), Some("198.51.100.9, 10.0.0.1")),
            "10.0.0.1",
            "the entry the proxy appended, not the one a client may have sent"
        );
        assert_eq!(
            source_key(address("127.0.0.1"), Some("not an address")),
            "127.0.0.1",
            "a header that names no address changes nothing"
        );
        // From any other connection the header is not read: a client cannot choose its source.
        assert_eq!(
            source_key(address("203.0.113.7"), Some("198.51.100.9")),
            "203.0.113.7"
        );
        assert_eq!(source_key(None, Some("198.51.100.9")), UNKNOWN_SOURCE);
    }
}
