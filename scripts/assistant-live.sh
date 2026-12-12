#!/usr/bin/env bash
# scripts/assistant-live.sh: the live check of the ticket assistant (docs/milestones/M6-assistant.md, Tests; M6-C). It is a check
# for the owner, not a gate: when a connection is saved it calls the real provider, and that spends the provider's tokens.
#
# It reads the connection and the model that the administrator saved in the development database, starts a server on a free
# loopback port with the development settings (the same database, data folder and master key, so the stored key opens), signs in
# as a seeded client user, holds a two-message conversation with invented text, checks that a tool call changed the draft, and
# prints the tokens that the day's counters gained and what they cost at the prices of docs/research/meta-model-api.md. It never
# prints a key or a token. With no connection saved it says "skipped: no connection configured" and exits 0.
#
#   scripts/assistant-live.sh
#
# TASKEL_LIVE_DATABASE and TASKEL_LIVE_DATA_DIR name another database and data folder (the check of this script itself uses its own; the
# data folder holds the master key that opens the stored keys, so the two must belong together).
set -u

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="$ROOT/target/assistant-live"
SERVER_BIN="$ROOT/target/debug/taskel-server"
SERVER_PID=""
LIVE_DATA_DIR="${TASKEL_LIVE_DATA_DIR:-}"

# The development settings: the same .env that the server reads, and the development database of compose.yaml.
if [ -f "$ROOT/.env" ]; then
  set -a
  . "$ROOT/.env"
  set +a
fi
unset ANTHROPIC_API_KEY NEXT_PUBLIC_API_URL
export DATABASE_URL="${DATABASE_URL:-postgres://qdesk:qdesk_dev@127.0.0.1:54329/taskel}"
LIVE_DATABASE_URL="$DATABASE_URL"
DB_NAME="${DATABASE_URL##*/}"
if [ -n "${TASKEL_LIVE_DATABASE:-}" ]; then
  DB_NAME="$TASKEL_LIVE_DATABASE"
  LIVE_DATABASE_URL="${DATABASE_URL%/*}/$DB_NAME"
fi
# A relative data folder is relative to the repository, where the development server runs.
DATA_DIR="${LIVE_DATA_DIR:-${TASKEL_DATA_DIR:-$ROOT/data}}"
case "$DATA_DIR" in
  /*) ;;
  *) DATA_DIR="$ROOT/$DATA_DIR" ;;
esac

# Runs one SQL statement on the development container. The database name comes from .env, never from the user.
db_sql() {
  docker compose -f "$ROOT/compose.yaml" exec -T db psql -U qdesk -d "$DB_NAME" -At -F '|' -v ON_ERROR_STOP=1 -c "$1"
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
  fi
  SERVER_PID=""
}

trap 'stop_server' EXIT
trap 'exit 130' INT TERM HUP

run_live() {
  local saved provider model effort training port base_url i code
  mkdir -p "$OUT" || return 1

  echo "assistant-live: reading the saved assistant settings of the development database"
  if ! docker compose -f "$ROOT/compose.yaml" up -d --wait --wait-timeout 120 db >"$OUT/db.log" 2>&1; then
    echo "FAIL the database container did not start (see $OUT/db.log)"
    return 1
  fi
  # A database that the server has never migrated has no assistant tables, so nothing is saved in it.
  tables="$(db_sql "SELECT to_regclass('public.assistant_settings') IS NOT NULL" 2>"$OUT/db-query.log")" || {
    echo "FAIL the database could not be read (see $OUT/db-query.log)"
    return 1
  }
  if [ "$tables" != "t" ]; then
    echo "skipped: no connection configured"
    echo "assistant-live: the database has no assistant tables yet (the server creates them when it starts)"
    return 0
  fi
  # The connection's provider is read, never its key: the query selects no secret column.
  saved="$(db_sql "SELECT COALESCE(c.provider, ''), s.model, s.effort, s.allow_training FROM assistant_settings s LEFT JOIN model_connections c ON c.id = s.connection_id WHERE s.id = 1" 2>"$OUT/db-query.log")" || {
    echo "FAIL the saved settings could not be read (see $OUT/db-query.log)"
    return 1
  }
  IFS='|' read -r provider model effort training <<<"$saved"
  if [ -z "$provider" ]; then
    echo "skipped: no connection configured"
    return 0
  fi
  if [ -z "$model" ]; then
    echo "FAIL the assistant has a $provider connection but no model: choose one in Settings → Administration → AI models"
    return 1
  fi
  echo "assistant-live: the saved assistant uses the $provider connection, model $model, effort $effort"

  if [ -z "${TASKEL_SEED_PASSWORD:-}" ]; then
    echo "FAIL TASKEL_SEED_PASSWORD is not set: the seeded accounts that the check signs in with need it (see .env.example)"
    return 1
  fi

  echo "assistant-live: building the server"
  if ! cargo build --quiet -p taskel-server >"$OUT/server-build.log" 2>&1; then
    echo "FAIL the server does not build (see $OUT/server-build.log)"
    return 1
  fi

  port="$(free_port)" || {
    echo "FAIL no free loopback port"
    return 1
  }
  base_url="http://127.0.0.1:$port"
  echo "assistant-live: starting a server on $base_url with the development settings"
  # Only the server's own environment: the development .env as it is, with this address and database.
  env -u TASKEL_STATIC_DIR "DATABASE_URL=$LIVE_DATABASE_URL" "TASKEL_BIND=127.0.0.1:$port" \
    "TASKEL_PUBLIC_URL=$base_url" "TASKEL_WEB_URL=$base_url" "TASKEL_DATA_DIR=$DATA_DIR" \
    "$SERVER_BIN" serve >"$OUT/server.log" 2>&1 &
  SERVER_PID=$!
  code=""
  for i in $(seq 1 300); do
    if ! kill -0 "$SERVER_PID" 2>/dev/null; then
      echo "FAIL the server exited during start (see $OUT/server.log); a server that runs on the same database holds it (one per database), so stop the development server first"
      return 1
    fi
    code="$(curl -s -o /dev/null -w '%{http_code}' --max-time 2 "$base_url/healthz" 2>/dev/null)"
    [ "$code" = "200" ] && break
    sleep 0.1
  done
  if [ "$code" != "200" ]; then
    echo "FAIL the server did not answer on $base_url within 30 s (see $OUT/server.log)"
    return 1
  fi

  python3 -I - "$base_url" "$provider" "$model" <<'PY'
import json
import os
import sys
import urllib.error
import urllib.request

# The check: a client user of Acme (whose company has AI consent in the seed) talks to the assistant twice with invented text,
# and the administrator's day counters show what the run cost. Nothing printed here is a key or a token.
BASE, PROVIDER, MODEL = sys.argv[1], sys.argv[2], sys.argv[3]
PASSWORD = os.environ["TASKEL_SEED_PASSWORD"]
CLIENT_EMAIL = "user@acme.test"
ADMIN_EMAIL = "admin@taskel.test"

FIRST = (
    "Invented ticket for the live check: the export button on the reports page does nothing. "
    "It happens in Firefox 140 on Ubuntu 24.04."
)
SECOND = "Steps: open the reports page, press Export, and nothing is downloaded."

EMPTY_DRAFT = {
    "kind": "bug",
    "priority": None,
    "project": None,
    "title": None,
    "description": None,
    "steps_to_reproduce": None,
    "expected_behavior": None,
    "actual_behavior": None,
    "environment": None,
}

# The prices of docs/research/meta-model-api.md: USD per million tokens, input and output. Claude prices are not in the notes.
META_PRICES = {
    "muse-spark-1.3-contributor": (0.10, 0.20),
    "muse-spark-1.2-contributor": (0.10, 0.20),
    "muse-spark-1.3": (1.25, 4.25),
    "muse-spark-1.2": (1.25, 4.25),
    "muse-spark-1.1": (1.25, 4.25),
    "muse-ember-1.0": (0.10, 0.50),
    "muse-wonder-1.0": (4.00, 20.00),
}


class Failure(Exception):
    pass


def open_request(method, path, token=None, body=None, stream=False):
    headers = {"Accept": "text/event-stream" if stream else "application/json"}
    data = None
    if body is not None:
        data = json.dumps(body).encode("utf-8")
        headers["Content-Type"] = "application/json"
    if token is not None:
        headers["Authorization"] = "Bearer " + token
    request = urllib.request.Request(BASE + path, data=data, headers=headers, method=method)
    try:
        return urllib.request.urlopen(request, timeout=240)
    except urllib.error.HTTPError as error:
        try:
            envelope = json.loads(error.read().decode("utf-8")).get("error", {})
        except (ValueError, AttributeError):
            envelope = {}
        raise Failure(
            f"{method} {path} answered HTTP {error.code} "
            f"({envelope.get('code', 'no code')}: {envelope.get('message', 'no message')})"
        )


def call(method, path, token=None, body=None):
    with open_request(method, path, token, body) as response:
        return json.loads(response.read().decode("utf-8"))


def sign_in(email):
    answer = call("POST", "/api/v1/auth/login", body={"email": email, "password": PASSWORD, "client": "web"})
    return answer["token"]


def usage(admin_token):
    settings = call("GET", "/api/v1/admin/assistant", token=admin_token)
    return settings["input_tokens_today"], settings["output_tokens_today"]


def send(client_token, session_id, text, draft):
    """One message of the conversation: its stream, read to its end, as (event, data) pairs."""
    events = []
    with open_request(
        "POST",
        f"/api/v1/assistant/sessions/{session_id}/messages",
        client_token,
        {"text": text, "draft": draft},
        stream=True,
    ) as response:
        name, data = None, []
        for raw in response:
            line = raw.decode("utf-8").rstrip("\r\n")
            if line == "":
                if data:
                    events.append((name or "message", "\n".join(data)))
                name, data = None, []
            elif line.startswith(":"):
                continue
            elif line.startswith("event:"):
                name = line[len("event:") :].strip()
            elif line.startswith("data:"):
                value = line[len("data:") :]
                data.append(value[1:] if value.startswith(" ") else value)
        if data:
            events.append((name or "message", "\n".join(data)))
    parsed = [(name, json.loads(payload)) for name, payload in events]
    failures = [payload for name, payload in parsed if name == "error"]
    if failures:
        raise Failure(f"the exchange failed: {failures[0].get('code')}: {failures[0].get('message')}")
    return parsed


def main():
    client = sign_in(CLIENT_EMAIL)
    admin = sign_in(ADMIN_EMAIL)
    status = call("GET", "/api/v1/assistant/status", token=client)
    if not status["available"]:
        raise Failure(f"the assistant is not available to the client: {status.get('reason')}")
    print(
        f"assistant-live: the client is served by {status['provider']}; "
        f"trains on the content: {'yes' if status['trains_on_content'] else 'no'}"
    )
    before_input, before_output = usage(admin)

    session = call("POST", "/api/v1/assistant/sessions", token=client, body={"draft": EMPTY_DRAFT})
    session_id = session["id"]

    first = send(client, session_id, FIRST, EMPTY_DRAFT)
    drafts = [payload for name, payload in first if name == "draft"]
    changed = sorted({field for event in drafts for field in event["changed"]})
    if not changed:
        raise Failure("no tool call changed the draft in the first message")
    done = [payload for name, payload in first if name == "done"]
    if not done:
        raise Failure("the first answer ended without a done event")
    print(f"assistant-live: message 1 answered ({len(done[-1]['message']['text'])} characters); "
          f"the tool changed: {', '.join(changed)}")
    print(f"assistant-live: missing after message 1: required "
          f"{', '.join(drafts[-1]['missing_required']) or 'none'}; recommended "
          f"{', '.join(drafts[-1]['missing_recommended']) or 'none'}")

    current = drafts[-1]["draft"] if drafts else EMPTY_DRAFT
    second = send(client, session_id, SECOND, current)
    done = [payload for name, payload in second if name == "done"]
    if not done:
        raise Failure("the second answer ended without a done event")
    print(f"assistant-live: message 2 answered ({len(done[-1]['message']['text'])} characters)")

    after_input, after_output = usage(admin)
    tokens_in = after_input - before_input
    tokens_out = after_output - before_output
    print(f"assistant-live: tokens gained by the day's counters: input {tokens_in}, output {tokens_out} "
          "(the counters are the whole server's for the UTC day)")
    if PROVIDER == "meta" and MODEL in META_PRICES:
        price_in, price_out = META_PRICES[MODEL]
        cost = (tokens_in * price_in + tokens_out * price_out) / 1_000_000
        print(f"assistant-live: estimated cost USD {cost:.6f} at the prices of docs/research/meta-model-api.md "
              "(every input token at the input price: the counters do not separate the cache)")
    elif PROVIDER == "gemini":
        print(f"assistant-live: no price for {MODEL}: on Gemini's free tier the call costs nothing, and Google may use what "
              "it receives to improve its products (docs/research/gemini-openai-api.md); the tokens above are the figure")
    else:
        print(f"assistant-live: no price for {MODEL} in docs/research/ (the Claude prices are not in the notes); "
              "the tokens above are the figure")
    print("assistant-live: PASS")


try:
    main()
except Failure as error:
    print(f"FAIL {error}")
    sys.exit(1)
except (OSError, ValueError, KeyError) as error:
    print(f"FAIL the live check stopped: {type(error).__name__}")
    sys.exit(1)
PY
}

run_live
exit $?
