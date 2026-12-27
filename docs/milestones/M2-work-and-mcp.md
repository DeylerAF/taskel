# M2 — Projects, tasks, time tracking and the first MCP tools

Staff-only work management, plus the MCP server that lets Claude do the same things with a personal token.
Follows `docs/SPEC.md` and the M2 decisions in `ROADMAP.md`. Everything here is for staff: a client user gets
`forbidden` on every endpoint of this milestone.

Done means: `scripts/gate.sh all`, `e2e` and `mcp` are green, and one real `claude -p` run with the MCP attached
creates a task and logs time on it, visible in the app marked "via Claude".

## Data model — migration `0003_work.sql`

```sql
create table projects (
  id uuid primary key,
  key text not null unique check (key ~ '^[A-Z][A-Z0-9]{1,9}$'),
  name text not null check (length(btrim(name)) between 1 and 120),
  description text not null default '',
  client_id uuid references clients(id) on delete restrict,      -- null: internal project
  is_archived boolean not null default false,
  next_task_number integer not null default 1,
  created_by uuid references users(id) on delete set null,
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now()
);
create index projects_client_id_idx on projects (client_id);

create table tasks (
  id uuid primary key,
  project_id uuid not null references projects(id) on delete restrict,
  number integer not null,
  title text not null check (length(btrim(title)) between 1 and 200),
  description text not null default '' check (length(description) <= 50000),
  status text not null default 'todo'
    check (status in ('backlog','todo','in_progress','in_review','done','canceled')),
  priority text not null default 'medium' check (priority in ('low','medium','high','urgent')),
  kind text not null default 'task' check (kind in ('task','bug','improvement')),
  assignee_id uuid references users(id) on delete set null,
  reporter_id uuid references users(id) on delete set null,
  estimate_minutes integer check (estimate_minutes is null or estimate_minutes between 0 and 600000),
  due_date date,
  completed_at timestamptz,
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now(),
  unique (project_id, number)
);
create index tasks_project_status_idx on tasks (project_id, status);
create index tasks_assignee_idx on tasks (assignee_id) where assignee_id is not null;
create index tasks_title_trgm_idx on tasks using gin (title gin_trgm_ops);

create table task_comments (
  id uuid primary key,
  task_id uuid not null references tasks(id) on delete cascade,
  author_id uuid references users(id) on delete set null,
  body text not null check (length(btrim(body)) between 1 and 20000),
  created_at timestamptz not null default now()
);
create index task_comments_task_idx on task_comments (task_id, created_at);

create table time_entries (
  id uuid primary key,
  task_id uuid not null references tasks(id) on delete restrict,
  user_id uuid not null references users(id) on delete restrict,
  started_at timestamptz not null,
  ended_at timestamptz,                        -- null while the timer runs
  work_date date not null,                     -- local date of started_at in `timezone`, frozen at write
  timezone text not null,                      -- the user's zone when the entry was written
  source text not null check (source in ('timer','manual')),
  note text not null default '' check (length(note) <= 2000),
  billable boolean not null default true,
  deleted_at timestamptz,
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now(),
  check (ended_at is null or ended_at > started_at),
  check (source = 'timer' or ended_at is not null)
);
create unique index time_entries_one_running_idx on time_entries (user_id)
  where ended_at is null and deleted_at is null;
create index time_entries_user_date_idx on time_entries (user_id, work_date) where deleted_at is null;
create index time_entries_task_idx on time_entries (task_id) where deleted_at is null;

create table mcp_calls (
  id uuid primary key,
  at timestamptz not null default now(),
  user_id uuid references users(id) on delete set null,
  client_label text,
  tool text not null,
  ok boolean not null,
  duration_ms integer not null,
  args jsonb not null default '{}',            -- arguments, long strings cut to 200 characters
  result_chars integer
);
create index mcp_calls_user_idx on mcp_calls (user_id, at desc);
```

## Rules

- **Task keys** are `<project key>-<number>` (`WEB-12`). The number comes from `projects.next_task_number`,
  incremented in the same transaction as the insert. API paths and MCP tools address tasks by key, projects by key.
- **Status** moves freely between values. Entering `done` sets `completed_at`; leaving it clears it.
- **Permissions**: admins and members create and edit projects, tasks and comments. Everyone on staff reads all
  time entries. A member creates, edits and deletes only their own time entries; an admin may do it for anyone.
  Archived projects accept no new tasks or time.
- **Timer**: at most one running entry per user. `start` while one runs is `conflict` (the error carries the running
  entry's task key) unless `stop_running: true`, which stops it first in the same transaction. `stop` sets
  `ended_at` to now.
- **Manual entries** take a local `date`, `minutes` (1 to 1440) and an optional local `start_time` (default 09:00):
  `started_at` is that local time in the user's zone converted to UTC, `ended_at = started_at + minutes`.
- **`work_date` and `timezone`** are written once (timer: local date at start) and change only when the user edits
  the entry's date. Reports and timesheets group by `work_date`, never by converting timestamps again.
- **Duration** is whole minutes, `floor((ended_at - started_at) / 60 s)` with a minimum of 1. A running entry has
  no duration; its DTO has `running: true`.
- **Deleting** a time entry sets `deleted_at`; deleted entries appear nowhere except the activity log.
- **Activity** rows for every mutation: `project.created|updated`, `task.created`, `task.updated` (changed fields
  with old and new value in `data`), `task.commented`, `time.started|stopped|logged|updated|deleted`.

## API (all under `/api/v1`, staff only)

| Method and path | Body or filters → response |
|---|---|
| `GET /projects`, `POST /projects` | filters `q`, `client_id`, `archived` → list of `ProjectDto`; `{key, name, description?, client_id?, lead_id?}` |
| `GET /projects/{key}`, `PATCH /projects/{key}` | `{name?, description?, client_id?, lead_id?, is_archived?}` → `ProjectDto` |
| `GET /tasks`, `POST /tasks` | filters `project`, `status` (repeatable), `assignee` (`me`, `none` or a user id), `priority`, `kind`, `q`, `due_before`, `updated_since`, `sort` → list of `TaskDto`; `{project, title, description?, status?, priority?, kind?, assignee_id?, estimate_minutes?, due_date?}` |
| `GET /tasks/{key}`, `PATCH /tasks/{key}` | → `TaskDetailDto` (task, comments, time summary); any field of create except `project` |
| `POST /tasks/{key}/comments` | `{body}` → `TaskCommentDto` |
| `GET /timer`, `POST /timer/start`, `POST /timer/stop` | → `TimeEntryDto` or null; `{task, note?, stop_running?}`; `{note?}` |
| `GET /time-entries`, `POST /time-entries` | filters `user_id` (default: me; `all` for everyone), `project`, `task`, `from`, `to` → list of `TimeEntryDto` plus `total_minutes`; `{task, date, minutes, start_time?, note?, billable?}` |
| `PATCH /time-entries/{id}`, `DELETE /time-entries/{id}` | `{task?, date?, minutes?, start_time?, note?, billable?}` (a running entry: only `task`, `note`, `billable`); 204 |
| `GET /activity` (exists) | add filters `via` and `entity_key` (a task key) |

`ProjectDto {id, key, name, description, client_id, client_name, lead_id, lead_name,
is_archived, open_tasks, created_at}`;
`TaskDto {id, key, project_key, project_name, number, title, status, priority, kind, assignee_id, assignee_name,
reporter_id, reporter_name, estimate_minutes, logged_minutes, due_date, completed_at, created_at, updated_at}`;
`TaskDetailDto` adds `description`, `comments`, and `time {logged_minutes, entries_count, running_users}`;
`TimeEntryDto {id, task_key, task_title, project_key, user_id, user_name, started_at, ended_at, work_date, minutes,
running, source, note, billable}`. The development `seed` gains two projects (`WEB` for Acme, `INT` internal) with a
handful of tasks and a few days of time entries.

## MCP server

- Mounted at `/mcp` with `rmcp` (see `docs/research/mcp-claude-connectors.md`): `StreamableHttpService`, stateless.
  A middleware in front of it resolves the bearer token to an `Actor` with `via = mcp` and inserts it into the
  request extensions; tools read it from the request `Parts`. Without a valid token the HTTP answer is `401` with
  `WWW-Authenticate: Bearer error="invalid_token"`. `/mcp` accepts personal tokens (`qdp_`), not session tokens.
- `client_label` is the MCP client's name when the request carries it, otherwise the `User-Agent`.
- Server info: name `taskel`, the crate version, and `instructions` that explain keys (`WEB-12`), minutes,
  ISO dates, that "me" is the token's user, and that lists are capped.
- **Tool rules**: one tool per intent; reads and writes are separate tools; every tool has `title`,
  `read_only_hint`, `destructive_hint` and `idempotent_hint`; parameters are typed with descriptions and enums;
  results are structured (and mirrored as text) and include the keys and ids a follow-up call needs; lists default
  to 20 items, cap at 50, and report `total` and `truncated`; failures are tool errors (`isError`) with a sentence
  that says how to recover, never a transport failure. Tool descriptions describe; they do not give orders.
- Every call, read or write, writes one `mcp_calls` row. Mutations also write their normal activity row with
  `via = mcp` and the client label.
- Tools are thin adapters: they parse, call the same domain function REST uses with the `Actor`, and shape the
  result. No SQL and no permission logic in `server/src/mcp/`.

| Tool | Kind | Does |
|---|---|---|
| `get_me` | read | The caller: name, role, time zone, running timer |
| `list_projects` | read | Projects, optional text and client filter |
| `list_clients` | read | Client organisations (id, name, active) |
| `list_team_members` | read | Active staff, to resolve assignees |
| `search_tasks` | read | Filters as in REST (`assignee` accepts `me`), compact rows |
| `get_task` | read | One task by key with description, comments and time summary |
| `create_task` | write | New task in a project |
| `update_task` | write, idempotent | Change fields of a task (status, assignee, priority, estimate, due date, title, description) |
| `add_task_comment` | write | Comment on a task |
| `start_timer` | write | Start the caller's timer on a task (`stop_running` optional) |
| `stop_timer` | write | Stop the caller's running timer |
| `log_time` | write | Manual entry: task, date, minutes, note |
| `list_time_entries` | read | Entries by date range, user and project, with the total |
| `update_time_entry` | write, idempotent | Change an entry |
| `delete_time_entry` | write, destructive | Soft-delete an entry |

- CLI: `taskel-server create-token --email <e> --name <n> [--days <d>]` prints a new personal token once
  (operator tool; used by the gate).
- Gate part `mcp` (opt-in, no Claude usage): throwaway database, seed, a token from `create-token`, server on a
  spare loopback port, then the MCP Inspector CLI (pinned version, run through pnpm) lists the tools and calls
  `get_me`, `create_task`, `log_time` and `list_time_entries`, asserting on the results and on the `mcp_calls` and
  `activity` rows. Gate part `mcp-claude` (opt-in, spends Claude usage, run once per milestone): the same setup,
  then `claude -p --model haiku --mcp-config <file> --strict-mcp-config --allowedTools <the tools needed>
  "<a request that needs create_task and log_time>"`, asserting in the database that the task and the entry exist
  with `via = mcp`.

## App (staff)

- Sidebar gains: My tasks, Projects, Time, Activity.
- `/projects/` (table: key, name, client, open tasks; search, archived filter; create and edit dialog) and
  `/projects/view/?key=WEB` with two views: **Board** (columns by status, drag a card to change status, quick add)
  and **List** (table with filters and sorting).
- `/tasks/` "My tasks": the caller's open tasks grouped by status, with filters.
- **Task detail** opens as a side sheet from any of those pages (`?task=WEB-12` in the URL) and as its own page
  `/tasks/view/?key=WEB-12`: editable title and Markdown description, status, priority, kind, assignee, estimate,
  due date, logged against estimate, comments, the task's time entries, its activity (entries with `via = mcp`
  show a "via Claude" badge with the client label), and the actions "start timer" and "log time".
- **Timer** in the top bar on every staff page: the running task and a ticking elapsed time with a stop button;
  when nothing runs, a control to start one by picking a task.
- `/time/` weekly timesheet: week navigation, entries grouped by day with daily and weekly totals, add, edit and
  delete of own entries, a user picker to view a teammate (editable only for admins).
- `/activity/`: the staff activity feed with filters by entity type, person and channel.
- `/settings/tokens/` gains "Connect Claude": the MCP URL, the `claude mcp add --transport http …` command and a
  `.mcp.json` snippet, each with a copy button and a token placeholder (the token is visible only when created).
- Markdown is rendered with `react-markdown` and `remark-gfm`, raw HTML off.

## Tests

- **Server**: every endpoint; staff-only (`forbidden` for client users); member versus admin on time entries; key
  allocation under concurrent inserts; status and `completed_at`; timer conflict and `stop_running`; manual entry
  time-zone conversion and frozen `work_date` (a user whose zone changes later); soft delete; archived projects;
  activity rows. **MCP**: 401 without a token and with a session token; `tools/list` returns every tool with its
  annotations; each tool's happy path and one error path through real JSON-RPC over HTTP; `get_me` proves the
  `Actor` reaches a tool; `mcp_calls` rows for reads and writes; list caps and `truncated`.
- **e2e**: create a project and a task; move it across the board; start and stop the timer and see the entry in
  the timesheet; add a manual entry; task detail shows comments and activity; a member cannot edit a teammate's
  entry; the Connect Claude section shows the command.

## Carried over from M1

Done first, before M2-A, each with its test:

- **Server and tooling** (part M2-0): every item of `M1-followups.md`; the last-admin rail and invite re-issue
  take a row lock so two concurrent requests cannot both pass (`SELECT … FOR UPDATE` on the rows they count or
  replace); `Retry-After` is listed in `Access-Control-Expose-Headers` so the web app can read it cross-origin;
  `create-admin` hides the typed password (`rpassword` or equivalent). The desktop suggestion
  `http://127.0.0.1:8787` stays as built.
- **Web Content-Security-Policy** (part M2-0b): the server sends a CSP with the exported web app:
  `default-src 'self'`, no `'unsafe-inline'` for scripts. Next's export has inline scripts, so a post-build step
  writes their SHA-256 hashes to a small file in the export and the server puts those hashes in `script-src`.
  `connect-src 'self'`, `img-src 'self' data: blob:`, `frame-ancestors 'none'`, `base-uri 'self'`,
  `form-action 'self'`. The e2e suite must stay green with the policy on and must assert the header. If a strict
  policy cannot be made to work, the change is reverted and the blocker reported; no weakened policy ships.
- **Interface polish** (part M2-D, before its new pages):
  1. Body text uses the sans-serif UI font; the e2e screenshots currently render the whole interface in a
     monospace face. Monospace is only for keys, tokens and code.
  2. Table rows stay one line high: row actions move into a "more" menu (edit, new link, activate or deactivate),
     long e-mail addresses truncate with the full value in a tooltip.
  3. On the web, the sign-in page shows the server-status card only when the server is unreachable or degraded;
     in the desktop app it stays, together with the server-address form.

## Parts

| Part | Scope | Owns |
|---|---|---|
| M2-0 | Server and tooling items carried over from M1 | `server/`, `scripts/`, `README.md`, `.cargo/` |
| M2-0b | Web Content-Security-Policy | `server/`, `app/` build step, `app/e2e/` |
| M2-A | Migration, projects, tasks, comments, activity filters, seed additions, tests | `server/` |
| M2-B | Time tracking (timer, manual entries, rules), tests | `server/` |
| M2-C | MCP server, tools, `mcp_calls`, `create-token`, MCP tests, gate parts `mcp` and `mcp-claude` | `server/`, `scripts/` |
| M2-D | Projects, board and list, My tasks, task detail, activity page | `app/` |
| M2-E | Timer in the top bar, timesheet, Connect Claude | `app/` |
| M2-F | e2e flows of this milestone | `app/e2e/` |

## Decisions

Taken where this file was silent. The M2-0 decisions also hold for the later parts of M2.

### M2-0

- **Row locks** (`server/src/domain/users.rs`, `server/src/domain/invites.rs`). `users::update` first locks the active staff
  admins (`lock_active_admins`, in id order), so two changes that could leave no admin cannot both count the others before
  either one commits. `invites::issue` and `invites::accept` first lock the account row (`users::lock_row`), and accept takes
  it before the link: the order a re-issue uses, so the two cannot wait for each other in a cycle. The mode is
  `FOR NO KEY UPDATE`, not `FOR UPDATE`: the rows change only non-key columns, and a plain `FOR UPDATE` would block the
  foreign-key checks of the activity rows that name them. Tests: `tests/api/concurrency.rs`. Two of them run racing requests
  together and check that only one passes; two hold the lock by hand and check that the other request waits.
- **Cache-Control**: each handler that answers a credential adds `NO_STORE` (`http/mod.rs`) to its answer. A handler
  decides, not a middleware, so an answer that carries no credential is never marked. Test: `tests/api/headers.rs`.
- **Retry-After**: listed in `Access-Control-Expose-Headers` by `cors_layer` (`lib.rs`). Test: `tests/api/cors.rs`.
- **create-admin password**: on a terminal it is read with `rpassword::prompt_password`, which turns echo off on the
  terminal (`/dev/tty`, `CONIN$` on Windows) and prints the prompt there. Anywhere else it is one line of standard input,
  as before, with nothing printed. This supersedes the M1-B note that the line is not hidden. `libc` is a dev-dependency
  only, for the pseudo-terminal of the test. Tests: `tests/api/operator_tty.rs` (the terminal never shows the password;
  a pipe still works).
- **Audit part**: `scripts/audit.sh` runs `cargo audit` (a missing binary fails the step with the install command),
  `pnpm audit --prod`, and the check that `cargo tree -i libsqlite3-sys --workspace` prints nothing. The advisory
  RUSTSEC-2026-0459 is ignored in `.cargo/audit.toml` with its reason. `scripts/tests/audit-test.sh` runs the checks
  against fake `cargo` and `pnpm` commands; the `audit` part runs it first. The two desktop warnings are recorded in
  SPEC section 5.
- **Local `.env`**: `TASKEL_WEB_URL=http://localhost:3000` was already there on 2026-11-13; nothing changed.
- **Open for the owner**, not changed here (M1 verifier and security review): every failed sign-in still writes an
  `auth.login_failed` row; a duplicate address answers `conflict` to every caller; there is no global or per-source login
  throttle. Each needs an owner decision, not a cheap fix.

### M2-0b

- **Where the hashes come from**: `app/scripts/csp-hashes.mjs` runs after `next build` (the `build` script of
  `app/package.json`). It hashes the inline scripts of the final HTML, the bytes the browser receives, and writes
  `csp-hashes.txt` into the export. The server computes no hashes. The script refuses to guess: a script start tag without
  a matching element, a page that is not UTF-8, or an export without any inline script fails the build, and the hash file
  of an earlier build is removed first. Checked with fixtures (refusals and the smoke export directory).
- **Stability between builds (checked 2026-11-13)**: two builds of the same source differ. Next gives each build a random
  build ID, and the RSC payload of every page (`self.__next_f.push([1, …])`) carries it. The other three inline scripts of a
  page (the theme script, the Turbopack chunk registration and the `__next_f` bootstrap) are byte-identical across builds.
  So the hashes change with every build, and no build reuses or commits them. At the time of this change the export had 64
  inline scripts on 16 pages, with 17 distinct hashes.
- **Reading the file**: `server/src/web_csp.rs` reads it when `build_app` runs, which is at server start, so the server is
  restarted after every new export. A missing file, or a line that is not `sha256-` followed by the base64 of 32 bytes,
  gives the policy without inline allowances and one warning. Tests: `server/tests/api/web_csp.rs` (the file of the
  export, the API without the policy, a missing and an invalid file with exactly one warning) and the unit tests in
  `web_csp.rs`.
- **The policy**: the directives of the milestone, plus `style-src 'self' 'unsafe-inline'`. Scripts: no `'unsafe-inline'`
  and no `'unsafe-eval'`. `object-src` is not added: `default-src 'self'` covers it, and the app uses no plugins.
- **Why styles allow inline content (owner to confirm)**: the first strict run used `style-src 'self'` and the e2e suite
  reported two kinds of violation. `style-src-attr`: `style` attributes that React and Radix render into the static HTML,
  such as the hidden native select of the language switcher. `style-src-elem`: `<style>` elements that the dialog library
  injects while a modal layer is open (Radix dialogs, selects, menus and popovers, through `react-remove-scroll`), to lock
  the scroll position. No hash can list the injected elements, because their content depends on the page state. Hashing
  the attributes would need `'unsafe-hashes'` and a list of every attribute value, and the injected elements would still
  need `'unsafe-inline'`. Inline styles cannot run script, so the scripts stay strict. If the owner wants strict styles
  too, the modal components must move to ones without runtime styles.
- **Zod and eval**: the same strict run reported `script-src` `eval`. Zod 4 probes `new Function` on its first parse, and
  the browser reports the probe even though zod catches the error. `app/src/lib/zod.ts` is now the only import of zod,
  and it turns on zod's `jitless` mode, which skips the probe (zod 4.6.7, `v4/core/util.js`). Validation results are the
  same; only the parser differs.
- **Browser check**: `app/e2e/support/test.ts` gives every test an automatic fixture. It records what the browser reports
  for the pages of the test's context (console messages and `securitypolicyviolation` events) and fails the test when there
  is one. A test that opens another context (the invitation in a fresh context, a second device) watches it with
  `cspWatch.watch(context)`; the invitation and device tests do so. `app/e2e/csp.spec.ts` asserts the header of `/`, `/login/` and the 404 page (its script hashes are the lines of
  `csp-hashes.txt`), asserts that the API carries no policy, runs the main administrator screens with a dialog and the user
  menu, and checks that the watch sees a blocked inline script (a negative control; the test then resets the watch).
- **Not changed**: the desktop shell keeps its own policy (M0-C); the smoke build runs the same hash step on its own export,
  which the desktop shell does not read.
- The seven e2e spec files import `test` from `./support/test` (same API). No assertion was changed.

### M2-A

- **Migration**: `0003_work.sql` holds the four tables and `mcp_calls` exactly as the data model above writes them. No index
  was added for the new `via` filter of the log: the log grows only with mutations, and the filter reads the rows the list
  already reads.
- **Keys**: a project key is trimmed and uppercased, then checked (2 to 10 characters, a letter first, then letters and
  digits). A body key that breaks the rule is `validation` on `key` (on `project` in a task body). A path key that breaks it
  names no project: `not_found`. A task key is `<project key>-<number>`, the number at least 1 and written without sign or
  leading zeros; a path accepts lowercase, so `web-12` is `WEB-12`.
- **Filters that name a key**: an unknown `project` on `GET /tasks` and an unknown `entity_key` on `GET /activity` match
  nothing (an empty list, `total` 0). A malformed key is `validation` on that field.
- **Numbers**: each create locks its project row (`FOR NO KEY UPDATE`), reads the archived flag under that lock and increments
  `next_task_number` in the same transaction as the insert. A refused create uses no number. Test: concurrent creates in one
  project get 1 to 24 exactly (`tests/api/concurrency.rs`).
- **Archive**: an archived project refuses a new task with `conflict`. Its existing tasks can still be edited, commented on,
  and the project renamed. Time is refused in an archived project in M2-B.
- **Assignee**: an active staff member, else `validation` on `assignee_id`. A client user and a deactivated account are refused.
- **Status and completion**: any status moves to any other. Entering `done` sets `completed_at` (a task already done keeps its
  moment); leaving `done` clears it.
- **Clearable fields**: a task's `assignee_id`, `estimate_minutes` and `due_date`, and a project's `client_id`, take `null` to
  clear. The three states are `common::Clearable` (SPEC section 3).
- **Locks on update**: a task or project update locks its row (`FOR NO KEY UPDATE`) before it reads the current values, so two
  edits cannot overwrite each other.
- **Task filters**: `status` repeats; `assignee` is `me`, `none` or a user id; `q` matches the title and the key without regard
  to case; `due_before` is strict (`due_date < date`), so a task without a due date is never matched; `updated_since` is
  inclusive (`updated_at >= instant`).
- **Sort**: one field, a leading `-` for descending: `key`, `title` (ignoring case), `status` (workflow order), `priority` (low
  to urgent), `due_date`, `estimate_minutes`, `created_at`, `updated_at`. Missing dates and estimates go last in both
  directions; ties break by task id. The default is `-updated_at`. Projects list by key.
- **Logged minutes**: `logged_minutes` sums, over the finished entries that are not deleted, `GREATEST(1, FLOOR(seconds / 60))`.
  The expression is in `TASK_SELECT` (`domain/tasks.rs`). M2-B moves it to a shared place when the timer lands and keeps the
  same rule.
- **Time summary**: `entries_count` counts the entries that are not deleted, finished or running. `running_users` lists
  `{user_id, user_name}` for each timer running on the task. Comments come back oldest first, and the newest 50 at most
  (changed by the M2 security review, see below).
- **Answers**: `POST /projects` and `POST /tasks` answer 201 with the new `ProjectDto` or `TaskDto`; a comment answers 201 with
  `TaskCommentDto`; `PATCH /tasks/{key}` answers `TaskDetailDto`; `PATCH /projects/{key}` answers `ProjectDto`.
- **Activity data**: an update logs `{"changes": {field: {"old": …, "new": …}}}` with only the fields that changed. Assignees are
  logged as user ids, and a description as its first 200 characters. A task row names its key (`data.key`), a comment its id
  (`data.comment_id`).
- **Activity by task** (`entity_key`): the task's own rows, plus the rows of its time entries. M2-B writes time rows with
  `entity_type = 'time_entry'` and `entity_id` set to the entry id; the filter finds them through `time_entries.task_id`, so
  deleted entries stay in the log without further code. The filter by `via` is `web`, `desktop`, `api`, `mcp`, `assistant` or
  `system`.
- **Text limits**: a task title is 1 to 200 characters after trimming; a task description is at most 50 000 characters and kept
  as written; a comment is 1 to 20 000 characters after trimming; an estimate is 0 to 600 000 minutes. A project description
  holds at most 50 000 characters, the limit of a task's description (changed by the M2 security review, see below).
- **Clients of projects**: any existing client may own projects, active or not. The spec is silent; an inactive client's users
  cannot sign in anyway.
- **Development seed**: `WEB` (Acme) and `INT` (internal); eight tasks, `WEB-1` to `WEB-5` and `INT-1` to `INT-3`, with
  statuses, priorities, assignees and due dates; two comments. Every row goes through the domain functions, with the system as
  the channel and no actor, as the seed writes its clients. The seed's **time entries are not written in M2-A**: they need the
  time service, so M2-B adds them to `seed.rs`.
- **Changed test**: `tests/api/identity.rs` builds the activity `Filter` with `..Default::default()`, because the struct gained
  the `via` and `entity_key` fields.

### M2-B

- **Shape**: `domain/time.rs` holds the rules and the SQL; `http/time.rs` is the adapter. Routes: `GET /timer`, `POST /timer/start`
  (201), `POST /timer/stop` (200), `GET` and `POST /time-entries` (201), `PATCH` and `DELETE /time-entries/{id}` (204). The table has
  no single-entry read, so none was added: the list serves the entry after a change. Migration `0003_work.sql` already holds the
  table, so M2-B adds none.
- **Clock**: every rule takes `now` (`start`, `stop`, `log`, `update`, `delete`); the handlers pass `Utc::now()`. The tests pass fixed
  instants through the domain, so nothing sleeps.
- **Duration**: one SQL expression, `time::ENTRY_MINUTES_SQL` (floor of seconds / 60, at least 1, as bigint). The entries and the task
  totals both use it; `task_select()` in `domain/tasks.rs` replaces the `TASK_SELECT` constant. A running entry has `minutes` null
  and is left out of `total_minutes`.
- **`timezone` in `TimeEntryDto`**: the zone the entry was written in, one field beyond the listed ones. A client shows the start time
  in that zone, which is the zone that gives the `work_date`.
- **Zone anchor**: a new entry takes the zone its person has in `users.timezone` at that moment (for an entry an admin writes for
  someone else, that person's zone). A timer's `work_date` is the day of its start in that zone; a manual entry's is the given date.
  Only a change of the date moves `work_date` and `timezone`. Then the entry takes the person's zone as it is now and keeps the
  wall-clock start time it showed in its own zone, unless a `start_time` is sent. A change of the start time alone keeps the zone and
  the day, and reads the new time in the entry's own zone. Reports group by `work_date` and never convert timestamps again.
- **Local times**: `start_time` is `HH:MM` on a 24-hour clock (default 09:00, minute resolution). A local time that the clocks skip has
  no instant, so it is refused: `validation` on `start_time`, or on `date` when the time was inherited. A local time that happens twice
  takes its first, daylight, instant. Tests: unit tests in `domain/time.rs` (America/New_York on both change days) and
  `manual_entries_convert_local_time_on_both_sides_of_a_daylight_saving_change`. The default zone has no daylight change, so the DST
  tests set a New York zone first.
- **Ended time**: a stop at or before the start ends one microsecond after the start, so an entry stopped in the instant it started
  still satisfies the table's check and counts one minute. Times keep microsecond precision, as PostgreSQL stores them.
- **Timer**: a start or a stop first locks the person's row (`users::lock_row`), so two starts of one person run one after the other;
  the partial unique index is the backstop, reported as a `conflict` too. A second start is a `conflict` whose message names the
  running task. `stop_running` checks the new task (missing or archived) before it ends the running timer, so a refused start stops
  nothing. A stop with no timer running is a `conflict`. A note on stop replaces the note; an empty body is accepted.
- **`user_id` on `POST /time-entries`** (optional): the entry is written for that person. Only an admin may name someone else (a member
  naming another person gets `forbidden`), and that person must be an active staff member (`validation` on `user_id`). The table gives
  no field for it, but "an admin may do it for anyone" needs one.
- **Reads**: `user_id` takes `me` (the default), `all` or a user id; `project` and `task` take keys. An unknown task matches nothing,
  as an unknown project already does. `from` and `to` bound the work date, both days included; `to` before `from` is `validation` on
  `to`. Order: work date newest first, then start, then id. `total` counts every matching entry, running ones included; `total_minutes`
  sums the finished entries of the whole filter, not of the page.
- **Checks in order**: staff (`forbidden` for clients), then the entry exists and is not deleted (`not_found`), then the caller may
  change it (`forbidden`), then the body (`validation`). An admin changes or deletes any entry; a member only their own. The entry is
  read with its row locked (`FOR NO KEY UPDATE`). A running timer takes only `task`, `note` and `billable`; `date`, `start_time` or
  `minutes` sent for it are `validation`, each on its own field.
- **Editing time**: when the start or the date changes, the whole-minute length stays as it was (unless `minutes` is sent), so the end
  moves with the start. Changing only the minutes moves the end and keeps the start. A PATCH that changes nothing writes no activity
  row; its `updated_at` still moves, and `updated_at` is not in the DTO.
- **Archived projects**: a new manual entry, a timer start, and a change that moves an entry onto a task of an archived project are
  `conflict`s. Editing, stopping and deleting existing entries stay allowed, so a closed project's history can still be corrected.
- **Deleting**: a soft delete (`deleted_at`). The entry leaves every list, total and task summary, its activity rows stay, and a second
  delete is `not_found`. Deleting a running timer discards it.
- **Activity** (entity type `time_entry`, entity id the entry, the request's channel and client label): `time.started` `{key}`;
  `time.stopped` `{key, minutes}` (a stop that also starts another timer writes both); `time.logged` `{key, minutes, work_date}`;
  `time.updated` `{key, changes}` with one `{old, new}` per changed field (`task`, `started_at`, `ended_at`, `work_date`, `timezone`,
  `minutes`, `billable`, and `note` cut to 200 characters); `time.deleted` `{key, work_date, minutes}`.
- **Limits**: a note is at most 2 000 characters and is kept as written; minutes are 1 to 1 440 (a manual entry is at most one day). A
  task key that breaks the rule is `validation` on `task`; a key that names no task is too.
- **Seed**: six finished entries on the three days before the seed (the member and the admin, on `WEB` and `INT`), in the default zone,
  written with `time::insert` and one `time.logged` row each, with the system as the channel and no actor. No timer runs after the
  seed. Test: `seed_creates_the_development_accounts_with_their_clients_and_logs_them` in `tests/api/operator.rs`.
- **Tests**: 15 integration tests in `tests/api/time.rs` (staff-only matrix, one timer at a time, racing starts, the Duration rule, time
  zones, DST, owners, soft delete, archived projects, running-timer fields, validation, totals, activity, the personal token) and 8 unit
  tests in `domain/time.rs`.
- **Not in M2-B**: the MCP tools and their `mcp_calls` rows (M2-C), and the time pages of the app (M2-D and M2-E).

### M2-C

- **Crate**: `rmcp` `~3.10.0` (the minor is pinned, patch releases float) with the features `server`, `macros`, `schemars` and
  `transport-streamable-http-server`; `schemars` 1.2.3 is a direct dependency for the argument types. The MCP Inspector CLI is
  `@modelcontextprotocol/inspector@2.13.0`, run through `pnpm dlx` and never installed globally. 2.13.0 was published on
  2026-10-28 (more than two weeks before this work) and its engines field accepts this machine's Node 24.21. Versions 2.14 and
  2.15 were published on 2026-11-05 and later, and need Node 24.22.
- **Stateless endpoint**: `legacy_session_mode(false)`, `json_response(true)` and `NeverSessionManager`. No `Mcp-Session-Id` is
  issued. A client may open with `initialize`, then `notifications/initialized`, then the tools, or call a tool first. Both forms
  are tested (`a_client_can_open_the_conversation_with_or_without_the_handshake`).
- **Host and Origin**: the SDK checks `Host` against its loopback hosts (`localhost`, `127.0.0.1`, `::1`), its default, which is
  enough while the server listens on loopback only. A public host (M5) must be added with `with_allowed_hosts`. `Origin` is checked
  against `TASKEL_CORS_ORIGINS`; a request without an `Origin` header passes, which covers command-line clients. An origin without a
  port is written with `:*`, because the SDK otherwise logs one warning for it on every start (the Tauri origins of the defaults).
  Tests: `a_foreign_browser_origin_is_refused_and_a_configured_one_passes` and
  `the_desktop_shell_origins_without_a_port_are_allowed`.
- **Bearer check**: `server/src/mcp/auth.rs` runs before the SDK. Only `qdp_` tokens pass (`domain::auth::authenticate_mcp`), and
  they act with `via = mcp`. A refusal is `401` with the JSON envelope and `WWW-Authenticate: Bearer error="invalid_token"`, also
  when the header is missing, as the milestone text says. The `resource_metadata` parameter comes with M5. Sessions, invitation
  tokens, expired tokens and tokens of deactivated accounts are refused
  (`the_endpoint_refuses_every_request_without_a_valid_personal_token`, `a_token_past_its_expiry_is_refused`).
- **Caller**: the middleware puts the `Actor` in the request extensions; the SDK carries the request parts into the MCP request, and
  every tool reads the actor from `Extension<Parts>`. Test: `get_me_shows_the_owner_of_the_token_and_the_call_is_logged`.
- **Client label**: the MCP client's name when the request carries one in `_meta` (`io.modelcontextprotocol/clientInfo`, SEP-2575),
  else the `User-Agent`. Both are cut to 200 characters, and an empty value is no label. rmcp 3.10 gives a stateless request an empty
  `clientInfo` of its own, so a client that sends no `_meta` is labelled by its `User-Agent`. Tests:
  `a_client_named_in_the_request_is_the_label_of_its_calls` and `a_tool_call_without_a_user_agent_is_logged_without_a_label`.
- **Call log**: `call_tool` writes one `mcp_calls` row for every `tools/call` that reaches the server: reads, writes, tool errors and
  unknown tool names alike. The tool name and every string argument are cut to 200 characters at any depth
  (`domain::mcp_calls::logged_arguments`). `result_chars` counts the characters of the JSON answer. A failed log write is logged and
  does not replace the answer, because the call has already run.
- **Answers**: a success is structured content, which the SDK also sends as text. No output schema is declared: the SDK derives one
  only from a `Json<T>` return, and that return cannot carry a tool error. A failure is a tool error (`isError: true`) whose structured
  content is the REST envelope, `{"error": {code, message, fields?}}`, with a sentence that says how to recover. Internal details go
  to the server log, never to the client. Argument errors (a missing field, a wrong type, an unknown field, a value outside an
  enumeration) are tool errors too, because the SDK turns them into tool errors; a typo is never a protocol error.
- **Lists**: the default limit is 20 and the cap is 50. A larger limit is cut to 50, not refused; a limit below 1 is `validation` on
  `limit`. The answer is `{items, total, limit, offset, truncated}`, and `list_time_entries` adds `total_minutes`.
- **Arguments**: keys, dates, instants and ids arrive as strings; the adapter parses them and names the field when one is wrong. A
  cleared field takes its clear flag (`clear_estimate`, `clear_due_date`), or `assignee: "none"` for the assignee; a value and its flag
  together are `validation`. Assignees and time owners take `me`, `none` or an id, and `user_id` in `list_time_entries` also takes `all`,
  as the REST filters do.
- **Tools beyond the table**: `list_projects` also takes `archived`; `search_tasks` takes `status` as a list and `sort`; `update_task`
  also changes `kind`; `create_task` takes `kind` and `estimate_minutes`; `log_time` takes `start_time` and `billable`; `list_clients`
  answers `id`, `name` and `is_active`; `list_team_members` is the user list filtered to active staff, which every staff member may read
  (M1); `get_me` answers the account and the running timer.
- **Operator token**: `taskel-server create-token --email <e> --name <n> [--days <d>]` (`domain::api_tokens::issue_for_operator`)
  works for an active staff account only, and its `token.created` row has `via = system` and no actor. Standard output is the token and
  nothing else: logging now goes to standard error for every command (`init_tracing`), so no log line can come before the token.
- **Tests**: `server/tests/api/mcp.rs` covers the bearer check, the identity path, both forms of the handshake, the tool list with its
  annotations, the origins, unknown tools and the client labels. `server/tests/api/mcp_tools.rs` covers the happy path and an error path
  of every tool, the list caps, the member and admin rules, the archived project, the call log and the operator token. Both drive
  `build_app` with `oneshot`, as the rest of the suite does; the gate's `mcp` step runs the Inspector against a real socket.
- **Gate**: `scripts/mcp.sh inspector` (part `mcp`) starts the server on a spare port against a throwaway database, seeds it, makes a
  token of the development member with `create-token` (the token is captured, never printed), lists the tools with the Inspector,
  calls `get_me`, `create_task`, `log_time` and `list_time_entries`, and asserts on the answers, on `mcp_calls` and on the activity rows
  with `via = mcp`. `scripts/mcp.sh claude` (part `mcp-claude`) runs `claude -p --model haiku` with the server attached through a
  generated config (owner-only, removed on exit), `--strict-mcp-config` and the two tools it needs, and asserts the task and the
  15-minute entry in the database. The prompt comes before the flags, because `--allowedTools` takes several names and would otherwise
  read the prompt as one of them. `mcp-claude` was not run in M2-C: it spends Claude usage, and the verifier runs it once.
- **Known gaps**: the Inspector receives the token as an argument of its own process for the length of one run (a one-day token of a
  throwaway database). OAuth metadata and a public host come with M5; the ticket tools come with M3.

### M2-D

- **Font (cause, found 2026-11-14)**: this desktop's fontconfig maps the generic families (`sans-serif`, `system-ui`,
  `ui-sans-serif`, `monospace`) all to JetBrainsMono Nerd Font, and the stack named only generic keywords, so the whole
  interface came out monospace. `--font-sans` now names sans-serif families first (`-apple-system`, `BlinkMacSystemFont`,
  `Segoe UI`, `Roboto`, `Noto Sans`, `Helvetica Neue`, `Arial`, `Liberation Sans`, `DejaVu Sans`) and keeps `sans-serif` last.
  Monospace stays for keys, tokens, slugs and the server address. The toasts of Sonner had the same problem (its own stylesheet
  starts with generic keywords), so the toaster sets `var(--font-sans)`. Checks: `polish.spec.ts` (the body) and
  `work.spec.ts` (a toast), both by measuring the glyph widths in the browser.
- **Row actions**: a list row keeps its actions in one "more" menu (`RowActionsMenu`, label "Más acciones de {name}");
  deactivation still asks first. Page headers keep their buttons (`RowActionButtons`).
- **One line per user row**: name and address share one cell (both truncated, the full address in the `title` tooltip), type
  and role share one cell (the client or the kind, then the role, truncated), then the status badges, the last sign-in and the
  menu. Each text in its own cell made the table wider than the 992 px of content at 1280 px.
- **Sign-in status card**: the web sign-in page shows the server card only when the server is unreachable or its database is
  down. `ServerStatus` takes `alwaysVisible`, which the desktop app sets after mount, so the prerendered page and the first render
  match. The desktop app keeps the card, with the server address form.
- **Board** (`@dnd-kit/core` 6.3.1): with the pointer, a card drags after 6 px and drops on the column it overlaps
  (`rectIntersection`). With the keyboard, Space picks a card up, the left and right arrows move a target column (the column is
  highlighted, announced in a live region and scrolled into view), Space drops the card on that column and Escape cancels. Up and
  down keep the card in its column. Enter opens the card. The board handles the arrows itself: dnd-kit's keyboard sensor scrolls a
  scrollable ancestor, and returns without moving the card, when the target lies beyond the visible part of the board (the first
  version of the board failed that way). Every status can also be set from the side sheet's select, without dragging.
- **Quick add** creates a task in the status of its column. An archived project shows its cards, but offers no quick add, no new
  task, no start timer and no time entry; the server refuses them anyway. Its existing tasks stay editable.
- **Markdown** (`react-markdown` 10.1.0, `remark-gfm` 4.0.1): raw HTML is escaped (the default), so a script tag shows as text and
  runs nothing; images are not loaded (their alt text is shown); links open in a new tab with `rel="noopener noreferrer nofollow"`.
  Check: `work.spec.ts`.
- **Side sheet**: `?task=KEY` opens a task from any staff page. `TaskSheetHost` is mounted once in the staff layout, and closing
  removes the parameter. The page `/tasks/view/?key=` renders the same `TaskDetail` as the sheet.
- **Sidebar**: Mis tareas, Proyectos and Actividad are added. Tiempo comes with M2-E, together with its page, so no entry leads to a
  page that does not exist yet.
- **Activity labels**: the actions this milestone knows are translated (`ACTIVITY_ACTION_LABEL_KEYS`); an unknown action shows its
  code. A row with `via = mcp` carries the "via Claude" badge and the client name.
- **Timer switch**: a start that the server refuses with `conflict` asks before it stops another running timer, and only when
  another timer is running (from the cached timer state). The confirmed start sends `stop_running: true`.
- **Lists**: boards and lists load up to 200 tasks and show the truncation notice; the activity feed pages 50 rows at a time
  ("Cargar más"). A filter that takes several values (`status`) repeats its name in the query: `queryString` appends arrays.
- **Pages**: `/projects/`, `/projects/view/?key=` (board or list; the choice is kept in the page state, not in the address),
  `/tasks/`, `/tasks/view/?key=` and `/activity/`. Each page that reads a search parameter sits inside a `<Suspense>` boundary
  (static export).
- **Language**: 190 new keys in `es.json` and `en.json`; both files hold 443 keys.
- **Tests**: `polish.spec.ts` (the font, one line per row with the tooltip, the sign-in card) and `work.spec.ts` (project creation,
  the seeded board, the keyboard move, the sheet's status select, the Markdown check with a script tag, time logging, My tasks and
  the activity feed). Changed where the interface changed on purpose: `auth.spec.ts` (the staff navigation lists),
  `screens.spec.ts` (no sign-in status card while the server is healthy) and `permissions.spec.ts` (deactivate is in the row menu).
- **Not in M2-D**: the top-bar timer and the timesheet (M2-E), and the Connect Claude section (M2-E).

### M2-E

- **Top bar** (`components/time/timer-control.tsx`, in the staff header inside a `<Suspense>` boundary): while the caller's timer
  runs it shows the task key (a link that opens the side sheet), the title on wide screens, the elapsed time and a stop button;
  otherwise a start button that opens the picker. The elapsed time is computed on the device from `started_at` (`hooks/use-now.ts`,
  one render per second, no request). The timer is not polled: it is read when a page mounts with stale data (5 s) and after every
  change of time, so a timer started or stopped elsewhere (for example through Claude) shows at the next change or reload. The start
  and stop mutations live in the control, so their confirmations still show after the running row has left the screen.
- **Start conflicts**: `conflict` covers a second running timer and an archived project alike, so the top bar shows one sentence for
  both and never offers to switch (the task page keeps its own switch confirmation, M2-B). `TaskDto` has no archived flag, so the
  picker reads the active projects (`archived=false`) and leaves out the tasks of any other project.
- **Picker** (`components/time/task-picker.tsx`): with no text, the caller's open tasks (`assignee=me`, the open statuses), the most
  recently updated first, 20 rows. With text, every task whose key or title matches, whatever its status, because time is logged on
  closed tasks too; each row shows its status. While the text is being typed or a search is pending, no row is offered, so a click
  never picks a task that the text no longer matches. A truncated result says so.
- **Timesheet** (`/time/`, `components/time/timesheet-panel.tsx`): a week runs Monday to Sunday. Its first day is computed from today in
  the caller's zone by calendar arithmetic in UTC (`lib/week.ts`), and `from` and `to` are its first and last day, both included.
  Entries group by the `work_date` the server returns, in the server's order (start time within a day). A day's total adds the finished
  minutes on the page; the week total is the server's `total_minutes`. A week above the 200-row page says so, and then the day totals
  may be partial. The page opens on the caller's week.
- **People and permissions**: the person list is the active staff (`GET /users?kind=staff&active=true`), with the caller first and
  labelled "(you)". A member sees a teammate's week read-only, with a sentence that says so, and has no add, edit or delete control
  there. An admin adds an entry for a teammate by sending `user_id`; the server then uses that teammate's zone.
- **Entry dialog** (`components/time/time-entry-dialog.tsx`): the task is chosen with the picker, and a chosen task shows with a
  "change" button. Adding sends the whole entry. Editing sends only the fields that changed, because a `PATCH` changes what it names.
  The start time is shown in the entry's own zone (`formatClockTime`, display only: the day never comes from it). It is required when
  editing and optional when adding, where the server uses 09:00. A running entry shows only the task, the note and billable, the three
  fields the server takes for it. A `conflict` on save means an archived project, and that sentence is shown. `PATCH` and `DELETE`
  answer 204, so the list is read again rather than patched.
- **Delete**: asks first. The question says that a running timer is discarded, as the server does.
- **Navigation**: the staff sidebar lists Time between Projects and Activity. On phones the link row of the staff shell scrolls sideways
  inside itself, and its links do not wrap. With eight links the page had been 257 px wider than a 375 px screen, so the page itself
  scrolled sideways; the scroll now stays inside the row.
- **Connect Claude** (`components/settings/connect-claude.tsx`, under the token card on `/settings/tokens/`): the address is the origin
  the app talks to plus `/mcp` (`useServerUrl`: the page origin on the web, `NEXT_PUBLIC_API_URL` in development, the saved address in
  the desktop app). The command is `claude mcp add --transport http taskel <address> --header "Authorization: Bearer <token>"`; its
  flags were checked with `claude mcp add --help` of Claude Code 2.1.321. The `.mcp.json` snippet has the shape that `scripts/mcp.sh`
  writes. Until a token is created in this visit the commands show `<token>`. The token just created fills them, and the placeholder
  returns when the person confirms that the token is saved. The token lives in component state only, never in storage.
- **Language**: 56 keys added to `es.json` and `en.json`, which hold 499 keys each.
- **Tests**: this part adds no server code and no e2e flow; the flows belong to M2-F. The one existing assertion that pins the staff
  navigation (`auth.spec.ts`) now lists Tiempo. A temporary browser check covered the timer, the week, adding, editing and deleting an
  entry, the phone width, the member's read-only view, an admin's entry for a teammate and the Connect Claude commands. It passed and
  was removed before this commit.

### M2-F

- **Files**: `app/e2e/board.spec.ts` (a project and its tasks, the project header's open count, a pointer move across the board),
  `app/e2e/timesheet.spec.ts` (the timer from the top bar into the timesheet and the task page; a member's manual entry, corrected
  and removed; a member reads a teammate's week read-only, and the server refuses to change that entry), `app/e2e/task-page.spec.ts`
  (seeded and typed comments and activity; a comment sent through Claude carries the "vía Claude" mark; the activity feed filters that
  channel) and `app/e2e/connect-claude.spec.ts` (address, command and snippet; the copy button; the token fills them and the
  placeholder returns; the address answers the token). Helpers: `support/work.ts` (board, task picker, timer, API fixtures) and
  `support/mcp.ts` (one `tools/call`, sent as a client sends it).
- **No Claude in the browser suite**: the flows call the MCP endpoint with a personal token, as Claude does, and do not start `claude`.
  The real `claude -p` run stays in the `mcp-claude` part, which spends usage and runs once per milestone.
- **Data**: each test creates the task or the entry it needs, under a title no other test uses, so it finds its own rows. A teammate's
  entry goes on the first day of the week on screen, so the check holds on any date. The timer test stops a running timer of the
  administrator first, because a second start is refused.
- **Pointer move**: the board is moved with the mouse (a drag starts after 6 px of movement). The keyboard move stays covered by
  `work.spec.ts`.
- **"Open" tasks**: the server's count (not done and not canceled). The board test expects 2 after its moves: the task in Backlog and
  the one in review.
- **Fixes found by the flows and by reading the screenshots**:
  1. The header of a project page kept its open-task count until a reload. A task change invalidated `['projects']` (the list) but not
     `['project', key]` (the page). `app/src/hooks/use-tasks.ts` now invalidates both. Check: `board.spec.ts`.
  2. A count of one read in the plural ("1 entradas de tiempo", "1 tareas abiertas"). The translation layer has no plural rules, so a
     count of one now takes its own key: `tasks.entriesCountOne`, `projects.summaryOne` and `tasks.columnCountOne` (the last one is
     the screen-reader label of a column). Check: `timesheet.spec.ts` (task page) and `board.spec.ts` (header).
  3. The estimate field did not say its unit: the label is now "Estimación (minutos)" and "Estimate (minutes)".
- **Screens read after the run**: the projects list, the board, the task page, the timesheet (own week, a manual entry, a teammate's
  week read-only), the activity feed filtered by channel and the tokens page with Connect Claude. Nothing overflows its card, the
  interface uses the sans-serif face, and the counts read correctly. Screenshots 21 to 26 are new; 21 is taken after the board has
  scrolled back to its first column.
- **Not changed**: the date inputs show the browser's own date format (`11/16/2026` in the headless Chrome, which runs in English), so
  no check reads their format.

### M2 verification

Taken by the verifier after the parts landed, where requirement checks found gaps (2026-11-14):

- **Client accounts**: `api_tokens::authenticate` checked the staff rule with the validity checks, so a live personal token of a
  client account answered `unauthorized` and never reached a tool. The order is now: unknown, revoked, expired or inactive is
  `unauthorized`; a live token of a client account is `forbidden` (403), on REST and on `/mcp`. Personal tokens are for staff, and
  no API issues one to a client, so the test writes such a row by hand (`mcp_tools::a_client_accounts_token_is_forbidden_on_every_tool_and_changes_nothing`).
  A refused request is not a tool call and writes no `mcp_calls` row. The time matrix (`tests/api/time.rs`) now runs both client
  roles; `work_permissions.rs` already did for the project, task and comment endpoints.
- **Team list**: `list_team_members` calls `users::team_members`, which requires staff itself. `users::list` keeps its M1 rule (a
  client admin sees its own client's accounts, for the portal users panel), so the MCP adapter no longer builds that filter.
- **Call log** (`domain/mcp_calls.rs`): arguments are redacted before they are stored. Text holding a token (a known prefix from
  `TokenKind::ALL` followed by at least 20 characters of the token alphabet) keeps the rest of the text and replaces the token with
  `[redacted]`. The value under a name that contains `password`, `secret`, `token` or `authorization` becomes `[redacted]` whatever
  it holds. Argument names are cut to 200 characters like strings. The tool name and the client label go through the same text rule,
  because a call with an unknown tool name is logged too. Unit tests in `domain/mcp_calls.rs`.
- **Tests**: `mcp.rs` labels its cases as they are: "an unknown personal token" sends a well-formed token that no account holds
  (it sent an invitation token before). `app/e2e/work.spec.ts` posts a comment with a script tag and checks that the comment shows
  it as text, with no script element and no script run, next to the description check.

### M2 security review

A read-only review of milestone 2 (after its verification) produced three findings. Each was checked against the code; each
was real, and each has a test that failed before the fix.

- **Client name cut** (`mcp/auth.rs`, `mcp/server.rs`, `domain/activity.rs`). The name that a client sends in `_meta`
  (`io.modelcontextprotocol/clientInfo`) was stored as sent, so every mutation wrote the whole text into `activity.client_label`
  (up to the 2 MiB body limit per row). The `User-Agent` and the `_meta` name now go through one function, `client_label_of`:
  trimmed, cut to 200 characters, absent when nothing is left. `activity::record` cuts the label again, as defence in depth. The
  call log already cut it. Tests: `mcp::a_client_name_is_cut_to_200_characters_in_the_call_log_and_the_activity` and the unit
  test of `client_label_of`.
- **Comments of a task detail** (`domain/tasks.rs`). `GET /tasks/{key}`, the answer of a PATCH and the `get_task` tool returned
  every comment, up to 20 000 characters each. They now return the newest 50 (`DETAIL_COMMENTS`), oldest first, in `comments`,
  with `comments_total` (all of them) and `comments_truncated`. The task page shows a notice when the flag is set. Comment writes
  stay uncapped: a cap on their number would refuse real work, and the answer was the part that grew without a bound. Tests:
  `tasks::the_detail_answers_the_newest_fifty_comments_and_says_how_many_there_are` and `task-comments.spec.ts`.
- **Project descriptions** (`domain/projects.rs`, `domain/validation.rs`, `migrations/0004_project_description_limit.sql`). A
  description is checked on create and on edit against 50 000 characters (`description`, `validation`), and the table holds the
  same CHECK (`projects_description_length`) for any other writer. A list row, the `GET /projects` rows and the `list_projects`
  tool carry the first 500 characters (`LIST_DESCRIPTION_CHARS`), counted in characters, and `description_truncated` says when
  the text was cut. A single read answers the whole text. The project edit dialog of the list reads the whole project before it
  opens (`useLoadProject`): a cut text sent back on save would replace the rest. Tests: three in `tests/api/projects.rs`
  (the limit on create and edit, the CHECK, the cut of the list against the whole read) and `projects.spec.ts`.
- **Migration**: `0004_project_description_limit.sql` is forward-only. It fails at start on a database that already holds a
  description longer than 50 000 characters, which the milestone's own code cannot have written.
- **Generated types**: `ProjectDto` gains `description_truncated`; `TaskDetailDto` gains `comments_total` and
  `comments_truncated`. The doc comments of these DTOs are plain text, because ts-rs copies them into the TypeScript files.
- **Open for the owner**, not changed here:
  - MCP has no tool that reads one project whole (the milestone's tool table has no `get_project`), so a client sees the first 500
    characters of a description. A `get_project` tool would be a change of the tool table.
  - Comment writes have no per-task limit (see above).
  - The activity log keeps the client label without the token redaction that the call log applies to it. A client may put a
    token-shaped text into its own name; the same holds for any text an activity row keeps, such as a note cut to 200 characters.
