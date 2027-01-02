//! Attachments of a ticket (milestone M3, rules: Attachments). A file goes to a ticket, on the ticket itself or on one of its
//! messages, and is kept under `TASKEL_DATA_DIR/attachments/` with a random storage key. A client sees the attachments that hang on
//! the ticket itself and on its public sent messages. An attachment of a draft or of an internal note never reaches a client:
//! not in a detail, not in a download, not in the answer of an upload. The type of a file is decided from its bytes
//! (`file_check`), never from its name or its Content-Type.

use std::{
    path::{Path, PathBuf},
    time::SystemTime,
};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{AssertSqlSafe, PgConnection, PgPool};
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    actor::Actor,
    domain::{
        access::{self, Permission},
        activity::{self, Entry, logged_text},
        common::UserKind,
        file_check::{self, FileKind},
        installation,
        tickets::{self, CurrentTicket, key_of},
    },
    error::AppError,
};

/// Largest file in bytes: 10 MiB, as the CHECK on `attachments.size_bytes` says.
pub const MAX_FILE_BYTES: usize = 10 * 1024 * 1024;

/// Most files a ticket holds, the files of its drafts included.
pub const MAX_PER_TICKET: i64 = 20;

/// Most stored bytes that the files of one client may take, over all its tickets (milestone M3, security review): 1 GiB. A
/// client user's upload that would pass it is refused. Staff uploads are not counted against this cap.
pub const MAX_STORED_BYTES_PER_CLIENT: i64 = 1024 * 1024 * 1024;

/// An attachment as staff see it. `message_id` is empty for an attachment that hangs on the ticket itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, sqlx::FromRow)]
#[ts(export)]
pub struct AttachmentDto {
    pub id: Uuid,
    pub message_id: Option<Uuid>,
    pub file_name: String,
    pub content_type: String,
    pub size_bytes: i64,
    pub uploaded_by_name: Option<String>,
    pub created_at: DateTime<Utc>,
}

/// An attachment as a client sees it. It names no staff member.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, sqlx::FromRow)]
#[ts(export)]
pub struct ClientAttachmentDto {
    pub id: Uuid,
    pub message_id: Option<Uuid>,
    pub file_name: String,
    pub content_type: String,
    pub size_bytes: i64,
    pub created_at: DateTime<Utc>,
}

/// What `POST /tickets/{key}/attachments` answers: the new attachment as the caller may see it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(untagged)]
#[ts(export)]
pub enum AttachmentAnswer {
    Staff(AttachmentDto),
    Client(ClientAttachmentDto),
}

/// A file of an upload as the request named it, before any check. `file_name` is the name the client sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadedFile {
    pub file_name: String,
    pub bytes: Vec<u8>,
}

/// A stored file that the caller may download: its name and media type as stored, and its bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Download {
    pub file_name: String,
    pub content_type: String,
    pub bytes: Vec<u8>,
}

/// An attachment row to insert. The caller has checked the file and the ticket and has stored the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewAttachment {
    pub id: Uuid,
    pub ticket_id: Uuid,
    pub message_id: Option<Uuid>,
    pub uploader_id: Option<Uuid>,
    pub file_name: String,
    pub content_type: String,
    pub size_bytes: i64,
    pub storage_key: String,
    pub created_at: DateTime<Utc>,
}

/// Every attachment of a ticket, for staff: the ones of drafts and internal notes included, oldest first.
pub async fn for_staff(
    conn: &mut PgConnection,
    ticket_id: Uuid,
) -> Result<Vec<AttachmentDto>, AppError> {
    Ok(sqlx::query_as::<_, AttachmentDto>(
        "SELECT a.id, a.message_id, a.file_name, a.content_type, a.size_bytes, u.name AS uploaded_by_name, a.created_at \
         FROM attachments a LEFT JOIN users u ON u.id = a.uploader_id \
         WHERE a.ticket_id = $1 \
         ORDER BY a.created_at, a.id",
    )
    .bind(ticket_id)
    .fetch_all(conn)
    .await?)
}

/// The attachments of a ticket that a client may see: those on the ticket itself, and those on a public sent message of the
/// ticket. A draft's or an internal note's attachment is left out by the query, not by the caller.
pub async fn for_client(
    conn: &mut PgConnection,
    ticket_id: Uuid,
) -> Result<Vec<ClientAttachmentDto>, AppError> {
    Ok(sqlx::query_as::<_, ClientAttachmentDto>(
        "SELECT a.id, a.message_id, a.file_name, a.content_type, a.size_bytes, a.created_at \
         FROM attachments a \
         WHERE a.ticket_id = $1 \
           AND (a.message_id IS NULL OR EXISTS (SELECT 1 FROM ticket_messages m \
                WHERE m.id = a.message_id AND m.ticket_id = a.ticket_id \
                  AND m.state = 'sent' AND m.visibility = 'public')) \
         ORDER BY a.created_at, a.id",
    )
    .bind(ticket_id)
    .fetch_all(conn)
    .await?)
}

/// The folder of the stored files: `attachments/` under the data directory.
pub fn storage_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("attachments")
}

/// A new storage key: 256 random bits, URL-safe. The stored name is built from it and never from the client's text.
pub fn new_storage_key() -> String {
    let mut bytes = [0_u8; 32];
    rand::fill(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Stores `bytes` as the new file `storage_key` under the data directory and returns its path. An existing file is never
/// overwritten, and the file is readable by its owner only.
pub async fn store(
    data_dir: &Path,
    storage_key: &str,
    bytes: Vec<u8>,
) -> Result<PathBuf, AppError> {
    let dir = storage_dir(data_dir);
    let path = dir.join(storage_key);
    let target = path.clone();
    blocking(move || write_new(&dir, &target, &bytes)).await?;
    Ok(path)
}

/// Writes a new file and removes it again when the write fails, so a failed upload leaves no partial file behind.
fn write_new(dir: &Path, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;

    std::fs::create_dir_all(dir)?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    if written.is_err() {
        let _ = std::fs::remove_file(path);
    }
    written
}

/// Reads a stored file. A file the row names but the disk does not have is an internal error.
async fn read_stored(data_dir: &Path, storage_key: &str) -> Result<Vec<u8>, AppError> {
    let path = storage_dir(data_dir).join(storage_key);
    blocking(move || std::fs::read(path)).await
}

/// Removes the stored files of `storage_keys`. It is best effort: the rows that named the files are gone already, so a file
/// that is missing is fine and any other failure is only logged.
pub async fn remove_stored(data_dir: &Path, storage_keys: &[String]) {
    if storage_keys.is_empty() {
        return;
    }
    let paths: Vec<PathBuf> = storage_keys
        .iter()
        .map(|key| storage_dir(data_dir).join(key))
        .collect();
    let removed = tokio::task::spawn_blocking(move || {
        for path in paths {
            if let Err(err) = std::fs::remove_file(&path)
                && err.kind() != std::io::ErrorKind::NotFound
            {
                tracing::warn!(error = %err, "could not remove a stored attachment");
            }
        }
    })
    .await;
    if let Err(err) = removed {
        tracing::warn!(error = %err, "the removal of stored attachments did not finish");
    }
}

/// How old a stored file must be, at the sweep, before no row naming it lets the sweep move it (milestone M7-A). A crash between
/// storing a file and committing its row leaves such a file behind. An upload writes its row long before this span passes.
pub const ORPHAN_FILE_AGE: Duration = Duration::hours(1);

/// How long a moved orphan stays in `attachments/.orphans/` before the sweep deletes it (milestone M7 review). The move keeps the
/// file for this span, in case a restore or another folder was the reason it had no row.
pub const ORPHAN_KEEP: Duration = Duration::days(30);

/// The folder below `attachments/` that holds the moved orphans.
const ORPHANS_DIR: &str = ".orphans";

/// The stamp of the folder: the installation id of the database that owns it (milestone M7 review). The first upload that stores a file
/// writes it (`claim_storage`); a folder without one is never swept.
const STAMP_FILE: &str = ".installation";

/// The start of the temporary name the stamp is written under: `.installation.<stamp>.tmp`. The stamp is written there in full and
/// renamed into place, so a crash never leaves a part of a stamp. The name starts with a dot, so the sweep never moves it.
const STAMP_TEMP_PREFIX: &str = ".installation";

/// What one sweep did (milestone M7 review): the orphan files it moved to `attachments/.orphans/`, the moved files it deleted after
/// `ORPHAN_KEEP`, and whether the folder is stamped with another installation, which skips the sweep.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SweepReport {
    pub moved: usize,
    pub deleted: usize,
    pub skipped_other_installation: bool,
}

/// Moves the stored files that no attachment row names into `attachments/.orphans/` (milestone M7-A; changed by the M7 review and by
/// its second read). A file moves only when all of these hold: the folder is stamped with this database's installation; the file was
/// last written more than `ORPHAN_FILE_AGE` before `now`; no row names it; and it was last written no later than this database's newest
/// attachment row. The last condition keeps a copy of the database from moving the files that were written after its dump, because
/// they are newer than any row the copy holds. A folder without a stamp waits for its first upload, and a folder stamped by another
/// installation is not swept at all. A database without any attachment row moves nothing. The moved files that are older than
/// `ORPHAN_KEEP` are deleted. Every name is logged. A file that cannot be listed, moved or deleted is logged and skipped, so one bad
/// entry never stops the sweep. `serve` runs it once at the start.
pub async fn sweep_orphans(
    db: &PgPool,
    data_dir: &Path,
    now: DateTime<Utc>,
) -> Result<SweepReport, AppError> {
    let id = installation::installation_id(db).await?;
    let dir = storage_dir(data_dir);
    let read = dir.clone();
    match blocking(move || read_stamp(&read)).await? {
        None => {
            tracing::info!(
                folder = %dir.display(),
                "the attachments folder has no stamp yet: it is swept after its first upload"
            );
            return Ok(SweepReport::default());
        }
        Some(stamp) if stamp != id.to_string() => {
            tracing::warn!(
                folder = %dir.display(),
                "the attachments folder is stamped with another installation: the sweep is skipped"
            );
            return Ok(SweepReport {
                skipped_other_installation: true,
                ..SweepReport::default()
            });
        }
        Some(_) => {}
    }
    let orphans_dir = dir.join(ORPHANS_DIR);
    let kept_cutoff = now - ORPHAN_KEEP;
    let kept = orphans_dir.clone();
    let deleted = blocking(move || delete_kept(&kept, kept_cutoff)).await?;

    let newest: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT max(created_at) FROM attachments")
            .fetch_one(db)
            .await?;
    let Some(newest) = newest else {
        tracing::info!("this database has no attachment row yet: no stored file is moved");
        return Ok(SweepReport {
            moved: 0,
            deleted,
            skipped_other_installation: false,
        });
    };
    let cutoff = now - ORPHAN_FILE_AGE;
    let old = blocking(move || old_files(&dir, cutoff)).await?;
    let candidates: Vec<(String, PathBuf)> = old
        .into_iter()
        .filter(|(_, _, written)| *written <= newest)
        .map(|(name, path, _)| (name, path))
        .collect();
    if candidates.is_empty() {
        return Ok(SweepReport {
            moved: 0,
            deleted,
            skipped_other_installation: false,
        });
    }
    let keys: Vec<String> = candidates.iter().map(|(name, _)| name.clone()).collect();
    let named: Vec<String> =
        sqlx::query_scalar("SELECT storage_key FROM attachments WHERE storage_key = ANY($1)")
            .bind(&keys)
            .fetch_all(db)
            .await?;
    let orphans: Vec<(String, PathBuf)> = candidates
        .into_iter()
        .filter(|(name, _)| !named.contains(name))
        .collect();
    let moved = blocking(move || Ok(move_orphans(&orphans_dir, &orphans, now))).await?;
    Ok(SweepReport {
        moved,
        deleted,
        skipped_other_installation: false,
    })
}

/// Makes the attachments folder this database's before a file is stored in it (milestone M7 review, second read): the first upload
/// writes the folder's stamp, and a folder stamped by another installation refuses the file, because that installation's sweep would
/// move a file that names none of its rows. The stamp is written once. The checks of an upload run before this, so a refused target or
/// a refused file writes neither a file nor a stamp; a refusal after it can leave the stamp, which is no stored file.
pub async fn claim_storage(db: &PgPool, data_dir: &Path) -> Result<(), AppError> {
    let id = installation::installation_id(db).await?;
    let dir = storage_dir(data_dir);
    let folder = dir.clone();
    let stamp = id.to_string();
    if blocking(move || claim_folder(&dir, &stamp)).await? {
        return Ok(());
    }
    tracing::error!(
        folder = %folder.display(),
        "an upload was refused: the attachments folder is stamped with another installation"
    );
    Err(AppError::Internal(
        "the attachments folder belongs to another installation".to_owned(),
    ))
}

/// The stamp of the folder, trimmed, or `None` when it has none (a folder that does not exist has none either).
fn read_stamp(dir: &Path) -> std::io::Result<Option<String>> {
    match std::fs::read_to_string(dir.join(STAMP_FILE)) {
        Ok(text) => Ok(Some(text.trim().to_owned())),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

/// Writes the stamp of the folder when it has none, and tells whether the folder is `stamp`'s: true when its stamp is `stamp`, already or
/// written now. The stamp is written under a temporary name and renamed into place, so a crash never leaves a part of it, and it is read
/// back, so a stamp another installation wrote at the same moment is seen as theirs.
fn claim_folder(dir: &Path, stamp: &str) -> std::io::Result<bool> {
    use std::io::Write;

    if let Some(current) = read_stamp(dir)? {
        return Ok(current == stamp);
    }
    std::fs::create_dir_all(dir)?;
    let temp = dir.join(format!("{STAMP_TEMP_PREFIX}.{stamp}.tmp"));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temp)?;
    file.write_all(stamp.as_bytes())?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&temp, dir.join(STAMP_FILE))?;
    Ok(read_stamp(dir)?.as_deref() == Some(stamp))
}

/// Deletes the moved orphans of `dir` whose last write, the move, is before `cutoff`, and returns how many it deleted. Each name is
/// logged. A folder that does not exist holds none.
fn delete_kept(dir: &Path, cutoff: DateTime<Utc>) -> std::io::Result<usize> {
    let mut deleted = 0;
    for (name, path, _) in old_files(dir, cutoff)? {
        match std::fs::remove_file(&path) {
            Ok(()) => {
                deleted += 1;
                tracing::info!(file = %name, "deleted an orphan attachment file after its 30 days");
            }
            Err(err) => {
                tracing::warn!(error = %err, file = %name, "a kept orphan attachment file could not be deleted");
            }
        }
    }
    Ok(deleted)
}

/// Moves each orphan into `dir` under its own name, and takes the move as the file's last write, so that `ORPHAN_KEEP` counts from the
/// move. A name that is taken there gets the moment of the move as a suffix, so no file is replaced. Each move is logged with its name,
/// and a failed move is logged and skipped. Returns how many files moved.
fn move_orphans(dir: &Path, orphans: &[(String, PathBuf)], now: DateTime<Utc>) -> usize {
    if let Err(err) = std::fs::create_dir_all(dir) {
        tracing::warn!(error = %err, "the folder of the moved orphans could not be created");
        return 0;
    }
    let mut moved = 0;
    for (name, path) in orphans {
        let mut target = dir.join(name);
        if target.exists() {
            target = dir.join(format!("{name}-{}", now.timestamp_millis()));
        }
        match std::fs::rename(path, &target) {
            Ok(()) => {
                moved += 1;
                tracing::warn!(
                    file = %name,
                    "moved an attachment file that no row names to attachments/.orphans"
                );
                let stamped = std::fs::OpenOptions::new()
                    .write(true)
                    .open(&target)
                    .and_then(|file| file.set_modified(SystemTime::from(now)));
                if let Err(err) = stamped {
                    tracing::warn!(error = %err, file = %name, "a moved orphan could not be stamped with its move");
                }
            }
            Err(err) => {
                tracing::warn!(error = %err, file = %name, "an orphan attachment file could not be moved");
            }
        }
    }
    moved
}

/// The regular files of `dir` whose last write is before `cutoff`, with their names and their last writes. A folder that does not exist
/// yet holds none. A symbolic link is not a regular file, so the sweep never follows one out of the folder. A name that starts with a
/// dot is the stamp or another entry of the folder, never a storage key (those are URL-safe base64, which has no dot), so it is left
/// alone.
fn old_files(
    dir: &Path,
    cutoff: DateTime<Utc>,
) -> std::io::Result<Vec<(String, PathBuf, DateTime<Utc>)>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let mut found = Vec::new();
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(err) => {
                tracing::warn!(error = %err, "an entry of the attachments folder could not be read");
                continue;
            }
        };
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        let Ok(modified) = metadata.modified() else {
            continue;
        };
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let written = DateTime::<Utc>::from(modified);
        if metadata.is_file() && written < cutoff {
            found.push((name, entry.path(), written));
        }
    }
    Ok(found)
}

/// Runs a blocking file operation off the async runtime and turns its failure into an internal error.
async fn blocking<T, F>(work: F) -> Result<T, AppError>
where
    F: FnOnce() -> std::io::Result<T> + Send + 'static,
    T: Send + 'static,
{
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|err| AppError::Internal(format!("file task failed: {err}")))?
        .map_err(|err| AppError::Internal(format!("file operation failed: {err}")))
}

/// Inserts an attachment row. The caller checks the file and the ticket, and stores the file first.
pub async fn insert(conn: &mut PgConnection, new: &NewAttachment) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO attachments (id, ticket_id, message_id, uploader_id, file_name, content_type, size_bytes, storage_key, \
                                  created_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(new.id)
    .bind(new.ticket_id)
    .bind(new.message_id)
    .bind(new.uploader_id)
    .bind(&new.file_name)
    .bind(&new.content_type)
    .bind(new.size_bytes)
    .bind(&new.storage_key)
    .bind(new.created_at)
    .execute(conn)
    .await?;
    Ok(())
}

/// The answer row of one attachment, with the uploader's name for staff.
#[derive(sqlx::FromRow)]
struct AnswerRow {
    id: Uuid,
    message_id: Option<Uuid>,
    file_name: String,
    content_type: String,
    size_bytes: i64,
    uploaded_by_name: Option<String>,
    created_at: DateTime<Utc>,
}

/// The attachment `id` as the caller may see it: the staff shape for staff, the client shape (no uploader) for a client.
async fn answer(
    conn: &mut PgConnection,
    actor: &Actor,
    id: Uuid,
) -> Result<AttachmentAnswer, AppError> {
    let row = sqlx::query_as::<_, AnswerRow>(
        "SELECT a.id, a.message_id, a.file_name, a.content_type, a.size_bytes, u.name AS uploaded_by_name, a.created_at \
         FROM attachments a LEFT JOIN users u ON u.id = a.uploader_id \
         WHERE a.id = $1",
    )
    .bind(id)
    .fetch_one(conn)
    .await?;
    Ok(match actor.kind {
        UserKind::Staff => AttachmentAnswer::Staff(AttachmentDto {
            id: row.id,
            message_id: row.message_id,
            file_name: row.file_name,
            content_type: row.content_type,
            size_bytes: row.size_bytes,
            uploaded_by_name: row.uploaded_by_name,
            created_at: row.created_at,
        }),
        UserKind::Client => AttachmentAnswer::Client(ClientAttachmentDto {
            id: row.id,
            message_id: row.message_id,
            file_name: row.file_name,
            content_type: row.content_type,
            size_bytes: row.size_bytes,
            created_at: row.created_at,
        }),
    })
}

/// Checks what an upload needs before its file is read (milestone M4-0S, item 4): the ticket is visible to the caller
/// (`not_found`); a person of the team works tickets (`forbidden`); a client does not add to a closed or rejected ticket (`conflict`); the ticket holds fewer files than its cap
/// (`conflict`); and a client's stored files are not already at its byte cap, which every file would pass (`conflict`). The
/// file itself is checked by [`upload`], after it is read. The checks write nothing.
pub async fn ensure_upload_target(
    db: &PgPool,
    actor: &Actor,
    raw_key: &str,
) -> Result<(), AppError> {
    let mut tx = db.begin().await?;
    let ticket = tickets::lock_visible(&mut tx, actor, raw_key).await?;
    if actor.kind == UserKind::Staff {
        actor.require(Permission::TicketsWork)?;
    }
    if actor.kind == UserKind::Client && ticket.status.is_closed() {
        return Err(AppError::Conflict(
            "This ticket is closed, so it takes no new files.".to_owned(),
        ));
    }
    let held: i64 = sqlx::query_scalar("SELECT count(*) FROM attachments WHERE ticket_id = $1")
        .bind(ticket.id)
        .fetch_one(&mut *tx)
        .await?;
    if held >= MAX_PER_TICKET {
        return Err(AppError::Conflict(format!(
            "This ticket already has {MAX_PER_TICKET} files, the most it can hold."
        )));
    }
    if actor.kind == UserKind::Client {
        // A file has at least one byte, so a client that is at the cap cannot add any.
        ensure_client_room(&mut tx, ticket.client_id, 1).await?;
    }
    tx.rollback().await?;
    Ok(())
}

/// Uploads a file to the ticket `raw_key` (`POST /tickets/{key}/attachments`). A client user may upload, and whoever works tickets; a file
/// that the client sees also needs the permission to reply to clients. `message_id`, when
/// given, hangs the file on a message of the ticket: a client may use only its own public sent messages, staff any message of
/// the ticket. The checks run in the order of the ticket rules: the ticket is visible (`not_found`); the message is one the caller
/// may use (`not_found`, or `forbidden` for another person's message); a client user's closed ticket takes no file (`conflict`);
/// the ticket holds fewer files than its cap (`conflict`); a client's stored bytes leave room for the file (`conflict`, security
/// review); the file is there and is checked (`validation` for no file, an empty file or a type that is not accepted,
/// `payload_too_large` over 10 MiB). The file is stored before its row is written, and removed again when a check or the commit
/// fails. A file that clients can see moves the ticket's `updated_at`. The folder must be this database's before the file is stored:
/// the first upload stamps an unstamped folder, and a folder stamped by another installation refuses the upload (`internal`, logged;
/// `claim_storage`).
///
/// Milestone M6-0S, item 2: no transaction and no row lock is open while the file is written. The checks that need the database
/// run first in a short transaction that writes nothing; then the file is stored; then a second transaction takes the row lock
/// again, repeats the checks with the file's real size and writes the row. A refused upload therefore never writes a file, and an
/// accepted one holds a pooled connection only for the checks and for its row.
pub async fn upload(
    db: &PgPool,
    data_dir: &Path,
    actor: &Actor,
    raw_key: &str,
    message_id: Option<Uuid>,
    file: Option<UploadedFile>,
    now: DateTime<Utc>,
) -> Result<AttachmentAnswer, AppError> {
    ensure_upload_checks(db, actor, raw_key, message_id).await?;
    let file = file.ok_or_else(|| AppError::field("file", "Choose a file to upload."))?;
    let kind = check_file(&file)?;
    let pending = PendingUpload {
        id: Uuid::now_v7(),
        message_id,
        file_name: file_check::clean_file_name(&file.file_name, kind),
        content_type: kind.content_type().to_owned(),
        size_bytes: i64::try_from(file.bytes.len()).unwrap_or(i64::MAX),
        storage_key: new_storage_key(),
    };
    // The first file that this database stores stamps the folder with its installation (milestone M7 review, second read); a folder of
    // another installation refuses the file before it is written.
    claim_storage(db, data_dir).await?;
    store(data_dir, &pending.storage_key, file.bytes).await?;
    let outcome = record_upload(db, actor, raw_key, &pending, now).await;
    if outcome.is_err() {
        remove_stored(data_dir, std::slice::from_ref(&pending.storage_key)).await;
    }
    outcome
}

/// A file that is checked and stored, waiting for its row (milestone M6-0S, item 2). The ticket is not known until the row is
/// written, so it is not here.
struct PendingUpload {
    id: Uuid,
    message_id: Option<Uuid>,
    file_name: String,
    content_type: String,
    size_bytes: i64,
    storage_key: String,
}

/// The checks of an upload that need the database and no file (milestone M6-0S, item 2): the ticket is visible, the message is one
/// the caller may use, and the ticket takes files. The transaction writes nothing and is rolled back, so it holds the ticket's row
/// lock only for these checks. A client's byte cap is checked with one byte, the least a file can be; the exact size is checked
/// again by [`record_upload`].
async fn ensure_upload_checks(
    db: &PgPool,
    actor: &Actor,
    raw_key: &str,
    message_id: Option<Uuid>,
) -> Result<(), AppError> {
    let mut tx = db.begin().await?;
    let ticket = tickets::lock_visible(&mut tx, actor, raw_key).await?;
    check_upload_target(&mut tx, actor, &ticket, message_id, 1).await?;
    tx.rollback().await?;
    Ok(())
}

/// The checks of an upload to a locked ticket (milestone M6-0S, item 2): the message, a client's closed ticket, the count of files
/// and a client's byte cap for `size` bytes. Returns whether clients see the file, which the message decides.
async fn check_upload_target(
    conn: &mut PgConnection,
    actor: &Actor,
    ticket: &CurrentTicket,
    message_id: Option<Uuid>,
    size: i64,
) -> Result<bool, AppError> {
    let client_visible = match message_id {
        Some(message) => message_target(&mut *conn, actor, ticket.id, message).await?,
        None => true,
    };
    if actor.kind == UserKind::Staff {
        actor.require(Permission::TicketsWork)?;
        // A file that the client sees is part of what the team answers.
        if client_visible {
            actor.require(Permission::TicketsReply)?;
        }
    }
    if actor.kind == UserKind::Client && ticket.status.is_closed() {
        return Err(AppError::Conflict(
            "This ticket is closed, so it takes no new files.".to_owned(),
        ));
    }
    let held: i64 = sqlx::query_scalar("SELECT count(*) FROM attachments WHERE ticket_id = $1")
        .bind(ticket.id)
        .fetch_one(&mut *conn)
        .await?;
    if held >= MAX_PER_TICKET {
        return Err(AppError::Conflict(format!(
            "This ticket already has {MAX_PER_TICKET} files, the most it can hold."
        )));
    }
    if actor.kind == UserKind::Client {
        ensure_client_room(&mut *conn, ticket.client_id, size).await?;
    }
    Ok(client_visible)
}

/// Checks the message an upload hangs on and returns whether the file is then visible to clients. A message of another ticket,
/// or one a client may not see (a draft, an internal note), is `not_found`. A client may hang a file only on its own public
/// message (`forbidden` for another person's); staff may use any message of the ticket.
async fn message_target(
    conn: &mut PgConnection,
    actor: &Actor,
    ticket_id: Uuid,
    message_id: Uuid,
) -> Result<bool, AppError> {
    let message: Option<(Option<Uuid>, bool)> = sqlx::query_as(
        "SELECT author_id, (visibility = 'public' AND state = 'sent') AS public_sent \
         FROM ticket_messages WHERE id = $1 AND ticket_id = $2",
    )
    .bind(message_id)
    .bind(ticket_id)
    .fetch_optional(&mut *conn)
    .await?;
    let (author, public_sent) = message.ok_or(AppError::NotFound)?;
    if actor.kind == UserKind::Staff {
        return Ok(public_sent);
    }
    if !public_sent {
        return Err(AppError::NotFound);
    }
    if author != Some(actor.user_id) {
        return Err(AppError::Forbidden);
    }
    Ok(true)
}

/// Refuses a file of a client user that would take its client past `MAX_STORED_BYTES_PER_CLIENT`. The client row is locked until
/// the end of the transaction, so two uploads of one client cannot both pass the sum.
async fn ensure_client_room(
    conn: &mut PgConnection,
    client_id: Uuid,
    size: i64,
) -> Result<(), AppError> {
    sqlx::query("SELECT 1 FROM clients WHERE id = $1 FOR NO KEY UPDATE")
        .bind(client_id)
        .fetch_optional(&mut *conn)
        .await?;
    let held: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(a.size_bytes), 0)::bigint FROM attachments a JOIN tickets t ON t.id = a.ticket_id \
         WHERE t.client_id = $1",
    )
    .bind(client_id)
    .fetch_one(&mut *conn)
    .await?;
    if held.saturating_add(size) > MAX_STORED_BYTES_PER_CLIENT {
        return Err(AppError::Conflict(
            "This client has used the file space it may keep, so this file cannot be added. Ask the team to free some space."
                .to_owned(),
        ));
    }
    Ok(())
}

/// The kind of an upload. An empty file, a file over the limit and a type that is not accepted are refused.
fn check_file(file: &UploadedFile) -> Result<FileKind, AppError> {
    if file.bytes.len() > MAX_FILE_BYTES {
        return Err(AppError::PayloadTooLarge);
    }
    if file.bytes.is_empty() {
        return Err(AppError::field("file", "The file is empty."));
    }
    file_check::detect(&file.bytes).ok_or_else(|| {
        AppError::field(
            "file",
            "Use a PNG, JPEG, GIF, WebP, PDF or plain text file.",
        )
    })
}

/// Writes the row of an upload in one transaction (milestone M6-0S, item 2): the ticket is locked, the checks of
/// [`check_upload_target`] run again with the file's real size, the row is inserted, a file that clients can see moves the ticket's
/// `updated_at`, the activity is recorded and the transaction commits.
async fn record_upload(
    db: &PgPool,
    actor: &Actor,
    raw_key: &str,
    pending: &PendingUpload,
    now: DateTime<Utc>,
) -> Result<AttachmentAnswer, AppError> {
    let mut tx = db.begin().await?;
    let ticket = tickets::lock_visible(&mut tx, actor, raw_key).await?;
    let client_visible = check_upload_target(
        &mut tx,
        actor,
        &ticket,
        pending.message_id,
        pending.size_bytes,
    )
    .await?;
    let new = NewAttachment {
        id: pending.id,
        ticket_id: ticket.id,
        message_id: pending.message_id,
        uploader_id: Some(actor.user_id),
        file_name: pending.file_name.clone(),
        content_type: pending.content_type.clone(),
        size_bytes: pending.size_bytes,
        storage_key: pending.storage_key.clone(),
        created_at: now,
    };
    insert(&mut tx, &new).await?;
    if client_visible {
        sqlx::query("UPDATE tickets SET updated_at = $2 WHERE id = $1")
            .bind(ticket.id)
            .bind(now)
            .execute(&mut *tx)
            .await?;
    }
    activity::record(
        &mut tx,
        Entry {
            actor_id: Some(actor.user_id),
            via: actor.via,
            client_label: actor.client_label.as_deref(),
            entity_type: "ticket",
            entity_id: Some(ticket.id),
            action: "ticket.attachment_added",
            data: json!({
                "key": key_of(ticket.number),
                "attachment_id": new.id,
                "file_name": logged_text(&new.file_name),
                "message_id": new.message_id,
            }),
        },
        now,
    )
    .await?;
    let answer = answer(&mut tx, actor, new.id).await?;
    tx.commit().await?;
    Ok(answer)
}

/// A stored file that the caller may download, before its bytes are read: the name and the media type it is served with, and the
/// key of its file under the data directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredFile {
    pub file_name: String,
    pub content_type: String,
    pub storage_key: String,
}

/// Checks that the caller may download the attachment `id` (`GET /attachments/{id}`) and returns where its file is. A client user
/// gets the attachments of its own client's tickets that hang on the ticket or on a public sent message. Any other attachment is
/// `not_found`, so a client cannot tell a draft's file from a file that does not exist. The bytes are read by [`read_download`],
/// after the caller has a transfer slot.
pub async fn authorize_download(
    db: &PgPool,
    actor: &Actor,
    id: Uuid,
) -> Result<StoredFile, AppError> {
    let staff = actor.kind == UserKind::Staff;
    let seen = access::sees(actor, "t.client_id", "t.project_id");
    let row: Option<(String, String, String, bool)> = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT a.file_name, a.content_type, a.storage_key, c.ai_enabled \
         FROM attachments a JOIN tickets t ON t.id = a.ticket_id JOIN clients c ON c.id = t.client_id \
         WHERE a.id = $1 AND {seen} \
           AND ($2::bool OR a.message_id IS NULL OR EXISTS (SELECT 1 FROM ticket_messages m \
                WHERE m.id = a.message_id AND m.ticket_id = a.ticket_id AND m.state = 'sent' AND m.visibility = 'public'))"
    )))
    .bind(id)
    .bind(staff)
    .fetch_optional(db)
    .await?;
    let (file_name, content_type, storage_key, ai_enabled) = row.ok_or(AppError::NotFound)?;
    // A file of a ticket whose client has no AI consent is refused to an AI-facing call, as every other ticket read is
    // (milestone M3-C, security review). The file exists, so the answer is `conflict`, not `not_found`.
    tickets::ensure_ai_consent(actor, ai_enabled)?;
    Ok(StoredFile {
        file_name,
        content_type,
        storage_key,
    })
}

/// Reads the bytes of a file that [`authorize_download`] allowed. A row whose file is missing on the disk is an internal error.
pub async fn read_download(data_dir: &Path, file: StoredFile) -> Result<Download, AppError> {
    let bytes = read_stored(data_dir, &file.storage_key).await?;
    Ok(Download {
        file_name: file.file_name,
        content_type: file.content_type,
        bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_keys_are_random_urlsafe_and_never_a_path() {
        let first = new_storage_key();
        let second = new_storage_key();
        assert_ne!(first, second);
        assert_eq!(first.len(), 43, "32 bytes in URL-safe base64");
        assert!(
            first
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'),
            "{first}"
        );
    }

    #[test]
    fn the_stored_files_live_in_the_attachments_folder() {
        assert_eq!(
            storage_dir(Path::new("/var/lib/qd")),
            PathBuf::from("/var/lib/qd/attachments")
        );
    }

    #[test]
    fn a_file_is_checked_for_size_emptiness_and_type() {
        let empty = UploadedFile {
            file_name: "a.txt".to_owned(),
            bytes: Vec::new(),
        };
        assert!(matches!(
            check_file(&empty),
            Err(AppError::Validation(fields)) if fields.contains_key("file")
        ));
        let too_big = UploadedFile {
            file_name: "a.txt".to_owned(),
            bytes: vec![b'a'; MAX_FILE_BYTES + 1],
        };
        assert!(matches!(
            check_file(&too_big),
            Err(AppError::PayloadTooLarge)
        ));
        let binary = UploadedFile {
            file_name: "a.png".to_owned(),
            bytes: vec![0xff, 0x00, 0xfe],
        };
        assert!(matches!(
            check_file(&binary),
            Err(AppError::Validation(fields)) if fields.contains_key("file")
        ));
        let exact = UploadedFile {
            file_name: "a.txt".to_owned(),
            bytes: vec![b'a'; MAX_FILE_BYTES],
        };
        assert_eq!(check_file(&exact).ok(), Some(FileKind::PlainText));
    }
}
