#!/usr/bin/env bash
# Quality gate of SPEC section 6.
#
#   scripts/gate.sh [server|app|e2e|desktop|bundle|audit|mcp|mcp-claude|docker|demo|all]   default: all (= server + app). e2e, desktop,
#   bundle, audit, mcp, mcp-claude, docker and demo are opt-in because they are slow or need the network: e2e builds the export, starts a
#   server on a throwaway database and drives headless Chrome (scripts/e2e.sh); audit checks the dependencies (scripts/audit.sh);
#   docker builds the image and runs it against a throwaway database (scripts/docker.sh, milestone M7-A); bundle builds the Linux
#   package of the desktop shell and runs the smoke against its release build (scripts/bundle.sh, milestone M7-B); demo fills a
#   throwaway database with the demonstration data and records the walk of docs/demo.md (scripts/demo.sh, milestone M7-C).
#
# Prints one line per step, `PASS <step> (<seconds>s)` or `FAIL <step> (<seconds>s)`, writes each step's full output
# to target/gate-logs/<step>.log, and exits with the number of failed steps.
set -u

# The server tests run at most this many at once (`cargo test --test-threads`). Every `#[sqlx::test]` pool of the test process
# draws its connections from one master pool of 20 connections, and a test pool may hold five of them, so four tests at once
# always find a connection. With all tests in parallel a request could wait many seconds for one (milestone M5-0S, item 10).
SERVER_TEST_THREADS=4

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PART="${1:-all}"

case "$PART" in
  server | app | e2e | desktop | bundle | audit | mcp | mcp-claude | docker | demo | all) ;;
  *)
    echo "usage: scripts/gate.sh [server|app|e2e|desktop|bundle|audit|mcp|mcp-claude|docker|demo|all]" >&2
    exit 2
    ;;
esac

cd "$ROOT" || exit 2
LOG_DIR="$ROOT/target/gate-logs"
mkdir -p "$LOG_DIR"
failed=0

# The server reads .env itself. The gate needs the same values for the test database and the type check.
if [ -f "$ROOT/.env" ]; then
  set -a
  . "$ROOT/.env"
  set +a
fi
export DATABASE_URL="${DATABASE_URL:-postgres://qdesk:qdesk_dev@127.0.0.1:54329/taskel}"
# The development API address (app/.env.development) must never reach the production export (M1-C).
unset NEXT_PUBLIC_API_URL

# step NAME COMMAND...: runs the command with its output in target/gate-logs/NAME.log and reports PASS or FAIL.
step() {
  local name="$1"
  shift
  local started finished elapsed_ms status
  started=$(date +%s%N)
  "$@" >"$LOG_DIR/$name.log" 2>&1
  status=$?
  finished=$(date +%s%N)
  elapsed_ms=$(((finished - started) / 1000000))
  local seconds
  seconds=$(printf '%d.%01d' $((elapsed_ms / 1000)) $(((elapsed_ms % 1000) / 100)))
  if [ "$status" -eq 0 ]; then
    echo "PASS $name (${seconds}s)"
  else
    echo "FAIL $name (${seconds}s)"
    failed=$((failed + 1))
  fi
}

# server_tests: the test step needs the database, so it is started when it is not running (idempotent). After a failing run the
# `_sqlx_test_*` databases that it left behind are dropped (scripts/drop-test-databases.sh, milestone M3-0). The step keeps the
# status of the tests; a failed drop is printed in the log and does not hide the test failure.
server_tests() {
  docker compose up -d --wait --wait-timeout 120 db || return 1
  local status=0
  cargo test -p taskel-server -- --test-threads="$SERVER_TEST_THREADS" || status=$?
  if [ "$status" -ne 0 ]; then
    "$ROOT/scripts/drop-test-databases.sh" || true
  fi
  return "$status"
}

run_server() {
  step fmt cargo fmt --all --check
  step clippy cargo clippy -p taskel-server --all-targets -- -D warnings
  step drop-test-databases scripts/tests/drop-test-databases-test.sh
  step gate-logs scripts/tests/gate-logs-test.sh
  # The operator's files and tools (milestone M7 review): the trial script with a fake docker, the workflow pins, the variables of
  # .env.example and the statements of docs/deploy.md that a mistake would make unsafe.
  step try-local-test scripts/tests/try-local-test.sh
  step workflows scripts/tests/workflows-test.sh
  step env-example scripts/tests/env-example-test.sh
  step deploy-doc scripts/tests/deploy-doc-test.sh
  step server-test server_tests
  # The scripted stand-in of the model providers is a crate of its own (server/standin); its tests run here too (M5-0S, item 9).
  step standin-test cargo test -p taskel-standin
  step types scripts/gen-types.sh --check
}

# app_build: the production export. It must not contain the development API address, or the web portal and the
# desktop app would call a localhost server (docs/SPEC.md section 4, M1-C). It returns instead of exiting, so the
# gate keeps running and counts the failure.
app_build() {
  pnpm -C app build || return 1
  if grep -rqF -- 'localhost:8787' "$ROOT/app/out"; then
    echo "app/out contains localhost:8787, the development API address: the production build must not use it" >&2
    return 1
  fi
}

# app: typecheck, lint and format of the web app, its unit tests (`pnpm -C app test`: node:test, no browser), then the export.
run_app() {
  step typecheck pnpm -C app typecheck
  step lint pnpm -C app lint
  step format pnpm -C app format:check
  step app-test pnpm -C app test
  step build app_build
}

# desktop: the unit tests of the shell (token store with a stand-in keyring and without one, tray model, file names and the saved
# name, the server address rules), the debug build without a bundle, and the smoke of the debug build (scripts/desktop-smoke.sh).
run_desktop() {
  step desktop-test cargo test -p taskel-desktop
  step tauri-build pnpm -C app tauri build --debug --no-bundle
  step smoke scripts/desktop-smoke.sh
}

# e2e: the browser suite of milestone M1 against its own server and database (scripts/e2e.sh cleans up after itself).
run_e2e() {
  step e2e scripts/e2e.sh
}

# audit: the dependency checks of scripts/audit.sh (cargo-audit, pnpm audit, no SQLite driver). Its self-test runs first, so
# the gate also shows that the checks still report the failures they must report.
run_audit() {
  step audit-script-test scripts/tests/audit-test.sh
  step audit scripts/audit.sh
}

# mcp: the MCP endpoint through the MCP Inspector CLI, with no Claude usage, then the OAuth section of milestone M5-D, which acts as
# Claude's client against the pinned client of scripts/fixtures/oauth-clients.json (no network, no Claude usage). mcp-claude: the same
# setup with `claude -p`, which spends Claude usage, so it is a part of its own and runs once per milestone (scripts/mcp.sh).
run_mcp() {
  step mcp-claude-env scripts/tests/mcp-claude-env-test.sh
  step mcp scripts/mcp.sh inspector
  step mcp-oauth scripts/mcp.sh oauth
}

run_mcp_claude() {
  step mcp-claude scripts/mcp.sh claude
}

# docker: the image of the Dockerfile, built and run on a throwaway database of the development container, with its checks and its
# cleanup (scripts/docker.sh, milestone M7-A). It is a part of its own because the first build takes many minutes.
run_docker() {
  step docker scripts/docker.sh
}

# bundle: the Linux package of the desktop shell (a .deb) and the smoke against the release build of the shell (scripts/bundle.sh,
# milestone M7-B). It is a part of its own because the release build takes several minutes.
run_bundle() {
  step bundle scripts/bundle.sh
}

# demo: the walk of docs/demo.md on a throwaway database filled by `seed --demo`, in headless Chrome, with its screens and its video
# (scripts/demo.sh, milestone M7-C). It is a part of its own: it builds the export and the server, and records the video.
run_demo() {
  step demo scripts/demo.sh
}

case "$PART" in
  server) run_server ;;
  app) run_app ;;
  e2e) run_e2e ;;
  desktop) run_desktop ;;
  bundle) run_bundle ;;
  audit) run_audit ;;
  mcp) run_mcp ;;
  mcp-claude) run_mcp_claude ;;
  docker) run_docker ;;
  demo) run_demo ;;
  all)
    run_server
    run_app
    ;;
esac

exit "$failed"
