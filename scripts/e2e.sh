#!/usr/bin/env bash
# scripts/e2e.sh: the gate's `e2e` part (docs/SPEC.md section 6; docs/milestones/M1-identity.md, Tests).
#
# Builds the web export, starts the stand-in of the model providers (taskel-standin) on a spare loopback port, starts the
# server on another spare port against a throwaway database of the development container, seeds that database with the
# development accounts, and runs the Playwright suite of app/e2e in headless Chrome. The server alone lists the stand-in's
# origin in TASKEL_ASSISTANT_CUSTOM_ORIGINS, the only address a model connection may carry, so its connections can point at the
# stand-in (docs/milestones/M6-assistant.md, M6-C and the M6 security review). Then it stops the stand-in and the server and
# drops the database, also when a test fails. The server pins the one OAuth client of scripts/fixtures/oauth-clients.json
# (TASKEL_OAUTH_CLIENTS_FILE, milestone M5-D), so the OAuth flows never fetch a document. Everything it writes stays under target/e2e;
# the screenshots of the main screens are in target/e2e/screens.
#
#   scripts/e2e.sh     (the gate runs it as `scripts/gate.sh e2e`)
#   scripts/e2e.sh e2e/ai-models-narrow.spec.ts   (the arguments go to `playwright test`: one file while a test is written)
set -u

# The arguments of this script go to `playwright test`; the gate passes none, so it runs the whole suite.
PLAYWRIGHT_ARGS=("$@")

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="$ROOT/target/e2e"
SERVER_BIN="$ROOT/target/debug/taskel-server"
STANDIN_BIN="$ROOT/target/debug/taskel-standin"

SERVER_PID=""
STANDIN_PID=""
CREATED_DB=0
DB_NAME=""
CLEANUP_FAILED=0

# The development database of compose.yaml. Its server hosts the throwaway databases too.
if [ -f "$ROOT/.env" ]; then
  set -a
  . "$ROOT/.env"
  set +a
fi
export DATABASE_URL="${DATABASE_URL:-postgres://qdesk:qdesk_dev@127.0.0.1:54329/taskel}"
# The development API address (app/.env.development) must never reach the production export (M1-C).
unset NEXT_PUBLIC_API_URL

# Runs one SQL statement on the development server through its container. The database name is ours, never user input.
db_sql() {
  docker compose -f "$ROOT/compose.yaml" exec -T db psql -U qdesk -d taskel -q -v ON_ERROR_STOP=1 -c "$1"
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
    echo "e2e: server stopped (pid $SERVER_PID)"
  fi
  SERVER_PID=""
}

stop_standin() {
  local i
  if [ -n "$STANDIN_PID" ] && kill -0 "$STANDIN_PID" 2>/dev/null; then
    kill -TERM "$STANDIN_PID" 2>/dev/null
    for i in $(seq 1 100); do
      kill -0 "$STANDIN_PID" 2>/dev/null || break
      sleep 0.1
    done
    kill -KILL "$STANDIN_PID" 2>/dev/null
  fi
  if [ -n "$STANDIN_PID" ]; then
    wait "$STANDIN_PID" 2>/dev/null
    echo "e2e: stand-in stopped (pid $STANDIN_PID)"
  fi
  STANDIN_PID=""
}

# Runs on every exit: the server, the stand-in and the throwaway database go away, whatever the tests did.
on_exit() {
  local code=$?
  stop_server
  stop_standin
  if [ "$CREATED_DB" -eq 1 ]; then
    if db_sql "DROP DATABASE IF EXISTS \"$DB_NAME\" WITH (FORCE)" >>"$OUT/db.log" 2>&1; then
      echo "e2e: dropped the throwaway database $DB_NAME"
    else
      echo "FAIL the throwaway database $DB_NAME was not dropped (see $OUT/db.log)"
      CLEANUP_FAILED=1
    fi
  fi
  rm -rf "$OUT/tmp" "$OUT/data"
  if [ "$CLEANUP_FAILED" -ne 0 ] && [ "$code" -eq 0 ]; then
    code=1
  fi
  exit "$code"
}

run_e2e() {
  local rc=0 port base_url i code
  cd "$ROOT" || return 1
  rm -rf "$OUT/screens" "$OUT/results" "$OUT/tmp" "$OUT/data"
  mkdir -p "$OUT/tmp" "$OUT/data" "$OUT/screens" || return 1

  if [ -z "${TASKEL_SEED_PASSWORD:-}" ]; then
    echo "FAIL TASKEL_SEED_PASSWORD is not set: the development accounts need it (see .env.example)"
    return 1
  fi

  echo "e2e: starting the development database container"
  if ! docker compose up -d --wait --wait-timeout 120 db >"$OUT/db.log" 2>&1; then
    echo "FAIL the database container did not start (see $OUT/db.log)"
    return 1
  fi

  echo "e2e: building the web export"
  if ! pnpm -C "$ROOT/app" build >"$OUT/build.log" 2>&1; then
    echo "FAIL the web export does not build (see $OUT/build.log)"
    return 1
  fi
  if grep -rqF -- 'localhost:8787' "$ROOT/app/out"; then
    echo "FAIL app/out contains localhost:8787, the development API address: the production build must not use it"
    return 1
  fi

  echo "e2e: building the server"
  if ! cargo build --quiet -p taskel-server >"$OUT/server-build.log" 2>&1; then
    echo "FAIL the server does not build (see $OUT/server-build.log)"
    return 1
  fi
  [ -x "$SERVER_BIN" ] || {
    echo "FAIL $SERVER_BIN is missing after the build"
    return 1
  }

  echo "e2e: building the stand-in of the model providers"
  if ! cargo build --quiet -p taskel-standin >"$OUT/standin-build.log" 2>&1; then
    echo "FAIL the stand-in does not build (see $OUT/standin-build.log)"
    return 1
  fi
  [ -x "$STANDIN_BIN" ] || {
    echo "FAIL $STANDIN_BIN is missing after the build"
    return 1
  }
  # The stand-in takes a free port and says where it listens on its first line (`listening on http://127.0.0.1:PORT`).
  echo "e2e: starting the stand-in on a spare loopback port"
  "$STANDIN_BIN" --port 0 >"$OUT/standin.out" 2>"$OUT/standin.log" &
  STANDIN_PID=$!
  standin_url=""
  for i in $(seq 1 300); do
    if ! kill -0 "$STANDIN_PID" 2>/dev/null; then
      echo "FAIL the stand-in exited during start (see $OUT/standin.log)"
      return 1
    fi
    standin_url="$(sed -n 's/^listening on //p' "$OUT/standin.out" | head -n 1)"
    [ -n "$standin_url" ] && break
    sleep 0.1
  done
  case "$standin_url" in
    http://127.0.0.1:[0-9]*) ;;
    *)
      echo "FAIL the stand-in did not say where it listens (see $OUT/standin.out)"
      return 1
      ;;
  esac

  port="$(free_port)" || {
    echo "FAIL no free loopback port"
    return 1
  }
  base_url="http://127.0.0.1:$port"
  DB_NAME="qd_e2e_$(date +%s)_$$"
  # The same server and user as DATABASE_URL, with the throwaway database as its database.
  E2E_DATABASE_URL="${DATABASE_URL%/*}/$DB_NAME"

  echo "e2e: creating the throwaway database $DB_NAME"
  if ! db_sql "CREATE DATABASE \"$DB_NAME\"" >"$OUT/db.log" 2>&1; then
    echo "FAIL the throwaway database could not be created (see $OUT/db.log)"
    return 1
  fi
  CREATED_DB=1

  # Everything the server and the seed read: this database, this address, the export, and no assistant key.
  E2E_ENV=(
    -u ANTHROPIC_API_KEY
    -u TASKEL_ADMIN_PASSWORD
    "DATABASE_URL=$E2E_DATABASE_URL"
    "TASKEL_BIND=127.0.0.1:$port"
    "TASKEL_PUBLIC_URL=$base_url"
    "TASKEL_WEB_URL=$base_url"
    "TASKEL_CORS_ORIGINS=$base_url"
    "TASKEL_STATIC_DIR=$ROOT/app/out"
    "TASKEL_DATA_DIR=$OUT/data"
    "TASKEL_OAUTH_CLIENTS_FILE=$ROOT/scripts/fixtures/oauth-clients.json"
  )

  # The server alone may give its model connections a custom address: the stand-in's origin is the only one it lists (M6-C, and
  # the M6 security review: the list is the only switch of custom addresses).
  # A webhook may call the stand-in too, which answers 404 to it (docs/webhooks.md).
  SERVER_ENV=("${E2E_ENV[@]}" "TASKEL_ASSISTANT_CUSTOM_ORIGINS=$standin_url" "TASKEL_WEBHOOK_PRIVATE_ORIGINS=$standin_url")
  echo "e2e: starting the server on $base_url"
  env "${SERVER_ENV[@]}" "$SERVER_BIN" serve >"$OUT/server.log" 2>&1 &
  SERVER_PID=$!
  for i in $(seq 1 300); do
    if ! kill -0 "$SERVER_PID" 2>/dev/null; then
      echo "FAIL the server exited during start (see $OUT/server.log)"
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

  echo "e2e: seeding the development accounts"
  if ! env "${E2E_ENV[@]}" "$SERVER_BIN" seed >"$OUT/seed.log" 2>&1; then
    echo "FAIL the seed did not run (see $OUT/seed.log)"
    return 1
  fi

  echo "e2e: running the browser tests in headless Chrome"
  env TMPDIR="$OUT/tmp" TASKEL_E2E_BASE_URL="$base_url" TASKEL_E2E_STANDIN_URL="$standin_url" \
    PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1 pnpm -C "$ROOT/app" exec playwright test "${PLAYWRIGHT_ARGS[@]}" >"$OUT/playwright.log" 2>&1
  rc=$?
  tail -n 120 "$OUT/playwright.log"
  if [ "$rc" -ne 0 ]; then
    echo "FAIL the browser tests (full output in $OUT/playwright.log, screenshots of failures in $OUT/results)"
    return "$rc"
  fi
  echo "e2e: all browser tests passed; the screens are in $OUT/screens"
  return 0
}

trap 'exit 130' INT TERM HUP
trap on_exit EXIT
run_e2e
exit $?
