#!/usr/bin/env bash
# scripts/tests/audit-test.sh: checks scripts/audit.sh (the gate's `audit` part) against fake cargo and pnpm commands, so
# that each failure it must report is really reported. The fakes live under target/audit-test and only the PATH of the
# checked script points at them; nothing on the system changes.
set -u

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
WORK="$ROOT/target/audit-test"
BIN="$WORK/bin"
failures=0

rm -rf "$WORK"
mkdir -p "$BIN"

# A fake cargo. `audit --version` fails when FAKE_CARGO_AUDIT_MISSING=1 (the binary is not installed), `audit` exits with
# FAKE_CARGO_AUDIT_STATUS, and `tree` prints FAKE_TREE_OUTPUT (empty: nothing to print, as cargo does).
cat >"$BIN/cargo" <<'SH'
#!/usr/bin/env bash
case "$1" in
  audit)
    if [ "${2:-}" = "--version" ]; then
      if [ "${FAKE_CARGO_AUDIT_MISSING:-0}" = 1 ]; then
        echo "error: no such subcommand: \`audit\`" >&2
        exit 101
      fi
      echo "cargo-audit 0.0.0"
      exit 0
    fi
    exit "${FAKE_CARGO_AUDIT_STATUS:-0}"
    ;;
  tree)
    if [ -z "${FAKE_TREE_OUTPUT:-}" ]; then
      echo "warning: nothing to print." >&2
    fi
    printf '%s' "${FAKE_TREE_OUTPUT:-}"
    exit 0
    ;;
  *)
    echo "fake cargo: unexpected arguments: $*" >&2
    exit 99
    ;;
esac
SH

# A fake pnpm: `audit --prod` exits with FAKE_PNPM_STATUS.
cat >"$BIN/pnpm" <<'SH'
#!/usr/bin/env bash
exit "${FAKE_PNPM_STATUS:-0}"
SH
chmod +x "$BIN/cargo" "$BIN/pnpm"

# expect NAME WANTED_EXIT WANTED_TEXT [VAR=value...]: runs the checked script with the variables and checks its exit
# status and that its output names what the check must say.
expect() {
  local name="$1" wanted_exit="$2" wanted_text="$3"
  shift 3
  local output status
  output="$(env -i HOME="$HOME" PATH="$BIN:/usr/bin:/bin" "$@" "$ROOT/scripts/audit.sh" 2>&1)"
  status=$?
  if [ "$status" -ne "$wanted_exit" ] || ! grep -qF -- "$wanted_text" <<<"$output"; then
    echo "FAIL $name: exit $status (wanted $wanted_exit), output must contain '$wanted_text':"
    echo "$output"
    failures=$((failures + 1))
  else
    echo "PASS $name"
  fi
}

expect "everything passes" 0 "PASS sqlite-absent" FAKE_CARGO_AUDIT_STATUS=0
expect "a clean run names every check as passed" 0 "PASS pnpm-audit"
expect "a missing cargo-audit is named, not hidden" 1 "cargo-audit is not installed" FAKE_CARGO_AUDIT_MISSING=1
expect "a missing cargo-audit fails its check" 1 "FAIL cargo-audit" FAKE_CARGO_AUDIT_MISSING=1
expect "a vulnerability fails the cargo audit" 1 "FAIL cargo-audit" FAKE_CARGO_AUDIT_STATUS=1
expect "a failing pnpm audit fails its check" 1 "FAIL pnpm-audit" FAKE_PNPM_STATUS=1
expect "a compiled libsqlite3-sys fails the check" 1 "FAIL sqlite-absent" \
  "FAKE_TREE_OUTPUT=libsqlite3-sys v0.37.0"
expect "a compiled libsqlite3-sys is shown" 1 "libsqlite3-sys v0.37.0" \
  "FAKE_TREE_OUTPUT=libsqlite3-sys v0.37.0"

if [ "$failures" -ne 0 ]; then
  echo "audit-test: $failures check(s) failed"
  exit 1
fi
echo "audit-test: all checks pass"
