//! Helpers of the attachment tests (milestone M3-B): a data directory under `target/` that is removed when the test ends,
//! multipart requests, the upload and download calls, and the bytes of the files the tests send. Every request goes through
//! the router, as the other helpers do.

use std::path::{Path, PathBuf};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, header},
};
use tower::ServiceExt;
use uuid::Uuid;

use super::Reply;

/// Largest body the attachment tests read: a file of 10 MiB and its framing.
const READ_LIMIT: usize = 12 * 1024 * 1024;

/// The boundary of the multipart requests the tests send.
const BOUNDARY: &str = "taskel-test-boundary-7d2f";

/// A 1x1 PNG of 70 bytes, a valid file of the kind the seed stores too.
pub const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0x64, 0x60, 0xf8, 0x5f,
    0x0f, 0x00, 0x02, 0x87, 0x01, 0x80, 0xeb, 0x47, 0xba, 0x92, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

/// The text of a plain-text attachment.
pub const TEXT: &[u8] = b"Notes for the team: the March export needs a tax code.\n";

/// A data directory for one test, under `target/test-data`. The directory and its files are removed when the value is dropped,
/// so a failing test leaves nothing behind either.
pub struct DataDir {
    path: PathBuf,
    text: String,
}

impl DataDir {
    /// A new, empty directory whose name starts with `name` and is unique.
    pub fn new(name: &str) -> Self {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("target")
            .join("test-data")
            .join(format!("{name}-{}", Uuid::now_v7()));
        let text = path.to_string_lossy().into_owned();
        Self { path, text }
    }

    /// The directory as the value of `TASKEL_DATA_DIR`.
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// Every file stored under `attachments/`. The folder's own entries are not stored files: the stamp of its installation and the
    /// `.orphans` folder of the sweep start with a dot, and no storage key does (milestone M7 review, second read).
    pub fn stored_files(&self) -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir(self.path.join("attachments")) else {
            return Vec::new();
        };
        entries
            .map(|entry| entry.expect("a directory entry").path())
            .filter(|path| {
                !path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with('.'))
            })
            .collect()
    }
}

impl Drop for DataDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// One part of a multipart request: the field name and, for a file, its name, its header Content-Type and its bytes.
pub struct Part<'a> {
    pub name: &'a str,
    pub file_name: Option<&'a str>,
    pub content_type: Option<&'a str>,
    pub bytes: Vec<u8>,
}

/// A file part named `file`, with the bytes and the name it is sent with.
pub fn file<'a>(file_name: &'a str, bytes: &[u8]) -> Part<'a> {
    Part {
        name: "file",
        file_name: Some(file_name),
        content_type: Some("application/octet-stream"),
        bytes: bytes.to_vec(),
    }
}

/// A text field.
pub fn field<'a>(name: &'a str, value: &str) -> Part<'a> {
    Part {
        name,
        file_name: None,
        content_type: None,
        bytes: value.as_bytes().to_vec(),
    }
}

/// The body and the Content-Type of a `multipart/form-data` request with `parts`.
pub fn multipart(parts: &[Part<'_>]) -> (String, Vec<u8>) {
    let mut body = Vec::new();
    for part in parts {
        body.extend_from_slice(format!("--{BOUNDARY}\r\n").as_bytes());
        let mut disposition = format!("form-data; name=\"{}\"", part.name);
        if let Some(file_name) = part.file_name {
            disposition.push_str(&format!("; filename=\"{file_name}\""));
        }
        body.extend_from_slice(format!("Content-Disposition: {disposition}\r\n").as_bytes());
        if let Some(content_type) = part.content_type {
            body.extend_from_slice(format!("Content-Type: {content_type}\r\n").as_bytes());
        }
        body.extend_from_slice(b"\r\n");
        body.extend_from_slice(&part.bytes);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={BOUNDARY}"), body)
}

/// Sends a multipart request with `parts` to `uri` as `token` (none for anonymous), and reads the whole answer.
pub async fn post_parts(app: &Router, uri: &str, token: Option<&str>, parts: &[Part<'_>]) -> Reply {
    let (content_type, body) = multipart(parts);
    let mut builder = Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header(header::CONTENT_TYPE, content_type);
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let request = builder
        .body(Body::from(body))
        .expect("the request is valid");
    read(app, request).await
}

/// Uploads one file to the ticket `key`, optionally on the message `message`, as `token`.
pub async fn upload(
    app: &Router,
    token: Option<&str>,
    key: &str,
    file_name: &str,
    bytes: &[u8],
    message: Option<Uuid>,
) -> Reply {
    let message_text = message.map(|id| id.to_string());
    let mut parts = vec![file(file_name, bytes)];
    if let Some(text) = message_text.as_deref() {
        parts.push(field("message_id", text));
    }
    post_parts(
        app,
        &format!("/api/v1/tickets/{key}/attachments"),
        token,
        &parts,
    )
    .await
}

/// Downloads the attachment `id` as `token` (none for anonymous).
pub async fn download(app: &Router, token: Option<&str>, id: Uuid) -> Reply {
    let mut builder = Request::builder()
        .method(Method::GET)
        .uri(format!("/api/v1/attachments/{id}"));
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let request = builder.body(Body::empty()).expect("the request is valid");
    read(app, request).await
}

/// Sends one request and reads its whole answer, up to the attachment limit.
async fn read(app: &Router, request: Request<Body>) -> Reply {
    let response = app
        .clone()
        .oneshot(request)
        .await
        .expect("the router does not fail");
    let (parts, body) = response.into_parts();
    let body = to_bytes(body, READ_LIMIT)
        .await
        .expect("the body fits the test limit")
        .to_vec();
    Reply {
        status: parts.status,
        headers: parts.headers,
        body,
    }
}
