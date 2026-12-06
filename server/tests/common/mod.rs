//! Helpers shared by the integration tests: configuration, the application, one-shot requests and fixtures. Fixtures go
//! through the domain services (see `seed`), so the tests run the same code paths as the API.

pub mod files;
pub mod mcp;
pub mod oauth;
pub mod reports;
pub mod seed;
pub mod tickets;
pub mod work;

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Request, StatusCode, header},
};
use serde_json::Value;
use sqlx::PgPool;
use taskel_server::{AppState, Config, build_app};
use tower::ServiceExt;

/// Largest response body the tests read.
const READ_LIMIT: usize = 1024 * 1024;

/// A response with its body read into memory.
pub struct Reply {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl Reply {
    /// The body parsed as JSON.
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).expect("the body is JSON")
    }

    /// The body as text.
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    /// The value of a response header as text, or `None` when it is missing.
    pub fn header(&self, name: header::HeaderName) -> Option<String> {
        self.headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    }
}

/// The master key of the test servers: a test value of 32 bytes in base64, not a secret. Every test server has one, so the
/// connection endpoints never write a key file into the working directory.
pub const TEST_SECRET_KEY: &str = "QkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkI=";

/// Builds the configuration from the defaults, overridden by `vars`. The master key of the tests is the default of `TASKEL_SECRET_KEY`.
pub fn config_with(vars: &[(&str, &str)]) -> Config {
    let vars: Vec<(String, String)> = vars
        .iter()
        .copied()
        .chain([("TASKEL_SECRET_KEY", TEST_SECRET_KEY)])
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect();
    Config::from_lookup(move |name| {
        vars.iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
    })
    .expect("the test configuration is valid")
}

/// The application over `pool`, configured with `vars` on top of the defaults. Every call has its own login limiter.
pub fn app_with(pool: PgPool, vars: &[(&str, &str)]) -> Router {
    build_app(AppState::new(pool, config_with(vars)))
}

/// The application over `pool` with the default configuration.
pub fn app(pool: PgPool) -> Router {
    app_with(pool, &[])
}

/// A `GET` request without a body.
/// Asserts the security headers of milestone M1 on `reply`: `Referrer-Policy: no-referrer`, `X-Content-Type-Options:
/// nosniff` and `X-Frame-Options: DENY`. `what` names the answer in a failure.
pub fn assert_security_headers(reply: &Reply, what: &str) {
    assert_eq!(
        reply.header(header::REFERRER_POLICY).as_deref(),
        Some("no-referrer"),
        "{what}"
    );
    assert_eq!(
        reply.header(header::X_CONTENT_TYPE_OPTIONS).as_deref(),
        Some("nosniff"),
        "{what}"
    );
    assert_eq!(
        reply.header(header::X_FRAME_OPTIONS).as_deref(),
        Some("DENY"),
        "{what}"
    );
}

pub fn get(uri: &str) -> Request<Body> {
    bare("GET", uri, None)
}

/// A request without a body, with an optional bearer token.
pub fn bare(method: &str, uri: &str, token: Option<&str>) -> Request<Body> {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    builder.body(Body::empty()).expect("the request is valid")
}

/// A request with a JSON body and an optional bearer token.
pub fn json(method: &str, uri: &str, token: Option<&str>, body: &Value) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    builder
        .body(Body::from(body.to_string()))
        .expect("the request is valid")
}

/// A CORS preflight request from `origin` for `method`.
pub fn preflight(uri: &str, origin: &str, method: &str) -> Request<Body> {
    Request::builder()
        .method("OPTIONS")
        .uri(uri)
        .header(header::ORIGIN, origin)
        .header(header::ACCESS_CONTROL_REQUEST_METHOD, method)
        .body(Body::empty())
        .expect("the request is valid")
}

/// Waits until a statement of this database waits for a lock. That is how a test sees that a request is blocked, not finished.
/// It gives up after sixty seconds, which fails the test. A request that never waits still fails here.
///
/// The budget is a bound, not the cause of anything. In a run of the whole API suite a request can take many seconds to reach its
/// locking statement, because every `#[sqlx::test]` pool of the process draws its connections from one master pool of 20 connections
/// (sqlx-postgres 0.9, `testing`): a request that needs a connection waits its turn behind the other tests. The suite therefore runs
/// at most four database tests at a time (`scripts/gate.sh`, `--test-threads=4`; four pools of five connections fit the 20), so no
/// test waits for a connection. Milestone M5-0S, item 10, records the cause.
pub async fn wait_for_a_waiting_statement(pool: &PgPool) {
    let started = std::time::Instant::now();
    loop {
        let waiting: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM pg_stat_activity \
             WHERE datname = current_database() AND wait_event_type = 'Lock'",
        )
        .fetch_one(pool)
        .await
        .expect("the activity view");
        if waiting > 0 {
            return;
        }
        assert!(
            started.elapsed() < std::time::Duration::from_secs(60),
            "no statement of the test waited for a lock"
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

/// Sends one request through the router and reads the whole response.
pub async fn send(app: Router, request: Request<Body>) -> Reply {
    let response = app
        .oneshot(request)
        .await
        .expect("the router does not fail");
    let (parts, body) = response.into_parts();
    let body = to_bytes(body, READ_LIMIT)
        .await
        .expect("the body fits the test limit")
        .to_vec();
    Reply {
        status: parts.status,
        headers: parts.headers,
        body,
    }
}
