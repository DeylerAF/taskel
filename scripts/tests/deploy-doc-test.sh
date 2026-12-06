#!/usr/bin/env bash
# The operator's statements of docs/deploy.md that a mistake would make unsafe or unusable (milestone M7 review): the proxy keeps the
# X-Forwarded-For header that the server trusts, the database password is hexadecimal, and the guide has a way back for a lost
# administrator password. The second read adds the compose form of that way back, the TLS proxy confirmation of the example and the
# publication of the port on loopback only.
set -u

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
python3 -I - "$ROOT" <<'PY'
import pathlib
import re
import sys

root = pathlib.Path(sys.argv[1])
guide = (root / "docs" / "deploy.md").read_text()
compose = (root / "compose.prod.example.yaml").read_text()
readme = (root / "README.md").read_text()
# The section of the guide that tells how to get back in (milestone M7 review, second read: the compose form of create-admin).
lost_access = guide.split("## Lost access", 1)[1].split("\n## ", 1)[0] if "## Lost access" in guide else ""
# A published port that names no address listens on every interface, so the documents and the example never publish it that way.
unqualified_publish = re.compile(r"(?<!127\.0\.0\.1:)8787:8787")
checks = [
    ("the proxy appends the client address to X-Forwarded-For",
     "proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;" in guide),
    ("the guide never passes the inbound X-Forwarded-For through",
     "$http_x_forwarded_for" not in guide),
    ("the database password is hexadecimal, as the URL needs",
     "POSTGRES_PASSWORD=<64 hexadecimal characters" in guide and "openssl rand -hex 32" in guide),
    ("the example says the password is hexadecimal too",
     "openssl rand -hex 32" in compose),
    ("the guide says how to recover a lost administrator password",
     "## Lost access" in guide),
    ("the lost-access section names the compose form of create-admin, which reaches the database",
     "docker compose -f compose.prod.yaml run --rm app create-admin" in lost_access),
    ("the lost-access section says that the host cannot reach the database",
     "cannot reach the database" in lost_access),
    ("the example sets the TLS proxy confirmation, and the guide names it",
     'TASKEL_TLS_PROXY: "1"' in compose and "TASKEL_TLS_PROXY=1" in guide),
    ("the example publishes the server on loopback only",
     '"127.0.0.1:8787:8787"' in compose),
    ("no document or the example publishes port 8787 on every interface",
     not any(unqualified_publish.search(text) for text in (guide, compose, readme))),
]
failed = [name for name, ok in checks if not ok]
for name in failed:
    print(f"FAIL docs/deploy.md: {name}")
print("PASS docs/deploy.md states the proxy, password and recovery rules" if not failed else f"{len(failed)} statement(s) missing")
sys.exit(1 if failed else 0)
PY
