//! Taskel server library (SPEC sections 1 and 3).
//!
//! `main.rs` is a thin command line over this library. Business rules live in [`domain`] and HTTP adapters in
//! [`http`]. [`build_app`] assembles the complete router, which the tests drive with `tower::ServiceExt::oneshot`.

pub mod actor;
pub mod assistant;
pub mod auth;
pub mod config;
pub mod domain;
pub mod error;
pub mod http;
pub mod mcp;
pub mod oauth;
pub mod public_address;
pub mod secrets;
pub mod seed;
pub mod state;
pub mod web_csp;
pub mod webhooks;

use std::{net::SocketAddr, sync::Arc, time::Duration};

use axum::{
    Router,
    body::Body,
    http::{HeaderValue, Method, Request, header},
    middleware::map_response,
    response::Response,
    routing::get,
};
use sqlx::postgres::{PgPool, PgPoolOptions};
use tower_http::{
    cors::{AllowOrigin, CorsLayer},
    limit::RequestBodyLimitLayer,
    services::{ServeDir, ServeFile},
    set_header::{SetResponseHeader, SetResponseHeaderLayer},
    trace::{DefaultOnResponse, TraceLayer},
};
use tracing::Level;

pub use actor::Actor;
pub use config::{Config, ConfigError};
pub use error::{AppError, StartupError};
pub use state::AppState;

/// Largest request body the server reads: 2 MB as SPEC section 3 says, which is 2 MiB here.
pub const BODY_LIMIT_BYTES: usize = 2 * 1024 * 1024;

/// Upper bound of pooled PostgreSQL connections.
const MAX_CONNECTIONS: u32 = 10;

/// Upper bound of the connections of the OAuth endpoints: four, in a pool of their own (milestone M5, review finding 4). A flood of
/// authorization requests then waits for these connections, and the API and the MCP endpoint keep theirs.
const OAUTH_MAX_CONNECTIONS: u32 = 4;

/// How long a request waits for a pooled connection before it fails.
const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(5);

/// Builds the complete HTTP application: `/healthz`, the JSON API under `/api`, the MCP endpoint under `/mcp`, the exported
/// web app when `TASKEL_STATIC_DIR` is set, and the middleware (body limit, CORS, request tracing, security headers).
pub fn build_app(state: AppState) -> Router {
    let config = Arc::clone(&state.config);
    let app = Router::new()
        .route("/healthz", get(http::health::healthz))
        .nest("/api", http::api_router())
        .merge(mcp::router(&state))
        .merge(http::oauth::routes());
    let app = match config.static_dir.as_deref() {
        // The policy goes on the web app's own answers only: the pages, the 404 page and the assets. Not on the API.
        Some(dir) => {
            let web_app = ServeDir::new(dir)
                .append_index_html_on_directories(true)
                .not_found_service(ServeFile::new(dir.join("404.html")));
            app.fallback_service(SetResponseHeader::overriding(
                web_app,
                header::CONTENT_SECURITY_POLICY,
                web_csp::WebPolicy::new(dir),
            ))
        }
        None => app.fallback(http::not_found),
    };
    app.layer(RequestBodyLimitLayer::new(BODY_LIMIT_BYTES))
        // The one route with a larger body, the attachment upload (M3-B), is merged after the general limit, so the general limit
        // does not apply to it. The layers below still wrap it, so its answers carry the same headers and error envelope.
        .merge(http::attachments::upload_router())
        // Inside the CORS layer, so the browser still gets the CORS headers on these error answers.
        .layer(map_response(|answer: Response| {
            std::future::ready(error::json_transport_errors(answer))
        }))
        .layer(cors_layer(&config.cors_origins))
        .layer(
            TraceLayer::new_for_http()
                .make_span_with(|request: &Request<Body>| {
                    // The query string is left out on purpose: it can carry secrets.
                    tracing::info_span!(
                        "request",
                        method = %request.method(),
                        path = %request.uri().path()
                    )
                })
                .on_response(DefaultOnResponse::new().level(Level::INFO)),
        )
        .with_state(state)
        // Outermost, so every answer carries them: JSON errors, the web app, preflights and the body limit.
        .layer(SetResponseHeaderLayer::if_not_present(
            header::REFERRER_POLICY,
            HeaderValue::from_static("no-referrer"),
        ))
        .layer(SetResponseHeaderLayer::if_not_present(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::if_not_present(
            header::X_FRAME_OPTIONS,
            HeaderValue::from_static("DENY"),
        ))
}

/// CORS for the configured origins only. Credentials are never allowed. `Retry-After` is exposed, because the web app
/// shows how long a refused sign-in must wait, and a cross-origin page can read only the headers listed here.
fn cors_layer(origins: &[HeaderValue]) -> CorsLayer {
    CorsLayer::new()
        .allow_origin(AllowOrigin::list(origins.iter().cloned()))
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
        ])
        .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE, header::ACCEPT])
        .expose_headers([header::RETRY_AFTER])
}

/// Opens a connection pool to PostgreSQL. Fails when the database cannot be reached.
pub async fn connect(config: &Config) -> Result<PgPool, sqlx::Error> {
    PgPoolOptions::new()
        .max_connections(MAX_CONNECTIONS)
        .acquire_timeout(ACQUIRE_TIMEOUT)
        .connect(&config.database_url)
        .await
}

/// Applies the migrations embedded from `server/migrations`. They are forward-only.
pub async fn migrate(pool: &PgPool) -> Result<(), sqlx::migrate::MigrateError> {
    sqlx::migrate!("./migrations").run(pool).await
}

/// Opens the pool of the OAuth endpoints (`AppState::oauth_db`). It fails when the database cannot be reached.
pub async fn connect_oauth(config: &Config) -> Result<PgPool, sqlx::Error> {
    PgPoolOptions::new()
        .max_connections(OAUTH_MAX_CONNECTIONS)
        .acquire_timeout(ACQUIRE_TIMEOUT)
        .connect(&config.database_url)
        .await
}

/// Connects to PostgreSQL and applies pending migrations (SPEC section 3).
pub async fn connect_and_migrate(config: &Config) -> Result<PgPool, StartupError> {
    let pool = connect(config).await?;
    if let Err(err) = migrate(&pool).await {
        pool.close().await;
        return Err(err.into());
    }
    Ok(pool)
}

/// Runs the HTTP server until Ctrl+C or SIGTERM, then drains connections and closes the pool.
pub async fn serve(mut config: Config) -> Result<(), StartupError> {
    if let Some(dir) = &config.static_dir
        && !dir.is_dir()
    {
        return Err(StartupError::StaticDir(dir.clone()));
    }
    // Without TASKEL_SECRET_KEY the master key of the provider keys is the key file of the data folder: it is created the first time
    // and read afterwards, and a file that cannot be used stops the start (milestone M6-S).
    if config.secret_key.is_none() {
        let path = config.data_dir.join(secrets::KEY_FILE_NAME);
        let (key, created) = secrets::load_or_create_key_file(&path)?;
        if created {
            tracing::warn!(
                path = %path.display(),
                "created the key file of the provider keys; back it up, because the stored keys cannot be read without it"
            );
        } else {
            tracing::info!(path = %path.display(), "read the key file of the provider keys");
        }
        config.secret_key = Some(key);
    }
    // The clients that the operator pins are read once, here: a broken file stops the start (milestone M5-A).
    let known_clients = oauth::clients::load_known(config.oauth_clients_file.as_deref())?;
    // A listen address beyond loopback comes with an https TASKEL_PUBLIC_URL (`Config::from_lookup`, milestone M7 review): TLS ends at a
    // proxy in front of this address, as docs/deploy.md describes.
    if !config.bind.ip().is_loopback() {
        tracing::warn!(
            bind = %config.bind,
            "listening beyond loopback: the server speaks plain HTTP, so TLS must end at the proxy in front of it"
        );
    }
    let pool = connect_and_migrate(&config).await?;
    // One serving process per database (milestone M6, security review): the reservations released below then belong to no live turn.
    let _claim = match domain::assistant_exchange::claim_database(&pool).await {
        Ok(claim) => claim,
        Err(domain::assistant_exchange::ClaimError::Held) => {
            pool.close().await;
            return Err(StartupError::DatabaseHeld);
        }
        Err(domain::assistant_exchange::ClaimError::Database(error)) => {
            pool.close().await;
            return Err(error.into());
        }
    };
    // The assistant's active model may train on the content it receives: the operator is told at every start (milestone M6).
    if let Err(err) = domain::assistant::warn_if_training(&pool).await {
        tracing::warn!(error = %err, "the assistant's settings could not be read at the start");
    }
    // The turns that a stopped process left running hold no tokens any more (milestone M6, security review).
    if let Err(err) = domain::assistant_exchange::release_reservations(&pool).await {
        tracing::warn!(error = %err, "the assistant's reserved tokens could not be released at the start");
    }
    // The files that a crash stored without a row are moved to attachments/.orphans once they are older than an hour, and the moved
    // ones are deleted after 30 days (milestone M7-A, M7 review). A failure is logged and the start goes on: the files cost disk
    // space, and nothing else.
    match domain::attachments::sweep_orphans(&pool, &config.data_dir, chrono::Utc::now()).await {
        Ok(report) => {
            tracing::info!(
                moved = report.moved,
                deleted = report.deleted,
                skipped = report.skipped_other_installation,
                "swept the stored attachment files that no row names"
            );
        }
        Err(err) => {
            tracing::warn!(error = %err, "the stored attachment files could not be swept at the start");
        }
    }
    let bind = config.bind;
    let oauth_pool = match connect_oauth(&config).await {
        Ok(oauth_pool) => oauth_pool,
        Err(err) => {
            pool.close().await;
            return Err(err.into());
        }
    };
    let mut state = AppState::new(pool.clone(), config);
    state.oauth_db = oauth_pool.clone();
    state.client_metadata = Arc::new(
        oauth::clients::ClientRegistry::new(Arc::new(oauth::fetch::PublicFetcher::new()))
            .with_known(known_clients),
    );
    let sender = match webhooks::Sender::new() {
        Ok(sender) => sender,
        Err(err) => {
            oauth_pool.close().await;
            pool.close().await;
            return Err(err.into());
        }
    };
    let listener = match tokio::net::TcpListener::bind(bind).await {
        Ok(listener) => listener,
        Err(err) => {
            oauth_pool.close().await;
            pool.close().await;
            return Err(err.into());
        }
    };
    tracing::info!(%bind, "taskel-server listening");
    // Sends the webhook deliveries while the server serves. Stopped in the middle of an attempt, it leaves the delivery pending, and
    // the next start sends it again (docs/webhooks.md).
    let deliveries = tokio::spawn(webhooks::run(state.clone(), sender));
    // The peer address of each connection is kept for the OAuth limits, which count a source (milestone M5, review finding 1).
    let served = axum::serve(
        listener,
        build_app(state).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await;
    deliveries.abort();
    oauth_pool.close().await;
    pool.close().await;
    served.map_err(StartupError::from)
}

/// Resolves on Ctrl+C or, on Unix, on SIGTERM.
async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c()
            .await
            .expect("failed to listen for Ctrl+C");
    };
    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("failed to listen for SIGTERM")
            .recv()
            .await;
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {}
        () = terminate => {}
    }
    tracing::info!("shutdown requested, draining connections");
}
