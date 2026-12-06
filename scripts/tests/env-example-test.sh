#!/usr/bin/env bash
# Every variable that the server reads is listed in .env.example, as SPEC section 2 and the README say (milestone M7 review). A variable
# that is only a comment there (a line that starts with "# NAME=") counts as listed too.
set -u

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
python3 -I - "$ROOT" <<'PY'
import pathlib
import re
import sys

root = pathlib.Path(sys.argv[1])
example = (root / ".env.example").read_text()
# RUST_LOG is read by the tracing library (EnvFilter::try_from_default_env), so it is not a literal of the server.
names = {"RUST_LOG"}
for source in sorted((root / "server" / "src").rglob("*.rs")):
    names |= set(re.findall(r'"((?:TASKEL_[A-Z0-9_]+)|DATABASE_URL)"', source.read_text()))
missing = sorted(name for name in names if not re.search(rf"^#?\s*{name}=", example, re.M))
for name in missing:
    print(f"FAIL {name} is read by the server but not listed in .env.example")
print(f"PASS .env.example lists the {len(names)} variables that the server reads" if not missing else f"{len(missing)} variable(s) missing")
sys.exit(1 if missing else 0)
PY
