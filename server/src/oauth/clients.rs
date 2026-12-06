//! The client metadata registry of the OAuth flow (milestone M5-A): the clients that the operator pins in
//! `TASKEL_OAUTH_CLIENTS_FILE`, which are never fetched, and the fetched documents with their caches and limits. The rules that a
//! document must meet are in `domain::oauth_clients`; the fetch itself is behind `oauth::fetch::MetadataFetcher`.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use chrono::{DateTime, Duration, Utc};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use url::Url;

use super::fetch::MetadataFetcher;
use crate::{
    auth::limiter::LoginLimiter,
    domain::oauth_clients::{self, ClientMetadata},
};

/// How long a good document stays in the cache: five minutes (milestone M5, metadata fetch).
pub const GOOD_DOCUMENT_TTL_MINUTES: i64 = 5;

/// How long a failed fetch, or a document that does not meet the rules, stays in the cache: one minute.
pub const FAILED_FETCH_TTL_SECONDS: i64 = 60;

/// The documents the cache holds at most: 256. When it is full, an expired entry goes first, then the entry that expires soonest.
pub const MAX_CACHED_DOCUMENTS: usize = 256;

/// The fetches that run at once: four. A fetch that finds none free is refused with `temporarily_unavailable`.
pub const MAX_CONCURRENT_FETCHES: usize = 4;

/// The fetches that may start in one minute: thirty. Over that, the fetch is refused with `temporarily_unavailable`.
pub const MAX_FETCH_STARTS_PER_MINUTE: usize = 30;

/// The fetches that may start in one minute for one registrable domain (see [`registrable_domain`]): five (milestone M5, review finding
/// 3). A domain that serves many client ids, or many names, cannot spend the whole budget of [`MAX_FETCH_STARTS_PER_MINUTE`] and leave
/// the other domains none (milestone M5, review finding 2: the budget is per domain, not per name).
pub const MAX_FETCH_STARTS_PER_DOMAIN_PER_MINUTE: usize = 5;

/// How long after its expiry the last good document of a client is still served, while the refetch of it is refused by a limit: an
/// hour (milestone M5, review finding 2). A client whose document is known keeps its connection while the budget of fetches is spent.
pub const STALE_DOCUMENT_MINUTES: i64 = 60;

/// The registrable domains whose fetch starts are counted at once: 4,096. A full table forgets its least recently used domain for a new
/// one (see `LoginLimiter::evicting_least_recent`).
const MAX_TRACKED_DOMAINS: usize = 4_096;

/// The one key that the fetch starts are counted under.
const FETCH_START_KEY: &str = "fetch";

/// Why the metadata of a client is not available to a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolveError {
    /// The document cannot be used: the client_id is not valid, the fetch failed, or the document does not meet the rules.
    Invalid,
    /// No fetch may start now, because of the limits of [`MAX_CONCURRENT_FETCHES`] or [`MAX_FETCH_STARTS_PER_MINUTE`].
    Unavailable { retry_after_secs: u64 },
}

/// One cache entry: a good document, or `None` for a remembered failure, valid until `expires_at`.
#[derive(Debug, Clone)]
struct Entry {
    document: Option<Arc<ClientMetadata>>,
    expires_at: DateTime<Utc>,
}

/// The fetched documents, by client_id.
#[derive(Debug, Default)]
struct Cache {
    entries: HashMap<String, Entry>,
}

impl Cache {
    /// The outcome of a fresh entry: `Some(Some(document))` for a good document, `Some(None)` for a remembered failure, and `None`
    /// when no fresh entry exists.
    fn get(&self, client_id: &str, now: DateTime<Utc>) -> Option<Option<Arc<ClientMetadata>>> {
        self.entries
            .get(client_id)
            .filter(|entry| entry.expires_at > now)
            .map(|entry| entry.document.clone())
    }

    /// The last good document of a client, when it expired no more than [`STALE_DOCUMENT_MINUTES`] ago. A remembered failure is not
    /// one. It serves a client whose refetch a limit refuses (milestone M5, review finding 2).
    fn stale(&self, client_id: &str, now: DateTime<Utc>) -> Option<Arc<ClientMetadata>> {
        self.entries
            .get(client_id)
            .filter(|entry| entry.expires_at + Duration::minutes(STALE_DOCUMENT_MINUTES) > now)
            .and_then(|entry| entry.document.clone())
    }

    /// Stores an outcome. A full cache first drops the entries that are past their stale window, then a remembered failure (the one
    /// that expires soonest), and only then a good document, so that a flood of unknown clients cannot push out the last good
    /// document of a client. It never holds more than [`MAX_CACHED_DOCUMENTS`].
    fn put(&mut self, client_id: &str, document: Option<Arc<ClientMetadata>>, now: DateTime<Utc>) {
        let ttl = if document.is_some() {
            Duration::minutes(GOOD_DOCUMENT_TTL_MINUTES)
        } else {
            Duration::seconds(FAILED_FETCH_TTL_SECONDS)
        };
        if !self.entries.contains_key(client_id) && self.entries.len() >= MAX_CACHED_DOCUMENTS {
            // A good document stays a while after its expiry, to be served while its refetch is refused; a failure is of no use after its own
            // expiry, so it is dropped then.
            let stale_window = Duration::minutes(STALE_DOCUMENT_MINUTES);
            self.entries.retain(|_, entry| {
                if entry.document.is_some() {
                    entry.expires_at + stale_window > now
                } else {
                    entry.expires_at > now
                }
            });
            if self.entries.len() >= MAX_CACHED_DOCUMENTS {
                // A failure (`false`) sorts before a good document (`true`); within each kind, the entry that expires soonest goes first.
                let victim = self
                    .entries
                    .iter()
                    .min_by_key(|(_, entry)| (entry.document.is_some(), entry.expires_at))
                    .map(|(key, _)| key.clone());
                if let Some(key) = victim {
                    self.entries.remove(&key);
                }
            }
        }
        self.entries.insert(
            client_id.to_owned(),
            Entry {
                document,
                expires_at: now + ttl,
            },
        );
    }
}

/// The client metadata registry of the server, one in `AppState`.
pub struct ClientRegistry {
    fetcher: Arc<dyn MetadataFetcher>,
    known: HashMap<String, Arc<ClientMetadata>>,
    cache: Mutex<Cache>,
    slots: Arc<Semaphore>,
    starts: LoginLimiter,
    domain_starts: LoginLimiter,
}

impl ClientRegistry {
    /// A registry that fetches through `fetcher`, with no client pinned.
    pub fn new(fetcher: Arc<dyn MetadataFetcher>) -> Self {
        Self {
            fetcher,
            known: HashMap::new(),
            cache: Mutex::new(Cache::default()),
            slots: Arc::new(Semaphore::new(MAX_CONCURRENT_FETCHES)),
            starts: LoginLimiter::with_limits(MAX_FETCH_STARTS_PER_MINUTE, Duration::minutes(1), 1),
            domain_starts: LoginLimiter::with_limits(
                MAX_FETCH_STARTS_PER_DOMAIN_PER_MINUTE,
                Duration::minutes(1),
                MAX_TRACKED_DOMAINS,
            )
            .evicting_least_recent(),
        }
    }

    /// The same registry with the clients the operator pins (`TASKEL_OAUTH_CLIENTS_FILE`). A pinned client is never fetched.
    #[must_use]
    pub fn with_known(mut self, known: HashMap<String, ClientMetadata>) -> Self {
        self.known = known
            .into_iter()
            .map(|(client_id, document)| (client_id, Arc::new(document)))
            .collect();
        self
    }

    /// The metadata of `client_id` at `now`: a pinned client, a fresh cache entry, or else a fetch that the limits may refuse.
    /// A failed fetch is remembered for a minute, and a good document for five. A fetch that a limit refuses serves the last good
    /// document of the client when there is one, up to [`STALE_DOCUMENT_MINUTES`] after it expired (milestone M5, review finding 2).
    pub async fn resolve(
        &self,
        client_id: &str,
        now: DateTime<Utc>,
    ) -> Result<Arc<ClientMetadata>, ResolveError> {
        if let Some(document) = self.known.get(client_id) {
            return Ok(Arc::clone(document));
        }
        let cached = self.lock().get(client_id, now);
        if let Some(outcome) = cached {
            return outcome.ok_or(ResolveError::Invalid);
        }
        let url = oauth_clients::parse_client_id(client_id).map_err(|_| ResolveError::Invalid)?;
        // The slot is held until the fetch ends, and it is given back at once when a budget refuses the fetch.
        let _slot = match self.begin_fetch(&url, now) {
            Ok(slot) => slot,
            Err(refused) => {
                return self.lock().stale(client_id, now).ok_or(refused);
            }
        };
        let document = match self.fetcher.fetch(&url).await {
            Ok(body) => oauth_clients::parse_document(client_id, &body)
                .ok()
                .map(Arc::new),
            Err(_) => None,
        };
        self.lock().put(client_id, document.clone(), now);
        document.ok_or(ResolveError::Invalid)
    }

    /// The slot of one fetch and the budgets that let it start, in that order: the slot first (a request that finds none free waits for
    /// nothing), then the budget of the client's registrable domain, then the budget of the whole registry, which stays the backstop.
    /// A refused fetch starts nothing and counts nowhere else.
    fn begin_fetch(
        &self,
        url: &Url,
        now: DateTime<Utc>,
    ) -> Result<OwnedSemaphorePermit, ResolveError> {
        let slot =
            Arc::clone(&self.slots)
                .try_acquire_owned()
                .map_err(|_| ResolveError::Unavailable {
                    retry_after_secs: 1,
                })?;
        let domain = registrable_domain(url.host_str().unwrap_or_default());
        if let Err(retry_after_secs) = self.domain_starts.begin_attempt(&domain, now) {
            return Err(ResolveError::Unavailable { retry_after_secs });
        }
        if let Err(retry_after_secs) = self.starts.begin_attempt(FETCH_START_KEY, now) {
            return Err(ResolveError::Unavailable { retry_after_secs });
        }
        Ok(slot)
    }

    fn lock(&self) -> MutexGuard<'_, Cache> {
        // The cache is only read and written whole, so a poisoned lock still holds a table that can be used.
        self.cache.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The registrable domain of a host, which one fetch budget counts (milestone M5, review finding 2): its last two labels, so that
/// `a.b.evil.example` and `c.evil.example` share the budget of `evil.example`. A name of one label is its own domain. The rule has no
/// public-suffix list: a suffix of two labels, such as `co.uk`, makes every name under it share one budget. That is a coarser limit,
/// and never a weaker one.
pub fn registrable_domain(host: &str) -> String {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let labels: Vec<&str> = host.split('.').collect();
    match labels.len() {
        0 | 1 => host,
        count => labels[count - 2..].join("."),
    }
}

/// The operator's file of pinned clients could not be used, so the server does not start (`TASKEL_OAUTH_CLIENTS_FILE`).
#[derive(Debug, thiserror::Error)]
#[error("TASKEL_OAUTH_CLIENTS_FILE {}: {reason}", .path.display())]
pub struct KnownClientsError {
    path: PathBuf,
    reason: String,
}

/// The pinned clients of the file at `path`, or none when no file is set. The file is read once, at start.
pub fn load_known(
    path: Option<&Path>,
) -> Result<HashMap<String, ClientMetadata>, KnownClientsError> {
    let Some(path) = path else {
        return Ok(HashMap::new());
    };
    let text = std::fs::read_to_string(path).map_err(|err| KnownClientsError {
        path: path.to_owned(),
        reason: format!("it cannot be read: {err}"),
    })?;
    parse_known(&text).map_err(|reason| KnownClientsError {
        path: path.to_owned(),
        reason,
    })
}

/// The pinned clients of a file's text: a JSON object of `"<client_id>": <metadata document>`. Each key must be a client_id that
/// `oauth_clients::parse_client_id` accepts, and each document meets the same rules as a fetched one, with `client_id` equal to its key.
pub fn parse_known(text: &str) -> Result<HashMap<String, ClientMetadata>, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|err| format!("it is not JSON: {err}"))?;
    let entries = value
        .as_object()
        .ok_or_else(|| "it must hold one JSON object".to_owned())?;
    entries
        .iter()
        .map(|(client_id, document)| {
            oauth_clients::parse_client_id(client_id)
                .map_err(|reason| format!("{client_id:?}: {reason}"))?;
            let metadata = oauth_clients::document_from_value(client_id, document)
                .map_err(|reason| format!("{client_id:?}: {reason}"))?;
            Ok((client_id.clone(), metadata))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::{
        sync::atomic::{AtomicUsize, Ordering},
        time::Duration as StdDuration,
    };

    use futures_util::future::BoxFuture;
    use serde_json::json;
    use url::Url;

    use super::*;
    use crate::oauth::fetch::FetchError;

    const CLIENT: &str = "https://client.example/metadata";

    /// A fetcher that counts its calls, waits `delay` and answers with `body`.
    struct Scripted {
        calls: AtomicUsize,
        delay: StdDuration,
        body: Option<Vec<u8>>,
    }

    impl Scripted {
        fn answering(body: Option<Vec<u8>>) -> Arc<Self> {
            Arc::new(Self {
                calls: AtomicUsize::new(0),
                delay: StdDuration::ZERO,
                body,
            })
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    impl MetadataFetcher for Scripted {
        fn fetch<'a>(&'a self, _url: &'a Url) -> BoxFuture<'a, Result<Vec<u8>, FetchError>> {
            Box::pin(async move {
                self.calls.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(self.delay).await;
                self.body.clone().ok_or(FetchError::Unreachable)
            })
        }
    }

    fn body_of(client_id: &str) -> Vec<u8> {
        serde_json::to_vec(&json!({
            "client_id": client_id,
            "client_name": "Scripted",
            "redirect_uris": ["https://client.example/callback"],
        }))
        .expect("the document is JSON")
    }

    fn at(seconds: i64) -> DateTime<Utc> {
        DateTime::<Utc>::from_timestamp(1_800_000_000, 0).expect("a valid instant")
            + Duration::seconds(seconds)
    }

    #[test]
    fn a_good_document_stays_five_minutes_and_a_failure_one_minute() {
        let document = Arc::new(parse_document_for(CLIENT));
        let mut cache = Cache::default();
        cache.put(CLIENT, Some(Arc::clone(&document)), at(0));
        cache.put("https://gone.example/m", None, at(0));

        assert!(cache.get(CLIENT, at(299)).is_some_and(|hit| hit.is_some()));
        assert!(cache.get(CLIENT, at(301)).is_none(), "after five minutes");
        assert_eq!(
            cache.get("https://gone.example/m", at(59)),
            Some(None),
            "a failure is remembered"
        );
        assert!(cache.get("https://gone.example/m", at(61)).is_none());
    }

    fn parse_document_for(client_id: &str) -> ClientMetadata {
        oauth_clients::parse_document(client_id, &body_of(client_id)).expect("a valid document")
    }

    #[test]
    fn the_cache_never_holds_more_than_its_maximum() {
        // Good documents, so that every entry is still fresh when the cache fills: the entry that expires soonest leaves first.
        let mut cache = Cache::default();
        let total = MAX_CACHED_DOCUMENTS + 44;
        for index in 0..total {
            let client = format!("https://c{index}.example/m");
            let document = Arc::new(parse_document_for(&client));
            cache.put(&client, Some(document), at(index as i64));
        }

        assert_eq!(cache.entries.len(), MAX_CACHED_DOCUMENTS);
        let newest = format!("https://c{}.example/m", total - 1);
        assert!(
            cache.get(&newest, at(total as i64)).is_some(),
            "the newest entry is kept"
        );
        assert!(
            cache
                .get("https://c0.example/m", at(total as i64))
                .is_none(),
            "the entry that expires soonest left"
        );
    }

    #[tokio::test]
    async fn a_pinned_client_is_never_fetched() {
        let fetcher = Scripted::answering(None);
        let known = HashMap::from([(CLIENT.to_owned(), parse_document_for(CLIENT))]);
        let registry = ClientRegistry::new(fetcher.clone()).with_known(known);

        let document = registry.resolve(CLIENT, at(0)).await.expect("pinned");

        assert_eq!(document.client_id, CLIENT);
        assert_eq!(fetcher.calls(), 0);
    }

    #[tokio::test]
    async fn a_fetched_document_is_cached_and_a_failed_one_is_remembered() {
        let good = Scripted::answering(Some(body_of(CLIENT)));
        let registry = ClientRegistry::new(good.clone());
        registry.resolve(CLIENT, at(0)).await.expect("fetched");
        registry.resolve(CLIENT, at(10)).await.expect("cached");
        assert_eq!(good.calls(), 1, "a fresh entry is not fetched again");

        let failing = Scripted::answering(None);
        let registry = ClientRegistry::new(failing.clone());
        assert_eq!(
            registry.resolve(CLIENT, at(0)).await,
            Err(ResolveError::Invalid)
        );
        assert_eq!(
            registry.resolve(CLIENT, at(30)).await,
            Err(ResolveError::Invalid)
        );
        assert_eq!(failing.calls(), 1, "the failure is remembered for a minute");
        registry.resolve(CLIENT, at(61)).await.ok();
        assert_eq!(failing.calls(), 2, "after a minute it is fetched again");
    }

    #[tokio::test]
    async fn a_document_for_another_client_is_not_valid() {
        let fetcher = Scripted::answering(Some(body_of("https://other.example/m")));
        let registry = ClientRegistry::new(fetcher);

        assert_eq!(
            registry.resolve(CLIENT, at(0)).await,
            Err(ResolveError::Invalid),
            "its client_id is not the URL"
        );
    }

    #[tokio::test]
    async fn a_client_id_that_is_not_fetchable_is_invalid_without_a_fetch() {
        let fetcher = Scripted::answering(Some(body_of("http://client.example/m")));
        let registry = ClientRegistry::new(fetcher.clone());

        assert_eq!(
            registry.resolve("http://client.example/m", at(0)).await,
            Err(ResolveError::Invalid)
        );
        assert_eq!(fetcher.calls(), 0);
    }

    #[tokio::test]
    async fn the_fetch_starts_are_limited_to_thirty_a_minute() {
        let fetcher = Scripted::answering(None);
        let registry = ClientRegistry::new(fetcher.clone());
        for index in 0..MAX_FETCH_STARTS_PER_MINUTE {
            let client = format!("https://c{index}.example/m");
            assert_eq!(
                registry.resolve(&client, at(0)).await,
                Err(ResolveError::Invalid)
            );
        }

        let refused = registry.resolve("https://c30.example/m", at(0)).await;

        assert_eq!(
            refused,
            Err(ResolveError::Unavailable {
                retry_after_secs: 60
            })
        );
        assert_eq!(fetcher.calls(), MAX_FETCH_STARTS_PER_MINUTE);
    }

    #[tokio::test]
    async fn the_fetch_starts_are_limited_per_registrable_domain_too() {
        // Five names of one domain, and a sixth with a sub-name: the budget is the domain's, so the sixth start waits (review finding 2:
        // names used to have a budget each, so six of them spent the budget of the whole registry).
        let fetcher = Scripted::answering(None);
        let registry = ClientRegistry::new(fetcher.clone());
        for index in 0..MAX_FETCH_STARTS_PER_DOMAIN_PER_MINUTE {
            let client = format!("https://flood.example/client{index}");
            assert_eq!(
                registry.resolve(&client, at(0)).await,
                Err(ResolveError::Invalid)
            );
        }

        let refused = registry
            .resolve("https://api.flood.example/one-more", at(0))
            .await;

        assert_eq!(
            refused,
            Err(ResolveError::Unavailable {
                retry_after_secs: 60
            }),
            "a sixth client id of the domain waits, whatever its name"
        );
        assert_eq!(
            fetcher.calls(),
            MAX_FETCH_STARTS_PER_DOMAIN_PER_MINUTE,
            "and it is not fetched"
        );
        assert_eq!(
            registry
                .resolve("https://other.example/client", at(0))
                .await,
            Err(ResolveError::Invalid),
            "another domain still has its budget"
        );
        assert_eq!(
            fetcher.calls(),
            MAX_FETCH_STARTS_PER_DOMAIN_PER_MINUTE + 1,
            "the refused start did not spend the registry's budget, so the other domain could start"
        );
    }

    #[test]
    fn a_registrable_domain_is_the_last_two_labels_of_a_name() {
        assert_eq!(registrable_domain("evil.example"), "evil.example");
        assert_eq!(registrable_domain("a.b.evil.example"), "evil.example");
        assert_eq!(registrable_domain("Evil.Example."), "evil.example");
        assert_eq!(registrable_domain("localhost"), "localhost");
    }

    #[tokio::test]
    async fn a_refused_refetch_serves_the_last_good_document_for_a_while() {
        // The good document is fresh for five minutes. At 5:30 six names of its domain start fetches, so the domain's budget is spent
        // for the minute. At 6:00 the document's refetch is refused: the last good document is served, and the refused fetch does not
        // start (review finding 2).
        let fetcher = Scripted::answering(Some(body_of(CLIENT)));
        let registry = ClientRegistry::new(fetcher.clone());
        registry.resolve(CLIENT, at(0)).await.expect("fetched");
        for index in 0..MAX_FETCH_STARTS_PER_DOMAIN_PER_MINUTE {
            let other = format!("https://other{index}.client.example/metadata");
            assert_eq!(
                registry.resolve(&other, at(330)).await,
                Err(ResolveError::Invalid),
                "{other} is fetched and fails"
            );
        }
        let calls = fetcher.calls();

        let served = registry
            .resolve(CLIENT, at(360))
            .await
            .expect("the last good document is served while its refetch is refused");

        assert_eq!(served.client_id, CLIENT);
        assert_eq!(fetcher.calls(), calls, "the refused refetch did not start");
    }

    #[tokio::test]
    async fn a_last_good_document_is_not_served_after_its_stale_window() {
        let fetcher = Scripted::answering(Some(body_of(CLIENT)));
        let registry = ClientRegistry::new(fetcher.clone());
        registry.resolve(CLIENT, at(0)).await.expect("fetched");
        let stale_until = GOOD_DOCUMENT_TTL_MINUTES * 60 + STALE_DOCUMENT_MINUTES * 60;
        assert!(
            registry.lock().stale(CLIENT, at(stale_until - 1)).is_some(),
            "inside the stale window the document is served"
        );
        assert!(
            registry.lock().stale(CLIENT, at(stale_until + 1)).is_none(),
            "after it, nothing is served"
        );
    }

    #[test]
    fn a_flood_of_failures_does_not_push_out_a_good_document() {
        // A full cache takes a remembered failure out before it takes a good document (review finding 2).
        let mut cache = Cache::default();
        cache.put(CLIENT, Some(Arc::new(parse_document_for(CLIENT))), at(0));
        for index in 0..MAX_CACHED_DOCUMENTS {
            cache.put(&format!("https://f{index}.example/m"), None, at(1));
        }

        assert_eq!(cache.entries.len(), MAX_CACHED_DOCUMENTS);
        assert!(
            cache.stale(CLIENT, at(2)).is_some(),
            "the good document is still there, to be served while a refetch is refused"
        );
    }

    #[tokio::test]
    async fn at_most_four_fetches_run_at_once() {
        let fetcher = Arc::new(Scripted {
            calls: AtomicUsize::new(0),
            delay: StdDuration::from_millis(50),
            body: None,
        });
        let registry = ClientRegistry::new(fetcher.clone());

        // The futures are polled together on this task: the first four take a slot and wait for their fetch, and the next two
        // find no slot free, so they answer at once.
        let (a, b, c, d, e, f) = tokio::join!(
            registry.resolve("https://c1.example/m", at(0)),
            registry.resolve("https://c2.example/m", at(0)),
            registry.resolve("https://c3.example/m", at(0)),
            registry.resolve("https://c4.example/m", at(0)),
            registry.resolve("https://c5.example/m", at(0)),
            registry.resolve("https://c6.example/m", at(0)),
        );

        for busy in [e, f] {
            assert_eq!(
                busy,
                Err(ResolveError::Unavailable {
                    retry_after_secs: 1
                })
            );
        }
        for fetched in [a, b, c, d] {
            assert_eq!(fetched, Err(ResolveError::Invalid));
        }
        assert_eq!(fetcher.calls(), MAX_CONCURRENT_FETCHES);
    }

    #[test]
    fn the_pinned_file_holds_valid_documents_only() {
        let text = serde_json::to_string(&json!({
            CLIENT: {
                "client_id": CLIENT,
                "redirect_uris": ["http://localhost/callback"],
                "client_name": "Pinned",
            }
        }))
        .expect("JSON");
        let known = parse_known(&text).expect("a valid file");
        assert_eq!(known[CLIENT].client_name.as_deref(), Some("Pinned"));

        let mismatch = r#"{"https://client.example/m": {"client_id": "https://other.example/m", "redirect_uris": ["https://x.example/cb"]}}"#;
        let err = parse_known(mismatch).expect_err("a document of another client");
        assert!(err.contains("client.example"), "{err}");

        let insecure = r#"{"http://client.example/m": {"client_id": "http://client.example/m", "redirect_uris": ["https://x.example/cb"]}}"#;
        assert!(
            parse_known(insecure).is_err(),
            "an http client_id is refused"
        );
        assert!(parse_known("[]").is_err(), "a file holds one object");
        assert!(parse_known("{not json").is_err());
    }
}
