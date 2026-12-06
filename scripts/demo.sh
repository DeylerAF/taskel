#!/usr/bin/env bash
# scripts/demo.sh: the gate's `demo` part (docs/SPEC.md section 6; docs/demo.md; docs/milestones/M7-closing.md, The demo).
#
# Fills a throwaway database of the development container with `seed --demo`, starts the server on a spare loopback port with the
# web export, the stand-in of the model providers as its only custom origin, and the demonstration's OAuth client pinned, then runs
# the walk of app/e2e/demo in headless Chrome at 1280 by 800. The walk follows docs/demo.md step by step: each step's screen is saved
# under target/demo/screens, and the whole walk is one video under target/demo/video, encoded with ffmpeg from the screencast of
# the page (app/e2e/demo/recorder.ts). The server, the stand-in and the throwaway
# database go away afterwards, also when the walk fails. The password of the demonstration accounts is generated for each run.
#
#   scripts/demo.sh     (the gate runs it as `scripts/gate.sh demo`)
set -u

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="$ROOT/target/demo"
SERVER_BIN="$ROOT/target/debug/taskel-server"
STANDIN_BIN="$ROOT/target/debug/taskel-standin"
VIDEO_FILE="$OUT/video/taskel-walk.webm"

SERVER_PID=""
STANDIN_PID=""
CREATED_DB=0
DB_NAME=""
CLEANUP_FAILED=0

# The development database of compose.yaml. Its server hosts the throwaway database too.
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

# A password for the demonstration accounts, 24 URL-safe characters, new for every run. It is not written to any file.
demo_password() {
  python3 -I -c 'import secrets; print(secrets.token_urlsafe(18))'
}

stop_process() {
  local pid="$1" name="$2" i
  if [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null; then
    kill -TERM "$pid" 2>/dev/null
    for i in $(seq 1 100); do
      kill -0 "$pid" 2>/dev/null || break
      sleep 0.1
    done
    kill -KILL "$pid" 2>/dev/null
  fi
  if [ -n "$pid" ]; then
    wait "$pid" 2>/dev/null
    echo "demo: $name stopped (pid $pid)"
  fi
}

# Runs on every exit: the server, the stand-in and the throwaway database go away, whatever the walk did.
on_exit() {
  local code=$?
  stop_process "$SERVER_PID" server
  SERVER_PID=""
  stop_process "$STANDIN_PID" stand-in
  STANDIN_PID=""
  if [ "$CREATED_DB" -eq 1 ]; then
    if db_sql "DROP DATABASE IF EXISTS \"$DB_NAME\" WITH (FORCE)" >>"$OUT/db.log" 2>&1; then
      echo "demo: dropped the throwaway database $DB_NAME"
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

run_demo() {
  local rc=0 port base_url i code standin_url password
  cd "$ROOT" || return 1
  # The video is encoded with ffmpeg (the command on PATH, or TASKEL_DEMO_FFMPEG): it is checked before anything starts.
  if ! command -v "${TASKEL_DEMO_FFMPEG:-ffmpeg}" >/dev/null 2>&1; then
    echo "FAIL ffmpeg is needed to encode the video of the walk: install it, or point TASKEL_DEMO_FFMPEG at it"
    return 1
  fi
  rm -rf "$OUT/screens" "$OUT/video" "$OUT/frames" "$OUT/results" "$OUT/tmp" "$OUT/data" "$OUT/walk.json"
  mkdir -p "$OUT/tmp" "$OUT/data" "$OUT/screens" "$OUT/video" || return 1

  echo "demo: starting the development database container"
  if ! docker compose up -d --wait --wait-timeout 120 db >"$OUT/db.log" 2>&1; then
    echo "FAIL the database container did not start (see $OUT/db.log)"
    return 1
  fi

  echo "demo: building the web export"
  if ! pnpm -C "$ROOT/app" build >"$OUT/build.log" 2>&1; then
    echo "FAIL the web export does not build (see $OUT/build.log)"
    return 1
  fi
  if grep -rqF -- 'localhost:8787' "$ROOT/app/out"; then
    echo "FAIL app/out contains localhost:8787, the development API address: the production build must not use it"
    return 1
  fi

  echo "demo: building the server and the stand-in of the model providers"
  if ! cargo build --quiet -p taskel-server -p taskel-standin >"$OUT/server-build.log" 2>&1; then
    echo "FAIL the server or the stand-in does not build (see $OUT/server-build.log)"
    return 1
  fi
  [ -x "$SERVER_BIN" ] && [ -x "$STANDIN_BIN" ] || {
    echo "FAIL the binaries are missing after the build"
    return 1
  }

  # The stand-in takes a free port and says where it listens on its first line (`listening on http://127.0.0.1:PORT`).
  echo "demo: starting the stand-in on a spare loopback port"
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
  password="$(demo_password)"
  DB_NAME="qd_demo_$(date +%s)_$$"
  # The same server and user as DATABASE_URL, with the throwaway database as its database.
  local demo_database_url="${DATABASE_URL%/*}/$DB_NAME"

  echo "demo: creating the throwaway database $DB_NAME"
  if ! db_sql "CREATE DATABASE \"$DB_NAME\"" >"$OUT/db.log" 2>&1; then
    echo "FAIL the throwaway database could not be created (see $OUT/db.log)"
    return 1
  fi
  CREATED_DB=1

  # What the seed and the server read: this database, this address, the export, the data folder of the walk, and the pinned
  # OAuth client of the walk. No assistant key, and the one custom origin is the stand-in's.
  local demo_env=(
    -u ANTHROPIC_API_KEY
    -u TASKEL_ADMIN_PASSWORD
    -u TASKEL_SEED_PASSWORD
    "DATABASE_URL=$demo_database_url"
    "TASKEL_BIND=127.0.0.1:$port"
    "TASKEL_PUBLIC_URL=$base_url"
    "TASKEL_WEB_URL=$base_url"
    "TASKEL_CORS_ORIGINS=$base_url"
    "TASKEL_STATIC_DIR=$ROOT/app/out"
    "TASKEL_DATA_DIR=$OUT/data"
    "TASKEL_DEMO_PASSWORD=$password"
    "TASKEL_OAUTH_CLIENTS_FILE=$ROOT/scripts/fixtures/demo-oauth-clients.json"
  )

  echo "demo: filling the throwaway database with the demonstration company"
  if ! env "${demo_env[@]}" "$SERVER_BIN" seed --demo >"$OUT/seed.log" 2>&1; then
    echo "FAIL the demonstration data did not load (see $OUT/seed.log)"
    return 1
  fi

  # The model connection of the walk points at the stand-in: the server lists that origin and no other.
  echo "demo: starting the server on $base_url"
  env "${demo_env[@]}" "TASKEL_ASSISTANT_CUSTOM_ORIGINS=$standin_url" "$SERVER_BIN" serve >"$OUT/server.log" 2>&1 &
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

  echo "demo: walking through docs/demo.md in headless Chrome"
  env TMPDIR="$OUT/tmp" TASKEL_E2E_BASE_URL="$base_url" TASKEL_E2E_STANDIN_URL="$standin_url" TASKEL_DEMO_PASSWORD="$password" \
    TASKEL_E2E_OAUTH_CLIENTS="$ROOT/scripts/fixtures/demo-oauth-clients.json" PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1 \
    pnpm -C "$ROOT/app" exec playwright test -c e2e/demo/demo.config.ts "$@" >"$OUT/playwright.log" 2>&1
  rc=$?
  tail -n 60 "$OUT/playwright.log"
  if [ "$rc" -ne 0 ]; then
    echo "FAIL the walk (full output in $OUT/playwright.log; the last screen it reached is in $OUT/screens)"
    return "$rc"
  fi
  if [ ! -s "$VIDEO_FILE" ] || [ ! -s "$OUT/walk.json" ]; then
    echo "FAIL the walk ended without its video or its record (see $OUT/playwright.log)"
    return 1
  fi
  rm -rf "$OUT/results"
  echo "demo: the walk is in $VIDEO_FILE; its screens are in $OUT/screens"
  return 0
}

trap 'exit 130' INT TERM HUP
trap on_exit EXIT
run_demo "$@"
exit $?
