#!/usr/bin/env bash
# scripts/tests/mcp-claude-env-test.sh: checks scripts/lib/mcp-claude-cli.sh, which the gate's `mcp-claude` part uses to start
# the Claude Code CLI, against a fake `claude` that writes its arguments and its environment to a file. The shell sets an API
# key, an auth token and the session variables on purpose: the CLI must not see them, and it must see everything else. No
# Claude usage is spent and nothing on the system changes; the fake lives under target/mcp-claude-env-test.
set -u

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
WORK="$ROOT/target/mcp-claude-env-test"
BIN="$WORK/bin"
failures=0

rm -rf "$WORK"
mkdir -p "$BIN"

cat >"$BIN/claude" <<'SH'
#!/usr/bin/env bash
{
  printf 'ARGS=%s\n' "$*"
  env
} >"$FAKE_CLAUDE_OUT"
SH
chmod +x "$BIN/claude"

# shellcheck source=../lib/mcp-claude-cli.sh
. "$ROOT/scripts/lib/mcp-claude-cli.sh"

export FAKE_CLAUDE_OUT="$WORK/env.txt"
export ANTHROPIC_API_KEY="fake-api-key-for-this-test"
export ANTHROPIC_AUTH_TOKEN="fake-auth-token-for-this-test"
export CLAUDECODE=1
export CLAUDE_CODE_ENTRYPOINT="test"
export TASKEL_TEST_KEEP_ME="kept"

PATH="$BIN:$PATH" claude_cli -p "hello" --model haiku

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

check "the arguments reach the CLI in order" grep -qx 'ARGS=-p hello --model haiku' "$FAKE_CLAUDE_OUT"
check "the CLI gets no API key" bash -c "! grep -q '^ANTHROPIC_API_KEY=' '$FAKE_CLAUDE_OUT'"
check "the CLI gets no auth token" bash -c "! grep -q '^ANTHROPIC_AUTH_TOKEN=' '$FAKE_CLAUDE_OUT'"
check "the CLI gets no Claude Code session variable" \
  bash -c "! grep -qE '^(CLAUDECODE|CLAUDE_CODE_ENTRYPOINT)=' '$FAKE_CLAUDE_OUT'"
check "the CLI keeps the other variables of the run" grep -qx 'TASKEL_TEST_KEEP_ME=kept' "$FAKE_CLAUDE_OUT"

if [ "$failures" -ne 0 ]; then
  echo "mcp-claude-env-test: $failures check(s) failed"
  exit 1
fi
echo "mcp-claude-env-test: all checks passed"
