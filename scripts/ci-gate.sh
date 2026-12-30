#!/usr/bin/env bash
# Runs a part of the gate on GitHub (.github/workflows/ci.yml): scripts/ci-gate.sh all|e2e
#
# scripts/gate.sh keeps each step's output in a file. Here the reason of a failure is printed by the step that failed, after
# everything else, because that is what `gh run view --log-failed` shows to whoever repairs it, a person or an agent.
set -u
cd "$(dirname "${BASH_SOURCE[0]}")/.."

lines=$(mktemp)
scripts/gate.sh "$1" | tee "$lines"
status=${PIPESTATUS[0]}
if [ "$status" -ne 0 ]; then
  grep '^FAIL ' "$lines" | while read -r _ step _; do
    echo "----- why $step failed (the end of target/gate-logs/$step.log)"
    tail -n 100 "target/gate-logs/$step.log"
  done
  echo '-----'
  grep '^FAIL ' "$lines"
fi
rm -f "$lines"
exit "$status"
