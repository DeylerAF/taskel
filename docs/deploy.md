# Deploying Taskel

This guide is for the person who runs the one installation of the company. The product and its contracts are in
`docs/SPEC.md`; the variables are in its section 2. Every statement here was checked against the code of this repository
(milestone M7-A, `docs/milestones/M7-closing.md`).

## What runs

- **One server process**, `taskel-server`. It serves the REST API under `/api/v1`, the MCP endpoint at `/mcp`, the OAuth
  endpoints under `/oauth` and `/.well-known`, the ticket assistant, and, when `TASKEL_STATIC_DIR` is set, the exported web app at
  `/`. It listens on `TASKEL_BIND`.
- **PostgreSQL 18**, the database. The server applies its migrations when it starts, and exits when it cannot reach the
  database.
- **The data folder**, `TASKEL_DATA_DIR`. It holds `attachments/` (the uploaded files, under random names) and, unless
  `TASKEL_SECRET_KEY` is set, `secret.key` (the master key of the provider keys, created by the first start with mode 0600).

Run **one serving process per database**. A second `serve` on the same database stops with a message.

## One origin, behind TLS

The web app and the API must share one origin: the server serves the export at `/`, and the OAuth consent page depends on
that. So `TASKEL_PUBLIC_URL` is the address the team opens in the browser, for example `https://desk.example.com`. It is an origin
only: `http` or `https`, a host, and no path, query, fragment or credentials.

TLS ends at a reverse proxy in front of the server. The server speaks plain HTTP and should listen on loopback. Only the container
listens beyond loopback, and then the operator confirms the proxy with `TASKEL_TLS_PROXY=1`, or the server does not start. The proxy must:

- pass the public host name unchanged (`proxy_set_header Host $host;` in nginx). The MCP endpoint answers only the loopback
  names and the host of `TASKEL_PUBLIC_URL`, and refuses any other `Host`;
- set `X-Forwarded-For` with the proxy's own view appended, exactly as nginx writes it:
  `proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;`. The OAuth limits count requests per source. The server reads this
  header only when the connection comes from a loopback address, and then takes its last entry: the one the proxy appends. The
  header that the client sent must never be passed through unchanged, because a client could then choose its own source. Without
  a loopback proxy, every request through the proxy counts as one source.

The development setup, `pnpm dev:app` beside `pnpm dev:server`, cannot approve an OAuth consent, because the web app and the
API are on two origins. To try OAuth on one machine, use `pnpm try`.

## Configuration

Set the variables in the environment of the process. The binary also reads a `.env` file if one exists in its working directory
or in a folder above it (a development convenience); a variable that is already set in the environment keeps its value. Keep
secrets out of files that are copied anywhere. Empty values count as unset.

| Variable | Set it for a deployment | Meaning |
|---|---|---|
| `DATABASE_URL` | yes | PostgreSQL connection with its password. The default is the development database. The password is written into the address as it is: use hexadecimal characters (`openssl rand -hex 32`), or percent-encode it. A `/`, `?` or `#` in it ends the address early, and the server refuses to start. |
| `TASKEL_PUBLIC_URL` | yes | The origin the team opens, `https://...` behind the proxy. The OAuth issuer is built from it. The default is `http://localhost:8787`, which is refused when `TASKEL_BIND` is not a loopback address: then it must be set to an https origin. |
| `TASKEL_WEB_URL` | no | Base of the web app for invitation links. Defaults to `TASKEL_PUBLIC_URL`. An origin only, like `TASKEL_PUBLIC_URL`; beyond loopback it must be `https`, or the server does not start. |
| `TASKEL_BIND` | no | Listen address. Default `127.0.0.1:8787`. Keep loopback when the proxy runs on the same host. A non-loopback address (the container's `0.0.0.0:8787`) needs an https `TASKEL_PUBLIC_URL` and `TASKEL_TLS_PROXY=1`, or the server does not start. |
| `TASKEL_TLS_PROXY` | with a non-loopback `TASKEL_BIND` | `1` confirms that a TLS proxy ends https in front of the listener. The server speaks plain HTTP, so an https `TASKEL_PUBLIC_URL` alone does not make the listener safe. Any other value is refused. |
| `TASKEL_DATA_DIR` | yes | The data folder above. Default `./data`. Back it up with the database. |
| `TASKEL_STATIC_DIR` | no | The exported web app to serve at `/`. The container image sets it. Unset: only the API is served. |
| `TASKEL_COMMIT` | no | The commit `/healthz` shows. The image on GitHub sets it. |
| `TASKEL_SECRET_KEY` | no | Master key of the provider keys: 32 bytes in base64. Unset: the key file in `TASKEL_DATA_DIR` is used. A malformed value stops the start. |
| `TASKEL_CORS_ORIGINS` | no | Browser origins allowed by CORS. The default includes the origins of the desktop app. Credentials are never allowed. |
| `TASKEL_OAUTH_CLIENTS_FILE` | no | JSON file of OAuth clients that the operator pins. Read once at start; a broken file stops the start. |
| `TASKEL_ASSISTANT_CUSTOM_ORIGINS` | no | Keep it empty: then no model connection can carry an address of its own. |
| `TASKEL_WEBHOOK_PRIVATE_ORIGINS` | no | Origins on a private network that webhooks may call, such as `http://10.0.0.5:8080`. Keep it empty unless one is there. |
| `TASKEL_ASSISTANT_MAX_TOKENS`, `TASKEL_ASSISTANT_MESSAGES_PER_HOUR`, `TASKEL_ASSISTANT_MAX_TURNS`, `TASKEL_ASSISTANT_MAX_TOOL_ITERATIONS` | no | Limits of the assistant, with the defaults of SPEC section 2. |
| `TASKEL_ASSISTANT_DAILY_TOKEN_BUDGET`, `TASKEL_ASSISTANT_SESSION_TOKENS`, `TASKEL_ASSISTANT_USER_DAILY_TOKENS` | no | Token budgets of the assistant. `TASKEL_ASSISTANT_DAILY_TOKEN_BUDGET=0` turns the assistant off. |
| `TASKEL_ADMIN_PASSWORD` | only for `create-admin` | Password of the first administrator. Unset, the command asks for it on the terminal. |
| `RUST_LOG` | no | Log filter (`tracing` syntax). The default is `info,sqlx::postgres::notice=warn`. |

The provider keys, the models and the effort are not configuration. Administrators keep them in **Settings → Administration →
AI models**, where the keys are stored encrypted and never shown again.

Do not run `seed` or `seed --demo` on this installation. Both refuse any `TASKEL_PUBLIC_URL` that is not a localhost address, and
`TASKEL_SEED_PASSWORD` and `TASKEL_DEMO_PASSWORD` are for development and demonstration only.

## First start

1. Create an empty PostgreSQL database and a role that owns it. The server creates its tables itself.
2. Set the variables above and start the server: `taskel-server serve`. The first start creates `secret.key` in
   `TASKEL_DATA_DIR` when `TASKEL_SECRET_KEY` is not set. Back it up at once (see below).
3. Check it through the proxy: `https://<host>/healthz` answers `{"status":"ok",...,"db":true}` with status 200. It answers
   503 when the database is down.
4. Create the first administrator: `taskel-server create-admin --email <address> --name <name>`. The password comes from
   `TASKEL_ADMIN_PASSWORD`, or is typed on the terminal, or is read as one line of standard input. A password has 10 to 200
   characters and differs from the address.
5. Sign in, and invite the team and the clients from the application. Invitation links are built from `TASKEL_WEB_URL`.

## The container

The repository has a `Dockerfile` for one image with the server and the web app. It is built in three stages from pinned base
images (by tag and by digest), runs as user 10001 and not as root, holds no `.env` file and no secret, and has a health check
on `/healthz`. It declares no volume: the operator mounts one.

```sh
docker build -t taskel .                       # the first build takes a long time
cp compose.prod.example.yaml compose.prod.yaml      # the example: server, PostgreSQL and a volume for the data
# In a file named .env beside compose.prod.yaml, which is not committed:
#   POSTGRES_PASSWORD=<64 hexadecimal characters, from: openssl rand -hex 32>
#   TASKEL_PUBLIC_URL=https://desk.example.com
docker compose -f compose.prod.yaml up -d --build
docker compose -f compose.prod.yaml run --rm app create-admin --email <address> --name <name>
```

The example publishes the server on `127.0.0.1:8787` only, for the reverse proxy on the same host. Its database is not
published at all. The data volume is named `taskel-prod_app-data` by compose and holds `attachments/` and `secret.key`.
Publish the port on `127.0.0.1` only, as the example does. The server cannot see how Docker publishes the port: with `TASKEL_TLS_PROXY=1`,
a port published without an address serves the team in clear on every interface.

Inside the container the server listens on every interface, because Docker forwards the published port into the container's
network. The server refuses to start there unless `TASKEL_TLS_PROXY=1` and an https `TASKEL_PUBLIC_URL` are set, which the example does.
The server then logs a warning that it listens beyond loopback: that warning is expected in the container.

Behind a Docker published port, the server usually sees the address of the Docker network rather than a loopback address, so
it does not read `X-Forwarded-For`, and the OAuth limits count everything that comes through the proxy as one source (their
limit is 20 requests a minute per source). For a team that connects Claude often, run the server without Docker, with the
binary on `127.0.0.1` behind the proxy on the same host, so the header is read.

To update, build again and run `docker compose -f compose.prod.yaml up -d --build`. The migrations run at start. Take a backup
first.

### The image on GitHub

The workflow `.github/workflows/image.yml` builds the same image on GitHub and pushes it to the GitHub Container Registry as
`ghcr.io/deyleraf/taskel`. It runs on every push to `main`, `fragua/test` and `fragua/production`, on a version tag, and by hand. Every build is tagged
`sha-<short commit>` and shows its commit on `/healthz`; the newest build of `main` is also tagged `main`, the newest of `fragua/test`
is tagged `test`, the newest of `fragua/production` is tagged `production`, and a version tag `v1.2.3` gives `1.2.3`. A server pulls it after `docker login ghcr.io` with a token that can read packages, so the Rust
build never runs on the server. Pin a `sha-` tag in the installation, so that a restart or a pull never changes the version by
surprise, and pick a commit whose `ci` run passed.

### The test installation

The test installation is an exception: its `IMAGE_TAG` is `test`. The branch `fragua/test` is `main` with every change that waits for
its client's answer. Fragua writes that branch and nobody else pushes to it. After each push it waits for the `image` run, asks
Coolify to deploy (`POST /api/v1/deploy?uuid=<service uuid>`, which pulls the image) and waits until `/healthz` shows the commit.

### Releases by Fragua

An installation that Fragua releases to has `production` as its `IMAGE_TAG`. The branch `fragua/production` is the commit it runs.
Fragua writes that branch and nobody else pushes to it, except to release by hand (below). When a client accepts a change, Fragua
merges it with `main` there, waits for the `ci` and `image` runs of that commit, asks Coolify to deploy and waits until `/healthz`
shows the commit. Then `main` gets that commit. When it does not show, the branch and the installation go back to the commit
before.

A change with a migration is never released this way. A person releases it, and any other commit of `main` that should run now:

1. Back up the database and the data volume.
2. Once the `ci` and `image` runs of the commit pass on `main`, move the branch to it:
   `git push --force-with-lease origin <commit>:refs/heads/fragua/production`.
3. Once the two runs of that push pass, deploy the service in Coolify and check that `/healthz` shows the commit.

## Coolify behind a Cloudflare Tunnel

The first installation runs as a Coolify service, on a host that publishes nothing to the internet: a Cloudflare Tunnel carries the
public traffic to Coolify's Traefik on the host's loopback, and Traefik forwards it to the app on the service's Docker network.
`compose.coolify.yaml` is the compose of that service. Checked on 2026-11-16 with Coolify 4.7.5.

- **The compose stays the repository's.** Create the service with Coolify's API (`POST /api/v1/services`, the file in base64 as
  `docker_compose_raw`) and change it the same way (`PATCH /api/v1/services/<uuid>`), so the panel never holds a compose that the
  repository does not. It publishes no port on the host.
- **Four variables**, set on the service: `IMAGE_TAG` (a `sha-` tag, or `production`, see above), `TASKEL_PUBLIC_URL`, `POSTGRES_PASSWORD` (64
  hexadecimal characters) and `TASKEL_SECRET_KEY` (`openssl rand -base64 32`). The master key lives in the service's variables and not
  in the data volume, so the volume's backups never carry it next to the database's; keep a copy of it apart, in a password
  manager. When Coolify reads the compose, it stores the message of each `${NAME:?message}` as the value of the variable, so set
  the real values before the first start. PostgreSQL keeps the password of its first start: changing `POSTGRES_PASSWORD`
  afterwards breaks `DATABASE_URL`.
- **TLS ends at Cloudflare**, and the tunnel forwards plain HTTP to Traefik. So the address that Coolify routes is
  `http://<host>:8787` (the `url` of the `app` service), while `TASKEL_PUBLIC_URL` is `https://<host>`. Before the first start, check the
  Traefik labels that Coolify generated: one router, `entryPoints=http`, `Host(<host>)`, `loadbalancer.server.port=8787`, and no
  `certresolver`. After a change of the address, have Coolify regenerate the compose (the service's `parse()`), and check the labels
  again.
- **The assistant's stream passes.** The compression middleware that Coolify adds (`gzip-sse`) leaves `text/event-stream` alone,
  and the server sends a keep-alive every 15 seconds.
- **Names are looked up at 1.1.1.1**, not at the host's resolver. On a host with Tailscale, that one answers with the private address
  of its machines, so a webhook to a public Tailscale Funnel address would be refused as private.
- **X-Forwarded-For is not read here.** The server sees Traefik's address on the Docker network, not a loopback address, so the OAuth
  limits count every request that comes through the tunnel as one source, as in the container section above.
- **The first administrator**, on the host: `docker exec -i app-<service uuid> taskel-server create-admin --email <address>
  --name <name>`, with the password as one line of standard input (or typed, with `-it`).
- **An update** of an installation with a `sha-` tag (with `production`, see "Releases by Fragua"): once the `image` and `ci` runs of the new commit pass, back up the database, set `IMAGE_TAG` to the new `sha-` tag
  and restart the service (`POST /api/v1/services/<uuid>/restart`). The migrations run at start.
- **Backups**, scheduled in Coolify: a daily `pg_dump` of the service's database (the database's Backups tab in the panel; the
  API's `/databases/<uuid>/backups` reaches standalone databases only) and a daily copy of the data volume
  (`PUT /api/v1/services/<uuid>/storages/<storage uuid>/backups`). Each is kept 14 times on the host, under
  `/data/coolify/backups/` (readable by root only), and an S3 storage in Coolify adds a copy off the host.
- **A restore**: stop the service, restore the dump into the database (`pg_restore --clean --if-exists --no-owner -d taskel`),
  unpack the volume's copy into the data volume, and start the service. The first dump was restored into a throwaway
  PostgreSQL container on 2026-11-16, and its tables and row counts matched the database.

## Lost access

Keep at least two administrators, so that losing one password is not an emergency. Three ways back, in this order:

- **Another administrator makes a new link.** On the **Users** page (`/users/`), the row menu of the person has **New link**. For an
  account that has a password, the link sets a new one. It is shown once, so send it to the person on a channel you trust; it
  expires after 24 hours.
- **A new administrator from the server.** When no administrator can sign in, add one from the server, with the `DATABASE_URL` of
  the installation. With the compose example, use its `app` service: `run` starts a new container with the same settings, the
  same data volume and the same `DATABASE_URL`:
  `docker compose -f compose.prod.yaml run --rm app create-admin --email <an address not in use> --name <name>`.
  The host cannot reach the database: the example does not publish it, and the name `db` resolves only on the compose network, so
  a `taskel-server` started on the host with that address cannot connect. Without containers, run
  `taskel-server create-admin --email <an address not in use> --name <name>` on the machine of the server, with the
  `DATABASE_URL` of the installation. Either way the password is typed on the terminal, and the command adds an administrator; it
  does not change an existing account.
- **Nothing can sign in.** Losing every administrator and the server's access needs the database: restore it from a backup
  (see Backups), taken before the loss.

## Backups

Three things make one installation. Back them up together, and keep the key apart.

- **The database.** `docker compose -f compose.prod.yaml exec -T db pg_dump -U qdesk -d taskel -Fc > taskel.dump`
  (or the PostgreSQL tools of your installation).
- **The data folder**: `attachments/`. A file is served only when a row names it. At each start the sweep moves the files that no
  row names, that are older than an hour, and that were written no later than the newest attachment row, into
  `attachments/.orphans/`, and it deletes the files there that are older than 30 days. So restore the database and the folder from
  the same moment. The first upload stamps the folder with the installation id of its database. The sweep does not run on a folder
  that has no stamp yet, and a folder stamped by another database refuses the uploads of this one, so one folder never serves two
  databases.
- **The key of the provider keys**: `secret.key` in the data folder, or the value of `TASKEL_SECRET_KEY`. Without it the stored
  provider keys cannot be read, and the assistant stays off until an administrator enters them again. Keep it apart from the
  other backups, because a copy of the key next to the database is a copy of every provider key.

A restore stops the server, restores the database, restores the folder, and starts the server.

## The team and Claude

- **Staff** sign in to the web app or the desktop app with their password. A client's users sign in to the client portal.
- **A personal token** for Claude Code or another client: a staff member creates it in **Settings → Personal tokens**, or the
  administrator runs `taskel-server create-token --email <address> --name Claude --days 90`. The token is printed once on
  standard output. The MCP endpoint is `https://<host>/mcp`, with `Authorization: Bearer <token>`. Personal tokens are for staff
  only.
- **A sign-in with OAuth** (no token to copy): add `https://<host>/mcp` as a remote connector. The client registers itself
  through its client metadata document; the person approves it on the consent page of the application, which needs a staff
  session. claude.ai and Claude Desktop reach the server only through a public HTTPS address. An approved application stays
  connected for up to 90 days; without the "stay connected" permission it ends after one hour.

## Limits and decisions of the earlier milestones

- Attachments: a file is at most 10 MiB, its type comes from its bytes, and an upload that does not finish within 120 seconds is
  refused (SPEC section 3).
- Client users are limited to 120 writes in ten minutes each, 500 open tickets and 1 GiB of files per client.
- The assistant calls a model only for a client with AI consent, and only through a connection an administrator saved. A model
  that trains on the content it receives is marked in the settings, and the server warns about it at every start.
- The startup sweep: at every start the server moves the files of `attachments/` that no row names, that are older than an hour
  and that were written no later than the newest attachment row, into `attachments/.orphans/`; it deletes the moved files older
  than 30 days, and logs the counts and the names. It runs only on a folder stamped with its own database.
- The OAuth endpoints answer with limits per client and per source (see the proxy notes above).

## Demonstrations

`taskel-server seed --demo` fills an empty database with a demonstration company. It is for a machine that shows the
product, not for the installation of the company: it runs only behind a localhost `TASKEL_PUBLIC_URL`.

A test server that only shows the product can hold it too, as the first Coolify installation did on 2026-11-16. Take a
backup, stop the app, drop and create the database, run `seed --demo` once in a one-off container of the same image on the
service's network, with the data volume mounted, the installation's `DATABASE_URL`, `TASKEL_DATA_DIR` and `TASKEL_SECRET_KEY`, and
`TASKEL_PUBLIC_URL=http://localhost:8787` and `TASKEL_BIND=127.0.0.1:8787` for that run only, then start the service again. That run steps
around the seed's localhost rule on purpose: never do it on the installation of the company. Every demo account shares the
password of `TASKEL_DEMO_PASSWORD`, or the one generated and printed once, and the dates count back from the day of the run, so load
the demo again close to the day it is shown. The script
`scripts/try-local.sh --demo` runs that demonstration on this machine, in its own database.
