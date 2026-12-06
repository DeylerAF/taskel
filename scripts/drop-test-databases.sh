#!/usr/bin/env bash
# scripts/drop-test-databases.sh: drops the `_sqlx_test_*` databases that a failed `cargo test` leaves in the development
# container. The gate's `server-test` step runs it after a failing run (milestone M3-0, carried over from M2). A database that a
# connection still uses is kept: `DROP DATABASE` without FORCE refuses it, so a run that is still going is never broken.
#
#   scripts/drop-test-databases.sh   prints one line per database: dropped, or kept with the reason. Exit 0 when the list
#                                    could be read, 1 when it could not.
set -u

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

# Runs one statement on the development server, in the development database. The statements are ours, never user input.
db_sql() {
  docker compose -f "$ROOT/compose.yaml" exec -T db psql -U qdesk -d taskel -At -v ON_ERROR_STOP=1 -c "$1"
}

names="$(db_sql "SELECT datname FROM pg_database WHERE starts_with(datname, '_sqlx_test_') ORDER BY datname")" || {
  echo "the test databases could not be listed"
  exit 1
}

while IFS= read -r name; do
  [ -n "$name" ] || continue
  # The name is checked here as well as in the query: this script drops nothing but the databases of the test runs.
  case "$name" in
    _sqlx_test_*) ;;
    *) continue ;;
  esac
  if reason="$(db_sql "DROP DATABASE \"$name\"" 2>&1 >/dev/null)"; then
    echo "dropped $name"
  else
    echo "kept $name: $(printf '%s' "$reason" | head -n 1)"
  fi
done <<<"$names"
exit 0
