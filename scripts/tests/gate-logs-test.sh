#!/usr/bin/env bash
# scripts/tests/gate-logs-test.sh: every step of the gate writes a log of its own (milestone M6-0S, item 8). The server test
# step and the app test step once shared target/gate-logs/test.log, so the second replaced the first. The test copies the gate
# into target/gate-logs-test, puts stub commands in front of cargo, docker and pnpm, and runs the copy with every part. Nothing
# real is built or tested, and nothing on the system changes.
set -u

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
WORK="$ROOT/target/gate-logs-test"
LOGS="$WORK/target/gate-logs"
failures=0

rm -rf "$WORK"
mkdir -p "$WORK/scripts/tests" "$WORK/bin"
cp "$ROOT/scripts/gate.sh" "$WORK/scripts/gate.sh"
chmod +x "$WORK/scripts/gate.sh"

# The copy's own self-test is a stub, so the copy never runs this script again.
printf '#!/usr/bin/env bash\nexit 0\n' >"$WORK/scripts/tests/gate-logs-test.sh"
printf '#!/usr/bin/env bash\nexit 0\n' >"$WORK/scripts/tests/drop-test-databases-test.sh"
printf '#!/usr/bin/env bash\necho "stub gen-types $*"\nexit 0\n' >"$WORK/scripts/gen-types.sh"
printf '#!/usr/bin/env bash\nexit 0\n' >"$WORK/scripts/drop-test-databases.sh"
chmod +x "$WORK/scripts/tests/gate-logs-test.sh" "$WORK/scripts/tests/drop-test-databases-test.sh" \
  "$WORK/scripts/gen-types.sh" "$WORK/scripts/drop-test-databases.sh"

# The stubs print their name and arguments, so each log says which command wrote it. The pnpm stub also makes the export
# that the build step checks.
for tool in cargo docker pnpm; do
  cat >"$WORK/bin/$tool" <<'STUB'
#!/usr/bin/env bash
echo "stub $(basename "$0") $*"
if [ "$*" = "-C app build" ]; then
  mkdir -p app/out && echo ok >app/out/index.html
fi
exit 0
STUB
  chmod +x "$WORK/bin/$tool"
done

PATH="$WORK/bin:$PATH" "$WORK/scripts/gate.sh" all >"$WORK/gate-output.txt" 2>&1

expect() {
  local description="$1" file="$2" text="$3"
  if [ -f "$file" ] && grep -qF -- "$text" "$file"; then
    echo "PASS $description"
  else
    echo "FAIL $description: $file does not hold '$text'"
    failures=$((failures + 1))
  fi
}

expect "the server test step writes its own log" "$LOGS/server-test.log" "stub cargo test -p taskel-server"
expect "the app test step writes its own log" "$LOGS/app-test.log" "stub pnpm -C app test"
expect "the stand-in's tests have a step of their own" "$LOGS/standin-test.log" "stub cargo test -p taskel-standin"
expect "the server tests run four at a time" "$LOGS/server-test.log" "stub cargo test -p taskel-server -- --test-threads=4"
expect "the gate reports the server test step" "$WORK/gate-output.txt" "PASS server-test"
expect "the gate reports the stand-in's test step" "$WORK/gate-output.txt" "PASS standin-test"
expect "the gate reports the app test step" "$WORK/gate-output.txt" "PASS app-test"
if [ -e "$LOGS/test.log" ]; then
  echo "FAIL no step writes the shared log test.log"
  failures=$((failures + 1))
else
  echo "PASS no step writes the shared log test.log"
fi

rm -rf "$WORK"
exit "$failures"
