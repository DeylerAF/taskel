//! The request limits of the OAuth endpoints (milestone M5, limits; review findings 1, 4 and 5). `GET /oauth/authorize`, `POST /oauth/token`
//! and `POST /oauth/revoke` count their requests per client_id, and per source of each client_id (see `oauth::source_key`). One client,
//! or one source, cannot take the share of the others: Claude Code's one client_id is shared by all its users, so a count per client_id
//! alone would let one anonymous caller refuse every other user's consent and refresh. The counts run before any transaction starts.

use chrono::{DateTime, Duration, Utc};

use crate::{
    auth::limiter::LoginLimiter,
    domain::{
        oauth_clients,
        oauth_requests::{CLIENT_REQUESTS_PER_MINUTE, SOURCE_REQUESTS_PER_MINUTE},
    },
};

/// The keys that the limits remember at once: 4,096 client ids and sources each. A full table gives its least recently used key to a new
/// one, so a flood of new keys cannot refuse a legitimate client for a minute (milestone M5, review finding 4).
pub const MAX_TRACKED_KEYS: usize = 4_096;

/// The counts of the OAuth endpoints: one per client_id, and one per source of each client_id.
pub struct RequestLimits {
    clients: LoginLimiter,
    sources: LoginLimiter,
}

impl RequestLimits {
    /// The limits of a server: [`CLIENT_REQUESTS_PER_MINUTE`] requests a minute for each client_id, and
    /// [`SOURCE_REQUESTS_PER_MINUTE`] of them for each source of it.
    pub fn new() -> Self {
        Self {
            clients: LoginLimiter::with_limits(
                CLIENT_REQUESTS_PER_MINUTE,
                Duration::minutes(1),
                MAX_TRACKED_KEYS,
            )
            .evicting_least_recent(),
            sources: LoginLimiter::with_limits(
                SOURCE_REQUESTS_PER_MINUTE,
                Duration::minutes(1),
                MAX_TRACKED_KEYS,
            )
            .evicting_least_recent(),
        }
    }

    /// Counts one request of `client_id` from `source`. A revocation that names no client has `None`, and its requests are counted for
    /// their source alone. The source's share is counted first: a request that the source's share refuses counts for the client nothing,
    /// and one source cannot use up the share of another. `Err` carries the whole seconds until the request may come again.
    pub fn begin(
        &self,
        client_id: Option<&str>,
        source: &str,
        now: DateTime<Utc>,
    ) -> Result<(), u64> {
        let client = client_id.map(client_key);
        let source_key = format!("{source}|{}", client.as_deref().unwrap_or_default());
        self.sources.begin_attempt(&source_key, now)?;
        match client {
            Some(client) => self.clients.begin_attempt(&client, now),
            None => Ok(()),
        }
    }
}

impl Default for RequestLimits {
    fn default() -> Self {
        Self::new()
    }
}

/// The key of a client_id in the limits: its normalised URL, so that two spellings of one address share one count. A client_id that is
/// not a valid one is counted as it was sent; the endpoints refuse those before they count (review finding 4).
fn client_key(client_id: &str) -> String {
    oauth_clients::parse_client_id(client_id)
        .map_or_else(|_| client_id.to_owned(), |url| url.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_table_of_client_ids_does_not_refuse_a_new_one() {
        // The limits of a server remember MAX_TRACKED_KEYS client ids at once. When they are full, a new client is admitted, and the
        // least recent key gives way (milestone M5, review finding 4). A flood of other ids does not keep a legitimate client out.
        let limits = RequestLimits::new();
        let now = DateTime::<Utc>::from_timestamp(1_800_000_000, 0).expect("a valid instant");
        for index in 0..MAX_TRACKED_KEYS {
            let client = format!("https://flood{index}.example/m");
            limits
                .begin(Some(&client), "203.0.113.1", now)
                .expect("a new key is admitted while the table has room");
        }

        assert!(
            limits
                .begin(Some("https://new.example/m"), "203.0.113.2", now)
                .is_ok(),
            "a new client is admitted by evicting the least recent key"
        );
    }

    #[test]
    fn a_source_has_its_share_of_a_client_and_a_refused_request_counts_for_nothing() {
        let limits = RequestLimits::new();
        let now = DateTime::<Utc>::from_timestamp(1_800_000_000, 0).expect("a valid instant");
        let client = "https://claude.example/oauth/metadata";
        for _ in 0..SOURCE_REQUESTS_PER_MINUTE {
            limits
                .begin(Some(client), "203.0.113.1", now)
                .expect("the source has its share");
        }
        assert!(limits.begin(Some(client), "203.0.113.1", now).is_err());
        // The refused requests of the first source did not use up the client's count: another source still has the rest of it.
        assert!(limits.begin(Some(client), "203.0.113.2", now).is_ok());
    }

    #[test]
    fn two_spellings_of_one_client_id_share_one_count() {
        let limits = RequestLimits::new();
        let now = DateTime::<Utc>::from_timestamp(1_800_000_000, 0).expect("a valid instant");
        for _ in 0..SOURCE_REQUESTS_PER_MINUTE {
            limits
                .begin(
                    Some("https://Claude.example/oauth/metadata"),
                    "203.0.113.1",
                    now,
                )
                .expect("the share");
        }
        assert!(
            limits
                .begin(
                    Some("https://claude.example:443/oauth/metadata"),
                    "203.0.113.1",
                    now
                )
                .is_err(),
            "the same address, spelled with its default port, is the same client"
        );
    }
}
