//! Database health check used by `/healthz`.

use std::time::Duration;

use sqlx::PgPool;

/// How long the check waits for the database before it reports the database as down.
const CHECK_TIMEOUT: Duration = Duration::from_secs(2);

/// True when the database answers `SELECT 1` within [`CHECK_TIMEOUT`].
pub async fn database_reachable(pool: &PgPool) -> bool {
    matches!(
        tokio::time::timeout(CHECK_TIMEOUT, ping(pool)).await,
        Ok(Ok(1))
    )
}

async fn ping(pool: &PgPool) -> Result<i32, sqlx::Error> {
    sqlx::query_scalar("SELECT 1").fetch_one(pool).await
}
