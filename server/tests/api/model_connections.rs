//! Integration tests of the model connections (milestone M6-S, docs/milestones/M6-assistant.md, "Tests" → "Connections and
//! settings"): every endpoint for each kind of caller, the sealed keys, what the answers and the logs never hold, the custom
//! address, the connection test against the stand-in for each result, its rate limit, and the removal of a connection in use.

use std::{
    io,
    net::{Ipv4Addr, SocketAddr, TcpListener},
    sync::{Arc, Mutex, OnceLock},
};

use axum::{
    Router,
    http::{StatusCode, header},
};
use serde_json::{Value, json};
use sqlx::PgPool;
use taskel_server::domain::common::UserRole;
use taskel_standin::{Profile, StandIn};
use tracing_subscriber::fmt::MakeWriter;
use uuid::Uuid;

use crate::common::{self, app, app_with, bare, seed, send, work};

/// A key the stand-in accepts: none of its words (`invalid`, `limited`, `broken`) is in it.
const KEY: &str = "sk-valid-stand-in-key-1234";

/// A second master key, for the test that changes it.
const OTHER_SECRET_KEY: &str = "QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE=";

/// The token of an administrator, and that administrator's id.
async fn admin(pool: &PgPool) -> (Uuid, String) {
    let id = seed::staff(pool, "owner@example.test", UserRole::Admin).await;
    (id, seed::session_for(pool, id).await)
}

/// Creates a connection and answers the created connection.
async fn create(
    app: &Router,
    token: &str,
    label: &str,
    provider: &str,
    key: &str,
    base: Option<&str>,
) -> Value {
    let mut body = json!({ "label": label, "provider": provider, "api_key": key });
    if let Some(base) = base {
        body["base_url"] = json!(base);
    }
    let reply = send(
        app.clone(),
        common::json(
            "POST",
            "/api/v1/admin/model-connections",
            Some(token),
            &body,
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
    reply.json()
}

/// Runs the connection test and answers its reply.
async fn test_connection(app: &Router, token: &str, id: &str) -> common::Reply {
    send(
        app.clone(),
        bare(
            "POST",
            &format!("/api/v1/admin/model-connections/{id}/test"),
            Some(token),
        ),
    )
    .await
}

/// A loopback address where nothing listens: a connection pointed at it is unreachable.
fn closed_port_address() -> String {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a free port");
    let port = listener.local_addr().expect("the port").port();
    drop(listener);
    format!("http://127.0.0.1:{port}")
}

/// A log writer that keeps everything in memory, for the test that reads what the server logs.
#[derive(Clone, Default)]
pub(crate) struct Logs(pub(crate) Arc<Mutex<Vec<u8>>>);

impl io::Write for Logs {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0
            .lock()
            .expect("the log buffer")
            .extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Logs {
    type Writer = Logs;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

/// The log lines of this test process. The first use installs a global subscriber that keeps INFO and above in memory; a test
/// that installs its own scoped subscriber (`web_csp`) is not affected. A scoped subscriber here would race with the callsite
/// interest that tracing caches per log line, so the capture is global.
pub(crate) fn captured_logs() -> Logs {
    static LOGS: OnceLock<Logs> = OnceLock::new();
    LOGS.get_or_init(|| {
        let logs = Logs::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(logs.clone())
            .with_max_level(tracing::Level::INFO)
            .with_ansi(false)
            .finish();
        // Refused only when another global subscriber exists, which the probe in the test then reports.
        let _ = tracing::subscriber::set_global_default(subscriber);
        logs
    })
    .clone()
}

#[sqlx::test(migrations = "./migrations")]
async fn an_administrator_with_a_session_manages_the_connections(pool: PgPool) {
    let (_, token) = admin(&pool).await;
    let app = app(pool.clone());

    let created = create(&app, &token, "Meta main", "meta", KEY, None).await;
    assert_eq!(created["key_hint"], "1234", "the last four characters");
    assert_eq!(created["key_readable"], true);
    assert_eq!(created["in_use"], false);
    assert!(created["last_test_result"].is_null());
    assert!(
        created.get("api_key").is_none(),
        "the key is never answered"
    );
    let id = created["id"].as_str().expect("the id").to_owned();

    let listed = send(
        app.clone(),
        bare(
            "GET",
            "/api/v1/admin/model-connections",
            Some(token.as_str()),
        ),
    )
    .await;
    assert_eq!(listed.status, StatusCode::OK);
    assert_eq!(listed.json()["total"], 1);
    assert_eq!(listed.json()["items"][0]["label"], "Meta main");

    let patched = send(
        app.clone(),
        common::json(
            "PATCH",
            &format!("/api/v1/admin/model-connections/{id}"),
            Some(token.as_str()),
            &json!({ "label": "Meta spare", "api_key": "sk-another-key-9876" }),
        ),
    )
    .await;
    assert_eq!(patched.status, StatusCode::OK, "{}", patched.text());
    assert_eq!(patched.json()["label"], "Meta spare");
    assert_eq!(
        patched.json()["key_hint"],
        "9876",
        "a new key moves the hint"
    );

    let deleted = send(
        app.clone(),
        bare(
            "DELETE",
            &format!("/api/v1/admin/model-connections/{id}"),
            Some(token.as_str()),
        ),
    )
    .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    let listed = send(
        app,
        bare(
            "GET",
            "/api/v1/admin/model-connections",
            Some(token.as_str()),
        ),
    )
    .await;
    assert_eq!(listed.json()["total"], 0);
}

#[sqlx::test(migrations = "./migrations")]
async fn members_clients_personal_tokens_and_other_bearers_get_no_access(pool: PgPool) {
    let (admin_id, admin_token) = admin(&pool).await;
    let app = app(pool.clone());
    let created = create(&app, &admin_token, "Meta main", "meta", KEY, None).await;
    let id = created["id"].as_str().expect("the id").to_owned();

    let member = seed::staff(&pool, "member@example.test", UserRole::Member).await;
    let member_token = seed::session_for(&pool, member).await;
    let client = seed::client(&pool, "Acme", "acme").await;
    let client_user = seed::client_user(
        &pool,
        client,
        "ana@acme.example.test",
        UserRole::ClientAdmin,
    )
    .await;
    let client_token = seed::session_for(&pool, client_user).await;
    let personal = work::personal_token(&pool, admin_id).await;
    let oauth_like = format!("qda_{}", "A".repeat(43));

    let endpoints: [(&str, String, Option<Value>); 7] = [
        ("GET", "/api/v1/admin/model-connections".to_owned(), None),
        (
            "POST",
            "/api/v1/admin/model-connections".to_owned(),
            Some(json!({ "label": "Intruder", "provider": "meta", "api_key": KEY })),
        ),
        (
            "PATCH",
            format!("/api/v1/admin/model-connections/{id}"),
            Some(json!({ "label": "Changed" })),
        ),
        (
            "DELETE",
            format!("/api/v1/admin/model-connections/{id}"),
            None,
        ),
        (
            "POST",
            format!("/api/v1/admin/model-connections/{id}/test"),
            None,
        ),
        ("GET", "/api/v1/admin/assistant".to_owned(), None),
        (
            "PUT",
            "/api/v1/admin/assistant".to_owned(),
            Some(
                json!({ "connection_id": null, "model": "", "effort": "low", "allow_training": false }),
            ),
        ),
    ];
    let callers: [(&str, Option<&str>, StatusCode); 6] = [
        (
            "a member",
            Some(member_token.as_str()),
            StatusCode::FORBIDDEN,
        ),
        (
            "a client user",
            Some(client_token.as_str()),
            StatusCode::FORBIDDEN,
        ),
        (
            "a personal token of an administrator",
            Some(personal.as_str()),
            StatusCode::FORBIDDEN,
        ),
        (
            "an OAuth-style bearer",
            Some(oauth_like.as_str()),
            StatusCode::UNAUTHORIZED,
        ),
        ("no bearer", None, StatusCode::UNAUTHORIZED),
        (
            "an unknown bearer",
            Some("qds_unknown"),
            StatusCode::UNAUTHORIZED,
        ),
    ];
    for (who, token, expected) in callers {
        for (method, uri, body) in &endpoints {
            let request = match body {
                Some(body) => common::json(method, uri, token, body),
                None => bare(method, uri, token),
            };
            let reply = send(app.clone(), request).await;
            assert_eq!(
                reply.status,
                expected,
                "{who} on {method} {uri}: {}",
                reply.text()
            );
        }
    }

    let listed = send(
        app,
        bare(
            "GET",
            "/api/v1/admin/model-connections",
            Some(admin_token.as_str()),
        ),
    )
    .await;
    assert_eq!(
        listed.json()["total"],
        1,
        "no refused call changed anything"
    );
    assert_eq!(listed.json()["items"][0]["label"], "Meta main");
}

#[sqlx::test(migrations = "./migrations")]
async fn no_answer_activity_row_or_log_line_holds_the_key(pool: PgPool) {
    let standin = StandIn::start(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
        .await
        .expect("the stand-in starts");
    let secret = "sk-secret-marker-4321";
    let logs = captured_logs();

    async {
        // A probe of the capture: without it, a check that the logs hold no key would pass on an empty capture.
        tracing::warn!(
            probe = "capture-check",
            "the log capture of this test is on"
        );
        let (_, token) = admin(&pool).await;
        let base = standin.base_url();
        let app = app_with(
            pool.clone(),
            &[("TASKEL_ASSISTANT_CUSTOM_ORIGINS", base.as_str())],
        );
        let created = create(
            &app,
            &token,
            "Secret check",
            "meta",
            secret,
            Some(base.as_str()),
        )
        .await;
        assert_eq!(created["key_hint"], "4321");
        let id = created["id"].as_str().expect("the id").to_owned();

        let mut answers = vec![created.to_string()];
        let updated = send(
            app.clone(),
            common::json(
                "PATCH",
                &format!("/api/v1/admin/model-connections/{id}"),
                Some(token.as_str()),
                &json!({ "api_key": "sk-replaced-marker-8765" }),
            ),
        )
        .await;
        answers.push(updated.text());
        let tested = test_connection(&app, &token, &id).await;
        assert_eq!(
            tested.json()["result"],
            "ok",
            "the replaced key has no word the stand-in refuses"
        );
        answers.push(tested.text());
        answers.push(
            send(
                app.clone(),
                bare(
                    "GET",
                    "/api/v1/admin/model-connections",
                    Some(token.as_str()),
                ),
            )
            .await
            .text(),
        );
        answers.push(
            send(
                app.clone(),
                bare(
                    "GET",
                    "/api/v1/activity?entity_type=model_connection",
                    Some(token.as_str()),
                ),
            )
            .await
            .text(),
        );
        answers.push(
            send(
                app,
                bare("GET", "/api/v1/admin/assistant", Some(token.as_str())),
            )
            .await
            .text(),
        );
        for answer in &answers {
            assert!(
                !answer.contains(secret),
                "an answer holds the key: {answer}"
            );
        }
    }
    .await;

    let logged = String::from_utf8_lossy(&logs.0.lock().expect("the log buffer")).into_owned();
    assert!(
        logged.contains("capture-check"),
        "the capture holds the probe, so the check below means something: {logged}"
    );
    assert!(
        !logged.contains(secret),
        "a log line holds the key: {logged}"
    );
    assert!(
        !logged.contains("sk-replaced-marker"),
        "a log line holds the replaced key: {logged}"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_same_key_stored_twice_gives_different_ciphertexts(pool: PgPool) {
    let (_, token) = admin(&pool).await;
    let app = app(pool.clone());
    create(&app, &token, "First", "meta", KEY, None).await;
    create(&app, &token, "Second", "meta", KEY, None).await;

    let rows: Vec<(Vec<u8>, Vec<u8>)> = sqlx::query_as(
        "SELECT api_key_ciphertext, api_key_nonce FROM model_connections ORDER BY label",
    )
    .fetch_all(&pool)
    .await
    .expect("the rows are read");

    assert_eq!(rows.len(), 2);
    assert_ne!(rows[0].0, rows[1].0, "a fresh nonce for each value");
    assert_ne!(rows[0].1, rows[1].1);
    assert!(
        !rows[0]
            .0
            .windows(KEY.len())
            .any(|window| window == KEY.as_bytes()),
        "the stored value holds no plain key"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_changed_master_key_makes_the_connection_unreadable_and_the_assistant_off(pool: PgPool) {
    let (_, token) = admin(&pool).await;
    let app = app(pool.clone());
    let connection = create(&app, &token, "Meta main", "meta", KEY, None).await;
    let chosen = send(
        app.clone(),
        common::json(
            "PUT",
            "/api/v1/admin/assistant",
            Some(token.as_str()),
            &json!({ "connection_id": connection["id"], "model": "muse-ember-1.0", "effort": "low", "allow_training": false }),
        ),
    )
    .await;
    assert_eq!(chosen.status, StatusCode::OK);

    let other = app_with(pool.clone(), &[("TASKEL_SECRET_KEY", OTHER_SECRET_KEY)]);
    let listed = send(
        other.clone(),
        bare(
            "GET",
            "/api/v1/admin/model-connections",
            Some(token.as_str()),
        ),
    )
    .await;
    assert_eq!(listed.status, StatusCode::OK, "the server still answers");
    assert_eq!(listed.json()["items"][0]["key_readable"], false);
    let settings = send(
        other,
        bare("GET", "/api/v1/admin/assistant", Some(token.as_str())),
    )
    .await;
    assert_eq!(settings.status, StatusCode::OK);
    assert_eq!(settings.json()["available"], false);
    assert_eq!(settings.json()["reason"], "key_unreadable");
}

#[sqlx::test(migrations = "./migrations")]
async fn a_custom_address_must_be_a_listed_origin_and_loopback_or_https(pool: PgPool) {
    let (_, token) = admin(&pool).await;
    let plain = app(pool.clone());
    let refused = send(
        plain,
        common::json(
            "POST",
            "/api/v1/admin/model-connections",
            Some(token.as_str()),
            &json!({ "label": "Custom", "provider": "meta", "api_key": KEY, "base_url": "https://models.example.com" }),
        ),
    )
    .await;
    assert_eq!(
        refused.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "with no origin listed"
    );
    assert!(refused.json()["error"]["fields"]["base_url"].is_string());

    // The operator lists the origins that a connection may carry. A loopback origin is listed as its literal address.
    let open = app_with(
        pool.clone(),
        &[(
            "TASKEL_ASSISTANT_CUSTOM_ORIGINS",
            "http://127.0.0.1:8799,https://models.example.com",
        )],
    );
    for bad in [
        "http://models.example.com",
        "https://models.example.com/v1",
        "ftp://localhost",
        "https://user:pass@models.example.com",
        "http://192.168.10.5:8799",
        "http://localhost:8799",
        "https://unlisted.example.com",
        "https://10.0.0.5",
        "http://127.0.0.1:9",
    ] {
        let reply = send(
            open.clone(),
            common::json(
                "POST",
                "/api/v1/admin/model-connections",
                Some(token.as_str()),
                &json!({ "label": format!("bad {bad}"), "provider": "meta", "api_key": KEY, "base_url": bad }),
            ),
        )
        .await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
        assert!(
            reply.json()["error"]["fields"]["base_url"].is_string(),
            "{bad}"
        );
    }

    let local = create(
        &open,
        &token,
        "Local",
        "meta",
        KEY,
        Some("http://127.0.0.1:8799/"),
    )
    .await;
    assert_eq!(
        local["base_url"], "http://127.0.0.1:8799",
        "stored as an origin"
    );
    let remote = create(
        &open,
        &token,
        "Remote",
        "anthropic",
        KEY,
        Some("https://models.example.com"),
    )
    .await;
    assert_eq!(remote["base_url"], "https://models.example.com");
}

#[sqlx::test(migrations = "./migrations")]
async fn the_test_call_answers_each_result_of_the_stand_in(pool: PgPool) {
    let standin = StandIn::start(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
        .await
        .expect("the stand-in starts");
    let base = standin.base_url();
    let closed = closed_port_address();
    let (_, token) = admin(&pool).await;
    let origins = format!("{base},{closed}");
    let app = app_with(
        pool.clone(),
        &[("TASKEL_ASSISTANT_CUSTOM_ORIGINS", origins.as_str())],
    );

    let cases = [
        ("valid", "meta", "sk-valid-stand-in-key-1234", "ok"),
        (
            "refused",
            "meta",
            "sk-invalid-stand-in-key-1234",
            "invalid_key",
        ),
        (
            "limited",
            "meta",
            "sk-limited-stand-in-key-1234",
            "rate_limited",
        ),
        ("broken", "meta", "sk-broken-stand-in-key-1234", "error"),
    ];
    for (label, provider, key, expected) in cases {
        let connection = create(&app, &token, label, provider, key, Some(base.as_str())).await;
        let id = connection["id"].as_str().expect("the id");
        let reply = test_connection(&app, &token, id).await;
        assert_eq!(reply.status, StatusCode::OK, "{label}: {}", reply.text());
        assert_eq!(reply.json()["result"], expected, "{label}");
        let body = reply.json();
        let keys: Vec<&str> = body
            .as_object()
            .expect("an object")
            .keys()
            .map(String::as_str)
            .collect();
        if expected == "ok" {
            let models = reply.json()["models"].clone();
            assert!(
                models
                    .as_array()
                    .expect("models")
                    .iter()
                    .any(|model| model["id"] == "muse-spark-1.3-contributor"
                        && model["trains_on_content"] == true)
            );
            assert!(
                models
                    .as_array()
                    .expect("models")
                    .iter()
                    .any(|model| model["id"] == "muse-ember-1.0"
                        && model["trains_on_content"] == false)
            );
        } else {
            assert_eq!(
                keys,
                vec!["result"],
                "a refusal carries no model list: {label}"
            );
        }
    }

    let unreachable = create(
        &app,
        &token,
        "Unreachable",
        "meta",
        "sk-valid-stand-in-key-1234",
        Some(closed.as_str()),
    )
    .await;
    let reply = test_connection(&app, &token, unreachable["id"].as_str().expect("the id")).await;
    assert_eq!(reply.json()["result"], "unreachable");

    let claude = create(
        &app,
        &token,
        "Claude",
        "anthropic",
        KEY,
        Some(base.as_str()),
    )
    .await;
    let reply = test_connection(&app, &token, claude["id"].as_str().expect("the id")).await;
    assert_eq!(reply.json()["result"], "ok");
    assert!(
        reply.json()["models"]
            .as_array()
            .expect("models")
            .iter()
            .any(|model| model["id"] == "claude-opus-5-5" && model["trains_on_content"] == false)
    );

    let requests = standin.requests();
    let meta = requests
        .iter()
        .find(|request| request.profile == Profile::Meta)
        .expect("a Meta request");
    assert_eq!(meta.path, "/v1/models");
    assert_eq!(meta.query.as_deref(), Some("limit=100"));
    assert!(meta.headers.iter().any(
        |(name, value)| name == "authorization" && value == "Bearer sk-valid-stand-in-key-1234"
    ));
    let anthropic = requests
        .iter()
        .find(|request| request.profile == Profile::Anthropic)
        .expect("an Anthropic request");
    assert!(
        anthropic
            .headers
            .iter()
            .any(|(name, value)| name == "x-api-key" && value == KEY)
    );
    assert!(
        anthropic
            .headers
            .iter()
            .any(|(name, value)| name == "anthropic-version" && value == "2026-10-21")
    );
    assert!(
        !anthropic
            .headers
            .iter()
            .any(|(name, _)| name == "authorization"),
        "the Anthropic profile sends no bearer"
    );

    let listed = send(
        app.clone(),
        bare(
            "GET",
            "/api/v1/admin/model-connections?limit=100",
            Some(token.as_str()),
        ),
    )
    .await;
    let listed_body = listed.json();
    let results: Vec<&Value> = listed_body["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| &item["last_test_result"])
        .collect();
    assert!(
        results.iter().all(|result| !result.is_null()),
        "every tested connection keeps its result"
    );
    let activity = send(
        app,
        bare(
            "GET",
            "/api/v1/activity?entity_type=model_connection",
            Some(token.as_str()),
        ),
    )
    .await;
    assert!(
        activity.json()["items"]
            .as_array()
            .expect("items")
            .iter()
            .any(|item| item["action"] == "model_connection.tested")
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_test_call_of_a_gemini_connection_reads_its_openai_list_and_marks_every_model(
    pool: PgPool,
) {
    let standin = StandIn::start(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
        .await
        .expect("the stand-in starts");
    let base = standin.base_url();
    let (_, token) = admin(&pool).await;
    let app = app_with(
        pool.clone(),
        &[("TASKEL_ASSISTANT_CUSTOM_ORIGINS", base.as_str())],
    );

    let gemini = create(&app, &token, "Gemini", "gemini", KEY, Some(base.as_str())).await;
    assert_eq!(gemini["provider"], "gemini");
    let reply = test_connection(&app, &token, gemini["id"].as_str().expect("the id")).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    assert_eq!(reply.json()["result"], "ok");
    let body = reply.json();
    let models = body["models"].as_array().expect("models");
    let ids: Vec<&str> = models
        .iter()
        .filter_map(|model| model["id"].as_str())
        .collect();
    assert_eq!(ids, taskel_standin::GEMINI_MODELS);
    assert!(
        models
            .iter()
            .all(|model| model["trains_on_content"] == true),
        "the free tier trains on the content, and the server cannot see the tier: every Gemini model is marked"
    );

    // Google refuses a key with 400 and the reason API_KEY_INVALID: the test reads that as a refused key.
    for (label, key, expected) in [
        (
            "Gemini refused",
            "sk-invalid-stand-in-key-1234",
            "invalid_key",
        ),
        (
            "Gemini limited",
            "sk-limited-stand-in-key-1234",
            "rate_limited",
        ),
        ("Gemini broken", "sk-broken-stand-in-key-1234", "error"),
    ] {
        let connection = create(&app, &token, label, "gemini", key, Some(base.as_str())).await;
        let reply = test_connection(&app, &token, connection["id"].as_str().expect("the id")).await;
        assert_eq!(reply.json()["result"], expected, "{label}");
    }

    let requests = standin.requests();
    let listed = requests
        .iter()
        .find(|request| request.profile == Profile::Gemini)
        .expect("a Gemini request");
    assert_eq!(listed.method, "GET");
    assert_eq!(listed.path, "/v1beta/openai/models");
    assert_eq!(
        listed.query, None,
        "Gemini's documentation lists no query for its model list"
    );
    assert!(
        listed
            .headers
            .iter()
            .any(|(name, value)| name == "authorization" && value == &format!("Bearer {KEY}"))
    );
    assert!(
        !listed
            .headers
            .iter()
            .any(|(name, _)| name == "x-api-key" || name == "anthropic-version"),
        "the Gemini profile sends the bearer only"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_test_call_is_limited_to_ten_per_administrator_per_minute(pool: PgPool) {
    let (_, token) = admin(&pool).await;
    let closed = closed_port_address();
    let app = app_with(
        pool.clone(),
        &[("TASKEL_ASSISTANT_CUSTOM_ORIGINS", closed.as_str())],
    );
    let connection = create(&app, &token, "Quick", "meta", KEY, Some(closed.as_str())).await;
    let id = connection["id"].as_str().expect("the id").to_owned();

    for attempt in 1..=10 {
        let reply = test_connection(&app, &token, &id).await;
        assert_eq!(reply.status, StatusCode::OK, "attempt {attempt}");
    }
    let refused = test_connection(&app, &token, &id).await;
    assert_eq!(refused.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(refused.json()["error"]["code"], "rate_limited");
    assert!(
        refused.header(header::RETRY_AFTER).is_some(),
        "Retry-After is set"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn an_address_the_operator_no_longer_lists_is_never_called(pool: PgPool) {
    let standin = StandIn::start(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
        .await
        .expect("the stand-in starts");
    let base = standin.base_url();
    let (_, token) = admin(&pool).await;
    // The operator listed the stand-in's origin when the connection was saved, with a key the stand-in would accept.
    let listed = app_with(
        pool.clone(),
        &[("TASKEL_ASSISTANT_CUSTOM_ORIGINS", base.as_str())],
    );
    let created = create(
        &listed,
        &token,
        "Stand-in",
        "meta",
        KEY,
        Some(base.as_str()),
    )
    .await;
    let id = created["id"].as_str().expect("the id").to_owned();
    assert_eq!(created["base_url"], base.as_str());

    // The operator takes the origin off the list and restarts the server. The stored address is checked again at the next call:
    // the call is refused, nothing reaches the address, and the key is not sent to it.
    let unlisted = app_with(pool.clone(), &[]);
    let before = standin.requests().len();
    let tested = test_connection(&unlisted, &token, &id).await;
    assert_eq!(tested.status, StatusCode::OK, "{}", tested.text());
    assert_eq!(tested.json()["result"], "error");
    assert!(tested.json().get("models").is_none(), "no model list");
    assert_eq!(
        standin.requests().len(),
        before,
        "an unlisted address receives no request"
    );
    let shown = send(
        unlisted.clone(),
        bare("GET", "/api/v1/admin/model-connections", Some(&token)),
    )
    .await;
    assert_eq!(
        shown.json()["items"][0]["base_url"],
        base.as_str(),
        "the stored address is still shown to the administrator"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn removing_the_connection_in_use_is_refused_until_another_is_chosen(pool: PgPool) {
    let (_, token) = admin(&pool).await;
    let app = app(pool.clone());
    let connection = create(&app, &token, "Meta main", "meta", KEY, None).await;
    let id = connection["id"].as_str().expect("the id").to_owned();
    let chosen = send(
        app.clone(),
        common::json(
            "PUT",
            "/api/v1/admin/assistant",
            Some(token.as_str()),
            &json!({ "connection_id": id, "model": "muse-ember-1.0", "effort": "low", "allow_training": false }),
        ),
    )
    .await;
    assert_eq!(chosen.status, StatusCode::OK);

    let refused = send(
        app.clone(),
        bare(
            "DELETE",
            &format!("/api/v1/admin/model-connections/{id}"),
            Some(token.as_str()),
        ),
    )
    .await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text());
    assert_eq!(refused.json()["error"]["code"], "conflict");

    let switched_off = send(
        app.clone(),
        common::json(
            "PUT",
            "/api/v1/admin/assistant",
            Some(token.as_str()),
            &json!({ "connection_id": null, "model": "", "effort": "low", "allow_training": false }),
        ),
    )
    .await;
    assert_eq!(switched_off.status, StatusCode::OK);
    let removed = send(
        app,
        bare(
            "DELETE",
            &format!("/api/v1/admin/model-connections/{id}"),
            Some(token.as_str()),
        ),
    )
    .await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT);
}

#[sqlx::test(migrations = "./migrations")]
async fn the_connection_fields_are_checked_and_the_label_is_unique(pool: PgPool) {
    let (_, token) = admin(&pool).await;
    let app = app(pool.clone());
    create(&app, &token, "Meta main", "meta", KEY, None).await;

    let duplicate = send(
        app.clone(),
        common::json(
            "POST",
            "/api/v1/admin/model-connections",
            Some(token.as_str()),
            &json!({ "label": "Meta main", "provider": "meta", "api_key": KEY }),
        ),
    )
    .await;
    assert_eq!(duplicate.status, StatusCode::CONFLICT);

    for body in [
        json!({ "label": "Short key", "provider": "meta", "api_key": "short" }),
        json!({ "label": "Spaced key", "provider": "meta", "api_key": "sk with spaces" }),
        json!({ "label": "", "provider": "meta", "api_key": KEY }),
        json!({ "label": "Unknown", "provider": "openai", "api_key": KEY }),
        json!({ "label": "Extra", "provider": "meta", "api_key": KEY, "temperature": 1 }),
    ] {
        let reply = send(
            app.clone(),
            common::json(
                "POST",
                "/api/v1/admin/model-connections",
                Some(token.as_str()),
                &body,
            ),
        )
        .await;
        assert_eq!(
            reply.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{body}: {}",
            reply.text()
        );
    }
    let listed = send(
        app,
        bare(
            "GET",
            "/api/v1/admin/model-connections",
            Some(token.as_str()),
        ),
    )
    .await;
    assert_eq!(listed.json()["total"], 1);
}
