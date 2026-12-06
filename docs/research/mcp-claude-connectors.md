# MCP server and Claude connectors — facts checked on 2026-11-13

Sources: crates.io and the `modelcontextprotocol/rust-sdk` repository (main branch; re-check against the pinned
tag), modelcontextprotocol.io, and claude.com/docs/connectors (`building/authentication`,
`building/lazy-authentication`, `building/testing`, `custom/add-unlisted`).

## rmcp (official Rust SDK)

- `rmcp` 3.10.0 and `rmcp-macros` 3.10.0 (2026-11-12). It releases every few weeks: pin the minor version.
- Features used by the official server examples: `server`, `macros`, `transport-streamable-http-server`, `auth`,
  `schemars`; with `axum` 0.8.
- Mount: `StreamableHttpService::new(factory, session_manager.into(), StreamableHttpServerConfig)` is a tower
  service; `Router::nest_service("/mcp", service)`. Types live in `rmcp::transport::streamable_http_server`
  (`session::local::LocalSessionManager`, `session::never::NeverSessionManager`).
- Stateless mode: `StreamableHttpServerConfig::default().with_legacy_session_mode(false)`, optionally
  `.with_json_response(true)`. Requests that negotiate protocol 2026-07-28 are always stateless.
- **Allowed hosts** default to `localhost`, `127.0.0.1`, `::1`. A public hostname needs `with_allowed_hosts([...])`.
- Tools: `#[tool_router]` on the impl, `#[tool(description = "…")]` on methods, `#[tool_handler]` on the
  `ServerHandler` impl. Parameters: `Parameters(T): Parameters<T>` with `T: schemars::JsonSchema + Deserialize`.
  Structured output: return `Result<Json<T>, _>`; the output schema comes from `T`. Annotations:
  `#[tool(annotations(title = "…", read_only_hint = true, destructive_hint = false))]`.
- Prompts: `#[prompt_router]`, `#[prompt]`, `#[prompt_handler]`. Resources have no macro.
- **Caller identity**: the service puts `http::request::Parts` into the MCP request extensions. A tool reads it
  through `RequestContext<RoleServer>` (`ctx.extensions.get::<Parts>()`) or an `Extension<Parts>` argument; values
  inserted by an axum middleware are in `parts.extensions`. So: a middleware validates the bearer token, inserts the
  `Actor`, and tools read it from there. No official example shows this end to end.
- Examples to copy from (`examples/servers/src/`): `counter_streamhttp.rs` and `common/counter.rs` (tools, prompts,
  reading `Parts`), `structured_output.rs`, `complex_auth_streamhttp.rs` (in-process OAuth server: authorize,
  approve, token, register, metadata, bearer middleware), `cimd_auth_streamhttp.rs` (client metadata documents).

## MCP specification

- Current revision **2026-07-28**: no sessions and no `Mcp-Session-Id`, no initialize handshake (version and
  capabilities travel in each request's `_meta`), Origin validation is a MUST, DCR and HTTP+SSE are deprecated.
  rmcp 3.10 serves both 2026-07-28 and 2025-11-25.
- Authorization is optional for HTTP servers; when used, the server is an OAuth 2.1 resource server with RFC 9728
  protected-resource metadata; authorization servers SHOULD support Client ID Metadata Documents (CIMD) and MAY
  support DCR; tokens are bound to the resource (RFC 8707) and never travel in the query string.

## How Claude connects

- **Claude Code** connects from the user's machine: `claude mcp add --transport http <name> <url>` with
  `--header "Authorization: Bearer …"` for a static token, or without a header for OAuth (`claude mcp login <name>`
  or `/mcp`; options `--callback-port`, `--client-id`). `.mcp.json`: `{"type":"http","url":"…","headers":{…}}` with
  `${VAR}` expansion. For a throwaway check: `claude -p --mcp-config <file> --strict-mcp-config …`.
- **claude.ai, Claude Desktop, mobile, Cowork** connect from Anthropic's cloud (egress `160.79.104.0/21`): the
  server needs a public HTTPS URL. Added under Customize > Connectors; on Team and Enterprise an Owner adds it and
  each member signs in. Per-user static tokens do not exist there (only an organisation-wide header, in beta).
- Limits: tool results about 150,000 characters; 240 s per tool call.

## OAuth requirements of Claude's client (checklist for M5)

1. An unauthenticated or invalid request gets **HTTP 401** (never a 200 tool error) with
   `WWW-Authenticate: Bearer resource_metadata="<base>/.well-known/oauth-protected-resource/mcp", scope="mcp"` when no token was
   sent: RFC 6750, section 3.1, names no error code for a request without authentication information. A token that was sent and
   is not valid also gets `error="invalid_token", error_description="…"`, before the same parameters. The check runs in the HTTP
   layer before the MCP SDK. This is the wording of the server and of SPEC section 3 (M7-0S, item 6); the earlier text asked for
   `error` on every 401, and Claude Code's discovery worked with the RFC 6750 form in the M5 verification.
2. Protected-resource metadata at `/.well-known/oauth-protected-resource/mcp` and `/.well-known/oauth-protected-resource`:
   `resource` equals the MCP URL exactly as the user enters it; `authorization_servers` lists the issuer first
   (only the first entry is used); `bearer_methods_supported: ["header"]`.
3. Authorization-server metadata at `/.well-known/oauth-authorization-server`: `issuer`, `authorization_endpoint`,
   `token_endpoint`, `response_types_supported: ["code"]`,
   `grant_types_supported: ["authorization_code","refresh_token"]`, `code_challenge_methods_supported: ["S256"]`,
   `token_endpoint_auth_methods_supported: ["none"]`, `client_id_metadata_document_supported: true`,
   `scopes_supported` (include `offline_access` to hand out refresh tokens). There is no `registration_endpoint`: the server
   registers no client dynamically, and a client is known by its metadata document alone (CIMD, the M5 decisions; M7-0S, item 6).
4. Claude uses CIMD only when the metadata has both `client_id_metadata_document_supported: true` and `"none"` in
   `token_endpoint_auth_methods_supported`; otherwise it falls back to DCR at `registration_endpoint`.
5. CIMD: `client_id` is an HTTPS URL; fetch it at `/authorize`, require the document's `client_id` to equal the URL,
   match `redirect_uri` exactly against its `redirect_uris`, show the **host of the client_id URL** on the consent
   screen (the document's `client_name` is self-asserted). Claude Code's document:
   `https://claude.ai/oauth/claude-code-client-metadata`. claude.ai's document, seen live on 2026-11-16 (Live check below):
   `https://claude.ai/oauth/mcp-oauth-client-metadata`, `client_name` `Claude`.
6. Redirects: hosted apps use exactly `https://claude.ai/api/mcp/auth_callback`; Claude Code uses a loopback
   redirect on a random port (`http://localhost:<port>/callback`, also `127.0.0.1` and `[::1]`): compare loopback
   redirects with the port ignored.
7. PKCE S256 on every authorization request. Token endpoint takes `application/x-www-form-urlencoded`; the
   registration endpoint takes JSON. Errors use RFC 6749 codes (`invalid_grant` for a dead refresh token).
8. Refresh tokens rotate for public clients, the new one returned in the same response.
9. Discovery, registration and token endpoints answer within 10 s (30 s for refresh). Claude caches discovery
   metadata for about five minutes.
10. A 403 with `WWW-Authenticate: Bearer error="insufficient_scope", scope="…"` triggers re-authorization; any other
    403 is a terminal error.

## Testing

- MCP Inspector CLI: `npx @modelcontextprotocol/inspector --cli <url> --transport http --method tools/list`
  (`--header` for the token; `tools/call` with `--tool-name` and `--tool-arg`).
- Claude Code reaches `localhost` directly, so both the token and the OAuth path can be tested locally. Hosted apps
  need a public URL; nothing is published or tunnelled without the owner's explicit request.

## Live check, 2026-11-16

The installation at `https://desk.example.com` (a Coolify service behind a Cloudflare Tunnel, `docs/deploy.md`; renamed to
`desk-test.example.com` later that day) was
connected by its owner, and the server's log and `oauth_grants` table show both flows:

- **Claude Code** (`claude mcp add --transport http -s user taskel https://desk.example.com/mcp`, then
  `claude mcp login taskel`): client `https://claude.ai/oauth/claude-code-client-metadata`, a loopback redirect, the
  consent page, `POST /oauth/token` 200, and `claude mcp list` reports the server as connected.
- **claude.ai** (Settings, Connectors, a custom connector with the URL `https://desk.example.com/mcp`): `POST /mcp` 401,
  both metadata documents, `GET /oauth/authorize` with the client `https://claude.ai/oauth/mcp-oauth-client-metadata`
  (`client_name` `Claude`), the consent page, `POST /oauth/token` 200, then five `POST /mcp` 200 within three seconds, the
  session start and the listings. No dynamic registration was attempted, and Cloudflare let the requests from Anthropic's
  cloud through. Claude Desktop uses the connectors of the claude.ai account.
