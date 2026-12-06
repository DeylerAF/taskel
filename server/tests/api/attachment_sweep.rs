//! The sweep of orphan attachment files at the start of the server (milestone M7-A; changed by the M7 review and by its second read;
//! decisions in `docs/milestones/M7-closing.md`). A file moves to `attachments/.orphans/` only when the folder is stamped with this
//! database's installation, the file was last written more than an hour before the sweep, no row names it, and it was written no later
//! than the newest attachment row. A moved file is deleted after thirty days. The first upload stamps the folder
//! (`attachments::claim_storage`); a folder without a stamp is not swept, and a folder stamped by another installation is not swept at
//! all. Nothing a row names is ever touched.

use std::{fs::File, path::Path, time::SystemTime};

use chrono::{DateTime, Duration, Utc};
use sqlx::PgPool;
use taskel_server::{
    AppError,
    domain::attachments::{self, ORPHAN_FILE_AGE, ORPHAN_KEEP, SweepReport},
    seed::demo,
};
use uuid::Uuid;

use crate::common::{config_with, files::DataDir};

const LOCAL: (&str, &str) = ("TASKEL_PUBLIC_URL", "http://localhost:8787");

/// Name of the stamp in the attachments folder.
const STAMP: &str = ".installation";

/// Sets the last write of `path` to `when`.
fn set_time(path: &Path, when: SystemTime) {
    File::options()
        .write(true)
        .open(path)
        .expect("the file opens")
        .set_modified(when)
        .expect("the last write is set");
}

/// Writes `name` into `folder` with its last write at `when`.
fn write_file_at(folder: &Path, name: &str, when: SystemTime) {
    std::fs::create_dir_all(folder).expect("the folder exists");
    let path = folder.join(name);
    std::fs::write(&path, b"stored bytes nobody names").expect("the file is written");
    set_time(&path, when);
}

/// Writes `name` into `folder` with its last write `age` before now.
fn write_file_aged(folder: &Path, name: &str, age: Duration) {
    write_file_at(
        folder,
        name,
        SystemTime::now() - age.to_std().expect("a positive age"),
    );
}

/// Sets the last write of `path` to `age` before now.
fn set_age(path: &Path, age: Duration) {
    set_time(
        path,
        SystemTime::now() - age.to_std().expect("a positive age"),
    );
}

/// The `created_at` of the newest attachment row of the database.
async fn newest_row(pool: &PgPool) -> DateTime<Utc> {
    sqlx::query_scalar("SELECT max(created_at) FROM attachments")
        .fetch_one(pool)
        .await
        .expect("the newest row")
}

#[sqlx::test(migrations = "./migrations")]
async fn the_sweep_moves_only_old_files_that_no_row_names_and_are_not_newer_than_the_newest_row(
    pool: PgPool,
) {
    let data = DataDir::new("sweep");
    let data_dir = Path::new(data.as_str());
    // The demo stores three files through the upload path, which stamps the folder with this database's installation.
    let config = config_with(&[
        LOCAL,
        ("TASKEL_DEMO_PASSWORD", "demo-password-1"),
        ("TASKEL_DATA_DIR", data.as_str()),
    ]);
    demo::run(&pool, &config, Utc::now())
        .await
        .expect("the demo fills the database");
    let named: Vec<String> = sqlx::query_scalar("SELECT storage_key FROM attachments")
        .fetch_all(&pool)
        .await
        .expect("the storage keys");
    assert_eq!(named.len(), 3);
    let newest = newest_row(&pool).await;
    assert!(
        newest < Utc::now() - ORPHAN_FILE_AGE - Duration::hours(1),
        "the demo's newest row is older than the margins of this test: {newest}"
    );

    let folder = attachments::storage_dir(data_dir);
    // Older than an hour and written before the newest row: moved.
    write_file_at(
        &folder,
        "old-orphan",
        SystemTime::from(newest - Duration::days(1)),
    );
    write_file_at(
        &folder,
        "second-old-orphan",
        SystemTime::from(newest - Duration::days(1)),
    );
    // Written after the newest row and older than an hour: a copy of the database holds no row for it, so it stays.
    write_file_at(
        &folder,
        "written-after-the-newest-row",
        SystemTime::from(newest + Duration::minutes(1)),
    );
    // Written in the last hour: stays.
    write_file_aged(&folder, "fresh-orphan", Duration::minutes(5));
    // A named file that is old is kept: the row decides, not the age.
    let named_old = &named[0];
    write_file_aged(&folder, named_old, ORPHAN_FILE_AGE + Duration::hours(3));

    let report = attachments::sweep_orphans(&pool, data_dir, Utc::now())
        .await
        .expect("the sweep runs");
    assert_eq!(
        report,
        SweepReport {
            moved: 2,
            deleted: 0,
            skipped_other_installation: false
        },
        "the two old orphans are moved, and nothing is deleted yet"
    );

    let orphans = folder.join(".orphans");
    assert!(!folder.join("old-orphan").exists());
    assert!(!folder.join("second-old-orphan").exists());
    assert!(
        orphans.join("old-orphan").exists(),
        "the old orphan is kept in .orphans"
    );
    assert!(orphans.join("second-old-orphan").exists());
    assert!(
        folder.join("written-after-the-newest-row").exists(),
        "a file written after the newest row stays, though it is older than an hour"
    );
    assert!(
        folder.join("fresh-orphan").exists(),
        "a file of the last hour stays"
    );
    for key in &named {
        assert!(
            folder.join(key).exists(),
            "a file that a row names stays: {key}"
        );
    }

    let again = attachments::sweep_orphans(&pool, data_dir, Utc::now())
        .await
        .expect("the sweep runs again");
    assert_eq!(
        again,
        SweepReport::default(),
        "the second sweep finds nothing"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_missing_folder_is_no_error_and_a_database_without_rows_moves_nothing(pool: PgPool) {
    let data = DataDir::new("sweep-empty");
    let data_dir = Path::new(data.as_str());
    let first = attachments::sweep_orphans(&pool, data_dir, Utc::now())
        .await
        .expect("a missing folder is no error");
    assert_eq!(
        first,
        SweepReport::default(),
        "nothing to sweep in a folder that does not exist"
    );

    // The first upload stamps the folder (`claim_storage` is the call an upload makes). Then an old file still moves nothing: this
    // database has no attachment row that the file could be older than.
    attachments::claim_storage(&pool, data_dir)
        .await
        .expect("the folder is claimed");
    let folder = attachments::storage_dir(data_dir);
    write_file_aged(&folder, "stale", ORPHAN_FILE_AGE + Duration::minutes(10));
    let report = attachments::sweep_orphans(&pool, data_dir, Utc::now())
        .await
        .expect("the sweep runs");
    assert_eq!(
        report,
        SweepReport::default(),
        "a database without an attachment row moves nothing"
    );
    assert!(folder.join("stale").exists(), "the file stays where it is");
}

#[sqlx::test(migrations = "./migrations")]
async fn a_moved_orphan_is_deleted_only_after_its_thirty_days(pool: PgPool) {
    let data = DataDir::new("sweep-kept");
    let data_dir = Path::new(data.as_str());
    attachments::claim_storage(&pool, data_dir)
        .await
        .expect("the folder is claimed");
    let kept = attachments::storage_dir(data_dir).join(".orphans");
    write_file_aged(&kept, "kept-29-days", ORPHAN_KEEP - Duration::days(1));
    write_file_aged(&kept, "kept-31-days", ORPHAN_KEEP + Duration::days(1));

    let report = attachments::sweep_orphans(&pool, data_dir, Utc::now())
        .await
        .expect("the sweep runs");
    assert_eq!(report.deleted, 1, "only the file kept for thirty days goes");
    assert_eq!(report.moved, 0);
    assert!(kept.join("kept-29-days").exists());
    assert!(!kept.join("kept-31-days").exists());
}

#[sqlx::test(migrations = "./migrations")]
async fn a_folder_stamped_by_another_installation_is_not_swept(pool: PgPool) {
    let data = DataDir::new("sweep-foreign");
    let data_dir = Path::new(data.as_str());
    let folder = attachments::storage_dir(data_dir);
    // Another database (another installation) owns this folder: its stamp is not ours.
    let foreign = "0196f1e2-0000-7000-8000-000000000001";
    std::fs::create_dir_all(&folder).expect("the folder exists");
    std::fs::write(folder.join(STAMP), foreign).expect("the stamp is written");
    write_file_aged(
        &folder,
        "live-for-the-other-database",
        ORPHAN_FILE_AGE + Duration::hours(2),
    );

    let report = attachments::sweep_orphans(&pool, data_dir, Utc::now())
        .await
        .expect("the sweep runs");
    assert_eq!(
        report,
        SweepReport {
            moved: 0,
            deleted: 0,
            skipped_other_installation: true
        }
    );
    assert!(
        folder.join("live-for-the-other-database").exists(),
        "a file of the other installation stays where it is"
    );
    assert_eq!(
        std::fs::read_to_string(folder.join(STAMP)).expect("the stamp"),
        foreign,
        "the stamp of the other installation is not replaced"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn an_unstamped_folder_is_not_swept_and_the_first_claim_stamps_it(pool: PgPool) {
    // M7 review, second read: nothing says whose a folder is until its first upload stamps it, so the sweep does not run on it. A
    // folder stamped by the first claim belongs to this database, and its stamp is never moved.
    let data = DataDir::new("sweep-stamp");
    let data_dir = Path::new(data.as_str());
    let folder = attachments::storage_dir(data_dir);
    write_file_aged(
        &folder,
        "old-but-unstamped",
        ORPHAN_FILE_AGE + Duration::hours(3),
    );
    let report = attachments::sweep_orphans(&pool, data_dir, Utc::now())
        .await
        .expect("the sweep runs");
    assert_eq!(
        report,
        SweepReport::default(),
        "an unstamped folder is not swept"
    );
    assert!(folder.join("old-but-unstamped").exists());
    assert!(!folder.join(STAMP).exists(), "the sweep writes no stamp");

    attachments::claim_storage(&pool, data_dir)
        .await
        .expect("the first claim stamps the folder");
    let id: Uuid = sqlx::query_scalar("SELECT id FROM installation")
        .fetch_one(&pool)
        .await
        .expect("the installation of the database");
    assert_eq!(
        std::fs::read_to_string(folder.join(STAMP)).expect("the stamp exists"),
        id.to_string(),
        "the folder is stamped with the installation of this database"
    );
    assert!(
        !folder.join(format!(".installation.{id}.tmp")).exists(),
        "the temporary name of the stamp is renamed away"
    );
    attachments::claim_storage(&pool, data_dir)
        .await
        .expect("a second claim finds the folder its own");

    // The stamp is old enough to be a candidate for the move, and it is still not moved: it is no storage key.
    set_age(&folder.join(STAMP), ORPHAN_FILE_AGE + Duration::hours(3));
    let report = attachments::sweep_orphans(&pool, data_dir, Utc::now())
        .await
        .expect("the sweep runs again");
    assert_eq!(report, SweepReport::default());
    assert!(folder.join(STAMP).exists(), "the stamp stays in the folder");
}

#[sqlx::test(migrations = "./migrations")]
async fn a_claim_of_a_folder_stamped_by_another_installation_is_refused_and_keeps_its_stamp(
    pool: PgPool,
) {
    let data = DataDir::new("claim-foreign");
    let data_dir = Path::new(data.as_str());
    let folder = attachments::storage_dir(data_dir);
    let foreign = "0196f1e2-0000-7000-8000-000000000002";
    std::fs::create_dir_all(&folder).expect("the folder exists");
    std::fs::write(folder.join(STAMP), foreign).expect("the stamp is written");

    let refused = attachments::claim_storage(&pool, data_dir).await;
    assert!(
        matches!(refused, Err(AppError::Internal(_))),
        "a foreign folder refuses the claim: {refused:?}"
    );
    assert_eq!(
        std::fs::read_to_string(folder.join(STAMP)).expect("the stamp"),
        foreign,
        "the stamp of the other installation is not replaced"
    );
}
