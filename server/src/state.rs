//! Shared state of every handler (SPEC section 3).

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use chrono::Duration as ChronoDuration;
use sqlx::PgPool;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use uuid::Uuid;

use crate::{
    assistant::providers::ProviderClient,
    auth::limiter::{LoginLimiter, MAX_TRACKED},
    config::Config,
    domain::model_connections::{Context, TESTS_PER_MINUTE},
    oauth::{clients::ClientRegistry, fetch::PublicFetcher, limits::RequestLimits},
    secrets::Cipher,
};

/// File transfers, uploads and downloads of attachments, that run at once in the whole process (milestone M4-0S, item 4). A
/// request that finds no free slot answers `rate_limited` with `Retry-After: 1`.
pub const MAX_TRANSFERS: usize = 16;

/// The transfers one user may hold at once: half of [`MAX_TRANSFERS`], so that one user cannot take every slot, and more than
/// the six connections a browser opens to one origin (milestone M4 security review, finding 1).
pub const MAX_TRANSFERS_PER_USER: usize = MAX_TRANSFERS / 2;

/// How long the body of an upload may take to arrive, from its first byte to its last. The slot of an upload is held while its
/// body arrives, so a body that stops must not hold it for ever (milestone M4 security review, finding 1).
pub const UPLOAD_BODY_TIMEOUT: Duration = Duration::from_secs(120);

/// Writes one client user may make in one window of [`CLIENT_WRITES_WINDOW_MINUTES`]: tickets, messages and files together
/// (milestone M3, security review). A client user's writes are not capped otherwise, so a flood of them is refused here.
pub const CLIENT_WRITES_MAX: usize = 120;

/// Length of the window of [`CLIENT_WRITES_MAX`] in minutes.
pub const CLIENT_WRITES_WINDOW_MINUTES: i64 = 10;

/// The assistant exchanges that run at once in the whole process (milestone M6, security review). Each one calls a provider and
/// spends tokens for it, so a message that finds every slot taken answers `rate_limited` with `Retry-After: 1`.
pub const MAX_RUNNING_EXCHANGES: usize = 8;

/// Database pool, configuration and the limiters. axum clones it into each request, and the clones share the limiters, so the
/// failures of one address count across requests, and the writes of one client user count across its requests.
#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    /// The pool of the OAuth endpoints (`/oauth/authorize`, `/oauth/token`, `/oauth/revoke`). They take their connections from it, so
    /// a flood of them cannot starve the API or the MCP endpoint (milestone M5, review finding 4). `serve` opens a pool of its own;
    /// otherwise it is the pool of `db`.
    pub oauth_db: PgPool,
    pub config: Arc<Config>,
    /// The login limiter (milestone M1), keyed by e-mail address.
    pub limiter: Arc<LoginLimiter>,
    /// Counts the writes of client users, keyed by user id: at most [`CLIENT_WRITES_MAX`] in each window. It is the same
    /// counter as the login limiter, with its own limits.
    pub client_writes: Arc<LoginLimiter>,
    /// The slots of the file transfers that run at once: [`MAX_TRANSFERS`] in the process. A handler holds one while it reads or
    /// writes a file (see [`AppState::take_transfer_slot`]).
    pub transfers: Arc<Semaphore>,
    /// The transfers that each user holds, at most [`MAX_TRANSFERS_PER_USER`] (see [`AppState::take_transfer_slot`]).
    pub user_transfers: Arc<UserTransfers>,
    /// How long the body of an upload may take to arrive: [`UPLOAD_BODY_TIMEOUT`]. A test may shorten it.
    pub upload_body_timeout: Duration,
    /// The CSV exports that run now, one per user (see [`ExportRegistry`]).
    pub exports: Arc<ExportRegistry>,
    /// The cipher of the sealed provider keys, from the master key. `None` only in a server without a master key, which `serve`
    /// never runs (milestone M6-S).
    pub cipher: Option<Arc<Cipher>>,
    /// The HTTP client of the provider calls (`assistant::providers`).
    pub providers: Arc<ProviderClient>,
    /// Counts the connection tests of each administrator: at most [`TESTS_PER_MINUTE`] in a minute (milestone M6-S).
    pub connection_tests: Arc<LoginLimiter>,
    /// Counts the messages each user sends to the assistant: at most `TASKEL_ASSISTANT_MESSAGES_PER_HOUR` in an hour (milestone M6-A).
    pub assistant_messages: Arc<LoginLimiter>,
    /// The assistant exchanges that run now, one for each session (see [`RunRegistry`]).
    pub assistant_runs: Arc<RunRegistry>,
    /// The assistant exchanges that run now in the whole process: at most [`MAX_RUNNING_EXCHANGES`]. A message that finds none
    /// free answers `rate_limited` (milestone M6, security review).
    pub assistant_slots: Arc<Semaphore>,
    /// The client metadata of the OAuth flow (milestone M5-A): the clients the operator pins, and the documents that are fetched,
    /// cached and limited. It fetches through the public fetcher; a test puts its own fetcher in its place.
    pub client_metadata: Arc<ClientRegistry>,
    /// The requests the OAuth endpoints count per client_id and per source of it (milestone M5, limits; review findings 1, 4 and 5).
    pub oauth_limits: Arc<RequestLimits>,
}

impl AppState {
    /// The state of a server over `db` with `config`, and fresh limiters and transfer slots.
    pub fn new(db: PgPool, config: Config) -> Self {
        let cipher = config
            .secret_key
            .as_ref()
            .map(|key| Arc::new(Cipher::new(key)));
        let messages_per_hour =
            usize::try_from(config.assistant.messages_per_hour).unwrap_or(usize::MAX);
        let oauth_db = db.clone();
        Self {
            db,
            oauth_db,
            cipher,
            providers: Arc::new(ProviderClient::new()),
            connection_tests: Arc::new(LoginLimiter::with_limits(
                TESTS_PER_MINUTE,
                ChronoDuration::minutes(1),
                MAX_TRACKED,
            )),
            assistant_messages: Arc::new(LoginLimiter::with_limits(
                messages_per_hour,
                ChronoDuration::hours(1),
                MAX_TRACKED,
            )),
            assistant_runs: Arc::new(RunRegistry::default()),
            assistant_slots: Arc::new(Semaphore::new(MAX_RUNNING_EXCHANGES)),
            config: Arc::new(config),
            limiter: Arc::new(LoginLimiter::default()),
            client_writes: Arc::new(LoginLimiter::with_limits(
                CLIENT_WRITES_MAX,
                ChronoDuration::minutes(CLIENT_WRITES_WINDOW_MINUTES),
                MAX_TRACKED,
            )),
            transfers: Arc::new(Semaphore::new(MAX_TRANSFERS)),
            user_transfers: Arc::new(UserTransfers::default()),
            upload_body_timeout: UPLOAD_BODY_TIMEOUT,
            exports: Arc::new(ExportRegistry::default()),
            client_metadata: Arc::new(ClientRegistry::new(Arc::new(PublicFetcher::new()))),
            oauth_limits: Arc::new(RequestLimits::new()),
        }
    }

    /// The master key and the operator's assistant limits, as the connection functions of `domain::model_connections` take them.
    pub fn assistant_context(&self) -> Context<'_> {
        Context {
            cipher: self.cipher.as_deref(),
            limits: &self.config.assistant,
        }
    }

    /// The slot of one file transfer of `user`: a share of the user, at most [`MAX_TRANSFERS_PER_USER`], and one of the process's
    /// [`MAX_TRANSFERS`]. `None` when either is taken, and then nothing stays held. Both are given back when the slot drops.
    pub fn take_transfer_slot(&self, user: Uuid) -> Option<TransferSlot> {
        let share = self.user_transfers.try_take(user)?;
        let process = Arc::clone(&self.transfers).try_acquire_owned().ok()?;
        Some(TransferSlot {
            _process: process,
            _share: share,
        })
    }
}

/// A slot of one file transfer: one of the process's slots and one share of its user. Dropping it gives both back.
pub struct TransferSlot {
    _process: OwnedSemaphorePermit,
    _share: UserShare,
}

/// The transfers that each user holds, keyed by user id. An entry is there only while its user holds a transfer, so the map
/// never holds more entries than the process has transfer slots.
#[derive(Debug, Default)]
pub struct UserTransfers {
    held: Mutex<HashMap<Uuid, usize>>,
}

impl UserTransfers {
    /// A share of one transfer for `user`, when the user holds fewer than [`MAX_TRANSFERS_PER_USER`]. The share is given back when
    /// it drops.
    pub fn try_take(self: &Arc<Self>, user: Uuid) -> Option<UserShare> {
        let mut held = self.lock();
        let count = held.get(&user).copied().unwrap_or(0);
        if count >= MAX_TRANSFERS_PER_USER {
            return None;
        }
        held.insert(user, count + 1);
        Some(UserShare {
            user,
            registry: Arc::clone(self),
        })
    }

    /// The number of transfers `user` holds now.
    pub fn held(&self, user: Uuid) -> usize {
        self.lock().get(&user).copied().unwrap_or(0)
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<Uuid, usize>> {
        // The map is only counted, never left half-updated, so a poisoned lock still holds correct counts.
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One share of the transfers of a user. Dropping it gives the share back.
#[derive(Debug)]
pub struct UserShare {
    user: Uuid,
    registry: Arc<UserTransfers>,
}

impl Drop for UserShare {
    fn drop(&mut self) {
        let mut held = self.registry.lock();
        match held.get(&self.user).copied() {
            Some(count) if count > 1 => {
                held.insert(self.user, count - 1);
            }
            _ => {
                held.remove(&self.user);
            }
        }
    }
}

/// The CSV exports that run at once, one for each user (milestone M6-0S, item 4). A CSV export is built in memory, so a user who
/// starts a second one while the first runs gets `rate_limited` for the second. The slot is given back when the answer is built.
#[derive(Debug, Default)]
pub struct ExportRegistry {
    running: Mutex<HashSet<Uuid>>,
}

impl ExportRegistry {
    /// The slot of one export of `user`, or `None` when that user's export is already running.
    pub fn try_start(self: &Arc<Self>, user: Uuid) -> Option<ExportSlot> {
        if self.lock().insert(user) {
            Some(ExportSlot {
                user,
                registry: Arc::clone(self),
            })
        } else {
            None
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashSet<Uuid>> {
        // The set is only inserted into and removed from, never left half-updated, so a poisoned lock still holds correct entries.
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The slot of one CSV export. Dropping it lets the user start another export.
#[derive(Debug)]
pub struct ExportSlot {
    user: Uuid,
    registry: Arc<ExportRegistry>,
}

impl Drop for ExportSlot {
    fn drop(&mut self) {
        self.registry.lock().remove(&self.user);
    }
}

/// The assistant exchanges that run now, one for each session (milestone M6-A, "One exchange at a time per session"). A message
/// that finds its session busy answers `conflict`. The slot is given back when the exchange ends, however it ends.
#[derive(Debug, Default)]
pub struct RunRegistry {
    running: Mutex<HashSet<Uuid>>,
}

impl RunRegistry {
    /// The slot of one exchange of `session`, or `None` while another exchange of that session runs.
    pub fn try_start(self: &Arc<Self>, session: Uuid) -> Option<RunSlot> {
        if self.lock().insert(session) {
            Some(RunSlot {
                session,
                registry: Arc::clone(self),
            })
        } else {
            None
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashSet<Uuid>> {
        // The set is only inserted into and removed from, never left half-updated, so a poisoned lock still holds correct entries.
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The slot of one assistant exchange. Dropping it lets the next message of the session run.
#[derive(Debug)]
pub struct RunSlot {
    session: Uuid,
    registry: Arc<RunRegistry>,
}

impl Drop for RunSlot {
    fn drop(&mut self) {
        self.registry.lock().remove(&self.session);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_user_runs_one_export_and_another_user_is_not_blocked() {
        let registry = Arc::new(ExportRegistry::default());
        let ana = Uuid::now_v7();
        let ben = Uuid::now_v7();
        let first = registry.try_start(ana).expect("the first export starts");
        assert!(registry.try_start(ana).is_none(), "a second one waits");
        assert!(
            registry.try_start(ben).is_some(),
            "another user is not blocked"
        );
        drop(first);
        assert!(registry.try_start(ana).is_some(), "the slot comes back");
    }

    #[test]
    fn a_user_holds_its_share_and_gets_each_transfer_back() {
        let registry = Arc::new(UserTransfers::default());
        let ana = Uuid::now_v7();
        let ben = Uuid::now_v7();

        let held: Vec<UserShare> = (0..MAX_TRANSFERS_PER_USER)
            .map(|_| registry.try_take(ana).expect("the share is not full yet"))
            .collect();
        assert!(registry.try_take(ana).is_none(), "the share is full");
        assert!(
            registry.try_take(ben).is_some(),
            "another user is not blocked"
        );
        assert_eq!(registry.held(ana), MAX_TRANSFERS_PER_USER);

        drop(held);
        assert_eq!(registry.held(ana), 0);
        assert!(registry.try_take(ana).is_some(), "the share comes back");
    }

    #[test]
    fn a_user_without_transfers_leaves_no_entry_behind() {
        let registry = Arc::new(UserTransfers::default());
        let ana = Uuid::now_v7();

        let share = registry.try_take(ana).expect("a share");
        drop(share);

        assert!(registry.lock().is_empty());
    }
}
