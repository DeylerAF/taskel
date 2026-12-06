//! The fetch of a client metadata document (milestone M5-A). The fetcher is injected through `AppState::client_metadata`, so the
//! tests answer from a table. The production fetcher resolves a name only when every address it has is public, connects to the
//! address it checked (reqwest takes the addresses of its resolver; no second lookup happens), follows no redirect, and reads at
//! most [`MAX_DOCUMENT_BYTES`] of a 200 JSON answer within [`FETCH_TIMEOUT`].

use std::{net::SocketAddr, time::Duration};

use futures_util::future::BoxFuture;
use reqwest::{
    Client, Url,
    dns::{Addrs, Name, Resolve, Resolving},
    header::{ACCEPT, CONTENT_TYPE},
    redirect::Policy,
};

use crate::public_address::is_public;

/// The whole fetch of a document, from the name to the last byte of the body: five seconds (milestone M5, metadata fetch).
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(5);

/// The largest document the fetch reads, in bytes: 64 KiB (milestone M5, metadata fetch).
pub const MAX_DOCUMENT_BYTES: usize = 64 * 1024;

/// Why a document could not be fetched. The flow treats every one of them the same way: the client is not valid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FetchError {
    /// The name does not resolve to public addresses only, the server did not answer in time, or the connection failed.
    #[error("the document could not be fetched")]
    Unreachable,
    /// The answer is not a 200 response. A redirect is one of these too, because no redirect is followed.
    #[error("the answer is not a 200 response")]
    Status,
    /// The answer's Content-Type is not `application/json`.
    #[error("the answer is not JSON")]
    NotJson,
    /// The body is larger than [`MAX_DOCUMENT_BYTES`].
    #[error("the document is larger than its limit")]
    TooLarge,
}

/// Fetches the document at a client_id URL. The result is the body of a 200 JSON answer, read within its limits.
pub trait MetadataFetcher: Send + Sync {
    /// The body of the document at `url`, or the reason it could not be read.
    fn fetch<'a>(&'a self, url: &'a Url) -> BoxFuture<'a, Result<Vec<u8>, FetchError>>;
}

/// The production fetcher: an HTTP client whose resolver is [`PublicAddresses`], with no proxy and no redirect.
#[derive(Debug, Clone)]
pub struct PublicFetcher {
    http: Client,
}

impl Default for PublicFetcher {
    fn default() -> Self {
        Self::new()
    }
}

impl PublicFetcher {
    /// The fetcher of the server. Building its client fails only when the TLS backend cannot start, which the server cannot
    /// recover from.
    pub fn new() -> Self {
        let http = Client::builder()
            .redirect(Policy::none())
            .dns_resolver(PublicAddresses)
            .no_proxy()
            .timeout(FETCH_TIMEOUT)
            .user_agent(concat!("taskel-server/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("the HTTP client of the client metadata documents can be built");
        Self { http }
    }
}

impl MetadataFetcher for PublicFetcher {
    fn fetch<'a>(&'a self, url: &'a Url) -> BoxFuture<'a, Result<Vec<u8>, FetchError>> {
        Box::pin(async move {
            let mut answer = self
                .http
                .get(url.clone())
                .header(ACCEPT, "application/json")
                .send()
                .await
                .map_err(|_| FetchError::Unreachable)?;
            let content_type = answer
                .headers()
                .get(CONTENT_TYPE)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned);
            check_answer(answer.status().as_u16(), content_type.as_deref())?;
            let mut body = Vec::new();
            while let Some(chunk) = answer.chunk().await.map_err(|_| FetchError::Unreachable)? {
                append_capped(&mut body, &chunk)?;
            }
            Ok(body)
        })
    }
}

/// The resolver of the fetch: a name is resolved only when every address it has is public (milestone M5, metadata fetch). One
/// private address among public ones refuses the name, so the fetch cannot reach the private one. The provider calls keep the
/// public addresses of a name instead (`assistant::providers::PublicNames`); the policy stays with each caller, the filter is shared.
#[derive(Debug, Clone, Copy)]
struct PublicAddresses;

impl Resolve for PublicAddresses {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(public_addresses(name.as_str().to_owned()))
    }
}

async fn public_addresses(host: String) -> Result<Addrs, Box<dyn std::error::Error + Send + Sync>> {
    let found: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0)).await?.collect();
    if !all_public(&found) {
        return Err(format!("{host} does not resolve only to public addresses").into());
    }
    let addrs: Addrs = Box::new(found.into_iter());
    Ok(addrs)
}

/// Whether a resolved name may be used: there is at least one address, and every address is public.
pub fn all_public(addrs: &[SocketAddr]) -> bool {
    !addrs.is_empty() && addrs.iter().all(|addr| is_public(addr.ip()))
}

/// Whether an answer may be read as a document: status 200 and a JSON Content-Type (its parameters are ignored).
pub fn check_answer(status: u16, content_type: Option<&str>) -> Result<(), FetchError> {
    if status != 200 {
        return Err(FetchError::Status);
    }
    let media_type = content_type
        .and_then(|value| value.split(';').next())
        .map(|value| value.trim().to_ascii_lowercase());
    if media_type.as_deref() == Some("application/json") {
        Ok(())
    } else {
        Err(FetchError::NotJson)
    }
}

/// Appends one chunk of a body, and refuses the chunk that takes the body past [`MAX_DOCUMENT_BYTES`].
pub fn append_capped(body: &mut Vec<u8>, chunk: &[u8]) -> Result<(), FetchError> {
    if body.len().saturating_add(chunk.len()) > MAX_DOCUMENT_BYTES {
        return Err(FetchError::TooLarge);
    }
    body.extend_from_slice(chunk);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address(text: &str) -> SocketAddr {
        text.parse().expect("an address")
    }

    #[test]
    fn a_name_with_one_private_address_among_public_ones_is_refused() {
        assert!(all_public(&[
            address("93.184.216.34:443"),
            address("1.1.1.1:443")
        ]));
        assert!(
            !all_public(&[address("93.184.216.34:443"), address("10.0.0.5:443")]),
            "one private address refuses the name"
        );
        assert!(!all_public(&[address("127.0.0.1:443")]));
        assert!(!all_public(&[]), "a name with no address is refused");
    }

    #[tokio::test]
    async fn a_name_of_this_machine_is_not_resolved() {
        let name: Name = "localhost".parse().expect("a name");

        assert!(
            PublicAddresses.resolve(name).await.is_err(),
            "localhost is this machine"
        );
    }

    #[test]
    fn only_a_200_json_answer_is_read() {
        assert_eq!(check_answer(200, Some("application/json")), Ok(()));
        assert_eq!(
            check_answer(200, Some("Application/JSON; charset=utf-8")),
            Ok(())
        );
        assert_eq!(
            check_answer(302, Some("application/json")),
            Err(FetchError::Status),
            "a redirect is not followed"
        );
        assert_eq!(
            check_answer(404, Some("application/json")),
            Err(FetchError::Status)
        );
        assert_eq!(
            check_answer(200, Some("text/html")),
            Err(FetchError::NotJson)
        );
        assert_eq!(
            check_answer(200, Some("application/problem+json")),
            Err(FetchError::NotJson)
        );
        assert_eq!(check_answer(200, None), Err(FetchError::NotJson));
    }

    #[test]
    fn a_body_past_its_limit_is_refused_as_it_is_read() {
        let half = vec![0_u8; MAX_DOCUMENT_BYTES / 2];
        let mut body = Vec::new();
        append_capped(&mut body, &half).expect("half of the limit fits");
        append_capped(&mut body, &half).expect("exactly the limit fits");
        assert_eq!(body.len(), MAX_DOCUMENT_BYTES);

        assert_eq!(
            append_capped(&mut body, &[0]),
            Err(FetchError::TooLarge),
            "one byte more is refused"
        );
    }
}
