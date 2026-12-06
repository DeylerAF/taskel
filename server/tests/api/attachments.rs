//! The attachments of milestone M3-B over HTTP: the upload and its checks (the type from the bytes, the size, the empty file, the
//! name, the count, one file per request), the download and its headers, the access rules of clients and staff, the files of
//! drafts and internal notes that never reach a client, the removal of a discarded draft's files, the `updated_at` and unread
//! rules that files follow, and the permissions of the stored files.

use std::{net::SocketAddr, time::Duration};

use axum::{
    Router,
    http::{StatusCode, header},
};
use chrono::Utc;
use serde_json::{Value, json};
use sqlx::PgPool;
use taskel_server::{
    AppError, AppState, build_app,
    domain::{
        attachments::{self, UploadedFile},
        common::{UserKind, UserRole},
    },
    state::{MAX_TRANSFERS, MAX_TRANSFERS_PER_USER},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::{sleep, timeout},
};
use uuid::Uuid;

use crate::common::{
    Reply, app_with, bare, config_with,
    files::{self, DataDir, Part},
    json as json_request, seed, send, tickets, work,
};

/// The callers of the tests: staff (an admin and a member), two client users of Acme, and a client admin of Globex.
struct World {
    app: Router,
    admin: String,
    member: String,
    acme_admin: String,
    acme_user: String,
    globex_admin: String,
}

impl World {
    async fn new(pool: PgPool, data: &DataDir) -> Self {
        let admin_id = seed::bare_user(
            &pool,
            "admin@taskel.test",
            UserKind::Staff,
            UserRole::Admin,
            None,
        )
        .await;
        let member_id = seed::bare_user(
            &pool,
            "member@taskel.test",
            UserKind::Staff,
            UserRole::Member,
            None,
        )
        .await;
        let acme = seed::client(&pool, "Acme", "acme").await;
        let globex = seed::client(&pool, "Globex", "globex").await;
        let acme_admin_id = seed::bare_user(
            &pool,
            "admin@acme.test",
            UserKind::Client,
            UserRole::ClientAdmin,
            Some(acme),
        )
        .await;
        let acme_user_id = seed::bare_user(
            &pool,
            "user@acme.test",
            UserKind::Client,
            UserRole::ClientUser,
            Some(acme),
        )
        .await;
        let globex_admin_id = seed::bare_user(
            &pool,
            "admin@globex.test",
            UserKind::Client,
            UserRole::ClientAdmin,
            Some(globex),
        )
        .await;
        tickets::name_user(&pool, member_id, "Mara Staff").await;
        tickets::name_user(&pool, acme_admin_id, "Ana Acme").await;
        tickets::name_user(&pool, acme_user_id, "Beto Acme").await;
        let app = app_with(pool.clone(), &[("TASKEL_DATA_DIR", data.as_str())]);
        let admin = seed::session_for(&pool, admin_id).await;
        work::project(&app, &admin, "ACM", Some(acme)).await;
        work::project(&app, &admin, "GLX", Some(globex)).await;
        Self {
            app,
            admin,
            member: seed::session_for(&pool, member_id).await,
            acme_admin: seed::session_for(&pool, acme_admin_id).await,
            acme_user: seed::session_for(&pool, acme_user_id).await,
            globex_admin: seed::session_for(&pool, globex_admin_id).await,
        }
    }

    /// A ticket of Acme, filed by the Acme user. Returns its key.
    async fn acme_ticket(&self, title: &str) -> String {
        tickets::key(&tickets::create(&self.app, &self.acme_user, tickets::bug(title)).await)
    }

    /// Posts a message to `key` as `token`, and returns the answer.
    async fn post(&self, token: &str, key: &str, body: Value) -> Reply {
        work::call(
            &self.app,
            "POST",
            &format!("/api/v1/tickets/{key}/messages"),
            Some(token),
            Some(body),
        )
        .await
    }

    /// The id of the message `id` posted by `post`.
    fn message_id(reply: &Reply) -> Uuid {
        reply.json()["id"]
            .as_str()
            .expect("an id")
            .parse()
            .expect("a uuid")
    }

    /// The detail of a ticket as `token` sees it.
    async fn detail(&self, token: &str, key: &str) -> Value {
        let reply = work::call(
            &self.app,
            "GET",
            &format!("/api/v1/tickets/{key}"),
            Some(token),
            None,
        )
        .await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
        reply.json()
    }
}

/// The field names of an answer, sorted, as a list of strings.
fn sorted(names: &[&str]) -> Vec<String> {
    let mut list: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
    list.sort();
    list
}

/// The id of an attachment answer.
fn id_of(answer: &Value) -> Uuid {
    answer["id"]
        .as_str()
        .expect("an attachment id")
        .parse()
        .expect("a uuid")
}

/// The file names of the attachments in a ticket detail.
fn file_names(detail: &Value) -> Vec<String> {
    detail["attachments"]
        .as_array()
        .expect("attachments")
        .iter()
        .map(|item| item["file_name"].as_str().expect("a name").to_owned())
        .collect()
}

#[sqlx::test(migrations = "./migrations")]
async fn a_client_uploads_a_screenshot_and_staff_download_it_with_the_safe_headers(pool: PgPool) {
    let data = DataDir::new("screenshot");
    let w = World::new(pool, &data).await;
    let key = w.acme_ticket("Screenshot").await;

    let reply = files::upload(
        &w.app,
        Some(&w.acme_user),
        &key,
        "shot.png",
        files::PNG,
        None,
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
    let answer = reply.json();
    assert_eq!(
        tickets::fields(&answer),
        sorted(&[
            "content_type",
            "created_at",
            "file_name",
            "id",
            "message_id",
            "size_bytes"
        ]),
        "a client's answer names no uploader"
    );
    assert_eq!(answer["file_name"], "shot.png");
    assert_eq!(answer["content_type"], "image/png");
    assert_eq!(answer["size_bytes"].as_u64(), Some(files::PNG.len() as u64));
    assert!(answer["message_id"].is_null());

    let download = files::download(&w.app, Some(&w.member), id_of(&answer)).await;
    assert_eq!(download.status, StatusCode::OK, "{}", download.text());
    assert_eq!(download.body, files::PNG);
    assert_eq!(
        download.header(header::CONTENT_TYPE).as_deref(),
        Some("image/png")
    );
    let disposition = download
        .header(header::CONTENT_DISPOSITION)
        .expect("a disposition");
    assert!(disposition.starts_with("attachment;"), "{disposition}");
    assert!(disposition.contains("shot.png"), "{disposition}");
    assert_eq!(
        download.header(header::X_CONTENT_TYPE_OPTIONS).as_deref(),
        Some("nosniff")
    );
    assert_eq!(
        download.header(header::CONTENT_SECURITY_POLICY).as_deref(),
        Some("sandbox; default-src 'none'")
    );
    assert_eq!(
        download.header(header::CACHE_CONTROL).as_deref(),
        Some("private, no-store")
    );

    let stored = data.stored_files();
    assert_eq!(stored.len(), 1, "one file on disk");
    assert_eq!(std::fs::read(&stored[0]).expect("the file"), files::PNG);
    let name = stored[0]
        .file_name()
        .and_then(|name| name.to_str())
        .expect("a name");
    assert_eq!(name.len(), 43, "the storage key is random, 256 bits");
    assert!(
        name.bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'),
        "the stored name is random, never the client's text: {name}"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_type_comes_from_the_bytes_and_markup_named_like_a_picture_is_refused(pool: PgPool) {
    let data = DataDir::new("types");
    let w = World::new(pool, &data).await;
    let key = w.acme_ticket("Types").await;
    let uri = format!("/api/v1/tickets/{key}/attachments");
    let html = b"<!DOCTYPE html>\n<html><body><script>alert(1)</script></body></html>";
    let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(2)</script></svg>";
    let binary: &[u8] = &[0x00, 0xff, 0xfe, 0x10, 0x80];

    for (name, bytes) in [
        ("shot.png", &html[..]),
        ("shot.png", &svg[..]),
        ("shot.png", binary),
    ] {
        let reply = files::upload(&w.app, Some(&w.acme_user), &key, name, bytes, None).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{name}");
        assert_eq!(reply.json()["error"]["code"], "validation");
        assert!(reply.json()["error"]["fields"]["file"].is_string());
    }
    // The request's own Content-Type says image/png, and the bytes are SVG: still refused.
    let lying = files::post_parts(
        &w.app,
        &uri,
        Some(&w.acme_user),
        &[Part {
            name: "file",
            file_name: Some("shot.png"),
            content_type: Some("image/png"),
            bytes: svg.to_vec(),
        }],
    )
    .await;
    assert_eq!(
        lying.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        lying.text()
    );
    assert!(
        data.stored_files().is_empty(),
        "a refused file is not stored"
    );

    // The other way round: a real PNG under a text name is a PNG, and a text under a PDF name is text.
    let png_as_text = files::upload(
        &w.app,
        Some(&w.acme_user),
        &key,
        "notes.html",
        files::PNG,
        None,
    )
    .await;
    assert_eq!(
        png_as_text.status,
        StatusCode::CREATED,
        "{}",
        png_as_text.text()
    );
    assert_eq!(png_as_text.json()["content_type"], "image/png");
    let text_as_pdf = files::upload(
        &w.app,
        Some(&w.acme_user),
        &key,
        "report.pdf",
        files::TEXT,
        None,
    )
    .await;
    assert_eq!(
        text_as_pdf.status,
        StatusCode::CREATED,
        "{}",
        text_as_pdf.text()
    );
    assert_eq!(
        text_as_pdf.json()["content_type"],
        "text/plain; charset=utf-8"
    );
    assert_eq!(data.stored_files().len(), 2);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_file_is_limited_to_ten_mebibytes_an_empty_one_is_refused(pool: PgPool) {
    let data = DataDir::new("sizes");
    let w = World::new(pool, &data).await;
    let key = w.acme_ticket("Sizes").await;
    let limit = 10 * 1024 * 1024;

    let at_limit = vec![b'a'; limit];
    let reply = files::upload(
        &w.app,
        Some(&w.acme_user),
        &key,
        "exact.txt",
        &at_limit,
        None,
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
    assert_eq!(reply.json()["size_bytes"].as_u64(), Some(limit as u64));

    let over = vec![b'a'; limit + 1];
    let reply = files::upload(&w.app, Some(&w.acme_user), &key, "over.txt", &over, None).await;
    assert_eq!(
        reply.status,
        StatusCode::PAYLOAD_TOO_LARGE,
        "{}",
        reply.text()
    );
    assert_eq!(reply.json()["error"]["code"], "payload_too_large");

    let beyond_the_body_limit = vec![b'a'; 12 * 1024 * 1024];
    let reply = files::upload(
        &w.app,
        Some(&w.acme_user),
        &key,
        "huge.txt",
        &beyond_the_body_limit,
        None,
    )
    .await;
    assert_eq!(
        reply.status,
        StatusCode::PAYLOAD_TOO_LARGE,
        "{}",
        reply.text()
    );
    assert_eq!(reply.json()["error"]["code"], "payload_too_large");

    let reply = files::upload(&w.app, Some(&w.acme_user), &key, "empty.txt", &[], None).await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        reply.text()
    );
    assert_eq!(
        reply.json()["error"]["fields"]["file"],
        "The file is empty."
    );
    assert_eq!(
        data.stored_files().len(),
        1,
        "only the file at the limit is stored"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_ticket_holds_twenty_files_and_the_twenty_first_is_refused(pool: PgPool) {
    let data = DataDir::new("count");
    let w = World::new(pool, &data).await;
    let key = w.acme_ticket("Many files").await;

    for number in 1..=20 {
        let name = format!("file-{number}.txt");
        let reply = files::upload(&w.app, Some(&w.acme_user), &key, &name, files::TEXT, None).await;
        assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
    }
    let refused = files::upload(
        &w.app,
        Some(&w.acme_user),
        &key,
        "file-21.txt",
        files::TEXT,
        None,
    )
    .await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text());
    assert_eq!(refused.json()["error"]["code"], "conflict");
    assert_eq!(
        data.stored_files().len(),
        20,
        "the refused file is not stored"
    );

    let detail = w.detail(&w.acme_user, &key).await;
    assert_eq!(
        detail["attachments"].as_array().expect("attachments").len(),
        20
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn names_keep_only_their_base_name_and_lose_paths_and_control_characters(pool: PgPool) {
    let data = DataDir::new("names");
    let w = World::new(pool, &data).await;
    let key = w.acme_ticket("Names").await;

    for (sent, kept) in [
        ("../../etc/passwd", "passwd"),
        ("folder/screen.png", "screen.png"),
        ("a\tb.png", "ab.png"),
        ("...", "attachment.png"),
        ("..", "attachment.png"),
        ("archive.tar.gz", "archive.tar.gz"),
        ("  spaced name.png  ", "spaced name.png"),
    ] {
        let reply = files::upload(&w.app, Some(&w.acme_user), &key, sent, files::PNG, None).await;
        assert_eq!(
            reply.status,
            StatusCode::CREATED,
            "{sent:?}: {}",
            reply.text()
        );
        assert_eq!(reply.json()["file_name"], kept, "the name sent as {sent:?}");
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn a_client_reaches_only_the_files_of_its_own_client(pool: PgPool) {
    let data = DataDir::new("scope");
    let w = World::new(pool, &data).await;
    let acme_key = w.acme_ticket("Acme only").await;
    let globex = tickets::create(&w.app, &w.globex_admin, tickets::bug("Globex only")).await;
    let globex_key = tickets::key(&globex);

    let acme_file = files::upload(
        &w.app,
        Some(&w.acme_user),
        &acme_key,
        "a.png",
        files::PNG,
        None,
    )
    .await;
    assert_eq!(
        acme_file.status,
        StatusCode::CREATED,
        "{}",
        acme_file.text()
    );
    let globex_file = files::upload(
        &w.app,
        Some(&w.globex_admin),
        &globex_key,
        "g.png",
        files::PNG,
        None,
    )
    .await;
    assert_eq!(
        globex_file.status,
        StatusCode::CREATED,
        "{}",
        globex_file.text()
    );

    // A client of Globex cannot upload to an Acme ticket, and cannot read an Acme file.
    let foreign_upload = files::upload(
        &w.app,
        Some(&w.globex_admin),
        &acme_key,
        "x.png",
        files::PNG,
        None,
    )
    .await;
    assert_eq!(
        foreign_upload.status,
        StatusCode::NOT_FOUND,
        "{}",
        foreign_upload.text()
    );
    let foreign_read =
        files::download(&w.app, Some(&w.globex_admin), id_of(&acme_file.json())).await;
    assert_eq!(foreign_read.status, StatusCode::NOT_FOUND);
    let other_way = files::download(&w.app, Some(&w.acme_user), id_of(&globex_file.json())).await;
    assert_eq!(other_way.status, StatusCode::NOT_FOUND);

    // A client of the ticket's own client reads it, and so does staff.
    let own = files::download(&w.app, Some(&w.acme_admin), id_of(&acme_file.json())).await;
    assert_eq!(own.status, StatusCode::OK);
    let staff = files::download(&w.app, Some(&w.admin), id_of(&globex_file.json())).await;
    assert_eq!(staff.status, StatusCode::OK);

    // Unknown ids, a malformed id, anonymous callers.
    let unknown = files::download(&w.app, Some(&w.admin), Uuid::now_v7()).await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    let anonymous = files::download(&w.app, None, id_of(&acme_file.json())).await;
    assert_eq!(
        anonymous.status,
        StatusCode::UNAUTHORIZED,
        "the bearer header is needed"
    );
    let anonymous_upload = files::upload(&w.app, None, &acme_key, "x.png", files::PNG, None).await;
    assert_eq!(anonymous_upload.status, StatusCode::UNAUTHORIZED);
    let malformed = send(
        w.app.clone(),
        bare("GET", "/api/v1/attachments/not-a-uuid", Some(&w.admin)),
    )
    .await;
    assert_eq!(malformed.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = "./migrations")]
async fn drafts_and_internal_notes_never_reach_a_client_and_public_replies_do(pool: PgPool) {
    let data = DataDir::new("visibility");
    let w = World::new(pool, &data).await;
    let key = w.acme_ticket("Visibility").await;

    let note = w
        .post(
            &w.member,
            &key,
            json!({ "body": "Internal note", "visibility": "internal" }),
        )
        .await;
    assert_eq!(note.status, StatusCode::CREATED, "{}", note.text());
    let note_file = files::upload(
        &w.app,
        Some(&w.member),
        &key,
        "note-secret.txt",
        files::TEXT,
        Some(World::message_id(&note)),
    )
    .await;
    assert_eq!(
        note_file.status,
        StatusCode::CREATED,
        "{}",
        note_file.text()
    );

    let draft = w
        .post(
            &w.member,
            &key,
            json!({ "body": "Draft reply", "visibility": "public", "draft": true }),
        )
        .await;
    assert_eq!(draft.status, StatusCode::CREATED, "{}", draft.text());
    let draft_file = files::upload(
        &w.app,
        Some(&w.member),
        &key,
        "draft-secret.txt",
        files::TEXT,
        Some(World::message_id(&draft)),
    )
    .await;
    assert_eq!(
        draft_file.status,
        StatusCode::CREATED,
        "{}",
        draft_file.text()
    );

    let reply = w
        .post(
            &w.member,
            &key,
            json!({ "body": "Public reply", "visibility": "public" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
    let reply_file = files::upload(
        &w.app,
        Some(&w.member),
        &key,
        "reply-shot.png",
        files::PNG,
        Some(World::message_id(&reply)),
    )
    .await;
    assert_eq!(
        reply_file.status,
        StatusCode::CREATED,
        "{}",
        reply_file.text()
    );

    let client_detail = w.detail(&w.acme_admin, &key).await;
    assert_eq!(
        file_names(&client_detail),
        vec!["reply-shot.png".to_owned()]
    );
    let client_text = client_detail.to_string();
    assert!(!client_text.contains("note-secret"), "{client_text}");
    assert!(!client_text.contains("draft-secret"), "{client_text}");

    for hidden in [&note_file, &draft_file] {
        let refused = files::download(&w.app, Some(&w.acme_admin), id_of(&hidden.json())).await;
        assert_eq!(
            refused.status,
            StatusCode::NOT_FOUND,
            "a client never learns a hidden file exists"
        );
    }
    let shown = files::download(&w.app, Some(&w.acme_admin), id_of(&reply_file.json())).await;
    assert_eq!(
        shown.status,
        StatusCode::OK,
        "a public sent reply's file reaches the client"
    );
    assert_eq!(shown.body, files::PNG);

    let staff_detail = w.detail(&w.member, &key).await;
    assert_eq!(file_names(&staff_detail).len(), 3, "staff see every file");
    let staff_read = files::download(&w.app, Some(&w.member), id_of(&draft_file.json())).await;
    assert_eq!(
        staff_read.status,
        StatusCode::OK,
        "staff read a draft's file"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_client_hangs_a_file_only_on_its_own_public_message(pool: PgPool) {
    let data = DataDir::new("client-messages");
    let w = World::new(pool, &data).await;
    let key = w.acme_ticket("Client messages").await;
    let other = w.acme_ticket("Another ticket").await;

    let staff_reply = w
        .post(
            &w.member,
            &key,
            json!({ "body": "Staff reply", "visibility": "public" }),
        )
        .await;
    let staff_reply_id = World::message_id(&staff_reply);
    let note = w
        .post(
            &w.member,
            &key,
            json!({ "body": "Note", "visibility": "internal" }),
        )
        .await;
    let draft = w
        .post(
            &w.member,
            &key,
            json!({ "body": "Draft", "visibility": "public", "draft": true }),
        )
        .await;
    let own = w
        .post(&w.acme_user, &key, json!({ "body": "My message" }))
        .await;
    assert_eq!(own.status, StatusCode::CREATED, "{}", own.text());
    let own_id = World::message_id(&own);
    let elsewhere = w
        .post(&w.acme_user, &other, json!({ "body": "Elsewhere" }))
        .await;
    let elsewhere_id = World::message_id(&elsewhere);

    let staff_message = files::upload(
        &w.app,
        Some(&w.acme_user),
        &key,
        "x.png",
        files::PNG,
        Some(staff_reply_id),
    )
    .await;
    assert_eq!(
        staff_message.status,
        StatusCode::FORBIDDEN,
        "{}",
        staff_message.text()
    );
    let note_message = files::upload(
        &w.app,
        Some(&w.acme_user),
        &key,
        "x.png",
        files::PNG,
        Some(World::message_id(&note)),
    )
    .await;
    assert_eq!(
        note_message.status,
        StatusCode::NOT_FOUND,
        "{}",
        note_message.text()
    );
    let draft_message = files::upload(
        &w.app,
        Some(&w.acme_user),
        &key,
        "x.png",
        files::PNG,
        Some(World::message_id(&draft)),
    )
    .await;
    assert_eq!(
        draft_message.status,
        StatusCode::NOT_FOUND,
        "{}",
        draft_message.text()
    );
    let other_ticket = files::upload(
        &w.app,
        Some(&w.acme_user),
        &key,
        "x.png",
        files::PNG,
        Some(elsewhere_id),
    )
    .await;
    assert_eq!(
        other_ticket.status,
        StatusCode::NOT_FOUND,
        "{}",
        other_ticket.text()
    );

    let accepted = files::upload(
        &w.app,
        Some(&w.acme_user),
        &key,
        "mine.png",
        files::PNG,
        Some(own_id),
    )
    .await;
    assert_eq!(accepted.status, StatusCode::CREATED, "{}", accepted.text());
    assert_eq!(accepted.json()["message_id"], own_id.to_string());

    let malformed = files::post_parts(
        &w.app,
        &format!("/api/v1/tickets/{key}/attachments"),
        Some(&w.acme_user),
        &[
            files::file("x.png", files::PNG),
            files::field("message_id", "not-a-uuid"),
        ],
    )
    .await;
    assert_eq!(
        malformed.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        malformed.text()
    );
    assert!(malformed.json()["error"]["fields"]["message_id"].is_string());
}

#[sqlx::test(migrations = "./migrations")]
async fn a_closed_ticket_takes_no_client_files_but_staff_still_may(pool: PgPool) {
    let data = DataDir::new("closed");
    let w = World::new(pool, &data).await;
    let key = w.acme_ticket("Closed").await;
    let closed = work::call(
        &w.app,
        "PATCH",
        &format!("/api/v1/tickets/{key}"),
        Some(&w.acme_user),
        Some(json!({ "status": "closed" })),
    )
    .await;
    assert_eq!(closed.status, StatusCode::OK, "{}", closed.text());

    let refused = files::upload(
        &w.app,
        Some(&w.acme_user),
        &key,
        "late.png",
        files::PNG,
        None,
    )
    .await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text());
    let staff = files::upload(&w.app, Some(&w.member), &key, "staff.png", files::PNG, None).await;
    assert_eq!(staff.status, StatusCode::CREATED, "{}", staff.text());
}

#[sqlx::test(migrations = "./migrations")]
async fn discarding_a_draft_removes_its_files_from_the_disk(pool: PgPool) {
    let data = DataDir::new("discard");
    let w = World::new(pool.clone(), &data).await;
    let key = w.acme_ticket("Discard").await;
    let draft = w
        .post(
            &w.member,
            &key,
            json!({ "body": "A draft with a file", "visibility": "public", "draft": true }),
        )
        .await;
    let draft_id = World::message_id(&draft);
    let file = files::upload(
        &w.app,
        Some(&w.member),
        &key,
        "draft.txt",
        files::TEXT,
        Some(draft_id),
    )
    .await;
    assert_eq!(file.status, StatusCode::CREATED, "{}", file.text());
    assert_eq!(data.stored_files().len(), 1);

    let discarded = work::call(
        &w.app,
        "DELETE",
        &format!("/api/v1/tickets/{key}/messages/{draft_id}"),
        Some(&w.member),
        None,
    )
    .await;
    assert_eq!(
        discarded.status,
        StatusCode::NO_CONTENT,
        "{}",
        discarded.text()
    );
    assert!(
        data.stored_files().is_empty(),
        "the file is removed with the draft"
    );
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM attachments")
        .fetch_one(&pool)
        .await
        .expect("a count");
    assert_eq!(rows, 0);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_file_moves_the_ticket_only_when_clients_can_see_it(pool: PgPool) {
    let data = DataDir::new("updated");
    let w = World::new(pool, &data).await;
    let key = w.acme_ticket("Updated at").await;
    let before = w.detail(&w.acme_admin, &key).await["updated_at"].clone();

    tokio::time::sleep(Duration::from_millis(5)).await;
    let draft = w
        .post(
            &w.member,
            &key,
            json!({ "body": "Draft", "visibility": "public", "draft": true }),
        )
        .await;
    let file = files::upload(
        &w.app,
        Some(&w.member),
        &key,
        "hidden.txt",
        files::TEXT,
        Some(World::message_id(&draft)),
    )
    .await;
    assert_eq!(file.status, StatusCode::CREATED, "{}", file.text());
    assert_eq!(
        w.detail(&w.acme_admin, &key).await["updated_at"],
        before,
        "a draft's file is not a change a client can see"
    );

    tokio::time::sleep(Duration::from_millis(5)).await;
    let shared = files::upload(
        &w.app,
        Some(&w.member),
        &key,
        "shared.txt",
        files::TEXT,
        None,
    )
    .await;
    assert_eq!(shared.status, StatusCode::CREATED, "{}", shared.text());
    assert_ne!(
        w.detail(&w.acme_admin, &key).await["updated_at"],
        before,
        "a file on the ticket is a change a client sees"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_file_from_someone_else_makes_the_ticket_unread_for_a_client(pool: PgPool) {
    let data = DataDir::new("unread");
    let w = World::new(pool, &data).await;
    let key = w.acme_ticket("Unread files").await;
    assert_eq!(
        w.detail(&w.acme_user, &key).await["unread"].as_bool(),
        Some(false),
        "the creator has read it"
    );

    let draft = w
        .post(
            &w.member,
            &key,
            json!({ "body": "Draft", "visibility": "public", "draft": true }),
        )
        .await;
    let hidden = files::upload(
        &w.app,
        Some(&w.member),
        &key,
        "hidden.txt",
        files::TEXT,
        Some(World::message_id(&draft)),
    )
    .await;
    assert_eq!(hidden.status, StatusCode::CREATED, "{}", hidden.text());
    assert_eq!(
        w.detail(&w.acme_user, &key).await["unread"].as_bool(),
        Some(false),
        "a hidden file is not news"
    );

    let shared = files::upload(
        &w.app,
        Some(&w.member),
        &key,
        "shared.png",
        files::PNG,
        None,
    )
    .await;
    assert_eq!(shared.status, StatusCode::CREATED, "{}", shared.text());
    assert_eq!(
        w.detail(&w.acme_user, &key).await["unread"].as_bool(),
        Some(true),
        "a file from staff is news"
    );

    let mark = work::call(
        &w.app,
        "POST",
        &format!("/api/v1/tickets/{key}/read"),
        Some(&w.acme_user),
        None,
    )
    .await;
    assert_eq!(mark.status, StatusCode::NO_CONTENT);
    assert_eq!(
        w.detail(&w.acme_user, &key).await["unread"].as_bool(),
        Some(false)
    );

    let own = files::upload(
        &w.app,
        Some(&w.acme_user),
        &key,
        "mine.png",
        files::PNG,
        None,
    )
    .await;
    assert_eq!(own.status, StatusCode::CREATED, "{}", own.text());
    assert_eq!(
        w.detail(&w.acme_user, &key).await["unread"].as_bool(),
        Some(false),
        "its own file is not news"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn one_file_per_request_in_the_field_file(pool: PgPool) {
    let data = DataDir::new("form");
    let w = World::new(pool, &data).await;
    let key = w.acme_ticket("Form").await;
    let uri = format!("/api/v1/tickets/{key}/attachments");

    let none = files::post_parts(&w.app, &uri, Some(&w.acme_user), &[]).await;
    assert_eq!(
        none.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        none.text()
    );
    assert!(none.json()["error"]["fields"]["file"].is_string());

    let two = files::post_parts(
        &w.app,
        &uri,
        Some(&w.acme_user),
        &[
            files::file("a.png", files::PNG),
            files::file("b.png", files::PNG),
        ],
    )
    .await;
    assert_eq!(
        two.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        two.text()
    );
    assert!(two.json()["error"]["fields"]["file"].is_string());

    let unknown = files::post_parts(
        &w.app,
        &uri,
        Some(&w.acme_user),
        &[files::file("a.png", files::PNG), files::field("note", "x")],
    )
    .await;
    assert_eq!(
        unknown.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        unknown.text()
    );
    assert!(unknown.json()["error"]["fields"]["form"].is_string());

    let json_body = send(
        w.app.clone(),
        json_request(
            "POST",
            &uri,
            Some(&w.acme_user),
            &json!({ "file": "not multipart" }),
        ),
    )
    .await;
    assert_eq!(
        json_body.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        json_body.text()
    );
    assert_eq!(json_body.json()["error"]["code"], "validation");
    assert!(data.stored_files().is_empty());
}

#[cfg(unix)]
#[sqlx::test(migrations = "./migrations")]
async fn the_stored_file_is_readable_by_its_owner_only(pool: PgPool) {
    use std::os::unix::fs::PermissionsExt;

    let data = DataDir::new("mode");
    let w = World::new(pool, &data).await;
    let key = w.acme_ticket("Mode").await;
    let file = files::upload(
        &w.app,
        Some(&w.acme_user),
        &key,
        "mode.png",
        files::PNG,
        None,
    )
    .await;
    assert_eq!(file.status, StatusCode::CREATED, "{}", file.text());
    let stored = data.stored_files();
    let mode = std::fs::metadata(&stored[0])
        .expect("the file")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600, "owner only");
}

#[sqlx::test(migrations = "./migrations")]
async fn a_client_downloads_no_file_hung_on_a_message_of_another_ticket(pool: PgPool) {
    let data = DataDir::new("message-of-another-ticket");
    let w = World::new(pool.clone(), &data).await;
    let key = w.acme_ticket("The screenshot").await;
    let other = w.acme_ticket("Another ticket of the same client").await;

    // A public reply of the other ticket, which the Acme user may read.
    let reply = w
        .post(
            &w.acme_user,
            &other,
            json!({ "body": "Another public message." }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
    let other_message = World::message_id(&reply);

    let uploaded = files::upload(
        &w.app,
        Some(&w.acme_user),
        &key,
        "shot.png",
        files::PNG,
        None,
    )
    .await;
    assert_eq!(uploaded.status, StatusCode::CREATED, "{}", uploaded.text());
    let id = id_of(&uploaded.json());

    // The upload writes a file on a message of its own ticket. A row that names a public message of another ticket of the same
    // client is not a file that the client may read on this ticket, so the download answers `not_found` (milestone M4-0S, item 3).
    sqlx::query("UPDATE attachments SET message_id = $2 WHERE id = $1")
        .bind(id)
        .bind(other_message)
        .execute(&pool)
        .await
        .expect("the row is moved");
    let refused = files::download(&w.app, Some(&w.acme_user), id).await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND, "{}", refused.text());

    // Staff are not confined to the ticket's messages, so they still get the file.
    let shown = files::download(&w.app, Some(&w.member), id).await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.text());
}

#[sqlx::test(migrations = "./migrations")]
async fn the_checks_of_an_upload_come_before_its_body_is_read(pool: PgPool) {
    let data = DataDir::new("checks-first");
    let w = World::new(pool.clone(), &data).await;
    let open = w.acme_ticket("Open ticket").await;
    let closed = w.acme_ticket("Closed ticket").await;
    let full = w.acme_ticket("Full ticket").await;
    let foreign = tickets::key(
        &tickets::create(&w.app, &w.globex_admin, tickets::bug("Globex ticket")).await,
    );

    // A file larger than an upload may be. The checks that need no file (the ticket, a client's closed ticket, the count of
    // files) answer before the file is read, so their refusal is what the caller gets, not `payload_too_large` (milestone
    // M4-0S, item 4).
    let too_big = vec![0_u8; 12 * 1024 * 1024];
    let refused = files::upload(
        &w.app,
        Some(&w.acme_user),
        &foreign,
        "big.png",
        &too_big,
        None,
    )
    .await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND, "{}", refused.text());

    let closing = work::call(
        &w.app,
        "PATCH",
        &format!("/api/v1/tickets/{closed}"),
        Some(&w.acme_user),
        Some(json!({ "status": "closed" })),
    )
    .await;
    assert_eq!(closing.status, StatusCode::OK, "{}", closing.text());
    let refused = files::upload(
        &w.app,
        Some(&w.acme_user),
        &closed,
        "big.png",
        &too_big,
        None,
    )
    .await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text());

    for n in 0..20 {
        let filled = files::upload(
            &w.app,
            Some(&w.acme_user),
            &full,
            &format!("shot-{n}.png"),
            files::PNG,
            None,
        )
        .await;
        assert_eq!(filled.status, StatusCode::CREATED, "{}", filled.text());
    }
    let refused = files::upload(&w.app, Some(&w.acme_user), &full, "big.png", &too_big, None).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text());

    // A ticket that takes files still refuses the file that is too large for an upload.
    let too_large =
        files::upload(&w.app, Some(&w.acme_user), &open, "big.png", &too_big, None).await;
    assert_eq!(
        too_large.status,
        StatusCode::PAYLOAD_TOO_LARGE,
        "{}",
        too_large.text()
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_transfer_over_the_process_limit_waits_for_nothing_and_says_when_to_retry(pool: PgPool) {
    let data = DataDir::new("transfer-limit");
    let state = AppState::new(
        pool.clone(),
        config_with(&[("TASKEL_DATA_DIR", data.as_str())]),
    );
    let app = build_app(state.clone());
    let admin = seed::session_for(
        &pool,
        seed::bare_user(
            &pool,
            "admin@taskel.test",
            UserKind::Staff,
            UserRole::Admin,
            None,
        )
        .await,
    )
    .await;
    let acme = seed::client(&pool, "Acme", "acme").await;
    let user = seed::bare_user(
        &pool,
        "user@acme.test",
        UserKind::Client,
        UserRole::ClientUser,
        Some(acme),
    )
    .await;
    let session = seed::session_for(&pool, user).await;
    let key = tickets::key(&tickets::create(&app, &session, tickets::bug("Transfers")).await);
    let uploaded = files::upload(&app, Some(&session), &key, "shot.png", files::PNG, None).await;
    assert_eq!(uploaded.status, StatusCode::CREATED, "{}", uploaded.text());
    let id = id_of(&uploaded.json());

    // Every transfer slot is taken (milestone M4-0S, item 4): a download and an upload answer `rate_limited` at once, with
    // `Retry-After: 1`, and wait for nothing.
    let held = state
        .transfers
        .clone()
        .try_acquire_many_owned(MAX_TRANSFERS as u32)
        .expect("the slots are free");
    let download = files::download(&app, Some(&admin), id).await;
    assert_busy(&download);
    let upload = files::upload(&app, Some(&session), &key, "again.png", files::PNG, None).await;
    assert_busy(&upload);

    // When a slot is free again, the same download is answered.
    drop(held);
    let shown = files::download(&app, Some(&admin), id).await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.text());
}

/// A transfer refused because every slot is taken: `rate_limited` (429) with `Retry-After: 1`.
fn assert_busy(reply: &Reply) {
    assert_eq!(
        reply.status,
        StatusCode::TOO_MANY_REQUESTS,
        "{}",
        reply.text()
    );
    assert_eq!(
        reply.json()["error"]["code"],
        "rate_limited",
        "{}",
        reply.text()
    );
    assert_eq!(
        reply.header(header::RETRY_AFTER).as_deref(),
        Some("1"),
        "{:?}",
        reply.headers
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_personal_token_downloads_no_file_of_a_client_without_ai_consent(pool: PgPool) {
    let data = DataDir::new("consent-download");
    let w = World::new(pool.clone(), &data).await;
    let key = w.acme_ticket("Screenshot of a refused client").await;
    let uploaded = files::upload(
        &w.app,
        Some(&w.acme_user),
        &key,
        "shot.png",
        files::PNG,
        None,
    )
    .await;
    assert_eq!(uploaded.status, StatusCode::CREATED, "{}", uploaded.text());
    let id = id_of(&uploaded.json());

    // The file of a ticket whose client has no AI consent is refused to a personal token (an AI-facing call), as every other
    // ticket read is (milestone M3-C, security review). The answer is `conflict`, not a missing file.
    let member_id: Uuid =
        sqlx::query_scalar("SELECT id FROM users WHERE email = 'member@taskel.test'")
            .fetch_one(&pool)
            .await
            .expect("the member exists");
    let token = work::personal_token(&pool, member_id).await;
    let refused = files::download(&w.app, Some(&token), id).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text());

    // The app's session of the same person is not limited.
    let shown = files::download(&w.app, Some(&w.member), id).await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.text());
    assert_eq!(shown.body, files::PNG);

    // With the client's consent, the token gets the file too.
    let acme: Uuid = sqlx::query_scalar("SELECT id FROM clients WHERE slug = 'acme'")
        .fetch_one(&pool)
        .await
        .expect("Acme exists");
    tickets::set_ai_consent(&pool, acme, true).await;
    let allowed = files::download(&w.app, Some(&token), id).await;
    assert_eq!(allowed.status, StatusCode::OK, "{}", allowed.text());
}

#[sqlx::test(migrations = "./migrations")]
async fn a_client_cannot_store_more_files_than_its_byte_cap_and_staff_are_not_capped(pool: PgPool) {
    let data = DataDir::new("byte-cap");
    let w = World::new(pool.clone(), &data).await;
    let cap = taskel_server::domain::attachments::MAX_STORED_BYTES_PER_CLIENT;
    let mib: i64 = 1024 * 1024;
    assert_eq!(cap, 1024 * mib, "the cap is 1 GiB");

    // Acme's files already take the cap less 10 MiB: 101 rows of 10 MiB and one of 4 MiB, as an upload would store them (SQL
    // fixture: the rows name no stored file, and the cap counts the rows).
    let holder = w.acme_ticket("Holder of the files").await;
    let holder_id = tickets::id_of(&pool, &holder).await;
    let acme: Uuid = sqlx::query_scalar("SELECT id FROM clients WHERE slug = 'acme'")
        .fetch_one(&pool)
        .await
        .expect("Acme exists");
    sqlx::query(
        "INSERT INTO attachments (id, ticket_id, file_name, content_type, size_bytes, storage_key) \
         SELECT gen_random_uuid(), $1, 'old.png', 'image/png', $2, gen_random_uuid()::text FROM generate_series(1, 101)",
    )
    .bind(holder_id)
    .bind(10 * mib)
    .execute(&pool)
    .await
    .expect("the rows are inserted");
    sqlx::query(
        "INSERT INTO attachments (id, ticket_id, file_name, content_type, size_bytes, storage_key) \
         VALUES (gen_random_uuid(), $1, 'rest.png', 'image/png', $2, gen_random_uuid()::text)",
    )
    .bind(holder_id)
    .bind(4 * mib)
    .execute(&pool)
    .await
    .expect("the last row is inserted");
    let held: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(a.size_bytes), 0)::bigint FROM attachments a JOIN tickets t ON t.id = a.ticket_id WHERE t.client_id = $1",
    )
    .bind(acme)
    .fetch_one(&pool)
    .await
    .expect("a sum");
    assert_eq!(held, cap - 10 * mib);

    // A file of 10 MiB reaches the cap exactly, and is accepted (a client's upload on another ticket).
    let second = w.acme_ticket("Second ticket").await;
    let filled = vec![b'a'; 10 * mib as usize];
    let fits = files::upload(
        &w.app,
        Some(&w.acme_user),
        &second,
        "notes.txt",
        &filled,
        None,
    )
    .await;
    assert_eq!(fits.status, StatusCode::CREATED, "{}", fits.text());

    // One byte more than the cap is refused for the client, and nothing is stored.
    let third = w.acme_ticket("Third ticket").await;
    let refused = files::upload(&w.app, Some(&w.acme_user), &third, "one.txt", b"x", None).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text());
    assert_eq!(
        data.stored_files().len(),
        1,
        "only the accepted file is on disk"
    );

    // Staff are not counted against the cap.
    let staff = files::upload(&w.app, Some(&w.member), &third, "staff.txt", b"staff", None).await;
    assert_eq!(staff.status, StatusCode::CREATED, "{}", staff.text());
}

#[sqlx::test(migrations = "./migrations")]
async fn a_refused_download_or_upload_is_answered_before_a_transfer_slot_is_taken(pool: PgPool) {
    let data = DataDir::new("refused-first");
    let state = AppState::new(
        pool.clone(),
        config_with(&[("TASKEL_DATA_DIR", data.as_str())]),
    );
    let app = build_app(state.clone());
    let acme = seed::client(&pool, "Acme", "acme").await;
    let globex = seed::client(&pool, "Globex", "globex").await;
    let acme_user = seed::bare_user(
        &pool,
        "user@acme.test",
        UserKind::Client,
        UserRole::ClientUser,
        Some(acme),
    )
    .await;
    let globex_user = seed::bare_user(
        &pool,
        "user@globex.test",
        UserKind::Client,
        UserRole::ClientUser,
        Some(globex),
    )
    .await;
    let acme_session = seed::session_for(&pool, acme_user).await;
    let globex_session = seed::session_for(&pool, globex_user).await;
    let key =
        tickets::key(&tickets::create(&app, &acme_session, tickets::bug("Refused first")).await);
    let uploaded = files::upload(
        &app,
        Some(&acme_session),
        &key,
        "shot.png",
        files::PNG,
        None,
    )
    .await;
    assert_eq!(uploaded.status, StatusCode::CREATED, "{}", uploaded.text());
    let id = id_of(&uploaded.json());

    // Every transfer slot is taken. A file or a ticket the caller may not see is `not_found` all the same, because the check
    // answers before a slot is asked for (milestone M4 security review, finding 1).
    let held = state
        .transfers
        .clone()
        .try_acquire_many_owned(MAX_TRANSFERS as u32)
        .expect("the slots are free");
    let hidden = files::download(&app, Some(&globex_session), id).await;
    assert_eq!(hidden.status, StatusCode::NOT_FOUND, "{}", hidden.text());
    let refused = files::upload(
        &app,
        Some(&globex_session),
        &key,
        "again.png",
        files::PNG,
        None,
    )
    .await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND, "{}", refused.text());
    // A file the caller may see still needs a slot.
    let busy = files::download(&app, Some(&acme_session), id).await;
    assert_busy(&busy);
    drop(held);
}

/// The application served on a spare loopback port, so that a test can send a request that stops halfway. The server runs until
/// the test ends.
async fn serve(app: Router) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a spare loopback port");
    let addr = listener.local_addr().expect("the address of the port");
    tokio::spawn(async move {
        axum::serve(listener, app).await.expect("the server runs");
    });
    addr
}

/// The declared size of a stalled upload: far more than the test sends, so the server keeps waiting for the body.
const STALLED_BODY_BYTES: usize = 1024 * 1024;

/// An upload of `key` as `token` that sends its head and the first bytes of its file, and then nothing more. The server keeps
/// reading the body, so the upload holds its transfer slot until the socket closes or the server gives up on it.
async fn stalled_upload(addr: SocketAddr, token: &str, key: &str) -> TcpStream {
    const BOUNDARY: &str = "stalled-upload";
    let head = format!(
        "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"shot.png\"\r\n\
         Content-Type: image/png\r\n\r\n"
    );
    let request = format!(
        "POST /api/v1/tickets/{key}/attachments HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {token}\r\n\
         Content-Type: multipart/form-data; boundary={BOUNDARY}\r\nContent-Length: {STALLED_BODY_BYTES}\r\n\r\n{head}"
    );
    let mut socket = TcpStream::connect(addr)
        .await
        .expect("the server accepts the connection");
    socket
        .write_all(request.as_bytes())
        .await
        .expect("the head is sent");
    socket
        .write_all(&files::PNG[..8])
        .await
        .expect("the start of the file is sent");
    socket
}

/// The status code of the answer that the server sends on `socket`, when it comes within `wait`.
async fn status_of(socket: &mut TcpStream, wait: Duration) -> Option<u16> {
    let mut answer = Vec::new();
    let read = async {
        let mut chunk = [0_u8; 256];
        while answer.len() < "HTTP/1.1 422".len() {
            match socket.read(&mut chunk).await {
                Ok(0) | Err(_) => break,
                Ok(count) => answer.extend_from_slice(&chunk[..count]),
            }
        }
    };
    timeout(wait, read).await.ok()?;
    let text = String::from_utf8_lossy(&answer).into_owned();
    text.strip_prefix("HTTP/1.1 ")?.get(..3)?.parse().ok()
}

/// Waits until `user` holds `count` transfers. A stalled upload takes its share when its handler runs, so a test waits for the
/// shares before it asks for more: a request in between could take a share that a stalled upload then has to be refused for.
async fn held_by(state: &AppState, user: Uuid, count: usize) {
    for _ in 0..500 {
        if state.user_transfers.held(user) == count {
            return;
        }
        sleep(Duration::from_millis(20)).await;
    }
    panic!(
        "the user holds {} transfers, not {count}",
        state.user_transfers.held(user)
    );
}

/// Asks for the download of `id` as `token` until the server serves it, which happens once the user's share is free again.
async fn served_download(app: &Router, token: &str, id: Uuid) {
    for _ in 0..500 {
        let reply = files::download(app, Some(token), id).await;
        if reply.status == StatusCode::OK {
            return;
        }
        sleep(Duration::from_millis(20)).await;
    }
    panic!("the share of the user never came back");
}

#[sqlx::test(migrations = "./migrations")]
async fn one_user_holds_no_more_transfers_than_its_share_and_the_others_are_served(pool: PgPool) {
    let data = DataDir::new("user-share");
    let state = AppState::new(
        pool.clone(),
        config_with(&[("TASKEL_DATA_DIR", data.as_str())]),
    );
    let app = build_app(state.clone());
    let addr = serve(app.clone()).await;
    let acme = seed::client(&pool, "Acme", "acme").await;
    let acme_user = seed::bare_user(
        &pool,
        "user@acme.test",
        UserKind::Client,
        UserRole::ClientUser,
        Some(acme),
    )
    .await;
    let acme_session = seed::session_for(&pool, acme_user).await;
    let admin_id = seed::bare_user(
        &pool,
        "admin@taskel.test",
        UserKind::Staff,
        UserRole::Admin,
        None,
    )
    .await;
    let admin = seed::session_for(&pool, admin_id).await;
    let key = tickets::key(&tickets::create(&app, &acme_session, tickets::bug("Shares")).await);
    let uploaded = files::upload(
        &app,
        Some(&acme_session),
        &key,
        "shot.png",
        files::PNG,
        None,
    )
    .await;
    assert_eq!(uploaded.status, StatusCode::CREATED, "{}", uploaded.text());
    let id = id_of(&uploaded.json());

    // The user takes its whole share with uploads that stop after their first bytes (milestone M4 security review, finding 1).
    let mut stalled = Vec::new();
    for _ in 0..MAX_TRANSFERS_PER_USER {
        stalled.push(stalled_upload(addr, &acme_session, &key).await);
    }
    // The stalled uploads take the share once their handlers run, so the test waits for it. Then the user's own transfers are
    // refused at once, with `Retry-After`, and the other users are served.
    held_by(&state, acme_user, MAX_TRANSFERS_PER_USER).await;
    assert_busy(&files::download(&app, Some(&acme_session), id).await);
    let refused = files::upload(
        &app,
        Some(&acme_session),
        &key,
        "again.png",
        files::PNG,
        None,
    )
    .await;
    assert_busy(&refused);
    let shown = files::download(&app, Some(&admin), id).await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.text());

    // When the stalled uploads go away, the share comes back.
    drop(stalled);
    served_download(&app, &acme_session, id).await;
}

#[sqlx::test(migrations = "./migrations")]
async fn a_stalled_upload_gives_its_slot_back_at_the_deadline(pool: PgPool) {
    let data = DataDir::new("deadline");
    let mut state = AppState::new(
        pool.clone(),
        config_with(&[("TASKEL_DATA_DIR", data.as_str())]),
    );
    state.upload_body_timeout = Duration::from_millis(300);
    let app = build_app(state.clone());
    let addr = serve(app.clone()).await;
    let acme = seed::client(&pool, "Acme", "acme").await;
    let acme_user = seed::bare_user(
        &pool,
        "user@acme.test",
        UserKind::Client,
        UserRole::ClientUser,
        Some(acme),
    )
    .await;
    let session = seed::session_for(&pool, acme_user).await;
    let key = tickets::key(&tickets::create(&app, &session, tickets::bug("Deadline")).await);

    // The body never completes. The answer comes at the deadline as a validation error on the file, and the handler has given its
    // slot back before that answer is written.
    let mut socket = stalled_upload(addr, &session, &key).await;
    assert_eq!(
        status_of(&mut socket, Duration::from_secs(10)).await,
        Some(422),
        "the stalled upload is answered at the deadline"
    );
    assert!(
        state
            .transfers
            .clone()
            .try_acquire_many_owned(MAX_TRANSFERS as u32)
            .is_ok(),
        "the stalled upload kept its transfer slot"
    );
    assert!(
        data.stored_files().is_empty(),
        "nothing is stored for a stalled upload"
    );
}

/// A ticket of Acme that its client user has closed (milestone M6-0S, item 2). Returns its key.
async fn closed_acme_ticket(w: &World) -> String {
    let closed = w.acme_ticket("Closed ticket").await;
    let closing = work::call(
        &w.app,
        "PATCH",
        &format!("/api/v1/tickets/{closed}"),
        Some(&w.acme_user),
        Some(json!({ "status": "closed" })),
    )
    .await;
    assert_eq!(closing.status, StatusCode::OK, "{}", closing.text());
    closed
}

#[sqlx::test(migrations = "./migrations")]
async fn a_refused_target_is_answered_before_its_file_is_inspected_and_writes_no_file(
    pool: PgPool,
) {
    // Milestone M6-0S, item 2: the checks that need no file run before the file is inspected, so a refused upload is answered by
    // its refusal and writes nothing. The HTTP route answers the same before the body is read; this is the domain's own order.
    let data = DataDir::new("target-first");
    let w = World::new(pool.clone(), &data).await;
    let closed = closed_acme_ticket(&w).await;
    let actor = seed::actor(&pool, &w.acme_user).await;

    let refused = attachments::upload(
        &pool,
        std::path::Path::new(data.as_str()),
        &actor,
        &closed,
        None,
        Some(UploadedFile {
            file_name: "empty.txt".to_owned(),
            bytes: Vec::new(),
        }),
        Utc::now(),
    )
    .await;
    assert!(
        matches!(refused, Err(AppError::Conflict(_))),
        "a closed ticket is refused before the empty file is: {refused:?}"
    );
    assert!(
        data.stored_files().is_empty(),
        "a refused upload writes no file"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_file_whose_row_cannot_be_written_is_removed_from_the_disk(pool: PgPool) {
    // The file is stored before its row is written. When the row cannot be written, the answer is an internal error and the stored
    // file is removed again (milestone M6-0S, item 2).
    let data = DataDir::new("row-fails");
    let w = World::new(pool.clone(), &data).await;
    let key = w.acme_ticket("Row fails").await;
    sqlx::query(
        "CREATE FUNCTION refuse_attachment_row() RETURNS trigger AS $$ \
         BEGIN RAISE EXCEPTION 'forced for the test'; END $$ LANGUAGE plpgsql",
    )
    .execute(&pool)
    .await
    .expect("the function is created");
    sqlx::query(
        "CREATE TRIGGER refuse_attachment_row BEFORE INSERT ON attachments \
         FOR EACH ROW EXECUTE FUNCTION refuse_attachment_row()",
    )
    .execute(&pool)
    .await
    .expect("the trigger is created");
    let actor = seed::actor(&pool, &w.acme_user).await;

    let failed = attachments::upload(
        &pool,
        std::path::Path::new(data.as_str()),
        &actor,
        &key,
        None,
        Some(UploadedFile {
            file_name: "shot.png".to_owned(),
            bytes: files::PNG.to_vec(),
        }),
        Utc::now(),
    )
    .await;
    assert!(failed.is_err(), "the row is refused: {failed:?}");
    assert!(data.stored_files().is_empty(), "the stored file is removed");
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM attachments")
        .fetch_one(&pool)
        .await
        .expect("a count");
    assert_eq!(rows, 0);
}

#[sqlx::test(migrations = "./migrations")]
async fn the_first_upload_stamps_its_folder_and_another_installations_folder_refuses_a_file(
    pool: PgPool,
) {
    // Milestone M7 review, second read: the first file of a database stamps the folder with its installation. A folder stamped by
    // another installation refuses the file as an internal error and writes none, because that installation's sweep would move it.
    let data = DataDir::new("stamp-first");
    let w = World::new(pool.clone(), &data).await;
    let key = w.acme_ticket("First file").await;
    let folder = std::path::Path::new(data.as_str()).join("attachments");
    assert!(!folder.exists(), "no folder before the first upload");

    let first = files::upload(
        &w.app,
        Some(&w.acme_user),
        &key,
        "first.png",
        files::PNG,
        None,
    )
    .await;
    assert_eq!(first.status, StatusCode::CREATED, "{}", first.text());
    let id: Uuid = sqlx::query_scalar("SELECT id FROM installation")
        .fetch_one(&pool)
        .await
        .expect("the installation of the database");
    assert_eq!(
        std::fs::read_to_string(folder.join(".installation")).expect("the stamp"),
        id.to_string(),
        "the first upload stamps the folder with this installation"
    );
    assert_eq!(
        data.stored_files().len(),
        1,
        "the stamp is not a stored file"
    );

    // Another installation's folder, with its stamp.
    let other = DataDir::new("stamp-foreign-upload");
    let foreign = "0196f1e2-0000-7000-8000-000000000003";
    let other_folder = std::path::Path::new(other.as_str()).join("attachments");
    std::fs::create_dir_all(&other_folder).expect("the folder exists");
    std::fs::write(other_folder.join(".installation"), foreign).expect("the stamp is written");
    let app = app_with(pool.clone(), &[("TASKEL_DATA_DIR", other.as_str())]);
    let refused = files::upload(
        &app,
        Some(&w.acme_user),
        &key,
        "second.png",
        files::PNG,
        None,
    )
    .await;
    assert_eq!(
        refused.status,
        StatusCode::INTERNAL_SERVER_ERROR,
        "{}",
        refused.text()
    );
    assert_eq!(refused.json()["error"]["code"], "internal");
    assert!(
        other.stored_files().is_empty(),
        "the refused file is not written"
    );
    assert_eq!(
        std::fs::read_to_string(other_folder.join(".installation")).expect("the stamp"),
        foreign,
        "the stamp of the other installation is not replaced"
    );
}
