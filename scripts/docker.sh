#!/usr/bin/env bash
# scripts/docker.sh: the gate's `docker` part (docs/SPEC.md section 6; docs/milestones/M7-closing.md, M7-A).
#
# 1. Checks that the production compose example is valid (`docker compose config`: nothing is started).
# 2. Builds the image of the Dockerfile. The first build takes a long time. The image is then started once without TASKEL_TLS_PROXY,
#    which must refuse a listen address beyond loopback (milestone M7 review, second read).
# 3. Creates a throwaway database in the running development database container and starts one container from the image on the
#    project's existing compose network (taskel_default), with DATABASE_URL pointing at that database. The published port is
#    on 127.0.0.1 only.
# 4. Checks the container: /healthz answers 200 with status ok and the database reached; the web app's index answers 200 with
#    HTML and its Content-Security-Policy; the API answers; the container runs as a user that is not root; Docker reports it
#    healthy; the image holds no .env file; the log has no panic and shows the start-up sweep of the attachment files.
# 5. Removes the container and drops the database, also when a check fails.
#
# It creates no network and no volume (the image declares none), and it leaves every other container alone: the names it
# uses are its own, and it stops nothing it did not start. Everything it writes is under target/docker.
#
#   scripts/docker.sh     (the gate runs it as `scripts/gate.sh docker`)
set -u

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="$ROOT/target/docker"
COMPOSE_FILE="$ROOT/compose.yaml"
PROD_COMPOSE="$ROOT/compose.prod.example.yaml"
DB_CONTAINER="taskel-db"
IMAGE="taskel:gate"
ID="$(date +%s)_$$"
CONTAINER="taskel-gate-$ID"
DB_NAME="qd_docker_$ID"
CONTAINER_STARTED=0
DB_CREATED=0
FAILED=0

cd "$ROOT" || exit 2
mkdir -p "$OUT" || exit 2

# The development database of compose.yaml is the one the throwaway database is created in (never the owner's: see below).
if [ -f "$ROOT/.env" ]; then
  set -a
  . "$ROOT/.env"
  set +a
fi
DATABASE_URL="${DATABASE_URL:-postgres://qdesk:qdesk_dev@127.0.0.1:54329/taskel}"
unset NEXT_PUBLIC_API_URL

say() {
  echo "docker: $*"
}

fail() {
  echo "FAIL $*"
  FAILED=$((FAILED + 1))
}

# One SQL statement on the development server, through its container. The names are ours, never user input.
db_sql() {
  docker compose -f "$COMPOSE_FILE" exec -T db psql -U qdesk -d taskel -q -v ON_ERROR_STOP=1 -c "$1"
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

# Runs on every exit: the container goes, then the throwaway database, whatever the checks did.
on_exit() {
  local code=$?
  if [ "$CONTAINER_STARTED" -eq 1 ] && docker inspect "$CONTAINER" >/dev/null 2>&1; then
    if docker rm -f "$CONTAINER" >>"$OUT/container.log" 2>&1; then
      say "removed the container $CONTAINER"
    else
      fail "the container $CONTAINER was not removed (see $OUT/container.log)"
    fi
  fi
  if [ "$DB_CREATED" -eq 1 ]; then
    if db_sql "DROP DATABASE IF EXISTS \"$DB_NAME\" WITH (FORCE)" >>"$OUT/db.log" 2>&1; then
      say "dropped the throwaway database $DB_NAME"
    else
      fail "the throwaway database $DB_NAME was not dropped (see $OUT/db.log)"
    fi
  fi
  if [ "$FAILED" -ne 0 ] && [ "$code" -eq 0 ]; then
    code=1
  fi
  exit "$code"
}
trap on_exit EXIT

# 1. The compose example: valid, with dummy values for the variables it requires. Nothing is started.
check_compose_example() {
  POSTGRES_PASSWORD=check-only TASKEL_PUBLIC_URL=https://desk.example.com \
    docker compose -f "$PROD_COMPOSE" config --quiet >"$OUT/compose-config.log" 2>&1 || {
    fail "compose.prod.example.yaml is not a valid compose file (see $OUT/compose-config.log)"
    return 1
  }
  say "compose.prod.example.yaml is valid"
}

# 2. The image. Its build log is kept; the first build of a machine takes many minutes.
build_image() {
  say "building the image $IMAGE (the first build takes a long time)"
  if ! docker build --tag "$IMAGE" --file "$ROOT/Dockerfile" "$ROOT" >"$OUT/build.log" 2>&1; then
    fail "the image does not build (see $OUT/build.log)"
    return 1
  fi
  say "built the image $IMAGE"
}

# 2b. The image refuses a listen address beyond loopback without TASKEL_TLS_PROXY (milestone M7 review, second read): the same image with an
# https origin and nothing else stops at once, names the variable and runs no server. It needs no database and publishes nothing.
check_refusal() {
  local output status
  output="$(docker run --rm --pull never --env "TASKEL_PUBLIC_URL=https://desk.example.com" "$IMAGE" 2>&1)"
  status=$?
  if [ "$status" -eq 0 ] || ! printf '%s' "$output" | grep -q 'TASKEL_TLS_PROXY is not valid'; then
    fail "the image starts without TASKEL_TLS_PROXY on a listen address beyond loopback (exit $status; its output: $(printf '%s' "$output" | head -c 300))"
    return 1
  fi
  say "the image refuses a listen address beyond loopback without TASKEL_TLS_PROXY"
}

# 3. The throwaway database and the container, on the network of the development database container.
start_container() {
  if ! docker compose -f "$COMPOSE_FILE" up -d --wait --wait-timeout 120 db >"$OUT/db-up.log" 2>&1; then
    fail "the database container did not start (see $OUT/db-up.log)"
    return 1
  fi
  local network
  network="$(docker inspect --format '{{range $name, $net := .NetworkSettings.Networks}}{{$name}}{{"\n"}}{{end}}' "$DB_CONTAINER" | head -n 1)"
  if [ -z "$network" ]; then
    fail "the database container $DB_CONTAINER is on no network"
    return 1
  fi

  # The database of the container's URL: the same user and password, the throwaway name, the container's own name on the network.
  local url
  url="$(printf '%s' "$DATABASE_URL" | sed -E "s#^(postgres://[^@]+@)[^/]+/.*#\1${DB_CONTAINER}:5432/${DB_NAME}#")"
  if [ "$url" = "$DATABASE_URL" ]; then
    fail "DATABASE_URL has no database part to replace"
    return 1
  fi

  if ! db_sql "CREATE DATABASE \"$DB_NAME\"" >"$OUT/db.log" 2>&1; then
    fail "the throwaway database $DB_NAME was not created (see $OUT/db.log)"
    return 1
  fi
  DB_CREATED=1
  say "created the throwaway database $DB_NAME"

  PORT="$(free_port)"
  # The image listens beyond loopback, so the server refuses to start without the operator's TLS proxy confirmation and an https
  # origin (milestone M7 review, second read). The compose example gives the same two values. The check has no proxy: it reaches
  # the container through its published loopback port only, which is the publication the example uses. The names are only values
  # of the check: nothing calls them.
  if ! docker run --detach --pull never --name "$CONTAINER" --network "$network" \
    --publish "127.0.0.1:$PORT:8787" \
    --cap-drop ALL --security-opt no-new-privileges:true \
    --env "DATABASE_URL=$url" \
    --env "TASKEL_PUBLIC_URL=https://desk.example.com" \
    --env "TASKEL_TLS_PROXY=1" \
    --env "TASKEL_WEB_URL=https://desk.example.com" \
    "$IMAGE" >"$OUT/container.log" 2>&1; then
    CONTAINER_STARTED=1
    fail "the container does not start (see $OUT/container.log)"
    return 1
  fi
  CONTAINER_STARTED=1
  say "started the container $CONTAINER on $network, published on 127.0.0.1:$PORT"
}

# Waits for Docker to report the container healthy: the health check of the image asks /healthz on its own port.
wait_healthy() {
  local i status
  for i in $(seq 1 90); do
    status="$(docker inspect --format '{{.State.Health.Status}}' "$CONTAINER" 2>/dev/null)"
    if [ "$status" = "healthy" ]; then
      return 0
    fi
    if [ "$status" = "unhealthy" ]; then
      break
    fi
    sleep 2
  done
  fail "the container is not healthy (its status is ${status:-unknown}; see docker logs $CONTAINER)"
  return 1
}

# The HTTP checks of the published port, with Python's standard library only.
http_checks() {
  python3 -I - "$PORT" "$OUT/http.log" <<'PY'
import json
import sys
import urllib.error
import urllib.request

port, log_path = sys.argv[1], sys.argv[2]
base = f"http://127.0.0.1:{port}"
failures = []


def get(path):
    try:
        with urllib.request.urlopen(base + path, timeout=10) as answer:
            return answer.status, answer.headers, answer.read().decode("utf-8", "replace")
    except urllib.error.HTTPError as error:
        return error.code, error.headers, error.read().decode("utf-8", "replace")


status, _, body = get("/healthz")
health = json.loads(body) if body.startswith("{") else {}
if status != 200 or health.get("status") != "ok" or health.get("db") is not True:
    failures.append(f"/healthz answered {status}: {body[:200]}")

status, headers, body = get("/")
if status != 200 or "<html" not in body.lower():
    failures.append(f"the web app index answered {status} without an HTML page")
policy = headers.get("Content-Security-Policy", "")
if "frame-ancestors 'none'" not in policy:
    failures.append("the web app index has no Content-Security-Policy of the web app")

status, _, body = get("/api/v1/meta")
meta = json.loads(body) if body.startswith("{") else {}
if status != 200 or not meta.get("name"):
    failures.append(f"/api/v1/meta answered {status}: {body[:200]}")

status, _, body = get("/api/v1/does-not-exist")
if status != 404 or '"not_found"' not in body:
    failures.append(f"an unknown API path answered {status} without the JSON not_found error")

with open(log_path, "w", encoding="utf-8") as log:
    log.write("\n".join(failures) + ("\n" if failures else ""))
for failure in failures:
    print(f"FAIL {failure}")
sys.exit(1 if failures else 0)
PY
}

# 4. The checks of the running container.
check_container() {
  wait_healthy || return 1
  say "the container reports healthy"

  if ! http_checks; then
    fail "the HTTP checks failed (see $OUT/http.log)"
  else
    say "/healthz, the web app index, the API and an unknown API path answer as they must"
  fi

  local uid
  uid="$(docker exec "$CONTAINER" id -u 2>/dev/null)"
  if [ -z "$uid" ] || [ "$uid" = "0" ]; then
    fail "the container runs as user '${uid:-unknown}', which is root or unknown"
  else
    say "the server runs as user $uid, not root"
  fi

  if docker exec "$CONTAINER" /bin/bash -c 'test ! -e /.env && ! find / -xdev -name ".env*" -not -path "/proc/*" 2>/dev/null | grep -q .' >/dev/null 2>&1; then
    say "the image holds no .env file"
  else
    fail "the image holds a .env file"
  fi

  docker logs "$CONTAINER" >"$OUT/server.log" 2>&1
  if grep -q 'panicked' "$OUT/server.log"; then
    fail "the server log holds a panic (see $OUT/server.log)"
  fi
  if ! grep -q 'swept the stored attachment files' "$OUT/server.log"; then
    fail "the server log does not show the start-up sweep of the attachment files"
  fi
}

check_compose_example || exit 1
build_image || exit 1
check_refusal
start_container || exit 1
check_container
exit "$FAILED"
