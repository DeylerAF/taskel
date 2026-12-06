//! Static serving of `TASKEL_STATIC_DIR`: the index page at `/`, the 404 page for missing files, and the JSON API still
//! wins under `/api`.

use std::{fs, path::PathBuf};

use axum::http::StatusCode;
use sqlx::PgPool;

use crate::common::{app_with, assert_security_headers, get, send};

/// Writes a small web app into the target directory of this test run and returns its path.
fn write_web_app(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    fs::create_dir_all(&dir).expect("the fixture directory can be created");
    fs::write(
        dir.join("index.html"),
        "<!doctype html><title>Taskel Home</title>",
    )
    .expect("index.html can be written");
    fs::write(
        dir.join("404.html"),
        "<!doctype html><title>Taskel Missing</title>",
    )
    .expect("404.html can be written");
    dir
}

#[sqlx::test(migrations = "./migrations")]
async fn web_app_serves_the_index_the_404_page_and_keeps_the_api_json(pool: PgPool) {
    let dir = write_web_app("static-files-web-app");
    let static_dir = dir.to_str().expect("the target path is UTF-8");
    let app = app_with(pool, &[("TASKEL_STATIC_DIR", static_dir)]);

    let index = send(app.clone(), get("/")).await;
    assert_eq!(index.status, StatusCode::OK);
    assert!(
        index.text().contains("<title>Taskel Home</title>"),
        "{}",
        index.text()
    );
    assert_security_headers(&index, "the web app index");

    let missing = send(app.clone(), get("/no-such-page/")).await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert!(
        missing.text().contains("<title>Taskel Missing</title>"),
        "{}",
        missing.text()
    );
    assert_security_headers(&missing, "the web app 404 page");

    let api = send(app, get("/api/v1/unknown")).await;
    assert_eq!(api.status, StatusCode::NOT_FOUND);
    assert_eq!(api.json()["error"]["code"], "not_found");
    assert_security_headers(&api, "an unknown API path next to the web app");
}
