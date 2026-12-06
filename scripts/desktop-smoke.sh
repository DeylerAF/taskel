#!/usr/bin/env bash
# scripts/desktop-smoke.sh: the gate's `smoke` step (docs/SPEC.md sections 5 and 6; docs/milestones/M1-identity.md, M1-F).
# The desktop sign-in proof: the desktop window signs in with the seed administrator through the server and says so.
#
#   1. A throwaway database of the development container, seeded with the development accounts under a password made for
#      this run. The server runs on a spare loopback port against it, outside the harness.
#   2. The smoke build of the web app: NEXT_PUBLIC_TASKEL_SMOKE=1 routes the /smoke/ page (app/src/app/smoke/) and writes the
#      export to target/desktop-smoke/out, so app/out keeps the production export.
#   3. The smoke build of the desktop shell (`--features smoke`, with `tauri/custom-protocol` so the window loads the
#      embedded export) in its own cargo target directory, so target/debug keeps the production binary. Its window opens
#      on /smoke/.
#   4. The window runs in the nested compositor harness (~/dotfiles/tests/theme/harness.sh). The page signs in as client
#      `desktop`, calls /api/v1/auth/me and reports SMOKE PASS or SMOKE FAIL <reason>; the shell prints that verdict.
#
#   5. Milestone M7-B (docs/milestones/M7-closing.md, Desktop) adds what the page checks, in the same window: the shell's token
#      commands with the memory fallback, the server address (a bad one refused, a good one kept), the tray commands, a file
#      saved through the shell, a staff ticket page rendered, and a server change that forgets the token.
#
# The script passes only when all of these hold: the page reports SMOKE PASS; the screenshot shows the colour of that
# verdict; the server log has the CORS preflight of the sign-in and answers 200 to the sign-in and to /api/v1/auth/me;
# the database has an auth.login activity row with via = desktop; the two files of the save are in the harness's Downloads
# folder with the bytes the page wrote; the server address is kept in the app's configuration folder; and closing the
# window quits the app. The screenshot is target/desktop-smoke/window.png (it is also saved when the page reports nothing,
# so a failed run shows what the window displayed).
#
# Nothing here touches the live desktop: the window gets its own bus, HOME, runtime directory and compositor.
#
#   scripts/desktop-smoke.sh            the debug smoke build (the gate runs it as `scripts/gate.sh desktop`)
#   scripts/desktop-smoke.sh --release  the same checks against the release build of the shell (`scripts/gate.sh bundle`)
#
# Environment: TASKEL_HARNESS (default ~/dotfiles/tests/theme/harness.sh), TASKEL_SMOKE_TIMEOUT (seconds for the verdict, 90),
# TASKEL_SMOKE_SETTLE (seconds for the page to paint the verdict before the capture, 2).
set -u

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="$ROOT/target/desktop-smoke"
EXPORT_DIR="$OUT/out"
CARGO_DIR="$OUT/cargo"
SMOKE_BIN="$CARGO_DIR/debug/taskel-desktop"
SERVER_BIN="$ROOT/target/debug/taskel-server"
HARNESS="${TASKEL_HARNESS:-$HOME/dotfiles/tests/theme/harness.sh}"
SETTLE="${TASKEL_SMOKE_SETTLE:-2}"
TIMEOUT="${TASKEL_SMOKE_TIMEOUT:-90}"
# debug, or release (--release): which build of the shell the window runs.
PROFILE="debug"

SERVER_PID=""
DB_NAME=""
CREATED_DB=0
CLEANUP_FAILED=0
SERVER_URL=""
SMOKE_DATABASE_URL=""
SMOKE_PASSWORD=""
SERVER_ENV=()

# ---------------------------------------------------------------------------------------------------------------------
# Outside the harness: the database, the server, the two smoke builds and the harness run.
# ---------------------------------------------------------------------------------------------------------------------

# The development settings of .env (git-ignored) and the database of compose.yaml, whose server hosts the throwaway
# database too. Only the outer run loads them: the desktop window gets nothing from them.
load_dev_env() {
  if [ -f "$ROOT/.env" ]; then
    set -a
    . "$ROOT/.env"
    set +a
  fi
  export DATABASE_URL="${DATABASE_URL:-postgres://qdesk:qdesk_dev@127.0.0.1:54329/taskel}"
  # The development API address (app/.env.development) must never reach a production export (M1-C).
  unset NEXT_PUBLIC_API_URL
}

# Runs one statement on the development server through its container, against the maintenance database.
db_sql() {
  docker compose -f "$ROOT/compose.yaml" exec -T db psql -U qdesk -d taskel -q -v ON_ERROR_STOP=1 -c "$1"
}

# Prints the value of one query against the named database (tuples only, unaligned).
db_scalar() {
  docker compose -f "$ROOT/compose.yaml" exec -T db psql -U qdesk -d "$1" -tA -v ON_ERROR_STOP=1 -c "$2"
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

stop_server() {
  if [ -n "$SERVER_PID" ] && kill -0 "$SERVER_PID" 2>/dev/null; then
    kill -TERM "$SERVER_PID" 2>/dev/null
    for _ in $(seq 1 100); do
      kill -0 "$SERVER_PID" 2>/dev/null || break
      sleep 0.1
    done
    kill -KILL "$SERVER_PID" 2>/dev/null
  fi
  if [ -n "$SERVER_PID" ]; then
    wait "$SERVER_PID" 2>/dev/null
    echo "server stopped (pid $SERVER_PID)"
  fi
  SERVER_PID=""
}

# Runs on every exit: the server stops and the throwaway database goes away, whatever the steps did.
on_exit() {
  local code=$?
  stop_server
  if [ "$CREATED_DB" -eq 1 ]; then
    if db_sql "DROP DATABASE IF EXISTS \"$DB_NAME\" WITH (FORCE)" >>"$OUT/db.log" 2>&1; then
      echo "dropped the throwaway database $DB_NAME"
    else
      echo "FAIL the throwaway database $DB_NAME was not dropped (see $OUT/db.log)"
      CLEANUP_FAILED=1
    fi
  fi
  rm -rf "$OUT/data"
  if [ "$CLEANUP_FAILED" -ne 0 ] && [ "$code" -eq 0 ]; then
    code=1
  fi
  exit "$code"
}

start_database() {
  if ! (cd "$ROOT" && docker compose up -d --wait --wait-timeout 120 db) >"$OUT/db.log" 2>&1; then
    echo "FAIL the database container did not start (see $OUT/db.log)"
    return 1
  fi
}

build_server() {
  if ! (cd "$ROOT" && cargo build --quiet -p taskel-server) >"$OUT/server-build.log" 2>&1; then
    echo "FAIL the server does not build (see $OUT/server-build.log)"
    return 1
  fi
  [ -x "$SERVER_BIN" ] || {
    echo "FAIL $SERVER_BIN is missing after the build"
    return 1
  }
}

create_database() {
  DB_NAME="qd_smoke_$(date +%s)_$$"
  if ! db_sql "CREATE DATABASE \"$DB_NAME\"" >"$OUT/db.log" 2>&1; then
    echo "FAIL the throwaway database could not be created (see $OUT/db.log)"
    return 1
  fi
  CREATED_DB=1
  # The same server and user as DATABASE_URL, with the throwaway database as its database.
  SMOKE_DATABASE_URL="${DATABASE_URL%/*}/$DB_NAME"
}

start_server() {
  local port code
  port="$(free_port)" || {
    echo "FAIL no free loopback port"
    return 1
  }
  SERVER_URL="http://127.0.0.1:$port"
  # Everything the server reads for this run. The Tauri origins are the ones the desktop webview sends (SPEC section 2).
  # An empty value counts as unset: no static export, no assistant key, no administrator password.
  SERVER_ENV=(
    "DATABASE_URL=$SMOKE_DATABASE_URL"
    "TASKEL_BIND=127.0.0.1:$port"
    "TASKEL_PUBLIC_URL=$SERVER_URL"
    "TASKEL_WEB_URL=$SERVER_URL"
    "TASKEL_CORS_ORIGINS=tauri://localhost,http://tauri.localhost,https://tauri.localhost"
    "TASKEL_DATA_DIR=$OUT/data"
    "TASKEL_STATIC_DIR="
    "ANTHROPIC_API_KEY="
    "TASKEL_ADMIN_PASSWORD="
  )
  (cd "$ROOT" && exec env "${SERVER_ENV[@]}" "$SERVER_BIN" serve) >"$OUT/server.log" 2>&1 &
  SERVER_PID=$!
  for _ in $(seq 1 300); do
    if ! kill -0 "$SERVER_PID" 2>/dev/null; then
      echo "FAIL the server exited during start (see $OUT/server.log)"
      return 1
    fi
    code="$(curl -s -o /dev/null -w '%{http_code}' --max-time 2 "$SERVER_URL/healthz" 2>/dev/null)"
    if [ "$code" = "200" ]; then
      echo "server started on $SERVER_URL (pid $SERVER_PID)"
      return 0
    fi
    sleep 0.1
  done
  echo "FAIL the server did not answer on $SERVER_URL within 30 s (see $OUT/server.log)"
  return 1
}

# The seed refuses to run without TASKEL_SEED_PASSWORD and creates the accounts of SPEC section 2 with that password. The
# password exists only for this run; the log names no password.
seed_database() {
  if ! env "${SERVER_ENV[@]}" TASKEL_SEED_PASSWORD="$SMOKE_PASSWORD" "$SERVER_BIN" seed >"$OUT/seed.log" 2>&1; then
    echo "FAIL the seed did not run (see $OUT/seed.log)"
    return 1
  fi
}

# The smoke export: the /smoke/ page, the server address and the password of this run. It goes to EXPORT_DIR, never to
# app/out (next.config.ts refuses the smoke build without TASKEL_SMOKE_EXPORT_DIR).
build_export() {
  rm -rf "$EXPORT_DIR"
  if ! (cd "$ROOT" && NEXT_PUBLIC_TASKEL_SMOKE=1 NEXT_PUBLIC_API_URL="$SERVER_URL" \
    NEXT_PUBLIC_TASKEL_SMOKE_PASSWORD="$SMOKE_PASSWORD" TASKEL_SMOKE_EXPORT_DIR=../target/desktop-smoke/out \
    pnpm -C app build) >"$OUT/export-build.log" 2>&1; then
    echo "FAIL the smoke build of the web app does not build (see $OUT/export-build.log)"
    return 1
  fi
  if [ ! -f "$EXPORT_DIR/smoke/index.html" ] || ! grep -rqF -- "$SERVER_URL" "$EXPORT_DIR"; then
    echo "FAIL the smoke export lacks the /smoke/ page or the server address (see $OUT/export-build.log)"
    return 1
  fi
  if grep -rqF -- 'localhost:8787' "$EXPORT_DIR"; then
    echo "FAIL the smoke export contains localhost:8787, the development API address"
    return 1
  fi
}

# The desktop shell of the smoke build: the production configuration with the smoke export as its frontend and the
# window on /smoke/. Built by cargo alone, so no beforeBuildCommand writes the production export. The
# `tauri/custom-protocol` feature makes the window load the embedded export, as `tauri build` does; without it the shell
# loads the development server (devUrl). Its own cargo target directory keeps target/debug/taskel-desktop, the
# production binary, untouched.
build_desktop() {
  local config
  config="$(python3 -I -c '
import json
import sys

with open(sys.argv[1], encoding="utf-8") as handle:
    window = json.load(handle)["app"]["windows"][0]
window["url"] = "smoke/"
patch = {"build": {"frontendDist": sys.argv[2]}, "app": {"windows": [window]}}
print(json.dumps(patch))
' "$ROOT/app/src-tauri/tauri.conf.json" "$EXPORT_DIR")" || {
    echo "FAIL the smoke configuration of the desktop shell could not be written"
    return 1
  }
  local target_dir="$CARGO_DIR" profile_flag=""
  if [ "$PROFILE" = "release" ]; then
    # The release smoke build shares the workspace target directory, so its dependencies are compiled once for both builds.
    # Its binary is copied away before the bundle part builds the production release, which then takes its place.
    target_dir="$ROOT/target"
    profile_flag="--release"
  fi
  if ! (cd "$ROOT" && CARGO_TARGET_DIR="$target_dir" TAURI_CONFIG="$config" \
    cargo build --quiet $profile_flag -p taskel-desktop --features smoke,tauri/custom-protocol) >"$OUT/desktop-build.log" 2>&1; then
    echo "FAIL the smoke build of the desktop shell does not build (see $OUT/desktop-build.log)"
    return 1
  fi
  if [ "$PROFILE" = "release" ]; then
    mkdir -p "$OUT/release"
    cp "$ROOT/target/release/taskel-desktop" "$OUT/release/taskel-smoke" || {
      echo "FAIL the release smoke binary could not be copied aside"
      return 1
    }
    SMOKE_BIN="$OUT/release/taskel-smoke"
  fi
  [ -x "$SMOKE_BIN" ] || {
    echo "FAIL $SMOKE_BIN is missing after the build"
    return 1
  }
}

# The harness: the caller environment sits inside ~/.tarun-nh, or the harness refuses to start (its guard, nothing is
# started). The window reads only what the harness gives it.
run_harness() {
  local caller="$HOME/.tarun-nh/taskel-smoke-caller-$$" rc
  mkdir -p "$caller/home/.config" "$caller/home/.local/state" "$caller/home/.local/share" "$caller/home/.cache" \
    "$caller/runtime" "$caller/hooks" || return 1
  chmod 0700 "$caller" "$caller/runtime"
  env -i PATH=/usr/bin:/bin LANG=C.UTF-8 HOME="$caller/home" XDG_RUNTIME_DIR="$caller/runtime" \
    XDG_CONFIG_HOME="$caller/home/.config" XDG_STATE_HOME="$caller/home/.local/state" \
    XDG_DATA_HOME="$caller/home/.local/share" XDG_CACHE_HOME="$caller/home/.cache" \
    ATRIO_HOOKS_DIR="$caller/hooks" \
    /usr/bin/bash "$HARNESS" run taskel-smoke -- /usr/bin/bash "$ROOT/scripts/desktop-smoke.sh" \
    --in-harness "$OUT" "$SMOKE_BIN" "$SETTLE" "$TIMEOUT" "$SERVER_URL" >"$OUT/harness.log" 2>&1
  rc=$?
  case "$caller" in
    "$HOME"/.tarun-nh/taskel-smoke-caller-*) rm -rf -- "$caller" ;;
  esac
  return "$rc"
}

# The server log: the CORS preflight of the sign-in, the sign-in and /api/v1/auth/me, each answered 200. The request
# spans carry the method and the path (never the query string).
check_server_log() {
  python3 -I - "$OUT/server.log" <<'PY'
import re
import sys

ansi = re.compile(r"\x1b\[[0-9;]*m")
span = re.compile(r"request\{method=(\S+) path=([^}\s]+)\}.*?status=(\d+)")
seen = set()
with open(sys.argv[1], encoding="utf-8", errors="replace") as handle:
    for line in handle:
        match = span.search(ansi.sub("", line))
        if match:
            seen.add(match.groups())
required = [
    ("OPTIONS", "/api/v1/auth/login", "200"),
    ("POST", "/api/v1/auth/login", "200"),
    ("GET", "/api/v1/auth/me", "200"),
]
missing = [f"{method} {path} {status}" for method, path, status in required if (method, path, status) not in seen]
if missing:
    print("FAIL the server log lacks: " + ", ".join(missing))
    sys.exit(1)
print("PASS the server log has the preflight, the sign-in and /api/v1/auth/me, each answered 200")
PY
}

check_database() {
  local count
  count="$(db_scalar "$DB_NAME" "select count(*) from activity where action = 'auth.login' and via = 'desktop'" 2>>"$OUT/db.log")"
  if [ "${count:-0}" -ge 1 ] 2>/dev/null; then
    echo "PASS the database has $count auth.login activity row(s) with via = desktop"
    return 0
  fi
  echo "FAIL the database has no auth.login activity row with via = desktop (count: ${count:-none})"
  return 1
}

check_verdict() {
  local verdict
  verdict="$(grep -E '^SMOKE (PASS|FAIL)' "$OUT/app.log" 2>/dev/null | tail -n 1)"
  if [ "$verdict" = "SMOKE PASS" ]; then
    echo "PASS the page reports SMOKE PASS"
    return 0
  fi
  echo "FAIL the page did not report SMOKE PASS: ${verdict:-no verdict line} (see $OUT/app.log)"
  return 1
}

# ---------------------------------------------------------------------------------------------------------------------
# Inside the harness: the nested compositor is up, the environment has WAYLAND_DISPLAY, HYPRLAND_INSTANCE_SIGNATURE and
# a private bus. Everything below runs only there.
# ---------------------------------------------------------------------------------------------------------------------

# Prints "x,y WxH" for the mapped Taskel window of the nested Hyprland, or nothing.
window_geometry() {
  /usr/bin/hyprctl -j clients 2>/dev/null | python3 -I -c '
import json
import sys

try:
    clients = json.load(sys.stdin)
except ValueError:
    sys.exit(0)
for client in clients:
    if client.get("mapped") and "Taskel" in (client.get("title") or ""):
        x, y = client["at"]
        width, height = client["size"]
        if width > 0 and height > 0:
            print(f"{x},{y} {width}x{height}")
            break
'
}

# Prints the last verdict line of the window's output: `SMOKE PASS` or `SMOKE FAIL <reason>`, or nothing.
verdict_of() {
  grep -E '^SMOKE (PASS|FAIL)' "$1" 2>/dev/null | tail -n 1
}

# Saves the window as $1/window.png. $2 is the colour the screenshot must show (the verdict colour), or `-` for none.
# The PNG is written before the colour is judged, so a failed run keeps its screenshot.
capture_window() {
  local out="$1" colour="$2" geom
  # Hyprland draws its own notifications (its start-up warning, for one) over the window of the nested compositor. They
  # are not part of the page, so they are dismissed first. The command reaches only the nested compositor (the harness
  # sets its signature).
  /usr/bin/hyprctl dismissnotify >/dev/null 2>&1 || true
  sleep 1
  geom="$(window_geometry)"
  if [ -z "$geom" ]; then
    echo "FAIL the window is gone before the screenshot"
    return 1
  fi
  if ! /usr/bin/grim -t ppm -g "$geom" "$out/window.ppm" 2>"$out/grim.log"; then
    echo "FAIL grim could not capture the window (see $out/grim.log)"
    return 1
  fi
  # The colours of the verdict on the page (app/src/app/smoke/page.smoke.tsx): #107a4a for SMOKE PASS, #b42318 otherwise.
  if ! python3 -I - "$out/window.ppm" "$out/window.png" "$colour" <<'PY'
import struct
import sys
import zlib

source, target, verdict_hex = sys.argv[1], sys.argv[2], sys.argv[3]
with open(source, "rb") as handle:
    data = handle.read()
if not data.startswith(b"P6"):
    sys.exit("FAIL the capture is not a P6 image")
fields, pos = [], 2
while len(fields) < 3:
    while pos < len(data) and data[pos:pos + 1].isspace():
        pos += 1
    if data[pos:pos + 1] == b"#":
        while pos < len(data) and data[pos:pos + 1] not in (b"\n", b""):
            pos += 1
        continue
    end = pos
    while end < len(data) and not data[end:end + 1].isspace():
        end += 1
    fields.append(int(data[pos:end]))
    pos = end
width, height, _maxval = fields
pixels = data[pos + 1:]
if len(pixels) != width * height * 3:
    sys.exit(f"FAIL the capture holds {len(pixels)} bytes, expected {width * height * 3}")
verdict_rgb = None if verdict_hex == "-" else bytes.fromhex(verdict_hex)
colours = set()
samples = matches = 0
for offset in range(0, len(pixels), 21):
    pixel = pixels[offset:offset + 3]
    colours.add(pixel)
    samples += 1
    if verdict_rgb is not None and all(abs(a - b) <= 6 for a, b in zip(pixel, verdict_rgb)):
        matches += 1
if len(colours) < 16:
    sys.exit(f"FAIL the screenshot is blank: {len(colours)} colours in the sample")

rows = b"".join(b"\x00" + pixels[y * width * 3:(y + 1) * width * 3] for y in range(height))


def chunk(kind, body):
    return (
        struct.pack(">I", len(body))
        + kind
        + body
        + struct.pack(">I", zlib.crc32(kind + body) & 0xFFFFFFFF)
    )


png = (
    b"\x89PNG\r\n\x1a\n"
    + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
    + chunk(b"IDAT", zlib.compress(rows, 9))
    + chunk(b"IEND", b"")
)
with open(target, "wb") as handle:
    handle.write(png)
print(f"screenshot {width}x{height}, {len(colours)} colours in the sample", end="")
if verdict_rgb is not None:
    share = matches / samples
    print(f", {share:.0%} in the verdict colour #{verdict_hex}")
    if share < 0.4:
        sys.exit(f"FAIL the screenshot does not show the verdict colour #{verdict_hex} ({share:.0%} of the sample)")
else:
    print()
PY
  then
    return 1
  fi
  rm -f "$out/window.ppm"
  echo "screenshot saved to $out/window.png"
}

# Prints the address of the mapped Taskel window of the nested compositor, or nothing.
window_address() {
  /usr/bin/hyprctl -j clients 2>/dev/null | python3 -I -c '
import json
import sys

try:
    clients = json.load(sys.stdin)
except ValueError:
    sys.exit(0)
for client in clients:
    if client.get("mapped") and "Taskel" in (client.get("title") or ""):
        print(client["address"])
        break
'
}

# True when the process has gone, or is a zombie that nothing has reaped yet.
process_gone() {
  local state
  state="$(awk '{print $3}' "/proc/$1/stat" 2>/dev/null)"
  [ -z "$state" ] || [ "$state" = "Z" ]
}

# Closes the window the way a person does (a close request on its address), and expects the app to quit with it: the shell has no
# other window to keep it running (app/src-tauri/src/main.rs). The nested compositor runs the Lua configuration, so the close is an
# `hl.dsp.window.close` evaluated by `hyprctl eval`; the classic `dispatch closewindow` is refused there (docs/KNOWN-BUGS.md).
close_window() {
  local address
  address="$(window_address)"
  if [ -z "$address" ]; then
    echo "FAIL the window is gone before it is closed"
    return 1
  fi
  /usr/bin/hyprctl eval "hl.dispatch(hl.dsp.window.close({ window = \"address:$address\" }))" >/dev/null 2>&1
  for _ in $(seq 1 100); do
    if process_gone "$APP_PID"; then
      echo "PASS closing the window quit the app"
      return 0
    fi
    sleep 0.1
  done
  echo "FAIL closing the window did not quit the app within 10 s"
  kill -KILL "$APP_PID" 2>/dev/null
  return 1
}

# The two files of the page's save: the first under its name and the second under " (1)" in the same folder, each with the bytes
# the page wrote (app/src/app/smoke/page.smoke.tsx). It runs inside the harness, where HOME is the window's own home folder.
check_saved_files() {
  python3 -I - "$HOME/Downloads" <<'PY'
import os
import sys

folder = sys.argv[1]
expected = "Taskel smoke: ñ ✓\n".encode("utf-8")
names = ["taskel-smoke.txt", "taskel-smoke (1).txt"]
problems = []
for name in names:
    path = os.path.join(folder, name)
    try:
        with open(path, "rb") as handle:
            data = handle.read()
    except OSError as error:
        problems.append(f"{name} is missing ({error.strerror})")
        continue
    if data != expected:
        problems.append(f"{name} holds {len(data)} bytes that are not the page's text")
try:
    present = sorted(n for n in os.listdir(folder) if n.startswith("taskel-smoke"))
except OSError as error:
    present = []
    problems.append(f"the Downloads folder cannot be read ({error.strerror})")
if present and sorted(present) != sorted(names):
    problems.append(f"the Downloads folder holds {present}")
if problems:
    print("FAIL the saved files are wrong: " + "; ".join(problems))
    sys.exit(1)
print("PASS the page's two saves are in Downloads, with its bytes, and the second never replaced the first")
PY
}

# The server address the shell keeps: `server.json` in the app's configuration folder, with the origin of this run.
check_server_file() {
  python3 -I - "$HOME/.config/com.taskel/server.json" "$1" <<'PY'
import json
import sys

path, expected = sys.argv[1], sys.argv[2]
try:
    with open(path, encoding="utf-8") as handle:
        kept = json.load(handle).get("serverUrl")
except (OSError, ValueError, AttributeError) as error:
    print(f"FAIL the server address file cannot be read ({error})")
    sys.exit(1)
if kept != expected:
    print(f"FAIL the server address file holds {kept!r}, not {expected!r}")
    sys.exit(1)
print("PASS the server address is kept in the app's configuration folder")
PY
}

in_harness() {
  local out="$1" bin="$2" settle="$3" timeout="$4" server="$5" geom verdict="" colour
  mkdir -p "$out"
  export GDK_BACKEND=wayland XDG_DATA_DIRS=/usr/local/share:/usr/share GTK_A11Y=none
  "$bin" >"$out/app.log" 2>&1 &
  APP_PID=$!
  # The EXIT trap reads a global: a local would be out of scope when the trap runs (and fails under set -u).
  trap 'kill -KILL "${APP_PID:-}" 2>/dev/null' EXIT

  geom=""
  for _ in $(seq 1 600); do
    if ! kill -0 "$APP_PID" 2>/dev/null; then
      echo "FAIL the desktop process exited before its window appeared (see $out/app.log)"
      return 1
    fi
    geom="$(window_geometry)"
    [ -n "$geom" ] && break
    sleep 0.1
  done
  if [ -z "$geom" ]; then
    echo "FAIL no window appeared within 60 s (see $out/app.log)"
    return 1
  fi
  echo "window appeared at $geom; waiting up to ${timeout}s for the page verdict"

  for _ in $(seq 1 $((timeout * 10))); do
    if ! kill -0 "$APP_PID" 2>/dev/null; then
      echo "FAIL the desktop process exited before the page reported a verdict (see $out/app.log)"
      return 1
    fi
    verdict="$(verdict_of "$out/app.log")"
    [ -n "$verdict" ] && break
    sleep 0.1
  done
  if [ -z "$verdict" ]; then
    echo "FAIL the page reported no verdict within ${timeout}s (see $out/app.log)"
    capture_window "$out" - >/dev/null 2>&1 && echo "the window as it was at the timeout is in $out/window.png"
    return 1
  fi
  echo "page verdict: $verdict; waiting ${settle}s for the page to paint it"
  sleep "$settle"

  if ! kill -0 "$APP_PID" 2>/dev/null; then
    echo "FAIL the desktop process died while the verdict was painted (see $out/app.log)"
    return 1
  fi
  case "$verdict" in
    "SMOKE PASS") colour="107a4a" ;;
    *) colour="b42318" ;;
  esac
  capture_window "$out" "$colour" || return 1
  if [ "$verdict" != "SMOKE PASS" ]; then
    kill -TERM "$APP_PID" 2>/dev/null
    echo "FAIL the page reports: $verdict"
    return 1
  fi
  # The page passed. The files it saved, the server address it kept and the close of its window are checked here, while the
  # harness still holds the window's home folder (the harness removes it when it is done).
  local status=0
  check_saved_files || status=1
  check_server_file "$server" || status=1
  close_window || status=1
  return "$status"
}

main() {
  if [ "${1:-}" = "--in-harness" ]; then
    shift
    in_harness "$@"
    return $?
  fi
  if [ "${1:-}" = "--release" ]; then
    PROFILE="release"
    shift
  fi
  [ "$#" -eq 0 ] || {
    echo "usage: scripts/desktop-smoke.sh [--release]" >&2
    return 2
  }

  local ok=0
  mkdir -p "$OUT"
  rm -f "$OUT/window.png" "$OUT/window.ppm" "$OUT/app.log" "$OUT/harness.log" "$OUT/server.log" "$OUT/seed.log"
  trap on_exit EXIT
  trap 'exit 130' INT TERM HUP

  [ -f "$HARNESS" ] || {
    echo "FAIL the nested harness is missing: $HARNESS"
    return 1
  }
  load_dev_env
  SMOKE_PASSWORD="$(python3 -I -c 'import secrets; print(secrets.token_urlsafe(24))')" || return 1
  start_database || return 1
  build_server || return 1
  create_database || return 1
  start_server || return 1
  seed_database || return 1
  build_export || return 1
  build_desktop || return 1

  # The harness run, then the checks. They all run, so a failure shows every part that failed.
  run_harness || ok=1
  grep -E '^(PASS|FAIL|page verdict|window appeared|screenshot|the window)' "$OUT/harness.log" 2>/dev/null || true
  check_verdict || ok=1
  check_server_log || ok=1
  check_database || ok=1
  stop_server

  if [ "$ok" -eq 0 ] && [ ! -s "$OUT/window.png" ]; then
    echo "FAIL no screenshot was saved"
    ok=1
  fi
  if [ "$ok" -eq 0 ]; then
    echo "PASS desktop smoke: $OUT/window.png"
  fi
  return "$ok"
}

main "$@"
