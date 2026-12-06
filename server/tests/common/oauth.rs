//! Fixtures of the OAuth tests (milestone M5-A): a metadata fetcher that answers from a table and records what it was asked, the
//! application built with it, the query of an authorization request, and the reading of the redirect that comes back.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use std::net::{IpAddr, SocketAddr};

use axum::{
    Router,
    body::Body,
    extract::connect_info::ConnectInfo,
    http::{HeaderValue, Request, header},
};
use futures_util::future::BoxFuture;
use serde_json::Value;
use sqlx::PgPool;
use taskel_server::{
    AppState, build_app,
    oauth::{
        clients::{ClientRegistry, parse_known},
        fetch::{FetchError, MetadataFetcher},
    },
};
use url::{Url, form_urlencoded};

use super::{Reply, config_with};

/// The client of the fixtures: an https client_id with a path, which its own metadata document names.
pub const CLIENT: &str = "https://claude.example/oauth/metadata";

/// The callback that the fixture client registers.
pub const CALLBACK: &str = "https://claude.example/api/mcp/auth_callback";

/// A PKCE S256 challenge: 43 base64url characters. The verifier is needed only by the token exchange (milestone M5-B).
pub const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";

/// The configured origin of the fixture server (`TASKEL_PUBLIC_URL`): the issuer, and the MCP resource is this plus `/mcp`.
pub const PUBLIC: &str = "https://desk.example";

/// The address of the web app of the fixtures (`TASKEL_WEB_URL`), which the consent page is on.
pub const WEB: &str = "http://localhost:3000";

/// The documents the fetcher answers with, by client_id, and the client_ids it was asked for, in order.
#[derive(Default)]
pub struct Documents {
    answers: Mutex<HashMap<String, Result<Vec<u8>, FetchError>>>,
    asked: Mutex<Vec<String>>,
}

impl Documents {
    /// An empty table. A client that is not in it cannot be fetched.
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Answers the fetch of `client_id` with `document`, serialised as JSON.
    pub fn serve(&self, client_id: &str, document: &Value) {
        let body = serde_json::to_vec(document).expect("the document is JSON");
        self.answers
            .lock()
            .expect("the table is not poisoned")
            .insert(client_id.to_owned(), Ok(body));
    }

    /// The client_ids that were fetched, in order.
    pub fn asked(&self) -> Vec<String> {
        self.asked.lock().expect("the list is not poisoned").clone()
    }
}

impl MetadataFetcher for Documents {
    fn fetch<'a>(&'a self, url: &'a Url) -> BoxFuture<'a, Result<Vec<u8>, FetchError>> {
        Box::pin(async move {
            self.asked
                .lock()
                .expect("the list is not poisoned")
                .push(url.as_str().to_owned());
            self.answers
                .lock()
                .expect("the table is not poisoned")
                .get(url.as_str())
                .cloned()
                .unwrap_or(Err(FetchError::Unreachable))
        })
    }
}

/// The metadata document of a client that registers `redirect_uris`, as a client sends it.
pub fn document(client_id: &str, redirect_uris: &[&str]) -> Value {
    serde_json::json!({
        "client_id": client_id,
        "client_name": "Claude Code",
        "redirect_uris": redirect_uris,
        "token_endpoint_auth_method": "none",
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
    })
}

/// The fixture client's document, which registers its callback only.
pub fn fixture_document() -> Value {
    document(CLIENT, &[CALLBACK])
}

/// The application over `pool`, with `documents` as its metadata fetcher and the OAuth origins of the fixtures.
pub fn app_with_documents(pool: PgPool, documents: &Arc<Documents>) -> Router {
    let mut state = AppState::new(pool, config_with(&OAUTH_VARS));
    state.client_metadata = Arc::new(ClientRegistry::new(documents.clone()));
    build_app(state)
}

/// Like [`app_with_documents`], with the clients of `known` (the text of a clients file) pinned.
pub fn app_with_pinned(pool: PgPool, documents: &Arc<Documents>, known: &str) -> Router {
    let mut state = AppState::new(pool, config_with(&OAUTH_VARS));
    let pinned = parse_known(known).expect("the pinned clients are valid");
    state.client_metadata = Arc::new(ClientRegistry::new(documents.clone()).with_known(pinned));
    build_app(state)
}

/// The configuration of the OAuth fixtures: the origin of the server and the address of the web app.
const OAUTH_VARS: [(&str, &str); 2] = [("TASKEL_PUBLIC_URL", PUBLIC), ("TASKEL_WEB_URL", WEB)];

/// The path and query of an authorization request. The defaults are a valid request of [`CLIENT`]; `overrides` replace them, `omit`
/// leaves parameters out, and anything else is added as given.
pub fn authorize_path(overrides: &[(&str, &str)], omit: &[&str]) -> String {
    let defaults = [
        ("response_type", "code"),
        ("client_id", CLIENT),
        ("redirect_uri", CALLBACK),
        ("code_challenge", CHALLENGE),
        ("code_challenge_method", "S256"),
        ("state", "state-abc"),
    ];
    let mut query = form_urlencoded::Serializer::new(String::new());
    for (name, value) in defaults {
        let replaced = overrides.iter().any(|(key, _)| *key == name);
        if !replaced && !omit.contains(&name) {
            query.append_pair(name, value);
        }
    }
    for (name, value) in overrides {
        query.append_pair(name, value);
    }
    format!("/oauth/authorize?{}", query.finish())
}

/// The query of a redirect answer's address, decoded, in the order it was sent.
pub fn redirect_query(reply: &Reply) -> Vec<(String, String)> {
    let location = reply
        .header(header::LOCATION)
        .expect("the answer redirects");
    let url = Url::parse(&location).expect("the redirect is an absolute address");
    url.query_pairs()
        .map(|(name, value)| (name.into_owned(), value.into_owned()))
        .collect()
}

/// The value of the parameter `name` in `pairs`: the first one.
pub fn param<'a>(pairs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    pairs
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

/// The consent request id that a redirect to the consent page carries.
pub fn request_id(reply: &Reply) -> String {
    let pairs = redirect_query(reply);
    param(&pairs, "request")
        .expect("the browser goes to the consent page with a request id")
        .to_owned()
}

/// The binding cookie of the consent request that `reply` stored, as the browser that started it sends it back: `name=value`. The
/// fixtures run on https, so the name has the `__Host-` prefix; a plain-http server names it without the prefix.
pub fn binding(reply: &Reply) -> String {
    let set = reply
        .headers
        .get(header::SET_COOKIE)
        .expect("the request stored sets its binding cookie")
        .to_str()
        .expect("the cookie is text");
    assert!(
        set.starts_with("__Host-qd_oauth_request=") || set.starts_with("qd_oauth_request="),
        "{set}"
    );
    set.split(';')
        .next()
        .expect("the name and value")
        .to_owned()
}

/// `request` as sent from `ip`: the address the server records for a connection (`serve` sets it; the tests set it here). Without it a
/// request counts as the unknown source, which all such requests share.
pub fn from_source(mut request: Request<Body>, ip: &str) -> Request<Body> {
    let address: IpAddr = ip.parse().expect("an address");
    request
        .extensions_mut()
        .insert(ConnectInfo(SocketAddr::new(address, 50_000)));
    request
}

/// `request` with the binding cookie `cookie` (from [`binding`]), as the browser of the request sends it.
pub fn bound(mut request: Request<Body>, cookie: &str) -> Request<Body> {
    request.headers_mut().insert(
        header::COOKIE,
        HeaderValue::from_str(cookie).expect("a cookie is a header value"),
    );
    request
}
