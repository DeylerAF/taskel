//! The MCP endpoint of milestone M2 (`/mcp`, `docs/milestones/M2-work-and-mcp.md`, section MCP server). Clients speak
//! JSON-RPC over Streamable HTTP in stateless mode. The bearer check runs before the SDK sees a request, so a request
//! without a valid personal token never reaches a tool. The tools are thin adapters over the domain services, which decide
//! what the caller may do; this module holds no SQL and no permission rule.

mod auth;
mod input;
mod prompts;
mod reply;
mod server;
mod tools;

use std::sync::Arc;

use axum::{Router, middleware};
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::never::NeverSessionManager,
};
use url::Url;

use crate::AppState;

/// The route of the endpoint.
pub const PATH: &str = "/mcp";

/// The router of the endpoint: the bearer check (a personal token or an OAuth access token) in front of the MCP service. Origins are
/// checked against the configured CORS origins; a client that sends no `Origin` header, such as the Claude Code CLI, passes.
pub fn router(state: &AppState) -> Router<AppState> {
    let origins: Vec<String> = state
        .config
        .cors_origins
        .iter()
        .filter_map(|value| value.to_str().ok().map(allowed_origin))
        .collect();
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_allowed_hosts(allowed_hosts(&state.config.public_url))
        .with_allowed_origins(origins)
        .enforce_origin_validation();
    let handler = server::TaskelMcp::new(state.clone());
    let service = StreamableHttpService::new(
        move || Ok(handler.clone()),
        Arc::new(NeverSessionManager::default()),
        config,
    );
    Router::new()
        .nest_service(PATH, service)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_mcp_token,
        ))
}

/// The Host names the endpoint answers to (milestone M5-B). The loopback names stay, for local clients, and the host of
/// `TASKEL_PUBLIC_URL` is added, because the connectors reach the endpoint at that address. The SDK refuses any other Host header.
fn allowed_hosts(public_url: &str) -> Vec<String> {
    let mut hosts = vec![
        "localhost".to_owned(),
        "127.0.0.1".to_owned(),
        "::1".to_owned(),
    ];
    if let Ok(url) = Url::parse(public_url)
        && url.host_str().is_some()
    {
        hosts.push(url.authority().to_owned());
    }
    hosts
}

/// An allowed origin in the form the SDK reads. An origin without a port (`tauri://localhost`) gets `:*`: the SDK reads a
/// port-less entry as "any port" and logs a warning about it on every start, and `:*` allows the same origins without the
/// warning.
fn allowed_origin(origin: &str) -> String {
    let authority = origin.split_once("://").map_or(origin, |(_, rest)| rest);
    let has_port = authority.rsplit_once(':').is_some_and(|(_, port)| {
        !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit())
    });
    if has_port {
        origin.to_owned()
    } else {
        format!("{origin}:*")
    }
}
