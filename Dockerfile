# Taskel as one image: the server and the exported web app (docs/deploy.md; milestone M7-A).
#
# Build from the repository root:  docker build -t taskel .
#
# Three stages. The web export is built with Node, the server with Rust, and only their two results go into a small Debian
# image that runs as a user that is not root. The base images are pinned by tag and by digest. .dockerignore sends nothing
# but the sources, so no .env file, no secret and no local build output reaches a stage.
#
# The image declares no volume: the operator mounts one for the attachments and the key file (compose.prod.example.yaml).

ARG RUST_IMAGE=rust:1.99.1-trixie@sha256:8a4e90c7946b74626488b1446f712c0fe0ed1a596cbd3d871684bc9c5433ae07
ARG NODE_IMAGE=node:24.21.0-trixie-slim@sha256:173f125896c3b47ddf056734c7ea789d04595a6a08769a8f78e0df642781fb66
ARG RUNTIME_IMAGE=debian:trixie-slim@sha256:a72b4433de1cf7d6bae0c4cee74d0547f58601a643b3375f070c51600d63b6b2
# The pnpm of the repository's packageManager field (package.json).
ARG PNPM_VERSION=12.20.0

# Stage 1: the web export. `pnpm -C app build` writes app/out, including csp-hashes.txt (SPEC section 3, M2-0b).
FROM ${NODE_IMAGE} AS web
ARG PNPM_VERSION
ENV NEXT_TELEMETRY_DISABLED=1
WORKDIR /src
RUN npm install --global pnpm@${PNPM_VERSION}
COPY package.json pnpm-workspace.yaml pnpm-lock.yaml ./
COPY app ./app
RUN pnpm install --frozen-lockfile
# The development API address must never reach the export (the gate's app build checks the same).
RUN pnpm -C app build && (! grep -rqF 'localhost:8787' app/out)

# Stage 2: the server. The workspace needs the manifests of all its members; only the server crate is compiled.
FROM ${RUST_IMAGE} AS server
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY .cargo ./.cargo
COPY server ./server
COPY app/src-tauri ./app/src-tauri
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/src/target,sharing=locked \
    cargo build --release --locked -p taskel-server \
 && cp target/release/taskel-server /usr/local/bin/taskel-server

# Stage 3: the image that runs. ca-certificates: the outbound calls of the server (the provider calls and the client metadata of
# OAuth) verify the certificates with the system's store.
FROM ${RUNTIME_IMAGE} AS runtime
RUN apt-get update \
 && apt-get install --yes --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && groupadd --system --gid 10001 taskel \
 && useradd --system --uid 10001 --gid taskel --home-dir /var/lib/taskel --shell /usr/sbin/nologin taskel \
 && mkdir -p /var/lib/taskel/data \
 && chown -R taskel:taskel /var/lib/taskel
COPY --from=server /usr/local/bin/taskel-server /usr/local/bin/taskel-server
COPY --from=web /src/app/out /opt/taskel/web

# Inside the container the server listens on every interface, because Docker forwards the published port to this namespace.
# The server refuses that unless the operator sets TASKEL_TLS_PROXY=1 (a TLS proxy stands in front) and an https TASKEL_PUBLIC_URL
# (`Config::from_lookup`). The compose example sets both and publishes the port on 127.0.0.1 of the host only. No default is set
# here on purpose: a run without the confirmation must stop, not serve the team in clear (`scripts/docker.sh` checks that it does).
ENV TASKEL_BIND=0.0.0.0:8787 \
    TASKEL_DATA_DIR=/var/lib/taskel/data \
    TASKEL_STATIC_DIR=/opt/taskel/web
EXPOSE 8787

# The commit the image is built from, which /healthz shows. Last, so that a new commit reuses every layer above.
ARG TASKEL_COMMIT=
ENV TASKEL_COMMIT=${TASKEL_COMMIT}
USER 10001:10001

# The health check asks the server for /healthz on its own port, with bash's TCP device, so the image needs no HTTP client.
# The answer must be 200: the server answers 503 when its database is down.
HEALTHCHECK --interval=15s --timeout=5s --start-period=30s --retries=3 \
  CMD ["/bin/bash", "-c", "exec 3<>/dev/tcp/127.0.0.1/${TASKEL_BIND##*:} && printf 'GET /healthz HTTP/1.0\\r\\nHost: localhost\\r\\n\\r\\n' >&3 && head -n 1 <&3 | grep -q ' 200 '"]

ENTRYPOINT ["/usr/local/bin/taskel-server"]
CMD ["serve"]
