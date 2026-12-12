//! The three provider profiles of the ticket assistant (milestone M6, decisions in `docs/milestones/M6-assistant.md`): two wire
//! formats, the Messages format (Meta and Anthropic) and the Chat Completions format (Google Gemini, through its OpenAI-compatible
//! API), and the requests around them. A profile fixes its address, its headers and the paths below, and the server sends only what
//! the provider's documentation lists. Each path is one constant, so a change of a provider's API is one edit.
//!
//! Sources (`docs/research/meta-model-api.md`, `docs/research/claude-api-assistant.md`, read on 2026-11-14, and
//! `docs/research/gemini-openai-api.md`, read on 2026-12-12):
//! - Meta: `GET https://api.meta.ai/v1/models` with `Authorization: Bearer`; the list is `{"object":"list","data":[{"id",…}]}`.
//! - Anthropic: `GET https://api.anthropic.com/v1/models` with `x-api-key` and `anthropic-version`; the list is
//!   `{"data":[{"id",…}],"has_more",…}`.
//! - Gemini: `GET https://generativelanguage.googleapis.com/v1beta/openai/models` with `Authorization: Bearer`; the list is the
//!   OpenAI one, `{"object":"list","data":[{"id",…}]}`.
//!
//! This module holds the constants, the errors and the HTTP client of the profiles, and the connection test's model list. The
//! Messages requests and their answers are in `assistant::messages` and `assistant::stream`, the Chat Completions ones in
//! `assistant::chat`. The domain decides what a result means (`domain::model_connections`).

use std::{net::SocketAddr, time::Duration};

use reqwest::{
    Client, Url,
    dns::{Addrs, Name, Resolve, Resolving},
    header::{ACCEPT, AUTHORIZATION, HeaderMap, HeaderName, HeaderValue},
    redirect::Policy,
};

use crate::{domain::model_connections::ModelProvider, public_address::is_public, secrets::ApiKey};

/// Fixed address of the Meta profile (the origin; the paths below are added to it).
pub const META_BASE: &str = "https://api.meta.ai";
/// Path of the Meta model list, below [`META_BASE`].
pub const META_MODELS_PATH: &str = "/v1/models";
/// Path of the Meta Messages endpoint, below [`META_BASE`].
pub const META_MESSAGES_PATH: &str = "/v1/messages";

/// Fixed address of the Anthropic profile (the origin; the paths below are added to it).
pub const ANTHROPIC_BASE: &str = "https://api.anthropic.com";
/// Path of the Anthropic model list, below [`ANTHROPIC_BASE`].
pub const ANTHROPIC_MODELS_PATH: &str = "/v1/models";
/// Path of the Anthropic Messages endpoint, below [`ANTHROPIC_BASE`].
pub const ANTHROPIC_MESSAGES_PATH: &str = "/v1/messages";
/// Fixed address of the Gemini profile (the origin; the paths below are added to it). Google's OpenAI-compatible API, which Google
/// labels beta.
pub const GEMINI_BASE: &str = "https://generativelanguage.googleapis.com";
/// Path of the Gemini model list, below [`GEMINI_BASE`].
pub const GEMINI_MODELS_PATH: &str = "/v1beta/openai/models";
/// Path of the Gemini Chat Completions endpoint, below [`GEMINI_BASE`].
pub const GEMINI_CHAT_PATH: &str = "/v1beta/openai/chat/completions";

/// The `anthropic-version` header that both the list and the Messages requests send.
pub const ANTHROPIC_VERSION: &str = "2026-10-21";
/// The `anthropic-beta` value that the `fallbacks` parameter needs (the `claude-api` skill, "Refusal fallbacks").
pub const ANTHROPIC_FALLBACKS_BETA: &str = "server-side-fallback-2026-07-01";

/// The time the connection test waits for the provider, in total (the milestone's 10 second limit).
pub const TEST_TIMEOUT: Duration = Duration::from_secs(10);

/// How long a connection may take to open (TCP and TLS), for every call of a profile.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// How long a Messages request may wait for the provider to start its answer. A turn that sends nothing for 90 seconds is
/// abandoned (milestone M6-A, "an upstream turn that sends nothing for 90 seconds is abandoned"). The whole exchange has its own
/// limit of 180 seconds (`domain::assistant_exchange::EXCHANGE_LIMIT`), which also covers the retries.
pub const ANSWER_TIMEOUT: Duration = Duration::from_secs(90);

/// How long a streamed answer may stay silent before it counts as interrupted: the same 90 seconds as [`ANSWER_TIMEOUT`].
pub const STREAM_IDLE_TIMEOUT: Duration = Duration::from_secs(90);

/// The pauses before the first and before the second retry of a Messages request that failed before its answer (milestone M6:
/// "retry twice with a pause"). The `Retry-After` header is not read: a wait of a minute would keep the user's message open.
pub const RETRY_PAUSES: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(3)];

/// Largest error body of a Messages request that the client reads, in bytes (it looks for the binding error in it).
pub const MAX_ERROR_BYTES: usize = 64 * 1024;

/// Models asked for in one list. The connection test reads the first page only.
const LIST_LIMIT: u32 = 100;

/// Largest model list read from a provider, in bytes. A longer answer is an error, never read in full.
const MAX_LIST_BYTES: usize = 1024 * 1024;

/// The path of the model list of `provider`, below its address.
pub const fn models_path(provider: ModelProvider) -> &'static str {
    match provider {
        ModelProvider::Meta => META_MODELS_PATH,
        ModelProvider::Anthropic => ANTHROPIC_MODELS_PATH,
        ModelProvider::Gemini => GEMINI_MODELS_PATH,
    }
}

/// The path of the endpoint that answers a turn of `provider`, below its address: the Messages endpoint of Meta and Anthropic, the
/// Chat Completions endpoint of Gemini.
pub const fn messages_path(provider: ModelProvider) -> &'static str {
    match provider {
        ModelProvider::Meta => META_MESSAGES_PATH,
        ModelProvider::Anthropic => ANTHROPIC_MESSAGES_PATH,
        ModelProvider::Gemini => GEMINI_CHAT_PATH,
    }
}

/// The address of the model list of `provider` at `base`. Meta and Anthropic take `limit`; Gemini's documentation lists no query, so
/// none is sent to it.
fn models_url(provider: ModelProvider, base: &str) -> Option<Url> {
    let path = models_path(provider);
    let raw = match provider {
        ModelProvider::Meta | ModelProvider::Anthropic => {
            format!("{base}{path}?limit={LIST_LIMIT}")
        }
        ModelProvider::Gemini => format!("{base}{path}"),
    };
    Url::parse(&raw).ok()
}

/// What a provider's model list said. The domain turns it into the result the administrator sees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelList {
    /// The IDs of the first page of models, in the provider's order.
    Models(Vec<String>),
    /// The provider refused the key (401 or 403).
    InvalidKey,
    /// The provider limits the requests (429).
    RateLimited,
    /// The provider did not answer in time, or could not be reached.
    Unreachable,
    /// Any other answer: a server error, an unexpected status or an answer that is not a model list.
    Error,
}

/// Why a call of a profile did not give an answer. The messages name the kind of failure only: a provider's own text, a key and a
/// message body are never part of an error, a log line or an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ProviderError {
    /// The provider refused the key (401 or 403). Not retried.
    #[error("the provider refused the key")]
    KeyRejected,
    /// The provider does not know the model, or the key may not use it (404). Not retried.
    #[error("the provider does not know the model")]
    ModelNotFound,
    /// The provider refused the request with another 4xx status, which sending it again cannot cure. Not retried.
    #[error("the provider refused the request with status {status}")]
    Refused { status: u16 },
    /// The request names a setting that this provider does not take, so nothing was sent.
    #[error("the request names a setting that this provider does not take")]
    Unsupported,
    /// The provider limits the requests (429), also after the retries.
    #[error("the provider limits the requests")]
    RateLimited,
    /// The provider failed or is overloaded (any 5xx, 529 included), also after the retries.
    #[error("the provider failed or is overloaded")]
    Unavailable,
    /// The provider could not be reached, or did not answer in time, also after the retries.
    #[error("the provider could not be reached in time")]
    Unreachable,
    /// The answer stopped before its end: the connection closed or it stayed silent.
    #[error("the answer stopped before its end")]
    Interrupted,
    /// The stream sent an error event. `retryable` is true when the provider calls the condition temporary.
    #[error("the provider reported an error during the answer")]
    Stream { retryable: bool },
    /// The answer does not follow the format of the profile (Messages, or Chat Completions for Gemini).
    #[error("the answer does not follow the format of the profile")]
    Protocol,
}

/// The fixed hosts. Their names are resolved as they are: their addresses are public, and a network whose own DNS answers them
/// differently must not stop the provider.
const FIXED_HOSTS: [&str; 3] = [
    "api.meta.ai",
    "api.anthropic.com",
    "generativelanguage.googleapis.com",
];

/// Resolves the names of the calls, and refuses a name that points inside this machine or its private networks (milestone M6,
/// security review): a name whose addresses are all loopback, private, shared, link-local, multicast or unspecified resolves to
/// nothing, so the call fails as unreachable. A literal address is not resolved at all, so an address the operator wrote into
/// `TASKEL_ASSISTANT_CUSTOM_ORIGINS` is used as written.
#[derive(Debug, Clone, Copy)]
pub struct PublicNames;

impl Resolve for PublicNames {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(public_addresses(name.as_str().to_owned()))
    }
}

/// The public addresses of `host`, or an error when it has none.
async fn public_addresses(host: String) -> Result<Addrs, Box<dyn std::error::Error + Send + Sync>> {
    let fixed = FIXED_HOSTS.contains(&host.as_str());
    let found: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0))
        .await?
        .filter(|addr| fixed || is_public(addr.ip()))
        .collect();
    if found.is_empty() {
        return Err(format!("{host} resolves to no public address").into());
    }
    let addrs: Addrs = Box::new(found.into_iter());
    Ok(addrs)
}

/// The HTTP client of the provider calls: one client, with TLS through rustls, no redirects followed and no proxy taken from the
/// environment. Connecting is limited by [`CONNECT_TIMEOUT`]; each call of the connection test by [`TEST_TIMEOUT`]; a Messages
/// request by [`ANSWER_TIMEOUT`] and [`STREAM_IDLE_TIMEOUT`].
#[derive(Debug, Clone)]
pub struct ProviderClient {
    pub(crate) http: Client,
    /// The pauses before the first and the second retry of a Messages request (see [`RETRY_PAUSES`]).
    pub(crate) pauses: [Duration; 2],
}

impl Default for ProviderClient {
    fn default() -> Self {
        Self::new()
    }
}

impl ProviderClient {
    /// The client of the server, with [`RETRY_PAUSES`]. Building it fails only when the TLS backend cannot start, which the server
    /// cannot recover from.
    pub fn new() -> Self {
        Self::with_pauses(RETRY_PAUSES)
    }

    /// The client with other pauses between the retries of a Messages request. Tests use short ones.
    pub fn with_pauses(pauses: [Duration; 2]) -> Self {
        let http = Client::builder()
            .redirect(Policy::none())
            .dns_resolver(PublicNames)
            .no_proxy()
            .connect_timeout(CONNECT_TIMEOUT)
            .user_agent(concat!("taskel-server/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("the HTTP client of the model providers can be built");
        Self { http, pauses }
    }

    /// The first page of the model list of `provider`, read at `base` (the origin of the connection: its custom address when the
    /// server allows one, or the provider's fixed address) with `key`.
    pub async fn list_models(
        &self,
        provider: ModelProvider,
        base: &str,
        key: &ApiKey,
    ) -> ModelList {
        let Some(url) = models_url(provider, base) else {
            return ModelList::Error;
        };
        let Ok(headers) = list_headers(provider, key) else {
            return ModelList::Error;
        };
        let mut answer = match self
            .http
            .get(url)
            .headers(headers)
            .timeout(TEST_TIMEOUT)
            .send()
            .await
        {
            Ok(answer) => answer,
            Err(err) if err.is_timeout() || err.is_connect() => return ModelList::Unreachable,
            Err(_) => return ModelList::Error,
        };
        match answer.status().as_u16() {
            401 | 403 => return ModelList::InvalidKey,
            // Gemini may refuse a key with 400 and a reason that names the key (`is_key_error`).
            400 if provider == ModelProvider::Gemini => {
                let refused_key = read_capped(&mut answer)
                    .await
                    .ok()
                    .and_then(|body| serde_json::from_slice::<serde_json::Value>(&body).ok())
                    .is_some_and(|body| is_key_error(&body));
                return if refused_key {
                    ModelList::InvalidKey
                } else {
                    ModelList::Error
                };
            }
            429 => return ModelList::RateLimited,
            200..=299 => {}
            _ => return ModelList::Error,
        }
        let body = match read_capped(&mut answer).await {
            Ok(body) => body,
            Err(ReadError::Unreachable) => return ModelList::Unreachable,
            Err(ReadError::Failed) => return ModelList::Error,
        };
        match model_ids(&body) {
            Some(ids) if provider == ModelProvider::Gemini => {
                ModelList::Models(ids.into_iter().map(bare_model_id).collect())
            }
            Some(ids) => ModelList::Models(ids),
            None => ModelList::Error,
        }
    }
}

/// The headers of a model list request: the key in the form the provider reads it, and JSON.
fn list_headers(provider: ModelProvider, key: &ApiKey) -> Result<HeaderMap, ()> {
    let mut headers = HeaderMap::new();
    headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
    match provider {
        ModelProvider::Meta | ModelProvider::Gemini => {
            let mut value =
                HeaderValue::from_str(&format!("Bearer {}", key.as_str())).map_err(|_| ())?;
            // A header that carries the key is sensitive: HTTP stacks and logs keep it out of their output (M5-0S, item 5).
            value.set_sensitive(true);
            headers.insert(AUTHORIZATION, value);
        }
        ModelProvider::Anthropic => {
            let mut value = HeaderValue::from_str(key.as_str()).map_err(|_| ())?;
            value.set_sensitive(true);
            headers.insert(HeaderName::from_static("x-api-key"), value);
            headers.insert(
                HeaderName::from_static("anthropic-version"),
                HeaderValue::from_static(ANTHROPIC_VERSION),
            );
        }
    }
    Ok(headers)
}

/// Why a body could not be read in full.
enum ReadError {
    /// The provider stopped answering in time.
    Unreachable,
    /// The body is longer than [`MAX_LIST_BYTES`], or the connection failed.
    Failed,
}

/// Reads the body in pieces, and refuses one longer than [`MAX_LIST_BYTES`].
async fn read_capped(answer: &mut reqwest::Response) -> Result<Vec<u8>, ReadError> {
    let mut body = Vec::new();
    loop {
        match answer.chunk().await {
            Ok(Some(chunk)) => {
                if body.len() + chunk.len() > MAX_LIST_BYTES {
                    return Err(ReadError::Failed);
                }
                body.extend_from_slice(&chunk);
            }
            Ok(None) => return Ok(body),
            Err(err) if err.is_timeout() => return Err(ReadError::Unreachable),
            Err(_) => return Err(ReadError::Failed),
        }
    }
}

/// A Gemini model ID without the `models/` prefix that Google's own API puts before it, so the ID is the one a Chat Completions
/// request names (and one that `validation::model_id` accepts). An ID without the prefix stays as it is.
pub fn bare_model_id(id: String) -> String {
    id.strip_prefix("models/").map(str::to_owned).unwrap_or(id)
}

/// Whether an error body of Gemini says that the key is refused. Google's API answers a key it does not accept with `400` and the
/// reason `API_KEY_INVALID` ("API key not valid"), not with `401`, so the client reads the reason. The body can be one error object or
/// a list of them; only these words are looked for, and the text is never returned or logged.
pub fn is_key_error(body: &serde_json::Value) -> bool {
    let text = body.to_string();
    text.contains("API_KEY_INVALID") || text.to_ascii_lowercase().contains("api key not valid")
}

/// The IDs in the `data` array of a model list, which every provider uses. `None` when the answer has no such array or an item
/// without an `id`. The rest of the answer is never read: its text is not shown to anyone.
pub fn model_ids(body: &[u8]) -> Option<Vec<String>> {
    let value: serde_json::Value = serde_json::from_slice(body).ok()?;
    value
        .get("data")?
        .as_array()?
        .iter()
        .map(|item| {
            item.get("id")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_reaches_only_the_addresses_the_shared_filter_calls_public() {
        // The range list is tested in `public_address`. Here: the filter is the one a call uses, and a fixed host is not refused
        // by it, because its address is public (its own name is resolved as it is).
        assert!(is_public("93.184.216.34".parse().expect("an address")));
        assert!(!is_public("10.0.0.5".parse().expect("an address")));
        assert!(FIXED_HOSTS.contains(&"api.meta.ai"));
    }

    #[tokio::test]
    async fn a_name_that_resolves_only_inside_this_machine_resolves_to_nothing() {
        let name: Name = "localhost".parse().expect("a name");
        assert!(
            PublicNames.resolve(name).await.is_err(),
            "localhost is this machine, so a call to it is unreachable"
        );
    }

    #[test]
    fn each_provider_has_its_own_paths() {
        assert_eq!(models_path(ModelProvider::Meta), "/v1/models");
        assert_eq!(models_path(ModelProvider::Anthropic), "/v1/models");
        assert_eq!(messages_path(ModelProvider::Meta), "/v1/messages");
        assert_eq!(messages_path(ModelProvider::Anthropic), "/v1/messages");
        assert_eq!(META_BASE, "https://api.meta.ai");
        assert_eq!(ANTHROPIC_BASE, "https://api.anthropic.com");
        assert_eq!(models_path(ModelProvider::Gemini), "/v1beta/openai/models");
        assert_eq!(
            messages_path(ModelProvider::Gemini),
            "/v1beta/openai/chat/completions"
        );
        assert_eq!(GEMINI_BASE, "https://generativelanguage.googleapis.com");
        assert!(FIXED_HOSTS.contains(&"generativelanguage.googleapis.com"));
    }

    #[test]
    fn the_list_takes_a_limit_on_meta_and_anthropic_and_no_query_on_gemini() {
        assert_eq!(
            models_url(ModelProvider::Meta, META_BASE)
                .expect("a URL")
                .as_str(),
            "https://api.meta.ai/v1/models?limit=100"
        );
        assert_eq!(
            models_url(ModelProvider::Gemini, GEMINI_BASE)
                .expect("a URL")
                .as_str(),
            "https://generativelanguage.googleapis.com/v1beta/openai/models"
        );
    }

    #[test]
    fn gemini_reads_the_key_as_a_bearer_and_its_ids_lose_the_models_prefix() {
        let key = ApiKey::new("sk-test-key-1234".to_owned());
        let gemini = list_headers(ModelProvider::Gemini, &key).expect("headers");
        assert_eq!(
            gemini.get(AUTHORIZATION).expect("bearer"),
            "Bearer sk-test-key-1234"
        );
        assert!(gemini.get(AUTHORIZATION).expect("bearer").is_sensitive());
        assert!(gemini.get("x-api-key").is_none());

        assert_eq!(
            bare_model_id("models/gemini-3.8-flash".to_owned()),
            "gemini-3.8-flash"
        );
        assert_eq!(
            bare_model_id("gemini-3.5-flash-lite".to_owned()),
            "gemini-3.5-flash-lite"
        );
    }

    #[test]
    fn a_400_that_names_the_key_is_a_refused_key() {
        let invalid = serde_json::json!([{ "error": { "code": 400, "message": "API key not valid. Please pass a valid API key.", "status": "INVALID_ARGUMENT", "details": [{ "reason": "API_KEY_INVALID" }] } }]);
        assert!(is_key_error(&invalid));
        let other = serde_json::json!({ "error": { "code": 400, "message": "Invalid value at 'messages'", "status": "INVALID_ARGUMENT" } });
        assert!(!is_key_error(&other));
    }

    #[test]
    fn meta_reads_the_key_as_a_bearer_and_anthropic_as_x_api_key() {
        let key = ApiKey::new("sk-test-key-1234".to_owned());

        let meta = list_headers(ModelProvider::Meta, &key).expect("headers");
        assert_eq!(
            meta.get(AUTHORIZATION).expect("bearer"),
            "Bearer sk-test-key-1234"
        );
        assert!(meta.get("x-api-key").is_none());
        assert!(meta.get("anthropic-version").is_none());

        let anthropic = list_headers(ModelProvider::Anthropic, &key).expect("headers");
        assert_eq!(anthropic.get("x-api-key").expect("key"), "sk-test-key-1234");
        assert_eq!(
            anthropic.get("anthropic-version").expect("version"),
            ANTHROPIC_VERSION
        );
        assert!(anthropic.get(AUTHORIZATION).is_none());
    }

    #[test]
    fn the_ids_of_a_list_are_read_and_anything_else_is_refused() {
        let meta = br#"{"object":"list","data":[{"id":"muse-spark-1.3","object":"model","created":1,"owned_by":"meta"}]}"#;
        assert_eq!(model_ids(meta), Some(vec!["muse-spark-1.3".to_owned()]));

        let anthropic = br#"{"data":[{"type":"model","id":"claude-opus-5-5"}],"has_more":false}"#;
        assert_eq!(
            model_ids(anthropic),
            Some(vec!["claude-opus-5-5".to_owned()])
        );

        assert_eq!(
            model_ids(br#"{"data":[{"name":"x"}]}"#),
            None,
            "an item without an id"
        );
        assert_eq!(model_ids(br#"{"error":"nope"}"#), None, "no data array");
        assert_eq!(model_ids(b"<html>"), None, "not JSON");
    }

    #[test]
    fn the_headers_that_carry_a_key_are_marked_sensitive() {
        let key = ApiKey::new("sk-test-key-1234".to_owned());
        let meta = list_headers(ModelProvider::Meta, &key).expect("headers");
        assert!(meta.get(AUTHORIZATION).expect("bearer").is_sensitive());
        let anthropic = list_headers(ModelProvider::Anthropic, &key).expect("headers");
        assert!(anthropic.get("x-api-key").expect("key").is_sensitive());
        assert!(
            !anthropic
                .get("anthropic-version")
                .expect("version")
                .is_sensitive(),
            "only the key is sensitive"
        );
    }

    #[test]
    fn the_retry_pauses_are_the_two_the_milestone_names() {
        assert_eq!(RETRY_PAUSES.len(), 2, "retry twice");
        assert_eq!(ProviderClient::new().pauses, RETRY_PAUSES);
    }
}
