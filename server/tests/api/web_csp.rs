//! Content-Security-Policy of the exported web app (milestone M2-0b; SPEC section 3). The policy goes on every answer that
//! comes from `TASKEL_STATIC_DIR` and on none of the API. Its inline script allowances are the hashes of the export's hash
//! file. A missing or invalid file gives the policy without them, and one warning is logged.

use std::{
    fs, io,
    path::PathBuf,
    sync::{Arc, Mutex},
};

use axum::http::{StatusCode, header};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use taskel_server::web_csp::{HASH_FILE, policy};
use tracing_subscriber::fmt::MakeWriter;

use crate::common::{Reply, app_with, bare, get, send};

/// The one inline script of the fixture page.
const INLINE_SCRIPT: &str = "window.__qdPage = 'home';";

/// The CSP source of an inline script's text: `sha256-` and the base64 of its SHA-256 digest.
fn source_of(text: &str) -> String {
    format!(
        "sha256-{}",
        STANDARD.encode(Sha256::digest(text.as_bytes()))
    )
}

/// Writes a small web app into a directory of this test run and returns it: a page with one inline script, a 404 page, and
/// the hash file with `hashes` as its text. Without `hashes` there is no hash file.
fn write_export(name: &str, hashes: Option<&str>) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    fs::create_dir_all(&dir).expect("the fixture directory can be created");
    fs::write(
        dir.join("index.html"),
        format!("<!doctype html><title>Taskel Home</title><script>{INLINE_SCRIPT}</script>"),
    )
    .expect("index.html can be written");
    fs::write(
        dir.join("404.html"),
        "<!doctype html><title>Taskel Missing</title>",
    )
    .expect("404.html can be written");
    let hash_file = dir.join(HASH_FILE);
    match hashes {
        Some(text) => fs::write(&hash_file, text).expect("the hash file can be written"),
        None => {
            let _ = fs::remove_file(&hash_file);
        }
    }
    dir
}

/// The `Content-Security-Policy` header of an answer, when it has one.
fn policy_of(reply: &Reply) -> Option<String> {
    reply.header(header::CONTENT_SECURITY_POLICY)
}

/// Everything the subscriber of a test writes, so that the test can count the warnings.
#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Captured {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().expect("the buffer is not poisoned")).into_owned()
    }
}

impl io::Write for Captured {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0
            .lock()
            .expect("the buffer is not poisoned")
            .extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Captured {
    type Writer = Captured;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn the_web_app_answers_carry_the_policy_with_the_hashes_of_its_export(pool: PgPool) {
    let hash = source_of(INLINE_SCRIPT);
    let dir = write_export("web-csp-with-hashes", Some(&format!("{hash}\n")));
    let static_dir = dir.to_str().expect("the target path is UTF-8");
    let app = app_with(pool, &[("TASKEL_STATIC_DIR", static_dir)]);
    let expected = policy(std::slice::from_ref(&hash));
    assert!(
        expected.contains(&format!("script-src 'self' '{hash}';")),
        "{expected}"
    );

    let index = send(app.clone(), get("/")).await;
    assert_eq!(index.status, StatusCode::OK);
    assert_eq!(policy_of(&index).as_deref(), Some(expected.as_str()));

    let missing = send(app, get("/no-such-page/")).await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(policy_of(&missing).as_deref(), Some(expected.as_str()));
}

#[sqlx::test(migrations = "./migrations")]
async fn the_api_and_the_health_check_never_carry_the_policy(pool: PgPool) {
    let dir = write_export(
        "web-csp-api",
        Some(&format!("{}\n", source_of(INLINE_SCRIPT))),
    );
    let static_dir = dir.to_str().expect("the target path is UTF-8");
    let app = app_with(pool, &[("TASKEL_STATIC_DIR", static_dir)]);

    for (request, what) in [
        (get("/healthz"), "health"),
        (get("/api/v1/meta"), "meta"),
        (get("/api/v1/unknown"), "unknown API path"),
        (
            bare("POST", "/api/v1/meta", None),
            "wrong method on the API",
        ),
    ] {
        let reply = send(app.clone(), request).await;
        assert_eq!(policy_of(&reply), None, "{what}");
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn a_missing_hash_file_gives_the_policy_without_inline_allowances(pool: PgPool) {
    let dir = write_export("web-csp-missing", None);
    let static_dir = dir.to_str().expect("the target path is UTF-8");
    let logs = Captured::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(logs.clone())
        .with_ansi(false)
        .with_max_level(tracing::Level::WARN)
        .finish();

    let app = tracing::subscriber::with_default(subscriber, || {
        app_with(pool, &[("TASKEL_STATIC_DIR", static_dir)])
    });

    let index = send(app, get("/")).await;
    assert_eq!(index.status, StatusCode::OK);
    assert_eq!(policy_of(&index).as_deref(), Some(policy(&[]).as_str()));
    assert!(
        policy_of(&index).is_some_and(|text| text.contains("script-src 'self';")),
        "the policy must not allow any inline script"
    );
    let warnings = logs.text();
    assert_eq!(warnings.matches("WARN").count(), 1, "{warnings}");
    assert!(warnings.contains("inline script allowances"), "{warnings}");
}

#[sqlx::test(migrations = "./migrations")]
async fn an_invalid_hash_file_is_refused_the_same_way(pool: PgPool) {
    let dir = write_export(
        "web-csp-invalid",
        Some(&format!("{}\n'unsafe-inline'\n", source_of(INLINE_SCRIPT))),
    );
    let static_dir = dir.to_str().expect("the target path is UTF-8");
    let logs = Captured::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(logs.clone())
        .with_ansi(false)
        .with_max_level(tracing::Level::WARN)
        .finish();

    let app = tracing::subscriber::with_default(subscriber, || {
        app_with(pool, &[("TASKEL_STATIC_DIR", static_dir)])
    });

    let index = send(app, get("/")).await;
    assert_eq!(policy_of(&index).as_deref(), Some(policy(&[]).as_str()));
    assert_eq!(logs.text().matches("WARN").count(), 1, "{}", logs.text());
}

/// A rebuilt export is served with its own hashes while the server runs (milestone M3-0): every answer reads the hash file as it
/// is then, so no restart is needed. A removed hash file gives the policy without allowances at the next answer.
#[sqlx::test(migrations = "./migrations")]
async fn a_rebuilt_export_is_served_with_its_new_hashes_without_a_restart(pool: PgPool) {
    // The warnings of this test are captured too. Tracing caches the interest of a log site from the first subscriber that
    // sees it, so a site first hit without one would hide the warnings of the tests that count them.
    let logs = Captured::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(logs.clone())
        .with_ansi(false)
        .with_max_level(tracing::Level::WARN)
        .finish();
    let _subscriber = tracing::subscriber::set_default(subscriber);

    let first = source_of(INLINE_SCRIPT);
    let dir = write_export("web-csp-reload", Some(&format!("{first}\n")));
    let static_dir = dir.to_str().expect("the target path is UTF-8");
    let app = app_with(pool, &[("TASKEL_STATIC_DIR", static_dir)]);
    let before = send(app.clone(), get("/")).await;
    assert_eq!(
        policy_of(&before).as_deref(),
        Some(policy(std::slice::from_ref(&first)).as_str())
    );

    // The next build writes its hashes into the same export. The hashes have the same length as the first ones.
    let rebuilt = source_of("window.__qdPage = 'rebuilt';");
    fs::write(dir.join(HASH_FILE), format!("{rebuilt}\n"))
        .expect("the rebuilt hash file can be written");
    let after = send(app.clone(), get("/")).await;
    assert_eq!(
        policy_of(&after).as_deref(),
        Some(policy(std::slice::from_ref(&rebuilt)).as_str())
    );
    assert!(
        !policy_of(&after).unwrap_or_default().contains(&first),
        "the old hash must be gone"
    );

    fs::remove_file(dir.join(HASH_FILE)).expect("the hash file can be removed");
    let missing = send(app.clone(), get("/")).await;
    assert_eq!(policy_of(&missing).as_deref(), Some(policy(&[]).as_str()));
    // The change is logged once, and the answers that follow do not log it again.
    let again = send(app, get("/")).await;
    assert_eq!(policy_of(&again).as_deref(), Some(policy(&[]).as_str()));
    assert_eq!(
        logs.text().matches("WARN").count(),
        1,
        "one warning for the change: {}",
        logs.text()
    );
}
