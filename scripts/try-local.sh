#!/usr/bin/env bash
# Runs Taskel on this machine to try it by hand.
#
# One server that also serves the web app, on http://localhost:8787, with a database of its own (taskel_try)
# filled with the development seed. The development database and its files are not touched: the trial keeps its
# attachments and its key file under data/try.
#
# --demo runs a second trial, on http://localhost:8788, with its own database (taskel_demo) and folder (data/demo),
# filled once with the demo data of a software company (`seed --demo`, milestone M7-A). The script prints the accounts and
# their password. The password is TASKEL_DEMO_PASSWORD (the environment or .env) when that is set; otherwise it is generated
# when the database is filled and kept in data/demo/demo-password (mode 0600), so a later start shows the same one.
#
# Usage: scripts/try-local.sh                     build the working tree and start
#        scripts/try-local.sh --demo              the demo trial (see above)
#        scripts/try-local.sh --frozen            start the kept build (target/try-build) without building anything
#        scripts/try-local.sh --freeze            build the working tree, keep that build as the frozen one, and stop
#        scripts/try-local.sh --reset             also drop the trial database and its files first
#        TASKEL_TRY_PORT=8790 scripts/try-local.sh    use another port
#        TASKEL_TRY_DB=<name> TASKEL_TRY_DATA_DIR=<folder> scripts/try-local.sh
#                                                 use another database and folder. The name must start with taskel_, and
#                                                 the folder must be a folder inside data/ of the repository, because --reset
#                                                 drops the database and deletes the folder. Anything else is refused before
#                                                 anything runs (milestone M7 review).
#
# --frozen is for the times when the working tree is in the middle of a change: it runs the build that --freeze kept.
# A database that a newer build has migrated does not start with an older build: use --reset then.
#
# A start builds first, so a failed build creates or drops nothing. The database is filled only while it has no user, so a start
# that failed before the seed is completed by the next start. A seed that fails drops the database it was filling, so that the next
# start begins from an empty one (milestone M7 review).
#
# Stop it with Ctrl+C. The server listens on 127.0.0.1 only.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

reset=0
frozen=0
freeze=0
demo=0
for arg in "$@"; do
  case "$arg" in
    --reset) reset=1 ;;
    --frozen) frozen=1 ;;
    --freeze) freeze=1 ;;
    --demo) demo=1 ;;
    *)
      echo "try-local: unknown argument '$arg' (use --demo, --frozen, --freeze, --reset or nothing)" >&2
      exit 2
      ;;
  esac
done
if [[ "$frozen" == "1" && "$freeze" == "1" ]]; then
  echo "try-local: --frozen runs the kept build and --freeze makes a new one; use one of them" >&2
  exit 2
fi

# The two trials have their own defaults. TASKEL_TRY_DB and TASKEL_TRY_DATA_DIR override them; the owner's trial is the default.
if [[ "$demo" == "1" ]]; then
  DB_NAME="taskel_demo"
  DATA_DIR="$ROOT/data/demo"
  PORT="8788"
else
  DB_NAME="taskel_try"
  DATA_DIR="$ROOT/data/try"
  PORT="8787"
fi
DB_NAME="${TASKEL_TRY_DB:-$DB_NAME}"
PORT="${TASKEL_TRY_PORT:-$PORT}"
if [[ -n "${TASKEL_TRY_DATA_DIR:-}" ]]; then
  DATA_DIR="$TASKEL_TRY_DATA_DIR"
fi

# The database name goes into SQL text, and the folder into `rm -rf`: both are checked before anything runs. A trial may only use
# names of its own, so the development database (taskel) and a folder outside data/ are refused (milestone M7 review).
if [[ ! "$DB_NAME" =~ ^taskel_[a-z0-9_]{1,50}$ ]]; then
  echo "try-local: the database name '$DB_NAME' must start with taskel_, followed by lowercase letters, digits and underscores" >&2
  exit 2
fi
if [[ ! "$PORT" =~ ^[0-9]+$ ]]; then
  echo "try-local: the port '$PORT' is not a number" >&2
  exit 2
fi
case "$DATA_DIR" in
  /*) ;;
  *) DATA_DIR="$ROOT/$DATA_DIR" ;;
esac
DATA_DIR="$(realpath -m -- "$DATA_DIR")"
REAL_ROOT="$(realpath -m -- "$ROOT")"
case "$DATA_DIR" in
  "$REAL_ROOT/data/"?*) ;;
  *)
    echo "try-local: the folder $DATA_DIR must be a folder inside $REAL_ROOT/data/: --reset deletes it, so nothing else is accepted" >&2
    exit 2
    ;;
esac

URL="http://localhost:$PORT"
FROZEN_DIR="$ROOT/target/try-build"
SERVER_BIN="$ROOT/target/debug/taskel-server"
STATIC_DIR="$ROOT/app/out"

# A value of .env, or nothing. The server reads .env itself; the script only needs a few of its values.
env_value() {
  [[ -f "$ROOT/.env" ]] || return 0
  sed -n "s/^$1=//p" "$ROOT/.env" | tail -n 1
}

# db_sql SQL: a statement on the development database, which every compose file of the repository creates.
db_sql() {
  docker compose -f "$ROOT/compose.yaml" exec -T db psql -U qdesk -d taskel -q -At -v ON_ERROR_STOP=1 -c "$1"
}

# db_sql_in DATABASE SQL: a statement on the trial's own database.
db_sql_in() {
  docker compose -f "$ROOT/compose.yaml" exec -T db psql -U qdesk -d "$1" -q -At -v ON_ERROR_STOP=1 -c "$2"
}

build() {
  echo "try-local: building the server and the web app (the first time takes a few minutes)"
  cargo build -q -p taskel-server
  pnpm -s build:app >/dev/null
}

# fill_database WHAT COMMAND...: runs the seed command. When it fails, the database it was filling is dropped, so that the next start
# fills an empty database rather than a half-filled one (milestone M7 review).
fill_database() {
  local what="$1"
  shift
  echo "try-local: filling the database $DB_NAME with the $what"
  if ! "$@"; then
    db_sql "DROP DATABASE IF EXISTS \"$DB_NAME\" WITH (FORCE)" || true
    echo "try-local: the $what could not be written, so the database $DB_NAME was dropped. Start again with --reset to begin from an empty database." >&2
    exit 1
  fi
}

if [[ "$freeze" == "1" ]]; then
  build
  mkdir -p "$FROZEN_DIR"
  cp -f "$SERVER_BIN" "$FROZEN_DIR/taskel-server"
  rm -rf -- "$ROOT/target/try-build/web"
  cp -r "$STATIC_DIR" "$FROZEN_DIR/web"
  git -C "$ROOT" rev-parse --short HEAD >"$FROZEN_DIR/COMMIT"
  echo "try-local: kept the build of commit $(cat "$FROZEN_DIR/COMMIT") in target/try-build; start it with --frozen"
  exit 0
fi

if [[ "$demo" == "0" && -z "${TASKEL_SEED_PASSWORD:-$(env_value TASKEL_SEED_PASSWORD)}" ]]; then
  echo "try-local: TASKEL_SEED_PASSWORD is not set. Copy .env.example to .env first: it has a development value." >&2
  exit 1
fi

if (exec 3<>"/dev/tcp/127.0.0.1/$PORT") 2>/dev/null; then
  echo "try-local: port $PORT is in use. Stop what uses it, or choose another: TASKEL_TRY_PORT=8790 scripts/try-local.sh" >&2
  exit 1
fi

if [[ "$frozen" == "1" ]]; then
  SERVER_BIN="$FROZEN_DIR/taskel-server"
  STATIC_DIR="$FROZEN_DIR/web"
  if [[ ! -x "$SERVER_BIN" || ! -f "$STATIC_DIR/index.html" ]]; then
    echo "try-local: there is no kept build in target/try-build. Make one with: scripts/try-local.sh --freeze" >&2
    exit 1
  fi
  echo "try-local: using the kept build of commit $(cat "$FROZEN_DIR/COMMIT" 2>/dev/null || echo unknown)"
fi

base_url="${DATABASE_URL:-$(env_value DATABASE_URL)}"
base_url="${base_url:-postgres://qdesk:qdesk_dev@127.0.0.1:54329/taskel}"

# The build comes first: until it has succeeded, nothing is created, dropped or deleted (milestone M7 review).
if [[ "$frozen" != "1" ]]; then
  build
fi

echo "try-local: starting the database container"
docker compose -f "$ROOT/compose.yaml" up -d --wait db >/dev/null

if [[ "$reset" == "1" ]]; then
  echo "try-local: dropping the database $DB_NAME and the folder $DATA_DIR"
  db_sql "DROP DATABASE IF EXISTS \"$DB_NAME\" WITH (FORCE)"
  rm -rf -- "$DATA_DIR"
fi

if [[ "$(db_sql "SELECT count(*) FROM pg_database WHERE datname = '$DB_NAME'")" == "0" ]]; then
  echo "try-local: creating the database $DB_NAME"
  db_sql "CREATE DATABASE \"$DB_NAME\""
fi

export DATABASE_URL="${base_url%/*}/$DB_NAME"
export TASKEL_BIND="127.0.0.1:$PORT"
export TASKEL_PUBLIC_URL="$URL"
export TASKEL_WEB_URL="$URL"
export TASKEL_STATIC_DIR="$STATIC_DIR"
export TASKEL_DATA_DIR="$DATA_DIR"

# The migrations of this build create the users table. The database is filled only while it has no user (milestone M7 review).
"$SERVER_BIN" migrate >/dev/null
users="$(db_sql_in "$DB_NAME" "SELECT count(*) FROM users")"

if [[ "$demo" == "1" ]]; then
  DEMO_PASSWORD="${TASKEL_DEMO_PASSWORD:-$(env_value TASKEL_DEMO_PASSWORD)}"
  if [[ -z "$DEMO_PASSWORD" && -f "$DATA_DIR/demo-password" ]]; then
    DEMO_PASSWORD="$(cat "$DATA_DIR/demo-password")"
  fi
  if [[ -z "$DEMO_PASSWORD" ]]; then
    if [[ "$users" != "0" ]]; then
      echo "try-local: the demo database $DB_NAME holds data, and its password is not known here: set TASKEL_DEMO_PASSWORD in .env, or start over with --reset" >&2
      exit 1
    fi
    DEMO_PASSWORD="$(python3 -I -c 'import secrets, string; print("".join(secrets.choice(string.ascii_letters + string.digits) for _ in range(24)))')"
    mkdir -p "$DATA_DIR"
    (umask 077 && printf '%s\n' "$DEMO_PASSWORD" >"$DATA_DIR/demo-password")
    echo "try-local: generated the demo password, kept in $DATA_DIR/demo-password"
  fi
  export TASKEL_DEMO_PASSWORD="$DEMO_PASSWORD"
  if [[ "$users" == "0" ]]; then
    fill_database "demo data" "$SERVER_BIN" seed --demo
  fi

  cat <<EOF

Taskel demo is starting on $URL   (Ctrl+C stops it)

The demo database $DB_NAME holds the demo data of a software company. The password of all these accounts is:
  $DEMO_PASSWORD
  jane.doe@demo.test          administrator; Claude works for her through MCP
  john.doe@demo.test            administrator
  alice.smith@demo.test            team member
  bob.jones@demo.test          team member
  carol.white@demo.test           team member
  dave.miller@initech.test        client administrator, Initech (AI consent on)
  erin.brown@initech.test         client user, Initech (AI consent on)
  grace.wilson@contoso.test     client administrator, Contoso Dental (AI consent on)
  frank.moore@contoso.test   client user, Contoso Dental (AI consent on)
  henry.taylor@northwind.test        client administrator, Northwind Logistics (AI consent off)
  ivy.clark@northwind.test            client user, Northwind Logistics (AI consent off)

The assistant needs a model: Settings > Administration > AI models. MCP for Claude: $URL/mcp.

EOF
else
  if [[ "$users" == "0" ]]; then
    fill_database "development seed" "$SERVER_BIN" seed >/dev/null
  fi

  cat <<EOF

Taskel is starting on $URL   (Ctrl+C stops it)

Accounts of the development seed. The password of all of them is the value of TASKEL_SEED_PASSWORD in .env.
  admin@taskel.test    administrator: Settings > Administration > AI models holds the provider keys
  member@taskel.test   team member
  admin@acme.test      client administrator of Acme
  user@acme.test       client user of Acme (AI consent on): "New ticket" shows the assistant once a model is set
  admin@globex.test    client administrator of Globex
  user@globex.test     client user of Globex (AI consent off): "New ticket" is the plain form

MCP for Claude: $URL/mcp with a personal token from Settings > Personal tokens.

EOF
fi

exec "$SERVER_BIN"
