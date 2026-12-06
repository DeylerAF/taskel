//! Password hashing with Argon2id and the crate's default parameters (milestone M1, rules: Passwords). The policy
//! (length, e-mail check) lives in `domain::validation`. The hashing runs on a blocking thread, because it is slow by
//! design and must not stall the request workers. Unauthenticated requests reach it, and each operation needs about
//! 19 MiB, so at most [`MAX_CONCURRENT_HASHES`] run at once; the others wait for a permit.

use std::sync::LazyLock;

use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use tokio::sync::Semaphore;

use crate::error::AppError;

/// Most Argon2 operations that run at the same time, in the whole process.
const MAX_CONCURRENT_HASHES: usize = 4;

/// The permits of [`hash_blocking`] and [`check_blocking`]. A permit is taken before the work starts and kept until it
/// has ended, so the number of operations in flight never exceeds the number of permits.
static HASH_PERMITS: Semaphore = Semaphore::const_new(MAX_CONCURRENT_HASHES);

/// Test-only counters: the operations in flight now, and the most that ever ran at once.
#[cfg(test)]
static IN_FLIGHT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
#[cfg(test)]
static PEAK: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// A hash that matches no real password. An unknown account is checked against it, so a login costs the same time
/// whether or not the e-mail address exists.
static DUMMY_HASH: LazyLock<String> = LazyLock::new(|| {
    hash("a password that no account uses")
        .expect("Argon2 hashes a constant with its default parameters")
});

/// Hashes `password` as an Argon2id PHC string with a random salt.
pub fn hash(password: &str) -> Result<String, argon2::password_hash::Error> {
    Argon2::default()
        .hash_password(password.as_bytes())
        .map(|hashed| hashed.to_string())
}

/// True when `password` matches the PHC string `stored`. A string that is not a PHC string never matches.
pub fn verify(stored: &str, password: &str) -> bool {
    PasswordHash::new(stored).is_ok_and(|parsed| {
        Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok()
    })
}

/// Runs `work` on a blocking thread once a permit is free. The permit is held until the work has ended.
async fn on_blocking_thread<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, AppError> {
    let _permit = HASH_PERMITS
        .acquire()
        .await
        .map_err(|err| AppError::Internal(format!("hashing permits are closed: {err}")))?;
    #[cfg(test)]
    {
        let now = IN_FLIGHT.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        PEAK.fetch_max(now, std::sync::atomic::Ordering::SeqCst);
    }
    let result = tokio::task::spawn_blocking(work).await;
    #[cfg(test)]
    {
        IN_FLIGHT.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
    result.map_err(|err| AppError::Internal(format!("blocking task failed: {err}")))
}

/// Hashes `password` on a blocking thread.
pub async fn hash_blocking(password: String) -> Result<String, AppError> {
    on_blocking_thread(move || hash(&password))
        .await?
        .map_err(|err| AppError::Internal(format!("hashing failed: {err}")))
}

/// Checks `password` against the stored hash of an account on a blocking thread. `None` means the account has no
/// password yet, or does not exist: the check still runs, against [`DUMMY_HASH`], and answers false.
pub async fn check_blocking(stored: Option<String>, password: String) -> Result<bool, AppError> {
    on_blocking_thread(move || match stored {
        Some(stored) => verify(&stored, &password),
        None => {
            let _ = verify(&DUMMY_HASH, &password);
            false
        }
    })
    .await
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use super::*;

    #[test]
    fn a_hash_verifies_its_own_password_only() {
        let stored = hash("correct horse battery").expect("hashing succeeds");

        assert!(stored.starts_with("$argon2id$"), "{stored}");
        assert!(verify(&stored, "correct horse battery"));
        assert!(!verify(&stored, "correct horse batter"));
        assert!(!verify(&stored, ""));
    }

    #[test]
    fn two_hashes_of_one_password_differ_because_of_the_salt() {
        let first = hash("the same password").expect("hashing succeeds");
        let second = hash("the same password").expect("hashing succeeds");

        assert_ne!(first, second);
    }

    #[test]
    fn a_malformed_stored_hash_never_matches() {
        assert!(!verify("not a phc string", "anything"));
    }

    #[tokio::test]
    async fn the_blocking_check_answers_false_without_a_stored_hash() {
        let stored = hash_blocking("correct horse battery".to_owned())
            .await
            .expect("hashing succeeds");

        assert!(
            check_blocking(Some(stored.clone()), "correct horse battery".to_owned())
                .await
                .expect("checks")
        );
        assert!(
            !check_blocking(Some(stored), "wrong password here".to_owned())
                .await
                .expect("checks")
        );
        assert!(
            !check_blocking(None, "correct horse battery".to_owned())
                .await
                .expect("checks")
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn no_more_hashes_run_at_once_than_there_are_permits() {
        let stored = hash("correct horse battery").expect("hashing succeeds");
        let tasks: Vec<_> = (0..MAX_CONCURRENT_HASHES * 4)
            .map(|_| {
                let stored = stored.clone();
                tokio::spawn(async move {
                    check_blocking(Some(stored), "wrong password here".to_owned()).await
                })
            })
            .collect();
        for task in tasks {
            assert!(!task.await.expect("the task ran").expect("the check ran"));
        }

        let peak = PEAK.load(Ordering::SeqCst);
        assert!(
            peak <= MAX_CONCURRENT_HASHES,
            "{peak} hashes ran at once, the limit is {MAX_CONCURRENT_HASHES}"
        );
    }
}
