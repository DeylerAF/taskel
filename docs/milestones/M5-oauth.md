# M5 — OAuth 2.1 for Claude connectors

A staff member connects Claude to Taskel by signing in, with no token to paste. The server becomes an OAuth 2.1
authorization server for its own MCP endpoint. Claude Code can do this against a local server; claude.ai, Claude
Desktop and mobile need the server on a public HTTPS address, which is the owner's step. Follows `docs/SPEC.md`,
`ROADMAP.md` (section M5) and the checklist in `docs/research/mcp-claude-connectors.md`, which is part of this
specification: every numbered item of that checklist gets a test.

Done means: `scripts/gate.sh all`, `e2e` and `mcp` are green, the `mcp` part proves the whole flow against a
running server, and personal tokens keep working exactly as before.

## Rules

- **Who**: staff only. A client user cannot approve a request, and no token is ever issued for one.
- **Issuer and resource**: the issuer is `TASKEL_PUBLIC_URL` (no path, no trailing slash) and the resource is
  `TASKEL_PUBLIC_URL` + `/mcp`. Both come from configuration only, never from the `Host` header. A `resource`
  parameter, when sent, must equal the resource; an access token is bound to it.
- **Clients are public** (no secret) and are identified by a **Client ID Metadata Document** (CIMD): `client_id`
  is an `https` URL. There is no dynamic registration and the metadata lists no `registration_endpoint`
  (decision of `ROADMAP.md`; revisit only when a real Claude client proves it needs one).
- **Known clients file**: `TASKEL_OAUTH_CLIENTS_FILE` (optional) names a JSON file `{ "<client_id URL>": <metadata
  document> }`. A client found there is not fetched. It lets an operator pin a client, and it is how the gate and
  the e2e suite get a test client. Read at start; a broken file stops the server with a clear message.
- **Fetching a metadata document** (every other client), through one injectable fetcher in `AppState`:
  - `client_id`: `https`, a host name (not an IP literal), a path other than `/`, no fragment, no user or password,
    at most 2,048 characters.
  - Resolve the name, refuse the fetch when **any** resolved address is loopback, private, link-local, CGNAT
    (`100.64.0.0/10`), unique-local, multicast, unspecified, documentation or an IPv4-mapped form of those, and
    connect to the address that was checked (no second resolution).
  - No redirects. 5 seconds for the whole fetch. At most 64 KiB. `Content-Type` must be JSON.
  - The document's `client_id` equals the URL exactly; `redirect_uris` is a non-empty list of strings;
    `token_endpoint_auth_method`, when present, is `none`; `grant_types`, when present, has
    `authorization_code`. `client_name` (at most 200 characters) is kept as self-asserted text.
  - Cache a good document for 5 minutes and a failure for 1 minute (at most 256 entries). At most 4 fetches run at
    once and at most 30 start per minute; over that, the request fails with `temporarily_unavailable`.
- **Redirect URIs**: the request's `redirect_uri` must match one of the document's. A loopback URI (`http` with
  host `localhost`, `127.0.0.1` or `[::1]`) matches with the port ignored and the path exact. Any other URI must be
  `https` and equal character for character. Until the client and the redirect URI are both valid, an error is
  shown as a plain page and **never** redirected.
- **PKCE**: `code_challenge` with `code_challenge_method=S256` on every request. Anything else is `invalid_request`.
- **Scopes**: `mcp` (always granted; a request without `scope` means `mcp`) and `offline_access` (a refresh token
  is issued only when it was asked for and approved). Any other scope is `invalid_scope`.
- **Lifetimes**: a pending request 10 minutes; a code 60 seconds, single use; an access token 1 hour; a refresh
  token 30 days, replaced at every use; a grant ends 90 days after its consent at the latest (the same limits as a
  session).
- **Rotation and reuse**: using a refresh token returns a new one and retires the old one. Presenting a retired
  refresh token, or a code a second time, revokes the whole grant (every token of that consent).
- **Tokens** are opaque, 256 bits, stored as SHA-256, with the prefixes `qda_` (access) and `qdr_` (refresh). A
  code is stored hashed too. Every answer that carries one has `Cache-Control: no-store`.
- **Where a token works**: an OAuth access token is accepted only on `/mcp`. `/api/v1` answers 401 to it. `/mcp`
  accepts a personal token or an OAuth access token, never a session (as today).
- **The actor** of an OAuth call is the staff member, with `via = mcp` and the client's host as the client label in
  `mcp_calls` and in the activity mark. Everything that holds for a personal token on MCP holds here: the
  permissions of the person, AI consent of clients, the limits on credential management.
- **Revocation**: whatever revokes a person's personal tokens (deactivating the person or their client, an
  administrator's password reset) revokes their grants in the same transaction. A person disconnects an
  application from Settings. `POST /oauth/revoke` (RFC 7009) revokes the grant of the token it is given.
- **Limits**: 20 live grants per person (the next consent answers `conflict` and the page says where to disconnect
  one); 1,000 pending requests in total (then `temporarily_unavailable`), and 50 of them per client_id, 10 per source of
  a client_id and 200 per host; 60 requests a minute per client_id and 20 per source of it at the authorization, token
  and revocation endpoints (M5 reviews of the fixes, finding 1); 5 metadata fetches a minute per registrable domain (the
  registry's 30 a minute stays the backstop). Expired requests, unused expired codes and the codes and tokens of ended
  grants are deleted when a new request arrives (M5 reviews, findings 3 to 6).
- **Consent needs a session and the browser that started the request**: approving, denying and reading a consent
  request are refused for a personal token and for an OAuth token. The request is answered only to the browser that
  started it: `GET /oauth/authorize` sets its binding cookie, and the consent endpoints answer `not_found` without it
  (M5 reviews, finding 2).

## Endpoints

Outside `/api/v1`, because their paths and formats are fixed by the standards:

| Method and path | Answers |
|---|---|
| `GET /.well-known/oauth-protected-resource/mcp` and `GET /.well-known/oauth-protected-resource` | RFC 9728: `resource`, `authorization_servers` (the issuer only), `bearer_methods_supported: ["header"]`, `scopes_supported`, `resource_name` |
| `GET /.well-known/oauth-authorization-server` | RFC 8414: `issuer`, `authorization_endpoint`, `token_endpoint`, `revocation_endpoint`, `response_types_supported: ["code"]`, `grant_types_supported: ["authorization_code", "refresh_token"]`, `code_challenge_methods_supported: ["S256"]`, `token_endpoint_auth_methods_supported: ["none"]`, `client_id_metadata_document_supported: true`, `scopes_supported: ["mcp", "offline_access"]`, `authorization_response_iss_parameter_supported: true` |
| `GET /oauth/authorize` | Validates `response_type=code`, `client_id`, `redirect_uri`, `code_challenge`, `code_challenge_method`, `scope`, `state`, `resource`; stores the request; 302 to `TASKEL_WEB_URL` + `/oauth/consent/?request=<id>` with the binding cookie (`__Host-qd_oauth_request` with `Path=/`, `Secure`, no `Domain`, when `TASKEL_PUBLIC_URL` is https; `qd_oauth_request` with `Path=/api/v1/oauth/requests` on plain http; both `HttpOnly`, `SameSite=Lax`, `Max-Age=600`; M5 reviews of the fixes, finding 3). After the client and redirect are valid, an error is a 302 to the redirect URI with `error`, `error_description`, `state` and `iss`; a client or a source over its request limit gets `temporarily_unavailable` the same way |
| `POST /oauth/token` | `application/x-www-form-urlencoded`. `grant_type=authorization_code` (`code`, `redirect_uri`, `client_id`, `code_verifier`) or `grant_type=refresh_token` (`refresh_token`, `client_id`). 200 `{access_token, token_type: "Bearer", expires_in, scope, refresh_token?}`. Errors are RFC 6749 JSON (`invalid_request`, `invalid_grant`, `invalid_client`, `unsupported_grant_type`, `invalid_scope`) with status 400. A client or a source over its request limit gets 429 with `Retry-After` and `invalid_request` (M5 reviews, finding 4, and of the fixes, finding 6) |
| `POST /oauth/revoke` | `token`; always 200, except 429 with `Retry-After` for a client or a source over its request limit, and 400 `invalid_client` for a `client_id` that is not a valid identifier (M5 reviews of the fixes, findings 1, 4 and 5) |
| `/mcp` without a valid bearer | 401 with `WWW-Authenticate: Bearer resource_metadata="<issuer>/.well-known/oauth-protected-resource/mcp", scope="mcp"`, plus `error="invalid_token"` and `error_description` when a token was sent and is not valid. The check stays in the HTTP layer, before the MCP SDK |

The metadata documents allow any origin on `GET` (they are public). The MCP service accepts the host of
`TASKEL_PUBLIC_URL` next to the loopback names.

Under `/api/v1`, with a staff session only:

| Method and path | Does |
|---|---|
| `GET /oauth/requests/{id}` | The pending request for the consent page: client host, client name, redirect host, whether the redirect is a loopback address, scopes, expiry. `not_found` for an unknown, expired or decided request, and for one that the browser without the binding cookie did not start |
| `POST /oauth/requests/{id}/approve` | Creates the code; answers `{redirect_to}` (the redirect URI with `code`, `state` and `iss`). Needs the binding cookie |
| `POST /oauth/requests/{id}/deny` | Answers `{redirect_to}` with `error=access_denied`, `state` and `iss`. Needs the binding cookie |
| `GET /oauth/grants` | The caller's live grants: client host, client name, scopes, created, last used, expires, and `connected` (false when the application must be approved again) |
| `DELETE /oauth/grants/{id}` | Revokes one of the caller's grants |

## App

- **`/oauth/consent/?request=<id>`**: works signed out (sign in, then come back to the same request). It shows the
  **host of the client** as the main fact, the name the application gave marked as not verified, where the answer
  will be sent (host, and "this computer" for a loopback address), what is granted in plain words ("read and
  change projects, tasks, time and tickets as you" and, for `offline_access`, "stay connected for up to 90 days,
  then approve again", because a grant ends 90 days after its consent, M5 reviews finding 7), and the account that is
  signed in. Buttons: Approve and Deny; the page then goes to
  `redirect_to`. An expired or used request says so. A client user sees that only the team can connect Claude,
  with no Approve button.
- **Settings → Connect Claude**: a second way next to personal tokens. For Claude Code: the command without a
  header and the sign-in step. For claude.ai and Claude Desktop: the address to add as a custom connector, and a
  clear notice when `TASKEL_PUBLIC_URL` is not a public `https` address. The page shows the MCP address exactly as
  Claude must receive it.
- **Settings → Connected applications**: the grants with Disconnect. A grant that no longer works is marked as needing
  approval again, and it still counts toward the limit of 20 until it is disconnected (M5 reviews, finding 8).
- Both languages. The consent page follows the design of the sign-in screens.

## Tests

- **Server** (the fetcher is injected): the exact fields of the three metadata documents; the 401 header in both
  forms; the whole flow (authorize, approve, token, an MCP call, refresh, an MCP call); PKCE missing, `plain` and
  wrong verifier; a redirect URI not in the document, a loopback one with another path, a non-loopback one with
  another port (error page, no redirect); `client_id` that is `http`, an IP literal, a mismatch with the
  document, a failed fetch; code reuse (the tokens made from it stop working); an expired code and an expired
  request; approve by a client user, with a personal token and with an OAuth token; deny; rotation; reuse of a
  retired refresh token (the access token stops working on `/mcp`); no refresh token without `offline_access`;
  a token request with another `client_id`; an access token on `/api/v1` and a session on `/mcp` (both 401);
  revoke; the grants list and disconnect; deactivation and password reset; the 20-grant and pending-request
  limits; `state` and `iss` returned unchanged; unknown scope; `resource` that is not ours.
- **Address filter** (unit): every refused range in its IPv4, IPv6 and IPv4-mapped forms; a name that resolves to
  one public and one private address; a redirect answer; an oversize body; a non-JSON answer; the caches.
- **`mcp` gate part**: a script acts as the client against a running server that has a clients file: the 401
  header, both metadata documents, authorize, approve with a seeded staff session, token, `tools/list` and one
  tool call with the access token, refresh, and the retired refresh token refused.
- **e2e**: signed out on the consent page, sign in and return to the same request; the page shows the client host
  and the scopes; Approve reaches the loopback callback with `code` and `state` (the test catches the navigation);
  Deny reaches it with `access_denied`; a client user gets no Approve; after the test exchanges the code, the
  application is listed under Connected applications and Disconnect removes it.
- **Real client, best effort** (verification, not a gate): Claude Code signs in to the local server with its own
  metadata document, using a scratch `CLAUDE_CONFIG_DIR` under `target/` and a `BROWSER` script that only records
  the address, never a visible browser; the script completes the consent through the API. Report what the client
  asked for (in particular whether it tried dynamic registration) and whether it connected.

## Carried over from M6

Open items of the M6 parts, its verification and its two security reviews (`M6-assistant.md`, section
Decisions). Each one gets a test that fails without the change, and the Decisions section of this file records
what was done.

Server (part M5-0S):

1. **Turn limit race**: the exchange reads the session's message count before it takes the run slot, so a message
   that gets the slot right after another one can pass the limit of messages per session. Read the count again
   once the slot is held.
2. **Reference guard and Unicode**: `tickets::ensure_no_other_client_reference` reads keys from ASCII only. A key
   written with a non-breaking hyphen, full-width characters or a zero-width character inside it passes. Normalise
   the text first (NFKC, every dash to `-`, zero-width characters dropped).
3. **CSV size**: the 20 MiB check runs after the whole file is built. Stop rendering as soon as the size passes
   the cap.
4. **Key hint**: a provider key may be 8 characters long and its hint shows the last four. Accept keys of 16
   characters or more only.
5. **Keys in memory**: the request bodies that carry a provider key hold it as a plain string until it is sealed.
   Deserialise it straight into the redacting, wiping type, and mark the header that carries a key as sensitive.
6. **Assistant caps are configuration**: the cap of one conversation and the daily share of one user are fixed in
   code at 400,000 tokens. Make them `TASKEL_ASSISTANT_SESSION_TOKENS` and `TASKEL_ASSISTANT_USER_DAILY_TOKENS` (same
   defaults), show them among the limits of the panel, give the status a reason for a user whose share is spent,
   and count reserved tokens when the status says whether the assistant is available.
7. **Address filter**: `public_v6` lets through NAT64 (`64:ff9b::/96`), 6to4 (`2002::/16`) and IPv4-compatible
   (`::/96`) addresses that embed an internal IPv4 address. Refuse those prefixes. This filter is the one the
   client metadata fetch of this milestone uses: there is one implementation for both.
8. **What the documents say**: SPEC says the list of custom origins is read at every call, but it is read at
   start: say that a restart applies a change. Say also that a model turn that is running when the assistant is
   switched off completes.
9. **Gate**: the server part also runs the tests of the stand-in crate.
10. **A probe that depends on the machine**: the concurrency tests wait for a statement to reach its lock wait
    (`wait_for_a_waiting_statement`), and under load they failed until the wait was raised to 60 seconds. Find why
    the request does not reach its lock in time and fix that; three full server test runs in a row must pass.

App (part M5-0A):

11. **Links in the assistant's answers** are shown as plain text, not as links (injected text must not put a link
    under the company's name).
12. **The mark around a field the assistant changed** leaves room for the field's label (today the label touches
    the border).
13. **One answer, one bubble**: after an answer ends, the chat shows it as the single bubble it streamed as.
14. **The user's daily share**: its own sentence in the chat, in both languages, and the box is usable again
    when the status says so.
15. **Administration on a phone**: the AI models page at a width of 390 px, with a browser check.

## Parts

| Part | Scope | Owns |
|---|---|---|
| M5-0S | Server items 1 to 10 carried over from M6 | `server/`, `scripts/` |
| M5-0A | App items 11 to 15 carried over from M6 | `app/` |
| M5-A | Migration, client metadata (fetcher, address filter, clients file, caches), the metadata documents, `GET /oauth/authorize`, the request, approve and deny endpoints, tests | `server/` |
| M5-B | `POST /oauth/token`, rotation and reuse, `POST /oauth/revoke`, grants endpoints, OAuth tokens on `/mcp` with the 401 header, the revocation hooks, tests of the whole flow | `server/` |
| M5-C | Consent page with the sign-in return, Connect Claude and Connected applications | `app/` |
| M5-D | The OAuth section of the `mcp` gate part and the e2e flows | `scripts/`, `app/e2e/` |

## Decisions

### M5-0S (carried over from M6, server items 1 to 10)

- **Item 1, turn limit race.** `assistant_exchange::begin` still checks the session before it takes the run slot (the cheap
  refusal), and reads the session again once the slot is held; the check that counts (status and turns left) runs on that
  reading (`check_open`). Test: `a_message_that_read_the_count_before_another_stored_its_turn_is_refused`. It holds
  `LOCK TABLE assistant_usage`, so the second message stops after its first read (29 of 30 turns); meanwhile the first message's
  turn is stored (30 of 30) and the lock is released. Run without the re-read, the message answered 200 (a thirty-first turn), so
  the test fails without the change; with it, 409 `conflict`.
- **Item 2, reference guard.** `tickets::ensure_no_other_client_reference` reads the text through `key_text`: NFKC
  (`unicode-normalization` 0.1.26, already in the lock and now a direct dependency of the server), then every dash of the
  Unicode dash punctuation and U+2212 as `-`, then the invisible characters (soft hyphen, zero-width characters, bidirectional
  controls, byte order mark) dropped. Tests: `a_key_written_with_unicode_dashes_or_invisible_characters_is_refused` (a
  non-breaking hyphen, full-width characters and a zero-width space inside `WEB-12`; each is a validation error on `body` and
  writes no draft) and the unit test `a_key_is_read_from_the_text_a_reader_sees`.
- **Item 3, CSV size.** `reports::render_csv` takes the entries as an iterator and the cap, and returns `None` as soon as the
  text passes the cap; `time_csv` answers the same `validation` on `to` as before. Test:
  `the_renderer_stops_as_soon_as_the_file_passes_its_cap` (a counting iterator shows that fewer entries are read than exist).
  The integration test of the 20 MiB refusal still passes.
- **Item 4, key hint.** `validation::API_KEY_CHARS` is 16 to 512 characters after trimming, and the message says so. The hint is
  still the last four characters. Test: `a_provider_key_has_between_sixteen_and_512_printable_characters` (15 refused, 16 and 512
  accepted, 513 refused). Every key of the server tests and of the e2e AI-models flow is at least 16 characters.
- **Item 5, keys in memory.** `ApiKey` implements `Deserialize`: the text is moved into the wiping type. `CreateModelConnection.api_key`
  and `UpdateModelConnection.api_key` are `ApiKey`; the two request structs lost their `Clone` and `PartialEq` derives, which
  nothing used. The header that carries a key is marked sensitive (`HeaderValue::set_sensitive`) in the model-list request
  (`providers::list_headers`) and in the Messages request (`messages::message_headers`). The generated TypeScript types keep their
  shape. Tests: `the_headers_that_carry_a_key_are_marked_sensitive` and the sensitivity assertions of the two Messages header tests,
  which fail without the flag. The type change is checked by the compiler.
- **Item 6, the caps are configuration.** `TASKEL_ASSISTANT_SESSION_TOKENS` and `TASKEL_ASSISTANT_USER_DAILY_TOKENS` (1 to 1 000 000 000,
  default 400 000 each) are in `AssistantLimits`; a bad value names its variable. The exchange checks the reservations against them
  (in `Started` and in the `Grant`), and the two constants are gone. `GET /admin/assistant` answers both in `limits`. The status
  has a new reason, `user_budget_spent`, for a user whose share is spent (input, output and reserved tokens of
  `assistant_user_usage`); it is checked after the day's budget. The day's budget that the status and the start of an exchange read
  counts the reserved tokens of `assistant_usage` as well. The panel (`assistant-card.tsx`) shows both limits, with labels in both
  languages. The sentence of the chat for the new reason is M5-0A's (item 14), and the chat shows only the plain form while the
  status is not available. Tests: `a_spent_user_share_is_a_status_reason_and_the_shares_are_settings`,
  `the_conversation_cap_is_a_setting_and_closes_the_conversation_past_it`, `the_status_counts_the_reserved_tokens_of_the_day` and the
  config test `the_session_and_user_token_shares_are_settings_with_the_same_defaults`.
- **Item 7, one address filter.** The filter is one module, `server/src/public_address.rs` (`is_public`). The provider calls
  (`PublicNames`) use it, and the M5-A metadata fetch will too. It refuses, whole and whatever address they carry, NAT64
  (`64:ff9b::/96`, `64:ff9b:1::/48`), 6to4 (`2002::/16`), IPv4-compatible (`::/96`) and IPv4-translated (`::ffff:0:0:0/96`)
  addresses; that is a decision, because the providers need none of these prefixes and decoding the embedded address adds nothing
  to a refusal. It also refuses the documentation range `2001:db8::/32` (the M5 list refuses documentation) and Teredo `2001::/32`.
  The policy stays with each caller: the provider calls keep the public addresses of a name and refuse a name with none, while
  M5-A refuses a fetch when any resolved address is not public. Tests: the unit tests of `public_address` (each listed form, the
  neighbours that stay public, the IPv4-mapped rule).
- **Item 8, the documents.** The code reads `TASKEL_ASSISTANT_CUSTOM_ORIGINS` once, at start (`Config`), so SPEC and
  `M6-assistant.md` now say that a change applies after a restart and no longer say "at every call". They also say what a switch
  off does to a turn that runs: the turn completes; a further turn of the same exchange is refused (its reservation checks the
  switch) and nothing of that exchange is stored. No test: this describes the current behaviour.
- **Item 9, gate.** `scripts/gate.sh` runs `cargo test -p taskel-standin` as the step `standin-test` of the server part.
  `scripts/tests/gate-logs-test.sh` checks the step's log and its `PASS` line, so it fails without the step.
- **Item 10, the probe (cause).** `wait_for_a_waiting_statement` gives a request a budget to reach its lock, and the request needs
  database connections before it gets there, as the probe's own query does. Every `#[sqlx::test]` pool of the test process is a
  child of one master pool. sqlx-postgres 0.9.0 (`src/testing/mod.rs`) gives the master `max_connections(20)` and each test pool
  `max_connections(5)`, `idle_timeout(1 s)` and `parent(master)`; sqlx-core 0.9.0 (`src/pool/inner.rs`) makes a child take the
  permit of each connection it opens from the parent's semaphore. So all tests of the process share twenty connections. With the
  default of sixteen test threads, a request queues behind other tests' connections, and an idle connection keeps its permit for a
  second. The accept of an invitation has a second process-wide queue: `auth::passwords` runs Argon2 under a static semaphore of
  four permits, and `invites::accept` hashes the password before it takes the account row. **Fix:** the server tests run with
  `--test-threads=4` (`SERVER_TEST_THREADS` in `scripts/gate.sh`, and AGENTS.md). Four test pools of five connections fit the
  twenty, and four hashes fit the four permits, so no test waits for either. The probe keeps its sixty-second bound, which is a
  limit and not the cause; it moved to `tests/common` with the comment that names the cause, and the five tests of the module
  share it. **Evidence:** in this session, a full API run at sixteen threads took 207 s, every test passed, and the six probe
  waits took 0.27 to 2.1 s. The ten-second failures that the earlier commit records came on a more loaded machine and were not
  reproduced here. At four threads the API suite takes about 317 s: the price of the fix. No deterministic test pins the cause,
  because it needs the parallel run; the three full server runs are the check.
- **Open issues.** (1) The chat's sentence for `user_budget_spent` and the state of the box are M5-0A's (item 14). (2) Four threads
  double the time of the API suite; eight may also pass, but only four keeps the connections within the budget by construction.
  (3) The e2e and mcp gates were run after these changes; their results are in the report of this part.

### M5-0A (carried over from M6, app items 11 to 15)

- **Item 11, links.** `MarkdownText` takes `links="text"`, which the assistant's answers use. A link shows its text and, after it, its
  address in the same text (`text (address)`), unless the text is the address itself (an autolink). No `a` element is rendered, so
  nothing in an answer can be followed, and a reader sees where a link would lead. Test: `a link in the answer is plain text with its
  address, and nothing in the answer can be followed` (`ticket-assistant.spec.ts`, with the stand-in's `LINKS` marker).
- **Item 12, the mark.** A marked block takes `p-2 -m-2` inside its ring (2 px wide, 1 px off the block): 8 px of room for the label,
  and the negative margin gives the same room back, so nothing moves. The two-column row and the report fields of a bug take a wider
  gap (`sm:gap-x-6`, `gap-6`), so the rings of two marked neighbours do not overlap. Test: `the mark around a field the assistant wrote
  leaves room for its label, and the field does not move`, which reads positions in the page, not in the window (the send button
  scrolls the window).
- **Item 13, one bubble.** The server stores one assistant message per model turn (`store` in `assistant_exchange.rs`), so an answer
  that calls the tool and then answers is two messages, and the transcript showed two bubbles once the answer ended. Two changes in the
  app: (a) while the answer streams, a `draft` event marks the end of a model turn, and the text after it starts a paragraph (`\n\n`),
  which is how the server joins the texts of the turns in `done.text`; (b) `turnsOf` (`lib/assistant/chat.ts`) merges consecutive
  assistant messages of the transcript into one turn, with the id of the last one, and `settle` clears the streamed answer in the same
  state change that stores the turns. Tests: the node tests `the stored turns of one answer are one bubble, with the text the server
  stores` and `an answer with two model turns streams as one bubble, and ends as the same bubble` (`chat.test.ts`), and the e2e test
  `an answer of two model turns is one bubble, while it streams and after it ends`, with the stand-in's `PREFACE` marker. Without the
  change, that e2e test sees two assistant bubbles after the answer ends.
- **Item 14, the daily share.** The status reason `user_budget_spent` keeps the chat on the page; the other reasons still show the plain
  form. `isShareSpent` (`hooks/use-assistant.ts`) reads the reason. The chat's `shareSpent` state shuts the box, `send` sends nothing, and
  the chat says `assistant.shareSpent` (in both languages) where the refusal line would be. `setStatus` opens the box again when a status
  says the assistant is available, and clears an earlier "not available" refusal. While the share is spent the status is asked again every
  60 seconds, so the box opens when the day renews, without a reload. The sentence says "try again later", not "tomorrow", because the
  day is the UTC day. Tests: the node tests `a spent daily share is said in the chat, sends nothing, and opens again when a status says
  so` and `a status that says available again opens the box that a refusal of the server shut`; the e2e test `a spent daily share is said
  in the chat, in both languages, and the box opens when the status says so`, which spends a real share with the stand-in's `SPEND`
  marker, reads the Spanish and English sentences, and then answers the status as available, because a real share renews only with
  the day.
- **Item 15, the AI models page on a phone.** Below the medium width the connections table is a stack: each cell is a block, named by
  its column (`data-label`, shown with `before:content-[attr(data-label)]`), and from the medium width on it is the table again, on the
  same DOM. The suggested models are chips that wrap inside themselves, the training mark included. The desktop table is unchanged. Test:
  `ai-models-narrow.spec.ts`, at 390 by 844 pixels: no element sticks out past the right edge, and the page does not scroll sideways. The
  check names each element that sticks out, so a failure says which one.
- **Test tooling.** The stand-in (`server/standin`, a test tool only) answers three words of the request with a scripted shape:
  `PREFACE` (a sentence before the first tool call), `LINKS` (a Markdown link and a bare address in a later answer) and `SPEND` (500,000
  input tokens, which spend the caller's share). Its unit tests are `a_preface_marker_puts_a_sentence_before_the_tool_call`,
  `without_the_preface_marker_the_first_answer_is_the_tool_call_alone`, `a_links_marker_answers_with_a_markdown_link_and_a_bare_address`
  and `a_spend_marker_reports_enough_input_tokens_to_spend_a_share`. The crate is outside `app/`, the part's own area, and the change is
  limited to these markers. `scripts/e2e.sh` passes its arguments to `playwright test` (one file while a test is written; the gate passes
  none).
- **Checks.** `scripts/gate.sh app` PASS (typecheck, lint, format, `app-test` with 92 node tests, build). `cargo test -p
  taskel-standin` passes its 11 tests. `scripts/gate.sh e2e` PASS: 97 browser tests in 335.8 s, the five new ones among them. The
  screenshots of the changed screens were read: `62-ticket-chat-share-spent`, `64-ticket-field-marked`, `65-admin-ai-models-phone` and
  the desktop `50-admin-ai-models-tested`. None of them needed a further change.
- **Open issues.** (1) While it streams, the chat does not put a blank line between two text blocks of one model turn, as the server
  does (`visible_text`). The stand-in and the common case have one text block per turn, so the suite does not show the difference. (2) A
  spent share is not tested across a change of day: a test cannot wait for midnight. The status reason and the poll are tested apart.
  (3) A person who keeps the page open at the limit sees the change within a minute, not at once.

### M5-A (migration, client metadata, the three documents, `GET /oauth/authorize`, approve and deny)

Taken where this part was silent, and checked by the tests named in each item.

- **Migration `0009_oauth.sql`** creates every table of the milestone: `oauth_requests` (this part), `oauth_grants` and `oauth_codes`
  (the approval), and `oauth_tokens` (M5-B; empty until then). Ids are `uuid` v7 as elsewhere. A consent request id is 32 random bytes in
  base64url (43 characters, no prefix); a code is `qdc_` plus 32 random bytes (`TokenKind::Code`). The database keeps only the SHA-256 of a
  request id (`request_hash`) and of a code (`code_hash`). A code is `unauthorized` as a bearer. An OAuth access or refresh token (`qda_`,
  `qdr_`) is still an unknown kind, so it is `unauthorized` too, until M5-B adds it.
- **Client ids.** `https`, a host name (not an IP literal), a path other than `/`, no fragment or user and password, at most 2,048
  characters. A `.` or `..` segment in the path as written is refused: a URL parser would normalise it away, and the document's `client_id`
  must equal the URL exactly (the same rule as the CIMD draft, which the milestone cites). A query is allowed. Test:
  `only_an_https_client_id_with_a_host_name_and_a_path_is_used`.
- **Metadata documents.** Its `client_id` must equal the URL exactly. `redirect_uris` is a non-empty list of strings. `token_endpoint_auth_method`,
  when present, is `none`. `grant_types`, when present, lists `authorization_code`. `null` counts as absent. A `client_name` that is not a
  string refuses the document; a string is kept without control characters, trimmed and cut to 200 characters, because the name is
  shown, never refused. The other fields are not read. Test: `a_document_that_breaks_a_rule_is_refused`.
- **Redirect URIs.** A request's `redirect_uri` is an absolute URL of at most 2,048 characters, with no fragment, and `https`, or `http` on
  `localhost`, `127.0.0.1` or `[::1]`. A loopback request matches a registered loopback URI with the same host and path and the same query,
  the port ignored. Any other request URI must be `https` and equal a registered one character for character. The request stores the URI
  exactly as sent, so M5-B can compare the token request's `redirect_uri` with it. Tests:
  `a_loopback_redirect_matches_with_the_port_ignored_and_the_path_exact`, `any_other_redirect_must_be_https_and_equal_character_for_character`.
- **The fetch** (`oauth::fetch::PublicFetcher`, injected through `AppState::client_metadata`). It is reqwest with a resolver that gives
  reqwest the addresses only when every address of the name is public (`public_address::is_public`), and refuses the name otherwise, so one
  private address refuses it. reqwest connects to those addresses, so no second lookup happens. No redirect (a 3xx is a failure), no proxy,
  5 seconds for the whole fetch, at most 64 KiB, status 200 and `application/json` (parameters ignored). Tests: the unit tests of
  `oauth::fetch` (the resolver's rule, the status and type check, the limit while reading). The injected fetcher answers the integration
  tests from a table (`tests/common/oauth.rs`), so no test reaches the network.
- **Caches and limits** (`oauth::clients::ClientRegistry`). A good document stays five minutes and a failure one minute, keyed by the exact
  client_id. The cache holds 256 entries: a full cache drops its expired entries, then the one that expires soonest. Four fetches run at
  once and 30 may start in a minute; a fetch over either limit is `temporarily_unavailable` (on the page, status 503 with `Retry-After` in
  whole seconds). Refusals by a limit are not cached. Tests: `a_good_document_stays_five_minutes_and_a_failure_one_minute`,
  `the_cache_never_holds_more_than_its_maximum`, `the_fetch_starts_are_limited_to_thirty_a_minute`, `at_most_four_fetches_run_at_once`,
  `the_fetch_limit_answers_a_page_and_says_when_to_try_again`.
- **Pinned clients** (`TASKEL_OAUTH_CLIENTS_FILE`). Read once at start. Each key follows the client_id rules and each document follows the
  document rules with its `client_id` equal to the key. A file that is not a JSON object, or a broken entry, stops the start with
  `TASKEL_OAUTH_CLIENTS_FILE <path>: <reason>`. A pinned client is never fetched and is not counted against the limits. Tests:
  `the_pinned_file_holds_valid_documents_only`, `a_pinned_client_is_used_without_any_fetch`, `the_known_clients_file_is_read_from_its_variable`.
- **`TASKEL_PUBLIC_URL` is an origin.** It must be `http` or `https` with a host, and no path, query, fragment or credentials; a trailing slash
  is dropped. The issuer is this value, so an operator who set a path gets a clear start error instead of an issuer that the metadata
  documents do not match (a change for such an operator). Test: `the_public_address_is_an_origin_and_anything_more_is_refused_by_name`.
- **The three documents** are built from the configured origin and never from the `Host` header (test
  `the_documents_take_their_addresses_from_the_configuration_not_the_host_header`). Their fields are exactly those of the milestone's table; the
  protected-resource document names `resource_name` `Taskel`. They carry `Access-Control-Allow-Origin: *`, and no other answer does. The
  authorization-server document names `token_endpoint` and `revocation_endpoint`, which M5-B routes, so they answer `not_found` until then.
  Test: `the_metadata_documents_have_exactly_the_fields_of_their_standards`.
- **`GET /oauth/authorize`, in this order.** A `client_id` or `redirect_uri` that is missing or repeated, a client_id that is not a valid
  client, a document that cannot be used, a fetch refused by its limits, and a redirect URI that the document does not allow are all plain
  pages, never redirects. After those checks, every refusal goes back to the redirect URI: `response_type` missing is `invalid_request` and
  any other value is `unsupported_response_type`; a repeated parameter is `invalid_request`; a PKCE challenge that is not 43 base64url
  characters, or a method other than `S256` (`plain` included), is `invalid_request`; a `scope` other than `mcp` and `offline_access` is
  `invalid_scope` (an empty scope means `mcp`, and `mcp` is always granted); a `state` that is not visible ASCII of at most 512 characters
  is `invalid_request` and is not echoed; a `resource` other than the configured origin plus `/mcp` is `invalid_target` (RFC 8707); and
  1,000 pending requests make it `temporarily_unavailable`. Every such redirect carries `error`, `error_description`, `state` (when echoed)
  and `iss`. Tests: `a_client_or_redirect_that_is_not_valid_gets_a_plain_page_and_no_redirect`,
  `an_error_after_the_client_and_redirect_goes_back_with_the_error_state_and_iss`, `the_state_comes_back_unchanged_and_a_resource_of_ours_is_accepted`,
  `mcp_is_granted_by_default_and_offline_access_only_when_it_is_asked`.
- **Pending requests.** A request lives ten minutes. A new request deletes the expired requests and codes in its own transaction, and
  counts the undecided ones under an advisory lock, so the 1,000 limit holds when requests arrive together. A decided request keeps its
  row until it expires; after that it is `not_found`. Tests: `expired_requests_leave_room_and_a_full_table_of_pending_ones_refuses_a_new_one`,
  `an_expired_request_is_not_found_on_the_page_or_in_a_decision`.
- **Approval** (`POST /api/v1/oauth/requests/{id}/approve`), in one transaction: the request row is locked, then the person's user row
  (`FOR NO KEY UPDATE`), so that the 20-grant limit holds. A live grant has no `revoked_at` and an `expires_at` in the future. At 20 the
  answer is `conflict` and the request stays pending, so a disconnect and a second approval work. Otherwise one grant is made (the scopes
  asked for, expiring 90 days after the consent), one code (60 seconds, used once, stored with its client_id, redirect URI and challenge),
  and the request is decided. The answer is `{redirect_to}`: the redirect URI with `code`, `state` (when the request had one) and `iss`, and
  `Cache-Control: no-store`. Test: `approve_creates_one_grant_and_one_hashed_code_and_answers_the_redirect`,
  `the_twenty_grant_limit_answers_conflict_and_the_request_stays_pending`, `the_redirect_of_an_approval_keeps_the_query_that_the_client_registered`.
- **Denial** decides the request and grants nothing. The answer is `{redirect_to}` with `error=access_denied`, `error_description`, `state`
  and `iss`. Test: `deny_answers_access_denied_with_state_and_iss_and_grants_nothing`.
- **Consent endpoints.** A session is required. A personal token and a client user get `forbidden`; an unknown or OAuth-style bearer gets
  `unauthorized`. A client user is refused before the request is looked up, so no client learns whether a request exists. An unknown,
  expired or decided request is `not_found`. The GET answers the client's host, its self-asserted name, the redirect host, whether the
  redirect is a loopback address, the scopes and the expiry. Tests: `a_client_user_and_a_personal_token_cannot_read_approve_or_deny_a_request`,
  `an_oauth_style_or_code_bearer_is_unauthorized_on_the_api`, `an_unknown_request_id_is_not_found_on_every_consent_endpoint`,
  `the_consent_request_shows_the_client_host_and_is_read_only`.
- **The error page** is plain HTML with every value escaped, no script (`Content-Security-Policy: default-src 'none'; style-src
  'unsafe-inline'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'`), the global security headers, and `Cache-Control: no-store`.
  It is in Spanish unless the browser's first `Accept-Language` language is English. The client's host is shown, escaped, only when the
  client_id is an address. Test: `the_text_of_a_page_is_escaped_character_by_character` (unit), and the integration test above, which checks
  that no script is allowed and that the client's `<script>` text is never echoed.
- **No activity row** is written for a consent in M5-A. The grant list of M5-B is the record of what is connected. A decision, reviewable.
- **Not in this part (M5-B):** `POST /oauth/token` and `POST /oauth/revoke`, the grants list and its disconnect, OAuth tokens on `/mcp`, the
  `/mcp` 401 with `resource_metadata`, the revocation hooks, and the MCP service's allowed hosts for `TASKEL_PUBLIC_URL`.
- **Open issues.** (1) The consent page (M5-C) does not exist yet; the API it needs is complete. (2) No real client has connected (M5-D and the
  human step). (3) `oauth_tokens` is empty until M5-B issues tokens.

### M5-B (token endpoint, revocation, grants, OAuth tokens on `/mcp`, the revocation hooks)

Taken where this part was silent, and checked by the tests named in each item (`server/tests/api/oauth_flow.rs` unless it says otherwise).

- **Migration.** None: `0009_oauth.sql` already holds `oauth_tokens`. The kinds `qda_` (access) and `qdr_` (refresh) join `auth::tokens::TokenKind`, and
  `TokenKind::ALL` lists them, so the MCP call log redacts them too.
- **Form and answers.** The token endpoint reads `application/x-www-form-urlencoded` only (a parameter of the media type is ignored); any other
  type is `invalid_request`. A parameter named twice is `invalid_request` (RFC 6749, 3.1). A grant answers 200 with `access_token`,
  `token_type`, `expires_in`, `scope` and `refresh_token` (only with `offline_access`), and `Cache-Control: no-store`. A refusal is the RFC 6749,
  5.2 JSON with status 400: `invalid_request` (a missing or repeated parameter, a malformed `code_verifier`, the wrong media type),
  `invalid_client` (a `client_id` that is not a valid client identifier), `invalid_grant` (an unknown, used, expired or foreign code or
  token, a client, redirect URI or verifier that does not match, a grant that is not live), `invalid_target` (a `resource` that is not this
  server's MCP endpoint, RFC 8707), `invalid_scope` (a refresh that asks for a scope the grant does not hold) and `unsupported_grant_type`.
  A failure of the server is `server_error` with status 500: it is logged and never explained. Tests: `the_token_endpoint_takes_form_encoding_only_and_its_answers_are_no_store`,
  `a_code_is_bound_to_its_client_redirect_and_resource`, `a_refresh_request_cannot_ask_for_more_than_the_grant_holds`.
- **Checks of a code, in order.** An unknown code is `invalid_grant`. A code that was used already revokes its grant (every token of it stops)
  and is `invalid_grant`. Then come expiry, the client, the redirect URI, the verifier and the liveness of the grant. A refusal before the last
  check uses nothing: a wrong client, redirect URI or verifier leaves the code usable by its own client (test
  `pkce_refusals_keep_the_code_for_the_right_verifier`). The row is locked while the exchange runs, so two exchanges of one code race safely.
- **PKCE.** A verifier is 43 to 128 characters of letters, digits, `-`, `.`, `_` and `~` (RFC 7636, 4.1); a malformed one is `invalid_request`,
  and one whose S256 is not the challenge is `invalid_grant`. The challenge is compared with `oauth::same_bytes`, which reads every byte. Test:
  the RFC 7636 example, Appendix B (unit test `the_worked_example_of_rfc_7636_verifies_under_s256`).
- **Rotation and reuse.** A refresh token is found by its hash under a row lock. Its checks come in this order: a token that is not a refresh
  token, or whose grant is revoked, is `invalid_grant` without reuse handling; a retired token is reuse, so its grant is revoked (every token of
  it stops) and the answer is `invalid_grant`; another client is `invalid_grant`; an expired token is `invalid_grant`; a grant that is not live
  (ended, revoked, its person inactive or not staff) is `invalid_grant`; the `scope` of the request must lie within the grant (`invalid_scope`).
  Then the token is retired and a new access token, and a new refresh token, are issued. The answer's `scope` is the grant's whole scope. A
  client that refreshes twice at the same moment loses the connection: the reuse rule takes the second request for a stolen token, as the
  milestone says. Tests: `a_refresh_token_is_replaced_and_a_retired_one_revokes_the_whole_grant`, `a_refresh_token_is_issued_only_with_offline_access_and_only_refreshes`.
- **Lifetimes.** An access token lives one hour (`expires_in` is 3600) and a refresh token 30 days at most; both end with their grant when the
  grant ends sooner (90 days after its consent). Each issue deletes the expired tokens of the same grant that were not retired, since
  no request can present them again. A retired refresh token stays until its grant ends, so that its reuse still revokes the grant: a
  retired token that has run out is refused and revokes the grant (corrected by M5 reviews, finding 6). Test:
  `the_access_token_lasts_an_hour_and_a_grant_that_ends_sooner_caps_its_tokens`.
- **Rotation keeps the access token.** A rotation retires the refresh token only. The access token of the earlier round works until its hour ends,
  unless its grant is revoked. Test: `the_whole_flow_ends_in_mcp_calls_and_a_refresh_keeps_the_connection`.
- **Where a token works.** `auth::authenticate_mcp` takes an access token; `auth::authenticate` (the API) refuses it and the refresh token with
  `unauthorized`, and it refuses a session on `/mcp` the same way. A live grant of a client account is `forbidden`, as a personal token of one
  is. Tests: `an_oauth_token_is_refused_on_the_api_and_a_session_on_mcp`, `an_oauth_token_cannot_reach_the_administration_endpoints` (the
  model connections and the assistant settings of M6, which an OAuth token could not write before), `an_oauth_token_cannot_approve_or_deny_a_request`.
- **The 401 challenge (changed from M2).** Every refusal on `/mcp` carries the challenge of this milestone: without a token,
  `Bearer resource_metadata="<TASKEL_PUBLIC_URL>/.well-known/oauth-protected-resource/mcp", scope="mcp"`; with a token that is not valid, the same plus
  `error="invalid_token", error_description="The bearer token is not valid."`. The M2 test `the_endpoint_refuses_every_request_without_a_valid_personal_token`
  asserted the old header text, `Bearer error="invalid_token"`, exactly, for every refusal. Checklist item 1 applies to every 401 of the endpoint, so the
  helper `assert_refused` in `server/tests/api/mcp.rs` now asserts the new forms, and nothing else in that test or in the `mcp` gate changed.
  Test: `the_refusals_on_mcp_name_the_metadata_in_both_forms`.
- **Allowed hosts.** The MCP service accepts `localhost`, `127.0.0.1`, `::1` and the authority of `TASKEL_PUBLIC_URL` (its host, with its port when it
  has one); any other Host is refused by the SDK (its DNS rebinding check). Test: `the_endpoint_accepts_the_host_of_the_public_url_and_refuses_others`.
- **The actor.** An access token acts as the staff member of its grant, through `mcp`, with the host of its client as the label, cut to 200
  characters. The `_meta` name of a request is used only for personal tokens (the M2 behaviour, unchanged), and an OAuth call ignores the
  `User-Agent`. The label goes to `mcp_calls` and to the activity rows of the call. `tickets::ai_facing` holds, since an OAuth call is `via = mcp`.
  The credential is `Credential::OAuth(grant_id)`; it has no session, so credential management and consent refuse it (unit test
  `an_oauth_caller_has_no_session_either`). Tests: `an_oauth_call_acts_as_its_staff_member_under_the_clients_host`,
  `an_oauth_caller_keeps_the_ai_consent_rules_of_a_personal_token`.
- **Revocation hooks.** A revoked grant has `revoked_at` set and every one of its tokens retired (`oauth_grants::revoke_grant`). The checks read
  `revoked_at`, so its tokens stop at once. `auth::revoke_user_credentials` (a deactivated person, and an invitation accepted, which is the
  password reset) and `auth::revoke_client_credentials` (a deactivated client) revoke the grants of the person, or of the client's users, in their
  own transaction (`oauth_grants::revoke_for_user` and `revoke_for_client`). A person's own password change revokes no grant, as it revokes no
  personal token: the rule is parity with personal tokens. Test:
  `deactivating_a_person_or_resetting_their_password_revokes_their_grants` (the same test shows that a client's deactivation leaves the staff grants
  alone, since a grant belongs to staff).
- **Revocation endpoint (RFC 7009).** The form must carry `token`; a missing or repeated `token` is `invalid_request`, status 400. Every
  well-formed request answers 200 with an empty body and `Cache-Control: no-store`, whether the token is known or not. A `client_id` in the form
  that is not the grant's client changes nothing and still answers 200. A known token revokes its grant, and so every token of it. The milestone's
  table says "always 200"; a request without `token` is malformed (RFC 7009, 2.1), so it is refused. Test: `revoke_ends_the_grant_and_answers_ok_whatever_the_token_is`.
- **Grants API.** `GET /api/v1/oauth/grants` answers `{items, total}`: the caller's live grants (not revoked, not past their end), newest first,
  with `limit` and `offset` as every list takes them. An item has `id`, `client_host`, `client_name` (self-asserted), `scopes`, `created_at`,
  `last_used_at` and `expires_at`. `DELETE /api/v1/oauth/grants/{id}` revokes one of the caller's grants and answers 204; another person's grant
  and an unknown id are `not_found`, and a grant already revoked answers 204 again. Both routes need a staff session: a personal token is
  `forbidden`, an OAuth token is `unauthorized`, a client user is `forbidden`. Test: `the_grants_list_shows_the_callers_grants_and_disconnect_ends_one`.
  The types `OAuthGrantDto` and `OAuthGrantList` are generated into `app/src/types/api`.
- **No activity rows** for a revocation, a disconnect or a rotation, as M5-A wrote none for a consent: the grants list is the record of what is
  connected, and a deactivation already writes `user.deactivated`.
- **`last_used_at`** moves at each issue of tokens, and on the MCP endpoint at most once a minute, as a personal token's does.
- **Storage.** Only the SHA-256 of a token is stored (`oauth_tokens.token_hash`). Test: `tokens_are_stored_only_as_their_hashes`.
- **Limits.** The 20-grant and 1,000-request limits are M5-A's. A disconnect frees a grant for the next approval, because the limit counts live
  grants.
- **Body size.** The token endpoint reads a body up to the server's general limit (2 MiB). A larger body gets the general `payload_too_large`
  envelope, not the RFC 6749 form. A token request is a few hundred bytes.
- **Checks.** `scripts/gate.sh server` is the gate of this part (see the report of the part). Unit tests: `oauth::tests::two_byte_strings_are_equal_only_when_every_byte_is`,
  `domain::oauth_tokens::tests::*`, `actor::tests::an_oauth_caller_has_no_session_either`.
- **Open issues.** (1) The OAuth section of the `mcp` gate part and the e2e flows are M5-D. (2) No real client has connected (the human step).
  (3) An access token stays valid for its hour after its refresh token is replaced, unless its grant is revoked. (4) The token endpoint has no
  rate limit of its own: the milestone names none, and the fetch limits of M5-A protect the metadata fetches only.

### M5-C (consent page, Connect Claude, Connected applications)

Taken where this part was silent. The committed tests are the unit tests of `lib/auth/return-path`, `lib/oauth/consent`
and `lib/oauth/address` (`scripts/gate.sh app`). The browser flows of this part were checked with a scratch browser run
against a server with a pinned client, outside the repository (listed in the last item). Their committed e2e versions are
M5-D's: they need a pinned client in the e2e server, and `scripts/e2e.sh` is M5-D's file.

- **Routes.** `/oauth/consent/` is in the `(auth)` group: it shares the sign-in frame and needs no session. `/settings/connect-claude/`
  and `/settings/connected-applications/` are staff pages; a client user who opens one goes to the profile, and the settings nav
  shows the three entries (Personal tokens, Claude, Connected applications) to staff only. The nav label is "Claude", because the
  personal-token card keeps its M2 title "Conectar Claude" (the M2 e2e test looks for that exact text on the tokens page).
- **Sign-in return.** `/login/?next=<path>`. The path is taken only when `appPathOf` accepts it: a leading slash, no `//`, no
  backslash, no control character, and the same origin after resolution. Otherwise the sign-in goes to the home page of the
  person's kind, as before. A signed-out visitor sees why they sign in, and a sign-in link whose `next` is the request's consent
  address. No request is read before the sign-in, because the API answers only a staff session. Test: `lib/auth/return-path.test.ts`;
  the browser run sent a foreign `next` (`https://…`, `//…`, `/\…`) and the staff member landed on the dashboard.
- **Request id.** A value that is not 16 to 128 base64url characters shows "no longer available" with no call. The server's 43
  characters pass.
- **What the page shows.** The client's host is the main fact, set large. The name the application gave is text with a "Not
  verified" badge, or "It gave no name". The answer's host is shown, and for a loopback address the page says "This computer"
  with the host. The access is in plain words: `mcp` as "Read and change projects, tasks, time and tickets, as you", and
  `offline_access` as "Stay connected until you disconnect it". The signed-in account and the expiry time close the facts.
  Every text the client wrote is rendered as React text only.
- **Decisions.** The buttons exist only once the request has loaded. A press starts one answer, held in a ref so that two
  presses in the same tick cannot both start; a second press before that answer ends does nothing. After an answer that was sent,
  or once the request is gone (`not_found`, or its `expires_at` passed by the page's own clock, read every five seconds), no press
  is taken. A refusal for the limit of 20 applications (`conflict`) leaves the request pending on the server, so the page shows
  the sentence that says where to disconnect one, and the buttons come back for a second approval. Any other failure shows its
  sentence and the buttons come back.
- **The answer.** The browser goes to the `redirect_to` the server answered, as sent, and only when it is an `http` or `https`
  address (`answerAddressOf`). The sent state also shows that address as a link, in case the browser stays on the page.
- **A client user** gets no request and no button: "Only the team can connect Claude", with a link to the home page of the client.
- **The MCP address** is the `resource` of the server's protected-resource metadata (RFC 9728, M5-A), read anonymously, so the
  page shows what the server publishes and Claude must receive. If the metadata cannot be read, the page shows an error and no
  address, so it never shows a guess. No new API field was added.
- **The notice of a non-public address** is decided by the spelling of the address, not by a lookup: a browser cannot resolve a
  name. The notice shows unless the address is `https`, has a dotted name that is no IP literal, and does not end in a local
  suffix (`localhost`, `local`, `internal`, `lan`, `home.arpa`, `test`, `example`, `invalid`). It is a warning only; the server checks
  every outside call itself (`public_address`). Test: `lib/oauth/consent.test.ts`.
- **The commands** are the ones the local Claude Code (2.1.321) lists in its help: `claude mcp add --transport http taskel
  <address>`, with no header, and `claude mcp login taskel` ("Authenticate with an MCP server (HTTP, SSE, or claude.ai
  connector)"). The `/mcp` menu of Claude Code is named as the other way in. The claude.ai and Claude Desktop steps say "a custom
  connector with the address above" and name no menus, because menus change. The Team and Enterprise note is the one the research
  file records.
- **Connected applications** lists `GET /api/v1/oauth/grants?limit=200`: the host first, the name marked as not verified, the access
  sentences, the connected, last-used (or "not used yet") and expiry times. Disconnect asks first (`ConfirmAction`) and says that the
  access and the tokens stop at once; the list is read again afterwards. The page states the limit of 20 (`MAX_CONNECTED_APPLICATIONS`
  is a copy of the server's constant, used for text only).
- **Checks.** `scripts/gate.sh app` PASS (typecheck, lint, format, `app-test` with 105 node tests, build). `scripts/gate.sh e2e` PASS:
  the 97 browser tests of the suite, none of them new, in 340.1 s (the tokens page keeps its "Conectar Claude" card, and the
  sign-in page keeps its behaviour without a `next`). The scratch browser run
  PASSED on a server with a pinned client: sign-in return to the same request; the host, the name marked as not verified, the
  loopback note, the access sentences and the account; one approval request for a double press, and the callback with `code`,
  `state` and `iss`; the grant listed under Connected applications; the Connect Claude page with the exact MCP address and both
  commands; a denial with `access_denied` and `state`, and no grant; disconnect; the gone state of a decided, an unknown and a
  missing request; a client user with no button, and the new settings sent to the profile; no sideways scroll at 390 px on the
  consent page and the two settings pages. The screenshots were read, and so were the English screens of the consent page, the connected applications and Connect Claude. The only console errors were the 404 answers of the gone
  requests, which the page handles.
- **Open issues.** (1) The committed e2e flows of M5 are M5-D's. (2) The real-client check (Claude Code, claude.ai) is the human
  step; the commands above are the local Claude Code's own. (3) The English texts were checked by the key parity test and by a
  scratch browser run of the consent page, the connected applications and Connect Claude, outside the repository.

### M5-D (the OAuth section of the `mcp` gate part, the e2e flows)

Taken where this part was silent. Run by `scripts/gate.sh mcp` (step `mcp-oauth`) and `scripts/gate.sh e2e`.

- **The pinned client.** `scripts/fixtures/oauth-clients.json` pins one client, `https://gate-client.example/taskel/client.json`, named
  "Gate test client", whose document registers `http://localhost/callback` (no port). The host is `.example` (RFC 2606), so no real
  client's metadata address is used. The server of `scripts/mcp.sh` and the server of `scripts/e2e.sh` both start with
  `TASKEL_OAUTH_CLIENTS_FILE` pointing at it, so no step fetches a document from the network.
- **The gate's OAuth section** is a mode of `scripts/mcp.sh` (`oauth`), run as its own step of the `mcp` part. It starts a throwaway
  server as the Inspector mode does. Then `scripts/mcp-oauth-check.py` (standard library only, run with `-I`) acts as Claude's client with
  plain HTTP: the 401 challenge in both forms; the metadata documents, compared field by field with the fields of their standards (RFC
  9728 and RFC 8414, with no `registration_endpoint`); an authorization request with PKCE S256, `resource` and `mcp offline_access`,
  answered with a 302 to the consent page; an unlisted redirect address, answered with a plain 400 page and no redirect; the approval
  by a session of the seeded member (`POST /api/v1/auth/login` with the password of `TASKEL_SEED_PASSWORD`, which is never printed); the
  code exchange, with `Cache-Control: no-store`, `expires_in` 3600 and the two token prefixes; `tools/list` and `get_me` with the
  access token; a refresh that rotates the refresh token and keeps the first access token until its hour ends; and the retired refresh
  token, which is refused and revokes the grant, so both access tokens then answer 401 on `/mcp`. Afterwards `scripts/mcp.sh` reads the
  call log: at least two `get_me` rows of the member with `client_label` `gate-client.example`.
- **The client's port.** The gate's client sends `http://localhost:47123/callback`, and the suite's client `http://localhost:47124/callback`.
  The server ignores the port of a loopback redirect, so the address registered without a port matches, and the token exchange sends
  the same address again.
- **The e2e flows** are `app/e2e/oauth.spec.ts` (eight tests), with the helpers of `app/e2e/support/oauth.ts`. The test plays the
  client: it starts the request with `request.get('/oauth/authorize', { maxRedirects: 0 })`, catches the browser's navigation to the
  loopback callback with `page.route` (the callback is never served; the page gets a short text in its place), and exchanges the code
  itself. The tests cover: a signed-out visitor who signs in and comes back to the same request; the host, the name marked as not
  verified, the loopback note, the access sentences and the account on the consent page, with Approve sending `code`, `state` and `iss`;
  Deny sending `access_denied` and `state`, after which the request is gone; a client user who gets no Approve; an approved application
  that acts as the staff member, is listed under Connected applications, and whose Disconnect ends its tokens on `/mcp` at once; the
  Connect Claude page with the address and both commands; a request that runs out (the page's own clock moves eleven minutes on, with
  `page.clock.fastForward`); and the consent page and Connect Claude in English.
- **The English check** uses an account of its own, created through the API, and chooses English in the user menu. The language saved on
  the profile applies on every device (`auth-provider`), so a device setting alone would be overwritten at sign-in.
- **Screenshots** are `70` to `83`. Each new screen is saved on a wide and on a narrow screen: the consent page signed out, signed in,
  for a client user and for an expired request; Connect Claude; and Connected applications. The two English screens are saved as well.
- **Fixes found by reading the screenshots.** (a) On a phone the Connected applications table was wider than its card and cut off the
  Disconnect button; the page itself did not scroll, so the check of the suite did not see it. The table now stacks below the medium
  width, as the administration's connections table does: each cell is a block named by its column. Both tables use the one class of
  `components/common/stacked-cell.ts`; the connections table's classes are unchanged. (b) The consent page of a request that had run out
  still said "caduca a las …" and advised "deny it" when it could no longer be answered. It now says "caducó a las …" (the new key
  `oauth.consent.expired`), and once a request is gone it shows neither the expiry line nor the advice. The expired-request test checks both.
- **Server.** The flows passed on the server as M5-A and M5-B left it, so no server code changed in this part. The failures met while the
  tests were written were in the tests (the browser stays on the callback page after the redirect, and the profile language decides the
  interface language), and they were fixed in the tests.
- **Checklist (`docs/research/mcp-claude-connectors.md`).** Item 1 (the 401 header in both forms): the gate and the server tests. Item 2
  (protected-resource metadata): the gate. Item 3 (authorization-server metadata): the gate, with the exact fields. Item 4 (CIMD with
  `none`): the gate checks `client_id_metadata_document_supported` and `token_endpoint_auth_methods_supported`. Item 5 (the client id
  equals the document's `client_id`, the host shown on the consent page): the gate and the server tests. Item 6 (loopback redirects with the
  port ignored): the gate and the suite. Item 7 (PKCE S256, form-encoded token requests, RFC 6749 errors): the gate and the server tests.
  Item 8 (refresh rotation): the gate and the server tests. Item 9 (answers within 10 s, discovery cached about five minutes): the fetch
  limits and the cache are unit tests of M5-A; the gate does not time a request. Item 10 (a 403 with `insufficient_scope`): the server does
  not send that answer, because `mcp` is always granted and no tool needs another scope; there is nothing to test, and no code was added.
- **Open issues.** (1) The real-client check of Claude Code (best effort, not a gate) was not run in this part. (2) Item 10 of the
  checklist applies only once a tool needs a scope that a grant can lack. (3) The browser flows use a pinned client; a sign-in through
  claude.ai remains the human step of M5.

### M5-E (verification of the whole milestone, by its verifier)

Taken after every part was committed. The gates ran on the final tree; each fix names the test that fails without it.

- **Gates.** `scripts/gate.sh all`, `e2e`, `mcp`, `audit` and `desktop` PASS (`e2e`: 105 browser tests, the eight OAuth ones among them). `server` PASS again after the fixes below (421 unit and 470 integration tests). `mcp-claude` PASS once: with the Claude CLI (2.1.321) a task was created and logged through MCP, a reply was drafted and no client saw it, and a report tool was called. As designed, that gate runs with the owner's Claude CLI sign-in and writes the owner's Claude configuration.
- **Sign-in return (M5-C): it could leave the app.** `appPathOf` refused `//host` but accepted `/.//host`, which the URL parser resolves to `//host`, a protocol-relative address that the spec says is ignored. The resolved path is checked as well now. Test: `a path that only resolves to another site is refused, as a dot segment can write it` (`app/src/lib/auth/return-path.test.ts`); before the change `appPathOf("/.//evil.example")` returned `//evil.example`. Not checked in a browser.
- **Null optional fields (M5-A).** The M5-A decision says a `null` counts as absent, and `client_name` did, but `token_endpoint_auth_method` and `grant_types` refused it. Both count it as absent now. Test: `a_null_optional_field_counts_as_absent` (`server/src/domain/oauth_clients.rs`).
- **Checklist item 10 had no test (M5-D).** The only 403 that an OAuth token can get on `/mcp` is `forbidden`, for the token of a client account. The normal flows cannot make such a grant, so the test makes a staff person a client user with a direct write, and pins that the answer carries no `WWW-Authenticate` challenge. Test: `a_forbidden_answer_of_mcp_carries_no_scope_challenge` (`server/tests/api/oauth_flow.rs`).
- **The ten checklist items and their tests.** (1) `the_refusals_on_mcp_name_the_metadata_in_both_forms` and the `mcp-oauth` gate. (2) and (3) `the_metadata_documents_have_exactly_the_fields_of_their_standards`, which also asserts that no `registration_endpoint` is named. (4) the same test, for `client_id_metadata_document_supported` and `["none"]`. (5) `a_document_that_breaks_a_rule_is_refused`, `the_consent_request_shows_the_client_host_and_is_read_only`. (6) `a_loopback_redirect_matches_with_the_port_ignored_and_the_path_exact`, `a_loopback_redirect_matches_whatever_port_it_names_and_another_path_does_not`. (7) `pkce_refusals_keep_the_code_for_the_right_verifier`, `the_token_endpoint_takes_form_encoding_only_and_its_answers_are_no_store`, the `plain` refusal of `an_error_after_the_client_and_redirect_goes_back_with_the_error_state_and_iss`. (8) `a_refresh_token_is_replaced_and_a_retired_one_revokes_the_whole_grant`. (9) only partly: `a_good_document_stays_five_minutes_and_a_failure_one_minute` covers the caches; the five-second limit of the whole fetch is a constant that no test times. (10) `a_forbidden_answer_of_mcp_carries_no_scope_challenge`.
- **Checklist item 1 and the milestone disagree (not changed).** The checklist asks for `error="invalid_token"` and `error_description` on every 401 of `/mcp`. The milestone's table, and the code, name `error` only when a token was sent and is not valid, as RFC 6750, section 3.1 advises for a request without authentication information. The owner should pick one text and align the other.
- **Checklist item 3 and the milestone disagree (not changed).** The checklist lists `registration_endpoint` among the authorization-server fields, while the milestone and ROADMAP name none. Item 4 needs only `client_id_metadata_document_supported: true` and `"none"`, which the server publishes, so the server is complete as it is.
- **Real client, best effort.** Claude Code 2.1.321, run from its Claude Desktop build with a scratch `HOME` and `CLAUDE_CONFIG_DIR`, a `BROWSER` program that only records the address, and a server on a loopback port with the real metadata fetcher and a throwaway database. The server log shows the statuses of the requests (the challenge itself is checked by the server tests): `POST /mcp` without a token, 401; `GET /.well-known/oauth-protected-resource/mcp`, 200; `GET /.well-known/oauth-authorization-server`, 200. It sent no `POST /oauth/register` and no `GET /oauth/authorize`, so it named no `client_id` and no `redirect_uri`. `claude mcp login taskel` stopped with "stdin isn't a terminal, so authentication can't be completed here. Re-run in an interactive terminal — e.g. `ssh -t` — and paste the redirect URL when prompted." (exit 1); `claude mcp list` then showed "Needs authentication". This is the acceptable stop of the brief: the sign-in needs an interactive terminal.
- **Checked and kept.** The address filter refuses every range of the milestone's list, IPv4-mapped forms included. It does not refuse 198.18.0.0/15 (benchmarking), 192.0.0.0/24 (IETF assignments) or 240.0.0.0/4 (reserved), which the milestone does not list. An expired refresh token that is retired and still stored revokes its grant when presented, where the M5-B note says it is only refused; both refuse it, and the note is imprecise.
- **Open issues.** (1) The real-client sign-in is still unverified: it needs an interactive terminal (the owner's step). (2) The sign-in return fix is not checked in a browser. (3) The reserved and benchmarking ranges above are left to a decision before a public deployment.

### M5 reviews (two read-only reviews of the whole milestone, and their fixes)

A security review and an adversarial review of M5 reported nine findings. Each was checked against the code. Eight were real and are
fixed (findings 1 to 8). The ninth is a conflict between two texts of this milestone and is not changed: the owner must pick one.
Each fix has a test that fails without it: the fix was taken out again, in turn, and the named tests were run (see "Checks").
Migration `0010_oauth_review.sql` is forward-only and adds the column of the consent binding and an index for the requests of a client.

- **Finding 1 (BLOCKER), the quadratic check of repeated names.** `repeated_name` compared every pair with every later one. It is one
  pass with a set now. The HTTP adapter refuses a form or query with more than 100 parameters before it parses it (`MAX_PARAMETERS`,
  `too_many_pairs`): `invalid_request` for `/oauth/token` and `/oauth/revoke`, and a plain page for `/oauth/authorize`. Tests:
  `a_request_with_very_many_parameters_is_refused_at_once` (200,000 distinct names in a 1.2 MB form, refused within five seconds; a query
  of 10,000 names gets a page and no redirect) and the unit test `a_repeated_name_is_found_in_one_pass_over_a_long_form`.
- **Finding 2 (BLOCKER), the consent is bound to the browser that started it.** `GET /oauth/authorize` sets the binding cookie
  `qd_oauth_request` (random, 256 bits; `HttpOnly`, `SameSite=Lax`, `Max-Age=600`, `Path=/api/v1/oauth/requests`, and `Secure` when
  `TASKEL_PUBLIC_URL` is https). The server keeps the SHA-256 of the value in `oauth_requests.binding_hash`. The consent GET, approve and deny
  answer `not_found` without the cookie of their request; a client user and a personal token are still `forbidden` first. Consequence:
  approval works where the consent page and the API share an origin (production, where the server serves the web app and `TASKEL_WEB_URL` is
  its origin, and the e2e suite). A split development setup (`pnpm dev:app` on port 3000 with the server on 8787) cannot approve: the
  browser sends no cookie to another origin, and CORS allows no credentials. The gate's `mcp-oauth` check now also proves that a decision
  without the cookie is `not_found`. Tests: `a_consent_request_is_bound_to_the_browser_that_started_it`; the e2e flows start their
  requests with the page's own request context (`startAuthorization(page)`, so the cookie belongs to the page's browser). Not covered: a
  victim who opens the `/oauth/authorize` address itself starts the flow in their own browser, and then only the consent screen, which shows
  the client's host, protects them. That is inherent in client metadata documents.
- **Finding 3 (SHOULD), shared limits.** One client_id may hold 50 undecided requests (`MAX_PENDING_PER_CLIENT`; the 1,000 of the server stay
  the backstop). Fetches start at most five a minute per host (`MAX_FETCH_STARTS_PER_HOST_PER_MINUTE`; the 30 of the registry stay the
  backstop). The per-host budget already bounds what a failing host can cost, so no separate failure cache per host was added. The limit of
  50 is high enough for many people to connect Claude Code at once: they all share its one client_id. Tests:
  `one_client_cannot_fill_the_pending_requests_of_the_others` and the unit test `the_fetch_starts_are_limited_per_host_too`.
- **Finding 4 (SHOULD), connections and requests.** Each client_id may send 60 requests a minute to `/oauth/authorize`, `/oauth/token` and
  `/oauth/revoke` (`CLIENT_REQUESTS_PER_MINUTE`), counted before any transaction starts. Over the limit, `/oauth/authorize` redirects with
  `temporarily_unavailable` (the client and its redirect are valid by then), and the token and revocation endpoints answer 429 with
  `Retry-After` and `temporarily_unavailable`; RFC 6749 lists no such answer for the token endpoint, so this is a decision. The OAuth
  endpoints take their connections from a pool of their own (`AppState::oauth_db`, four connections, `connect_oauth`), so a flood of them
  cannot starve `/api/v1` or `/mcp`. The advisory lock that counts the pending requests is taken after the sweep, not before it. Not done: a
  limit per source address. The server does not read the peer address, and behind a reverse proxy every request would share one source.
  Tests: `a_client_that_asks_too_often_is_refused_before_a_request_is_stored` and
  `a_client_that_asks_the_token_endpoint_too_often_is_answered_429`. The pool has no deterministic test; its size is a constant.
- **Finding 5 (BLOCKER), used codes.** The sweep deleted used codes too, so a replay after 60 seconds found no row, and the grant lived on.
  Now the sweep deletes only expired codes that were never used. A used code stays while its grant lives, and goes when the grant ends
  (expired or revoked). Test: `a_used_code_is_kept_while_its_grant_lives_so_its_replay_revokes_the_grant`, beside the test of the second use.
- **Finding 6 (SHOULD), retired refresh tokens.** `issue()` deleted every expired token of the grant, retired refresh tokens included. Now
  it deletes only expired tokens that are not retired, and the sweep removes the tokens of an ended grant. A retired refresh token therefore
  stays until its grant ends, and its reuse still revokes the grant. This corrects the rationale and the "consequence" sentence of the M5-B
  lifetimes above. Test: `a_retired_refresh_token_is_kept_until_its_grant_ends_so_its_reuse_revokes_it`.
- **Finding 7 (SHOULD), the consent wording.** The offline_access sentence now says "Stay connected for up to 90 days, then approve
  again." (Spanish: "Seguir conectada hasta 90 días; después, vuelve a aprobarla."). A grant ends 90 days after its consent; its refresh
  token lasts 30 days and is replaced at every use. The App section above says the same. The English e2e check reads the new sentence.
- **Finding 8 (SHOULD), grants that cannot work any more.** Each item of `GET /api/v1/oauth/grants` has `connected`: true while one of its
  tokens is unretired and unexpired (an access token of an hour, or a refresh token). A grant without one still counts in `total` and
  toward the limit of 20, and the Connected applications page marks it as needing approval again, with its Disconnect. Without
  `offline_access` a grant needs approval again an hour after its consent, because no refresh token is issued; that is the server's real
  state. The generated type `OAuthGrantDto` has the field. Test: `a_grant_without_a_working_token_is_listed_as_needing_approval`.
- **Finding 9 (SHOULD), the challenge of a 401 without a token. Not changed: the owner must choose.** The checklist (item 1) asks for
  `error="invalid_token"` and `error_description` on every 401 of `/mcp`. The M5-B decision and RFC 6750, section 3.1 (no error code for a
  request without authentication information) give the no-token form without `error`, and SPEC section 3 states that form. Real Claude
  Code 2.1.321 still fetched the metadata with it (M5-E). The owner picks one text; the other is then aligned (the server, the tests
  `the_refusals_on_mcp_name_the_metadata_in_both_forms`, the `mcp-oauth` gate check, and the checklist or the SPEC). Decided in M7-0S
  (item 6): the RFC 6750 form, which the server already sent; the checklist of `docs/research/mcp-claude-connectors.md` now says so
  (see `M7-closing.md`, Decisions).

Decisions taken where the findings were silent:

- The binding cookie's name, path and lifetime are as above; the value is 43 base64url characters, and only its SHA-256 is stored. A request
  stored before the migration has no binding and can no longer be decided (it expires within ten minutes).
- Limits: 50 pending per client_id, 60 requests a minute per client_id, five fetch starts a minute per host, four connections for the OAuth
  pool, at most 100 parameters a request. No limit per source address (see finding 4).
- The pending count of the server is still taken under the advisory lock; the lock now comes after the sweep.

Checks: `scripts/gate.sh server` (fmt, clippy with `-D warnings`, the server tests at four threads, the stand-in tests, the generated types),
`scripts/gate.sh app`, `scripts/gate.sh e2e`, `scripts/gate.sh mcp` (the OAuth section runs `scripts/mcp-oauth-check.py` with the binding
cookie). The fixes were checked by taking each one out again, and running the tests it names:
- Finding 1: the quadratic check, with the unit test that bounds its time (one second for 20,000 names): the test fails (the check took
  about three seconds). The quadratic check alone passed the earlier version of that test, which had no time bound, after 324 seconds.
- Finding 2: the binding check and the cookie check taken out together: `a_consent_request_is_bound_to_the_browser_that_started_it` fails.
  Each of the two alone still passes, because the other still refuses the request.
- Finding 3: the per-client pending cap, and the per-host fetch budget: `one_client_cannot_fill_the_pending_requests_of_the_others` and
  `the_fetch_starts_are_limited_per_host_too` fail.
- Finding 4: the per-client request limit on `/oauth/authorize`, and on `/oauth/token` and `/oauth/revoke`: their two tests fail.
- Finding 5: the sweep that deletes used codes: `a_used_code_is_kept_while_its_grant_lives_so_its_replay_revokes_the_grant` fails.
- Finding 6: the sweep that deletes retired tokens: `a_retired_refresh_token_is_kept_until_its_grant_ends_so_its_reuse_revokes_it` fails.
- Finding 8: `connected` taken as always true: `a_grant_without_a_working_token_is_listed_as_needing_approval` fails.
- Finding 7 is wording: the English e2e check reads the new sentence. The separate pool of finding 4 has no deterministic test.
Gates on the final tree: `scripts/gate.sh all` PASS (server: fmt, clippy with warnings denied, 424 unit and 478 integration tests at four
threads, the stand-in's 11 tests, the generated types; app: typecheck, lint, format, 106 node tests, build). `scripts/gate.sh e2e` PASS:
105 browser tests. A first run had one failure, in the Spanish consent sentence of the e2e assertion (the wording had changed and the
assertion still had the old one); the assertion was corrected and the run passed. `scripts/gate.sh mcp` PASS: the Inspector check, and the
OAuth section, which now sends the binding cookie and checks that a decision without it is `not_found`.

### M5 reviews of the fixes (a read-only review of the first fixes, findings 1 to 7)

A read-only review of the fixes of the two reviews above reported seven findings. Each was checked against the code. All seven are real
and are fixed. Each fix has a test that fails without it: each fix was taken out again, in turn, and the named tests were run. Migration
`0011_oauth_sources.sql` is forward-only: it adds the hash of the source of each request, and two indexes for the undecided requests (by
client and source, by host). It supersedes the cookie name and path of the first round's finding 2, the 429 body of its finding 4, and
the fetch budget of its finding 3, which now counts per registrable domain (`MAX_FETCH_STARTS_PER_DOMAIN_PER_MINUTE`, was per host).

- **Finding 1 (BLOCKER), one client_id shared by all users.** The counts of a client_id now have a share per source
  (`oauth::limits::RequestLimits`). A source is the address of the connection (IPv4 as it is, IPv6 as its /64, `oauth::source_key`); a
  connection from a loopback address is a reverse proxy on this machine, and its source is the last address that its `X-Forwarded-For`
  header names. The header of any other connection is not read, so a client cannot choose its source. A source has 20 requests a minute to
  each client_id (`SOURCE_REQUESTS_PER_MINUTE`), counted before the client's own 60, so a refused request counts for the client nothing; and
  10 undecided requests to each client_id (`MAX_PENDING_PER_SOURCE`, counted from the hash of the source, `source_hash`). The client's 60 and
  50 stay as the backstop. Tests: `a_second_source_connects_while_the_first_is_limited`,
  `one_source_cannot_fill_the_pending_requests_of_a_client`,
  `behind_a_loopback_proxy_the_forwarded_address_is_the_source_and_a_client_cannot_choose_one`, the unit tests
  `a_source_is_the_connection_address_and_an_ipv6_one_is_its_network` and `a_forwarded_address_counts_only_from_a_loopback_connection`, and
  `a_source_has_its_share_of_a_client_and_a_refused_request_counts_for_nothing` (`oauth::limits`).
  **Open (the owner's step):** the server binds 127.0.0.1, so in a deployment the reverse proxy in front of it must set `X-Forwarded-For`
  (the last entry is trusted only from a loopback connection). A client can still spread its requests over many sources (many IPv4
  addresses, many /64 networks) or over many client_ids, each of which needs a document and a fetch; the client's and the server's caps
  remain the backstop.
- **Finding 2 (SHOULD), fetches and pending requests.** Three parts. (a) A fetch that a limit refuses serves the client's last good document
  for up to an hour after it expired (`STALE_DOCUMENT_MINUTES`), so a legitimate client keeps its connection while the budget is spent.
  (b) The fetch budget of five a minute counts per registrable domain (`registrable_domain`: the last two labels of the host; the rule has no
  public-suffix list, so a two-label public suffix such as `co.uk` shares one budget: a coarser limit, never a weaker one), not per name.
  (c) A host has at most 200 undecided requests (`MAX_PENDING_PER_HOST`, from the stored `client_host`). A full cache drops a failure before a
  good document, so a flood of unknown clients cannot push out the last good document. Tests:
  `a_refused_refetch_serves_the_last_good_document_for_a_while`, `the_fetch_starts_are_limited_per_registrable_domain_too`,
  `a_registrable_domain_is_the_last_two_labels_of_a_name`, `a_flood_of_failures_does_not_push_out_a_good_document` (unit, `oauth::clients`),
  and `one_host_cannot_fill_the_pending_requests_of_all_its_clients`.
- **Finding 3 (SHOULD), the binding cookie.** On https the cookie is `__Host-qd_oauth_request`, with `Path=/`, `Secure`, `HttpOnly`,
  `SameSite=Lax`, `Max-Age=600` and no `Domain`: a browser keeps it only so, and no sibling host can set a cookie of that name for this one.
  On plain http the prefix cannot be used (its rules need `Secure`), so the cookie keeps its name and its path; the scheme of `TASKEL_PUBLIC_URL`
  chooses the name, and the consent endpoints read that name only. When the browser sends two cookies of the name, neither is trusted: the
  request is `not_found` (`binding_of`). Tests: `a_consent_request_is_bound_to_the_browser_that_started_it` (the attributes, the prefix, no
  `Domain`), `two_binding_cookies_of_one_name_bind_nothing` (the attacker's binding first and second, and the plain name), and
  `on_plain_http_the_binding_cookie_has_its_own_name_and_path`. The gate's `mcp-oauth` check runs on plain http and reads the plain name.
- **Finding 4 (SHOULD), keys and the full table.** A revocation that names a client_id checks it first, so a key of the limits is always a
  client identifier of at most 2,048 characters (an invalid one is `invalid_client`, 400, and counted nowhere), and each key is the normalised
  client_id, so two spellings of one address share one count. The limits remember 4,096 keys of client ids and 4,096 of sources; a full table
  gives its least recently used key to a new one (`LoginLimiter::evicting_least_recent`) instead of refusing every new client for a minute. The
  login limiter does not evict: its counted address must not be reset by a flood. The pool of four connections of the OAuth endpoints still
  bounds the damage of a flood to those endpoints, not to `/api/v1` or `/mcp`. **Not done:** a flood that varies the client_id over valid https
  URLs gets a new key for each spelling, so only the pool bounds it; a budget for all OAuth requests together would close it, and that is a
  decision for the owner. Tests: `a_revocation_that_names_an_invalid_client_is_refused_before_it_is_counted`,
  `a_full_table_of_client_ids_does_not_refuse_a_new_one` and `two_spellings_of_one_client_id_share_one_count` (unit, `oauth::limits`), and
  `a_full_evicting_table_forgets_its_least_recent_key_for_a_new_one` (unit, `auth::limiter`).
- **Finding 5 (SHOULD), revocation without a client_id.** Counted for its source alone (the key `source|`), 20 a minute, as finding 1 says for a
  source. Test: `a_revocation_is_limited_per_client_and_per_source_and_so_is_one_without_a_client` (the 61st revocation of a client is 429 with
  `Retry-After`, and the 21st revocation without a client, from one source, is too).
- **Finding 6 (SHOULD), the RFC code of the 429.** The 429 of the token and revocation endpoints carries `invalid_request`, with `Retry-After`:
  RFC 6749, section 5.2 names no code for a limit, and the checklist (item 7) asks for the RFC codes. `temporarily_unavailable` remains on
  `/oauth/authorize`, where RFC 6749, section 4.1.2.1 names it (a redirect). The first round's decision (`temporarily_unavailable` on the
  token endpoint, finding 4) is superseded. Test: `a_client_that_asks_the_token_endpoint_too_often_is_answered_429` (the body).
- **Finding 7 (SHOULD), the parameter limit has tests that fail without it.** A request of 101 parameters (100 separators, more than the 100 a
  request may carry) is refused before it is read: on `/oauth/token` and `/oauth/revoke` as `invalid_request` with the description `The
  request has too many parameters.`, and the code or the token is not used. A request of 100 parameters is accepted. On `/oauth/authorize` the
  answer is a plain page with that reason (`PageError::TooManyParameters`, in both languages), never a redirect, because nothing is parsed.
  Tests: `a_request_of_one_hundred_and_one_parameters_is_refused_before_it_is_read`,
  `a_request_with_one_hundred_and_one_parameters_is_a_page_that_says_so`. The 200,000-name form stays as the time bound of finding 1 of the
  first round.

Decisions taken where the findings were silent:

- Limits: 20 requests a minute per source of a client_id (under the client's 60), 10 undecided requests per source of a client_id (under its
  50), 200 per host; a stale good document for an hour after its expiry; the registrable domain is the last two labels of the host.
- The source: a loopback connection's `X-Forwarded-For` is read from its last entry only; an IPv6 source is its /64; a request without a
  connection address counts as `unknown` (the tests, which inject the address with `ConnectInfo`). `serve` records the connection addresses.
- The source of a consent request is kept only as its SHA-256 (`source_hash`), as the request and the binding are; a request stored before the
  migration has none, expires within ten minutes, and counts for the client and the host only.
- A revocation with an invalid client_id is `invalid_client` (400); a revocation without one is counted for its source.

Checks, on the final tree: `scripts/gate.sh all` PASS (server: fmt, clippy with warnings denied, 434 unit tests and 488 integration tests
at four threads, the stand-in's tests, the generated types; app: typecheck, lint, format, 106 node tests, build). `scripts/gate.sh e2e` PASS:
105 browser tests, the eight OAuth ones among them. `scripts/gate.sh mcp` PASS: the Inspector check, and the OAuth section against the pinned
client, which now checks the plain binding cookie of its http server. The fixes were checked by taking each one out in turn and running the
tests that name it: the source share, the source's pending share, the stale document, the registrable-domain budget, the per-host pending
cap, the cookie name, the two-cookie refusal, the client_id check of a revocation, the revocation without a client, the eviction of the
client table, the RFC code of the 429, and the two parameter limits. Each named test failed without its fix, and all passed with them.
