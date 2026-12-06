//! The session token of the desktop app (SPEC section 3, "Auth"; docs/milestones/M7-closing.md, Desktop).
//!
//! The token is kept in the operating system's keyring: the Secret Service on Linux, the Keychain on macOS and the Credential
//! Manager on Windows. When no keyring answers, the token lives in memory for this run only, and the web layer is told that the
//! session will not survive a restart. The web layer never writes the token to web storage in the desktop app.

use std::sync::{Mutex, MutexGuard};

/// The keyring service and account names of the session token.
pub const SERVICE: &str = "com.taskel";
pub const ACCOUNT: &str = "session-token";

/// The longest token the shell accepts. A session token is `qds_` and 43 characters of URL-safe base64 (SPEC section 3).
pub const MAX_TOKEN_LEN: usize = 128;

/// The prefix of a session token (SPEC section 3: `qds_` session, `qdp_` personal, `qda_` access, `qdr_` refresh).
const SESSION_PREFIX: &str = "qds_";

/// Why a keyring could not be used. The message is for the log only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackendError(pub String);

/// One secret in some store. `read` answers `Ok(None)` when nothing is stored, and `Err` when the store cannot be used at all.
pub trait SecretBackend: Send + Sync {
    fn read(&self) -> Result<Option<String>, BackendError>;
    fn write(&self, value: &str) -> Result<(), BackendError>;
    fn remove(&self) -> Result<(), BackendError>;
}

/// The platform keyring, through the `keyring` crate.
pub struct KeyringBackend;

fn entry() -> Result<keyring::Entry, BackendError> {
    keyring::Entry::new(SERVICE, ACCOUNT).map_err(|error| BackendError(error.to_string()))
}

impl SecretBackend for KeyringBackend {
    fn read(&self) -> Result<Option<String>, BackendError> {
        match entry()?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(BackendError(error.to_string())),
        }
    }

    fn write(&self, value: &str) -> Result<(), BackendError> {
        entry()?
            .set_password(value)
            .map_err(|error| BackendError(error.to_string()))
    }

    fn remove(&self) -> Result<(), BackendError> {
        match entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(BackendError(error.to_string())),
        }
    }
}

/// The session token of this run. A token that the keyring keeps is read from it; a token that the keyring refuses is kept here
/// until the app closes. Memory wins over the keyring while it holds a token, so an old keyring value never overrides a newer one.
pub struct TokenStore {
    backend: Box<dyn SecretBackend>,
    memory: Mutex<Option<String>>,
}

impl TokenStore {
    pub fn new(backend: Box<dyn SecretBackend>) -> Self {
        Self {
            backend,
            memory: Mutex::new(None),
        }
    }

    /// The store of the running app: the platform keyring, with the memory fallback.
    pub fn system() -> Self {
        Self::new(Box::new(KeyringBackend))
    }

    fn memory(&self) -> MutexGuard<'_, Option<String>> {
        // A panic while the lock was held cannot leave the token in a state that matters more than the lock: recover it.
        self.memory
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The session token, or None when there is none.
    pub fn get(&self) -> Option<String> {
        if let Some(token) = self.memory().clone() {
            return Some(token);
        }
        self.backend.read().ok().flatten()
    }

    /// Keeps the token. Returns true when the keyring kept it, so it survives a restart; false when it is kept in memory only.
    pub fn set(&self, token: &str) -> bool {
        match self.backend.write(token) {
            Ok(()) => {
                *self.memory() = None;
                true
            }
            Err(error) => {
                eprintln!(
                    "taskel: the keyring refused the session token, it is kept in memory ({})",
                    error.0
                );
                *self.memory() = Some(token.to_owned());
                false
            }
        }
    }

    /// Forgets the token, in memory and in the keyring. A keyring that cannot be reached has nothing to forget.
    pub fn clear(&self) {
        *self.memory() = None;
        if let Err(error) = self.backend.remove() {
            eprintln!(
                "taskel: the keyring could not forget the session token ({})",
                error.0
            );
        }
    }

    /// True when the session outlives this run: the keyring answers and no token is held in memory.
    pub fn persistent(&self) -> bool {
        self.memory().is_none() && self.backend.read().is_ok()
    }
}

/// Checks a token before it is kept: a session token of the shell's prefix, bounded in length, with URL-safe characters only.
pub fn validate(token: &str) -> Result<(), &'static str> {
    if token.len() > MAX_TOKEN_LEN
        || !token.starts_with(SESSION_PREFIX)
        || token.len() == SESSION_PREFIX.len()
    {
        return Err("invalid_token");
    }
    if !token
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
    {
        return Err("invalid_token");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    /// A stand-in keyring that keeps its value in a shared cell, so a second store over the same cell reads what the first wrote
    /// (a restart of the app with the same keyring). `down` makes every call fail, like a desktop without a keyring service.
    #[derive(Clone, Default)]
    struct StandInKeyring {
        cell: Arc<Mutex<Option<String>>>,
        down: bool,
    }

    impl StandInKeyring {
        fn working() -> Self {
            Self::default()
        }

        fn none() -> Self {
            Self {
                down: true,
                ..Self::default()
            }
        }
    }

    impl SecretBackend for StandInKeyring {
        fn read(&self) -> Result<Option<String>, BackendError> {
            if self.down {
                return Err(BackendError("no secret service".into()));
            }
            Ok(self.cell.lock().unwrap().clone())
        }

        fn write(&self, value: &str) -> Result<(), BackendError> {
            if self.down {
                return Err(BackendError("no secret service".into()));
            }
            *self.cell.lock().unwrap() = Some(value.to_owned());
            Ok(())
        }

        fn remove(&self) -> Result<(), BackendError> {
            if self.down {
                return Err(BackendError("no secret service".into()));
            }
            *self.cell.lock().unwrap() = None;
            Ok(())
        }
    }

    const TOKEN: &str = "qds_0123456789abcdefABCDEF-_0123456789abcdefABCDEF";

    #[test]
    fn a_token_kept_by_the_keyring_survives_a_restart_of_the_store() {
        let keyring = StandInKeyring::working();
        let first = TokenStore::new(Box::new(keyring.clone()));
        assert!(first.set(TOKEN));
        assert!(first.persistent());
        assert_eq!(first.get().as_deref(), Some(TOKEN));

        // The app starts again: a new store over the same keyring reads the token back.
        let second = TokenStore::new(Box::new(keyring));
        assert_eq!(second.get().as_deref(), Some(TOKEN));
        assert!(second.persistent());
    }

    #[test]
    fn clearing_the_token_forgets_it_in_the_keyring() {
        let keyring = StandInKeyring::working();
        let store = TokenStore::new(Box::new(keyring.clone()));
        store.set(TOKEN);
        store.clear();
        assert_eq!(store.get(), None);
        assert_eq!(keyring.cell.lock().unwrap().clone(), None);
    }

    #[test]
    fn without_a_keyring_the_token_lives_in_memory_for_this_run_only() {
        let store = TokenStore::new(Box::new(StandInKeyring::none()));
        assert!(
            !store.set(TOKEN),
            "a refused keyring must not report the token as kept"
        );
        assert!(
            !store.persistent(),
            "the session will not survive a restart"
        );
        assert_eq!(store.get().as_deref(), Some(TOKEN));

        // A restart brings a new store, and the memory of the old one is gone.
        let restarted = TokenStore::new(Box::new(StandInKeyring::none()));
        assert_eq!(restarted.get(), None);
    }

    #[test]
    fn without_a_keyring_clearing_removes_the_memory_token_and_nothing_fails() {
        let store = TokenStore::new(Box::new(StandInKeyring::none()));
        store.set(TOKEN);
        store.clear();
        assert_eq!(store.get(), None);
        assert!(!store.persistent());
    }

    #[test]
    fn a_memory_token_wins_over_an_older_keyring_value() {
        let keyring = StandInKeyring::working();
        *keyring.cell.lock().unwrap() = Some("qds_old_value_in_the_keyring".into());
        let store = TokenStore::new(Box::new(StandInKeyring {
            cell: keyring.cell.clone(),
            down: false,
        }));
        // Simulate a keyring that refused the newer write: the memory token must be the one that is read.
        *store.memory() = Some(TOKEN.to_owned());
        assert_eq!(store.get().as_deref(), Some(TOKEN));
        assert!(!store.persistent());
    }

    #[test]
    fn a_token_must_be_a_session_token_of_safe_characters() {
        assert_eq!(validate(TOKEN), Ok(()));
        assert_eq!(
            validate("qdp_0123456789"),
            Err("invalid_token"),
            "personal tokens are not session tokens"
        );
        assert_eq!(validate("qds_"), Err("invalid_token"));
        assert_eq!(validate(""), Err("invalid_token"));
        assert_eq!(validate("qds_has a space"), Err("invalid_token"));
        assert_eq!(validate("qds_line\nbreak"), Err("invalid_token"));
        let long = format!("qds_{}", "a".repeat(MAX_TOKEN_LEN));
        assert_eq!(validate(&long), Err("invalid_token"));
    }
}
