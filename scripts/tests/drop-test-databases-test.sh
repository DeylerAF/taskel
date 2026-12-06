#!/usr/bin/env bash
# scripts/tests/drop-test-databases-test.sh: checks scripts/drop-test-databases.sh (the gate's `server-test` step) against a fake
# `docker` that answers the two kinds of statement the script sends. The fake lists three `_sqlx_test_` databases, one of them
# busy, and one database of the project that must never be touched. The fakes live under target/drop-test-databases-test; only
# the PATH of the checked script points at them, so nothing on the system changes.
set -u

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
WORK="$ROOT/target/drop-test-databases-test"
BIN="$WORK/bin"
LOG="$WORK/statements.log"
failures=0

rm -rf "$WORK"
mkdir -p "$BIN"

# A fake docker: the statement is the last argument. A listing prints the databases of FAKE_DATABASES. A DROP of the busy
# database fails the way PostgreSQL does, and any other DROP succeeds. Every statement is logged.
cat >"$BIN/docker" <<'SH'
#!/usr/bin/env bash
for last; do :; done
printf '%s\n' "$last" >>"$FAKE_STATEMENT_LOG"
case "$last" in
  "SELECT datname"*)
    if [ "${FAKE_LIST_STATUS:-0}" != 0 ]; then
      echo "psql: could not connect" >&2
      exit "$FAKE_LIST_STATUS"
    fi
    printf '%s\n' $FAKE_DATABASES
    ;;
  "DROP DATABASE"*)
    case "$last" in
      *"$FAKE_BUSY"*)
        echo "ERROR:  database \"$FAKE_BUSY\" is being accessed by other users" >&2
        exit 1
        ;;
    esac
    ;;
  *)
    echo "unexpected statement: $last" >&2
    exit 9
    ;;
esac
SH
chmod +x "$BIN/docker"

export FAKE_STATEMENT_LOG="$LOG"
export FAKE_DATABASES="taskel _sqlx_test_aaa_1 _sqlx_test_bbb_2 _sqlx_test_ccc_3 qd_mcp_1_2"
export FAKE_BUSY="_sqlx_test_bbb_2"

check() {
  local what="$1"
  shift
  if "$@"; then
    echo "PASS $what"
  else
    echo "FAIL $what"
    failures=$((failures + 1))
  fi
}

output="$WORK/output.txt"
PATH="$BIN:$PATH" "$ROOT/scripts/drop-test-databases.sh" >"$output" 2>&1
status=$?

check "the script exits 0 when the list could be read" [ "$status" -eq 0 ]
check "each leftover test database is dropped" \
  grep -qx 'DROP DATABASE "_sqlx_test_aaa_1"' "$LOG"
check "a database that is still in use is attempted and kept" \
  grep -qx 'DROP DATABASE "_sqlx_test_bbb_2"' "$LOG"
check "the busy database is reported as kept" grep -q '^kept _sqlx_test_bbb_2' "$output"
check "a dropped database is reported as dropped" grep -qx 'dropped _sqlx_test_ccc_3' "$output"
check "the project database is never dropped" \
  bash -c "! grep -q 'DROP DATABASE \"taskel\"' '$LOG'"
check "the mcp throwaway database is never dropped" bash -c "! grep -q 'qd_mcp_1_2' '$LOG'"

# A failed listing is reported and fails the script, so the gate shows that the leftovers were not checked.
: >"$LOG"
PATH="$BIN:$PATH" FAKE_LIST_STATUS=2 "$ROOT/scripts/drop-test-databases.sh" >"$output" 2>&1
list_status=$?
check "a failed listing exits 1" [ "$list_status" -eq 1 ]
check "a failed listing says so" grep -q 'could not be listed' "$output"
check "a failed listing drops nothing" bash -c "! grep -q 'DROP DATABASE' '$LOG'"

if [ "$failures" -ne 0 ]; then
  echo "drop-test-databases-test: $failures check(s) failed"
  exit 1
fi
echo "drop-test-databases-test: all checks passed"
