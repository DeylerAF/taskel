# Roadmap and standing decisions

Milestones and the decisions already taken for the ones not yet specified. Each milestone gets its own file in this
folder when it starts; that file must honour the decisions listed here. The decisions come from the approved plan
and from an adversarial review of it (2026-11-13).

| # | Milestone | Status |
|---|---|---|
| M0 | Skeleton: server, web app, desktop shell, gate | done |
| M1 | Identity and organisations | done (`M1-identity.md`) |
| M2 | Projects, tasks, time tracking, first MCP tools (personal token) | done (`M2-work-and-mcp.md`) |
| M3 | Tickets and the client portal, MCP ticket tools | done (`M3-tickets.md`) |
| M4 | Dashboard and reports, MCP report tools and prompts | done (`M4-dashboard.md`) |
| M5 | OAuth 2.1 authorization server for Claude connectors | done (`M5-oauth.md`); proven by the gates and, on 2026-11-15, by the owner with Claude Code against a local server: `claude mcp login` used the client metadata document of claude.ai (no dynamic registration), PKCE and a loopback redirect, and `claude mcp list` reports the server as connected. Claude Code waits about five minutes for the approval. On 2026-11-16, against the public installation, Claude Code and claude.ai connected through OAuth (claude.ai with its client metadata document `https://claude.ai/oauth/mcp-oauth-client-metadata`, `docs/research/mcp-claude-connectors.md`, Live check) |
| M6 | Model settings (administration panel, provider keys) and the ticket assistant | done (`M6-assistant.md`). Run against a real provider for the first time on 2026-11-15, by hand in a local trial with the owner's Meta key and invented text: `muse-spark-1.3-contributor` filled the form in a two-message conversation and the ticket was created with `source = assistant` (`docs/research/meta-model-api.md`, Live check). The Anthropic profile and Meta's Standard models are still proven against the stand-in only, and `scripts/assistant-live.sh` was not run (it reads the development database, and the key is in the trial's) |
| M7 | Desktop polish, demo data, packaging, demo script | done (`M7-closing.md`): every gate part passes on the final tree (`all`, `e2e`, `mcp`, `audit`, `desktop`, `bundle`, `docker`, `demo`, and one `mcp-claude` run). Not proven on this machine: the system keyring and the tray on a real desktop, a file dropped from a file manager, and the Windows and macOS bundles on their systems. On 2026-11-16 the `desktop` workflow built every bundle on GitHub (unsigned; macOS for Apple silicon only), the `ci` workflow passes there, and the Linux `.deb`, repackaged for Arch Linux (`packaging/arch/PKGBUILD`), was installed on the owner's laptop and opened in the nested compositor against the test server |

The MVP is complete with M7. Since 2026-11-16 it runs at https://desk-test.example.com, the owner's test server (named
desk.example.com until the same afternoon, and filled with the demo company of `seed --demo` for a presentation), a Coolify
service behind a Cloudflare Tunnel (`docs/deploy.md`, "Coolify behind a Cloudflare Tunnel"), from the image that the `image` workflow
builds. What stays open is listed in the rows above and in the open issues of each milestone file: a tool call
from a claude.ai conversation (claude.ai connected on 2026-11-16), the Anthropic profile and Meta's Standard models against the real
providers, a copy of the backups off the host (daily local backups run since 2026-11-16; the owner chose to keep them
local for now), and the desktop checks that need a real desktop session.

**Order of work**: M4, then **M6**, then M5, then M7. The owner wants to manage provider keys and switch models
from the app to test the assistant (2026-11-14), and nothing in M6 depends on M5.

## M2 — tasks, time, MCP

- Time entries store `started_at` and `ended_at` in UTC plus a **frozen** `work_date` and the user's time zone at
  write time; reports group by `work_date`. One running timer per user (unique partial index on `ended_at is
  null`). Deleting a time entry is a soft delete (`deleted_at`).
- Projects have an optional `client_id`; a task may link to a ticket (M3).
- MCP: a middleware validates the bearer before the SDK and puts the `Actor` in the request extensions; a test
  proves a tool reads it. **Every MCP tool call is logged** (reads included) with tool name, caller and client
  label. Lists are capped and say when they truncate.
- The staff app gets an **activity page**, and task detail shows its activity, with a visible "via Claude" mark for
  `via = mcp`.
- Gate: MCP Inspector CLI, plus `claude -p --mcp-config … --strict-mcp-config --allowedTools <the tools used>`.

## M3 — tickets, portal

- **Client-visible ticket fields are named explicitly**: status, type, priority, title, description, the structured
  fields, public messages, attachments. Never time, task keys, internal notes, assignee workload or other clients.
- **Attachments**: multipart upload on its own route with its own size limit (10 MB); allowed types are PNG, JPEG,
  GIF, WebP, PDF and plain text, checked by content, never SVG or HTML; random storage names. Downloads require the
  bearer header (so a bare navigation cannot load them), and answer with `Content-Disposition: attachment`,
  `nosniff` and `Content-Security-Policy: sandbox; default-src 'none'`. The app shows images through authenticated
  fetch and blob URLs.
- **MCP and client text**: tool results put client-written text (ticket fields, message bodies, user names, file
  names) in clearly separate fields marked as external content. The MCP has **no `create_ticket`** and cannot edit
  client-visible free text; `update_ticket` changes only status, priority, type, project and assignee.
  `reply_to_ticket` always creates a **draft** that a staff member sends from the app (no direct-send switch).
  Ticket tools refuse clients whose `ai_enabled` is off. Tests include prompt-injection fixtures.
- Unread markers: a per-user "last read" on tickets so clients and staff see new replies.

## M4 — dashboard

- Ticket metrics rely on `first_response_at` and `resolved_at`, set in M3 when the status changes.

## M5 — OAuth

- **CIMD first**; dynamic registration only if a Claude client turns out to need it. The metadata fetch goes
  through an injectable fetcher (tests use a local one; production blocks private and loopback addresses).
- Scopes: `mcp` and `offline_access`. Refresh tokens rotate, and reuse of an old one revokes the whole family. (Amended in M7-0S,
  item 1: a retired refresh token that comes back within 30 seconds of its retirement is refreshed once more; `M7-closing.md`,
  Decisions.)
- The consent hop: `GET /oauth/authorize` validates and stores the request, then redirects to the app's consent
  page, which approves through the API with the user's session. Staff only.
- Negative tests: redirect mismatch, missing or wrong PKCE, code reuse, refresh reuse, SSRF targets, expired
  codes. Acceptance from claude.ai or Claude Desktop is a human step that needs a public HTTPS URL.

## M6 — assistant

- **Provider (owner's decision, 2026-11-14)**: there is no Anthropic key for now. The assistant speaks the
  Messages format to Meta's Model API or to Anthropic, chosen by configuration. Tests run on Meta's Contributor
  mode with invented data only, because Meta may train on that content; a model of a training tier needs an
  explicit switch and changes the notice the user sees. Details in `M6-assistant.md` and
  `docs/research/meta-model-api.md`.
- **Keys and models live in the app (owner's decision, 2026-11-14)**: an administrator adds provider keys and
  picks the assistant's model in Settings → Administration → AI models; nothing of it is in `.env`. Keys are
  encrypted at rest and write-only.
- The model has **one tool**, `update_ticket_draft`. The client's projects go into the first user message; similar
  tickets are found by a normal API call from the form (trigram similarity), not by the model.
- A turn is persisted only after `message_stop`. A stream that dies mid-turn is discarded; a stored `tool_use`
  always has its `tool_result`. The documented recovery for a thinking-block binding error (strip thinking blocks,
  retry once) is allowed.
- Limits in configuration: messages per user per hour, turns per conversation, tool iterations per message, and a
  global daily token budget that switches the assistant off when spent. `fallbacks` is sent only to models that
  accept it. Clients with `ai_enabled` off get the plain form.

## M7 — desktop and closing

- The desktop app keeps its token in the OS keyring through a Rust command, not in web storage.
- Tray icon with the timer; demo data (`seed --demo`); Linux bundle; CI workflow for Windows and macOS.
- Carried over from the M3 review:
  - The ticket screens were never checked in the desktop webview (WebKitGTK). File downloads there (the app saves
    a blob through an anchor with `download`), and paste and drop of files, must be proven by the desktop smoke, or
    replaced by a Tauri command that saves the file.
    **Open (M7 review, 2026-11-15)**: the native drop of files is not proven by the desktop smoke (the harness cannot
    drive a drag from a file manager). Owner decision needed, one of: prove the drop by hand on the owner's desktop and
    record the result here, or accept the web handlers as the proof and take the drop claim out of `M7-closing.md`.
  - The desktop CSP still allows inline scripts (`'unsafe-inline'` in `script-src`) and `connect-src https:`. Use
    the web app's hash list and narrow `connect-src` to the configured server origin.
  - A crash between writing an attachment file and committing its row leaves an orphan file. Sweep at server
    start: delete files under the attachments folder that have no row and are older than one hour.
  - `seed --demo` turns AI consent on for the demo clients (and leaves one client without it, to show the
    refusal), because personal tokens and MCP see no ticket of a client without consent.
