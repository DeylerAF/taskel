//! Content-Security-Policy of the exported web app (SPEC section 3; docs/milestones/M2-work-and-mcp.md, "Carried over
//! from M1").
//!
//! `build_app` sends this policy with every answer that comes from `TASKEL_STATIC_DIR`: the pages, the 404 page and the
//! assets. The JSON API never gets it. The inline scripts of the export are allowed by hash. `app/scripts/csp-hashes.mjs`
//! writes their SHA-256 hashes to [`HASH_FILE`] in the export after every build, and [`WebPolicy`] reads that file again
//! for every answer of the web app. A rebuilt export is therefore served with its own hashes, and the server needs no
//! restart (milestone M3-0). The server never computes hashes itself. When the file is missing or does not hold valid
//! hashes, the policy has no inline allowances and one warning is logged for each change of the file: the web app runs
//! no inline script until a valid export is served. That is the intended outcome, because a guessed allowance would
//! weaken the policy.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use axum::http::HeaderValue;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use tower_http::set_header::MakeHeaderValue;

/// Name of the hash file in the export directory. `app/scripts/csp-hashes.mjs` writes it under this name.
pub const HASH_FILE: &str = "csp-hashes.txt";

/// Why the hash file gives no usable hashes.
#[derive(Debug, thiserror::Error)]
pub enum HashFileError {
    #[error("the file cannot be read: {0}")]
    Unreadable(String),
    #[error("the file holds no hash")]
    Empty,
    #[error("line {line} is not a SHA-256 hash of the form sha256-<base64>")]
    Malformed { line: usize },
}

/// What the hash file holds at one read: its text, or the reason it could not be read.
type FileState = Result<String, String>;

/// Reads the hash file at `path` as it is now.
fn file_state(path: &Path) -> FileState {
    fs::read_to_string(path).map_err(|err| err.to_string())
}

/// The header that a file state gives. A state without usable hashes gives the policy without inline allowances, and logs
/// the warning that says so.
fn header_for(path: &Path, state: &FileState) -> HeaderValue {
    let hashes = match state {
        Ok(text) => parse_hashes(text),
        Err(reason) => Err(HashFileError::Unreadable(reason.clone())),
    };
    let hashes = match hashes {
        Ok(hashes) => hashes,
        Err(err) => {
            tracing::warn!(
                file = %path.display(),
                "the web app is served without inline script allowances: {err}. Build the web app (pnpm -C app build); the server reads the file again on the next answer"
            );
            Vec::new()
        }
    };
    HeaderValue::from_str(&policy(&hashes)).expect("the policy is ASCII")
}

/// The policy of the web app exported to a directory. It is read again for every answer, so a rebuilt export needs no
/// restart. The header is made again, and the warning logged again, only when the hash file has changed. Clones share the
/// cache. The file is read when the policy is made, so a missing or invalid file is logged once at start.
#[derive(Clone)]
pub struct WebPolicy {
    path: PathBuf,
    cached: Arc<Mutex<Cached>>,
}

/// The last state of the hash file, and the header made from it.
struct Cached {
    state: FileState,
    header: HeaderValue,
}

impl WebPolicy {
    /// The policy of the export in `static_dir`.
    pub fn new(static_dir: &Path) -> Self {
        let path = static_dir.join(HASH_FILE);
        let state = file_state(&path);
        let header = header_for(&path, &state);
        Self {
            path,
            cached: Arc::new(Mutex::new(Cached { state, header })),
        }
    }

    /// The header of the export as its hash file is now.
    pub fn header(&self) -> HeaderValue {
        let state = file_state(&self.path);
        let mut cached = self.cached.lock().unwrap_or_else(PoisonError::into_inner);
        if cached.state != state {
            cached.header = header_for(&self.path, &state);
            cached.state = state;
        }
        cached.header.clone()
    }
}

impl<T> MakeHeaderValue<T> for WebPolicy {
    fn make_header_value(&mut self, _answer: &T) -> Option<HeaderValue> {
        Some(self.header())
    }
}

/// Parses the hash file: one `sha256-<base64>` per line, blank lines allowed. Any other line refuses the whole file. A
/// line that is not a hash is never skipped, because a script it was meant to allow would silently stop running.
pub fn parse_hashes(text: &str) -> Result<Vec<String>, HashFileError> {
    let mut hashes = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if line.is_empty() {
            continue;
        }
        if !is_sha256_source(line) {
            return Err(HashFileError::Malformed { line: index + 1 });
        }
        hashes.push(line.to_owned());
    }
    if hashes.is_empty() {
        return Err(HashFileError::Empty);
    }
    Ok(hashes)
}

/// True for `sha256-` followed by the base64 of a 32-byte digest: the form a source list takes in CSP.
fn is_sha256_source(text: &str) -> bool {
    text.strip_prefix("sha256-")
        .and_then(|digest| STANDARD.decode(digest).ok())
        .is_some_and(|bytes| bytes.len() == 32)
}

/// The policy for the given hashes. Scripts run from this origin and from the listed inline scripts, and from nothing
/// else: no `'unsafe-inline'` and no `'unsafe-eval'`. Styles come from this origin and from inline styles, because the
/// component library injects style elements while a dialog is open, and no hash can list their content
/// (docs/milestones/M2-work-and-mcp.md, decisions of M2-0b).
pub fn policy(hashes: &[String]) -> String {
    let mut script_src = String::from("'self'");
    for hash in hashes {
        script_src.push_str(" '");
        script_src.push_str(hash);
        script_src.push('\'');
    }
    format!(
        "default-src 'self'; script-src {script_src}; style-src 'self' 'unsafe-inline'; connect-src 'self'; \
         img-src 'self' data: blob:; frame-ancestors 'none'; base-uri 'self'; form-action 'self'"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn digest_source(text: &str) -> String {
        use sha2::{Digest, Sha256};
        format!(
            "sha256-{}",
            STANDARD.encode(Sha256::digest(text.as_bytes()))
        )
    }

    #[test]
    fn a_valid_hash_file_gives_its_hashes_in_order() {
        let first = digest_source("window.x=1");
        let second = digest_source("console.log(1)");
        let text = format!("{first}\n\n{second}\n");

        assert_eq!(
            parse_hashes(&text).expect("valid"),
            vec![first.clone(), second.clone()]
        );
    }

    #[test]
    fn one_line_that_is_not_a_hash_refuses_the_whole_file() {
        let good = digest_source("a");

        for bad in [
            "sha256-short=".to_owned(),
            "sha512-".to_owned() + &"A".repeat(86),
            format!("{good} "),
            "'unsafe-inline'".to_owned(),
            "sha256-AAAA".to_owned(),
        ] {
            let text = format!("{good}\n{bad}\n");
            assert!(
                matches!(
                    parse_hashes(&text),
                    Err(HashFileError::Malformed { line: 2 })
                ),
                "{bad:?} must be refused"
            );
        }
    }

    #[test]
    fn a_file_without_hashes_is_refused() {
        assert!(matches!(parse_hashes(""), Err(HashFileError::Empty)));
        assert!(matches!(parse_hashes("\n\n"), Err(HashFileError::Empty)));
    }

    #[test]
    fn the_policy_text_names_every_directive_of_the_milestone() {
        // 32 zero bytes in base64: a well-formed hash, so the text is exactly what a page receives.
        let hash = format!("sha256-{}=", "A".repeat(43));

        assert_eq!(
            policy(std::slice::from_ref(&hash)),
            format!(
                "default-src 'self'; script-src 'self' '{hash}'; style-src 'self' 'unsafe-inline'; \
                 connect-src 'self'; img-src 'self' data: blob:; frame-ancestors 'none'; \
                 base-uri 'self'; form-action 'self'"
            )
        );
    }

    #[test]
    fn the_policy_allows_only_the_listed_inline_scripts() {
        let hash = digest_source("window.x=1");
        let with_hash = policy(std::slice::from_ref(&hash));
        let without = policy(&[]);

        assert!(
            with_hash.contains(&format!("script-src 'self' '{hash}';")),
            "{with_hash}"
        );
        assert!(without.contains("script-src 'self';"), "{without}");
        for text in [&with_hash, &without] {
            assert!(!text.contains("'unsafe-eval'"), "{text}");
            assert!(text.contains("default-src 'self'"), "{text}");
            assert!(text.contains("connect-src 'self'"), "{text}");
            assert!(text.contains("img-src 'self' data: blob:"), "{text}");
            assert!(text.contains("frame-ancestors 'none'"), "{text}");
            assert!(text.contains("base-uri 'self'"), "{text}");
            assert!(text.contains("form-action 'self'"), "{text}");
        }
    }
}
