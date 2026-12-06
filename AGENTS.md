# AGENTS.md — Taskel

Taskel is an open-source alternative to Jira: tasks with time tracking, a metrics dashboard, a client ticket
portal, an MCP server so staff can drive everything from Claude, and an assistant that helps clients write good
tickets. One Rust server (REST + MCP + OAuth + assistant) on PostgreSQL, and one Next.js app shipped both as a
Tauri v2 desktop app and as a web portal.

**Read `docs/SPEC.md` before changing anything.** It is the source of truth for architecture, data model, API and
conventions. A change that adds a pattern or a contract updates the spec in the same change.

## Commands

| What | Command |
|---|---|
| Start the database | `pnpm db:up` |
| Run the server | `pnpm dev:server` (http://127.0.0.1:8787) |
| Run the web app | `pnpm dev:app` (http://localhost:3000) |
| Gate: must pass before a task is done | `scripts/gate.sh` (`server`, `app`, `e2e`, `desktop` or `all`) |
| Browser tests (headless Chrome, own server and database) | `scripts/gate.sh e2e` |
| Server tests only | `cargo test -p taskel-server -- --test-threads=4` (the gate's setting, SPEC section 6: four at a time, see M5-0S item 10) |
| Regenerate the TypeScript API types | `scripts/gen-types.sh` |
| Format | `cargo fmt --all` and `pnpm -C app format` |

## Layout

```
Cargo.toml  package.json  pnpm-workspace.yaml  compose.yaml  .env.example
server/            crate taskel-server: src/{config,state,error,actor,secrets}.rs, auth/, domain/, http/, mcp/,
                   oauth/, assistant/, seed.rs; migrations/; tests/; standin/ (crate taskel-standin: the scripted
                   stand-in of the model providers for the gates, never part of the server binary)
app/               Next.js (static export): src/app, src/components, src/lib, src/messages, src/types/api;
                   e2e/ (Playwright suite, run by scripts/e2e.sh), playwright.config.ts
app/src-tauri/     Tauri v2 shell
scripts/           gate.sh, gen-types.sh, desktop-smoke.sh, e2e.sh
docs/              SPEC.md, research/
```

## How to work here

- Business rules and SQL live only in `server/src/domain/`. HTTP handlers, MCP tools and assistant tools are thin
  adapters. Every service function takes `&Actor` and checks permissions itself.
- The frontend never invents API types: it imports the generated ones from `@/types/api`.
- Every permission rule gets a test for the allowed case and for the denied case.
- When the spec is silent, pick the simplest option, write it into the spec, and list it in your report.
- Finish with `scripts/gate.sh` green for the parts you touched, and report: what you built, files, checks run with
  their result, decisions, open issues.
