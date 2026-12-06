#!/usr/bin/env bash
# scripts/audit.sh: the gate's `audit` part (docs/SPEC.md section 6; docs/milestones/M1-followups.md, item 3).
#
# Three checks, each printed as PASS or FAIL:
#   cargo-audit    `cargo audit` over Cargo.lock. The binary must be installed (`cargo install cargo-audit`). Accepted
#                  advisories are listed with their reason in .cargo/audit.toml.
#   pnpm-audit     `pnpm audit --prod`: the production dependencies of the workspace.
#   sqlite-absent  libsqlite3-sys is not compiled. sqlx runs without its SQLite driver, so `cargo tree -i libsqlite3-sys
#                  --workspace` prints nothing; a dependency path means somebody enabled the driver.
#
# Exits with the number of failed checks. The gate runs it as `scripts/gate.sh audit`.
set -u

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT" || exit 2
failed=0

# check NAME COMMAND...: runs the command, whose output goes to the terminal, and reports PASS or FAIL.
check() {
  local name="$1"
  shift
  if "$@"; then
    echo "PASS $name"
  else
    echo "FAIL $name"
    failed=$((failed + 1))
  fi
}

# cargo_audit: a missing binary is reported by name, not as a failure of cargo itself.
cargo_audit() {
  if ! cargo audit --version >/dev/null 2>&1; then
    echo "cargo-audit is not installed. Install it with: cargo install cargo-audit" >&2
    return 1
  fi
  cargo audit
}

pnpm_audit() {
  pnpm audit --prod
}

# sqlite_absent: `cargo tree` prints a dependency path only when libsqlite3-sys is part of the build graph.
sqlite_absent() {
  local path
  if ! path="$(cargo tree -i libsqlite3-sys --workspace 2>/dev/null)"; then
    echo "cargo tree could not check libsqlite3-sys" >&2
    return 1
  fi
  if [ -n "$path" ]; then
    echo "libsqlite3-sys is compiled into the workspace. sqlx must not enable its SQLite driver:" >&2
    echo "$path" >&2
    return 1
  fi
}

check cargo-audit cargo_audit
check pnpm-audit pnpm_audit
check sqlite-absent sqlite_absent

exit "$failed"
