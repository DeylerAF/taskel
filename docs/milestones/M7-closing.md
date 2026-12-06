# M7 — Desktop polish, demo data, packaging and the demo

The last milestone of the MVP: the desktop app behaves like a desktop app, a fresh installation can be filled with
believable data in one command, the server and the desktop app can be packaged, and one scripted walk through the
product proves the whole thing and produces the pictures and the video to show it. Follows `docs/SPEC.md` and
`ROADMAP.md` (section M7, with the items carried over from the M3 review).

Done means: `scripts/gate.sh all`, `e2e`, `mcp`, `audit` and `desktop` are green, and so are the new opt-in parts
`bundle`, `docker` and `demo`.

## Desktop

- **Server address**: the first start asks for the server address, checks it (`/healthz` answers and is a Taskel
  Desk server) and keeps it in the app's own configuration folder. The sign-in screen shows the server and offers
  "Change server". `https` is required unless the address is a loopback one (rule of M1). Changing the server
  signs out and forgets the token first.
- **Token in the OS keyring**: Rust commands store, read and clear the session token through the platform's
  keyring (Secret Service, Keychain, Credential Manager). The desktop build never writes the token to web
  storage; the web build is unchanged. When no keyring is available the token lives in memory for that run and
  the app says that the session will not survive a restart. The dependency must build without system packages.
- **Tray**: an icon with a menu that shows the running task and the elapsed time (updated every minute), "Stop
  timer", "Open Taskel" and "Quit". The web layer tells Rust the timer state through a command and receives
  the menu clicks as events; Rust never calls the API for the tray. Closing the window quits the app. A desktop
  without a tray host must not break anything.
- **Saving files**: attachments and the CSV export are saved by a Rust command into the user's Downloads folder,
  with a sanitised name that never overwrites a file, and the app shows where the file went. The web build keeps
  its blob download.
- **Adding files**: the picker works; the drop of files onto the upload areas in the desktop window is not proven (the
  harness cannot drive a drag from a file manager; M7 review, ROADMAP M7 carried-over items); pasting a screenshot works or
  the hint about pasting is hidden there.
- **Content-Security-Policy**: `script-src` loses `'unsafe-inline'` (Tauri adds the hashes of the bundled inline
  scripts at build time). `connect-src` stays `https:` plus loopback `http`, because the server is chosen at run
  time; record that reason.
- **Smoke** (`scripts/desktop-smoke.sh`, nested compositor only): besides sign-in, it proves the server screen
  (a bad address is refused, a good one is kept), the token commands with the memory fallback, the tray state
  commands, a file saved into the harness's Downloads folder with the right bytes, and that a ticket page renders.

## Server

- **`seed --demo`**: believable data in Spanish for a software company: five team members (two administrators),
  three clients with two users each (AI consent on for two clients, off for one), projects for each client and
  one internal project, about sixty tasks in every status with estimates and due dates, six weeks of time
  entries on working days (several people, billable and not) ending today, about twenty-five tickets in every
  status with their threads (public replies, internal notes, one draft marked as written with Claude), a few
  small files generated in code, unread marks, and activity that shows some changes made through MCP. Dates are
  relative to the day it runs, and the same day gives the same data. It runs only on a database without users
  (otherwise it explains how to start from an empty one) and prints the sign-in addresses at the end. The
  password comes from `TASKEL_DEMO_PASSWORD`, or is generated and printed once; none is written in the code.
- **Orphan files**: at start, files in the attachments folder that have no row and are older than one hour are
  deleted, and the count is logged.
- **Container**: a multi-stage `Dockerfile` (the server and the web export; a small runtime image; a user that is
  not root; a health check) and `compose.prod.example.yaml` (server, PostgreSQL, a volume for attachments). Inside
  the container the server listens on every interface; the example publishes it on `127.0.0.1` only, for the
  operator's reverse proxy.
- **`docs/deploy.md`**: the variables, TLS through a reverse proxy, `TASKEL_PUBLIC_URL`, the first administrator,
  backups (the database, the attachments and the key file of the provider keys, or `TASKEL_SECRET_KEY`), and how the
  team then connects Claude. It also states what the earlier milestones decided for a deployment: the reverse
  proxy must set `X-Forwarded-For` (the OAuth limits count per source and trust that header only from a loopback
  peer); the web app and the API are served from one origin (the consent page needs it); one server process per
  database; and the split development setup (`pnpm dev:app` beside `pnpm dev:server`) cannot approve a consent,
  so OAuth is tried with `pnpm try`.

## Packaging and CI

- **`bundle` gate part**: `tauri build` for Linux (`.deb`; an AppImage when the tooling allows it without
  system changes, otherwise say why not) and the smoke against the release binary.
- **`docker` gate part**: builds the image, runs it on the project's existing compose network against a throwaway
  database in the running database container, checks `/healthz` and the web index on a `127.0.0.1` port, and
  removes the container and the database. It creates no network.
- **CI files** (not runnable here; there is no remote yet): `.github/workflows/ci.yml` (the `all` gate with a
  PostgreSQL service) and `.github/workflows/desktop.yml` (Linux, Windows and macOS bundles with
  `tauri-apps/tauri-action`, on a tag or by hand, unsigned). Check them with a workflow linter that needs no
  system installation, or say that they are unchecked. Note in the README that Azure Pipelines would need its own
  file.

## The demo

- **`docs/demo.md`**: a ten-minute script that a person can follow after `seed --demo`: the dashboard; a task and
  a timer; a client reporting a bug with the assistant; the team answering, with an internal note and a task made
  from the ticket; Claude doing the same work through MCP ("what did I do this week", "triage the new tickets",
  a drafted reply sent from the app); connecting Claude with a sign-in instead of a token; the desktop app.
- **`demo` gate part**: starts a server on a throwaway database filled by `seed --demo`, with the stand-in for
  the model provider (the spec adds its connection in Settings → Administration → AI models, which is also the
  first step of the script), and runs one browser spec that follows the script step by step, with a screenshot of every step
  in `target/demo/screens/` and one video of the whole walk in `target/demo/video/` (1280 by 800). The MCP steps
  are real MCP calls made by the spec's helper, so the app shows their effects with the "via Claude" mark.
- **README**: what the product is, the quick start, the gates, how to connect Claude, and links to the
  documents.

## Tests

- Server: `seed --demo` twice on the same day gives the same counts and refuses a database with users; the
  figures of the dashboard for the demo data are not empty for the default range; the orphan sweep deletes only
  old files without a row.
- Desktop: unit tests of the token store (with a stand-in keyring and with none), the tray menu model (no timer,
  a running timer, the elapsed text), the file name sanitiser and the non-overwriting name; the smoke above.
- The three new gate parts.

## Carried over from M5

Open items of the M5 parts, its verification and its reviews (`M5-oauth.md`, section Decisions). Each one gets a
test that fails without the change, and the Decisions section of this file records what was done.

Server (part M7-0S):

1. **A lost answer must not cost the connection**: a client that repeats a refresh because the answer never
   arrived presents a token that was just retired, and today that revokes the whole grant. Within 30 seconds of
   its retirement, a retired refresh token is refreshed normally once more; after that window its use still
   revokes the grant.
2. **Dead grants**: a grant with no live token (its refresh token expired, or it never had one and its access
   token ended) does not count toward the limit of 20, and it is removed when the same person approves the same
   client again. A live grant of another installation of that client is never touched.
3. **Approval after deactivation**: `approve` reads the person's `is_active` again under its lock.
4. **Address filter**: also refuse `198.18.0.0/15`, `192.0.0.0/24`, `240.0.0.0/4`, `fec0::/10` and `3fff::/20`.
5. **Sweep**: the cleanup that runs at every authorization scans `oauth_tokens` by `expires_at` without an index.
   Add the index in a new migration.
6. **One wording for the 401**: the code and this project's rule follow RFC 6750 (no `error` when no token was
   sent), and Claude Code's discovery worked with it in the M5 verification. Correct items 1 and 3 of the
   checklist in `docs/research/mcp-claude-connectors.md` (item 3 still lists a registration endpoint) so that the
   research note and the milestone say the same.

App (part M7-0A):

7. **The server decides whether a request expired**: the consent page uses its own clock only to show the time
   left; Approve and Deny stay usable until the server refuses.
8. **A replaced request says so**: a consent page whose request was replaced by a newer one in the same browser
   explains it instead of showing "not found".
9. **Words about how long a connection lasts**: the Claude page says that an application is approved for up to 90
   days, and that a connection without the "stay connected" permission ends after an hour.
10. **The sign-in return** gets a browser test (today a unit test only): an address that is not a path of the app
    never becomes the place the app goes to after signing in.

Recorded, not changed: a password change does not end connected applications or personal tokens (the person
removes them in Settings); look-alike letters of other alphabets pass the reference guard; the time CSV reads its
rows into memory before the size check; there is no global budget for all OAuth requests.

## Parts

| Part | Scope | Owns |
|---|---|---|
| M7-0S | Server items 1 to 6 carried over from M5 | `server/`, `docs/research/` |
| M7-0A | App items 7 to 10 carried over from M5 | `app/` |
| M7-A | `seed --demo`, the orphan sweep, the container files, `docs/deploy.md`, the `docker` gate part | `server/`, `scripts/`, root files |
| M7-B | The desktop items and the smoke, the `bundle` gate part | `app/src-tauri/`, `app/`, `scripts/` |
| M7-C | The demo script, the `demo` gate part with pictures and video, the README, the CI files | `docs/`, `app/e2e/`, `scripts/`, `.github/` |

## Decisions

Where the carried-over items were silent, the simplest option was taken and is recorded here. One sub-heading per part.

### M7-0S (items 1 to 6 carried over from M5, server)

- **Item 1, the repeat of a lost answer.** The window is `RETIRED_REFRESH_GRACE`: 30 seconds from the retirement to the repeat, both
  ends included. Inside it, a retired refresh token is refreshed once. The grant answers with new access and refresh tokens, and
  every live refresh token of the grant is retired at the same time, so a grant keeps one live refresh token. The repeated token
  itself is not retired again. The client, expiry and scope checks still apply, and a repeat from another client is refused without
  revoking anything. After the window, the reuse of a retired token revokes the grant and every token of it, as before (M5, review
  finding 6 stays). `scripts/mcp-oauth-check.py` proves the repeat inside the window end to end. The reuse after the window is proven
  by the server tests, which write `retired_at` 31 seconds back: the gate cannot move the clock without waiting.
- **Item 2, dead grants.** A grant is live while it is not revoked and not past its end, and either one of its tokens is unretired and
  unexpired, or its authorization code is unused and unexpired. Any other grant is dead. Only live grants count toward the limit of 20.
  The code clause keeps a grant whose client has not exchanged its code yet: without it, the approval of a second installation of the
  same client would remove a grant that is about to work. An approval removes, in its own transaction, the dead grants of the same
  person and `client_id`, revoked and expired rows included. Dead grants of other clients stay, and the settings list them as needing
  approval again. A live grant of another installation of the client is never touched. A refused approval (the limit, or a
  deactivated person) rolls the removal back.
- **Item 3, the activity under the lock.** `approve` reads `is_active` in the same `FOR NO KEY UPDATE` read that locks the person's
  row. A deactivated person gets `unauthorized`, the answer that a session of a deactivated person gets, and the request stays pending.
- **Item 4, the ranges.** `public_address::is_public` refuses `198.18.0.0/15`, `192.0.0.0/24`, `240.0.0.0/4`, `fec0::/10` and
  `3fff::/20`. The refused lists of its tests name one address of each range, and the addresses next to each one stay public.
- **Item 5, the index.** Migration `0012_oauth_token_expiry.sql` (forward-only) creates `oauth_tokens_expires_at_idx`. The test checks
  the plan of the sweep's deletion with sequential scans off.
- **Item 6, the 401 wording.** The decision is the RFC 6750 form: no `error` on a request without a token, and `error="invalid_token"`
  with its description for a token that was sent and is not valid. The server already sent that form. Items 1 and 3 of the checklist
  in `docs/research/mcp-claude-connectors.md` now say so, and item 3 no longer lists a registration endpoint. Finding 9 of the M5
  reviews is decided.
- **Tests that changed meaning** (not weakened): `a_refresh_token_is_replaced_and_a_retired_one_revokes_the_whole_grant` and
  `a_retired_refresh_token_is_kept_until_its_grant_ends_so_its_reuse_revokes_it` move the retirement of the reused token 31 seconds back
  before the reuse; `the_twenty_grant_limit_answers_conflict_and_the_request_stays_pending` gives each live grant a token, because a
  grant without one is dead.
- **Not in M7-0S:** items 7 to 10 (M7-0A, the app).
- **Checks, on the final tree:** `scripts/gate.sh all` PASS (server: fmt, clippy with warnings denied, 931 tests at four threads, the
  stand-in's tests, the generated types; app: typecheck, lint, format, the node tests, build); `scripts/gate.sh e2e` PASS (105 browser
  tests, the OAuth flows among them); `scripts/gate.sh mcp` PASS (the Inspector check, and the OAuth section with the repeat inside the
  window). Each behaviour change of items 1 to 5 has a test that failed on the tree without the change: the three refresh tests, the
  dead-grant and approval tests, the deactivation test, the address lists and the plan of the sweep. The test that a waiting code keeps
  its consent passes on both trees, by design: it guards the code clause of item 2 against a simpler rule.

### M7-0A (items 7 to 10 carried over from M5, app)

- **Item 7, the expiry.** The server decides whether a request still works. The page's clock only words the time line: "This request
  expires at ..." until the clock passes the request's time, then "This request was due to run out at ..., by this computer's clock.
  The server decides whether it still works." Approve and Deny are never disabled by the clock; they stay usable until the server
  refuses (`not_found`), and then the page shows the gone notice. The advice to deny a connection the person did not start stays while
  the buttons are offered. Test: "the page clock only words a request that has run out ..." (`app/e2e/oauth.spec.ts`): the clock moves
  eleven minutes on, the buttons stay enabled, the same browser's staff member denies the request through the API, and Approve then
  shows the gone notice. The test fails on the code before this part, which disabled the buttons by the clock.
- **Item 8, the replaced request.** The server answers `not_found` both for a request that a newer connection of the same browser
  replaced and for one that never existed, and the binding cookie that tells them apart is HttpOnly, so the page cannot read it. The
  page therefore keeps the ids of the requests it showed in this browser, newest first, under `localStorage['qd.consentRequests']`
  (20 at most; `app/src/lib/oauth/shown-requests.ts`). A refused request with a newer one before it in that list shows "This request was
  replaced by a newer one". A request this browser never showed keeps the plain gone notice, so the page claims no replacement it
  cannot see. A browser without storage keeps no list and gets the plain notice. The list is a per-viewer hint: nothing sends it and
  the server never reads it. Tests: "a request that a newer connection of the same browser replaced says so ..." (two requests in one
  browser context, the first one refused) and the unit tests of `shown-requests.test.ts`.
- **Item 9, the Claude page.** One paragraph under the address of Connect Claude (`connect.lifetime`): an approved application stays
  connected for up to 90 days, then it is approved again; without the "Stay connected" permission (`offline_access`) the connection ends
  after one hour. Both figures are the server's: a grant ends 90 days after its consent (M5-B), and an access token lives one hour
  (`expires_in` 3600). Tests: "Connect Claude says how long ..." (Spanish) and the English sentence in the English test.
- **Item 10, the sign-in return.** The rule itself (`appPathOf`, `app/src/lib/auth/return-path.ts`) did not change; the unit test held
  it, and the browser test is new (`app/e2e/auth.spec.ts`). It signs in from seven return addresses that are not paths of the app, each
  in a browser context of its own: an absolute address, a protocol-relative one, a backslash form, a dot-segment form, a form with a tab,
  a bare host, and a `javascript:` address. Each sign-in must land on the staff home; a signed-in visitor who opens the same address is
  sent on in the same way; and no request may reach `evil.example`, which the test refuses and records. A path of the app (`/projects/`)
  still opens. The test passes on the code that exists, which this part leaves unchanged: it guards the rule rather than a change.
- **Screens.** 74 and 80 keep the expired request (wide and phone); new are 84 and 85 (the replaced request, wide and phone) and 86
  (Connect Claude with the lifetime sentence).
- **Not changed.** No server code: `app/` is this part's, and the server still answers `not_found` for a request that is decided,
  expired, unknown or replaced.
- **Checks, on the final tree.** `scripts/gate.sh app` PASS (typecheck, lint, format, the node tests, build); `scripts/gate.sh e2e` PASS
  (109 browser tests, the consent, Connect Claude and sign-in tests among them). The three browser tests of items 7 to 9 were run against
  the code before this part and all three failed there; item 10 guards a rule whose code this part did not change (`login-form.tsx`
  and `return-path.ts` are untouched), so its test has the same result on the code before this part.

### M7-A (`seed --demo`, the orphan sweep, the container files, `docs/deploy.md`, the `docker` part)

- **The demo company.** `seed --demo` (`server/src/seed/demo.rs`) writes a software company that works for three invented clients:
  Initech and Contoso Dental with AI consent on, Northwind Logistics with it off. Five team members (two of them
  administrators) and two users per client, at addresses under the reserved `.test` domain. Four projects (one per client and one
  internal), sixty fixed tasks in all six statuses with estimates and due dates, and two tasks that Claude creates. Six weeks of
  time on working days up to the run's day (a day off for some people), billable and not, and one running timer. Twenty-five
  tickets in all seven statuses with their threads (public replies, internal notes, client follow-ups), one draft written with
  Claude that stays a draft, three small files generated in code (a PNG and a text log), read marks, and changes made through MCP.
  On the run of 2026-11-15 the command reported 11 accounts, 3 clients, 4 projects, 62 tasks, 8 task comments, 291 time entries,
  25 tickets, 67 ticket messages (1 draft), 3 files and 14 MCP calls.
- **The same day gives the same rows.** Every text is fixed, and every date is an offset from the day in `America/Costa_Rica`, the
  default zone of the accounts. Two fresh databases filled with the same run instant hold the same counts:
  `two_empty_databases_filled_on_the_same_day_hold_the_same_counts` checks it on a twin database beside the test's own.
- **Writes.** The clients and the accounts are written in one transaction, with the domain's bootstrap and its activity rows. The
  rest goes through the domain services (projects, tasks, time, tickets, messages, comments, files, personal tokens), so the rules,
  the keys and the activity log are the real ones. A service call is one transaction of its own, so a failure after the first
  commit leaves rows behind. The command then says so (`SeedError::DemoStopped` names the step and asks for a new, empty database);
  a database that already has users is refused before anything is written (`SeedError::NotEmpty`).
- **Changes through MCP.** Jane Doe triages three tickets, drafts a reply on one, and creates two tasks; Alice Smith logs her
  first entry of each of the last ten days, comments on two tasks and adds an internal note. These are made with personal tokens
  (`api_tokens::issue_for_operator`; the token values are not kept), so their activity rows carry the `via = mcp` mark and the
  client label `Claude`, and each one has a row in the call log (`mcp_calls`). The web changes carry no session: the demo creates
  no sign-in, so its web actors use a nil session id as their credential.
- **The password.** `TASKEL_DEMO_PASSWORD` is read as set and never printed; unset, `seed --demo` generates 18 random bytes as URL-safe
  base64 (24 characters) and prints them once. Only the hash is stored. `TASKEL_DEMO_PASSWORD` is redacted in `Debug` output, listed in
  SPEC section 2 and in `.env.example`. Tests: `a_generated_demo_password_is_returned_once_and_signs_in` and
  `the_demo_accounts_sign_in_with_the_demo_password`.
- **The localhost rule.** `seed --demo` refuses any `TASKEL_PUBLIC_URL` that is not a localhost address, as `seed` does.
- **The dashboard's default range.** The server's default range of the summary is the current week, from its Monday. The test runs
  the demo on a Monday and reads `/api/v1/reports/summary` with no range: the team's minutes and the billable minutes are above zero.
- **The orphan sweep.** `attachments::sweep_orphans` runs in `serve` after the migrations, the database claim and the release of
  the reserved tokens, before the listener opens. It deletes the regular files of `attachments/` that no `attachments.storage_key`
  names and whose last write is more than `ORPHAN_FILE_AGE` (one hour) old; symbolic links are not followed. A failure is logged and
  the start goes on. The count is logged at info level. Tests: `the_sweep_deletes_only_old_files_that_no_row_names` and
  `a_second_sweep_deletes_nothing_more_and_a_missing_folder_is_no_error`.
- **The image.** `Dockerfile` has three stages: Node builds the web export, Rust builds the server in release mode with `--locked`,
  and a Debian image runs them. The base images are pinned by tag and digest: `rust:1.99.1-trixie`, `node:24.21.0-trixie-slim` and
  `debian:trixie-slim` (trixie is the current stable Debian). pnpm is pinned to the repository's `packageManager` (12.20.0). The
  process runs as user 10001 with no volume declared. The image carries `ca-certificates`, because the server verifies outbound
  TLS with the system store (`rustls-platform-verifier`). The health check runs bash's TCP device against `/healthz`, so the image
  needs no HTTP client. Inside the container `TASKEL_BIND` is `0.0.0.0:8787`, because Docker forwards the port into the container's
  own network namespace. The example publishes it on `127.0.0.1` only; this is the one place where the server listens beyond
  loopback, and the milestone asks for it.
- **The build context.** `.dockerignore` is an allow-list: no `.env` file, no `target`, no `node_modules` and no build output
  enters a stage.
- **The compose example.** `compose.prod.example.yaml` has the database (`postgres:18.7-trixie`, pinned by digest, not published at
  all), the server on `127.0.0.1:8787`, and a volume for the data folder. `POSTGRES_PASSWORD` and `TASKEL_PUBLIC_URL` are required:
  compose refuses to start without them.
- **The `docker` part.** `scripts/docker.sh` (`scripts/gate.sh docker`; opt-in, not in `all`). It checks the compose example with
  `docker compose config` (nothing starts), builds the image as `taskel:gate`, creates a throwaway database
  `qd_docker_<stamp>_<pid>` in the running development container, and starts one container on the existing `taskel_default`
  network with all capabilities dropped and `no-new-privileges`, published on a free `127.0.0.1` port. It checks `/healthz` (200,
  status ok, database reached), the web index (HTML with the web app's Content-Security-Policy), `/api/v1/meta`, an unknown API path
  (404 with the JSON `not_found`), the health status, a user id other than 0, the absence of a `.env` file in the image, the absence
  of a panic in the log, and the start-up sweep line. The container and the database are removed afterwards, also when a check fails.
  The part creates no network and no volume.
- **The trial.** `scripts/try-local.sh --demo` runs the demo trial on port 8788 with the database `taskel_demo` and the folder
  `data/demo`. `TASKEL_TRY_DB` and `TASKEL_TRY_DATA_DIR` override the database and the folder: the name must be a plain lowercase identifier,
  the port a number, and the folder must be inside the repository, because `--reset` deletes it. The password is `TASKEL_DEMO_PASSWORD`
  (the environment or `.env`) or, when that is unset, a generated 24-character password kept in `data/demo/demo-password` (mode
  0600), so a later start shows the same one. A database that exists without a known password is refused.
- **The deployment guide.** `docs/deploy.md` gives the proxy rules (the public `Host` header, `X-Forwarded-For`), the one-origin rule
  and the single serving process, every variable the code reads for a deployment, the first start, the backups (the database, the
  folder and the key file, kept apart), the connection of Claude, and the caveat of the OAuth limits behind Docker: the server reads
  `X-Forwarded-For` only from a loopback connection, and behind a published Docker port the proxy is usually not on loopback, so the
  per-source limits count the whole team as one source.
- **Not in this part.** The README, `docs/demo.md`, the `demo` gate part and the desktop items (M7-B, M7-C).
- **Checks, on the final tree.** `scripts/gate.sh server` PASS: fmt, clippy with warnings denied, the two self-tests, `server-test` (941
  tests at four threads: 435 unit tests and 506 integration tests, among them the 10 of M7-A: seven demo tests, two sweep tests and the
  password configuration test), `standin-test` and `types`. `scripts/gate.sh e2e` PASS (109 browser tests). `scripts/gate.sh audit` PASS
  (the two advisories accepted in `.cargo/audit.toml` are the only warnings; `pnpm audit` finds nothing; no SQLite driver is built).
  `scripts/gate.sh docker` PASS: the compose example is valid, the image builds from the pinned bases, a throwaway database is created in
  the development container and dropped again, the container answers every check on `taskel_default`, and it is removed; the gate
  added no network and no volume. The trial: `scripts/try-local.sh --demo` with `TASKEL_TRY_DB`, `TASKEL_TRY_DATA_DIR` under `target/` and
  `TASKEL_TRY_PORT` on a spare port filled the database, generated the password (mode 0600), answered `/healthz` and `/` (HTML), signed in
  one staff and one client account with it, and refused a wrong password; a second start reused the database and the stored password
  without reseeding. Its four refusals (an unknown argument, a folder outside the repository, a database name with a semicolon, a
  port that is not a number) exit before anything runs. Not run here: the owner's trial, the `dev` seed branch of the trial script (its
  code is unchanged apart from the shared start), and the `desktop`, `mcp`, `mcp-claude`, `bundle` and `demo` parts (M7-B, M7-C).

### M7-B (the desktop items, the smoke and the `bundle` part)

- **Server address.** One value, kept as `server.json` in the app's configuration folder (`app_config_dir`, `com.taskel`) and
  replaced through a temporary file. There is no default: the sign-in page of the desktop app asks for the address until one is kept,
  and an address is kept only after `GET /api/v1/meta` names `Taskel` and `/healthz` answers (`lib/desktop/server-check.ts`). A
  server whose database is down still counts. `NEXT_PUBLIC_API_URL` is read only by the development and smoke builds. The shell checks
  the origin again before it keeps it (`config::normalize_origin`, the Rust form of the web policy `normalizeServerUrl`).
- **Forgetting the token.** A change from one address to another forgets the session token, in the shell (`server_set`) and in the page
  (`rememberServer`). The first address forgets nothing: no token can belong to a server that was never set. The smoke signs in before it
  first keeps an address, and the rule covers that order.
- **The keyring.** The `keyring` crate, version 4.2.0, with its default `v1` feature. On Linux that is the Secret Service over
  `zbus-secret-service-keyring-store` with `crypto-rust` (pure Rust: no libdbus, no OpenSSL); on macOS the Keychain; on Windows the
  Credential Manager. A keyring that refuses a call (no service) keeps the token in memory for this run. While memory holds a token it
  wins over the keyring, so an older keyring value never overrides a newer token. The shell reports `tokenPersistent`, and the sign-in
  page says that the session will not survive a restart when it is false.
- **The tray.** The core feature `tray-icon`, no plugin. The menu has the running line (disabled), "Stop timer" (enabled only while a
  timer runs), "Open Taskel" and "Quit". Its words come from the page (`desktop.tray.*` in both message files). Until the page sends
  them, the menu shows the Spanish words of the default language. The elapsed time is `H:MM`, a clock reading that needs no word, and a
  thread redraws it on the main thread every 60 seconds. Every click is emitted as `tray-command` (`stop`, `open`, `quit`). Open and Quit
  are also done by the shell, so they work while the page is not running. Closing the window quits the app. A tray that cannot be built
  is logged, and the window goes on without it. The page's `TrayBridge` sends an idle tray when the staff shell unmounts, so a signed-out
  computer shows no timer.
- **Saving files.** `save_download` takes the bytes as its raw request body and the percent-encoded name in the `x-file-name` header (a
  file is bytes, not JSON). The folder is the platform's Downloads folder (`download_dir()`). Where the platform names none, the XDG default
  `$HOME/Downloads` is used: on Linux the `dirs` crate answers nothing when `user-dirs.dirs` is missing, and the first smoke run failed on that. The name is cleaned: no folder part, no control
  characters, no `<>:"|?*`, no leading or trailing dots and spaces, a device name gets a leading `_`, and at most 120 bytes, keeping the
  extension. The file is opened with `create_new`, so `name (1).ext`, `name (2).ext` and so on are tried until one is free. The limit is
  25 MiB, above the 20 MiB CSV and the 10 MiB attachment. The page shows the path in a toast. The web app keeps the blob download.
- **Adding files.** `dragDropEnabled: false` on the window. Otherwise Tauri takes the file drops itself and the HTML drop handlers of the
  page never see them. In the desktop app the attachment picker's hint leaves out the paste (`portal.dropHintDesktop`), because a pasted
  screenshot is not promised there. A drag from a file manager cannot be driven in the nested compositor, so the harness does not prove
  the native drop; the handlers are the web app's own.
- **Content-Security-Policy.** `script-src 'self'`. The bundled inline scripts still run, because Tauri adds their sha256 hashes to the
  policy at build time (`tauri-codegen`, `inject_script_hashes`). `style-src` keeps `'unsafe-inline'`, because React and the UI kit set
  inline style elements. `connect-src` keeps `https:` and loopback `http`: the person chooses the server at run time, so no build can name
  its origin, and a narrower list would be wrong for the first start. The M3 review's suggestion to narrow it to the configured origin is
  therefore not taken; the web portal's own policy is unchanged.
- **Commands and permissions.** The six commands are listed in `build.rs` as an `AppManifest`. Without that list any local page could call
  them, because the shell would have no application permissions to check. `capabilities/default.json` grants one `allow-*` permission per
  command to the main window, and nothing else of the core but the event listener of the tray (`core:event:allow-listen` and
  `allow-unlisten`). `smoke_report` is in the manifest in every build; `capabilities/smoke.json` grants it, and `build.rs` reads that
  file only in the smoke build. The production binary does not register the command (M7 verification: see Decisions).
- **The smoke.** The page runs these checks in its own window, in order: the sign-in through the app's sign-in (the shell keeps the
  token); the token commands (read back, cleared, set again, and `tokenPersistent` false, because the harness's private bus has its own
  service directory and so no keyring); a plain http address of another host refused by the rule, an address that answers nothing
  refused as unreachable, and the good address kept with the token; the tray lines (a timer started 65 minutes earlier shows `1:05`, then
  the idle line); one file saved twice through `saveBlob`; and a server change that forgets the token, after which the administrator
  signs in again. The staff ticket page of the first ticket of the list renders last, so it stays on the screen that the script captures
  (the screenshot shows the verdict band above the ticket). The verdict names every check that failed, not only the first. The script then
  reads both files in the harness's Downloads folder (the bytes, and that no other file is there), reads the address in `server.json`,
  and closes the window with `hyprctl eval 'hl.dispatch(hl.dsp.window.close({ window = "address:…" }))'`, which must quit the app. The
  nested compositor runs the Lua configuration, where the classic `dispatch closewindow` is refused (`docs/KNOWN-BUGS.md`); the first
  run of the close check failed on that and the second passed.
- **Found by the smoke, fixed.** The first runs showed three things, all fixed in this part: Tauri rejects a command with its error
  text, which is a string and not an `Error` (the page now reads the text); the shell did not find a Downloads folder in the harness,
  because the `dirs` crate answers nothing when `user-dirs.dirs` is missing and has no fallback (see Saving files); and a token signed in
  before the first server address was kept was forgotten by that save, so only a change from one address to another forgets it (in the
  shell and in the page). The keyring of the harness answers `NoDefaultStore` on every call: its Secret Service cannot start on the
  harness's bus, so the memory fallback is the path that runs there, as the milestone expects.
- **The `bundle` part (`scripts/bundle.sh`).** First the smoke against the release build (`desktop-smoke.sh --release`). It shares the
  workspace `target/`, so the dependencies compile once, and its binary is copied aside. Then `pnpm -C app tauri build --bundles deb` builds
  the production release, which runs last so that `target/release` keeps the production binary. The `.deb` is listed with `ar` and `tar`,
  and it must hold the binary, a desktop entry and an icon. Nothing is installed. **No AppImage**: its bundler downloads linuxdeploy from
  GitHub while it runs, outside pnpm and cargo, and nothing of that is vendored here, so the Linux package is the `.deb`.
- **Dependencies.** Added: `keyring` 4.2.0 with `keyring-core` 1.0.1 and `zbus-secret-service-keyring-store` 1.0.1 (and the zbus they use).
  `serde` 1.0.229 and `serde_json` 1.0.154 were already in the lock. `tauri` gains its `tray-icon` feature. No system package is needed.
- **Tests.** The shell's unit tests (`cargo test -p taskel-desktop`, the gate's `desktop-test`) cover the token store with a stand-in
  keyring (a restart keeps the token; a keyring that fails keeps it in memory and forgets it on a restart; the memory token wins; the
  session-token shape), the tray model (no timer, a running timer, the elapsed text, the cleaning and the start instant), the file names
  (folders, reserved characters, device names, length, the saved name that never replaces a file, the header decoding) and the server
  address (accepted forms, refused forms, the stored file). The page's `server-check` tests run in `pnpm -C app test`.
- **Not proven here.** The real Secret Service (the harness has none, and the zbus path is compiled but no test reaches a real keyring),
  a tray icon on a desktop with a tray host, the native file drop, and the installation of the `.deb`. The Windows and macOS keyring
  stores and bundles belong to the CI files of M7-C.
- **Checks, on the final tree.** `scripts/gate.sh app` PASS (typecheck, lint, format, 120 node tests, the export). `scripts/gate.sh desktop`
  PASS (22 Rust unit tests of the shell, the debug build without a bundle, and the smoke: the page's checks, the two saves in the harness's
  Downloads folder with the page's bytes, the address in `server.json`, and the window's close, which quit the app; the screenshot shows
  the verdict band with the staff ticket page below it). `scripts/gate.sh bundle` PASS (the smoke against the release build, then
  `Taskel_0.1.0_amd64.deb`, 5.36 MiB, with its binary, desktop entry and icon). `scripts/gate.sh e2e` PASS (109 browser tests, the web
  build unchanged). Not run by this part: `server`, `audit`, `mcp`, `mcp-claude`, `docker` and `demo` (no server code changed here; M7-A and
  M7-C own the rest).

### M7-C (the script of the demonstration, the `demo` part, the README and the CI files)

- **The script is the source of the walk.** `docs/demo.md` has thirteen recorded steps: each is a `## <n>. <title>` heading with one
  `Screen:` line (the screen file, `NN-name.png`) and one `On screen:` line (the words that must be visible when the step ends). The
  spec reads it (`app/e2e/demo/script.ts`) and fails when a step has no action, when a step of the document is not run, when a word
  is missing from the screen, or when a line is malformed. The section "Not recorded: the desktop app" is not a step.
- **The desktop app is not recorded.** Its window runs only inside the nested compositor of `scripts/desktop-smoke.sh`, and the
  browser suite has no double of the shell, so the walk cannot show the server screen, the tray or the saved files. The document says
  so and describes what the desktop adds; the features are proven by the `desktop` and `bundle` parts.
- **The video is encoded from the screencast.** Playwright's own recording needs its ffmpeg build, which this machine does not carry
  and the gates never download, so the walk takes the page's screencast (`page.screencast.start`, JPEG frames with their times, at most
  ten a second, 1280 by 800) and encodes the frames into one WebM file (VP8) with the `ffmpeg` command on the PATH, or the one named by
  `TASKEL_DEMO_FFMPEG`. Each frame stays on the screen until the next one, so the pauses show as pauses. `scripts/demo.sh` checks for
  `ffmpeg` before anything starts.
- **Pace.** Each step ends with a pause of three seconds (`TASKEL_DEMO_PAUSE_MS`). The chat messages are typed one character at a time.
  A screen is saved only when no toast is on it.
- **The screens were read after the run.** The fixes made after the first complete run: a toast covered the content of several
  screens (the screens wait for the toasts to go); the activity of the task sheet was below the fold (the sheet scrolls to it); and the
  description repeated the title, because the assistant copies the whole first message into the description. The client now sends
  the title only and writes the details into the description by hand, as an edit of the draft.
- **Waits and dialogs.** Each action of the walk has a limit of 20 seconds, so a missing control fails within a minute instead of at
  the end of the test's timeout. An open dialog hides the rest of the page from the accessibility tree, so the task sheet is closed
  before the next person signs in.
- **The stand-in answers in the user's language (`server/standin`).** Its question after a draft and its thanks were in English under a
  Spanish interface, and the assistant's prompt asks the model to answer in the language the user writes. They are in Spanish when the
  latest text of the user holds a Spanish letter or one of a short list of Spanish words (`written_in_spanish`, `is_spanish`). The
  context block of a message never decides. English messages, every message of the suite, keep their English answers, so the suite is
  unchanged. Two new unit tests cover both languages; the stand-in's tests pass (14).
- **The demo connection's address.** The panel sets no address, so the walk sets the stand-in's address through the API, as the gates
  do. The server lists that origin and no other (`TASKEL_ASSISTANT_CUSTOM_ORIGINS`). The AI models page shows the address; the document says
  why it is there.
- **The demo OAuth client.** `scripts/fixtures/demo-oauth-clients.json` pins one client, named "Claude Code", on the reserved host
  `clients.example.test`, so the consent page reads like the real flow and says "No verificado". The walk reads it through
  `TASKEL_E2E_OAUTH_CLIENTS` (`app/e2e/support/oauth.ts`; the default is the suite's own fixture, so the suite is unchanged), and the server
  pins it through `TASKEL_OAUTH_CLIENTS_FILE`, as the suite does.
- **The password.** `scripts/demo.sh` generates one password for each run (24 URL-safe characters) and passes it to `seed --demo` and
  to the walk. It is written nowhere.
- **The MCP steps.** The walk creates a personal token named "Claude" for Jane through the API and calls the endpoint with the tools
  that Claude uses: `get_dashboard_summary` (step 8, whose total the time page must show), `search_tickets`, `update_ticket` and
  `reply_to_ticket` (step 9). The approval step calls `get_me` with the access token that the authorization code produced.
- **The `demo` part.** `scripts/gate.sh demo` runs `scripts/demo.sh` (opt-in; not in `all`). It builds the export, the server and the
  stand-in; creates the throwaway database `qd_demo_<time>_<pid>` in the development container and drops it afterwards; starts the server
  and the stand-in on spare loopback ports; and leaves `target/demo/screens/` (thirteen PNG files), `target/demo/walk.json` and
  `target/demo/video/taskel-walk.webm`.
- **The suite is otherwise unchanged.** The walk lives in `app/e2e/demo/`, with its own configuration (`demo.config.ts`); its files do
  not match the suite's `*.spec.ts`, and the suite's configuration does not run them. `scripts/gate.sh e2e` passed 109 tests on the final
  tree.
- **README.** Rewritten: what the product is, the quick start, the demonstration, how to connect Claude (with the commands the app
  shows), the gates with what each part runs, the CI files, the layout and the operator commands. Each command was checked against its
  script or the code, and the claim about the Claude page was corrected after the check.
- **CI files (not verified yet).** `.github/workflows/ci.yml` runs `scripts/gate.sh all` on `ubuntu-24.04` with a `postgres:18` service
  container on port 5432; `DATABASE_URL` points to it. The gate also starts its development container, on port 54329, which does not
  clash. `.github/workflows/desktop.yml` builds the Linux, Windows and macOS bundles of `app/` with `tauri-apps/tauri-action@v1` on a
  `v*` tag or by hand. The bundles are unsigned: a tag makes a draft release, and a run by hand uploads workflow artifacts. The actions
  were checked against their documentation: `actions/checkout@v7`, `actions/setup-node@v7` (pnpm is set up first, the cache is pnpm),
  `pnpm/action-setup@v6` (it reads `packageManager`), `dtolnay/rust-toolchain@stable`, and `tauri-apps/tauri-action@v1` (`projectPath`,
  `tagName`, `releaseDraft`, `uploadWorkflowArtifacts`; no release without a tag). The Linux packages are Tauri's prerequisites for
  Debian and Ubuntu (`libwebkit2gtk-4.1-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev` and the rest of the list). Both files were
  parsed; neither has run on GitHub yet.
- **Not in this part.** The AppImage (`scripts/bundle.sh` explains why), code signing, notarization, and an Azure Pipelines file.
- **Checks, on the final tree.** `scripts/gate.sh demo` PASS (thirteen screens, the video of 156 seconds, `walk.json`);
  `scripts/gate.sh e2e` PASS (109 browser tests); `cargo test -p taskel-standin` PASS (14 tests); `scripts/gate.sh all` PASS (fmt, clippy, the self-tests, `server-test` with 4 threads, the stand-in's tests, `types`, typecheck, lint, format, the node tests and the build).

### M7 verification (the final check of the milestone)

The verifier ran the gate parts on the tree after M7-C, one at a time: `all`, `e2e`, `mcp`, `audit`, `desktop`, `bundle`, `docker`
and `demo`, then `mcp-claude` once. Every part passed. The one change to the code is the first item below; it was made before the
`desktop` part ran, so that part and `bundle` tested it.

- **The desktop capabilities (checklist 4b).** `capabilities/default.json` granted `core:default` (every core permission) and
  `allow-smoke-report` to every build, although the production shell does not register `smoke_report`. Now the production
  capability grants the one core permission the page uses (the listener of the tray's clicks: `core:event:allow-listen` and
  `allow-unlisten`) and the six production commands. `capabilities/smoke.json` grants `allow-smoke-report`; `build.rs` reads it
  only in a `smoke` build (`./capabilities/*.json`), and the production build reads `capabilities/default.json` alone. tauri-build
  does not watch a custom capability pattern, so `build.rs` watches the folder itself. Checked on the build outputs: the production
  build's `capabilities.json` lists `default` only, and the smoke builds list `default` and `smoke`. This supersedes the M1-F note
  that no capability file is added: the M7-B manifest needs them.
- **Documentation (checklist 4d).** Three statements were not true and are corrected. Step 13 of `docs/demo.md` said the walk lets
  Claude Code exchange the code; the walk's own client does it, and the document now says so. `docs/deploy.md` gave the default
  of `RUST_LOG` as `info`; the default filter is `info,sqlx::postgres::notice=warn` (`server/src/main.rs`). The `.env` lookup of
  `README.md` and `docs/deploy.md` also covers the folders above the working directory (dotenvy's `dotenv()`), and no value that is
  already set in the environment is replaced. The other commands and claims were followed to their code or script: the `pnpm` and
  `scripts/` commands, the operator commands, the variables and their defaults, the endpoints, the `claude mcp add` and
  `claude mcp login` forms (the Settings page prints the same ones), the steps and screen words of the walk (the gate checks them),
  the container and compose files, and the backup commands.
- **Found and not changed.** Screen 03 of the walk frames the lower part of the task sheet: its title and timer buttons are above
  the frame, because the sheet scrolls to its activity on purpose. In screen 04 the assistant's answers end with "Modelo:
  claude-haiku-5-5.", because the stand-in repeats the model name; a viewer may find that odd. The walk's video is one WebM file,
  VP8 at 1280 by 800, 154.4 seconds long. The password literals of the sources are fixed test values (for example `DEMO_PASSWORD`
  in `server/tests/api/seed_demo.rs`, for the accounts of its throwaway test databases); no product code holds a password.
- **The CI files (checklist 4e).** Both parse. The only secret they name is the built-in `GITHUB_TOKEN` of `desktop.yml`. The
  actions exist at the pinned majors (`actions/checkout@v7`, `actions/setup-node@v7`, `pnpm/action-setup@v6`,
  `tauri-apps/tauri-action@v1`), and every input they pass is an input of tauri-action v1. Neither file has run on GitHub.
- **Not verified here.** The Secret Service keyring (the nested harness has none), a tray icon on a desktop with a tray host, the
  native file drop, the installation of the `.deb`, and the CI runs.
- **The `mcp-claude` part.** It ran once through the Claude Code sign-in, without an API key, as the gate is written (haiku): the
  reply to TK-1001 is a draft that no client of Acme can see, the task WEB-10 was created with 15 minutes logged, and the report
  question read the figures through one report call. It took 82.6 seconds.

### M7 reviews

The two final reviews of the whole app, a security review and an adversarial review, gave fourteen findings. Each one was checked
against the code, and all fourteen were real. Each code fix has a test or a gate check that fails without it; a document is fixed by
making it true, and the checks of the documents are in `scripts/tests/deploy-doc-test.sh`, `workflows-test.sh` and
`env-example-test.sh`. No two findings described the same problem, so each one was fixed where it was reported.

- **The repeat of a retired refresh token (SHOULD, `server/src/domain/oauth_tokens.rs`).** Inside the grace window a retired token was
  repeated again and again, and each repeat took the chain over. The first repeat now marks the token (`oauth_tokens.repeated_at`,
  migration `0013_oauth_token_repeat.sql`); a second use of a marked token revokes the grant and every token of it, inside the window
  too. Test: `a_repeated_refresh_token_is_answered_once_and_its_second_use_revokes_the_grant`.
- **The sweep of orphan files (SHOULD, `server/src/domain/attachments.rs`).** The sweep deleted files at every start, without a trace
  and without checking whose folder it was. It now moves an orphan to `attachments/.orphans/` (the name is logged, and the move is the
  file's last write), deletes a moved file after 30 days (`ORPHAN_KEEP`), and stamps the folder with the random installation id of its
  database (table `installation`, migration `0014_installation.sql`). A folder stamped by another installation is not swept at all.
  Tests: the four sweep tests of `server/tests/api/attachment_sweep.rs`, and `the_first_sweep_stamps_the_folder_and_the_stamp_is_never_moved`.
- **A bind beyond loopback (SHOULD, `server/src/config.rs`).** A non-loopback `TASKEL_BIND` now needs `TASKEL_PUBLIC_URL` set explicitly to an
  `https` origin, or the start stops, so the localhost default is never served on every interface. The container check of
  `scripts/docker.sh` passes `https://desk.example.com`. Test: `a_listen_address_beyond_loopback_needs_a_named_https_public_url`.
- **The proxy's X-Forwarded-For (SHOULD, `docs/deploy.md`).** The guide gives the exact nginx line
  `proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;` and says that the client's own header is never passed through. The
  server reads the last entry of the header only from a loopback peer, and the appended entry is the proxy's. Check:
  `scripts/tests/deploy-doc-test.sh`.
- **The workflows (SHOULD, `.github/workflows/desktop.yml`, `ci.yml`).** The bundle jobs have read access only and keep no repository
  credential (`persist-credentials: false`). The write scope is a release job that downloads the artifacts and creates the draft
  release with `gh`. Every action is pinned to a full commit SHA with its version in a comment, the stable toolchain of `dtolnay`
  included (its `stable` branch, with the toolchain named as an input). Check: `scripts/tests/workflows-test.sh`.
- **The trial's seed (BLOCKER, `scripts/try-local.sh`).** The database was created before the build and marked as fresh, so a failed
  build or a seed that refused its password left an empty database that later runs never filled. Now the script builds first,
  migrates, and seeds whenever the database holds no user; a seed that fails drops the database it was filling and says to start
  again with `--reset`. Check: `scripts/tests/try-local-test.sh`, which runs a copy of the script with a fake docker, cargo and
  server; the build and seed checks fail on the previous script.
- **The trial's `--reset` (SHOULD, `scripts/try-local.sh`).** A trial database must start with `taskel_` and its folder must be
  a folder inside `data/`; any other name or folder is refused before any docker call. On the previous script the same refusal
  cases ran `--reset` on the folders they named: in the test's copy, the `scripts` folder was deleted.
- **The database address (BLOCKER, `compose.prod.example.yaml`, `docs/deploy.md`).** The password goes into `DATABASE_URL` unchanged,
  so a `/`, `?` or `#` in it ended the address, and the server restarted in a loop. Compose has no way to check characters, so the
  server refuses such an address at start, by name, with the fix (`database_address`, `config.rs`). The guide and the example ask for
  a hexadecimal password (`openssl rand -hex 32`). Test: `a_database_address_whose_password_ends_it_early_is_refused_by_name`.
- **The stand-in's model marker (SHOULD, `server/standin/src/lib.rs`).** The answers no longer name the model, and the English answers
  are plain. The model that each request asked for is listed at the stand-in's `GET /__requests` (only the models of the Messages
  requests). The e2e suite reads that list where it proved the model before (`standInRequestedModels`, `askedModelsSince` in
  `app/e2e/ticket-assistant.spec.ts`), so the checks are the same ones, and the walk expects "Gracias, lo he anotado.". The marker
  recorded as found and not changed in the M7 verification (screen 04) is changed here, and the video is recorded again by the `demo`
  part.
- **The by-hand assistant steps (SHOULD, `docs/demo.md`).** Steps 1 and 4 by hand are not tested with a real provider. The document
  says so, and says what to run before a demonstration with a provider. ROADMAP M6 keeps the live check open: no provider key exists
  on this machine, so it was not run.
- **The native drop of files (SHOULD, `docs/milestones/M7-closing.md`).** The sentence now says the drop is not proven: the harness
  cannot drive a drag from a file manager. ROADMAP M7 keeps the item open with a named owner decision (prove it by hand on the owner's
  desktop, or take the drop claim out).
- **The prerequisites (SHOULD, `README.md`).** The quick start names the tools of every part, and a table says what each gate part
  needs. `desktop` and `bundle` need the owner's nested-compositor harness (`TASKEL_HARNESS`); they stop with a message without it.
- **Lost access (SHOULD, `docs/deploy.md`).** A section says how to get back in: keep two administrators, a new link from another
  administrator, `create-admin` with a new address on the server, and the database backup as the last way. Check:
  `scripts/tests/deploy-doc-test.sh`.
- **The variables of `.env.example` (SHOULD).** `TASKEL_ASSISTANT_SESSION_TOKENS` and `TASKEL_ASSISTANT_USER_DAILY_TOKENS` (400000 each) and a
  commented `RUST_LOG` are listed. Check: `scripts/tests/env-example-test.sh`, which fails on the previous file (two variables missing).

Decisions taken where the findings were silent:

- The installation id is 128 random bits written once into the one-row table `installation`. The first file that a database stores
  stamps an unstamped folder (`attachments::claim_storage`, called by the upload). A folder without a stamp is not swept until then, and
  a folder stamped by another installation is not swept and refuses that database's uploads. The first review's wording, "a folder
  without a stamp is stamped and swept (the moves are not deletions, so adopting an old folder is safe)", was wrong: the id is a table
  row, so a copy of a database carries it and passes the stamp, and an adopted folder could hold another database's live files. Corrected
  in the second read of the M7 review below.
  Names with a leading dot (the stamp, `.orphans`) are never moved. A name taken in `.orphans` gets the time of the move as a suffix.
- A moved orphan keeps its name and its content; its last write is set to the move, so the 30 days count from the move.
- A repeated token that comes back again revokes the grant whichever client sends it, as a retired token does after its window.
- The bind rule and the database-address rule live in `Config::from_lookup`, so every command refuses them, not only `serve`.
- `scripts/tests/try-local-test.sh` tests a copy of the trial script in `target/`, with a fake `docker`, `cargo`, `pnpm` and server, so no
  database, server or folder of the owner's is touched. The owner's trial was not started or reset by these checks.
- **Checks, on the final tree.** `scripts/gate.sh all` PASS: fmt, clippy, the six self-tests of the server part (the trial script with
  a fake docker, cargo and server; the workflow pins; the variables of `.env.example`; the statements of `docs/deploy.md`; the
  drop and gate-log tests), `server-test` with 948 tests at four threads (438 unit and 510 integration), `standin-test` (15 tests),
  `types`, typecheck, lint, format, the node tests and the build. `scripts/gate.sh e2e` PASS (109 browser tests, the model checks of
  the assistant among them). `scripts/gate.sh mcp` PASS (the Inspector check and the OAuth section). `scripts/gate.sh desktop` PASS
  (the shell's tests, its debug build and the smoke). `scripts/gate.sh demo` PASS (thirteen screens and the video of the walk,
  re-recorded). `scripts/gate.sh docker` PASS. `scripts/gate.sh bundle` PASS on its second run: the first one failed in its
  live-state check, which saw the laptop's backlight change during the run (from 39321 to 6554, and back to 39321) by something
  outside the gate; the part itself was not changed, and its rerun passed.

#### Second read of the fixes (2026-11-15)

A second read-only review of the fixes above gave five findings. Each one was checked against the code, and all five were real:

- **The listener beyond loopback (SHOULD, `server/src/config.rs`).** The https check of `TASKEL_PUBLIC_URL` names the origin the team
  opens, not the listener, and the server speaks plain HTTP on `TASKEL_BIND`. So a plain port publication with an https origin served the
  login in clear on every interface. A listener beyond loopback now needs `TASKEL_TLS_PROXY=1`, the operator's confirmation that a TLS
  proxy stands in front of it; any other value is refused by name. The compose example sets it, every documented run publishes the
  port on `127.0.0.1` only (`docs/deploy.md` says so and checks it), and `scripts/docker.sh` checks that the image refuses to start
  without the confirmation. Test: `a_listen_address_beyond_loopback_needs_the_tls_proxy_confirmation`; the positive case of
  `a_listen_address_beyond_loopback_needs_a_named_https_public_url` now sets the confirmation.
- **`TASKEL_WEB_URL` (SHOULD, `server/src/config.rs`).** It was taken raw. It is an origin under the rule of `TASKEL_PUBLIC_URL` now, and `https`
  beyond loopback, refused by name otherwise, because its invitation links carry the token that sets a password. `scripts/docker.sh`
  passes `https://desk.example.com`. Test: `the_web_url_is_an_origin_and_https_beyond_loopback`.
- **The sweep of an unstamped folder (SHOULD, `server/src/domain/attachments.rs`).** The sweep claimed an unstamped folder and then moved
  every file that no row named, so a folder of another database's live files could lose them. Now the sweep runs only on a folder
  stamped with its own installation, and a file moves only when it was written no later than the newest attachment row, so a copy of
  the database cannot move the files written after its dump (its id is a table row, so a `pg_dump` carries it and passes the stamp).
  An unstamped folder waits: the first file that the database stores stamps it (`claim_storage`, called by `upload` before the store).
  The stamp is written under a temporary name, renamed into place and read back. A folder stamped by another installation refuses the
  uploads of this database as `internal` (logged) before any file is written, because that installation's sweep would move a file that
  names none of its rows. Tests: `an_unstamped_folder_is_not_swept_and_the_first_claim_stamps_it`,
  `a_claim_of_a_folder_stamped_by_another_installation_is_refused_and_keeps_its_stamp`,
  `the_sweep_moves_only_old_files_that_no_row_names_and_are_not_newer_than_the_newest_row`,
  `a_missing_folder_is_no_error_and_a_database_without_rows_moves_nothing`, and, over HTTP,
  `the_first_upload_stamps_its_folder_and_another_installations_folder_refuses_a_file`. The test helper `DataDir::stored_files` no
  longer counts the dot entries of `attachments/` (the stamp and `.orphans`), which no storage key can be. The demo's files go through
  the upload path, so the demo stamps its folder; the plain `seed` writes its files without a stamp, as before, and the first upload
  of the server stamps that folder.
- **The release job (SHOULD, `.github/workflows/desktop.yml`).** A release that exists is read with `gh release view --json isDraft`,
  and the run stops unless it is a draft, so a published release is never changed by a run. The `--clobber` of the upload is gone: a
  run that finds a file of the same name already in the draft fails, and the file is removed from the draft by hand before the run is
  repeated. Check: `scripts/tests/workflows-test.sh`, which also fails on the previous file.
- **The lost-access path (SHOULD, `docs/deploy.md`).** With the compose example the host cannot reach the database (it is not published,
  and `db` resolves only on the compose network), so the second recovery path names the compose form,
  `docker compose -f compose.prod.yaml run --rm app create-admin`, which uses the example's `DATABASE_URL`. Check:
  `scripts/tests/deploy-doc-test.sh`, which also checks the confirmation and the loopback publication of the example, and fails on the
  previous guide.

Decisions taken where the second read was silent:

- `TASKEL_TLS_PROXY` accepts `1` only. Any other value is refused by name rather than read as unset, so a typo cannot pass. Its check runs
  after the https check of `TASKEL_PUBLIC_URL`, so the earlier message is unchanged for the same mistake.
- A folder stamped by another installation refuses uploads, and does not only skip the sweep: a file written there names no row of the
  other database, so that database's sweep would move it.
- The newest-row bound compares a file's last write with the `created_at` of the newest attachment row. A database without any row moves
  nothing, because nothing can be compared with its files.
- A crash orphan written after the newest row waits until a later upload commits a newer row. It costs one file of disk space, and it is
  never deleted by that.
- The stamp is claimed once per folder, and a refused upload may leave the stamp behind (it is written before the file, and it is not a
  stored file). The checks of an upload still run first, so a refused target writes nothing.
- `TASKEL_WEB_URL` keeps the origin rule of `TASKEL_PUBLIC_URL` for every listener, so a path or a query in it is refused on loopback too.
- **Checks, on the final tree.** `scripts/gate.sh all` PASS (fmt, clippy with warnings denied, the six self-tests of the server part, `server-test`
  with 952 tests at four threads: 440 unit and 512 integration, `standin-test`, `types`, typecheck, lint, format, the node tests and the build).
  `scripts/gate.sh e2e` PASS (109 browser tests). `scripts/gate.sh mcp` PASS (the Inspector check and the OAuth section). `scripts/gate.sh
  desktop` PASS (the shell's 22 tests, its debug build and the smoke). `scripts/gate.sh demo` PASS (thirteen screens and the video of the
  walk). `scripts/gate.sh docker` PASS, run last, after the one change of the Dockerfile (a comment): its checks include the refusal of the
  image without `TASKEL_TLS_PROXY`. Not run: `bundle` (the shell and its package did not change), `audit` (no dependency changed) and
  `mcp-claude` (it spends Claude usage and was not asked for).
