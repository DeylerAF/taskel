#!/usr/bin/env bash
# Self-test of scripts/try-local.sh (milestone M7 review). The trial is refused before anything is touched when its database name or
# its folder is not its own; a failed build creates and drops nothing; a seed that fails leaves no half-filled database, and the next
# start fills an empty one; a database without users is filled by the next start, and a filled one is not seeded again.
#
# The script is run as a copy inside target/try-local-test/, with a fake cargo, pnpm, docker and server. No database, no server and no
# folder of the owner's is used: the fake docker keeps the databases in a state folder of the test.
set -u

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
WORK="$ROOT/target/try-local-test"
TREE="$WORK/tree"
BIN="$WORK/bin"
STATE="$WORK/state"
PORT=18797
failures=0

rm -rf -- "$WORK"
mkdir -p "$TREE/scripts" "$TREE/target/debug" "$TREE/data" "$BIN" "$STATE"
cp "$ROOT/scripts/try-local.sh" "$TREE/scripts/try-local.sh"
chmod +x "$TREE/scripts/try-local.sh"
printf 'TASKEL_SEED_PASSWORD=try-local-test-seed\n' >"$TREE/.env"

# The server: `migrate` needs the database named by DATABASE_URL, creates its users table and so its user count, and `seed` fills it.
cat >"$TREE/target/debug/taskel-server" <<'SH'
#!/usr/bin/env bash
set -eu
db="${DATABASE_URL##*/}"
echo "server $*" >>"$FAKE_STATE/calls.log"
case "${1:-serve}" in
  migrate)
    [[ -e "$FAKE_STATE/db_$db" ]] || { echo "no database $db" >&2; exit 1; }
    [[ -e "$FAKE_STATE/users_$db" ]] || echo 0 >"$FAKE_STATE/users_$db"
    ;;
  seed)
    [[ -z "${FAKE_SEED_FAIL:-}" ]] || { echo "the seed refused" >&2; exit 1; }
    echo 12 >"$FAKE_STATE/users_$db"
    ;;
  serve)
    echo "fake server serving $db"
    ;;
esac
SH

# The docker of the test: `compose ... up` starts nothing; `exec -T db psql` answers the statements of the script from the state folder.
cat >"$BIN/docker" <<'SH'
#!/usr/bin/env bash
set -eu
echo "docker $*" >>"$FAKE_STATE/calls.log"
[[ "$*" == *" exec -T db psql "* ]] || exit 0
db=""
sql=""
while [[ $# -gt 0 ]]; do
  case "$1" in
    -d) db="$2"; shift 2 ;;
    -c) sql="$2"; shift 2 ;;
    *) shift ;;
  esac
done
case "$sql" in
  "SELECT count(*) FROM pg_database WHERE datname = '"*)
    name="${sql#*datname = \'}"
    name="${name%\'}"
    if [[ -e "$FAKE_STATE/db_$name" ]]; then echo 1; else echo 0; fi
    ;;
  "CREATE DATABASE \""*)
    name="${sql#CREATE DATABASE \"}"
    name="${name%\"}"
    touch "$FAKE_STATE/db_$name"
    ;;
  "DROP DATABASE IF EXISTS \""*)
    name="${sql#DROP DATABASE IF EXISTS \"}"
    name="${name%\" WITH (FORCE)}"
    rm -f "$FAKE_STATE/db_$name" "$FAKE_STATE/users_$name"
    ;;
  "SELECT count(*) FROM users")
    [[ -e "$FAKE_STATE/users_$db" ]] || { echo "relation users does not exist" >&2; exit 1; }
    cat "$FAKE_STATE/users_$db"
    ;;
  *)
    echo "the test docker does not know: $sql" >&2
    exit 1
    ;;
esac
SH

# cargo and pnpm: the build succeeds unless FAKE_BUILD_FAIL is set.
cat >"$BIN/cargo" <<'SH'
#!/usr/bin/env bash
echo "cargo $*" >>"$FAKE_STATE/calls.log"
[[ -z "${FAKE_BUILD_FAIL:-}" ]]
SH
cat >"$BIN/pnpm" <<'SH'
#!/usr/bin/env bash
echo "pnpm $*" >>"$FAKE_STATE/calls.log"
SH
chmod +x "$TREE/target/debug/taskel-server" "$BIN/docker" "$BIN/cargo" "$BIN/pnpm"

# check NAME CONDITION...: prints PASS or FAIL for the condition (a shell test).
check() {
  local name="$1"
  shift
  if "$@"; then
    echo "PASS $name"
  else
    echo "FAIL $name"
    failures=$((failures + 1))
  fi
}

# run OUTPUT [NAME=VALUE...] -- [ARGUMENTS...]: runs the copy with a clean environment. Its exit status is in RC.
run() {
  local output="$1"
  shift
  local -a assignments=()
  while [[ $# -gt 0 && "$1" != "--" ]]; do
    assignments+=("$1")
    shift
  done
  [[ $# -gt 0 ]] && shift
  set +e
  env -i PATH="$BIN:/usr/local/bin:/usr/bin:/bin" FAKE_STATE="$STATE" \
    "${assignments[@]}" TASKEL_TRY_PORT="$PORT" "$TREE/scripts/try-local.sh" "$@" >"$output" 2>&1
  RC=$?
  set -e
  # 126 and 127 mean that the copy did not run at all: no check below may pass on that.
  if [[ "$RC" -eq 126 || "$RC" -eq 127 ]]; then
    echo "FAIL the script did not run: $(head -n 1 "$output")"
    failures=$((failures + 1))
  fi
}

# reset_state: an empty state, with no call recorded.
reset_state() {
  rm -rf -- "$STATE"
  mkdir -p "$STATE"
}

# calls: the commands the test saw, one per line.
calls() {
  cat "$STATE/calls.log" 2>/dev/null
}

# No_call PATTERN: true when no call matches the pattern.
no_call() {
  ! calls | grep -q -- "$1"
}

# A call PATTERN: true when a call matches the pattern.
a_call() {
  calls | grep -q -- "$1"
}

trial="$TREE/data/trial"
RC=0

# 1. A failed build creates, drops and deletes nothing, even with --reset (first: a refused --reset of the old script would delete the copy).
reset_state
mkdir -p "$trial"
run "$WORK/build.out" FAKE_BUILD_FAIL=1 TASKEL_TRY_DB=taskel_trial TASKEL_TRY_DATA_DIR="$trial" -- --reset
check "a failed build exits with an error" test "$RC" -ne 0
check "a failed build creates no database" no_call "CREATE DATABASE"
check "a failed build drops no database" no_call "DROP DATABASE"
check "a failed build keeps the folder" test -d "$trial"

# 2. Names and folders that are not the trial's own are refused before anything runs: no docker call, no drop, no delete.
for case in \
  "TASKEL_TRY_DB=taskel" \
  "TASKEL_TRY_DB=postgres" \
  "TASKEL_TRY_DB=taskel_ok TASKEL_TRY_DATA_DIR=$TREE/scripts" \
  "TASKEL_TRY_DB=taskel_ok TASKEL_TRY_DATA_DIR=$TREE/data" \
  "TASKEL_TRY_DB=taskel_ok TASKEL_TRY_DATA_DIR=$TREE/data/../scripts" \
  "TASKEL_TRY_DB=taskel_ok TASKEL_TRY_DATA_DIR=/tmp" \
  "TASKEL_TRY_DB=taskel_ok TASKEL_TRY_DATA_DIR=$TREE/data/x/../.."; do
  reset_state
  # shellcheck disable=SC2086
  run "$WORK/refused.out" $case -- --reset
  check "refused before anything runs: $case" test "$RC" -eq 2 -a -z "$(calls)"
done

# 3. A seed that fails on an empty new database drops it, and says how to start again.
reset_state
run "$WORK/seed-fails.out" FAKE_SEED_FAIL=1 TASKEL_TRY_DB=taskel_trial TASKEL_TRY_DATA_DIR="$trial" -- --demo
check "a failed seed exits with an error" test "$RC" -eq 1
check "a failed seed drops the database it filled" a_call "DROP DATABASE IF EXISTS"
check "a failed seed leaves no database behind" test ! -e "$STATE/db_taskel_trial"
check "a failed seed says to start again with --reset" grep -q -- "--reset" "$WORK/seed-fails.out"

# 4. The next start, with a seed that works, begins from an empty database and fills it.
run "$WORK/second.out" TASKEL_TRY_DB=taskel_trial TASKEL_TRY_DATA_DIR="$trial" --
check "the next start fills the empty database and serves" test "$RC" -eq 0 -a -n "$(grep 'fake server serving' "$WORK/second.out")"
check "the database holds its users after the fill" test "$(cat "$STATE/users_taskel_trial" 2>/dev/null)" = 12

# 5. A database that holds no user (a start that failed before its seed) is filled by the next start.
reset_state
touch "$STATE/db_taskel_empty"
echo 0 >"$STATE/users_taskel_empty"
run "$WORK/empty.out" TASKEL_TRY_DB=taskel_empty TASKEL_TRY_DATA_DIR="$TREE/data/empty" --
check "an empty database is filled by the next start" a_call "server seed"
check "an empty database is served after its fill" test "$RC" -eq 0

# 6. A database that holds users is not seeded again.
reset_state
touch "$STATE/db_taskel_full"
echo 12 >"$STATE/users_taskel_full"
run "$WORK/full.out" TASKEL_TRY_DB=taskel_full TASKEL_TRY_DATA_DIR="$TREE/data/full" --
check "a filled database is not seeded again" no_call "server seed"
check "a filled database is served" test "$RC" -eq 0

# 7. The demo trial generates its password once, fills its database, and refuses a filled database whose password it does not know.
reset_state
demo_folder="$TREE/data/demo-trial"
run "$WORK/demo.out" TASKEL_TRY_DB=taskel_demo_trial TASKEL_TRY_DATA_DIR="$demo_folder" -- --demo
check "the demo trial fills an empty database" a_call "server seed --demo"
check "the demo trial keeps a generated password in its folder" test -s "$demo_folder/demo-password"
check "the demo trial prints its password" grep -q "$(cat "$demo_folder/demo-password" 2>/dev/null || echo none)" "$WORK/demo.out"
rm -f -- "$demo_folder/demo-password"
run "$WORK/demo-refused.out" TASKEL_TRY_DB=taskel_demo_trial TASKEL_TRY_DATA_DIR="$demo_folder" -- --demo
check "a filled demo database with an unknown password is refused" test "$RC" -eq 1
check "the refusal says how to start over" grep -q -- "--reset" "$WORK/demo-refused.out"

echo "try-local-test: $failures failed"
exit "$failures"
