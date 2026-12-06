//! The rules of an OAuth client (milestone M5, `docs/milestones/M5-oauth.md`): which client_id may be used, what its metadata
//! document must say, and which redirect URI a request may name. The fetch, the caches and the limits are in `oauth::clients`.

use serde_json::Value;
use url::{Host, Url};

/// The longest client_id, in characters: 2,048 (milestone M5, metadata fetch).
pub const CLIENT_ID_MAX_CHARS: usize = 2048;

/// The longest redirect URI, in characters: 2,048, the limit of a client_id too (a decision of M5-A).
pub const REDIRECT_URI_MAX_CHARS: usize = 2048;

/// The longest client name kept, in characters: 200 (milestone M5, metadata fetch).
pub const CLIENT_NAME_MAX_CHARS: usize = 200;

/// The fields of a client metadata document that the server reads (see [`document_from_value`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientMetadata {
    /// The client_id URL, which the document names as its own.
    pub client_id: String,
    /// The name the application gave itself. It is self-asserted and is shown as not verified.
    pub client_name: Option<String>,
    /// The redirect URIs that the document lists, in its order.
    pub redirect_uris: Vec<String>,
}

impl ClientMetadata {
    /// Whether one of the registered redirect URIs allows the redirect URI a request names (see [`redirect_matches`]).
    pub fn allows_redirect(&self, requested: &str) -> bool {
        self.redirect_uris
            .iter()
            .any(|registered| redirect_matches(registered, requested))
    }
}

/// The client_id URL, when it may be used at all: `https`, a host name (not an IP literal), a path other than `/`, no fragment, no
/// user or password, at most 2,048 characters, and no `.` or `..` segment in the path as it is written. A URL parser normalises
/// such a segment away, and the document's `client_id` must equal the URL exactly, so a path that holds one is refused.
pub fn parse_client_id(raw: &str) -> Result<Url, &'static str> {
    if raw.is_empty() || raw.chars().count() > CLIENT_ID_MAX_CHARS {
        return Err("the client_id is empty or longer than 2,048 characters");
    }
    let url = Url::parse(raw).map_err(|_| "the client_id is not a URL")?;
    if url.scheme() != "https" {
        return Err("the client_id must be an https URL");
    }
    if !matches!(url.host(), Some(Host::Domain(_))) {
        return Err("the client_id must name a host, not an address");
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("the client_id has no user or password");
    }
    if url.fragment().is_some() {
        return Err("the client_id has no fragment");
    }
    if url.path() == "/" {
        return Err("the client_id has a path other than /");
    }
    if path_as_written_has_dot_segment(raw) {
        return Err("the client_id path has no . or .. segment");
    }
    Ok(url)
}

/// Whether the path of `raw`, as it is written, has a segment that is `.` or `..`, in any letter case or percent-encoded.
fn path_as_written_has_dot_segment(raw: &str) -> bool {
    let after_scheme = raw.split_once("://").map_or("", |(_, rest)| rest);
    let path = after_scheme
        .split_once('/')
        .map_or("", |(_, path)| path)
        .split(['?', '#'])
        .next()
        .unwrap_or_default();
    path.split('/').any(|segment| {
        matches!(
            segment.to_ascii_lowercase().as_str(),
            "." | ".." | "%2e" | "%2e%2e" | ".%2e" | "%2e."
        )
    })
}

/// The metadata document of `client_id`, read from its bytes (see [`document_from_value`]).
pub fn parse_document(client_id: &str, body: &[u8]) -> Result<ClientMetadata, &'static str> {
    let value: Value = serde_json::from_slice(body).map_err(|_| "the document is not JSON")?;
    document_from_value(client_id, &value)
}

/// The metadata document of `client_id` (milestone M5, metadata fetch). It is a JSON object whose `client_id` equals the URL exactly,
/// whose `redirect_uris` is a non-empty list of strings, whose `token_endpoint_auth_method`, when present, is `none` (the clients
/// are public), and whose `grant_types`, when present, lists `authorization_code`. No other field is read. `client_name` is kept
/// as the application wrote it, without control characters and cut to [`CLIENT_NAME_MAX_CHARS`].
pub fn document_from_value(client_id: &str, value: &Value) -> Result<ClientMetadata, &'static str> {
    let object = value
        .as_object()
        .ok_or("the document is not a JSON object")?;
    if object.get("client_id").and_then(Value::as_str) != Some(client_id) {
        return Err("the document's client_id is not the client_id URL");
    }
    let redirect_uris = object
        .get("redirect_uris")
        .and_then(Value::as_array)
        .filter(|items| !items.is_empty())
        .ok_or("redirect_uris must be a non-empty list")?
        .iter()
        .map(|item| {
            item.as_str()
                .map(str::to_owned)
                .ok_or("redirect_uris must hold strings only")
        })
        .collect::<Result<Vec<_>, _>>()?;
    if let Some(method) = present(object, "token_endpoint_auth_method")
        && method.as_str() != Some("none")
    {
        return Err("token_endpoint_auth_method must be none: the clients are public");
    }
    if let Some(grants) = present(object, "grant_types") {
        let lists_code = grants.as_array().is_some_and(|items| {
            items
                .iter()
                .any(|item| item.as_str() == Some("authorization_code"))
        });
        if !lists_code {
            return Err("grant_types must list authorization_code");
        }
    }
    let client_name = match present(object, "client_name") {
        None => None,
        Some(Value::String(name)) => clean_name(name),
        Some(_) => return Err("client_name must be a string"),
    };
    Ok(ClientMetadata {
        client_id: client_id.to_owned(),
        client_name,
        redirect_uris,
    })
}

/// The value of an optional field of a document, when it counts: a `null` counts as absent (milestone M5-A, decisions).
fn present<'a>(object: &'a serde_json::Map<String, Value>, name: &str) -> Option<&'a Value> {
    object.get(name).filter(|value| !value.is_null())
}

/// A name that an application gave itself, as the server keeps it: control characters removed, the ends trimmed, and cut to
/// [`CLIENT_NAME_MAX_CHARS`] characters. `None` when nothing is left.
pub fn clean_name(raw: &str) -> Option<String> {
    let kept: String = raw
        .chars()
        .filter(|character| !character.is_control())
        .take(CLIENT_NAME_MAX_CHARS)
        .collect();
    let trimmed = kept.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// The redirect URI of a request, when the request may name it (milestone M5, redirect URIs): an absolute URL of at most 2,048
/// characters, with no fragment, and either `https` or `http` on a loopback host (`localhost`, `127.0.0.1` or `[::1]`).
pub fn parse_redirect_uri(raw: &str) -> Result<Url, &'static str> {
    if raw.is_empty() || raw.chars().count() > REDIRECT_URI_MAX_CHARS {
        return Err("the redirect_uri is empty or longer than 2,048 characters");
    }
    let url = Url::parse(raw).map_err(|_| "the redirect_uri is not an absolute URL")?;
    if url.fragment().is_some() {
        return Err("the redirect_uri has no fragment");
    }
    match url.scheme() {
        "https" => Ok(url),
        "http" if is_loopback_redirect(&url) => Ok(url),
        _ => Err("the redirect_uri must be https, or http on a loopback address"),
    }
}

/// Whether a URL is an `http` address of this machine: `localhost`, `127.0.0.1` or `[::1]`.
pub fn is_loopback_redirect(url: &Url) -> bool {
    url.scheme() == "http" && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
}

/// Whether a registered redirect URI allows the one a request names (milestone M5, redirect URIs). A loopback URI (`http` on
/// `localhost`, `127.0.0.1` or `[::1]`) matches a registered loopback URI of the same host and path, with the port ignored, because
/// a native application picks a free port. Any other URI must be `https` and equal the registered one character for character.
pub fn redirect_matches(registered: &str, requested: &str) -> bool {
    let Ok(requested_url) = parse_redirect_uri(requested) else {
        return false;
    };
    if is_loopback_redirect(&requested_url) {
        let Ok(registered_url) = Url::parse(registered) else {
            return false;
        };
        return is_loopback_redirect(&registered_url)
            && registered_url.host_str() == requested_url.host_str()
            && registered_url.path() == requested_url.path()
            && registered_url.query() == requested_url.query();
    }
    requested_url.scheme() == "https" && registered == requested
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const CLIENT: &str = "https://claude.example/oauth/metadata";

    #[test]
    fn only_an_https_client_id_with_a_host_name_and_a_path_is_used() {
        for good in [
            "https://claude.example/oauth/metadata",
            "https://claude.example/a?x=1",
            "https://claude.example:8443/m",
        ] {
            assert!(parse_client_id(good).is_ok(), "{good}");
        }
        for bad in [
            "http://claude.example/m",
            "https://192.0.2.7/m",
            "https://[2001:db8::1]/m",
            "https://claude.example/",
            "https://claude.example",
            "https://claude.example/m#top",
            "https://user:pw@claude.example/m",
            "https://claude.example/a/../b",
            "https://claude.example/a/%2e%2e/b",
            "https://claude.example/./m",
            "claude.example/m",
            "",
        ] {
            assert!(parse_client_id(bad).is_err(), "{bad}");
        }
        let long = format!("https://claude.example/{}", "a".repeat(2100));
        assert!(
            parse_client_id(&long).is_err(),
            "longer than 2,048 characters"
        );
    }

    #[test]
    fn a_document_names_its_own_client_id_and_lists_its_redirect_uris() {
        let body = json!({
            "client_id": CLIENT,
            "client_name": "  Claude\u{7} Code  ",
            "redirect_uris": ["http://localhost/callback", "https://claude.example/cb"],
            "token_endpoint_auth_method": "none",
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "logo_uri": "https://claude.example/logo.png"
        });

        let document = document_from_value(CLIENT, &body).expect("a valid document");

        assert_eq!(document.client_name.as_deref(), Some("Claude Code"));
        assert_eq!(
            document.redirect_uris,
            ["http://localhost/callback", "https://claude.example/cb"]
        );
        assert!(document.allows_redirect("https://claude.example/cb"));
    }

    #[test]
    fn a_document_that_breaks_a_rule_is_refused() {
        let base = json!({
            "client_id": CLIENT,
            "redirect_uris": ["https://claude.example/cb"]
        });
        let with = |key: &str, value: Value| {
            let mut document = base.clone();
            document[key] = value;
            document
        };

        assert!(
            document_from_value(CLIENT, &with("client_id", json!("https://other.example/m")))
                .is_err(),
            "client_id must equal the URL"
        );
        assert!(
            document_from_value(
                CLIENT,
                &json!({"redirect_uris": ["https://claude.example/cb"]})
            )
            .is_err(),
            "client_id is required"
        );
        assert!(document_from_value(CLIENT, &with("redirect_uris", json!([]))).is_err());
        assert!(
            document_from_value(
                CLIENT,
                &with("redirect_uris", json!("https://claude.example/cb"))
            )
            .is_err(),
            "a list, not a string"
        );
        assert!(
            document_from_value(
                CLIENT,
                &with("redirect_uris", json!(["https://claude.example/cb", 7]))
            )
            .is_err()
        );
        assert!(
            document_from_value(
                CLIENT,
                &with("token_endpoint_auth_method", json!("client_secret_basic"))
            )
            .is_err()
        );
        assert!(
            document_from_value(CLIENT, &with("grant_types", json!(["refresh_token"]))).is_err(),
            "authorization_code must be listed"
        );
        assert!(document_from_value(CLIENT, &with("client_name", json!(7))).is_err());
        assert!(parse_document(CLIENT, b"[1,2]").is_err(), "an object");
        assert!(parse_document(CLIENT, b"not json").is_err());
    }

    #[test]
    fn a_null_optional_field_counts_as_absent() {
        let document = json!({
            "client_id": CLIENT,
            "redirect_uris": ["https://claude.example/cb"],
            "token_endpoint_auth_method": null,
            "grant_types": null,
            "client_name": null,
        });

        let parsed = document_from_value(CLIENT, &document).expect("null fields are absent");

        assert_eq!(parsed.client_name, None);
        assert_eq!(
            parsed.redirect_uris,
            vec!["https://claude.example/cb".to_owned()]
        );

        let refresh_only = json!({
            "client_id": CLIENT,
            "redirect_uris": ["https://claude.example/cb"],
            "grant_types": ["refresh_token"],
        });
        assert!(
            document_from_value(CLIENT, &refresh_only).is_err(),
            "a grant_types that is not null still has to list authorization_code"
        );
    }

    #[test]
    fn a_client_name_is_cut_and_stripped_of_control_characters() {
        assert_eq!(clean_name("Ana\u{0}\n Desk"), Some("Ana Desk".to_owned()));
        assert_eq!(
            clean_name(&"x".repeat(300)).map(|name| name.chars().count()),
            Some(CLIENT_NAME_MAX_CHARS)
        );
        assert_eq!(clean_name(" \t "), None);
    }

    #[test]
    fn a_redirect_uri_is_https_or_loopback_http_without_a_fragment() {
        assert!(parse_redirect_uri("https://claude.example/cb").is_ok());
        assert!(parse_redirect_uri("http://127.0.0.1:4000/cb").is_ok());
        assert!(parse_redirect_uri("http://claude.example/cb").is_err());
        assert!(parse_redirect_uri("https://claude.example/cb#x").is_err());
        assert!(parse_redirect_uri("/relative").is_err());
    }

    #[test]
    fn a_loopback_redirect_matches_with_the_port_ignored_and_the_path_exact() {
        let registered = "http://localhost/callback";

        assert!(redirect_matches(
            registered,
            "http://localhost:53124/callback"
        ));
        assert!(redirect_matches(
            "http://127.0.0.1/callback",
            "http://127.0.0.1:9/callback"
        ));
        assert!(redirect_matches(
            "http://[::1]/callback",
            "http://[::1]:7000/callback"
        ));
        assert!(
            !redirect_matches(registered, "http://localhost:53124/other"),
            "another path"
        );
        assert!(
            !redirect_matches(registered, "http://127.0.0.1:53124/callback"),
            "another host"
        );
        assert!(
            !redirect_matches(registered, "http://localhost:53124/callback?x=1"),
            "another query"
        );
        assert!(
            !redirect_matches("https://claude.example/cb", "http://localhost:1/cb"),
            "an https URI does not allow a loopback one"
        );
    }

    #[test]
    fn any_other_redirect_must_be_https_and_equal_character_for_character() {
        let registered = "https://claude.example/api/mcp/auth_callback";

        assert!(redirect_matches(
            registered,
            "https://claude.example/api/mcp/auth_callback"
        ));
        assert!(
            !redirect_matches(
                registered,
                "https://claude.example:8443/api/mcp/auth_callback"
            ),
            "another port"
        );
        assert!(
            !redirect_matches(registered, "https://CLAUDE.example/api/mcp/auth_callback"),
            "not the same characters"
        );
        assert!(
            !redirect_matches(registered, "https://claude.example/api/mcp/auth_callback/"),
            "another path"
        );
        assert!(
            !redirect_matches(registered, "http://claude.example/api/mcp/auth_callback"),
            "not https"
        );
        assert!(
            !redirect_matches("http://claude.example/cb", "http://claude.example/cb"),
            "a plain http URI is never allowed"
        );
        assert!(!redirect_matches(registered, "javascript:alert(1)"));
        assert!(
            !redirect_matches(registered, "https://claude.example/api/mcp/auth_callback#x"),
            "no fragment"
        );
    }
}
