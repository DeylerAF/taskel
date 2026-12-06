# M4 — Dashboard and reports

The numbers the team tracks in Jira today: where the hours go, how the tasks move, how fast tickets are answered.
No new tables: everything is computed from M2 and M3 data. Follows `docs/SPEC.md` and `ROADMAP.md`.

Done means: `scripts/gate.sh all`, `e2e` and `mcp` are green, and every figure on the dashboard for the seeded data
equals a control value computed independently in a test.

## Rules

- **Staff only**, except the portal summary. A client user gets `forbidden` on `/reports/*`.
- **Ranges** are inclusive local dates `from` and `to` (at most 366 days; default: the current week, Monday to
  Sunday, in the caller's time zone). Time is selected and grouped by `work_date`, never by converting timestamps.
  Tasks and tickets are placed by `created_at`, `completed_at`, `resolved_at` converted to the caller's zone.
- Deleted time entries and running timers are never counted. Minutes are whole minutes, as in M2.
- Day and week series are **zero-filled**: every day or week of the range appears, also with no data.
- Ticket response times use `first_response_at - created_at` and `resolved_at - created_at`; report the median and
  the 90th percentile, and the number of tickets each figure is based on.
- CSV cells that start with `=`, `+`, `-` or `@` are prefixed with `'` (spreadsheet formula injection). The file is
  UTF-8 with a byte order mark (Excel reads accents only with it) and CRLF line ends. `separator` is `comma`
  (default) or `semicolon`; the app asks for `semicolon` when the interface language is Spanish, because Excel
  in Spanish locales splits columns on it.
- **Bounded answers**: `group_by` and `split_by` are closed lists that map to fixed SQL, never text placed into a
  query. A time report carries at most 500 rows, largest first for groupings that are not dates, and says
  `truncated`; totals always cover the whole range. A CSV of more than 50,000 entries answers `validation` (narrow
  the range) instead of a cut file.
- **Development seed**: time entries, completed and overdue tasks, and tickets with their response and resolution
  times are placed on dates relative to the day the seed runs (the last 28 days, today included, several people
  and projects, billable and not), so the default range shows data. The same run date gives the same data.
- **AI consent follows the credential** (M3 security review): for an AI-facing caller (`tickets::ai_facing`: every
  personal token, over MCP or REST) every ticket figure leaves out the clients without AI consent, in the summary,
  the ticket report and the ticket counts of any other answer, and the answer says how many clients were left out
  (`excluded_clients`, counted without the caller's filters). A session sees everything. Time, tasks and projects
  are the team's own records and are not limited by consent.

## API (under `/api/v1`)

| Method and path | Filters → response |
|---|---|
| `GET /reports/summary` | `from`, `to`, `project`, `client_id`, `user_id` → `SummaryDto`: my minutes today and this week; team minutes, billable minutes and people with time in the range; open, overdue and completed-in-range tasks (mine and all); tickets open by status, created and resolved in the range, unread for me; median first response and median resolution. The three filters narrow the team figures, the `all` task figures and the ticket figures; the caller's own figures and the unread count do not follow them (M4-E) |
| `GET /reports/time` | `from`, `to`, `group_by` (`day`, `week`, `project`, `client`, `user`, `task`), optional `split_by` (same values), `project`, `client_id`, `user_id`, `billable` → rows `{key, label, split_key?, split_label?, minutes, billable_minutes, entries}` and totals |
| `GET /reports/time.csv` | same filters, one row per entry: date, person, client, project, task key, task title, minutes, billable, note; `Content-Disposition: attachment` |
| `GET /reports/tasks` | `from`, `to`, `project` → current count by status; created and completed per week; overdue tasks (top 20); completed tasks with estimate and logged minutes (top 20 by overrun) |
| `GET /reports/tickets` | `from`, `to`, `client_id` → current count by status, by kind, by priority; created and resolved per week; first-response and resolution statistics; top clients by tickets created |
| `GET /portal/summary` | (client users) → for the caller's client: tickets by status, waiting on the client, updated recently, unread |

## MCP

| Item | Kind | Does |
|---|---|---|
| `get_dashboard_summary` | read tool | `SummaryDto` for a range |
| `get_time_report` | read tool | The time report with the same grouping and filters as REST |
| `get_ticket_report` | read tool | Ticket statistics for a range; clients without AI consent are left out and counted as excluded |
| `daily_standup` | prompt | Asks for yesterday's and today's work of the caller from time entries and task changes |
| `weekly_timesheet` | prompt | Asks for the caller's week by project and client, with gaps and days over eight hours pointed out |
| `triage_new_tickets` | prompt | Asks for a pass over new tickets: summary, suggested priority and assignee, draft replies where needed |

Prompts are user-invoked templates: they return messages that tell the model which tools to use; they change
nothing themselves. Prompt arguments are strings.

## App

- `/dashboard/` becomes the staff home: a range picker (this week, last week, this month, last 30 days, custom) and
  filters by project, client and person, kept in the URL; KPI cards from the summary; charts: hours per day
  stacked by project, hours by project, hours by person, billable against non-billable, tasks by status, tickets
  created against resolved per week; tables: overdue tasks and tasks over their estimate; "Export CSV" for time.
- Charts follow one palette that works in light and dark themes, have axis labels and units (hours with one
  decimal), a tooltip with exact values, an accessible text summary, and an empty state. Colour is never the only
  carrier of meaning. Load and follow the `dataviz` skill when it is available.
- `/portal/` uses `/portal/summary` for its counters.

## Tests

- **Server**: a fixture with hand-computed expectations for every report (a table in the test file); zero-fill;
  an entry at 23:30 local time counts on its `work_date`; deleted and running entries excluded; filters and
  `split_by`; percentiles on small and empty sets; the 366-day limit; staff-only and the portal summary scoped to
  the caller's client; CSV escaping and the formula guard.
- **MCP**: the three tools, and `prompts/list` and `prompts/get` for the three prompts.
- **e2e**: the dashboard's KPI values equal the API's for the seeded data; changing the range and a filter updates
  the charts and the URL; the CSV download has the expected header and row count; the portal home counters match.

## Carried over from M3

Open items of the M3 parts, its verification and its security review (`M3-tickets.md`, section Decisions). Each one
gets a test, and the Decisions section of this file records what was done.

Server (part M4-0S):

1. **Cross-client reference guard** (`tickets::ensure_no_other_client_reference`): check only full keys, a ticket
   key (`TK-1001`) or a task key (`WEB-12`). A bare project key is no longer checked: ordinary upper-case words
   (`API`, `ERP`, `WEB`) would refuse a reply whenever a project of another client has that key. Tests: a reply
   that says `the WEB API` passes when project `WEB` belongs to another client; `WEB-12` of another client is
   still refused.
2. **Control characters**: every validated free-text field and search text (`q`) of tickets, messages, tasks,
   comments, time notes, projects, clients and people refuses NUL and the other control characters except tab,
   line feed and carriage return, as `validation` on that field. Today a JSON `\u0000` reaches PostgreSQL and
   becomes a 500. One helper in `domain/validation.rs`, used by the existing checks.
3. **`attachments::download`**: its `EXISTS` on the message also requires `m.ticket_id = a.ticket_id`, as
   `for_client` does.
4. **Uploads**: check the caller and the ticket (it exists, the caller may attach to it, the count and byte caps
   that do not depend on the file) before the file body is read. Bound concurrent uploads and downloads with one
   process-wide limit (16 at a time; a request over it answers `rate_limited` with `Retry-After: 1`).
5. **Activity of one ticket**: `GET /activity?entity_key=` accepts a ticket key (`TK-1001`) as well as a task key
   and returns the rows of that ticket (its messages and files included, if they are logged under the ticket).
   The consent rule of the activity list stays as it is.
6. **Earlier messages and comments**: a ticket detail and a task detail keep carrying their newest 50, and say how
   many exist (`messages_total`, `comments_total`; reuse the field if one already says it). New:
   `GET /tickets/{key}/messages?before=<message id>&limit=` and `GET /tasks/{key}/comments?before=<comment id>&limit=`
   (limit 1 to 50, default 50) return the items older than `before`, in the caller's shape and under the caller's
   rules (a client never gets an internal note or a draft; an AI-facing caller needs consent), oldest first.
7. **MCP not-found hint** (`mcp/reply.rs`): a missing ticket key points at `search_tickets`, a missing task key at
   `search_tasks`.
8. **Proof of the security tests**: for each of the six fixes of the M3 security review, revert the fix in the
   working tree, see its test fail, and restore it (`git diff` empty afterwards; never commit a revert). List the
   six results in Decisions.

App (part M4-0A):

9. **Edit a ticket** (staff ticket view): a dialog for the title, description and the bug fields, through
   `PATCH /tickets/{key}`. The change shows in the activity panel.
10. **Activity panel** of the ticket view reads `GET /activity?entity_key=TK-…` in one request.
11. **"Show earlier messages"** in both ticket views and **"Show earlier comments"** in the task view, shown only
    when the total is larger than what is loaded; they keep the scroll position.
12. **Layout**: the staff inbox filters fit one row at 1280 px, and the drafts block has clear space below the last
    message of the thread.

Recorded, not changed: the plain-text check of uploads keeps its list of markers (logs contain `<init>` and
`<anonymous>`; the download headers are the control); files cannot be added to an existing draft or note from
the screens; a staff reply does not change the status; a task made from a ticket needs its own title.

## Parts

| Part | Scope | Owns |
|---|---|---|
| M4-0S | Server items 1 to 8 carried over from M3 | `server/`, `scripts/` |
| M4-0A | App items 9 to 12 carried over from M3 | `app/` |
| M4-A | Report queries and endpoints, CSV, portal summary, tests | `server/` |
| M4-B | MCP report tools and prompts, `mcp` gate additions | `server/`, `scripts/` |
| M4-C | Dashboard page, charts, tables, CSV export, portal counters | `app/` |
| M4-D | e2e flows of this milestone | `app/e2e/` |
| M4-E | The headline cards follow the dashboard filters: the summary takes them, the MCP tool keeps its schema, the app and an e2e case | `server/`, `app/` |

## Decisions

Taken where this file was silent, and what each carried-over item of M4-0S did. The later parts add their own list.

### M4-0S (carried over from M3, server items 1 to 8)

- **Item 8, the six fixes of the M3 security review, undone by hand.** The undo ran on the clean tree before any other change.
  Each fix was undone in the working tree, its covering tests were run, and the file was restored with `git restore`, after
  which `git diff` was empty. Nothing was committed for the undone state. Results, with the first failing assertion:
  1. **Task title copied from the ticket (blocker).** `create_task` copied the ticket's title again. Failed:
     `ticket_tasks::staff_make_a_task_from_a_new_ticket_and_the_ticket_becomes_triaged` (201 for 422) and
     `ticket_tasks::a_task_from_a_ticket_never_takes_the_ticket_title` (201 for 422).
  2. **`excluded_clients` as a yes-or-no oracle.** The count followed the search's filters again. Failed:
     `mcp_tickets::excluded_clients_does_not_depend_on_what_the_search_asks` (0 for 1).
  3. **Consent followed the transport.** `ai_facing` was MCP only again. Failed:
     `tickets::a_personal_token_reads_no_ticket_of_a_client_without_ai_consent` (200 for 409),
     `attachments::a_personal_token_downloads_no_file_of_a_client_without_ai_consent` (200 for 409) and the unit test
     `only_a_personal_token_call_is_refused_on_a_client_without_ai_consent`. The check of the download, the similar search and
     the activity list all read `ai_facing`, so the one predicate undoes the transport rule in each of them.
  4. **Project of another client on a ticket.** The ticket queries joined projects without the client, and `projects::update`
     let a project with tickets of another client change its client. Failed:
     `projects::a_project_that_tickets_of_another_client_use_cannot_change_its_client` and
     `tickets::a_client_never_sees_a_project_of_another_client_on_its_tickets`.
  5. **Unbounded client writes.** The open-ticket cap, the stored-bytes cap and the write limit were removed. Failed:
     `tickets::a_client_user_is_limited_in_its_writes_per_window_and_staff_are_not` (201 for 429),
     `tickets::a_client_cannot_hold_more_open_tickets_than_the_cap` (201 for 409) and
     `attachments::a_client_cannot_store_more_files_than_its_byte_cap_and_staff_are_not_capped` (201 for 409).
  6. **References to another client in an AI-facing message.** The two calls of `ensure_no_other_client_reference` were
     removed. Failed: `mcp_tickets::a_reply_that_names_another_clients_ticket_or_project_is_refused_and_writes_no_draft` and
     `tickets::a_rest_reply_with_a_personal_token_cannot_name_another_clients_ticket` (201 for 422). The unit test
     `a_key_names_a_project_only_when_it_has_the_shape_of_one` still passes with the guard undone: it pins the shape of a key,
     not the guard, so the two integration tests are the proof. Item 1 later renamed and changed that unit test.
- **Item 1, reference guard.** Only full keys are looked up: a ticket key of another client (`TK-1001`), and a task key
  (`WEB-12`) whose project belongs to another client or to no client. A bare project key (`WEB`) is a word and names nothing,
  so `the WEB API` passes. A task key names its project even when that task does not exist, as the M3 review decided
  (`GLX-4` stays refused). The unit test is now `a_task_key_names_its_project_and_a_bare_word_names_none`, and the internal
  case of the MCP test uses the task key `INT-3`. The new test `a_bare_project_key_is_a_word_but_a_task_key_of_another_client_is_refused`
  failed before the change (the reply was refused).
- **Item 2, control characters.** One helper, `validation::no_control_characters(field, text)`: NUL and every control character
  (Unicode `is_control`, so C0, DEL and the C1 range) except tab, line feed and carriage return. It runs before trimming, so a
  text of controls alone is refused and not taken as blank. It guards the validators of names (people, clients, projects),
  the personal token name (beyond the list of the milestone, because it is a person's free text), task titles and descriptions,
  comments, time notes, project descriptions, ticket titles, descriptions and the four text fields, and messages. The `q` of
  every list goes through `common::search_pattern`, which now returns a `Result`, and the `title` of `GET /tickets/similar`
  is checked too. Tests: `control_chars.rs` (five routes, each refused on its field, and the similar title), with the helper's
  unit test. Before the change the same requests answered a server error or were stored.
- **Item 3, download.** A file's message must belong to the file's ticket, as the client listing already required. Staff are
  not confined. Test `a_client_downloads_no_file_hung_on_a_message_of_another_ticket` failed before (200 for 404).
- **Item 4, uploads.** `attachments::ensure_upload_target` checks the ticket and the caller before the multipart body is read:
  not found (visibility), a client's closed or rejected ticket (`conflict`), the 20-file cap (`conflict`) and a client already
  at its stored-bytes cap (`conflict`; a file has at least one byte, so any file would pass it). The order changes on purpose
  for these conflicts: they now answer before the file's own checks (`validation`, `payload_too_large`). For a valid target the
  file checks still run after the read, and the message target (`message_id`) is still checked after the read. The pre-check is
  verified by `the_checks_of_an_upload_come_before_its_body_is_read` (413 for 404 and 409 without it). Transfers: 16 slots for
  the whole process (`state::MAX_TRANSFERS`, a semaphore in `AppState::transfers`). The upload and download handlers hold a slot
  until they return; a request without one answers `rate_limited` with `Retry-After: 1` and waits for nothing. Test
  `a_transfer_over_the_process_limit_waits_for_nothing_and_says_when_to_retry` (fails without the two slot lines).
- **Item 5, activity by ticket key.** `GET /activity?entity_key=` tries a ticket key first (`tickets::number_of_key`); the rows
  are the rows logged with `entity_type = 'ticket'` and that id, which hold the ticket's messages and files. A task key keeps
  its rows and the rows of its time entries. A key that names neither matches no row. The log stays staff only. Test
  `the_log_filters_by_ticket_key_and_gives_the_rows_of_that_ticket` failed before (no rows for the key).
- **Item 6, earlier messages and comments.** `GET /tickets/{key}/messages` and `GET /tasks/{key}/comments` take `before` (the id
  of a message or comment) and `limit` (1 to 50, default 50; out of range is `validation` on `limit`). Oldest first in a page, the
  newest `limit` items older than `before`. The order of a thread is the send time (creation time for a comment), then the id.
  `total` counts the items older than `before`, or every item without it. Visibility comes first: a ticket the caller may not
  see is `not_found`, an AI-facing call without consent is `conflict`, then the limit is checked, then `before`. A `before` that
  names no item of the caller's view (another ticket, a draft, an internal note for a client) is `not_found`. The answer for a
  ticket is `MessageListAnswer`, staff `TicketMessageList` or client `ClientMessageList`; a task's comments are `TaskCommentList`.
  Tasks stay staff only, and no consent rule applies to comments (task reads have none). The details of the detail answers
  (newest 50, `messages_total`, `comments_total`) are unchanged. Tests: `thread_pages.rs` (55 messages and 55 comments).
  The types were regenerated with `scripts/gen-types.sh`.
- **Item 7, MCP not-found hint.** The ticket tools answer a missing ticket with a text that names `search_tickets`, and the
  task tools a missing task with one that names `search_tasks`; the other tools keep the general text. Test
  `a_missing_ticket_key_points_at_search_tickets` failed before.
- **Spec.** `docs/SPEC.md` section 3 states the contracts that M4-0S adds: the upload checks and the transfer slots, the earlier
  pages, the control character rule, the activity filter, and the reference rule of the AI consent (a bare project key is a word).

### M4-0A (carried over from M3, app items 9 to 12)

- **Item 9, edit a ticket.** The staff ticket view has an "Editar ticket" button beside the title. Its dialog changes the title, the
  description and the four bug fields (steps, expected and actual behaviour, environment) through `PATCH /tickets/{key}`. The bug fields
  show for every kind, because a ticket keeps them whatever its kind is. The form starts from the ticket each time it opens and sends
  only the fields that changed; a cleared bug field is sent as an empty text, which the server keeps. A blank title, or a text over its
  limit, is refused in the dialog with the limits of the server, and nothing is sent. A form with no change closes without a request.
  Staff may change every field, so the button is there on every ticket, closed ones included.
- **Item 10, activity by key.** The side panel reads `GET /activity?entity_key=TK-…` in one request: the rows logged under the ticket,
  its messages and its files included. "Load more" pages that same request. No row is filtered on the screen any more. A
  `ticket.updated` row names the fields it changed ("Campos cambiados: …"), from the `changes` the server writes for each field; the
  names are the words the screens use for those fields.
- **Item 11, earlier messages and comments.** The details keep the newest 50 items and say how many exist. "Mostrar mensajes
  anteriores" (the staff view and the portal) and "Mostrar comentarios anteriores" (the task view) ask for the page of items older than
  the oldest one shown: `before` and `limit` 50 (`THREAD_PAGE_SIZE`). The button shows only while the total is larger than the items
  shown, and the notice keeps its words ("Se muestran los N … más recientes de M."). The shared hook `hooks/use-earlier-items.ts` keeps
  the items one run without a gap. When the newest part moves on, the items it leaves behind are kept. When the newest part no longer
  starts among the items shown (a whole page arrived since they were loaded), the older items are dropped and the button asks again.
  A page that comes in above the reader moves the box that scrolls the list by the height it added, so the first item shown stays where
  it was. A message's files need no request: the detail lists every file of the ticket, so a loaded message keeps its files.
- **Item 12, layout.** From 1280 px (Tailwind `xl`) the inbox filters sit on one row: the search takes the space left, the selects keep
  fixed widths, and the unread switch keeps its own. The inbox's "all priorities" choice reads "Todas" (new key `tickets.allPriorities`;
  the task list keeps "Todas las prioridades"). The drafts block has 24 px or more of clear space below the last sent message.
- **Tests.** `app/e2e/staff-tickets.spec.ts`: item 9 (edit, a blank title refused, the saved text read through the API, the rows of the
  activity), item 10 (one activity request with the ticket key on load, and a status row after a change), item 11 (the staff view with the
  scroll position checked, and the portal view), item 12 (the one-row check at 1280 px and the drafts spacing). `app/e2e/task-comments.spec.ts`:
  item 11 for the task view. The long threads write their 55 messages or comments through the API as the staff member.
- **Shared code.** `THREAD_PAGE_SIZE` (`lib/api/query.ts`); the pages are `listEarlierMessages` (staff), `listEarlierClientMessages`
  (client) and `listEarlierTaskComments` (`lib/api/tickets.ts`, `lib/api/tasks.ts`). The spec's section 4 states the paged thread pattern.
- **No server change.** Items 9 to 12 use the endpoints of M4-0S and M3 as they are; the generated types did not change.

### M4-A (report queries and endpoints, CSV, portal summary, tests)

Taken where the file was silent. The code is `server/src/domain/reports.rs` (rules and SQL), `server/src/http/reports.rs` and
`portal::summary` (adapters), and the tests are `server/tests/api/reports.rs` (the hand table, through the router),
`server/tests/api/report_figures.rs` (percentiles, the 500-row cut, the CSV limit, the clock rules and the seed controls) and
`server/tests/common/reports.rs` (the fixture, written with SQL so that no rule places a row).

- **Routes.** `GET /reports/summary`, `/reports/time`, `/reports/time.csv`, `/reports/tasks`, `/reports/tickets` (staff only) and
  `GET /portal/summary` (client users only; staff are `forbidden`). An anonymous call is `unauthorized`.
- **Ranges.** Missing both ends: the Monday to Sunday week of the caller's today (the caller's zone). `from` alone: `from` to
  `from + 6`. `to` alone: `to - 6` to `to`. A range that ends before it starts, that holds more than 366 days (both ends counted),
  or that uses a year outside 2000 to 2100 (the years of a work date) is `validation` on `to` or on `from`. In the domain the role check
  comes first, then the values; the query extractor refuses a value that does not parse before the handler runs.
- **Week.** Monday based. A week at the edge of a range counts only its days inside the range, and its key is its Monday.
- **Zero fill.** A day or a week of the range always appears. In a split time report a day with no entries has one row with no split
  key and zero minutes. The task and ticket series are zero-filled per week the same way.
- **Placement.** Time by `work_date`, which the entry froze. Tasks and tickets by the day, in the caller's zone, of `created_at`,
  `completed_at` (tasks), `resolved_at` (tickets) and the response times (the medians count the tickets created in the range). A task
  "completed" is one whose `completed_at` the database still keeps: leaving `done` clears it, as `tasks::update` does.
- **Minutes and totals.** Minutes are the M2 rule (`time::ENTRY_MINUTES_SQL`: whole minutes, at least 1). Deleted entries and running
  timers never count. Totals cover the whole range, not the rows shown.
- **Time report.** `group_by` defaults to `day`; `split_by` is optional and may equal `group_by`. Keys and labels: `day` and `week`
  are the date (week: its Monday); `project` is the key and the name; `client` is the client id and its name, and an internal
  project is the key `none` labelled `Internal` (the app translates the key); `user` is the id and the name; `task` is the task key
  and its title. Date groupings list their rows in date order (keys, then split keys). Other groupings list the largest rows first,
  equal minutes by key, then split key. At most 500 rows (`MAX_REPORT_ROWS`): the query fetches 501 to know whether the answer is
  cut, and `truncated` says so. `split_key` and `split_label` are always present, null without a split.
- **Filters.** `project` is a project key (normalised to upper case; a key of the wrong shape is `validation` on `project`), `client_id`
  and `user_id` are UUIDs (`validation` on the field), `billable` is true or false. A blank value is no filter. An unknown project or
  client matches no entry. `client_id` of an entry is the client of its project, so an internal entry matches no client.
- **CSV.** One row per counted entry, in date order, then start instant, then id. The file is UTF-8 with a byte order mark and CRLF
  line ends. Header and yes/no words follow the caller's locale: `Fecha, Persona, Cliente, Proyecto, Tarea, Título de la tarea,
  Minutos, Facturable, Nota` with `sí`/`no` for `es`, and `Date, Person, Client, Project, Task, Task title, Minutes, Billable, Note`
  with `yes`/`no` for `en`. `separator` is `comma` (default) or `semicolon`. A cell that holds the separator, a quote, a carriage
  return or a line feed is quoted with its quotes doubled. A text cell that starts with `=`, `+`, `-`, `@`, a tab or a carriage return
  gets a `'` in front (the tab and the carriage return are beyond the four signs the spec names). The internal client is an empty
  cell. The answer is `text/csv; charset=utf-8`, `Content-Disposition: attachment; filename="time-report-<from>-<to>.csv"` and
  `Cache-Control: private, no-store`. More than 50 000 entries is `validation` on `to` ("narrow the range"); nothing is cut.
- **Tasks report.** `by_status` counts the tasks now (all six statuses, zero-filled, not limited by the range). `per_week` counts
  the tasks created and completed in each week. `overdue` lists the open tasks (not `done` or `canceled`) whose due date is before the
  caller's today, the oldest due date first, with `days_overdue` counted from today; `overdue_total` counts all of them; 20 rows
  (`TOP_TASKS`). `over_estimate` lists the tasks completed in the range that have an estimate, with `logged_minutes` (all their
  finished entries, in all time) and `overrun_minutes` (logged minus estimate), the largest overrun first, equal overruns by key,
  20 rows. Archived projects count: a report is about the records, and no project is hidden by its archive.
- **Ticket report.** `by_status`, `by_kind` and `by_priority` count the tickets now (zero-filled, in the order of the enums), limited
  by `client_id` and by the consent rule. `per_week` counts the tickets created (by `created_at`) and resolved (by `resolved_at`) in the
  range. `first_response` is `first_response_at - created_at` and `resolution` is `resolved_at - created_at`, over the tickets created
  in the range that have the stamp. `top_clients` lists the clients with the most tickets created in the range, largest first, equal
  counts by name then id, 10 rows (`TOP_CLIENTS`).
- **Percentiles.** One definition: PostgreSQL `percentile_cont`, with the median at 0.5 and the 90th percentile at 0.9. It is taken over
  the response time in seconds and then divided by 60 and rounded to two decimals (`ResponseStats`). Its value on a set of 0 values is
  null, 1 value is that value, 2 values interpolate the middle, and 5 values interpolate at the rank `p * (n - 1)`. The tests pin sets of
  0, 1, 2 and 5 values with the figures computed by hand (`percentile_cont_of_sets_of_0_1_2_and_5_values`), and a test rebuilds the
  same definition apart from the SQL over the seeded tickets.
- **Summary.** `my_minutes_today` and `my_minutes_this_week` use the caller's today and its Monday-to-Sunday week, not the range.
  `team_minutes`, `billable_minutes` and `people_with_time` (people with a counted entry) use the range. The task counts are `open`
  (now), `overdue` (now, due before the caller's today) and `completed` (completed in the range), each for the caller (`mine`:
  assigned to the caller) and for all tasks. The tickets: `open_by_status` (the four open statuses, now), `created` and `resolved` in
  the range, `unread_for_me` (the unread filter of the ticket list, now, over every ticket) and the two response figures of the
  tickets created in the range. `today`, `week_from` and `week_to` tell the caller which day the figures use.
- **Portal summary.** For the caller's client: `by_status` (all seven, zero-filled), `open` (the four open statuses), `waiting_on_client`,
  `updated_recently` (updated in the last `RECENT_DAYS` = 7 days, counted from `now`), `unread` (the unread rule of the portal list
  for this user, which a public reply sent after the user's read mark makes unread, and a ticket the user never opened is unread).
- **AI consent.** `tickets::ai_facing` (every personal token, over MCP or REST) decides. An AI-facing caller sees no ticket figure of
  a client without consent: the status, kind and priority counts, the weeks, the response figures, the top clients, the created,
  resolved and unread counts, and the open-status counts. `excluded_clients` is `tickets::ai_excluded_clients` (the clients without
  consent that have any ticket, counted without the caller's filters). Time, tasks and projects are not limited by consent. A session
  sees every client and says `excluded_clients` 0.
- **Query values.** A value that does not parse (a date such as `2026-02-30`, a boolean) is refused by the query extractor as
  `validation` with no field name, as every list does. Unknown grouping or separator words name their field.
- **Clock.** Every rule that depends on the day or the moment takes `now`: the handlers pass the real clock, and the tests of
  `report_figures.rs` call the domain functions with a fixed one (the caller's day and week in two zones, the overdue days, the
  default range of each caller). The HTTP tests use fixed ranges, so their answers do not depend on the day they run, except the
  default range, which the test computes.
- **Seed.** `seed` adds six tasks (`WEB-6` to `WEB-9`, `INT-4`, `INT-5`: three overdue, three completed 6, 13 and 20 days ago, two of
  them with an estimate), nine tickets of Globex (made 0 to 26 days ago, with first replies 4 to 72 hours later, three resolved, one
  rejected, one closed, two new, one triaged) and 71 time entries on each of the last 28 days, today included (a member and an
  administrator each day, the administrator's afternoon entry on every other day, and one 45-minute member entry that starts at 23:30).
  Tickets of Acme are left as they are, because the portal tests count them; the run date gives the same data. The counts of the M2
  and M3 seed tests changed on purpose (the `operator.rs` expectations: 77 entries, 14 tasks, 15 tickets, 3 internal notes, 14 created
  activity rows), and `the_seeded_figures_equal_controls_computed_from_the_rows` checks the figures against controls computed from the stored rows.
- **Shared code.** `tickets::UNREAD` is `pub(crate)`, so the summary and the portal use the same unread rule as the ticket lists.
  `time::ENTRY_MINUTES_SQL` is the minutes rule of M2, reused.
- **Not in M4-A.** The MCP tools and prompts (M4-B), the dashboard (M4-C) and the e2e flows (M4-D).

### M4-B (MCP report tools and prompts, `mcp` gate additions)

Taken where this file was silent. The code is `server/src/mcp/tools/reports.rs` (the three tools), `server/src/mcp/prompts.rs`
(the prompts) and the argument types of `server/src/mcp/input.rs`; the tests are `server/tests/api/mcp_reports.rs`,
`server/tests/api/mcp_prompts.rs` and the tool list of `server/tests/api/mcp.rs`; the gate is `scripts/mcp.sh` with
`scripts/mcp-check.py`.

- **Tools.** `get_dashboard_summary(from?, to?)` answers the domain's `SummaryDto` as it is (it holds no text). `get_time_report`
  takes the filters and groupings of `GET /reports/time` (`group_by` and `split_by` are the REST words; an unknown word is refused by
  the schema), plus `limit` and `offset`, and answers `{items, total, limit, offset, truncated, from, to, group_by, split_by, totals,
  report_truncated}`. The items are the page of the domain's rows (the domain holds at most 500): `total` counts those rows, `truncated`
  says that more follow the page, and `report_truncated` says that the domain cut the report at 500 rows (narrow the range or the
  grouping). The totals cover the whole range. The page size is the list convention: 20 by default, at most 50. `get_ticket_report(from?,
  to?, client_id?)` answers the domain's `TicketReportDto` with `top_clients_truncated`, which is true when the top list holds ten
  clients, because more may exist. The per-week series are not paged: they are zero-filled over at most 366 days.
- **Defaults.** Without `from` and `to` the range is the current week, Monday to Sunday, in the caller's zone (the domain's rule). The
  tools add two words to the domain's ids: `me` is the caller and `all` (or a missing `user_id`) is everyone; anything else is passed
  to the domain, which accepts only the id of a team member.
- **Fence.** The `label` of a time row is fenced under `user_content` (the row carries `user_content_notice`) unless its grouping is
  a date, which stays top-level; the `split_label` is fenced the same way when the split is not a date. The `client_name` of each top
  client is fenced too. Keys, ids, dates and numbers stay outside. Client and person names are fenced in these answers although the
  M3-0 rule keeps them at the top level in the other tools: the key that a call chains on (the client id, the user id) stays outside,
  and the label is a name that people wrote. SPEC section 3 states the override.
- **Consent.** The ticket figures follow `tickets::ai_facing`: a personal token leaves out the clients without AI consent, and
  `excluded_clients` counts them. Time and tasks are the team's own records and are not limited, as in M4-A.
- **Prompts.** `daily_standup(date?, language?)`, `weekly_timesheet(week?, language?)` and `triage_new_tickets(language?)` return one
  user message each and are listed by `prompts/list` with their arguments (all optional strings). `date` and `week` take an ISO day from
  2000 to 2100; `language` takes `es` or `en`; a blank value counts as missing. A missing day is the owner's today in the owner's zone;
  the stand-up covers that day and the day before it, and the timesheet covers the Monday to Sunday of the given day. A missing language
  is the owner's locale. The server writes the day in ISO form and the language as its name (Spanish or English), so the text holds only
  what the server checked. A refused value is an `invalid_params` error (JSON-RPC -32602) that names its field in the data. The text
  names the tools to call and holds no data of the database.
- **Not logged.** `prompts/get` writes no `mcp_calls` row, because the log holds tool calls (SPEC section 3). The prompts change nothing.
- **Server instructions.** They name the report tools, the prompts and the `user_content` rule of the report names.
- **SDK.** rmcp 3.10.0 (pinned `~3.10.0`, checked in its registry source): `#[prompt_router]` with `router = "prompts_router"`
  (its router name is a string), `#[prompt]` functions with `Extension<Parts>` and `Parameters<T>`, and `#[prompt_handler]` stacked on
  the `ServerHandler` impl next to `#[tool_handler]`. `get_info` enables the prompts capability.
- **Tests.** `mcp_reports.rs` checks the summary against the hand table through a personal token (Globex left out, the call logged); the
  time report by day (zero-fill, the default page of 20, `offset`, the cap of 50); the hours of `me` by project (names under
  `user_content`, keys outside, largest first) and split by client; the ticket report without consent, and with it once Globex gives
  its consent; the bad arguments, each named by its field. `mcp_prompts.rs` checks the list with its optional arguments; each message
  names its tools, the two days, the Monday and Sunday, and the default day and language; no seeded title, project or name appears in any
  message; refused arguments and an unknown prompt are `invalid_params`; a request without a token is `401`. The tool list has 25 tools.
- **Gate.** `scripts/gate.sh mcp` (`scripts/mcp.sh inspector`) reads the summary, the time report (`rows-fenced`), the ticket report
  (`lacks Globex`), lists the prompts, reads each one, and refuses a date that is not one. The Inspector prints the server's message on
  its error envelope, whose code is `error`, so the refusal check looks for that message. `scripts/mcp.sh claude` (the `mcp-claude` part)
  asks `claude -p` for the hours of the week by project and asserts in `mcp_calls` that a report tool was called; the wording of the
  answer is never checked. That part was not run, because it spends Claude usage; only its shell syntax was checked.

<!-- The parts that follow (M4-A to M4-D) add their own decision lists below. -->
### M4-C (dashboard, charts, CSV, portal counters)

Taken where this file was silent. Code: `app/src/components/dashboard/` (the page, its sections, the chart parts in `charts/`),
`app/src/lib/reports/` (the range, the figure formats, the palette and the chart rows), `app/src/hooks/use-reports.ts` and
`use-dashboard-url.ts`, `app/src/lib/api/reports.ts`, the portal counters in `components/portal/portal-home.tsx`.

- **Library.** Recharts 3.10.1, pinned exactly (the latest stable release, 2026-07-25; its peer range `^19.0.0` takes React 19.3.1).
  `react-is` 19.3.1 is a direct dependency as well: Recharts reads its children through `react-is`, and the copy that the tree
  otherwise resolves (16.13.1) does not recognise React 19 elements. Its ES build contains no `eval` and no `new Function`
  (the UMD bundle has one, a global-object fallback that the bundler never loads), so the CSP is unchanged.
  `scripts/gate.sh audit` passes: `pnpm audit --prod` finds nothing, and `cargo audit` reports only the two warnings already
  accepted in `.cargo/audit.toml` (glib, proc-macro-error).
- **Palette.** The documented reference palette of the dataviz method (eight categorical slots, light and dark; the grey of
  `--viz-other` for the de-emphasised series), as `--viz-*` custom properties in `app/src/app/globals.css`, under `:root` and
  `.dark` (the app's theme is class-based). The validator passes on the real card surfaces, `#ffffff` light (`oklch(1 0 0)`) and
  `#171717` dark (`oklch(0.205 0 0)`): every dark check passes, and in light three slots (aqua, yellow, magenta) sit below 3:1
  contrast, so the relief rule applies and every chart ships its table view.
- **Colour follows the project.** A project's slot is its place in the list of all projects sorted by key (`useProjects` with
  `limit: 200`), the first eight only. A ranged or filtered view never repaints a project. A project past the eighth is drawn in
  the grey of "other", one series per project, and the legend names "other projects" once. No value is added up on the page to
  make that fold.
- **Stacked hours.** One series per project of the range. The day total in the tooltip and the table is the server's
  (`group_by=day` without a split), not the sum of the segments. Segments carry no value labels (the method forbids a number on
  every point): the legend (shown for two or more series), the tooltip and the table carry the values.
- **Ranked bars** (projects, people, billable against non-billable, tasks by status): one hue, the value at the tip. The chart
  draws the first twelve rows in the server's order (largest first for time) and says how many it shows; the table holds every
  row. A time report the server marks as truncated (500 rows) says so as well.
- **Billable against non-billable.** Two requests, `billable=true` and `billable=false`, read the server's totals. The page does
  not subtract one from the other.
- **Tickets per week.** Created is slot 1 and resolved is slot 2. The legend names both, and the tooltip shows both at the hovered
  week. The range totals in the chart's summary come from `/reports/summary`.
- **Units.** Minutes are shown as hours with one decimal (`hoursOf`, `formatHoursNumber`). The tooltips add the exact minutes.
  Response times are the server's minutes in the words of `formatDuration`; counts are whole numbers.
- **Text summaries.** Each figure is labelled by its card title, and its screen-reader summary names the server's totals and the
  largest row. Every table holds every value.
- **Range.** The presets come from the caller's day in the caller's zone (`user.timezone`, the zone the server uses): this week is
  Monday to Sunday, last week the Monday-to-Sunday week before it, this month the calendar month, last 30 days the 30 days that end
  today. A custom range takes two whole dates; a range the server would refuse (ends before it starts, more than 366 days, years
  outside 2000 to 2100) is named by the picker and asks nothing.
- **Address state.** `range` (`week`, `last-week`, `month`, `last-30` or `custom`), `from` and `to` (only for `custom`), `project`,
  `client` and `person`. The page writes the address only after a change, so `/dashboard/` keeps its address. A value that does not
  parse is read as no value: project keys are normalised, client and person ids must be UUIDs.
- **Which filters reach which figures.** The summary takes only the range, so the headline cards ignore the project, client and
  person filters (the section's note says so), and "my hours today", "my hours this week" and "open tasks" are the current figures
  the server computes (the note says so too). The task report takes the project, the ticket report the client, and the time reports
  all three. Each section's note names its scope. *Superseded by M4-E: the summary takes the three filters, and the headline cards
  follow them.*
- **Filter choices.** Each list holds up to 200 entries, the list maximum. The person list holds every staff account, inactive ones
  included, so past entries stay selectable; the client list holds every client.
- **Range picker.** A select of the five presets and two native date fields for a custom range, the app's own controls, instead of
  a calendar grid or the preset rows of the dataviz reference. The custom fields start from the days on screen.
- **Refetch.** A query keeps its previous answer while the new one loads (`keepPreviousData`); the figures fade to 60 % meanwhile.
- **CSV.** `GET /reports/time.csv` as a bearer fetch (`apiBlob`), saved by `saveBlob` (`app/src/lib/download.ts`, now shared with
  attachment downloads) as `time-report-<from>-<to>.csv`. `separator=semicolon` when the interface language is Spanish, `comma`
  otherwise. A `validation` answer (more than 50 000 entries) is shown as "narrow the range". The file starts with the byte-order
  mark and has the Spanish header (checked in the browser).
- **Staff home.** `/dashboard/` keeps the heading "Hola, {name}" and the role line, which the sign-in redirect and the e2e suite use.
  The account card (`WelcomePanel`) and its three keys are removed; the profile page shows the same details.
- **Portal counters** read `GET /portal/summary`: open is the four open statuses together, waiting is `waiting_on_client`, and
  resolved is the `resolved` status alone, the same group as the list's own filter.
- **Invalidation.** Time, task and ticket changes also invalidate `['reports']` (tickets too `['portal', 'summary']`), so the next
  read after a change is fresh and does not wait for the five-second stale time.
- **Accessibility.** Each chart is a `figure` labelled by its title with the summary as its description. The table view is a toggle
  (`aria-pressed`) that holds every value. Tooltips show the same figures as the table, and tooltips never gate a value. Recharts'
  keyboard layer is on (its default). Keyboard and screen-reader users reach every value through the table view.
- **Lists.** The overdue tasks list shows the server's twenty rows with the server's total, and says so when there are more. The
  over-estimate list shows up to twenty rows; the server's answer carries no total for it, so the card says "up to 20".
- **Not built.** Texture fills (the method's accessibility and print channel) and value labels on stacked segments. Readers in
  forced-colours or print mode use the tables. Keyboard focus shows the table, not a tooltip per bar.
- **Verification.** `scripts/gate.sh app`, `scripts/gate.sh e2e` (61 browser tests) and `scripts/gate.sh audit` pass. Headless Chrome
  against a throwaway server and database (outside the repository), in light and dark, at 1280 and 390 px: the staff home renders,
  the table views switch, the period and project filters change the address and the figures, the CSV downloads, an over-long,
  reversed and empty range show their states, and a task key opens the task sheet with the range kept.

### M4-D (e2e flows of this milestone, and the three open points of M4-C)

Taken where this file was silent. Code: `app/e2e/dashboard.spec.ts` (the staff dashboard, the portal counters), `app/e2e/dashboard-projects.spec.ts`
(more than eight projects), `app/e2e/console.spec.ts` (the browser console of the sign-in page and the dashboard in both schemes),
`app/e2e/support/reports.ts` (the helpers of the flows), `app/src/lib/reports/palette.test.ts` (the contrast of the tokens),
`app/src/lib/reports/axis.ts` and `axis.test.ts` (the round ticks of the hours axes).

- **Flows.** Every figure is read from the report API and compared with the screen, for the seeded data of the current week. The flows
  cover: the default range (the KPI tiles, the charts' summaries, the open tickets by status, the overdue list); a new range and a project
  filter (the address and the figures); the CSV (its saved name, the byte order mark, the Spanish header, one row per counted entry, the same
  total minutes); a range with no data (zeros and the empty states); two ranges the server would refuse (named by the picker, no report asked);
  the table views of the ranked charts, the tickets per week and the task status; an overdue task that opens its sheet with the range kept
  in the address; the phone width without sideways scrolling; the dark scheme; and the portal home counters against `GET /portal/summary`.
- **More than eight projects.** The flow writes nine projects (`OTH01` to `OTH09`) through the API, a task in each and two time entries, on
  3 to 9 March 2025, a range no seed day falls in. The expected series come from the project list of the API with the page's rule: the first
  eight keys in key order keep a colour slot, the others are grey, one series each, and the legend names "Otros proyectos" once. The flow checks
  the legend, the colour of every swatch (`var(--viz-series-N)` or `var(--viz-other)`), the table's columns and day totals, and the summaries of
  the stacked and of the ranked chart. The rule orders every project of the company, so a busy database can grey a large project in another
  view: after this flow runs, WEB (the largest project of the seed) is grey in the seeded default range. The rule stays as M4-C wrote it.
- **Hydration (React #418 with a dark system scheme).** The cause is the theme icon of the sign-in and invitation pages (`ThemeToggle` in
  `(auth)/layout.tsx`). next-themes knows the system scheme in the client's first render but not in the prerendered HTML, so the two icons
  differed and React reported a mismatch. The icon and the toggle's state now follow the mount (`useMounted`). Evidence: with the previous
  toggle, `console.spec.ts` fails in the dark scheme on both pages with "Minified React error #418"; with the fix it passes on both pages in both
  schemes, and the light scheme passed in both runs.
- **Contrast of the series.** Three light steps are darker than the reference's: aqua `#1baf7a` to `#19a674`, yellow `#eda100` to `#c68600`,
  magenta `#e87ba4` to `#d87298`. The dark steps are the reference's. Against the card surface (`#ffffff` light, `#171717` dark) every series
  colour and the grey of "other" reach 3:1 in both themes (light 3.08 to 5.77:1, dark 3.63 to 5.84:1). The validator of the dataviz method
  (`scripts/validate_palette.js`, run on those surfaces): the adjacent pairs pass in both themes (light CVD Delta E 9.0, normal vision 17.2;
  dark CVD 8.4, normal vision 19.3), and the first three slots pass the all-pairs check in both themes, which is the reference's series cap.
  All eight slots fail the all-pairs check in both themes, as the reference does; in light, the worst non-adjacent CVD pair is now yellow-ochre
  against orange (Delta E 1.6, where the original palette had green against orange at 3.2). Stacks and bars put neighbours side by side and
  every value is in the table, so this stays an open issue, not a change. `palette.test.ts` computes the contrast from the tokens of
  `globals.css`, and it fails on the original light tokens (aqua at 2.82:1).
- **Screenshots.** Each name is used once across the suite. The numbers 15 to 20 and 24 were used twice; the second users moved to 30 to 36
  (`portal.spec.ts`: 15, 19 and 20 to 30, 34 and 35; `work.spec.ts`: 16, 17 and 18 to 31, 32 and 33; `timesheet.spec.ts`: 24 to 36). New:
  41 (the dark scheme), 42 (more than eight projects), 43 (the portal home counters). 37 to 40 are the default range, the filtered range, the
  range with no data and the phone.
- **Layout after reading the screenshots.** (1) The filter row keeps one line at 1280 px with a custom range: the selects are 144 px wide
  and the dates 128 px. (2) The hours axes use round ticks (`niceAxis`: 1, 2, 2.5 or 5 times a power of ten, and the top value reaches the
  largest one); Recharts had split the domain evenly and printed 0,9 and 1,7. (3) The ranked bars size their names to the longest one (96 to
  200 px), so the task chart is no longer squeezed to a few pixels. (4) An empty chart states its message at the top of the card, not in a box
  as tall as the picture. (5) The stacked chart draws its legend when a grey series is present, so the grey has a name; a single grey project
  had no legend before. The M4-C rule "a legend for two or more series" is now "for two or more series, or a grey series".
- **Tests and tooling.** `pnpm -C app test` (node:test, no browser) is a step of the `app` part of `scripts/gate.sh`, with the contrast test
  and `axis.test.ts`. `app/tsconfig.json` allows `.ts` import extensions, because Node's ESM loader needs the extension of `./axis.ts` in the
  test. The tickets table of the default range is checked against the report's weeks.
- **Counts.** `scripts/gate.sh e2e` runs 76 browser tests: the 61 of M4-C, the 8 flows of `dashboard.spec.ts`, two more in it (the dark scheme
  and the portal counters), the nine-project flow and the four console checks.
- **Not changed.** The API, the generated types and the server. The portal screens other than the counters.

Open issues: (a) yellow and orange in light mode sit close under deuteranopia (all-pairs Delta E 1.6); revisit the order of the slots if a
chart with four or more series confuses them, as the reference advises. (b) The colour rule by key order greys a large project once there are
more than eight projects in the company (WEB in the seeded data); a per-chart rule would change the milestone's decision, so none was made.
(c) The top navigation of the signed-in shell is cut at the right edge of a 390 px screen (seen in the phone screenshot of the dashboard); it belongs to the shell, not to this milestone.

### M4-E (the headline cards follow the dashboard filters)

Added on 2026-11-14. Taken where this file was silent. Code: `server/src/domain/reports.rs` (`SummaryQuery`, `TicketScope`, `TASK_SCOPE`
and `summary`), `server/src/http/reports.rs`, `server/src/mcp/tools/reports.rs` (its arguments and schema are unchanged), the tests
`server/tests/api/reports.rs`, `server/tests/api/report_figures.rs` and the fixture `server/tests/common/reports.rs`; the app is
`app/src/components/dashboard/kpi-section.tsx`, `ticket-section.tsx`, `app/src/lib/api/reports.ts` and `app/src/hooks/use-reports.ts`.

- **The rule.** `GET /reports/summary` takes `project`, `client_id` and `user_id` beside `from` and `to`, with the meaning and the checks
  of `GET /reports/time`: a blank value is no filter; a project key of the wrong shape, and a client or person id that is not a UUID,
  is `validation` on that field; a well-formed value that matches nothing (an unknown project key, an id that names nobody) gives
  zero figures and `200`, as the time report does. `billable` is not a summary filter.
- **Team figures.** `team_minutes`, `billable_minutes` and `people_with_time` follow all three filters over the entries of the range
  (the time report's rule): the entry's project key, its project's client (an internal project matches no client) and its person.
  For the same filters they equal the totals of `GET /reports/time`.
- **Task figures.** The `all` counts (`open_all`, `overdue_all`, `completed_all`) follow `project` (the task's project key),
  `client_id` (the client of the task's project) and `user_id` (the task's assignee). Open and overdue are the current state, as before.
- **Ticket figures.** `open_by_status`, `created`, `resolved`, `first_response` and `resolution` follow `client_id` (the ticket's
  client), `project` (the ticket's project key) and `user_id` (the ticket's assignee). A ticket without a project matches only when no
  project filter is given, and a ticket without an assignee only when no person filter is given. A ticket's project and assignee are
  the columns of the ticket (the M3 form and `update_ticket`), so the seeded tickets with a project follow the project filter.
- **What never follows the filters.** The caller's own figures (`my_minutes_today`, `my_minutes_this_week`, and the `mine` counts
  `open_mine`, `overdue_mine`, `completed_mine`), the unread count `tickets.unread_for_me`, the day and the week (`today`, `week_from`,
  `week_to`), and `excluded_clients`, which counts the clients without consent that have any ticket, whatever the call asks (the
  consent rule and this count are unchanged from M4-A).
- **Consent.** The ticket figures keep the AI rule of M4-A: an AI-facing caller sees no ticket of a client without consent, under a
  filter as without one. A personal token that filters by such a client sees zero tickets of it, and `excluded_clients` still counts it.
- **MCP.** `get_dashboard_summary` keeps its arguments, its schema and its answer. The tool asks the domain with no filter, so its answer
  is the whole team's, as before. The tool list is unchanged (25 tools).
- **Names and types.** `PeriodQuery` is renamed `SummaryQuery`, which holds the three filters. `SummaryDto` keeps its fields. Only the doc
  comments of `SummaryDto`, `SummaryTasks` and `SummaryTickets` changed, and ts-rs copies those into the generated files, so
  `app/src/types/api/SummaryDto.ts`, `SummaryTasks.ts` and `SummaryTickets.ts` changed their comments and nothing else
  (`scripts/gen-types.sh`).
- **Fixture.** The standard report fixture gives its tickets a project and an assignee: T1 and T4 are on WEB (with Ben), T2 on WEB
  (with Ana), G1 on GLX (with Ana), G2 on GLX (with nobody), G3 has no project and is Ben's, and T3 and T5 have neither. No unfiltered
  figure reads these columns, so the hand table of `tests/api/reports.rs` is unchanged.
- **Hand-computed expectations.** `the_summary_filters_narrow_the_team_task_and_ticket_figures` checks four filtered cases (project WEB,
  person Ben, client Globex, project WEB with person Ana) with every figure of the summary, the medians and the 90th percentiles worked
  out from the fixture rows. `the_filters_leave_the_callers_own_figures_and_the_unread_count_as_they_are` checks that the caller's own
  figures do not move for four filters, and a personal token filtering Globex. `an_unknown_summary_filter_matches_nothing_as_the_time_report_does`
  checks an unknown project key and two ids that name nobody: zero figures, `200`, and the time report's zero totals. The refusals
  of the three filters are in `bad_queries_name_their_field`. `the_summary_agrees_with_the_time_task_and_ticket_reports_under_the_same_filters`
  checks the team minutes against the time report's totals, the open and overdue counts of a project against the task report, and the
  response times and the created count of a client against the ticket report.
- **Tickets chart.** The totals beside the created-against-resolved chart came from the summary without the client filter, while the
  bars follow the client. They now come from the summary with the client filter only (the ticket report takes no project and no person),
  so the text describes the bars beside it.
- **Notes.** The note of the headline cards says which figures do not follow the range or the filters: the caller's own figures, and
  the open and overdue tasks and the open tickets, which are the current state. The sentence that the filters do not apply is gone.
- **e2e.** `app/e2e/dashboard.spec.ts`, the flow `the headline cards follow the project filter and equal the filtered answer of the summary`:
  the page with the project WEB shows every card of the range equal to the filtered answer, the team hours differ from the unfiltered
  ones (the seed logs time on INT tasks on the current day), and the caller's own hours and unread count stay. Its screenshot is `44`.
- **Not changed.** The task and ticket reports and their filters, the time reports, the portal, the MCP tool list and the palette.

### Verification (verifier, 2026-11-14)

The verifier ran the gates of the brief and checked its points a to h by reading the code and its tests. The gate outputs are in `target/gate-logs/`.

- **Gates.** `scripts/gate.sh all`: the server part (fmt, clippy, drop-test-databases, test, types) and the app part (typecheck, lint, format, test with 8 node:test tests, build) pass. `e2e`: pass, 77 browser tests. `mcp`: pass. `audit`: pass; `cargo audit` reports only the two accepted warnings (glib, proc-macro-error) and `pnpm audit --prod` finds nothing. `desktop`: pass (debug build without bundle; the smoke in the nested compositor reports `SMOKE PASS`). `mcp-claude`: pass, run once: `claude -p` created a task, logged 15 minutes on it and drafted a reply to TK-1001 that no client of Acme can see; its question about the hours of the week made one call of the report tools. The gate checks the call log, not the wording of the answer. `app`, `e2e` and `desktop` were run again after the fix below, and pass.
- **Fix (point g).** The created-against-resolved ticket chart is one figure with its text summary, and that summary came from a second request (`GET /reports/summary` with the client filter). While the request was pending, or after it had failed, the figure showed an empty description. The chart now waits for the totals and shows their failure, as the other charts show theirs. The totals still come from the summary with the client filter (`app/src/components/dashboard/ticket-section.tsx`).
- **Points a to h.**
  - a. `summary`, `time`, `time.csv`, `tasks` and `tickets` answer `forbidden` to a user of Acme and to a user of Globex, and `unauthorized` without a token (`staff_only_routes_refuse_client_users_and_anonymous_callers`). `/portal/summary` answers `forbidden` to staff and counts the caller's client only (`the_portal_summary_counts_the_clients_own_tickets`, with an Acme user and a Globex user).
  - b. Each figure of each report has a value written by hand in a test: the hand table of `tests/api/reports.rs` (summary, time, tasks, tickets, portal), the clock tests of `report_figures.rs` (the caller's day and week, the default range, the overdue days), the percentile sets of 0, 1, 2 and 5 values, the controls of the seeded figures, and the MCP tests of `mcp_reports.rs`. The fixture covers a zone at UTC+14, an entry at 23:30 in Costa Rica, two deleted entries and a running timer. The three figures below equal the API.
  - c. A personal token leaves Globex out of the summary and of the ticket report, in REST and in MCP, and gets `excluded_clients` 1; a session gets every client and `excluded_clients` 0 (`tickets::ai_facing` is MCP or a personal token).
  - d. In `server/src/domain/reports.rs` the text placed into SQL is fixed (the `ReportGroup` columns, the static column names of the per-week queries and the constants); every filter and sort value is a bound parameter, and `group_by` and `split_by` reach the query only through the closed enum. No change.
  - e. The formula guard, the quoting, the byte order mark, the CRLF line ends, both separators and the 50,000-entry refusal are tested (`the_time_csv_has_a_bom_crlf_the_caller_language_and_the_formula_guard`, `the_semicolon_separator_quotes_the_cells_that_hold_it`, `a_csv_of_more_than_50000_entries_is_refused_on_to`, and the unit tests of `reports.rs`).
  - f. `server/src/mcp/` holds no SQL and no permission rule. The report tools call `domain::reports` and only page and fence the answer; the prompts embed a checked ISO day and the language name, never database data (`no_prompt_embeds_a_title_a_project_or_a_name_of_the_database`).
  - g. Every chart is a `ChartCard` with a text summary, its units (hours with one decimal, or counts) and an empty state. The headline cards send the range and the three filters to the summary, and the caller's own minutes and the unread count are computed without them. `app/src/messages/es.json` and `en.json` have the same 791 keys (checked by script).
  - h. Checked after the last run: no process, throwaway database or scratch folder of the verification is left.
- **Three figures, recomputed with psql.** A throwaway database was filled by `seed` on 2026-11-14 (the administrator's zone, America/Costa_Rica; the range 2026-10-18 to 2026-11-14). The psql queries are written apart from the Rust code and run in the database container; the API answers come from the server on that database.
  1. Team minutes: 5,585 minutes, 4,085 billable, 77 entries, equal to `summary.team_minutes`, `summary.billable_minutes` and the totals of the time report.
  2. First response of the 11 tickets created in the range: median 1,200.00 and 90th percentile 4,320.00 minutes, equal to `first_response` of `GET /reports/tickets`.
  3. Overdue open tasks: 3, equal to `overdue_total` of `GET /reports/tasks` (its list holds 3 rows) and to `tasks.overdue_all` of the summary.
- **Open issues.** (1) The `test` step of the server part and the `test` step of the app part write to the same file, `target/gate-logs/test.log`, so the second one replaces the first; the gate could name the two logs apart. Not changed. (2) The HTTP task-report tests treat the tasks due on 2026-11-03 and 2026-11-05 as overdue. They pass on every day after 2026-11-05, but they read the real day, unlike the other clock rules, which take `now`.

### Security review of M4 (findings 1 and 2)

A read-only security review of milestone 4 gave two findings. Both were checked against the code and both were real. Each has a test
that fails without its fix; the fix was undone in the working tree for the two limits, and the file was restored from a copy.

- **Finding 1, transfer slots (`server/src/http/attachments.rs`, `server/src/state.rs`, `server/src/domain/attachments.rs`).** A download
  took its slot before the caller and the ticket were checked, so a refused request answered `rate_limited` while the slots were full. An
  upload held its slot through the whole body read, and one user could hold all 16 slots. Changes: the checks run first
  (`attachments::authorize_download`, then the slot, then `attachments::read_download`; for an upload, `ensure_upload_target`, then the
  slot). A slot is now one of the process's slots and a share of its user (`AppState::take_transfer_slot`). A user holds at most
  `MAX_TRANSFERS_PER_USER` = 8: half of the process slots, and more than the six connections a browser opens to one origin. The app
  uploads one file after another, and the attachment images load a few at a time, so one tab stays under the share. `UserTransfers` keeps
  an entry only while its user holds a transfer. The body of an upload has one deadline, `UPLOAD_BODY_TIMEOUT` = 120 seconds, over the
  whole read and not one per chunk, because a per-chunk deadline lets a slow body hold its slot for ever. When the deadline passes, the
  answer is `validation` on `file` (422, "The upload took too long. Send the file again."). No error code is added, and the slot is given
  back before that answer is written. `AppState::upload_body_timeout` holds the deadline, so the test can shorten it. A download needs no
  deadline: the file is read into memory before the answer, and the slot is held only for that read.
  Tests (`server/tests/api/attachments.rs`): `a_refused_download_or_upload_is_answered_before_a_transfer_slot_is_taken` (429 for 404 without
  the reorder), `one_user_holds_no_more_transfers_than_its_share_and_the_others_are_served` (without the share the staff download is 429
  instead of 200), `a_stalled_upload_gives_its_slot_back_at_the_deadline` (without the deadline no answer comes within 10 seconds), and the
  unit tests of `state::tests`. The stalled uploads are real sockets: the test serves the router on a spare loopback port, which needs the
  dev-dependency feature `io-util` of tokio.
- **Finding 2, the MCP call log (`server/src/domain/mcp_calls.rs`, `server/src/mcp/auth.rs`, `server/src/mcp/server.rs`,
  `server/src/domain/validation.rs`, `server/src/domain/activity.rs`).** The client name in `_meta` went into `client_label` with its NUL.
  PostgreSQL refuses a NUL in text and in jsonb, so the `mcp_calls` row of the call was never written (only an error line was logged), and
  every write tool of that caller failed with `internal`, because the `activity` row with the same label is written in the same transaction.
  Changes: `validation::without_control_characters` removes the characters that the M4-0S text rule refuses (NUL and the other control
  characters, but not tab, line feed or carriage return). The client label (`client_label_of`), every logged text (`mcp_calls::logged_text`,
  which cleans before it redacts tokens, so a token split by a control character is still redacted) and the activity's logged text and
  label use it. The name of each logged argument is cleaned before the sensitive-name check, so `pass\u0000word` still has its value
  redacted. An argument that holds such a character in a name or in a text, nested ones too, is refused before the tool runs: `validation`
  on the top-level argument, or on `arguments` when the name itself holds the character. A refused call is logged like any other call. The
  error line of a failed call-log insert names the caller and the tool and says that the call is missing from `mcp_calls`. The repository has
  no alerting channel, so that error line is the alert.
  Tests (`server/tests/api/mcp.rs`): `a_control_character_in_a_client_name_is_left_out_of_the_log_and_the_activity` (the create answered
  `internal` without the fix), `a_control_character_in_an_argument_is_refused_before_the_tool_runs_and_the_call_is_logged` (no row without the
  fix), and the unit tests of `domain::mcp_calls`, `mcp::auth` and `domain::validation`.
- **Spec.** `docs/SPEC.md` section 3 states the upload and slot rules and the control characters of the log.
- **Not changed.** The app, the generated types, the MCP tool list and the REST shapes. A stalled body is `validation`, not 408, so the code
  list of the spec stays as it is.
