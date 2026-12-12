# Taskel

An open-source alternative to Jira: tasks with time tracking, a metrics dashboard, a client ticket portal, an MCP server so the
staff can drive everything from Claude, and an assistant that helps clients write good tickets.

- **Server** (`server/`, crate `taskel-server`): one Rust process with the REST API, the MCP endpoint, the OAuth
  authorization server and the ticket assistant, on PostgreSQL 18.
- **App** (`app/`): one Next.js app, served as the web portal and shipped as a Tauri v2 desktop app (`app/src-tauri/`).

The working rules are in [AGENTS.md](AGENTS.md). The contract (architecture, data model, API, conventions and the gates) is in
[docs/SPEC.md](docs/SPEC.md).

## Quick start (development)

You need Docker with Compose v2, a stable Rust toolchain with `cargo` (edition 2024; the image pins Rust 1.99.1), Node.js 24 and
pnpm (the pnpm version is pinned in `package.json`). The scripts also use `python3`, `curl` and `git`. What each gate part needs
beyond that is in [What the gates need](#what-the-gates-need).

```bash
cp .env.example .env   # development defaults; .env is git-ignored
pnpm install
pnpm db:up             # PostgreSQL 18 in the container taskel-db, published on 127.0.0.1:54329 only
pnpm dev:server        # API on http://127.0.0.1:8787: try /healthz and /api/v1/meta
pnpm dev:app           # web app on http://localhost:3000, in a second terminal
```

`pnpm db:down` stops the database. Its data lives in the Docker volume `taskel_db-data` and survives the stop.

## Try it with the demonstration data

```bash
scripts/try-local.sh --demo   # the demonstration company on http://localhost:8788, in its own database
```

The script creates the database `taskel_demo` and the folder `data/demo` on first use, fills them with `seed --demo`, and
prints the accounts and their password. The password is `TASKEL_DEMO_PASSWORD` when it is set (in the environment or in `.env`);
otherwise it is generated once and kept in `data/demo/demo-password`. [docs/demo.md](docs/demo.md) is the script of a walk through
the product that a person can follow with these accounts.

```bash
pnpm try               # scripts/try-local.sh: one server with the web app on http://localhost:8787
```

`pnpm try` uses a database of its own, `taskel_try`, filled with the development seed, and keeps its files under `data/try`,
so the development database is not touched. It prints the seeded accounts; their password is the value of `TASKEL_SEED_PASSWORD` in
`.env`. `pnpm try --reset` starts again from an empty trial database, and `TASKEL_TRY_PORT=8790 pnpm try` uses another port. Another
trial database and folder can be named with `TASKEL_TRY_DB` and `TASKEL_TRY_DATA_DIR`, but the name must start with `taskel_` and the
folder must be inside `data/`: `--reset` drops and deletes them, so the script refuses anything else before it touches a thing.

`pnpm try` builds the working tree. While the tree is in the middle of a change, `pnpm try --frozen` starts the build that
`pnpm try --freeze` kept in `target/try-build`, without building anything.

To try the ticket assistant: sign in as `admin@taskel.test`, open Settings, Administration, AI models, add a connection with a
provider key (Meta, Anthropic or Google Gemini) and choose a model; then sign in as `user@acme.test` and open "New ticket". A Meta
model whose ID ends in `-contributor`, and every Gemini model (Gemini's free tier), lets its provider train on or improve its products
with what is written: use it with invented text only.

## Connect Claude

Claude reaches the MCP endpoint of the server, `<address>/mcp`, in one of two ways. Settings → Claude shows the address and the
commands for both; Settings → Personal tokens shows the token command with the token filled in once a token has been created.

- **With a personal token** (staff only): create a token under Settings, Personal tokens, then run once in a terminal:

  ```bash
  claude mcp add --transport http taskel <address>/mcp --header "Authorization: Bearer <token>"
  ```

  An administrator can also create one on the server: `taskel-server create-token --email <address> --name Claude --days 90`
  prints the token once on standard output.
- **With a sign-in** (no token to copy): add the server without a header, then sign in:

  ```bash
  claude mcp add --transport http taskel <address>/mcp
  claude mcp login taskel
  ```

  The browser opens the consent page of the app, where a staff member approves the connection. The approval needs the web app and
  the API on one origin, which `pnpm try` provides; the split development setup (`pnpm dev:app` beside `pnpm dev:server`) cannot
  approve it. claude.ai and Claude Desktop reach the server only through a public HTTPS address (see [docs/deploy.md](docs/deploy.md)).

## Gates

`scripts/gate.sh` runs the checks of [docs/SPEC.md](docs/SPEC.md), section 6. It prints one `PASS` or `FAIL` line per step and writes
each step's full output to `target/gate-logs/`.

| Command | What it runs |
|---|---|
| `scripts/gate.sh` (the default `all`) | `server` and `app` |
| `scripts/gate.sh server` | formatting, clippy, the server's tests against the development database (it starts the container), the stand-in's tests, the generated types |
| `scripts/gate.sh app` | typecheck, lint, format, the unit tests, the production export |
| `scripts/gate.sh e2e` | the browser suite in headless Chrome, against its own server and database |
| `scripts/gate.sh desktop` | the desktop shell's tests, its debug build, and the smoke test in the nested compositor (`scripts/desktop-smoke.sh`) |
| `scripts/gate.sh bundle` | the smoke against the release build, then the Linux package (a `.deb`; no AppImage) in `target/release/bundle/deb/` |
| `scripts/gate.sh audit` | `cargo audit` (it needs the `cargo-audit` binary), `pnpm audit --prod`, and no SQLite driver in the build |
| `scripts/gate.sh mcp` | the MCP endpoint through the MCP Inspector CLI, and the OAuth flow of the pinned test client; no Claude usage |
| `scripts/gate.sh mcp-claude` | `claude -p` with the server attached; it spends Claude usage |
| `scripts/gate.sh docker` | builds the image, runs it on the compose network against a throwaway database, and removes both |
| `scripts/gate.sh demo` | fills a throwaway database with `seed --demo`, walks through [docs/demo.md](docs/demo.md) in headless Chrome, and records the screens and the video in `target/demo/` (it needs `ffmpeg` on the PATH, or `TASKEL_DEMO_FFMPEG`) |

The parts `e2e`, `desktop`, `bundle`, `audit`, `mcp`, `mcp-claude`, `docker` and `demo` are opt-in: they are slow, or they need the
network, a container, Claude usage, or the desktop harness. The browser tests leave their screenshots of the main screens in
`target/e2e/screens/`; the walk leaves its screens in `target/demo/screens/` and its video in `target/demo/video/`.

### What the gates need

| Part | Needs, beyond the quick start |
|---|---|
| `server`, `app` | nothing more. |
| `mcp` | the database container, and the network the first time: `pnpm dlx` downloads the pinned MCP Inspector (`@modelcontextprotocol/inspector@2.13.0`) from the npm registry. |
| `e2e` | Google Chrome installed (the suite uses the `chrome` channel and downloads no browser). |
| `demo` | Google Chrome, and `ffmpeg` on the PATH (or `TASKEL_DEMO_FFMPEG`) to encode the video. |
| `desktop`, `bundle` | Linux with the WebKitGTK 4.1 development packages of Tauri: `libwebkit2gtk-4.1-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`, `libxdo-dev`, `libssl-dev`, `build-essential`, `curl`, `wget`, `file` (the list of [`desktop.yml`](.github/workflows/desktop.yml)). The smoke runs in a nested Hyprland compositor, so it needs Hyprland, `hyprctl` and `grim`, and the harness of `TASKEL_HARNESS` (default `~/dotfiles/tests/theme/harness.sh`, the owner's). Without that harness the two parts stop with a message; they run on the owner's machine and not on a generic one. |
| `audit` | the `cargo-audit` binary (`cargo install cargo-audit`). |
| `docker` | Docker, with the database container of `compose.yaml` running; the first image build takes many minutes. |
| `server` (in CI) | the same as in `.github/workflows/ci.yml`: a PostgreSQL 18 service container; `scripts/gate.sh all` runs there on Ubuntu. |

The development trial (`scripts/try-local.sh`, `pnpm try`) needs `python3`, and nothing from this table.

## Continuous integration

- `.github/workflows/ci.yml` runs `scripts/gate.sh all` on Ubuntu with a PostgreSQL 18 service container, on pushes to `main`, on pull
  requests and by hand.
- `.github/workflows/desktop.yml` builds the desktop bundles for Linux, Windows and macOS with `tauri-apps/tauri-action`, on a version
  tag or by hand. The bundles are unsigned; a tag makes a draft release.

Neither workflow has run yet: they were checked by parsing them and by reading the documentation of each action they use. They are
verified when their first run on GitHub passes. The CI runs on GitHub only; a pipeline for Azure Pipelines would need its own file.

## Layout

| Path | Contents |
|---|---|
| `server/src/domain/` | business rules and SQL; the DTOs the frontend uses |
| `server/src/http/` | thin HTTP adapters over `domain` |
| `server/src/mcp/`, `server/src/oauth/`, `server/src/assistant/` | the MCP endpoint, the OAuth server and the ticket assistant |
| `server/migrations/` | forward-only SQL migrations, embedded at build time |
| `server/tests/` | integration tests through `build_app` |
| `server/standin/` | the scripted stand-in of the model providers, used by the gates only |
| `app/` | the Next.js web app (static export) |
| `app/src-tauri/` | the Tauri v2 desktop shell |
| `app/e2e/` | the browser suite; `app/e2e/demo/` is the walk of [docs/demo.md](docs/demo.md) |
| `scripts/` | `gate.sh`, `gen-types.sh`, `e2e.sh`, `demo.sh`, `desktop-smoke.sh`, `bundle.sh`, `docker.sh`, `audit.sh`, `mcp.sh`, `try-local.sh`, `assistant-live.sh`; `scripts/tests/` checks the gate scripts |
| `scripts/fixtures/` | the pinned OAuth clients of the suite and of the walk |
| `.github/workflows/` | the CI workflows (see above) |
| `.cargo/` | Cargo settings (`config.toml`) and the accepted advisories of `cargo audit` (`audit.toml`) |
| `Dockerfile`, `compose.prod.example.yaml` | the server image and the production compose example (see [docs/deploy.md](docs/deploy.md)) |
| `compose.yaml` | the development database |
| `docs/` | [SPEC.md](docs/SPEC.md), [deploy.md](docs/deploy.md), [demo.md](docs/demo.md), the milestone records in `docs/milestones/` and the research notes in `docs/research/` |

## Configuration

`.env.example` lists every variable with its development value and says what it does. The server reads `.env` from the working
directory or from a folder above it. Variables that are already set in the environment win over `.env`.

## Operator commands

The server binary has these commands for the people who run it. Each one reads the database from `DATABASE_URL`, applies the
migrations first, and records its activity as the `system` actor.

| Command | What it does | Variables it reads |
|---|---|---|
| `serve` (the default) | runs the server; applies the migrations first | the `TASKEL_*` variables of [docs/deploy.md](docs/deploy.md) |
| `migrate` | applies the pending migrations and exits | `DATABASE_URL` |
| `create-admin --email <e> --name <n>` | creates one administrator (locale `es`, time zone `America/Costa_Rica`) with a password that passes the password rules. An address in use is refused, and nothing is written. | `TASKEL_ADMIN_PASSWORD`. Unset, the command asks for the password on the terminal with echo off; when standard input is a pipe or a file, it reads one line from it. |
| `seed` | fills an empty database with the development accounts. Refused when the database already has users. Everything is written in one transaction, and the command prints the addresses and roles, never the password. | `TASKEL_SEED_PASSWORD`, required: the password of all six accounts. `TASKEL_PUBLIC_URL` must be a localhost URL. |
| `seed --demo` | fills an empty database with the demonstration company of [docs/demo.md](docs/demo.md) and prints the sign-in addresses. | `TASKEL_DEMO_PASSWORD`; unset, a password is generated and printed once. `TASKEL_PUBLIC_URL` must be a localhost URL. |
| `create-token --email <e> --name <n> --days <d>` | creates a personal token for an active staff account and prints it once on standard output | `DATABASE_URL` |

`seed` creates the clients `acme` (AI consent on) and `globex` (AI consent off), and six accounts: `admin@taskel.test` (admin),
`member@taskel.test` (member), `admin@acme.test` and `user@acme.test` (client admin and client user of Acme), and `admin@globex.test`
and `user@globex.test` (client admin and client user of Globex).

```bash
cargo run -p taskel-server -- create-admin --email ada@taskel.test --name "Ada Admin"
cargo run -p taskel-server -- seed        # with TASKEL_SEED_PASSWORD set in .env
```

## Server endpoints

| Route | Response |
|---|---|
| `GET /healthz` | `{"status":"ok","version","db":true}`; 503 with `"status":"degraded"` and `"db":false` when the database is down |
| `GET /api/v1/meta` | `{"name","version","assistant_enabled"}` |
| `POST /mcp` | the MCP endpoint (Streamable HTTP), for a personal token or an OAuth access token |
| unknown `/api/...` | the JSON error `{"error":{"code":"not_found","message":"Not found."}}` |

The server listens on loopback by default. Keep it that way in development.

## License

Taskel is free software under the [GNU AGPL-3.0-only](LICENSE). If you run a modified version as a network service,
you must offer its source to its users. A commercial license without that obligation is available: ask in
[GitHub Discussions](https://github.com/DeylerAF/taskel/discussions). To support the project, use the Sponsor button.
Contributions: see [CONTRIBUTING.md](CONTRIBUTING.md).
