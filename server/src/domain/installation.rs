//! The identity of this database's installation (milestone M7 review, `docs/milestones/M7-closing.md`): one random id, written
//! once into the `installation` table. The attachments folder is stamped with it, so a folder that another database uses is never
//! swept by this one (`attachments::sweep_orphans`).

use sqlx::PgPool;
use uuid::Uuid;

use crate::error::AppError;

/// Returns the installation id of the database. The first call writes a new random one; later calls read it back.
pub async fn installation_id(db: &PgPool) -> Result<Uuid, AppError> {
    sqlx::query(
        "INSERT INTO installation (singleton, id) VALUES (true, $1) ON CONFLICT (singleton) DO NOTHING",
    )
    .bind(random_id())
    .execute(db)
    .await?;
    let id = sqlx::query_scalar("SELECT id FROM installation WHERE singleton")
        .fetch_one(db)
        .await?;
    Ok(id)
}

/// A new random id: 128 random bits in the form of a UUID. It names no moment, so it is not time-ordered.
fn random_id() -> Uuid {
    let mut bytes = [0_u8; 16];
    rand::fill(&mut bytes);
    Uuid::from_bytes(bytes)
}

#[cfg(test)]
mod tests {
    use super::random_id;

    #[test]
    fn two_random_ids_differ() {
        assert_ne!(random_id(), random_id());
    }
}
