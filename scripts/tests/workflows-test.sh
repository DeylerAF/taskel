#!/usr/bin/env bash
# Checks of the GitHub workflows (milestone M7 review): every action is pinned to a full commit SHA with its version in a comment; a
# checkout keeps no repository credential; the desktop workflow is read-only except its release job, which is the only one that writes;
# and a run changes only a draft release, never a published one (milestone M7 review, second read).
# It reads the files only, so it needs no network and runs in the gate's server part.
set -u

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
python3 -I - "$ROOT" <<'PY'
import pathlib
import re
import sys

root = pathlib.Path(sys.argv[1])
failures = []
files = sorted((root / ".github" / "workflows").glob("*.yml"))
if not files:
    failures.append("no workflow file under .github/workflows")

for path in files:
    lines = path.read_text().splitlines()
    for number, line in enumerate(lines, 1):
        match = re.match(r"^\s*(?:-\s+)?uses:\s*(\S+)", line)
        if not match:
            continue
        reference = match.group(1)
        if not re.fullmatch(r"[^@\s]+@[0-9a-f]{40}", reference) or not re.search(r"#\s*\S", line):
            failures.append(f"{path.name}:{number} is not pinned to a commit SHA with its version in a comment: {line.strip()}")
    checkouts = sum(1 for line in lines if re.search(r"uses:\s*actions/checkout@", line))
    kept_off = sum(1 for line in lines if re.search(r"persist-credentials:\s*false", line))
    if checkouts != kept_off:
        failures.append(f"{path.name}: {checkouts} checkout step(s), but {kept_off} with persist-credentials: false")

desktop = root / ".github" / "workflows" / "desktop.yml"
if desktop.exists():
    text = desktop.read_text()
    lines = text.splitlines()
    if "permissions:\n  contents: read\n" not in text:
        failures.append("desktop.yml: the workflow permissions are not read-only (contents: read)")
    writes = [number for number, line in enumerate(lines, 1) if "contents: write" in line]
    release = next((number for number, line in enumerate(lines, 1) if line == "  release:"), None)
    if len(writes) != 1 or release is None or writes[0] < release:
        failures.append(f"desktop.yml: the write permission must be the one in the release job (lines {writes}, release job at {release})")
    # A run never changes a published release (milestone M7 review, second read): an existing release is read for isDraft and refused
    # unless it is a draft, and no upload replaces a file (--clobber).
    if "--clobber" in text:
        failures.append("desktop.yml: an upload may replace the files of a published release (--clobber)")
    if "--json isDraft" not in text or '"$draft" != "true"' not in text:
        failures.append("desktop.yml: the release job does not refuse an existing release that is not a draft")

for failure in failures:
    print(f"FAIL {failure}")
print("PASS every workflow action is pinned, and the write scope is the release job" if not failures else f"{len(failures)} failure(s)")
sys.exit(1 if failures else 0)
PY
