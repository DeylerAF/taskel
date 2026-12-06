#!/usr/bin/env python3
"""Checks what a client user sees through the REST API, for scripts/mcp.sh (milestone M3-C). Standard library only; run it with -I.

  mcp-client-check.py BASE_URL EMAIL TICKET_KEY TEXT...

It signs EMAIL in with the development password (TASKEL_SEED_PASSWORD, which is never printed), then reads the ticket TICKET_KEY and
the first page of the client's tickets. Both answers must be 200 OK, and none of the TEXT values (a draft's id, for example) may
appear in them. Exit status 1 with a message on standard error when a check fails.
"""

import json
import os
import sys
import urllib.error
import urllib.request


def call(base, method, path, token=None, body=None):
    headers = {"Accept": "application/json"}
    data = None
    if body is not None:
        data = json.dumps(body).encode("utf-8")
        headers["Content-Type"] = "application/json"
    if token is not None:
        headers["Authorization"] = f"Bearer {token}"
    request = urllib.request.Request(
        base + path, data=data, method=method, headers=headers
    )
    try:
        with urllib.request.urlopen(request, timeout=10) as response:
            return response.status, response.read().decode("utf-8")
    except urllib.error.HTTPError as error:
        return error.code, error.read().decode("utf-8")


def fail(message):
    raise SystemExit(f"mcp-client-check: {message}")


def main(argv):
    if len(argv) < 5:
        raise SystemExit(__doc__)
    base, email, key, hidden = argv[1], argv[2], argv[3], argv[4:]
    password = os.environ.get("TASKEL_SEED_PASSWORD")
    if not password:
        fail("TASKEL_SEED_PASSWORD is not set")
    status, text = call(
        base,
        "POST",
        "/api/v1/auth/login",
        body={"email": email, "password": password, "client": "web"},
    )
    if status != 200:
        fail(f"the sign-in of {email} answered {status}")
    token = json.loads(text)["token"]
    answers = 0
    for path in (f"/api/v1/tickets/{key}", "/api/v1/tickets?limit=50"):
        status, text = call(base, "GET", path, token)
        if status != 200:
            fail(f"{path} answered {status} for {email}")
        for value in hidden:
            if value in text:
                fail(f"{path} shows a hidden text to {email}")
        answers += 1
    print(f"client check: {email} sees no hidden text on {answers} answers")


if __name__ == "__main__":
    main(sys.argv)
