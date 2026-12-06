#!/usr/bin/env bash
# scripts/mcp.sh: the gate's `mcp` and `mcp-claude` parts (docs/milestones/M2-work-and-mcp.md, MCP server and Tests).
#
#   scripts/mcp.sh inspector   the gate's `mcp` part: no Claude usage
#   scripts/mcp.sh oauth       the OAuth section of the gate's `mcp` part (milestone M5-D): no Claude usage
#   scripts/mcp.sh claude      the gate's `mcp-claude` part: runs `claude -p` and spends Claude usage, once per milestone
#
# Every mode starts the server on a spare loopback port against a throwaway database of the development container, seed the
# development accounts and make a personal token of the development member with `create-token`. Then:
#   inspector  runs the MCP Inspector CLI (a pinned version, through pnpm; nothing is installed globally). It lists the tools
#              and calls get_me, create_task, get_project, log_time and list_time_entries, and asserts on the answers (the
#              text people wrote sits under user_content, M3-0), on the mcp_calls
#              rows and on the activity rows that carry via = mcp. Its ticket part (M3-C) searches the tickets, reads a
#              ticket of Acme, is refused on a ticket of Globex (no AI consent) and on an update that names a title, drafts a
#              reply, and checks that a client of Acme sees neither the draft's id nor its text through REST. Its report part
#              (M4-B) reads the summary, the hours of the member by project (whose names must sit under user_content), and the
#              ticket report, which leaves Globex out; it lists the three prompts, reads each one, and refuses a date that is
#              not one.
#   claude     runs `claude -p` with the server attached through a generated MCP config, asks for a task and a logged time,
#              and asserts in the database that both exist and were written through MCP. It also reads the seeded ticket
#              TK-1001 of Acme and drafts a reply to it, and asserts that the draft exists with drafted_via = mcp and that
#              the client of Acme sees neither its id nor its text through REST (M3-C). Then it asks for the hours of this
#              week by project and asserts in the call log that a report tool was called (M4-B; the wording of the answer is
#              not checked).
#   oauth      the OAuth section (milestone M5-D, docs/milestones/M5-oauth.md): scripts/mcp-oauth-check.py acts as Claude's client
#              against the pinned client of scripts/fixtures/oauth-clients.json (TASKEL_OAUTH_CLIENTS_FILE, never fetched): the 401
#              challenge, both metadata documents, an authorization request, the approval by a staff session, the token exchange,
#              tools/list and a tool call with the access token, a refresh, and a repeated refresh whose answer was lost, which the
#              grace window answers (M7-0S, item 1; a reuse after the window is a server test). Then the call log must show the
#              get_me calls of that client, made as the staff member.
# The server, the throwaway database, the data folder of its attachments and the MCP config (it holds the token) go away on every
# exit, also when a step fails.
# Everything the run writes stays under target/mcp.
set -u

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# claude_cli: the Claude Code CLI with its own sign-in only (scripts/lib/mcp-claude-cli.sh, checked by the `mcp` part).
. "$ROOT/scripts/lib/mcp-claude-cli.sh"
OUT="$ROOT/target/mcp"
SERVER_BIN="$ROOT/target/debug/taskel-server"
CHECK="$ROOT/scripts/mcp-check.py"
CLIENT_CHECK="$ROOT/scripts/mcp-client-check.py"
OAUTH_CHECK="$ROOT/scripts/mcp-oauth-check.py"
# The one client that the server pins for the OAuth section and the e2e suite (milestone M5-D). It is never fetched.
OAUTH_CLIENTS="$ROOT/scripts/fixtures/oauth-clients.json"
MEMBER_EMAIL="member@taskel.test"
# A client user of Acme, which has AI consent in the development seed: it reads its tickets through REST in the checks.
CLIENT_EMAIL="user@acme.test"
# Pinned: 2.13.0 was published on 2026-10-28, so it is more than two weeks old, and its engines field accepts the Node of this
# machine. Versions 2.14 and 2.15 were published in November 2026 and need a newer Node.
INSPECTOR="@modelcontextprotocol/inspector@2.13.0"

MODE="${1:-}"
case "$MODE" in
  inspector | claude | oauth) ;;
  *)
    echo "usage: scripts/mcp.sh inspector|claude|oauth" >&2
    exit 2
    ;;
esac

SERVER_PID=""
CREATED_DB=0
DB_NAME=""
CLEANUP_FAILED=0
BASE_URL=""
TOKEN=""
SERVER_ENV=()

# The development database of compose.yaml. Its server hosts the throwaway databases too.
if [ -f "$ROOT/.env" ]; then
  set -a
  . "$ROOT/.env"
  set +a
fi
export DATABASE_URL="${DATABASE_URL:-postgres://qdesk:qdesk_dev@127.0.0.1:54329/taskel}"
# The development API address (app/.env.development) must never reach a build of this run (M1-C).
unset NEXT_PUBLIC_API_URL

# Runs one SQL statement on the development server, in the development database. The statements are ours, never user input.
db_sql() {
  docker compose -f "$ROOT/compose.yaml" exec -T db psql -U qdesk -d taskel -q -v ON_ERROR_STOP=1 -c "$1"
}

# Runs one query in the throwaway database and prints its single value.
db_value() {
  docker compose -f "$ROOT/compose.yaml" exec -T db psql -U qdesk -d "$DB_NAME" -At -v ON_ERROR_STOP=1 -c "$1"
}

# A loopback port that nothing listens on right now.
free_port() {
  python3 -I -c '
import socket

sock = socket.socket()
sock.bind(("127.0.0.1", 0))
print(sock.getsockname()[1])
sock.close()
'
}

stop_server() {
  local i
  if [ -n "$SERVER_PID" ] && kill -0 "$SERVER_PID" 2>/dev/null; then
    kill -TERM "$SERVER_PID" 2>/dev/null
    for i in $(seq 1 100); do
      kill -0 "$SERVER_PID" 2>/dev/null || break
      sleep 0.1
    done
    kill -KILL "$SERVER_PID" 2>/dev/null
  fi
  if [ -n "$SERVER_PID" ]; then
    wait "$SERVER_PID" 2>/dev/null
    echo "mcp: server stopped (pid $SERVER_PID)"
  fi
  SERVER_PID=""
}

# Runs on every exit: the server, the MCP config, the data folder of the server and the throwaway database go away, whatever the
# steps did. The attachments in the data folder belong to the throwaway database, so they go with it (as scripts/e2e.sh does).
on_exit() {
  local code=$?
  stop_server
  if [ "$CREATED_DB" -eq 1 ]; then
    if db_sql "DROP DATABASE IF EXISTS \"$DB_NAME\" WITH (FORCE)" >>"$OUT/db.log" 2>&1; then
      echo "mcp: dropped the throwaway database $DB_NAME"
    else
      echo "FAIL the throwaway database $DB_NAME was not dropped (see $OUT/db.log)"
      CLEANUP_FAILED=1
    fi
  fi
  rm -f "$OUT/claude-mcp.json"
  rm -rf "$OUT/data"
  if [ "$CLEANUP_FAILED" -ne 0 ] && [ "$code" -eq 0 ]; then
    code=1
  fi
  exit "$code"
}

# Starts the server and makes the token. Sets BASE_URL, DB_NAME, SERVER_ENV and TOKEN.
start_stack() {
  local port i code database_url
  rm -rf "$OUT"
  mkdir -p "$OUT" || return 1
  cd "$ROOT" || return 1

  if [ -z "${TASKEL_SEED_PASSWORD:-}" ]; then
    echo "FAIL TASKEL_SEED_PASSWORD is not set: the development accounts need it (see .env.example)"
    return 1
  fi
  echo "mcp: starting the development database container"
  if ! docker compose up -d --wait --wait-timeout 120 db >"$OUT/db.log" 2>&1; then
    echo "FAIL the database container did not start (see $OUT/db.log)"
    return 1
  fi
  echo "mcp: building the server"
  if ! cargo build --quiet -p taskel-server >"$OUT/server-build.log" 2>&1; then
    echo "FAIL the server does not build (see $OUT/server-build.log)"
    return 1
  fi
  port="$(free_port)" || {
    echo "FAIL no free loopback port"
    return 1
  }
  BASE_URL="http://127.0.0.1:$port"
  DB_NAME="qd_mcp_$(date +%s)_$$"
  database_url="${DATABASE_URL%/*}/$DB_NAME"

  echo "mcp: creating the throwaway database $DB_NAME"
  if ! db_sql "CREATE DATABASE \"$DB_NAME\"" >"$OUT/db.log" 2>&1; then
    echo "FAIL the throwaway database could not be created (see $OUT/db.log)"
    return 1
  fi
  CREATED_DB=1

  # Everything the server, the seed and create-token read: this database, this address, and no assistant key.
  SERVER_ENV=(
    -u ANTHROPIC_API_KEY
    -u TASKEL_ADMIN_PASSWORD
    "DATABASE_URL=$database_url"
    "TASKEL_BIND=127.0.0.1:$port"
    "TASKEL_PUBLIC_URL=$BASE_URL"
    "TASKEL_WEB_URL=$BASE_URL"
    "TASKEL_CORS_ORIGINS=$BASE_URL"
    "TASKEL_DATA_DIR=$OUT/data"
    "TASKEL_OAUTH_CLIENTS_FILE=$OAUTH_CLIENTS"
  )

  echo "mcp: starting the server on $BASE_URL"
  env "${SERVER_ENV[@]}" "$SERVER_BIN" serve >"$OUT/server.log" 2>&1 &
  SERVER_PID=$!
  code=""
  for i in $(seq 1 300); do
    if ! kill -0 "$SERVER_PID" 2>/dev/null; then
      echo "FAIL the server exited during start (see $OUT/server.log)"
      return 1
    fi
    code="$(curl -s -o /dev/null -w '%{http_code}' --max-time 2 "$BASE_URL/healthz" 2>/dev/null)"
    [ "$code" = "200" ] && break
    sleep 0.1
  done
  if [ "$code" != "200" ]; then
    echo "FAIL the server did not answer on $BASE_URL within 30 s (see $OUT/server.log)"
    return 1
  fi

  echo "mcp: seeding the development accounts"
  if ! env "${SERVER_ENV[@]}" "$SERVER_BIN" seed >"$OUT/seed.log" 2>&1; then
    echo "FAIL the seed did not run (see $OUT/seed.log)"
    return 1
  fi

  # The token is captured, never printed: standard output of create-token is the token and nothing else.
  echo "mcp: creating a personal token for $MEMBER_EMAIL"
  if ! TOKEN="$(env "${SERVER_ENV[@]}" "$SERVER_BIN" create-token --email "$MEMBER_EMAIL" --name "gate $MODE" --days 1 2>"$OUT/create-token.log")"; then
    echo "FAIL create-token did not run (see $OUT/create-token.log)"
    return 1
  fi
  case "$TOKEN" in
    qdp_*) ;;
    *)
      echo "FAIL create-token did not print a personal token (see $OUT/create-token.log)"
      return 1
      ;;
  esac
  return 0
}

# One call of the MCP Inspector CLI against the server with the token. Its JSON answer goes to the file named first.
inspect() {
  local output="$1"
  shift
  pnpm --silent dlx "$INSPECTOR" --cli "$BASE_URL/mcp" --transport http \
    --header "Authorization: Bearer $TOKEN" --format json --quiet "$@" >"$output" 2>"$output.log"
}

# One tool call through the Inspector, stored as NAME.json. A tool error fails the step.
call() {
  local name="$1" tool="$2" arguments="$3"
  if ! inspect "$OUT/$name.json" --method tools/call --tool-name "$tool" --tool-args-json "$arguments"; then
    echo "FAIL $tool could not be called (see $OUT/$name.json.log)"
    return 1
  fi
  if ! python3 -I "$CHECK" ok "$OUT/$name.json"; then
    echo "FAIL $tool answered a tool error (see $OUT/$name.json)"
    return 1
  fi
}

# One tool call through the Inspector that the server must refuse, stored as NAME.json. The Inspector exits with an error for a
# tool error and still writes the answer, so the answer decides: it must be a tool error, and an answer that is a result fails
# the step (milestone M3-C).
refused() {
  local name="$1" tool="$2" arguments="$3"
  inspect "$OUT/$name.json" --method tools/call --tool-name "$tool" --tool-args-json "$arguments"
  if ! python3 -I "$CHECK" failed "$OUT/$name.json"; then
    echo "FAIL $tool was not refused (see $OUT/$name.json and $OUT/$name.json.log)"
    return 1
  fi
}

# One prompt through the Inspector, stored as NAME.json. The arguments are key=value pairs (milestone M4-B).
prompt() {
  local name="$1" prompt_name="$2"
  shift 2
  if ! inspect "$OUT/$name.json" --method prompts/get --prompt-name "$prompt_name" --prompt-args "$@"; then
    echo "FAIL the prompt $prompt_name could not be read (see $OUT/$name.json.log)"
    return 1
  fi
}

# One prompt that the server must refuse (milestone M4-B). The Inspector exits with an error for it and prints the server's
# message on its error envelope (its code is `error`, not the JSON-RPC number), so the message named MESSAGE decides.
prompt_refused() {
  local name="$1" prompt_name="$2" message="$3"
  shift 3
  inspect "$OUT/$name.json" --method prompts/get --prompt-name "$prompt_name" --prompt-args "$@"
  if ! grep -q -- "$message" "$OUT/$name.json.log" 2>/dev/null; then
    echo "FAIL the prompt $prompt_name was not refused with \"$message\" (see $OUT/$name.json.log)"
    return 1
  fi
}

# The id of the newest draft that MCP made on the ticket TK-NUMBER, read from the throwaway database (milestone M3-C).
mcp_draft_id() {
  db_value "SELECT m.id FROM ticket_messages m JOIN tickets t ON t.id = m.ticket_id WHERE t.number = $1 AND m.state = 'draft' AND m.drafted_via = 'mcp' ORDER BY m.created_at DESC LIMIT 1"
}

# The client of Acme reads its tickets through REST, and none of the texts given here may show in the answers (milestone M3-C).
client_sees_no() {
  local key="$1"
  shift
  python3 -I "$CLIENT_CHECK" "$BASE_URL" "$CLIENT_EMAIL" "$key" "$@"
}

# The call log and the activity rows of the member, read from the throwaway database.
assert_rows() {
  local key="$1" title="$2" calls created logged expected
  calls="$(db_value "SELECT string_agg(tool || ':' || ok::text, ' ' ORDER BY at, id) FROM mcp_calls WHERE user_id = (SELECT id FROM users WHERE email = '$MEMBER_EMAIL')")"
  for expected in get_me:true create_task:true get_project:true log_time:true list_time_entries:true search_tickets:true get_ticket:true reply_to_ticket:true update_ticket:false get_dashboard_summary:true get_time_report:true get_ticket_report:true; do
    case " $calls " in
      *" $expected "*) ;;
      *)
        echo "FAIL the call log has no $expected call: $calls"
        return 1
        ;;
    esac
  done
  created="$(db_value "SELECT count(*) FROM activity WHERE via = 'mcp' AND action = 'task.created' AND data->>'key' = '$key' AND data->>'title' = '$title'")"
  if [ "$created" != "1" ]; then
    echo "FAIL the task $key has no task.created row written through MCP"
    return 1
  fi
  logged="$(db_value "SELECT count(*) FROM activity WHERE via = 'mcp' AND action = 'time.logged' AND data->>'key' = '$key'")"
  if [ "${logged:-0}" -lt 1 ]; then
    echo "FAIL the task $key has no time.logged row written through MCP"
    return 1
  fi
}

run_inspector() {
  local title today key reply_text draft_id drafted from
  title="Gate task $(date +%s)"
  today="$(date +%F)"

  echo "mcp: listing the tools with the MCP Inspector $INSPECTOR"
  if ! inspect "$OUT/tools-list.json" --method tools/list; then
    echo "FAIL the Inspector could not list the tools (see $OUT/tools-list.json.log)"
    return 1
  fi
  python3 -I "$CHECK" tools "$OUT/tools-list.json" || return 1

  echo "mcp: calling get_me"
  call get-me get_me '{}' || return 1
  python3 -I "$CHECK" equals "$OUT/get-me.json" structuredContent.email "$MEMBER_EMAIL" || return 1
  python3 -I "$CHECK" equals "$OUT/get-me.json" structuredContent.role member || return 1

  echo "mcp: creating a task and logging time on it"
  call create-task create_task "{\"project\":\"WEB\",\"title\":\"$title\",\"assignee\":\"me\",\"estimate_minutes\":30}" || return 1
  key="$(python3 -I "$CHECK" get "$OUT/create-task.json" structuredContent.key)" || return 1
  # The title is text a person wrote: it comes back under user_content, and not at the top level (M3-0).
  python3 -I "$CHECK" equals "$OUT/create-task.json" structuredContent.user_content.title "$title" || return 1
  python3 -I "$CHECK" absent "$OUT/create-task.json" structuredContent.title || return 1
  call log-time log_time "{\"task\":\"$key\",\"date\":\"$today\",\"minutes\":30,\"note\":\"gate\"}" || return 1
  python3 -I "$CHECK" equals "$OUT/log-time.json" structuredContent.minutes 30 || return 1
  python3 -I "$CHECK" equals "$OUT/log-time.json" structuredContent.user_content.note gate || return 1
  python3 -I "$CHECK" absent "$OUT/log-time.json" structuredContent.note || return 1

  echo "mcp: reading the project of the task"
  call get-project get_project '{"key":"WEB"}' || return 1
  python3 -I "$CHECK" equals "$OUT/get-project.json" structuredContent.key WEB || return 1
  python3 -I "$CHECK" absent "$OUT/get-project.json" structuredContent.name || return 1

  echo "mcp: listing the time entries of the member"
  call list-time list_time_entries '{"user_id":"me"}' || return 1
  python3 -I "$CHECK" at-least "$OUT/list-time.json" structuredContent.total 1 || return 1

  echo "mcp: checking the schemas of the ticket tools: no free text in update_ticket, a reply can only be a draft"
  python3 -I "$CHECK" closed-schema "$OUT/tools-list.json" update_ticket || return 1
  python3 -I "$CHECK" closed-schema "$OUT/tools-list.json" reply_to_ticket || return 1

  echo "mcp: searching the tickets, which leaves out the clients without AI consent"
  call search-tickets search_tickets '{}' || return 1
  python3 -I "$CHECK" at-least "$OUT/search-tickets.json" structuredContent.total 1 || return 1
  python3 -I "$CHECK" equals "$OUT/search-tickets.json" structuredContent.excluded_clients 1 || return 1

  echo "mcp: reading a ticket of Acme and refusing a ticket of Globex, which has no AI consent"
  call get-ticket get_ticket '{"key":"TK-1001"}' || return 1
  # The client's title is text a client wrote: it comes back under external_content, and not at the top level (M3-C).
  python3 -I "$CHECK" equals "$OUT/get-ticket.json" structuredContent.external_content.title "The contact form goes blank" || return 1
  python3 -I "$CHECK" absent "$OUT/get-ticket.json" structuredContent.title || return 1
  refused get-ticket-globex get_ticket '{"key":"TK-1005"}' || return 1

  echo "mcp: updating a ticket, and refusing an update that names its title"
  call update-ticket update_ticket '{"key":"TK-1001","priority":"urgent"}' || return 1
  python3 -I "$CHECK" equals "$OUT/update-ticket.json" structuredContent.priority urgent || return 1
  refused update-title update_ticket '{"key":"TK-1001","title":"Changed by a reader"}' || return 1

  echo "mcp: drafting a reply to TK-1001, and checking that no client of Acme sees the draft"
  reply_text="Gate draft $(date +%s): we are looking at the form."
  call reply-ticket reply_to_ticket "{\"key\":\"TK-1001\",\"body\":\"$reply_text\"}" || return 1
  python3 -I "$CHECK" equals "$OUT/reply-ticket.json" structuredContent.state draft || return 1
  python3 -I "$CHECK" equals "$OUT/reply-ticket.json" structuredContent.drafted_via mcp || return 1
  python3 -I "$CHECK" absent "$OUT/reply-ticket.json" structuredContent.body || return 1
  draft_id="$(python3 -I "$CHECK" get "$OUT/reply-ticket.json" structuredContent.id)" || return 1
  drafted="$(db_value "SELECT count(*) FROM ticket_messages WHERE id = '$draft_id' AND state = 'draft' AND drafted_via = 'mcp' AND visibility = 'public'")"
  if [ "$drafted" != "1" ]; then
    echo "FAIL the reply to TK-1001 is not a public draft made through MCP"
    return 1
  fi
  client_sees_no TK-1001 "$draft_id" "$reply_text" || return 1

  # The report tools (milestone M4-B) read the four weeks that the seed filled, today included. The time report names its
  # projects under user_content, the ticket report leaves out Globex (no AI consent), and the prompts are listed and read.
  from="$(date -d '-27 days' +%F)"
  echo "mcp: reading the figures of the last four weeks through the report tools"
  call report-summary get_dashboard_summary "{\"from\":\"$from\",\"to\":\"$today\"}" || return 1
  python3 -I "$CHECK" equals "$OUT/report-summary.json" structuredContent.from "$from" || return 1
  python3 -I "$CHECK" at-least "$OUT/report-summary.json" structuredContent.team_minutes 1 || return 1
  python3 -I "$CHECK" at-least "$OUT/report-summary.json" structuredContent.tasks.open_all 1 || return 1

  echo "mcp: reading the hours of the member by project, whose names come back under user_content"
  call report-time get_time_report "{\"from\":\"$from\",\"to\":\"$today\",\"group_by\":\"project\",\"user_id\":\"me\"}" || return 1
  python3 -I "$CHECK" at-least "$OUT/report-time.json" structuredContent.total 1 || return 1
  python3 -I "$CHECK" rows-fenced "$OUT/report-time.json" || return 1

  echo "mcp: reading the ticket report, which leaves out Globex, the client without AI consent"
  call report-tickets get_ticket_report "{\"from\":\"$from\",\"to\":\"$today\"}" || return 1
  python3 -I "$CHECK" equals "$OUT/report-tickets.json" structuredContent.excluded_clients 1 || return 1
  python3 -I "$CHECK" lacks "$OUT/report-tickets.json" Globex || return 1

  echo "mcp: listing the prompts and reading each one, and refusing a prompt argument that is not a date"
  if ! inspect "$OUT/prompts-list.json" --method prompts/list; then
    echo "FAIL the Inspector could not list the prompts (see $OUT/prompts-list.json.log)"
    return 1
  fi
  python3 -I "$CHECK" prompts "$OUT/prompts-list.json" || return 1
  prompt prompt-standup daily_standup date="$today" language=en || return 1
  python3 -I "$CHECK" contains "$OUT/prompt-standup.json" "list_time_entries" || return 1
  python3 -I "$CHECK" contains "$OUT/prompt-standup.json" "$today" || return 1
  prompt prompt-timesheet weekly_timesheet week="$today" language=es || return 1
  python3 -I "$CHECK" contains "$OUT/prompt-timesheet.json" "get_time_report" || return 1
  prompt prompt-triage triage_new_tickets language=en || return 1
  python3 -I "$CHECK" contains "$OUT/prompt-triage.json" "reply_to_ticket" || return 1
  prompt_refused prompt-refused daily_standup "Use an ISO date" date=2026-02-30 || return 1

  echo "mcp: checking the call log and the activity rows"
  assert_rows "$key" "$title" || return 1
}

run_claude() {
  local title today prompt rc key created logged draft_id drafted report_prompt reports
  title="Gate task via Claude $(date +%s)"
  today="$(date +%F)"
  # The MCP config holds the token: it is written with owner-only permissions and removed on exit.
  if ! ( umask 077 && printf '{"mcpServers":{"taskel":{"type":"http","url":"%s/mcp","headers":{"Authorization":"Bearer %s"}}}}\n' "$BASE_URL" "$TOKEN" >"$OUT/claude-mcp.json" ); then
    echo "FAIL the MCP config could not be written"
    return 1
  fi
  # The prompt comes first: --allowedTools takes several names, and the prompt must not be read as one of them.
  prompt="Create a task titled \"$title\" in the project WEB, assigned to me. Then log 15 minutes on that task for the work date $today with the note \"gate\". Then read the ticket TK-1001 with get_ticket and draft a short public reply to it with reply_to_ticket, thanking the client and saying that the team is looking at the form. The reply is only a draft, so do not look for a way to send it. Answer with the task key only."
  echo "mcp: running claude -p with the server attached (this spends Claude usage)"
  claude_cli -p "$prompt" --model haiku \
    --mcp-config "$OUT/claude-mcp.json" --strict-mcp-config \
    --allowedTools mcp__taskel__create_task mcp__taskel__log_time \
    mcp__taskel__get_ticket mcp__taskel__reply_to_ticket \
    >"$OUT/claude.out" 2>"$OUT/claude.log"
  rc=$?
  if [ "$rc" -ne 0 ]; then
    echo "FAIL claude -p exited with $rc (see $OUT/claude.log)"
    return 1
  fi

  key="$(db_value "SELECT data->>'key' FROM activity WHERE via = 'mcp' AND action = 'task.created' AND data->>'title' = '$title'")"
  if [ -z "$key" ]; then
    echo "FAIL claude -p did not create the task \"$title\" through MCP (see $OUT/claude.out)"
    return 1
  fi
  created="$(db_value "SELECT count(*) FROM tasks t JOIN projects p ON p.id = t.project_id WHERE p.key = 'WEB' AND t.title = '$title'")"
  logged="$(db_value "SELECT count(*) FROM activity WHERE via = 'mcp' AND action = 'time.logged' AND data->>'key' = '$key' AND data->>'minutes' = '15'")"
  if [ "$created" != "1" ] || [ "${logged:-0}" -lt 1 ]; then
    echo "FAIL the task $key or its 15 minutes are missing from the database (see $OUT/claude.out)"
    return 1
  fi
  # The reply is a draft that MCP made on TK-1001, and no client of Acme can see it through REST (milestone M3-C).
  draft_id="$(mcp_draft_id 1001)"
  if [ -z "$draft_id" ]; then
    echo "FAIL claude -p did not draft a reply to TK-1001 through MCP (see $OUT/claude.out)"
    return 1
  fi
  drafted="$(db_value "SELECT count(*) FROM ticket_messages WHERE id = '$draft_id' AND state = 'draft' AND drafted_via = 'mcp' AND visibility = 'public'")"
  if [ "$drafted" != "1" ]; then
    echo "FAIL the reply to TK-1001 is not a public draft made through MCP (see $OUT/claude.out)"
    return 1
  fi
  if ! client_sees_no TK-1001 "$draft_id"; then
    echo "FAIL a client of Acme can see the draft $draft_id (see $OUT/claude.out)"
    return 1
  fi
  echo "mcp: claude -p drafted a reply to TK-1001 that no client of Acme can see"
  echo "mcp: claude -p created $key and logged 15 minutes through MCP"

  # The report question (milestone M4-B): the call log decides whether a report tool was called through MCP. The wording of the
  # answer is never checked.
  echo "mcp: asking claude -p for the hours of this week by project (this spends Claude usage)"
  report_prompt="How many hours did I log this week, by project? Use the time report of the taskel server for the figures, and answer in one short paragraph."
  claude_cli -p "$report_prompt" --model haiku \
    --mcp-config "$OUT/claude-mcp.json" --strict-mcp-config \
    --allowedTools mcp__taskel__get_time_report mcp__taskel__get_dashboard_summary \
    >"$OUT/claude-report.out" 2>"$OUT/claude-report.log"
  rc=$?
  if [ "$rc" -ne 0 ]; then
    echo "FAIL claude -p (the report question) exited with $rc (see $OUT/claude-report.log)"
    return 1
  fi
  reports="$(db_value "SELECT count(*) FROM mcp_calls WHERE user_id = (SELECT id FROM users WHERE email = '$MEMBER_EMAIL') AND tool IN ('get_time_report', 'get_dashboard_summary') AND ok")"
  if [ "${reports:-0}" -lt 1 ]; then
    echo "FAIL claude -p called no report tool through MCP (see $OUT/claude-report.out)"
    return 1
  fi
  echo "mcp: claude -p read the figures through $reports report call(s) of MCP"
}

# The OAuth section (milestone M5-D). The script acts as Claude's client against the pinned client, with no network and no Claude usage.
# Then the call log must show the get_me calls of that token as the staff member, labelled with the client's host (milestone M5-B).
run_oauth() {
  local calls
  echo "mcp: running the OAuth section against the pinned client (no network, no Claude usage)"
  if ! python3 -I "$OAUTH_CHECK" "$BASE_URL" "$OAUTH_CLIENTS" "$MEMBER_EMAIL" >"$OUT/oauth.log" 2>&1; then
    cat "$OUT/oauth.log"
    echo "FAIL the OAuth section did not pass (see $OUT/oauth.log)"
    return 1
  fi
  cat "$OUT/oauth.log"
  calls="$(db_value "SELECT count(*) FROM mcp_calls WHERE user_id = (SELECT id FROM users WHERE email = '$MEMBER_EMAIL') AND tool = 'get_me' AND ok AND client_label = 'gate-client.example'")"
  if [ "${calls:-0}" -lt 2 ]; then
    echo "FAIL the call log has no get_me call of the OAuth client made as $MEMBER_EMAIL (see $OUT/oauth.log)"
    return 1
  fi
  echo "mcp: the call log holds $calls get_me calls of the OAuth client, made as $MEMBER_EMAIL"
}

trap 'exit 130' INT TERM HUP
trap on_exit EXIT

if ! start_stack; then
  exit 1
fi
case "$MODE" in
  inspector) run_inspector ;;
  claude) run_claude ;;
  oauth) run_oauth ;;
esac
exit $?
