//! The server address of the desktop app (SPEC section 5; docs/milestones/M7-closing.md, Desktop). One address, kept as
//! `server.json` in the app's own configuration folder. The web layer checks an address before it asks for it; this module
//! checks it again, because this is the value that the app sends its session token to.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};

/// The file name in the app's configuration folder.
pub const FILE_NAME: &str = "server.json";

/// The longest address accepted: a bare origin.
const MAX_LEN: usize = 256;

/// The hosts of this computer: a plain `http` address is accepted for them and for no other host (a token must not cross the
/// network in clear text; the same rule as app/src/lib/api/server-url-policy.ts).
const THIS_COMPUTER: [&str; 3] = ["localhost", "127.0.0.1", "[::1]"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressError {
    /// The address is not a bare `https://` origin, or an `http://` origin of this computer.
    NotAnOrigin,
}

impl AddressError {
    /// The code that the web layer maps to a sentence.
    pub fn code(self) -> &'static str {
        match self {
            Self::NotAnOrigin => "invalid_address",
        }
    }
}

/// Checks an address typed by the user and returns its origin (scheme, host and port, no trailing slash). `https` is accepted
/// for any host; `http` only for this computer. A path other than `/`, a query, a fragment or credentials are refused.
pub fn normalize_origin(input: &str) -> Result<String, AddressError> {
    let text = input.trim();
    if text.is_empty()
        || text.len() > MAX_LEN
        || text.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(AddressError::NotAnOrigin);
    }
    let (scheme, rest) = text.split_once("://").ok_or(AddressError::NotAnOrigin)?;
    let scheme = scheme.to_ascii_lowercase();
    let default_port = match scheme.as_str() {
        "https" => 443,
        "http" => 80,
        _ => return Err(AddressError::NotAnOrigin),
    };

    let (authority, tail) = match rest.find('/') {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, ""),
    };
    if tail != "" && tail != "/" {
        return Err(AddressError::NotAnOrigin);
    }
    if authority.contains(['?', '#', '@', '\\']) {
        return Err(AddressError::NotAnOrigin);
    }

    let (host, port) = split_host_and_port(authority)?;
    let host = host.to_ascii_lowercase();
    if scheme == "http" && !THIS_COMPUTER.contains(&host.as_str()) {
        return Err(AddressError::NotAnOrigin);
    }

    let mut origin = format!("{scheme}://{host}");
    if let Some(port) = port {
        if port != default_port {
            origin.push_str(&format!(":{port}"));
        }
    }
    Ok(origin)
}

/// Splits `host[:port]` or `[ipv6][:port]`. The host is checked as a DNS name or as an IPv6 literal; the port as 1 to 65535.
fn split_host_and_port(authority: &str) -> Result<(String, Option<u16>), AddressError> {
    let (host, port_text) = if let Some(stripped) = authority.strip_prefix('[') {
        let end = stripped.find(']').ok_or(AddressError::NotAnOrigin)?;
        let literal = &stripped[..end];
        if literal.is_empty()
            || !literal
                .bytes()
                .all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.')
        {
            return Err(AddressError::NotAnOrigin);
        }
        let after = &stripped[end + 1..];
        let port_text = match after {
            "" => None,
            _ => Some(after.strip_prefix(':').ok_or(AddressError::NotAnOrigin)?),
        };
        (format!("[{literal}]"), port_text)
    } else {
        match authority.rsplit_once(':') {
            Some((host, port_text)) => (host.to_owned(), Some(port_text)),
            None => (authority.to_owned(), None),
        }
    };

    if !host.starts_with('[') && !is_dns_name(&host) {
        return Err(AddressError::NotAnOrigin);
    }
    let port = match port_text {
        None => None,
        Some(text) => {
            if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
                return Err(AddressError::NotAnOrigin);
            }
            let number: u16 = text.parse().map_err(|_| AddressError::NotAnOrigin)?;
            if number == 0 {
                return Err(AddressError::NotAnOrigin);
            }
            Some(number)
        }
    };
    Ok((host, port))
}

/// A DNS name: labels of letters, digits and hyphens, none empty and none starting or ending with a hyphen, at most 253 bytes.
fn is_dns_name(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 {
        return false;
    }
    host.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stored {
    server_url: String,
}

/// The stored origin, or None when none is stored or the file does not hold a valid one.
pub fn load(dir: &Path) -> Option<String> {
    let text = fs::read_to_string(dir.join(FILE_NAME)).ok()?;
    let stored: Stored = serde_json::from_str(&text).ok()?;
    normalize_origin(&stored.server_url).ok()
}

/// Keeps `origin` as the server address. The file is replaced in one step, so a crash leaves the old address or the new one.
pub fn save(dir: &Path, origin: &str) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let text = serde_json::to_string(&Stored {
        server_url: origin.to_owned(),
    })
    .map_err(io::Error::other)?;
    let temporary = dir.join(format!("{FILE_NAME}.tmp"));
    {
        let mut file = fs::File::create(&temporary)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
    }
    fs::rename(&temporary, dir.join(FILE_NAME))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/desktop-tests")
            .join(name);
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn an_https_origin_is_kept_as_its_origin() {
        assert_eq!(
            normalize_origin("https://taskel.example.test").as_deref(),
            Ok("https://taskel.example.test")
        );
        assert_eq!(
            normalize_origin(" https://taskel.example.test:8443/ ").as_deref(),
            Ok("https://taskel.example.test:8443")
        );
        assert_eq!(
            normalize_origin("HTTPS://Taskel.Example.TEST").as_deref(),
            Ok("https://taskel.example.test")
        );
        assert_eq!(
            normalize_origin("https://taskel.example.test:443").as_deref(),
            Ok("https://taskel.example.test")
        );
    }

    #[test]
    fn plain_http_is_accepted_for_this_computer_only() {
        assert_eq!(
            normalize_origin("http://127.0.0.1:8787").as_deref(),
            Ok("http://127.0.0.1:8787")
        );
        assert_eq!(
            normalize_origin("http://localhost:8787/").as_deref(),
            Ok("http://localhost:8787")
        );
        assert_eq!(
            normalize_origin("http://[::1]:8787").as_deref(),
            Ok("http://[::1]:8787")
        );
        assert_eq!(
            normalize_origin("http://192.168.10.5:8787"),
            Err(AddressError::NotAnOrigin)
        );
        assert_eq!(
            normalize_origin("http://taskel.example.test"),
            Err(AddressError::NotAnOrigin)
        );
        assert_eq!(
            normalize_origin("http://127.0.0.2:8787"),
            Err(AddressError::NotAnOrigin)
        );
    }

    #[test]
    fn anything_but_a_bare_origin_is_refused() {
        for refused in [
            "ftp://taskel.example.test",
            "https://taskel.example.test/api",
            "https://taskel.example.test/?x=1",
            "https://taskel.example.test/#x",
            "https://ana:secret@taskel.example.test",
            "https://taskel.example.test\\evil",
            "https://",
            "https://:8787",
            "https://taskel.example.test:0",
            "https://taskel.example.test:65536",
            "https://taskel.example.test:",
            "https://taskel_example.test",
            "https://-bad.example.test",
            "https://bad..example.test",
            "https://[::1",
            "https://taskel.example.test/ path",
            "not an address",
            "",
            "   ",
        ] {
            assert_eq!(
                normalize_origin(refused),
                Err(AddressError::NotAnOrigin),
                "{refused} must be refused"
            );
        }
    }

    #[test]
    fn the_stored_address_round_trips_and_a_broken_file_reads_as_none() {
        let dir = scratch("config-round-trip");
        assert_eq!(load(&dir), None, "no file, no address");
        save(&dir, "https://taskel.example.test").expect("the address is saved");
        assert_eq!(load(&dir).as_deref(), Some("https://taskel.example.test"));
        assert!(
            !dir.join(format!("{FILE_NAME}.tmp")).exists(),
            "the temporary file is renamed away"
        );

        fs::write(
            dir.join(FILE_NAME),
            "{\"serverUrl\":\"http://evil.example.test\"}",
        )
        .unwrap();
        assert_eq!(
            load(&dir),
            None,
            "a stored address that the rules refuse is not used"
        );
        fs::write(dir.join(FILE_NAME), "not json").unwrap();
        assert_eq!(load(&dir), None);
        let _ = fs::remove_dir_all(&dir);
    }
}
