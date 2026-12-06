#!/usr/bin/env python3
"""The OAuth section of the gate's `mcp` part (milestone M5-D, docs/milestones/M5-oauth.md, Tests). Standard library only; run it with -I.

  mcp-oauth-check.py BASE_URL CLIENTS_FILE MEMBER_EMAIL

It acts as Claude does, against a running server that pins the one client of CLIENTS_FILE (TASKEL_OAUTH_CLIENTS_FILE; the server
never fetches it) and whose TASKEL_WEB_URL is BASE_URL too. In order: the 401 challenge of /mcp in both forms; the three metadata
documents, which must hold exactly the fields of their standards; an authorization request with PKCE S256, the resource and
`mcp offline_access`, which is stored and answered with a redirect to the consent page; a redirect address that the client does
not list, which gets a plain page and no redirect; the approval by a staff session (MEMBER_EMAIL signs in with TASKEL_SEED_PASSWORD,
which is never printed); the token exchange; tools/list and one tool call with the access token; a refresh, which keeps the
access token of the first round until its hour ends; and a repeated refresh whose answer was lost, which the grace window of the
retirement answers with new tokens (milestone M7-0S, item 1). Nothing here is printed except the names of the checks.
Exit status 1 with a message on standard error when a check fails.
"""

import base64
import hashlib
import http.client
import json
import os
import secrets
import sys
import urllib.parse

# The MCP protocol version of the requests, as the personal-token checks send it.
PROTOCOL = "2025-11-25"
# The port the client listens on. The server matches a loopback redirect with the port ignored (milestone M5-A).
CALLBACK_PORT = 47123


def fail(message):
    raise SystemExit(f"mcp-oauth-check: {message}")


def expect(condition, message):
    if not condition:
        fail(message)


def send(base, method, path, headers=None, body=None):
    """One request. The connection never follows a redirect, so the answer of /oauth/authorize is read as it is."""
    parts = urllib.parse.urlsplit(base)
    connection = http.client.HTTPConnection(parts.hostname, parts.port, timeout=15)
    try:
        connection.request(method, path, body=body, headers=headers or {})
        response = connection.getresponse()
        text = response.read().decode("utf-8", "replace")
        found = {name.lower(): value for name, value in response.getheaders()}
        return response.status, found, text
    finally:
        connection.close()


def json_of(text, what):
    try:
        return json.loads(text)
    except ValueError:
        fail(f"{what} is not JSON")


def bearer(token):
    return {"Authorization": f"Bearer {token}"}


def base64url(data):
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode("ascii")


def form_post(base, path, fields):
    body = urllib.parse.urlencode(fields).encode("ascii")
    headers = {
        "Content-Type": "application/x-www-form-urlencoded",
        "Accept": "application/json",
    }
    return send(base, "POST", path, headers, body)


def mcp_request(base, token, method, params):
    body = json.dumps(
        {"jsonrpc": "2.0", "id": 1, "method": method, "params": params}
    ).encode("utf-8")
    headers = {
        "Content-Type": "application/json",
        "Accept": "application/json, text/event-stream",
        "MCP-Protocol-Version": PROTOCOL,
    }
    if token is not None:
        headers.update(bearer(token))
    return send(base, "POST", "/mcp", headers, body)


def check_challenges(base):
    resource = f"{base}/.well-known/oauth-protected-resource/mcp"
    status, headers, text = mcp_request(base, None, "tools/list", {})
    expect(status == 401, f"/mcp without a token answers {status}, not 401")
    expect(
        headers.get("www-authenticate")
        == f'Bearer resource_metadata="{resource}", scope="mcp"',
        f"the challenge without a token is {headers.get('www-authenticate')!r}",
    )
    expect(
        json_of(text, "the refusal")["error"]["code"] == "unauthorized",
        "the refusal has no unauthorized error envelope",
    )
    bogus = "qda_" + base64url(secrets.token_bytes(32))
    status, headers, _ = mcp_request(base, bogus, "tools/list", {})
    expect(status == 401, f"/mcp with an unknown token answers {status}, not 401")
    expected = (
        'Bearer error="invalid_token", error_description="The bearer token is not valid.", '
        f'resource_metadata="{resource}", scope="mcp"'
    )
    expect(
        headers.get("www-authenticate") == expected,
        f"the challenge of a refused token is {headers.get('www-authenticate')!r}",
    )
    print("oauth check: the 401 challenge of /mcp names the metadata, with and without a token")


def check_metadata(base):
    protected = {
        "resource": f"{base}/mcp",
        "authorization_servers": [base],
        "bearer_methods_supported": ["header"],
        "scopes_supported": ["mcp", "offline_access"],
        "resource_name": "Taskel",
    }
    for path in (
        "/.well-known/oauth-protected-resource/mcp",
        "/.well-known/oauth-protected-resource",
    ):
        status, headers, text = send(base, "GET", path)
        expect(status == 200, f"{path} answers {status}")
        expect(headers.get("access-control-allow-origin") == "*", f"{path} has no CORS allowance")
        expect(json_of(text, path) == protected, f"{path} does not hold the fields of RFC 9728")
    server = {
        "issuer": base,
        "authorization_endpoint": f"{base}/oauth/authorize",
        "token_endpoint": f"{base}/oauth/token",
        "revocation_endpoint": f"{base}/oauth/revoke",
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"],
        "client_id_metadata_document_supported": True,
        "scopes_supported": ["mcp", "offline_access"],
        "authorization_response_iss_parameter_supported": True,
    }
    status, headers, text = send(base, "GET", "/.well-known/oauth-authorization-server")
    expect(status == 200, f"the authorization server metadata answers {status}")
    expect(headers.get("access-control-allow-origin") == "*", "the metadata has no CORS allowance")
    expect(
        json_of(text, "the authorization server metadata") == server,
        "the authorization server metadata does not hold the fields of RFC 8414",
    )
    print("oauth check: both metadata documents hold exactly the fields of their standards")


def check_authorize(base, client_id, redirect, state, verifier):
    challenge = base64url(hashlib.sha256(verifier.encode("ascii")).digest())
    query = urllib.parse.urlencode(
        {
            "response_type": "code",
            "client_id": client_id,
            "redirect_uri": redirect,
            "code_challenge": challenge,
            "code_challenge_method": "S256",
            "scope": "mcp offline_access",
            "state": state,
            "resource": f"{base}/mcp",
        }
    )
    status, headers, _ = send(base, "GET", f"/oauth/authorize?{query}")
    expect(status == 302, f"the authorization request answers {status}, not 302")
    location = headers.get("location", "")
    expect(
        location.startswith(f"{base}/oauth/consent/?request="),
        "the authorization request does not redirect to the consent page",
    )
    request_id = urllib.parse.parse_qs(urllib.parse.urlsplit(location).query)["request"][0]
    expect(len(request_id) == 43, "the consent request id is not 43 characters")
    # The request belongs to the browser that started it: the answer sets its binding cookie (milestone M5, review finding 2).
    set_cookie = headers.get("set-cookie", "")
    expect(
        set_cookie.startswith("qd_oauth_request=") and "HttpOnly" in set_cookie and "SameSite=Lax" in set_cookie,
        "the authorization request does not set the binding cookie",
    )
    cookie = set_cookie.split(";", 1)[0]

    # A redirect address that the client does not list gets a plain page, and never a redirect (milestone M5-A).
    unlisted = urllib.parse.urlencode(
        {
            "response_type": "code",
            "client_id": client_id,
            "redirect_uri": f"http://localhost:{CALLBACK_PORT}/elsewhere",
            "code_challenge": challenge,
            "code_challenge_method": "S256",
            "state": state,
        }
    )
    status, headers, _ = send(base, "GET", f"/oauth/authorize?{unlisted}")
    expect(status == 400, f"an unlisted redirect answers {status}, not 400")
    expect("location" not in headers, "an unlisted redirect is redirected")
    expect(
        headers.get("content-type", "").startswith("text/html"),
        "an unlisted redirect does not get the plain page",
    )
    print("oauth check: an authorization request is stored, and an unlisted redirect gets a plain page")
    return request_id, cookie


def check_approval(base, request_id, cookie, member, password, client_id, redirect, state):
    status, _, text = send(
        base,
        "POST",
        "/api/v1/auth/login",
        {"Content-Type": "application/json", "Accept": "application/json"},
        json.dumps({"email": member, "password": password, "client": "web"}).encode("utf-8"),
    )
    expect(status == 200, f"the sign-in of the staff member answers {status}")
    session = json_of(text, "the sign-in")["token"]
    expect(session.startswith("qds_"), "the sign-in does not answer a session token")

    # Without the binding cookie of the browser that started the request, the consent endpoints know nothing of it (review finding 2).
    status, _, _ = send(
        base,
        "GET",
        f"/api/v1/oauth/requests/{request_id}",
        {**bearer(session), "Accept": "application/json"},
    )
    expect(status == 404, f"the consent request without its cookie answers {status}, not 404")
    status, _, _ = send(
        base,
        "POST",
        f"/api/v1/oauth/requests/{request_id}/approve",
        {**bearer(session), "Accept": "application/json"},
    )
    expect(status == 404, f"an approval without the cookie answers {status}, not 404")

    status, headers, text = send(
        base,
        "GET",
        f"/api/v1/oauth/requests/{request_id}",
        {**bearer(session), "Accept": "application/json", "Cookie": cookie},
    )
    expect(status == 200, f"the consent request answers {status}")
    expect(headers.get("cache-control") == "no-store", "the consent request is cacheable")
    details = json_of(text, "the consent request")
    expect(details["client_host"] == "gate-client.example", "the consent shows another client host")
    expect(details["client_name"] == "Gate test client", "the consent shows another name")
    expect(details["redirect_loopback"] is True, "the redirect is not a loopback address")
    expect(details["scopes"] == ["mcp", "offline_access"], "the consent asks for other scopes")

    status, headers, text = send(
        base,
        "POST",
        f"/api/v1/oauth/requests/{request_id}/approve",
        {**bearer(session), "Accept": "application/json", "Cookie": cookie},
    )
    expect(status == 200, f"the approval answers {status}")
    expect(headers.get("cache-control") == "no-store", "the approval answer is cacheable")
    redirect_to = json_of(text, "the approval")["redirect_to"]
    expect(
        redirect_to.startswith(f"{redirect}?"),
        "the approval does not go back to the redirect address the client sent",
    )
    answer = urllib.parse.parse_qs(urllib.parse.urlsplit(redirect_to).query)
    expect(answer.get("state") == [state], "the approval does not return the state unchanged")
    expect(answer.get("iss") == [base], "the approval does not name the issuer")
    code = answer["code"][0]
    expect(code.startswith("qdc_"), "the code does not have the code prefix")
    print("oauth check: the staff member approves the request, and the answer carries code, state and iss")
    return code


def get_me(base, token, member, what):
    status, _, text = mcp_request(
        base, token, "tools/call", {"name": "get_me", "arguments": {}}
    )
    expect(status == 200, f"{what}: the tool call answers {status}")
    answer = json_of(text, what)
    expect("error" not in answer, f"{what}: the call is a protocol error")
    expect(not answer["result"].get("isError"), f"{what}: the tool refused the call")
    expect(
        answer["result"]["structuredContent"]["email"] == member,
        f"{what}: the call does not act as the staff member",
    )


def refused(base, token, what):
    status, headers, _ = mcp_request(base, token, "tools/list", {})
    expect(status == 401, f"{what}: /mcp answers {status}, not 401")
    expect(
        headers.get("www-authenticate", "").startswith('Bearer error="invalid_token"'),
        f"{what}: the refusal has no invalid_token challenge",
    )


def token_answer(base, fields, what):
    status, headers, text = form_post(base, "/oauth/token", fields)
    expect(status == 200, f"{what}: the token endpoint answers {status}")
    expect(headers.get("cache-control") == "no-store", f"{what}: the tokens are cacheable")
    return json_of(text, what)


def token_refusal(base, fields, what):
    status, _, text = form_post(base, "/oauth/token", fields)
    expect(status == 400, f"{what}: the token endpoint answers {status}, not 400")
    expect(json_of(text, what)["error"] == "invalid_grant", f"{what}: the error is not invalid_grant")


def main(argv):
    if len(argv) != 4:
        raise SystemExit(__doc__)
    base, clients_file, member = argv[1].rstrip("/"), argv[2], argv[3]
    password = os.environ.get("TASKEL_SEED_PASSWORD")
    expect(password, "TASKEL_SEED_PASSWORD is not set")

    with open(clients_file, encoding="utf-8") as handle:
        pinned = json_of(handle.read(), "the clients file")
    expect(len(pinned) == 1, "the clients file must pin exactly one client")
    client_id, document = next(iter(pinned.items()))
    # The client lists its callback without a port: a loopback redirect matches with the port ignored (milestone M5-A).
    expect(
        "http://localhost/callback" in document["redirect_uris"],
        "the pinned client does not list the loopback callback",
    )
    redirect = f"http://localhost:{CALLBACK_PORT}/callback"

    check_challenges(base)
    check_metadata(base)

    # The PKCE verifier is 43 random characters; the challenge is its S256 digest (RFC 7636).
    verifier = base64url(secrets.token_bytes(32))
    state = "gate-" + secrets.token_hex(8)
    request_id, cookie = check_authorize(base, client_id, redirect, state, verifier)
    code = check_approval(base, request_id, cookie, member, password, client_id, redirect, state)

    issued = token_answer(
        base,
        [
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", redirect),
            ("client_id", client_id),
            ("code_verifier", verifier),
        ],
        "the code exchange",
    )
    expect(issued["token_type"] == "Bearer", "the token type is not Bearer")
    expect(issued["expires_in"] == 3600, "the access token does not last an hour")
    expect(issued["scope"] == "mcp offline_access", "the grant holds other scopes")
    access, refresh = issued["access_token"], issued["refresh_token"]
    expect(access.startswith("qda_") and refresh.startswith("qdr_"), "the tokens have other prefixes")

    status, _, text = mcp_request(base, access, "tools/list", {})
    expect(status == 200, f"tools/list with the access token answers {status}")
    names = [tool["name"] for tool in json_of(text, "tools/list")["result"]["tools"]]
    expect("get_me" in names, "tools/list does not list get_me")
    get_me(base, access, member, "the first tool call")
    print("oauth check: the code is exchanged, and the access token lists the tools and calls one of them")

    rotated = token_answer(
        base,
        [("grant_type", "refresh_token"), ("refresh_token", refresh), ("client_id", client_id)],
        "the refresh",
    )
    access_two, refresh_two = rotated["access_token"], rotated["refresh_token"]
    expect(refresh_two != refresh and access_two != access, "the refresh did not rotate the tokens")
    expect(rotated["scope"] == "mcp offline_access", "the refresh changed the scopes")
    get_me(base, access_two, member, "the access token of the refresh")
    get_me(base, access, member, "the first access token until its hour ends")
    print("oauth check: a refresh rotates the refresh token and keeps the first access token working")

    # The answer of that refresh was lost, so the client repeats it with the retired token it still holds. Inside the grace window of
    # the retirement (milestone M7-0S, item 1) the grant answers with new tokens, and the connection stays.
    repeated = token_answer(
        base,
        [("grant_type", "refresh_token"), ("refresh_token", refresh), ("client_id", client_id)],
        "the repeated refresh whose answer was lost",
    )
    access_three, refresh_three = repeated["access_token"], repeated["refresh_token"]
    expect(refresh_three not in (refresh, refresh_two), "the repeat issued an old refresh token")
    get_me(base, access_three, member, "the access token of the repeated refresh")
    get_me(base, access_two, member, "the access token of the rotation after the repeat")
    print("oauth check: a refresh whose answer was lost is repeated inside the grace window, and the connection stays")
    last = token_answer(
        base,
        [("grant_type", "refresh_token"), ("refresh_token", refresh_three), ("client_id", client_id)],
        "the refresh after the repeat",
    )
    get_me(base, last["access_token"], member, "the access token of the refresh after the repeat")
    # A reuse after the window of the retirement revokes the grant (milestone M5). This script cannot move the clock without waiting, so
    # the server tests check that case with the times written into their rows (server/tests/api/oauth_flow.rs).
    print(f"oauth check: the flow of {client_id.split('/')[2]} passed on {base}")


if __name__ == "__main__":
    main(sys.argv)
