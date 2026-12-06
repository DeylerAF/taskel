# M1 — Identity and organisations

Users, client organisations, roles, sessions, invitations, personal access tokens, the audit trail, and the screens
to manage them. Follows `docs/SPEC.md`; where this file and the spec disagree, fix the spec.

Done means: `scripts/gate.sh all` and `scripts/gate.sh e2e` are green, every row of the permission table has an
allowed and a denied test, and a person can sign in as each of the four roles and only see what the table allows.

## Data model — migration `0002_identity.sql`

```sql
create table clients (
  id uuid primary key,
  name text not null check (length(btrim(name)) between 1 and 120),
  slug citext not null unique check (slug ~ '^[a-z0-9][a-z0-9-]{1,48}$'),
  is_active boolean not null default true,
  ai_enabled boolean not null default false,   -- may this client's ticket text be sent to an AI model
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now()
);

create table users (
  id uuid primary key,
  email citext not null unique,
  name text not null check (length(btrim(name)) between 1 and 120),
  password_hash text,                          -- null until an invite is accepted
  kind text not null check (kind in ('staff','client')),
  role text not null check (role in ('admin','member','client_admin','client_user')),
  client_id uuid references clients(id) on delete restrict,
  locale text not null default 'es' check (locale in ('es','en')),
  timezone text not null default 'America/Costa_Rica',
  is_active boolean not null default true,
  last_login_at timestamptz,
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now(),
  check ((kind = 'staff'  and role in ('admin','member')             and client_id is null)
      or (kind = 'client' and role in ('client_admin','client_user') and client_id is not null))
);
create index users_client_id_idx on users (client_id);

create table invites (
  id uuid primary key,
  user_id uuid not null references users(id) on delete cascade,
  token_hash text not null unique,
  purpose text not null check (purpose in ('invite','reset')),
  expires_at timestamptz not null,
  used_at timestamptz,
  created_by uuid references users(id) on delete set null,
  created_at timestamptz not null default now()
);
create index invites_user_id_idx on invites (user_id);

create table sessions (
  id uuid primary key,
  user_id uuid not null references users(id) on delete cascade,
  token_hash text not null unique,
  via text not null check (via in ('web','desktop')),
  user_agent text,
  created_at timestamptz not null default now(),
  last_seen_at timestamptz not null default now(),
  expires_at timestamptz not null,
  revoked_at timestamptz
);
create index sessions_user_id_idx on sessions (user_id);

create table api_tokens (
  id uuid primary key,
  user_id uuid not null references users(id) on delete cascade,
  name text not null check (length(btrim(name)) between 1 and 80),
  token_hash text not null unique,
  token_hint text not null,                    -- last 4 characters, for display only
  last_used_at timestamptz,
  expires_at timestamptz,
  revoked_at timestamptz,
  created_at timestamptz not null default now()
);
create index api_tokens_user_id_idx on api_tokens (user_id);

create table activity (
  id uuid primary key,
  at timestamptz not null default now(),
  actor_id uuid references users(id) on delete set null,
  via text not null check (via in ('web','desktop','api','mcp','assistant','system')),
  client_label text,                           -- e.g. the MCP client name
  entity_type text not null,
  entity_id uuid,
  action text not null,
  data jsonb not null default '{}'
);
create index activity_entity_idx on activity (entity_type, entity_id, at desc);
create index activity_actor_idx on activity (actor_id, at desc);
```

## Rules

- **Tokens**: 32 random bytes, base64url without padding, prefixed (`qds_` session, `qdp_` personal token, `qdi_`
  invite). Only the SHA-256 hex of the whole token is stored. Comparison is by hash lookup. Tokens are never logged.
- **Passwords**: Argon2id with the crate's recommended parameters; 10 to 200 characters; must differ from the
  email. Verification runs even when the email is unknown (a fixed dummy hash) so timing does not reveal accounts.
- **Login** fails with the same `unauthorized` error for an unknown email, a wrong password, a user without a
  password, an inactive user, or a user whose client is inactive. Five attempts for one email within 15 minutes
  give `rate_limited` (with `Retry-After`) until the window passes; the limiter is in memory inside `AppState`. An
  attempt counts when it starts (security review below). A password change checks its current password under the
  same limit, counted per account.
- **Sessions** last 30 days and slide: on use, when more than an hour has passed since `last_seen_at`, update it and
  push `expires_at` to now + 30 days, but never past 90 days after `created_at` (absolute cap). Logout revokes the
  session. A password change revokes the user's other sessions. Deactivating a user (or their client) revokes all
  their sessions and tokens.
- **Personal tokens** are for staff only and always expire: `expires_in_days` from 1 to 365, default 90. Shown once
  at creation. On REST they act with `via = api`; on `/mcp` (M2) with `via = mcp`.
- **Credential management needs a session.** `/auth/tokens*`, `/auth/sessions*`, `/auth/password`, `POST /users` and
  `POST /users/{id}/invite` (an invitation link is a credential) answer `forbidden` when the caller authenticated with
  a personal token, so a leaked token cannot mint an account or a link, nor outlive itself.
- **AI consent per client**: `clients.ai_enabled` (default false, editable by admins) says whether that client's
  ticket text may be sent to an AI model. M3 (MCP ticket tools) and M6 (assistant) enforce it; M1 only stores,
  exposes and edits it.
- **Security headers** on every response: `Referrer-Policy: no-referrer`, `X-Content-Type-Options: nosniff`,
  `X-Frame-Options: DENY`. Request logs record the path only, never the query string or a token.
- **Actor** extractor: resolves the bearer token by prefix, requires an active user and (for client users) an
  active client, and yields `Actor { user_id, kind, role, client_id, via, client_label, locale, tz }` with helpers
  `require_staff()`, `require_admin()`, `can_access_client(id)`. No token or a bad one: `unauthorized`.
- **Invites**: creating a user creates an `invite` (7 days); re-inviting an existing user creates an `invite` if they
  have no password yet, otherwise a `reset` (24 hours), and cancels their earlier unused ones. The link is
  `<TASKEL_WEB_URL>/invite/#token=<token>`: the token rides in the URL fragment, which browsers never send to a
  server, so it cannot land in access logs. `TASKEL_WEB_URL` is a new variable that defaults to `TASKEL_PUBLIC_URL`
  (development: `http://localhost:3000`). A client admin may re-invite only a client user who has no password: a reset is
  for staff, because its link signs the holder in. Accepting sets the password, marks the invite used, ends the
  account's sessions and personal tokens, and signs the user in.
- **Cross-tenant access** to a specific resource answers `not_found`, never `forbidden`, so existence does not leak. A
  duplicate e-mail address is `conflict` for every caller: it is the one existence signal of the users API, and the
  security review below records why it stays.
- **Safety rails**: an admin cannot deactivate or demote themselves; the last active admin cannot be deactivated or
  demoted (`conflict`); `kind` and `client_id` of a user never change after creation.
- **Activity**: every mutation below records one row (`user.created`, `user.updated`, `user.deactivated`,
  `user.activated`, `user.invited`, `client.created`, `client.updated`, `auth.login`, `auth.login_failed` with the
  email in `data` and no actor, `auth.password_changed`, `token.created`, `token.revoked`). Never store secrets.

## Permissions

| Action | admin | member | client_admin | client_user |
|---|---|---|---|---|
| Sign in, see and edit own profile, change own password, list and revoke own sessions | yes | yes | yes | yes |
| Create, list and revoke own personal tokens | yes | yes | no | no |
| List and read clients | yes | yes | no (own client arrives in `/auth/me`) | no |
| Create and edit clients | yes | no | no | no |
| List and read users | all | all | own client only | no |
| Create users and invite links | any | no | `client_user` in own client; a link only for a client user without a password | no |
| Edit a user (name, role, active) | any, within the safety rails | no | `client_user` in own client: name and active | no |
| Read the activity log | yes | yes | no | no |

## API (all under `/api/v1`, JSON, bearer auth unless marked public)

| Method and path | Body → response |
|---|---|
| `POST /auth/login` (public) | `{email, password, client: "web"\|"desktop"}` → `LoginResponse {token, user}` |
| `POST /auth/logout` | → 204 |
| `GET /auth/me` | → `MeDto {user, client}` (`client` null for staff) |
| `PATCH /auth/me` | `{name?, locale?, timezone?}` → `UserDto` |
| `POST /auth/password` | `{current_password, new_password}` → 204 |
| `GET /auth/sessions`, `DELETE /auth/sessions/{id}` | → `SessionDto[]` in a list envelope; 204 |
| `GET /auth/tokens`, `POST /auth/tokens`, `DELETE /auth/tokens/{id}` | `{name, expires_in_days?}` → `CreatedToken {token, item}`; list of `ApiTokenDto`; 204 |
| `POST /auth/invites/lookup` (public) | `{token}` → `InviteInfo {email, name, purpose, client_name}` |
| `POST /auth/invites/accept` (public) | `{token, password}` → `LoginResponse` |
| `GET /clients`, `POST /clients` | filters `q`, `active` → list of `ClientDto`; `{name, slug?}` → `ClientDto` |
| `GET /clients/{id}`, `PATCH /clients/{id}` | `{name?, is_active?, ai_enabled?}` → `ClientDto` |
| `GET /users`, `POST /users` | filters `kind`, `client_id`, `active`, `q` → list of `UserDto`; `{email, name, kind, role, client_id?, locale?, timezone?}` → `CreatedUser {user, invite_url}` |
| `GET /users/{id}`, `PATCH /users/{id}` | `{name?, role?, is_active?, locale?, timezone?}` → `UserDto` |
| `POST /users/{id}/invite` | → `{invite_url}` |
| `GET /activity` | filters `entity_type`, `entity_id`, `actor_id` → list of `ActivityDto` |

DTO fields: `UserDto {id, email, name, kind, role, client_id, client_name, locale, timezone, is_active,
has_password, last_login_at, created_at}`; `ClientDto {id, name, slug, is_active, ai_enabled, user_count,
created_at}`;
`SessionDto {id, via, user_agent, created_at, last_seen_at, expires_at, current}`; `ApiTokenDto {id, name,
token_hint, last_used_at, expires_at, created_at}`; `ActivityDto {id, at, actor_id, actor_name, via, client_label,
entity_type, entity_id, action, data}`. A missing slug is derived from the name. Invalid input is `validation` with
`fields`; a duplicate email or slug is `conflict`.

## CLI

- `taskel-server create-admin --email <e> --name <n>` reads the password from `TASKEL_ADMIN_PASSWORD` or stdin.
- `taskel-server seed` creates development data only when `users` is empty and `TASKEL_PUBLIC_URL` is a localhost
  URL: one admin, one member, clients "Acme" (`ai_enabled` on) and "Globex" (off), each with a `client_admin` and a
  `client_user`. Emails
  are `<role>@<org>.test` (`admin@taskel.test`, `member@taskel.test`, `admin@acme.test`, `user@acme.test`, …) and
  the password comes from `TASKEL_SEED_PASSWORD` (documented in `.env.example`). Tests and e2e use the same data.

## App

- **Auth**: `/login/` (email, password; errors for bad credentials and rate limit), `/invite/#token=` (reads the
  token from the fragment, shows who is invited, sets the password, signs in). After sign-in staff land on `/dashboard/` and client users on `/portal/`;
  both are simple welcome pages for now. A 401 from the API clears the token and returns to `/login/`.
- **Shells**: `(staff)` layout with a sidebar (Home, Clients, Users, Settings; later milestones add their entries, no
  dead links) and a top bar with the user menu (profile, language, theme, sign out). `(portal)` layout with a top
  navigation (Home, Users for `client_admin`, Settings). Each layout redirects the wrong kind of user to their home.
- **Staff pages**: `/users/` (table, search, filters by kind, client and active, create dialog, edit, activate or
  deactivate, new invite link), `/clients/` (table, create, edit, activate or deactivate), `/clients/view/?id=`
  (client detail with its users and "add user"). `member` sees these read-only: no create or edit controls.
- **Portal**: `/portal/users/` for `client_admin` (own company's users, invite, activate or deactivate).
- **Settings** (both kinds): `/settings/profile/` (name, language, time zone, change password),
  `/settings/sessions/` (list, revoke, current marked), `/settings/tokens/` (staff only: create, shown once with a
  copy button, list, revoke).
- An invite link is always shown in a dialog with a copy button (there is no email in the MVP).

## Tests

- **Server**: unit tests for token and password helpers; integration tests for every endpoint; the permission
  table as a matrix (each action × admin, member, client_admin of A, client_user of A, client_admin of B,
  anonymous); login failure modes and the rate limit; session sliding, logout, revocation on password change and
  on deactivation; invite lifecycle (lookup, accept, expired, used, superseded); safety rails; activity rows.
- **e2e** (new gate part `e2e`): Playwright with the installed Chrome, **headless only**
  (`channel: 'chrome'`, no browser download, no visible window). The run builds the export, starts the server on
  a spare loopback port with `TASKEL_STATIC_DIR=app/out` against a throwaway database, seeds it, runs the tests and
  stops everything. Flows: sign in as each role and land in the right home; admin creates a client and a user,
  the invite link is accepted in a fresh context and that user signs in; `client_admin` of Acme sees only Acme
  users; a `member` has no create controls; a staff user creates and revokes a personal token; language and
  theme switches persist. Screenshots of each main screen go to `target/e2e/screens/`.

## Parts

| Part | Scope | Owns |
|---|---|---|
| M1-A | Migration, auth core (tokens, passwords, limiter, `Actor`), `/auth/*` endpoints, activity service, their tests | `server/` |
| M1-B | Clients, users, invites management, activity endpoint, `create-admin`, `seed`, permission matrix tests, regenerated types | `server/`, `app/src/types/api/` |
| M1-C | Auth provider, login, invite, shells and guards, settings pages | `app/` |
| M1-D | Staff users and clients pages, portal users page | `app/` |
| M1-E | Playwright harness, e2e flows, the `e2e` gate part | `app/e2e/`, `app/playwright.config.ts`, `scripts/` |
| M1-F | Desktop sign-in proof (below) | `app/src/app/smoke/`, `scripts/desktop-smoke.sh` |

## Carried over from M0

- **API base URL** (M1-C): `NEXT_PUBLIC_API_URL` moves out of the root `.env` and `.env.example` into
  `app/.env.development`, so only `next dev` sees it. `scripts/gate.sh` must not export it into the app build, and
  the gate's `build` step fails if `app/out` contains `localhost:8787`. A production web build calls its own
  origin; the desktop app calls the saved server URL and offers `http://localhost:8787` as the suggestion.
- **Desktop sign-in proof** (M1-F): the nested harness cannot type or click, so the smoke build
  (`NEXT_PUBLIC_TASKEL_SMOKE=1`, used only by `scripts/desktop-smoke.sh`) includes a `/smoke/` page that signs in with
  the seed admin, calls `/auth/me` and prints `SMOKE PASS` or `SMOKE FAIL <reason>`. The script starts the server
  on a spare loopback port against a throwaway seeded database, builds the smoke variant pointing at it, opens the
  window on `/smoke/`, and passes only if the page shows `SMOKE PASS` and the database has an `auth.login` activity
  row with `via = desktop`. That proves a CORS preflight and an authenticated JSON call from the webview origin.
  The page is absent from normal builds, and it is exempt from i18n.

## Decisions

Taken where this file was silent, with the rules of `docs/SPEC.md` section 3 as the base. Each decision is listed where
it applies, so that M1-B to M1-F build on the same behaviour.

### M1-A

- **Crates** (latest stable on 2026-11-13): `argon2` 0.6.0 (`Argon2::default()`, Argon2id), `sha2` 0.11.1, `base64`
  0.23.1 (URL-safe, no padding), `rand` 0.10.3 (`rand::fill`, the thread CSPRNG), `chrono` 0.4.45 and `chrono-tz` 0.10.4,
  `uuid` 1.29.2 (`v7`). sqlx gets the `chrono`, `json` and `uuid` features; ts-rs gets `chrono-impl`, `uuid-impl` and
  `serde-json-impl`; tower-http gets `set-header`. The test build needed no profile override: the whole server suite
  takes about 45 seconds.
- **Migration** `0002_identity.sql` is the SQL of this file, unchanged, with comments added.
- **Tokens**: `qds_` session, `qdp_` personal, `qdi_` invite, each followed by 43 base64url characters (32 random
  bytes). The database keeps the SHA-256 hex of the whole token. `token_hint` is the last four characters. A value
  with an unknown prefix or a wrong length is `unauthorized` before any query.
- **Passwords**: 10 to 200 characters, counted as Unicode characters. The new password must differ from the e-mail
  address, ignoring case. Hashing and checking run on a blocking thread. An unknown account, or one without a password,
  is checked against a fixed dummy hash, so the timing does not show which e-mail addresses exist.
- **Login**: the request needs `client` (`web` or `desktop`); the e-mail is trimmed and matched without regard to case.
  Every failure answers `unauthorized` and counts towards the limiter, including an inactive account or client with the
  right password. The limiter key is the trimmed, lower-cased address; its window is 15 minutes with five failures
  allowed, and it lives in `AppState`. A refused attempt is not counted, so it does not extend the lock. Each attempt
  is counted when it starts, not when it fails (security review below), and a successful sign-in clears the count of
  its address. `Retry-After` is the number of seconds until the oldest counted failure
  leaves the window (at least 1). Refused attempts write no activity row; failures write `auth.login_failed` with the
  address in `data` and `entity_id` set to the account when the address has one.
- **Sessions**: 30 days from the last use, refreshed at most once per hour, never past 90 days after `created_at`.
  `user_agent` is kept up to 512 characters. The session list shows only open sessions (not revoked, not expired),
  most recently used first; `current` marks the caller's session. Revoking a session the caller already revoked
  answers 204; another person's session, an unknown id or a malformed id answers `not_found`.
- **Logout** revokes the session. A request with a personal token has no session to end, so logout answers 204 and
  changes nothing; personal tokens are revoked through `/auth/tokens`.
- **Password change** needs a session. Both fields are checked before anything is answered (`current_password` and
  `new_password`). It revokes every other session of the account and keeps the current one. Personal tokens stay valid.
- **Accepting an invitation** (and so a reset) sets the password, uses the link up, revokes every open session and
  personal token of the account and signs the person in. It writes `auth.password_changed` and `auth.login`. The body takes an optional
  `client` (`web` by default), an addition to the contract for the desktop app. A password that fails the rules is
  refused before the link is used, so the same link can be used again.
- **Invitations**: issuing a link removes the account's earlier unused links, so only the newest one works. A user with
  a password gets a `reset` for 24 hours, anyone else an `invite` for 7 days. An inactive account gets `conflict`. Every
  unusable link (malformed, unknown, used, expired, superseded, or an account or client that cannot sign in) answers
  `not_found`, so the answer does not say which it was. The link is `<TASKEL_WEB_URL>/invite/#token=<token>`.
- **Personal tokens**: staff in a session only (`forbidden` for client users and for any token). `expires_in_days`
  is 1 to 365 and defaults to 90; the name is 1 to 80 characters. Creation answers 201 with the token once. The list
  shows live tokens only (revoked ones are hidden; expired ones are still listed with their expiry). Revoking an
  already revoked token answers 204. `last_used_at` is written at most once a minute.
- **Credential management needs a session**: `/auth/tokens*`, `/auth/sessions*`, `/auth/password`, `POST /users` and
  `POST /users/{id}/invite` answer `forbidden` for a personal token (the security review below adds the last two). The handlers check it before they parse an id, so a malformed id still gets `forbidden`.
  `PATCH /auth/me` and `GET /auth/me` are open to every actor.
- **Actor** adds `credential` (the id of the session or of the token) to the fields of the spec, because the session
  rule needs it. `tz` is the account's time zone, parsed. `via` is the session's `web` or `desktop`, or `api` for a
  personal token; M2 maps MCP calls to `mcp`.
- **Lists** take `limit` (default 50) and `offset`. A `limit` above 200 is reduced to 200. A `limit` below 1, a negative
  offset or a value that is not a number is `validation` (422). Each list has its own generated envelope:
  `SessionList`, `ApiTokenList`, `ActivityList` (ts-rs does not export generic envelopes).
- **Request bodies**: a body that is not JSON, has the wrong types or an unknown field is `validation` with no entries
  in `fields`, because the body cannot name the field reliably. A body over the limit is `payload_too_large`. A path id
  that is not a UUID is `not_found`. Optional request fields are generated as `field?: T | null`.
- **Security headers** (`Referrer-Policy: no-referrer`, `X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY`)
  are added by the outermost layer, so every answer has them, including the static pages and the 413 and 405 answers.
- **Profile**: `PATCH /auth/me` records `user.updated` with the names of the fields that changed (`name`, `locale`,
  `timezone`), and nothing when nothing changed. Time zones are stored in their canonical IANA name.
- **Configuration**: `TASKEL_WEB_URL` defaults to `TASKEL_PUBLIC_URL` and loses any trailing slash. `.env.example` sets
  `http://localhost:3000`. A local `.env` made before M1 needs that line too, or invitation links point at port 8787.
- **Services for M1-B** (checked where they take an `&Actor`):
  - `users::create(db, actor, CreateUser, web_url, now)`: needs a session; admins create any user; a client admin creates a
    client user in their own client, and another client is `not_found`; members and client users get `forbidden`. It writes
    `user.created` and `user.invited` in one transaction. Its `web_url` argument is `Config::web_url`.
  - `users::bootstrap(db, NewUser, now)`: no actor, for `create-admin`, `seed` and the tests. It is logged with the
    `system` via and no actor.
  - `invites::issue(conn, user_id, created_by, web_url, now)`: used by `POST /users/{id}/invite`.
  - `auth::revoke_user_credentials(conn, user_id, now)` and `auth::revoke_client_credentials(conn, client_id, now)`:
    deactivation (M1-B) must call them in the same transaction as the change, and must write `user.deactivated`.
  - `clients::insert(conn, name, slug, now)` writes no activity row, so the M1-B client endpoints must record
    `client.created` and `client.updated` themselves.
  - `activity::list(db, actor, Filter, Page)` is staff only; `activity::record` writes one row on a transaction.
- **Errors**: `AppError::RateLimited` carries `retry_after_secs`; `AppError::field(name, message)` builds a one-field
  validation error; `error::unique_violation` turns a unique-key failure into `conflict`.
- **Tests** freeze no clock. Rules that depend on time (refresh, cap, expiry, the limiter window) are checked by
  setting the timestamps in SQL or by passing `now` into the pure helpers, so nothing sleeps.

### M1-B

- **Crates and migrations**: none added; `0002_identity.sql` is unchanged. Creations answer 201 (`POST /clients`,
  `POST /users`), like `POST /auth/tokens`; the other endpoints answer 200.
- **Configuration**: `TASKEL_SEED_PASSWORD` and `TASKEL_ADMIN_PASSWORD` are read as set, never trimmed; an empty value is unset,
  and both are redacted in `Debug`. `TASKEL_WEB_URL` is in `.env.example` and in the local `.env`, with
  `TASKEL_SEED_PASSWORD` (a development value).
- **Order of the checks** where the table is silent, applied to every item endpoint: an account or client that does
  not exist, or lies outside the caller's scope, answers `not_found` (cross-tenant access, whatever the role); then a
  role without the permission answers `forbidden`; only then are the values validated, so an unauthorised caller learns
  nothing about them. A body with an unknown field is `validation` with an empty `fields` object.
- **Scope**: staff see every client and every account. A client admin sees its own client's accounts (and no client
  record: its own client arrives in `/auth/me`, so `GET /clients/{own}` is `forbidden`). A client user sees no list
  and no account. Clients are created and edited by admins only.
- **Client slugs**: a missing or blank `slug` is derived from the name (lowercase letters and digits, every other run
  of characters becomes one hyphen, at most 49 characters); a name that leaves no valid slug is `validation` on
  `slug`. A given slug is lowercased and must be 2 to 49 characters: lowercase letters, digits and hyphens, starting
  with a letter or digit. The slug never changes.
- **Client edits**: `PATCH /clients/{id}` takes `name`, `is_active` and `ai_enabled`. Deactivating a client revokes
  the sessions and personal tokens of its users in the same transaction. `clients::insert` takes `ai_enabled` (the
  seed needs it); the API creates clients with AI consent off.
- **User edits**: admins change `name`, `role`, `is_active`, `locale` and `timezone`. A client admin changes `name` and
  `is_active` of a client user of its own client; a `role`, `locale` or `timezone` change, or any other target, is
  `forbidden`. A role must fit the kind of the account (`validation` on `role`). Changing a role does not revoke
  sessions: the role is read on every request.
- **Safety rails** (`conflict`): an admin cannot deactivate or demote their own account, and the last active admin
  cannot be deactivated or demoted. The last-admin guard counts the other active staff admins; with an active admin as
  the caller, over HTTP it is reached only through the self rule, so the service test calls it with a hand-built actor.
- **Activity rows** (one per kind of change per request, in the request's transaction): `user.updated` with
  `{fields}` for the name, role, locale and time zone that changed; `user.deactivated` and `user.activated` with `{}`
  (deactivation revokes the credentials first, in the same transaction); `user.invited` with `{purpose, expires_at}`
  for each new link; `client.created` with `{slug}`; `client.updated` with `{fields}` (`name`, `is_active`,
  `ai_enabled`). A refused request writes nothing, and a PATCH without a real change writes nothing.
- **Invitation links**: `POST /users/{id}/invite` answers `{invite_url}`. Admins invite any account; a client admin a
  client user of its own client who has no password; anyone else gets `forbidden`, and so does a reset of an account
  with a password for a client admin (security review below). `invites::issue` refuses an account that cannot sign in
  (an inactive user, or a user of an inactive client) with `conflict`, so `POST /users` for such a client also writes
  nothing, because its transaction rolls back.
- **User list**: `kind`, `client_id`, `active` and `q` filter it (`q` matches the name or the e-mail address, without
  regard to case; `\`, `%` and `_` are literal characters; a blank `q` is no filter). It is ordered by name, then id.
  A client admin asking for another client's `client_id` gets `not_found`.
- **Operator commands**: `taskel-server create-admin --email <e> --name <n>` takes the password from
  `TASKEL_ADMIN_PASSWORD` or else from one line of standard input (a prompt on standard error when it is a terminal; the
  line is not hidden). It runs `migrate` first and writes the account, its password hash and `user.created` (via
  `system`) in one transaction; the password must pass the rules against the e-mail address before anything is written;
  an address in use is `conflict`. The admin gets locale `es` and time zone `America/Costa_Rica`.
- **`seed`** (`server/src/seed.rs`): refusals, checked in this order before anything is written: `TASKEL_PUBLIC_URL` is not a
  localhost URL (host `localhost`, `127.0.0.1` or `[::1]`, any port or path; user information is refused); the seed
  password is unset; the password breaks the rules against one of the development addresses; the database already has
  users. Then one transaction with `users` locked (`SHARE ROW EXCLUSIVE`) creates the two clients (`acme` with AI
  consent, `globex` without) and the six accounts of the SPEC, all with the seed password (hashed once), locale `es`,
  time zone `America/Costa_Rica` and `system` activity rows. The output lists addresses and roles, never the password.
- **Errors on the command line**: `main` writes the error to standard error and exits with 1. A validation error lists
  its fields (`AppError::describe`).
- **Tests**: `tests/api/permissions.rs` is the matrix (each row an action, each column a caller: admin, member, client
  admin of A, client user of A, client admin of B, anonymous; a row that changes its target creates one target per
  caller; a permitted input refused on its value answers 422, which proves the permission check passed). The other
  files of M1-B cover the lists, edits, rails, deactivation, invitations, activity rows, the seed refusals and the
  `create-admin` path. Helpers open sessions directly with `sessions::open`, so the matrix needs no password hashing.

### M1-C

- **Routes**: `(auth)` holds `/login/` and `/invite/` (frame: top bar with language and theme). `(staff)` holds
  `/dashboard/`, `(portal)` holds `/portal/`. The settings (`/settings/profile/`, `/settings/sessions/`,
  `/settings/tokens/`) have one address for both kinds, so they live in `(account)`, whose layout picks the staff
  sidebar or the client top navigation by kind. `/settings/` opens the profile. `/` redirects by session and kind.
  Staff (`admin`, `member`) and clients (`client_admin`, `client_user`) both reach `/settings/` through the same guard.
- **Navigation**: the staff sidebar and the client top navigation list Home and Settings only. The Clients and Users
  entries (and the Users entry of `client_admin`) arrive with their pages in M1-D, so no entry leads to a missing page.
- **Guards**: `RouteGuard` (`components/auth/route-guard.tsx`) renders its children only for an authenticated person
  of the rule's kind. An anonymous visitor goes to `/login/`; a person of the other kind goes to their own home. While
  the session is checked it shows a placeholder. When the server cannot be reached with a stored session, it shows a
  retry card and keeps the session.
- **Session state**: `useAuth()` exposes `status` (`starting` until the browser is read, then `anonymous`, `loading`,
  `authenticated` or `unreachable`), `user`, `client`, `signIn`, `signOut`, `replaceUser` and `retry`. `/auth/me` is
  cached per server address and token. Cached answers are dropped at sign-in, at sign-out and when the server ends the
  session. `useCurrentUser()` serves components below a guard.
- **401**: a call that is not public and answers 401 while a token is stored forgets that token. The public calls
  (sign-in, invitation lookup and accept) send no token and never clear one.
- **Sign-in**: `client` is `desktop` in the desktop app and `web` otherwise. A wrong password and an unknown address show
  one text. `Retry-After` is shown when the browser can read it. The server does not expose that header to other
  origins (CORS), so the dev web app shows the generic text. Exposing it is a server change for later.
- **Invitations**: the token is read from the fragment once, on the client, and the fragment is removed from the
  address bar (`history.replaceState`); the token stays in memory. Any link that cannot be used (`not_found`) shows one
  text, because the API does not say which reason applies. The reset and invitation headings follow `purpose`.
- **Messages from the server are never shown**: the error code picks the translated sentence (`lib/api/errors.ts`).
  Browser checks mirror the server's rules: 10 to 200 characters for a password and not the e-mail address (ignoring
  case), 1 to 120 characters for a name, 1 to 80 for a token name, 1 to 365 days for a token. Field answers that remain
  (for example a wrong current password) are matched to their field.
- **Language and theme**: the language is kept on the device (`qd.locale`). A signed-in person's choice is also saved on
  the profile (`PATCH /auth/me`), and the profile language applies at sign-in and on every visit. The theme stays on the
  device (next-themes). Dates use the locale and the account's time zone; the zone list is
  `Intl.supportedValuesOf('timeZone')` plus the account's own zone.
- **Sessions**: the session that made the request is marked and has no revoke button (signing out ends it). Revoking
  another session asks first. Lists take `limit=200`; M1-C has no pagination controls.
- **Personal tokens**: the new value is shown once, in the same panel, with a copy button; it is gone when dismissed or
  when the page is left. Revoking asks first. The page is for staff only; a client user who opens it goes to the profile.
- **Password change** ends the other sessions of the account on the server; the sessions list is refreshed after it.
- **Desktop server address**: the form is on the sign-in page and shows in the desktop app only. The desktop default
  stays `http://127.0.0.1:8787` (M0-C). `localhost:8787` is the development value of `app/.env.development`, so it
  appears in `next dev` only; a production literal would fail the gate's check of the export.
- **API base URL (carried over from M0)**: `NEXT_PUBLIC_API_URL` moved to `app/.env.development` (`.gitignore` negates
  `.env*` for that one file) and out of `.env` and `.env.example`. `scripts/gate.sh` unsets it before any step, and the
  `build` step of `app` fails when `app/out` contains `localhost:8787` (`app_build`).
- **Not found**: `/404` and any unknown address show a translated page (`app/src/app/not-found.tsx`), not the English
  default of Next.js.
- **Dependencies**: none added. The dropdown menu, the alert dialog and the table are written in the shadcn style of
  the existing primitives on the `radix-ui` package already installed.
- **Checks run**: `scripts/gate.sh app` is green (typecheck, lint, format, build; the build check passed). Against the
  server on `127.0.0.1` with the seeded accounts, 27 requests of the screens' calls passed: sign-in and its failure
  modes, profile edit, sessions, personal tokens (create, list, the 422 for 400 days, revoke), an invitation link
  (issue, lookup, unknown link, weak password refused, accept, reuse refused), the client user's 403 on tokens, logout,
  and the wrong current password. The export serves `/login/`, `/invite/`, `/dashboard/`, `/settings/profile/`, and
  `/nope/` answers 404. The screens were not opened in a browser; the end-to-end flows belong to M1-E.

### M1-D

- **Routes and navigation**: `/users/`, `/clients/` and `/clients/view/?id=` are staff pages in `(staff)`; `/portal/users/`
  is in `(portal)`. The staff sidebar lists Home, Clients, Users and Settings. The client top navigation lists Home,
  Users (client administrators only) and Settings. `AppShell` reads the signed-in account itself (`useCurrentUser()`), so
  the layouts no longer pass the kind, and the role can decide the entries.
- **Who sees what**: administrators and members both reach the staff pages. A member sees the same lists and the client
  detail with no create, edit, invite or activate control and no actions column. `/portal/users/` is for `client_admin`;
  a client user who opens it goes to `/portal/` (the page checks the role on the client).
- **Lists**: each list asks for 200 rows (the server maximum) and has no pagination controls. When the total is larger,
  a line says how many rows are shown and asks for narrower filters. Text search waits 300 ms after the last keystroke.
  Filters are page state, not part of the address. The status filter sends `active` only for `active` or `inactive`.
  A list keeps its previous rows while a new filter loads (`keepPreviousData`).
- **Query hooks**: `src/hooks/use-users.ts` and `src/hooks/use-clients.ts`, with the keys `['users', filters]`,
  `['clients', filters]` and `['clients', id]`. Account changes invalidate `['users']`. A new account also invalidates
  `['clients']`, because it changes the user count of its client. Lists and details retry only when the server cannot be
  reached (twice), so `not_found` and `forbidden` show at once (`lib/api/query.ts`).
- **Create user (administrators)**: email, name, type, role and, for a client account, the client. The client choice
  offers active clients only, because the server refuses an invitation for an inactive client. Language and time zone are
  not asked: the new account gets the server defaults (`es`, `America/Costa_Rica`) and its person changes them on the
  profile.
- **Create client user**: from the client detail page (an administrator; role client admin or client user) and from
  `/portal/users/` (a client admin; role client user, shown as text). Both create in the client of the page, and nothing
  else can be chosen.
- **Edit user**: name, role and the active switch. An administrator changes the role of any account but never their own;
  the own account keeps its role and stays active, so its controls are disabled and the dialog says why. A client admin
  changes only the name and the active switch of a client user, and sees the role as text. Only the fields that changed
  are sent.
- **Deactivation**: a row's Deactivate button asks first, and the question says that sessions and personal tokens end.
  The active switch in the edit dialog does not ask, but its hint says the same. Activate asks nothing. An administrator
  has no deactivate action on their own row.
- **Invitation links**: "New link" calls `POST /users/{id}/invite` and the server decides the kind: an invitation for
  an account without a password, a reset otherwise. The button is hidden for accounts that cannot sign in (an inactive
  account, or an account of an inactive client), and in the portal also for an account that has a password. The link appears in a dialog with a copy button. Closing the dialog
  forgets it, so the dialog text says that it is shown only this time.
- **Clients**: create asks for a name and an optional identifier. A blank identifier is derived from the name by the
  server; a given one is checked here with the server's rule (2 to 49 characters: lowercase letters, digits and hyphens,
  starting with a letter or a digit; `lib/accounts.ts`). The edit form holds the name, the AI consent switch and the active
  switch. The identifier is shown and never editable. Activate and deactivate are row and page buttons, and deactivating
  asks first.
- **Client detail**: `/clients/view/?id=`. An identifier that is not a UUID, or that names no client, shows the
  not-found text. The page reads the client and its users (`client_id` filter, 200 rows). "Add user" is for
  administrators and is disabled while the client is inactive.
- **Errors**: server messages are never shown; the code picks the sentence. `conflict` has its own sentence where its
  meaning differs: a save of a user (the rails), an account creation (duplicate address or inactive client), an
  invitation link (the account cannot sign in) and a client identifier (already taken). `errorMessageKeyWith` picks them.
- **Own name**: saving the own name in the dialog updates the cached account, so the top bar and the greeting follow.
- **Dialogs and switches**: new shadcn-style `Dialog` and `Switch` in `components/ui/` on the `radix-ui` package already
  installed. A dialog's form lives inside its content, so every opening starts with fresh values.
- **Dependencies**: none added. `lib/accounts.ts` holds the account kinds, the roles per kind, the status filter and the
  identifier rule that the screens share. `isOneOf` (`lib/validation.ts`) narrows select values.
- **Checks run**: `scripts/gate.sh app` green (typecheck, lint, format, build; the export has the four new routes and no
  `localhost:8787`). An API check of the calls these screens make ran against a server on `127.0.0.1`, on a throwaway
  database seeded with the development accounts (not the development database): 74 requests, each with its expected
  status, and 21 checks of response fields, for the admin, the member, the client admin of Acme and the client user of
  Acme. They cover filters, creation, edits, the safety rails, invitation links, and the forbidden and not-found answers.
  All passed. The screens were not opened in a browser; the
  end-to-end flows belong to M1-E.

### M1-E

- **Versions and browser**: `@playwright/test` 1.65.0 (`^1.65.0` in `app/package.json`). pnpm resolved 1.65.0 and not
  1.65.1, which was published a few hours before the install, so the newest release that passes the release-age policy
  of this workspace is used (SPEC section 4, M0-B). Chrome is the installed Google Chrome (`/opt/google/chrome`) through
  `channel: 'chrome'`, headless only (`headless: true` in `app/playwright.config.ts`); `PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1`
  is set for every Playwright call, so no browser is downloaded.
- **Orchestration in `scripts/e2e.sh`**, a bash script like `desktop-smoke.sh`, not Playwright's `webServer`: one place
  owns the database, the server and their cleanup. A trap stops the server and drops the database on every exit, also
  when a test fails; an interrupt (INT, TERM, HUP) exits with 130 and still cleans up.
- **Throwaway database** `qd_e2e_<unix time>_<pid>`, created and dropped through `docker compose exec db psql` (the
  drop uses `WITH (FORCE)`, after the server has stopped). The server and the seed use `DATABASE_URL` of `.env` with the
  database name replaced.
- **Server**: a free loopback port chosen by the script. `TASKEL_PUBLIC_URL`, `TASKEL_WEB_URL` and `TASKEL_CORS_ORIGINS` are that
  origin, so invitation links point at the server under test. `ANTHROPIC_API_KEY` and `TASKEL_ADMIN_PASSWORD` are removed
  from its environment, `TASKEL_STATIC_DIR` is `app/out` and `TASKEL_DATA_DIR` is under `target/e2e`.
- **Seed and password**: `taskel-server seed`, with the password of `TASKEL_SEED_PASSWORD` from `.env`. The script
  stops with `FAIL` before anything starts when that value is unset. The tests read the same value.
- **Order and isolation**: one worker, no retries, no full parallelism, because the tests share one database. Every test
  starts in a new browser context. The flows drive the screens; setup that is not the subject of a flow (a staff member
  with a known password, a personal token, the invitation of a screen) goes through the API (`app/e2e/support/api.ts`).
- **The seeded accounts keep their state**: no test changes their password, language, theme or status. The language and
  theme test uses a staff member of its own, and the rate-limit test a fresh address, so each seeded account gets at most
  one failed sign-in (the limiter counts five failures per address).
- **Screenshots**: `target/e2e/screens/NN-<screen>.png`, full page, recreated on every run. They cover the sign-in, the
  invitation (valid and unusable), the not-found page, the staff home, users, clients, the client detail, the three
  settings sections, the member's users, the client home and the client's users.
- **Gate**: `e2e` is opt-in like `desktop`; `all` stays `server` + `app` (SPEC section 6). The part builds the export
  itself and applies the same `localhost:8787` check as the `app` build.
- **Layout fixes from the screenshot review** (the tests passed before them; the screens showed these):
  - Users tables (`components/users/user-table.tsx`): an address broke inside a word (`acme.te` and `st`). It may now
    break only after `@` and `.`, through `<wbr>` elements, so copying the text copies the address unchanged. The
    actions column has a minimum width, so two of its three buttons share a line instead of stacking.
  - Settings tables (`components/settings/sessions-panel.tsx`, `tokens-panel.tsx`): the date columns did not wrap and
    the agent text did not truncate inside its cell, so the table was wider than its card and the revoke action sat
    outside it. The dates wrap now, and the device block has a width. The screens test checks that the first revoke
    action is in the viewport of both pages.
- **Wording**: no change. The Spanish texts of the screens reviewed (sign-in, users, client detail, profile, sessions,
  tokens, invitation) read correctly. The server status card on the sign-in page shows the server address, as M0 decided.
  The English texts are checked by the preferences test, not by the screenshots.
- **Checks run**: `scripts/gate.sh e2e` green (18 tests, about 35 s of browser time). The four screenshots named by
  the milestone (sign-in, users, client detail, profile) were read after the run.

### M1-F

- **Where the page lives**: `app/src/app/smoke/page.smoke.tsx`, not `page.tsx`. `next.config.ts` adds `smoke.tsx` to
  `pageExtensions` only when `NEXT_PUBLIC_TASKEL_SMOKE=1`, so the file is a route in the smoke build alone. Other builds
  still type-check and lint it, but generate no `/smoke/` route and no file. The page is exempt from i18n: its English
  words are the verdict that the script reads.
- **Export location**: with `output: 'export'`, a `distDir` other than `.next` is the export directory. The smoke build
  sets `distDir` to `TASKEL_SMOKE_EXPORT_DIR` (`../target/desktop-smoke/out`, relative to `app/`) and refuses to run without
  that variable, so `app/out` never holds the smoke variant.
- **Shell build**: `scripts/desktop-smoke.sh` runs `cargo build -p taskel-desktop --features smoke,tauri/custom-protocol`
  with `CARGO_TARGET_DIR=target/desktop-smoke/cargo` and a `TAURI_CONFIG` patch: the production window with `url` set to
  `smoke/`, and `build.frontendDist` set to the smoke export. Cargo runs no `beforeBuildCommand`, so no production export
  is written. `tauri/custom-protocol` is required: without it the window loads `devUrl` (`tauri-macros` sets `dev` to
  `!custom-protocol`). The Tauri CLI adds the feature for `tauri build`; plain cargo does not. The own target directory
  keeps `target/debug/taskel-desktop` the production binary. The first smoke run compiles Tauri's dependencies again.
- **The one command**: `smoke_report(line)` in `app/src-tauri/src/main.rs`, compiled only with the feature `smoke`. It
  prints `SMOKE PASS` or `SMOKE FAIL <reason>` on one line and nothing else. No capability is added: Tauri 2.12 accepts
  app commands from a local origin when the app has no ACL manifest (`tauri/src/webview/mod.rs`). This is the one
  exception to the "no commands" rule of SPEC section 5, and only the smoke build has it.
- **Sign-in**: the page calls `login()` (`lib/api/auth.ts`) with the account `admin@taskel.test` and `client: 'desktop'`,
  then `GET /api/v1/auth/me` with the token, passed in the request and not stored (no `qd.token` in the webview). It
  passes only for a staff account with role `admin` and no client. A failure reports the error code and the HTTP status,
  never the server's message.
- **Password of the run**: `secrets.token_urlsafe(24)`, made for each run. It goes to the seed (`TASKEL_SEED_PASSWORD`) and
  into the smoke build (`NEXT_PUBLIC_TASKEL_SMOKE_PASSWORD`). It works only for the throwaway database, which the script
  drops at exit. The smoke export keeps the value under `target/desktop-smoke/out` (git-ignored).
- **Server**: a spare loopback port chosen by the script, not 8787; the throwaway database `qd_smoke_<time>_<pid>`,
  created and dropped in the development container as `scripts/e2e.sh` does; the three Tauri origins in
  `TASKEL_CORS_ORIGINS`; no static export and no assistant key. The server runs outside the harness, as before. The seed
  runs after the server has migrated the database. The M0-C check of `GET /api/v1/meta` is replaced by the checks below.
- **Verdict**: the script cannot read the page text, so it passes only when all four hold: (1) the shell's output has
  the verdict line `SMOKE PASS` (the page passes it through `smoke_report`); (2) the screenshot shows the verdict colour
  (`#107a4a` for a pass, `#b42318` otherwise) in at least 40 % of its sampled pixels; (3) the server log has `OPTIONS`
  (the preflight), `POST` (sign-in) and `GET /api/v1/auth/me`, each answered 200 (the request spans carry the method and
  the path, never the query string); (4) the database has an `auth.login` row with `via = desktop`. The screenshot is
  saved also when the page reports nothing, so a failed run shows what the window displayed.
- **Screenshot**: before the capture the script runs `hyprctl dismissnotify`. Hyprland's own start-up notification of the
  nested compositor was drawn over the top edge of the window. The command reaches the nested compositor only, because
  the harness sets its signature. The blank-screenshot check of M0-C still applies.
- **Dependencies**: none added. The `smoke` feature and the `tauri/custom-protocol` feature are the only build options.
- **Checks run**:
  - `scripts/gate.sh desktop` green: `tauri-build` 9.6 s, `smoke` 16.9 s. `target/desktop-smoke/window.png` was read
    after the run: a green page with `SMOKE PASS`, the server address and `admin@taskel.test (admin, through the
    desktop sign-in)`. Tesseract read the same words.
  - Negative control: with the page temporarily expecting the role `member`, the page reported `SMOKE FAIL
    /api/v1/auth/me did not answer for the seed administrator`, the screenshot was 97 % in the failure colour and the
    script exited 1. The page was then restored byte for byte, and the gate passed again.
  - The production build has no `/smoke/` directory and none of the smoke strings in `app/out`; the production binary
    `target/debug/taskel-desktop` has no `smoke_report`; `app/out` has no `localhost:8787`.
  - `scripts/gate.sh all` green afterwards (fmt, clippy, test 37.1 s, types, typecheck, lint, format, build), and again
    after the last edit of the smoke script and after the negative control.

### Verification (M1 verifier, 2026-11-13)

- **Permission matrix**: every row of the table has an allowed and a denied case over REST. Three rows lacked a test
  for each caller and were added to `tests/api/permissions.rs`: sign-in for each of the four roles (the right
  password opens the account, a wrong one answers `unauthorized`), revoking one's own session (allowed for every role,
  a session of another person is `not_found` for every role, anonymous `unauthorized`), and revoking one's own personal
  token (admins and members allowed, client users `forbidden`, a token of another person `not_found` for staff).
- **Security headers on static answers**: `tests/api/static_files.rs` checks the three headers on the index page, the
  404 page and an unknown API path next to the web app. The check is `common::assert_security_headers`, shared with
  `tests/api/headers.rs`.
- **No secrets in logs**: the server tests install no tracing subscriber, so their output holds no log lines. The check
  therefore ran the whole browser suite against the real server at `RUST_LOG=trace`: `target/e2e/server.log`,
  `seed.log` and `playwright.log` hold no `qds_`, `qdp_` or `qdi_` value and no seed password, and every request span
  carries the method and the path only. A static search of every log call in `server/src` finds no token, password or
  invitation link.
- **Build and i18n**: the production export has no `/smoke/` route, no smoke string and no `localhost:8787`; `es.json`
  and `en.json` hold the same 253 keys.
- **Open, not done here** (`docs/milestones/M1-followups.md`, owner-approved for after this workflow): the
  `Cache-Control: no-store` headers on credential answers, the `audit` gate part, the README, and the local `.env` line.

### Security review (M1, 2026-11-13)

A read-only review raised eight findings. Each was checked against the code. Each fix has a test that fails without it;
the item names the test.

- **Personal tokens cannot mint (fixed)**: `POST /users` and `POST /users/{id}/invite` need a session, so a personal token
  gets `forbidden` before anything is read or written. Accepting an invitation ends the account's personal tokens as well
  as its sessions, because a link answers a forgotten or compromised password. Tests:
  `permissions::a_personal_token_cannot_create_accounts_or_issue_invitation_links`,
  `invites::a_reset_ends_the_personal_tokens_of_the_account_too`.
- **Client admins issue first-password links only (fixed)**: a client admin may invite a client user who has no password.
  A reset of an account with a password is `forbidden` for it, because the link signs its holder in: a client admin could
  otherwise take over a colleague's account. The portal hides "New link" for such accounts. Test:
  `permissions::a_reset_link_for_a_client_user_with_a_password_is_for_staff_only`.
- **Attempts are counted when they start (fixed)**: the limiter used to check before the first await and count the failure
  only after the Argon2 check, so overlapping attempts all passed. `LoginLimiter::begin_attempt` checks and counts in one
  step under its lock; a successful attempt calls `reset`. A refused attempt is still not counted. Tests:
  `login::overlapping_attempts_for_one_address_get_five_checks_between_them` and the unit test
  `attempts_are_counted_when_they_start_not_when_they_fail`.
- **Password change guesses are limited (fixed)**: `POST /auth/password` counts its current-password checks per account
  (key `user:<id>`) under the same five-in-fifteen-minutes rule, and a right current password clears the count. The
  sign-in limit of the address is a separate key and is not touched. Tests:
  `login::guessing_the_current_password_through_a_session_is_limited_per_account` and
  `login::a_right_current_password_clears_the_guesses_of_the_account`.
- **One spelling, one counter (fixed)**: e-mail addresses must be ASCII (`validation::email`). Lowercasing an ASCII address
  folds case exactly as the `citext` column does; before, `ANİ@…` got a counter of its own, so the counters multiplied.
  A non-ASCII address is now a `validation` error wherever an address is read: sign-in, account creation and the password
  rules. The development database has no such address (checked 2026-11-13); an account that had one would have to be
  renamed to sign in again. Tests: `login::every_spelling_of_one_address_shares_one_count_and_a_non_ascii_one_is_no_address`
  and the unit test `validation::tests::emails_are_ascii_so_that_each_address_has_one_spelling_for_the_limiter`.
- **Hashing and the limiter table are bounded (fixed in part)**:
  - At most four Argon2 operations run at once in the process (`passwords::MAX_CONCURRENT_HASHES`). Each one needs about
    19 MiB, and unauthenticated requests reach them. The others wait for a permit. Test:
    `passwords::tests::no_more_hashes_run_at_once_than_there_are_permits`.
  - The limiter tracks at most `MAX_TRACKED` (100 000) keys. A full table refuses a new key with `rate_limited` and a
    60-second wait. Evicting the oldest key was rejected: a flood of other addresses would then reset the count of the
    address under attack. Stale keys are swept at most once a second. Test:
    `auth::limiter::tests::a_full_table_refuses_new_keys_but_still_counts_the_tracked_ones`.
  - Not done: a global or per-source login throttle. The server sees no client address behind a proxy, and a global limit
    on failures would let one attacker lock every account. The hashing permits bound the cost instead.
  - Open, for the owner: every failed sign-in still writes an `auth.login_failed` row. The rows are bounded by the hashing
    rate, not by the limiter. Aggregating them would change the audit contract of this section.
- **Duplicate addresses (partly refuted)**: a duplicate address is `conflict` for every caller, staff included, with a
  message that names no tenant, role or kind. The residual signal is that a client admin can learn whether an address is in
  use anywhere in the installation. It follows from the unique address and from the `conflict` rule of the API, and removing
  it needs an e-mail invitation flow, which the MVP does not have. Accepted here; open for the owner.
- **Desktop server address (fixed)**: `https://` is accepted for any host, and `http://` only for `localhost`, `127.0.0.1`
  and `[::1]`, which are this computer. Saving a changed address forgets the stored session token before the new address is
  kept, so the next request never carries one server's token to another host. The web app has no such form. Tests:
  `app/e2e/server-url.spec.ts` (the rules and the forgetting, through `app/src/lib/api/server-url-policy.ts`).
