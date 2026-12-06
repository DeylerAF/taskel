# Security policy

## Reporting a vulnerability

Please do **not** open a public issue for a security problem. Use GitHub's private reporting instead:
**Security tab → Report a vulnerability** (`https://github.com/DeylerAF/taskel/security/advisories/new`).

Include what you found, the version or commit, and the steps to reproduce it. You will get an answer as soon as the
maintainer can read it; this is a one-person project, so please allow some days. A fix is published before the details are.

## Supported versions

Only the latest release and the `main` branch receive fixes.

## Scope

The server (REST, MCP, OAuth, assistant), the web app and the desktop shell. Findings about a deployment's own
configuration (TLS proxy, firewall, backups) belong to its operator; `docs/deploy.md` describes the safe setup.
