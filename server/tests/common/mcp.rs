//! Helpers of the MCP tests: JSON-RPC messages POSTed to `/mcp` through the router, and the parts of a tool answer that the
//! tests read. The endpoint answers with JSON (`json_response`), so every answer here is one JSON document.

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use serde_json::{Value, json};

use super::{Reply, send};

/// The protocol version the helpers name in `MCP-Protocol-Version`.
pub const PROTOCOL: &str = "2025-11-25";

/// The User-Agent of the helpers. The client label of a call is this, unless the request names its client in `_meta`.
pub const AGENT: &str = "taskel-test-agent/1.0";

/// One JSON-RPC message POSTed to `/mcp`, with `token` (none for an anonymous request) and extra headers. It carries the
/// User-Agent [`AGENT`].
pub async fn post_with(
    app: &Router,
    token: Option<&str>,
    message: &Value,
    headers: &[(&str, &str)],
) -> Reply {
    post_as(app, token, message, Some(AGENT), headers).await
}

/// Like [`post_with`], with the User-Agent `agent` (none sends no User-Agent header at all).
pub async fn post_as(
    app: &Router,
    token: Option<&str>,
    message: &Value,
    agent: Option<&str>,
    headers: &[(&str, &str)],
) -> Reply {
    // Every HTTP/1.1 client sends a Host header, and the endpoint checks it against its loopback hosts.
    let mut builder = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header(header::HOST, "127.0.0.1:8787")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCEPT, "application/json, text/event-stream")
        .header("mcp-protocol-version", PROTOCOL);
    if let Some(agent) = agent {
        builder = builder.header(header::USER_AGENT, agent);
    }
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let request = builder
        .body(Body::from(message.to_string()))
        .expect("the request is valid");
    send(app.clone(), request).await
}

/// A JSON-RPC request for `method` with `params`. The id is always 1: every request stands on its own.
pub fn request(method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })
}

/// `tools/call` of `name` with `arguments`, answered with the `result` object. A protocol error fails the test, because a
/// tool failure must come back as a tool error (`isError`).
pub async fn call(app: &Router, token: &str, name: &str, arguments: Value) -> Value {
    let message = request(
        "tools/call",
        json!({ "name": name, "arguments": arguments }),
    );
    let reply = post_with(app, Some(token), &message, &[]).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let body = reply.json();
    assert!(
        body.get("error").is_none(),
        "a tool call answers a result, not a protocol error: {body}"
    );
    body["result"].clone()
}

/// Whether a tool answer is a tool error.
pub fn failed(result: &Value) -> bool {
    result["isError"] == json!(true)
}

/// The structured content of a tool answer.
pub fn data(result: &Value) -> Value {
    result["structuredContent"].clone()
}

/// The machine code of a failed answer, such as `validation` or `conflict`.
pub fn error_code(result: &Value) -> String {
    result["structuredContent"]["error"]["code"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

/// The message of a failed answer.
pub fn error_message(result: &Value) -> String {
    result["structuredContent"]["error"]["message"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

/// The tools of the endpoint, as `tools/list` answers them.
pub async fn tools(app: &Router, token: &str) -> Vec<Value> {
    let reply = post_with(app, Some(token), &request("tools/list", json!({})), &[]).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    reply.json()["result"]["tools"]
        .as_array()
        .expect("a list of tools")
        .clone()
}
