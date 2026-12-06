//! The OAuth flow of milestone M5-A (`docs/milestones/M5-oauth.md`): the three metadata documents, `GET /oauth/authorize` with its error
//! rules, the consent endpoints under `/api/v1`, and their limits. No test reaches the network: the client metadata comes from a table
//! of documents (`common::oauth::Documents`).

use std::sync::Arc;

use axum::{
    Router,
    body::Body,
    http::{HeaderValue, Request, StatusCode, header},
};
use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use sqlx::PgPool;
use taskel_server::{
    AppState,
    auth::tokens,
    build_app,
    domain::{
        common::UserRole,
        oauth_requests::{
            self, CLIENT_REQUESTS_PER_MINUTE, MAX_PENDING_PER_CLIENT, MAX_PENDING_PER_SOURCE,
            SOURCE_REQUESTS_PER_MINUTE,
        },
    },
    error::AppError,
    oauth::clients::ClientRegistry,
};
use url::Url;
use uuid::Uuid;

use crate::common::{
    Reply, assert_security_headers, bare, config_with, get,
    oauth::{
        CALLBACK, CLIENT, Documents, PUBLIC, WEB, app_with_documents, app_with_pinned,
        authorize_path, binding, bound, document, fixture_document, from_source, param,
        redirect_query, request_id,
    },
    seed, send, work,
};

/// The consent address of a request, for the staff session to read.
fn consent_path(request: &str) -> String {
    format!("/api/v1/oauth/requests/{request}")
}

/// The sorted field names of a JSON object.
fn fields(value: &Value) -> Vec<&str> {
    let mut names: Vec<&str> = value
        .as_object()
        .expect("an object")
        .keys()
        .map(String::as_str)
        .collect();
    names.sort_unstable();
    names
}

/// The query of an address, decoded.
fn query_of(address: &str) -> Vec<(String, String)> {
    Url::parse(address)
        .expect("an absolute address")
        .query_pairs()
        .map(|(name, value)| (name.into_owned(), value.into_owned()))
        .collect()
}

/// The number of stored requests with the hash of `request`: one while the request is stored, none once it is gone.
async fn stored_requests(pool: &PgPool, request: &str) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM oauth_requests WHERE request_hash = $1")
        .bind(tokens::hash(request))
        .fetch_one(pool)
        .await
        .expect("the count")
}

/// A grant row, as the tests read it.
#[derive(sqlx::FromRow)]
struct GrantRow {
    id: Uuid,
    user_id: Uuid,
    scopes: Vec<String>,
    created_at: DateTime<Utc>,
    expires_at: DateTime<Utc>,
    revoked_at: Option<DateTime<Utc>>,
}

/// A code row, as the tests read it.
#[derive(sqlx::FromRow)]
struct CodeRow {
    grant_id: Uuid,
    code_hash: String,
    created_at: DateTime<Utc>,
    expires_at: DateTime<Utc>,
    used_at: Option<DateTime<Utc>>,
}

/// A staff administrator and the session of it, from the fixtures.
async fn admin_session(pool: &PgPool) -> (Uuid, String) {
    let admin = seed::staff(pool, "admin@taskel.test", UserRole::Admin).await;
    (admin, seed::session_for(pool, admin).await)
}

/// A documents table that answers the fixture client with its callback.
fn documents_for_the_fixture_client() -> Arc<Documents> {
    let documents = Documents::new();
    documents.serve(CLIENT, &fixture_document());
    documents
}

/// Starts an authorization request and returns the answer.
async fn authorize(app: &Router, path: &str) -> Reply {
    send(app.clone(), get(path)).await
}

/// Starts an authorization request as sent from `ip`: the source that the limits count (milestone M5, review finding 1).
async fn authorize_from(app: &Router, ip: &str, path: &str) -> Reply {
    send(app.clone(), from_source(get(path), ip)).await
}

/// Denies the request that `started` stored, as the browser that started it does, with the staff session `session`.
async fn deny(app: &Router, session: &str, started: &Reply) -> Reply {
    send(
        app.clone(),
        bound(
            bare(
                "POST",
                &format!("{}/deny", consent_path(&request_id(started))),
                Some(session),
            ),
            &binding(started),
        ),
    )
    .await
}

#[sqlx::test(migrations = "./migrations")]
async fn the_metadata_documents_have_exactly_the_fields_of_their_standards(pool: PgPool) {
    let app = app_with_documents(pool, &Documents::new());

    let resource = send(
        app.clone(),
        get("/.well-known/oauth-protected-resource/mcp"),
    )
    .await;
    assert_eq!(resource.status, StatusCode::OK, "{}", resource.text());
    let body = resource.json();
    assert_eq!(
        fields(&body),
        [
            "authorization_servers",
            "bearer_methods_supported",
            "resource",
            "resource_name",
            "scopes_supported",
        ]
    );
    assert_eq!(body["resource"], format!("{PUBLIC}/mcp"));
    assert_eq!(body["authorization_servers"], json!([PUBLIC]));
    assert_eq!(body["bearer_methods_supported"], json!(["header"]));
    assert_eq!(body["scopes_supported"], json!(["mcp", "offline_access"]));
    assert_eq!(
        resource
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .as_deref(),
        Some("*"),
        "the public documents may be read from any origin"
    );

    let root = send(app.clone(), get("/.well-known/oauth-protected-resource")).await;
    assert_eq!(root.status, StatusCode::OK);
    assert_eq!(root.json(), body, "the root path answers the same document");

    let server = send(app, get("/.well-known/oauth-authorization-server")).await;
    assert_eq!(server.status, StatusCode::OK, "{}", server.text());
    let body = server.json();
    assert_eq!(
        fields(&body),
        [
            "authorization_endpoint",
            "authorization_response_iss_parameter_supported",
            "client_id_metadata_document_supported",
            "code_challenge_methods_supported",
            "grant_types_supported",
            "issuer",
            "response_types_supported",
            "revocation_endpoint",
            "scopes_supported",
            "token_endpoint",
            "token_endpoint_auth_methods_supported",
        ],
        "no registration endpoint is named: clients are identified by their documents"
    );
    assert_eq!(body["issuer"], PUBLIC);
    assert_eq!(
        body["authorization_endpoint"],
        format!("{PUBLIC}/oauth/authorize")
    );
    assert_eq!(body["token_endpoint"], format!("{PUBLIC}/oauth/token"));
    assert_eq!(
        body["revocation_endpoint"],
        format!("{PUBLIC}/oauth/revoke")
    );
    assert_eq!(body["response_types_supported"], json!(["code"]));
    assert_eq!(
        body["grant_types_supported"],
        json!(["authorization_code", "refresh_token"])
    );
    assert_eq!(body["code_challenge_methods_supported"], json!(["S256"]));
    assert_eq!(
        body["token_endpoint_auth_methods_supported"],
        json!(["none"])
    );
    assert_eq!(body["client_id_metadata_document_supported"], true);
    assert_eq!(body["scopes_supported"], json!(["mcp", "offline_access"]));
    assert_eq!(body["authorization_response_iss_parameter_supported"], true);
}

#[sqlx::test(migrations = "./migrations")]
async fn the_documents_take_their_addresses_from_the_configuration_not_the_host_header(
    pool: PgPool,
) {
    let app = app_with_documents(pool, &Documents::new());
    let request = Request::builder()
        .method("GET")
        .uri("/.well-known/oauth-authorization-server")
        .header(header::HOST, "evil.example")
        .header("x-forwarded-host", "evil.example")
        .body(Body::empty())
        .expect("the request is valid");

    let reply = send(app, request).await;

    assert_eq!(reply.status, StatusCode::OK);
    let body = reply.json();
    assert_eq!(
        body["issuer"], PUBLIC,
        "the issuer is the configured origin"
    );
    assert!(
        !reply.text().contains("evil.example"),
        "no address comes from the Host header"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_valid_request_is_stored_and_the_browser_goes_to_the_consent_page(pool: PgPool) {
    let documents = documents_for_the_fixture_client();
    let (_, session) = admin_session(&pool).await;
    let app = app_with_documents(pool.clone(), &documents);

    let started = authorize(&app, &authorize_path(&[], &[])).await;

    assert_eq!(started.status, StatusCode::FOUND, "{}", started.text());
    assert_eq!(
        started.header(header::CACHE_CONTROL).as_deref(),
        Some("no-store")
    );
    let location = started.header(header::LOCATION).expect("a location");
    assert!(
        location.starts_with(&format!("{WEB}/oauth/consent/?request=")),
        "{location}"
    );
    let request = request_id(&started);
    let cookie = binding(&started);

    let consent = send(
        app.clone(),
        bound(
            bare("GET", &consent_path(&request), Some(&session)),
            &cookie,
        ),
    )
    .await;

    assert_eq!(consent.status, StatusCode::OK, "{}", consent.text());
    let body = consent.json();
    assert_eq!(body["client_host"], "claude.example");
    assert_eq!(
        body["client_name"], "Claude Code",
        "self-asserted, shown as not verified"
    );
    assert_eq!(body["redirect_host"], "claude.example");
    assert_eq!(body["redirect_loopback"], false);
    assert_eq!(body["scopes"], json!(["mcp"]));
    let expires: DateTime<Utc> =
        serde_json::from_value(body["expires_at"].clone()).expect("an instant");
    let left = expires - Utc::now();
    assert!(
        left > Duration::minutes(9) && left <= Duration::minutes(10),
        "ten minutes to decide: {left:?}"
    );
    assert_eq!(
        stored_requests(&pool, &request).await,
        1,
        "the database keeps the hash of the id"
    );
    let plain: i64 =
        sqlx::query_scalar("SELECT count(*) FROM oauth_requests WHERE request_hash = $1")
            .bind(&request)
            .fetch_one(&pool)
            .await
            .expect("the count");
    assert_eq!(plain, 0, "the id itself is never stored");
}

#[sqlx::test(migrations = "./migrations")]
async fn mcp_is_granted_by_default_and_offline_access_only_when_it_is_asked(pool: PgPool) {
    let documents = documents_for_the_fixture_client();
    let (_, session) = admin_session(&pool).await;
    let app = app_with_documents(pool.clone(), &documents);

    let plain = authorize(&app, &authorize_path(&[], &[])).await;
    let offline = authorize(&app, &authorize_path(&[("scope", "offline_access")], &[])).await;
    let both = authorize(
        &app,
        &authorize_path(&[("scope", "mcp offline_access")], &[]),
    )
    .await;
    let empty = authorize(&app, &authorize_path(&[("scope", "")], &[])).await;

    let mut scopes = Vec::new();
    for reply in [plain, offline, both, empty] {
        let request = request_id(&reply);
        let cookie = binding(&reply);
        let consent = send(
            app.clone(),
            bound(
                bare("GET", &consent_path(&request), Some(&session)),
                &cookie,
            ),
        )
        .await;
        scopes.push(consent.json()["scopes"].clone());
    }
    assert_eq!(
        scopes,
        [
            json!(["mcp"]),
            json!(["mcp", "offline_access"]),
            json!(["mcp", "offline_access"]),
            json!(["mcp"]),
        ]
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_client_or_redirect_that_is_not_valid_gets_a_plain_page_and_no_redirect(pool: PgPool) {
    let documents = documents_for_the_fixture_client();
    documents.serve(
        "https://wrong.example/metadata",
        &document("https://other.example/metadata", &[CALLBACK]),
    );
    let app = app_with_documents(pool, &documents);
    let repeated = format!("{}&client_id={CLIENT}", authorize_path(&[], &[]));
    let script_name = "https://<script>alert(1)</script>.example/m";
    let cases: Vec<(&str, String)> = vec![
        (
            "client_id is http",
            authorize_path(
                &[("client_id", "http://claude.example/oauth/metadata")],
                &[],
            ),
        ),
        (
            "client_id is an address",
            authorize_path(&[("client_id", "https://192.0.2.7/oauth/metadata")], &[]),
        ),
        (
            "client_id has the path /",
            authorize_path(&[("client_id", "https://claude.example/")], &[]),
        ),
        (
            "client_id is not a URL the server can read",
            authorize_path(&[("client_id", script_name)], &[]),
        ),
        (
            "client_id cannot be fetched",
            authorize_path(&[("client_id", "https://nowhere.example/metadata")], &[]),
        ),
        (
            "its document names another client",
            authorize_path(&[("client_id", "https://wrong.example/metadata")], &[]),
        ),
        ("client_id is missing", authorize_path(&[], &["client_id"])),
        (
            "redirect_uri is missing",
            authorize_path(&[], &["redirect_uri"]),
        ),
        ("client_id is repeated", repeated),
        (
            "redirect_uri is not registered",
            authorize_path(&[("redirect_uri", "https://claude.example/other")], &[]),
        ),
        (
            "redirect_uri is an https address with another port",
            authorize_path(
                &[(
                    "redirect_uri",
                    "https://claude.example:8443/api/mcp/auth_callback",
                )],
                &[],
            ),
        ),
        (
            "redirect_uri is plain http off this machine",
            authorize_path(
                &[(
                    "redirect_uri",
                    "http://claude.example/api/mcp/auth_callback",
                )],
                &[],
            ),
        ),
    ];

    for (case, path) in cases {
        let reply = authorize(&app, &path).await;

        assert_eq!(
            reply.status,
            StatusCode::BAD_REQUEST,
            "{case}: {}",
            reply.text()
        );
        assert!(
            reply.header(header::LOCATION).is_none(),
            "{case}: a page, never a redirect"
        );
        assert!(
            reply
                .header(header::CONTENT_TYPE)
                .is_some_and(|value| value.starts_with("text/html")),
            "{case}: plain HTML"
        );
        let policy = reply
            .header(header::CONTENT_SECURITY_POLICY)
            .expect("the page has a policy");
        assert!(
            policy.contains("default-src 'none'") && !policy.contains("script-src"),
            "{case}: no script runs on the page: {policy}"
        );
        assert_security_headers(&reply, case);
        assert!(
            !reply.text().contains("<script>"),
            "{case}: a value the client chose is escaped, never echoed raw"
        );
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn a_loopback_redirect_matches_whatever_port_it_names_and_another_path_does_not(
    pool: PgPool,
) {
    let documents = Documents::new();
    documents.serve(
        CLIENT,
        &document(
            CLIENT,
            &[
                "http://localhost/callback",
                "http://127.0.0.1/callback",
                "http://[::1]/callback",
            ],
        ),
    );
    let app = app_with_documents(pool, &documents);

    for address in [
        "http://localhost:53124/callback",
        "http://127.0.0.1:41000/callback",
        "http://[::1]:7000/callback",
    ] {
        let reply = authorize(&app, &authorize_path(&[("redirect_uri", address)], &[])).await;

        assert_eq!(
            reply.status,
            StatusCode::FOUND,
            "{address}: {}",
            reply.text()
        );
        assert!(
            reply
                .header(header::LOCATION)
                .is_some_and(|location| location.starts_with(WEB)),
            "{address}: the consent page"
        );
    }
    let other_path = authorize(
        &app,
        &authorize_path(&[("redirect_uri", "http://localhost:53124/other")], &[]),
    )
    .await;
    assert_eq!(other_path.status, StatusCode::BAD_REQUEST);
    assert!(other_path.header(header::LOCATION).is_none());
}

#[sqlx::test(migrations = "./migrations")]
async fn an_error_after_the_client_and_redirect_goes_back_with_the_error_state_and_iss(
    pool: PgPool,
) {
    let documents = documents_for_the_fixture_client();
    let app = app_with_documents(pool, &documents);
    // (case, request, error code, whether the state comes back).
    let cases: Vec<(&str, String, &str, bool)> = vec![
        (
            "no response_type",
            authorize_path(&[], &["response_type"]),
            "invalid_request",
            true,
        ),
        (
            "response_type token",
            authorize_path(&[("response_type", "token")], &[]),
            "unsupported_response_type",
            true,
        ),
        (
            "no PKCE challenge",
            authorize_path(&[], &["code_challenge", "code_challenge_method"]),
            "invalid_request",
            true,
        ),
        (
            "PKCE method plain",
            authorize_path(&[("code_challenge_method", "plain")], &[]),
            "invalid_request",
            true,
        ),
        (
            "PKCE method missing",
            authorize_path(&[], &["code_challenge_method"]),
            "invalid_request",
            true,
        ),
        (
            "a challenge that is not 43 characters",
            authorize_path(&[("code_challenge", "too-short")], &[]),
            "invalid_request",
            true,
        ),
        (
            "an unknown scope",
            authorize_path(&[("scope", "mcp admin")], &[]),
            "invalid_scope",
            true,
        ),
        (
            "another resource",
            authorize_path(&[("resource", "https://other.example/mcp")], &[]),
            "invalid_target",
            true,
        ),
        (
            "a state with a tab in it",
            authorize_path(&[("state", "a\tb")], &[]),
            "invalid_request",
            false,
        ),
        (
            "a repeated parameter",
            format!("{}&state=other", authorize_path(&[], &[])),
            "invalid_request",
            false,
        ),
    ];

    for (case, path, code, echoes_state) in cases {
        let reply = authorize(&app, &path).await;

        assert_eq!(reply.status, StatusCode::FOUND, "{case}: {}", reply.text());
        let location = reply.header(header::LOCATION).expect("a location");
        assert!(location.starts_with(CALLBACK), "{case}: {location}");
        let pairs = redirect_query(&reply);
        assert_eq!(param(&pairs, "error"), Some(code), "{case}");
        assert!(
            param(&pairs, "error_description").is_some_and(|text| !text.is_empty()),
            "{case}"
        );
        assert_eq!(
            param(&pairs, "iss"),
            Some(PUBLIC),
            "{case}: the issuer is named"
        );
        assert!(
            param(&pairs, "code").is_none(),
            "{case}: no code on an error"
        );
        if echoes_state {
            assert_eq!(param(&pairs, "state"), Some("state-abc"), "{case}");
        } else {
            assert!(
                param(&pairs, "state").is_none(),
                "{case}: an invalid state is not echoed"
            );
        }
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn the_state_comes_back_unchanged_and_a_resource_of_ours_is_accepted(pool: PgPool) {
    let documents = documents_for_the_fixture_client();
    let app = app_with_documents(pool, &documents);
    let state = "x y+z&=/?#~";

    let refused = authorize(
        &app,
        &authorize_path(&[("state", state), ("response_type", "token")], &[]),
    )
    .await;
    let pairs = redirect_query(&refused);
    assert_eq!(
        param(&pairs, "state"),
        Some(state),
        "the state is returned exactly as sent"
    );

    let resource = format!("{PUBLIC}/mcp");
    let accepted = authorize(
        &app,
        &authorize_path(&[("resource", resource.as_str())], &[]),
    )
    .await;
    assert_eq!(accepted.status, StatusCode::FOUND);
    assert!(
        accepted
            .header(header::LOCATION)
            .is_some_and(|location| location.starts_with(WEB)),
        "the resource of this server reaches the consent page"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_client_document_is_fetched_once_for_several_requests(pool: PgPool) {
    let documents = documents_for_the_fixture_client();
    let app = app_with_documents(pool, &documents);

    for _ in 0..3 {
        let reply = authorize(&app, &authorize_path(&[], &[])).await;
        assert_eq!(reply.status, StatusCode::FOUND);
    }

    assert_eq!(
        documents.asked(),
        [CLIENT.to_owned()],
        "the good document is cached for five minutes"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_pinned_client_is_used_without_any_fetch(pool: PgPool) {
    let documents = Documents::new();
    let known = json!({ CLIENT: fixture_document() }).to_string();
    let app = app_with_pinned(pool, &documents, &known);

    let reply = authorize(&app, &authorize_path(&[], &[])).await;

    assert_eq!(reply.status, StatusCode::FOUND, "{}", reply.text());
    assert!(
        documents.asked().is_empty(),
        "a pinned client is never fetched"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn approve_creates_one_grant_and_one_hashed_code_and_answers_the_redirect(pool: PgPool) {
    let documents = documents_for_the_fixture_client();
    let (admin, session) = admin_session(&pool).await;
    let app = app_with_documents(pool.clone(), &documents);
    let started = authorize(&app, &authorize_path(&[("scope", "offline_access")], &[])).await;
    let request = request_id(&started);
    let cookie = binding(&started);

    let approved = send(
        app.clone(),
        bound(
            bare(
                "POST",
                &format!("{}/approve", consent_path(&request)),
                Some(&session),
            ),
            &cookie,
        ),
    )
    .await;

    assert_eq!(approved.status, StatusCode::OK, "{}", approved.text());
    assert_eq!(
        approved.header(header::CACHE_CONTROL).as_deref(),
        Some("no-store")
    );
    let redirect_to = approved.json()["redirect_to"]
        .as_str()
        .expect("the redirect")
        .to_owned();
    assert!(
        redirect_to.starts_with(&format!("{CALLBACK}?")),
        "{redirect_to}"
    );
    let pairs = query_of(&redirect_to);
    let code = param(&pairs, "code").expect("the code").to_owned();
    assert!(code.starts_with("qdc_"), "{code}");
    assert_eq!(param(&pairs, "state"), Some("state-abc"));
    assert_eq!(param(&pairs, "iss"), Some(PUBLIC));

    let grants: Vec<GrantRow> = sqlx::query_as(
        "SELECT id, user_id, scopes, created_at, expires_at, revoked_at FROM oauth_grants",
    )
    .fetch_all(&pool)
    .await
    .expect("the grants");
    assert_eq!(grants.len(), 1, "one consent, one grant");
    let grant = &grants[0];
    assert_eq!(grant.user_id, admin);
    assert_eq!(grant.scopes, ["mcp", "offline_access"]);
    assert_eq!(grant.expires_at - grant.created_at, Duration::days(90));
    assert!(grant.revoked_at.is_none());

    let codes: Vec<CodeRow> = sqlx::query_as(
        "SELECT grant_id, code_hash, created_at, expires_at, used_at FROM oauth_codes",
    )
    .fetch_all(&pool)
    .await
    .expect("the codes");
    assert_eq!(codes.len(), 1);
    let stored = &codes[0];
    assert_eq!(stored.grant_id, grant.id);
    assert_eq!(
        stored.code_hash,
        tokens::hash(&code),
        "only the hash is stored"
    );
    assert_eq!(stored.expires_at - stored.created_at, Duration::seconds(60));
    assert!(stored.used_at.is_none(), "not used yet");
    let plain: i64 = sqlx::query_scalar("SELECT count(*) FROM oauth_codes WHERE code_hash = $1")
        .bind(&code)
        .fetch_one(&pool)
        .await
        .expect("the count");
    assert_eq!(plain, 0, "the code itself is never stored");

    let again = send(
        app.clone(),
        bound(
            bare(
                "POST",
                &format!("{}/approve", consent_path(&request)),
                Some(&session),
            ),
            &cookie,
        ),
    )
    .await;
    assert_eq!(
        again.status,
        StatusCode::NOT_FOUND,
        "a decided request is not decided twice"
    );
    let consent = send(
        app,
        bound(
            bare("GET", &consent_path(&request), Some(&session)),
            &cookie,
        ),
    )
    .await;
    assert_eq!(
        consent.status,
        StatusCode::NOT_FOUND,
        "a decided request is not on the page"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_redirect_of_an_approval_keeps_the_query_that_the_client_registered(pool: PgPool) {
    let callback = "https://claude.example/cb?from=web";
    let documents = Documents::new();
    documents.serve(CLIENT, &document(CLIENT, &[callback]));
    let (_, session) = admin_session(&pool).await;
    let app = app_with_documents(pool, &documents);
    let started = authorize(&app, &authorize_path(&[("redirect_uri", callback)], &[])).await;
    let request = request_id(&started);
    let cookie = binding(&started);

    let approved = send(
        app,
        bound(
            bare(
                "POST",
                &format!("{}/approve", consent_path(&request)),
                Some(&session),
            ),
            &cookie,
        ),
    )
    .await;

    let redirect_to = approved.json()["redirect_to"]
        .as_str()
        .expect("the redirect")
        .to_owned();
    let pairs = query_of(&redirect_to);
    assert_eq!(param(&pairs, "from"), Some("web"), "{redirect_to}");
    assert!(param(&pairs, "code").is_some());
    assert_eq!(param(&pairs, "state"), Some("state-abc"));
}

#[sqlx::test(migrations = "./migrations")]
async fn deny_answers_access_denied_with_state_and_iss_and_grants_nothing(pool: PgPool) {
    let documents = documents_for_the_fixture_client();
    let (_, session) = admin_session(&pool).await;
    let app = app_with_documents(pool.clone(), &documents);
    let started = authorize(&app, &authorize_path(&[], &[])).await;
    let request = request_id(&started);
    let cookie = binding(&started);

    let denied = send(
        app,
        bound(
            bare(
                "POST",
                &format!("{}/deny", consent_path(&request)),
                Some(&session),
            ),
            &cookie,
        ),
    )
    .await;

    assert_eq!(denied.status, StatusCode::OK, "{}", denied.text());
    assert_eq!(
        denied.header(header::CACHE_CONTROL).as_deref(),
        Some("no-store")
    );
    let redirect_to = denied.json()["redirect_to"]
        .as_str()
        .expect("the redirect")
        .to_owned();
    let pairs = query_of(&redirect_to);
    assert_eq!(param(&pairs, "error"), Some("access_denied"));
    assert_eq!(param(&pairs, "state"), Some("state-abc"));
    assert_eq!(param(&pairs, "iss"), Some(PUBLIC));
    assert!(param(&pairs, "code").is_none());
    let grants: i64 = sqlx::query_scalar("SELECT count(*) FROM oauth_grants")
        .fetch_one(&pool)
        .await
        .expect("the count");
    let codes: i64 = sqlx::query_scalar("SELECT count(*) FROM oauth_codes")
        .fetch_one(&pool)
        .await
        .expect("the count");
    assert_eq!((grants, codes), (0, 0), "a denial grants nothing");
    let decision: String =
        sqlx::query_scalar("SELECT decision FROM oauth_requests WHERE request_hash = $1")
            .bind(tokens::hash(&request))
            .fetch_one(&pool)
            .await
            .expect("the decision");
    assert_eq!(decision, "denied");
}

#[sqlx::test(migrations = "./migrations")]
async fn a_client_user_and_a_personal_token_cannot_read_approve_or_deny_a_request(pool: PgPool) {
    let documents = documents_for_the_fixture_client();
    let (admin, session) = admin_session(&pool).await;
    let acme = seed::client(&pool, "Acme", "acme").await;
    let ana = seed::client_user(&pool, acme, "ana@acme.test", UserRole::ClientAdmin).await;
    let ana_session = seed::session_for(&pool, ana).await;
    let personal = work::personal_token(&pool, admin).await;
    let app = app_with_documents(pool, &documents);
    let started = authorize(&app, &authorize_path(&[], &[])).await;
    let request = request_id(&started);
    let cookie = binding(&started);

    for (who, token) in [
        ("a client user", &ana_session),
        ("a personal token", &personal),
    ] {
        for (method, path) in [
            ("GET", consent_path(&request)),
            ("POST", format!("{}/approve", consent_path(&request))),
            ("POST", format!("{}/deny", consent_path(&request))),
        ] {
            let reply = send(app.clone(), bare(method, &path, Some(token))).await;
            assert_eq!(
                reply.status,
                StatusCode::FORBIDDEN,
                "{who} on {method} {path}: {}",
                reply.text()
            );
        }
    }

    let still = send(
        app,
        bound(
            bare("GET", &consent_path(&request), Some(&session)),
            &cookie,
        ),
    )
    .await;
    assert_eq!(still.status, StatusCode::OK, "nothing was decided");
}

#[sqlx::test(migrations = "./migrations")]
async fn an_oauth_style_or_code_bearer_is_unauthorized_on_the_api(pool: PgPool) {
    let app = app_with_documents(pool, &Documents::new());
    let tokens_to_try = [
        format!("qda_{}", "a".repeat(43)),
        format!("qdr_{}", "b".repeat(43)),
        format!("qdc_{}", "c".repeat(43)),
    ];

    for token in &tokens_to_try {
        let me = send(app.clone(), bare("GET", "/api/v1/auth/me", Some(token))).await;
        assert_eq!(me.status, StatusCode::UNAUTHORIZED, "{token}");
        let approve = send(
            app.clone(),
            bare(
                "POST",
                "/api/v1/oauth/requests/nothing/approve",
                Some(token),
            ),
        )
        .await;
        assert_eq!(approve.status, StatusCode::UNAUTHORIZED, "{token}");
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn an_unknown_request_id_is_not_found_on_every_consent_endpoint(pool: PgPool) {
    let (_, session) = admin_session(&pool).await;
    let app = app_with_documents(pool, &Documents::new());
    let unknown = "not-a-request-anyone-made";

    for (method, path) in [
        ("GET", consent_path(unknown)),
        ("POST", format!("{}/approve", consent_path(unknown))),
        ("POST", format!("{}/deny", consent_path(unknown))),
    ] {
        let reply = send(app.clone(), bare(method, &path, Some(&session))).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{method} {path}");
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn an_expired_request_is_not_found_on_the_page_or_in_a_decision(pool: PgPool) {
    let documents = documents_for_the_fixture_client();
    let (_, session) = admin_session(&pool).await;
    let app = app_with_documents(pool.clone(), &documents);
    let started = authorize(&app, &authorize_path(&[], &[])).await;
    let request = request_id(&started);
    let cookie = binding(&started);
    sqlx::query(
        "UPDATE oauth_requests SET expires_at = now() - interval '1 second' WHERE request_hash = $1",
    )
    .bind(tokens::hash(&request))
    .execute(&pool)
    .await
    .expect("the request is made to expire");

    let consent = send(
        app.clone(),
        bound(
            bare("GET", &consent_path(&request), Some(&session)),
            &cookie,
        ),
    )
    .await;
    assert_eq!(consent.status, StatusCode::NOT_FOUND);
    for decision in ["approve", "deny"] {
        let reply = send(
            app.clone(),
            bound(
                bare(
                    "POST",
                    &format!("{}/{decision}", consent_path(&request)),
                    Some(&session),
                ),
                &cookie,
            ),
        )
        .await;
        assert_eq!(
            reply.status,
            StatusCode::NOT_FOUND,
            "{decision} an expired request"
        );
    }
    let grants: i64 = sqlx::query_scalar("SELECT count(*) FROM oauth_grants")
        .fetch_one(&pool)
        .await
        .expect("the count");
    assert_eq!(grants, 0, "an expired request grants nothing");
}

#[sqlx::test(migrations = "./migrations")]
async fn the_twenty_grant_limit_answers_conflict_and_the_request_stays_pending(pool: PgPool) {
    let documents = documents_for_the_fixture_client();
    let (admin, session) = admin_session(&pool).await;
    // Nineteen live grants, and one expired and one revoked grant that do not count towards the limit.
    sqlx::query(
        "INSERT INTO oauth_grants (id, user_id, client_id, client_host, scopes, created_at, expires_at, revoked_at) \
         SELECT gen_random_uuid(), $1, 'https://old.example/m', 'old.example', ARRAY['mcp'], now(), now() + interval '90 days', NULL \
         FROM generate_series(1, 19)",
    )
    .bind(admin)
    .execute(&pool)
    .await
    .expect("the live grants");
    sqlx::query(
        "INSERT INTO oauth_grants (id, user_id, client_id, client_host, scopes, created_at, expires_at, revoked_at) VALUES \
         (gen_random_uuid(), $1, 'https://old.example/m', 'old.example', ARRAY['mcp'], now(), now() - interval '1 day', NULL), \
         (gen_random_uuid(), $1, 'https://old.example/m', 'old.example', ARRAY['mcp'], now(), now() + interval '90 days', now())",
    )
    .bind(admin)
    .execute(&pool)
    .await
    .expect("the grants that do not count");
    // Each live grant holds a token that works: a grant without one is dead and does not count (milestone M7-0S, item 2).
    sqlx::query(
        "INSERT INTO oauth_tokens (id, token_hash, grant_id, kind, created_at, expires_at) \
         SELECT gen_random_uuid(), gen_random_uuid()::text, g.id, 'access', now(), now() + interval '1 hour' \
         FROM oauth_grants g WHERE g.user_id = $1 AND g.revoked_at IS NULL AND g.expires_at > now()",
    )
    .bind(admin)
    .execute(&pool)
    .await
    .expect("the tokens of the live grants");
    let app = app_with_documents(pool.clone(), &documents);

    let last_allowed = authorize(&app, &authorize_path(&[], &[])).await;
    let approved = send(
        app.clone(),
        bound(
            bare(
                "POST",
                &format!("{}/approve", consent_path(&request_id(&last_allowed))),
                Some(&session),
            ),
            &binding(&last_allowed),
        ),
    )
    .await;
    assert_eq!(
        approved.status,
        StatusCode::OK,
        "the twentieth grant is allowed"
    );

    let over = authorize(&app, &authorize_path(&[("state", "second")], &[])).await;
    let request = request_id(&over);
    let cookie = binding(&over);
    let refused = send(
        app.clone(),
        bound(
            bare(
                "POST",
                &format!("{}/approve", consent_path(&request)),
                Some(&session),
            ),
            &cookie,
        ),
    )
    .await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text());
    assert_eq!(refused.json()["error"]["code"], "conflict");
    assert!(
        refused.json()["error"]["message"]
            .as_str()
            .is_some_and(|message| message.contains("Disconnect")),
        "the answer says where to disconnect one"
    );
    let still = send(
        app.clone(),
        bound(
            bare("GET", &consent_path(&request), Some(&session)),
            &cookie,
        ),
    )
    .await;
    assert_eq!(still.status, StatusCode::OK, "the request stays pending");

    sqlx::query(
        "UPDATE oauth_grants SET revoked_at = now() WHERE id = \
         (SELECT id FROM oauth_grants WHERE user_id = $1 AND revoked_at IS NULL AND expires_at > now() LIMIT 1)",
    )
    .bind(admin)
    .execute(&pool)
    .await
    .expect("one grant is disconnected");
    let retried = send(
        app,
        bound(
            bare(
                "POST",
                &format!("{}/approve", consent_path(&request)),
                Some(&session),
            ),
            &cookie,
        ),
    )
    .await;
    assert_eq!(
        retried.status,
        StatusCode::OK,
        "after a disconnect, the approval goes through"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn expired_requests_leave_room_and_a_full_table_of_pending_ones_refuses_a_new_one(
    pool: PgPool,
) {
    let documents = documents_for_the_fixture_client();
    let app = app_with_documents(pool.clone(), &documents);
    // A thousand pending requests that have expired: they do not count, and a new request removes them.
    sqlx::query(
        "INSERT INTO oauth_requests (id, request_hash, client_id, client_host, redirect_uri, redirect_host, redirect_loopback, \
         scopes, code_challenge, created_at, expires_at) \
         SELECT gen_random_uuid(), 'expired-' || g, 'https://claude.example/oauth/metadata', 'claude.example', \
         'https://claude.example/api/mcp/auth_callback', 'claude.example', false, ARRAY['mcp'], repeat('a', 43), \
         now() - interval '20 minutes', now() - interval '10 minutes' FROM generate_series(1, 1000) AS g",
    )
    .execute(&pool)
    .await
    .expect("the expired requests");

    let accepted = authorize(&app, &authorize_path(&[], &[])).await;

    assert_eq!(accepted.status, StatusCode::FOUND);
    assert!(
        accepted
            .header(header::LOCATION)
            .is_some_and(|location| location.starts_with(WEB)),
        "the expired ones do not block the new request"
    );
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM oauth_requests")
        .fetch_one(&pool)
        .await
        .expect("the count");
    assert_eq!(
        left, 1,
        "the expired requests were removed when the new one arrived"
    );

    sqlx::query(
        "INSERT INTO oauth_requests (id, request_hash, client_id, client_host, redirect_uri, redirect_host, redirect_loopback, \
         scopes, code_challenge, created_at, expires_at) \
         SELECT gen_random_uuid(), 'pending-' || g, 'https://claude.example/oauth/metadata', 'claude.example', \
         'https://claude.example/api/mcp/auth_callback', 'claude.example', false, ARRAY['mcp'], repeat('a', 43), \
         now(), now() + interval '10 minutes' FROM generate_series(1, 999) AS g",
    )
    .execute(&pool)
    .await
    .expect("the pending requests");

    let at_the_limit = authorize(&app, &authorize_path(&[], &[])).await;

    assert_eq!(
        at_the_limit.status,
        StatusCode::FOUND,
        "{}",
        at_the_limit.text()
    );
    let pairs = redirect_query(&at_the_limit);
    assert_eq!(
        param(&pairs, "error"),
        Some("temporarily_unavailable"),
        "a thousand pending requests are the most the server keeps"
    );
    assert_eq!(param(&pairs, "state"), Some("state-abc"));
}

#[sqlx::test(migrations = "./migrations")]
async fn the_fetch_limit_answers_a_page_and_says_when_to_try_again(pool: PgPool) {
    // Nothing is served, so every fetch fails. The thirty-first fetch in a minute is refused before it starts.
    let documents = Documents::new();
    let app = app_with_documents(pool, &documents);
    for index in 0..30 {
        let client = format!("https://c{index}.example/metadata");
        let reply = authorize(
            &app,
            &authorize_path(&[("client_id", client.as_str())], &[]),
        )
        .await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{client}");
    }

    let refused = authorize(
        &app,
        &authorize_path(&[("client_id", "https://c30.example/metadata")], &[]),
    )
    .await;

    assert_eq!(
        refused.status,
        StatusCode::SERVICE_UNAVAILABLE,
        "{}",
        refused.text()
    );
    let retry: u64 = refused
        .header(header::RETRY_AFTER)
        .and_then(|value| value.parse().ok())
        .expect("a whole number of seconds");
    assert!(
        (1..=60).contains(&retry),
        "the window is one minute: {retry}"
    );
    assert!(
        refused.header(header::LOCATION).is_none(),
        "a page, never a redirect"
    );
    assert_eq!(
        documents.asked().len(),
        30,
        "the refused fetch did not start"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_consent_request_shows_the_client_host_and_is_read_only(pool: PgPool) {
    let documents = Documents::new();
    let long_name = format!("Tool\u{7} with a long name {}", "x".repeat(300));
    documents.serve(
        CLIENT,
        &json!({
            "client_id": CLIENT,
            "client_name": long_name,
            "redirect_uris": ["http://localhost/callback"],
        }),
    );
    let (_, session) = admin_session(&pool).await;
    let app = app_with_documents(pool, &documents);
    let started = authorize(
        &app,
        &authorize_path(&[("redirect_uri", "http://localhost:5555/callback")], &[]),
    )
    .await;
    let request = request_id(&started);
    let cookie = binding(&started);

    let consent = send(
        app,
        bound(
            bare("GET", &consent_path(&request), Some(&session)),
            &cookie,
        ),
    )
    .await;

    assert_eq!(consent.status, StatusCode::OK, "{}", consent.text());
    let body = consent.json();
    assert_eq!(body["redirect_host"], "localhost");
    assert_eq!(
        body["redirect_loopback"], true,
        "the answer goes to this computer"
    );
    let name = body["client_name"].as_str().expect("a name");
    assert!(!name.contains('\u{7}'), "control characters are removed");
    assert_eq!(
        name.chars().count(),
        200,
        "the name is cut to 200 characters"
    );
    assert_eq!(
        consent.header(header::CACHE_CONTROL).as_deref(),
        Some("no-store")
    );
}

/// The second client of the fixtures that the limits tests use: a client of another host, with its own callback.
const OTHER_CLIENT_ID: &str = "https://other.example/oauth/metadata";

/// The callback of [`OTHER_CLIENT_ID`].
const OTHER_CALLBACK: &str = "https://other.example/cb";

#[sqlx::test(migrations = "./migrations")]
async fn a_consent_request_is_bound_to_the_browser_that_started_it(pool: PgPool) {
    let documents = documents_for_the_fixture_client();
    let (_, session) = admin_session(&pool).await;
    let app = app_with_documents(pool.clone(), &documents);

    let started = authorize(&app, &authorize_path(&[], &[])).await;
    let request = request_id(&started);
    let cookie = binding(&started);
    let set = started
        .header(header::SET_COOKIE)
        .expect("the redirect sets the binding cookie");
    // On https the cookie has the `__Host-` prefix, which a browser keeps only when it is Secure, has Path=/ and has no Domain. So no
    // other host, not even one of the parent domain, can set a cookie of this name for this one (milestone M5, review finding 3).
    assert!(
        set.starts_with("__Host-qd_oauth_request="),
        "the prefix: {set}"
    );
    for attribute in [
        "HttpOnly",
        "SameSite=Lax",
        "Path=/;",
        "Max-Age=600",
        "; Secure",
    ] {
        assert!(set.contains(attribute), "{attribute} is missing: {set}");
    }
    assert!(!set.contains("Domain="), "no Domain attribute: {set}");
    assert!(
        !cookie.contains(&request),
        "the cookie is not the request id"
    );

    // Another browser has no cookie, or the cookie of another request: it reads nothing and decides nothing.
    let other = authorize(&app, &authorize_path(&[("state", "other")], &[])).await;
    let other_cookie = binding(&other);
    let paths = [
        ("GET", consent_path(&request)),
        ("POST", format!("{}/approve", consent_path(&request))),
        ("POST", format!("{}/deny", consent_path(&request))),
    ];
    for (who, bound_with) in [
        ("without a cookie", None),
        (
            "with the cookie of another request",
            Some(other_cookie.as_str()),
        ),
    ] {
        for (method, path) in &paths {
            let call = bare(method, path, Some(&session));
            let call = match bound_with {
                Some(cookie) => bound(call, cookie),
                None => call,
            };
            let reply = send(app.clone(), call).await;
            assert_eq!(
                reply.status,
                StatusCode::NOT_FOUND,
                "{who}, {method} {path}: {}",
                reply.text()
            );
        }
    }
    let still_pending: bool =
        sqlx::query_scalar("SELECT decided_at IS NULL FROM oauth_requests WHERE request_hash = $1")
            .bind(tokens::hash(&request))
            .fetch_one(&pool)
            .await
            .expect("the request");
    assert!(still_pending, "a refused decision decides nothing");

    // The browser that started the request reads it and approves it.
    let read = send(
        app.clone(),
        bound(
            bare("GET", &consent_path(&request), Some(&session)),
            &cookie,
        ),
    )
    .await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.text());
    let approved = send(
        app.clone(),
        bound(
            bare(
                "POST",
                &format!("{}/approve", consent_path(&request)),
                Some(&session),
            ),
            &cookie,
        ),
    )
    .await;
    assert_eq!(approved.status, StatusCode::OK, "{}", approved.text());
}

#[sqlx::test(migrations = "./migrations")]
async fn one_client_cannot_fill_the_pending_requests_of_the_others(pool: PgPool) {
    let documents = documents_for_the_fixture_client();
    documents.serve(
        OTHER_CLIENT_ID,
        &document(OTHER_CLIENT_ID, &[OTHER_CALLBACK]),
    );
    let app = app_with_documents(pool.clone(), &documents);

    // Five sources, each with its share of the client's pending requests (milestone M5, review finding 1): together they fill the fifty.
    for index in 0..MAX_PENDING_PER_CLIENT {
        let source = format!("203.0.113.{}", 40 + index / MAX_PENDING_PER_SOURCE);
        let state = format!("s{index}");
        let started =
            authorize_from(&app, &source, &authorize_path(&[("state", &state)], &[])).await;
        assert_eq!(started.status, StatusCode::FOUND, "{}", started.text());
    }
    let over = authorize_from(
        &app,
        "203.0.113.50",
        &authorize_path(&[("state", "over")], &[]),
    )
    .await;
    assert_eq!(over.status, StatusCode::FOUND, "{}", over.text());
    let pairs = redirect_query(&over);
    assert_eq!(param(&pairs, "error"), Some("temporarily_unavailable"));
    assert_eq!(param(&pairs, "state"), Some("over"), "the state comes back");

    let other = authorize(
        &app,
        &authorize_path(
            &[
                ("client_id", OTHER_CLIENT_ID),
                ("redirect_uri", OTHER_CALLBACK),
            ],
            &[],
        ),
    )
    .await;
    assert!(
        other
            .header(header::LOCATION)
            .is_some_and(|location| location.starts_with(&format!("{WEB}/oauth/consent/"))),
        "another client still connects: {}",
        other.text()
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_client_that_asks_too_often_is_refused_before_a_request_is_stored(pool: PgPool) {
    let documents = documents_for_the_fixture_client();
    let (_, session) = admin_session(&pool).await;
    let app = app_with_documents(pool.clone(), &documents);

    // Each request is denied at once, so the pending limit never applies: the count per minute does. The client's sixty are spent by
    // three sources of twenty each (milestone M5, review finding 1).
    for index in 0..CLIENT_REQUESTS_PER_MINUTE {
        let source = format!("203.0.113.{}", 60 + index / SOURCE_REQUESTS_PER_MINUTE);
        let state = format!("s{index}");
        let started =
            authorize_from(&app, &source, &authorize_path(&[("state", &state)], &[])).await;
        assert_eq!(started.status, StatusCode::FOUND, "{}", started.text());
        let denied = deny(&app, &session, &started).await;
        assert_eq!(denied.status, StatusCode::OK, "{}", denied.text());
    }

    let limited = authorize_from(
        &app,
        "203.0.113.70",
        &authorize_path(&[("state", "over")], &[]),
    )
    .await;
    let pairs = redirect_query(&limited);
    assert_eq!(param(&pairs, "error"), Some("temporarily_unavailable"));
    assert!(
        param(&pairs, "error_description").is_some_and(|text| text.contains("too many requests")),
        "{pairs:?}"
    );
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM oauth_requests")
        .fetch_one(&pool)
        .await
        .expect("the count");
    assert_eq!(
        stored,
        i64::try_from(CLIENT_REQUESTS_PER_MINUTE).expect("a small number"),
        "the refused request is not stored"
    );
}

/// A base-36 name of four characters for `index`: 200,000 of them are distinct.
fn name_of(index: u32) -> String {
    const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    (0..4_u32)
        .map(|place| DIGITS[((index / 36_u32.pow(place)) % 36) as usize] as char)
        .collect()
}

#[sqlx::test(migrations = "./migrations")]
async fn a_second_source_connects_while_the_first_is_limited(pool: PgPool) {
    let documents = documents_for_the_fixture_client();
    let (_, session) = admin_session(&pool).await;
    let app = app_with_documents(pool.clone(), &documents);

    // One source spends its share of the client's requests (milestone M5, review finding 1). Each of its requests is denied at once, so
    // the pending share does not apply.
    for index in 0..SOURCE_REQUESTS_PER_MINUTE {
        let state = format!("a{index}");
        let started = authorize_from(
            &app,
            "203.0.113.20",
            &authorize_path(&[("state", &state)], &[]),
        )
        .await;
        assert_eq!(started.status, StatusCode::FOUND, "{}", started.text());
        let denied = deny(&app, &session, &started).await;
        assert_eq!(denied.status, StatusCode::OK, "{}", denied.text());
    }
    let limited = authorize_from(
        &app,
        "203.0.113.20",
        &authorize_path(&[("state", "a-over")], &[]),
    )
    .await;
    let pairs = redirect_query(&limited);
    assert_eq!(
        param(&pairs, "error"),
        Some("temporarily_unavailable"),
        "{}",
        limited.text()
    );
    assert_eq!(
        param(&pairs, "state"),
        Some("a-over"),
        "the state comes back"
    );

    // Another source with the same client_id still connects.
    let other = authorize_from(
        &app,
        "203.0.113.21",
        &authorize_path(&[("state", "b")], &[]),
    )
    .await;
    assert!(
        other
            .header(header::LOCATION)
            .is_some_and(|location| location.starts_with(&format!("{WEB}/oauth/consent/"))),
        "a second source connects: {}",
        other.text()
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn one_source_cannot_fill_the_pending_requests_of_a_client(pool: PgPool) {
    let documents = documents_for_the_fixture_client();
    let app = app_with_documents(pool.clone(), &documents);

    for index in 0..MAX_PENDING_PER_SOURCE {
        let state = format!("p{index}");
        let started = authorize_from(
            &app,
            "203.0.113.30",
            &authorize_path(&[("state", &state)], &[]),
        )
        .await;
        assert_eq!(started.status, StatusCode::FOUND, "{}", started.text());
    }
    let over = authorize_from(
        &app,
        "203.0.113.30",
        &authorize_path(&[("state", "over")], &[]),
    )
    .await;
    let pairs = redirect_query(&over);
    assert_eq!(
        param(&pairs, "error"),
        Some("temporarily_unavailable"),
        "{}",
        over.text()
    );
    assert_eq!(param(&pairs, "state"), Some("over"));

    let other = authorize_from(
        &app,
        "203.0.113.31",
        &authorize_path(&[("state", "b")], &[]),
    )
    .await;
    assert!(
        other
            .header(header::LOCATION)
            .is_some_and(|location| location.starts_with(&format!("{WEB}/oauth/consent/"))),
        "another source still connects: {}",
        other.text()
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn one_host_cannot_fill_the_pending_requests_of_all_its_clients(pool: PgPool) {
    // Twenty-one clients on one host, pinned by the operator (a pinned client is never fetched, so the fetch limits do not apply), and
    // one client on another host. Each of the first twenty takes its share of the host's pending requests: ten, from one source
    // (milestone M5, review finding 2).
    let hosted: Vec<String> = (0..21)
        .map(|index| format!("https://many.example/client{index}"))
        .collect();
    let mut known = serde_json::Map::new();
    for client in &hosted {
        known.insert(
            client.clone(),
            json!({
                "client_id": client,
                "client_name": "Pinned",
                "redirect_uris": ["https://many.example/cb"],
            }),
        );
    }
    known.insert(
        "https://elsewhere.example/client".to_owned(),
        json!({
            "client_id": "https://elsewhere.example/client",
            "client_name": "Pinned",
            "redirect_uris": ["https://elsewhere.example/cb"],
        }),
    );
    let app = app_with_pinned(
        pool.clone(),
        &Documents::new(),
        &Value::Object(known).to_string(),
    );

    for (index, client) in hosted.iter().take(20).enumerate() {
        for share in 0..MAX_PENDING_PER_SOURCE {
            let state = format!("c{index}-{share}");
            let path = authorize_path(
                &[
                    ("client_id", client),
                    ("redirect_uri", "https://many.example/cb"),
                    ("state", &state),
                ],
                &[],
            );
            let started = authorize_from(&app, "203.0.113.5", &path).await;
            assert_eq!(started.status, StatusCode::FOUND, "{}", started.text());
            assert!(
                started
                    .header(header::LOCATION)
                    .is_some_and(|location| location.starts_with(&format!("{WEB}/oauth/consent/"))),
                "{path}: {}",
                started.text()
            );
        }
    }

    let over = authorize_from(
        &app,
        "203.0.113.6",
        &authorize_path(
            &[
                ("client_id", &hosted[20]),
                ("redirect_uri", "https://many.example/cb"),
                ("state", "over"),
            ],
            &[],
        ),
    )
    .await;
    let pairs = redirect_query(&over);
    assert_eq!(
        param(&pairs, "error"),
        Some("temporarily_unavailable"),
        "the twenty-first client of the host waits: {}",
        over.text()
    );

    let elsewhere = authorize_from(
        &app,
        "203.0.113.6",
        &authorize_path(
            &[
                ("client_id", "https://elsewhere.example/client"),
                ("redirect_uri", "https://elsewhere.example/cb"),
            ],
            &[],
        ),
    )
    .await;
    assert!(
        elsewhere
            .header(header::LOCATION)
            .is_some_and(|location| location.starts_with(&format!("{WEB}/oauth/consent/"))),
        "another host still connects: {}",
        elsewhere.text()
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn behind_a_loopback_proxy_the_forwarded_address_is_the_source_and_a_client_cannot_choose_one(
    pool: PgPool,
) {
    let documents = documents_for_the_fixture_client();
    let app = app_with_documents(pool.clone(), &documents);
    // The proxy on this machine (a loopback connection) appends the address of its client to X-Forwarded-For.
    let proxied = |forwarded: &str, state: &str, peer: &str| {
        let mut request = get(&authorize_path(&[("state", state)], &[]));
        request.headers_mut().insert(
            "x-forwarded-for",
            HeaderValue::from_str(forwarded).expect("a header value"),
        );
        from_source(request, peer)
    };
    for index in 0..SOURCE_REQUESTS_PER_MINUTE {
        let state = format!("p{index}");
        let started = send(app.clone(), proxied("198.51.100.9", &state, "127.0.0.1")).await;
        assert_eq!(started.status, StatusCode::FOUND, "{}", started.text());
    }
    let limited = send(app.clone(), proxied("198.51.100.9", "over", "127.0.0.1")).await;
    assert_eq!(
        param(&redirect_query(&limited), "error"),
        Some("temporarily_unavailable")
    );
    let other = send(app.clone(), proxied("198.51.100.10", "b", "127.0.0.1")).await;
    assert_eq!(
        other.status,
        StatusCode::FOUND,
        "another client behind the proxy connects"
    );

    // From a connection of its own, a client cannot choose its source by sending the header: the header is not read there. Twenty
    // requests with twenty forged addresses are one source's twenty, and the next one is refused whatever address it names.
    for index in 0..SOURCE_REQUESTS_PER_MINUTE {
        let forged = format!("192.0.2.{}", index + 1);
        let state = format!("r{index}");
        let started = send(app.clone(), proxied(&forged, &state, "203.0.113.99")).await;
        assert_eq!(started.status, StatusCode::FOUND, "{}", started.text());
    }
    let refused = send(
        app.clone(),
        proxied("192.0.2.200", "r-over", "203.0.113.99"),
    )
    .await;
    assert_eq!(
        param(&redirect_query(&refused), "error"),
        Some("temporarily_unavailable"),
        "a header from a remote connection does not change its source"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn two_binding_cookies_of_one_name_bind_nothing(pool: PgPool) {
    let documents = documents_for_the_fixture_client();
    let (_, session) = admin_session(&pool).await;
    let app = app_with_documents(pool.clone(), &documents);

    // The attacker's browser starts the request R, so its binding is the one that R accepts. The attacker's binding can reach the
    // victim's browser through another host of the parent domain (milestone M5, review finding 3).
    let attackers = authorize(&app, &authorize_path(&[], &[])).await;
    let request = request_id(&attackers);
    let injected = binding(&attackers);
    // The victim's browser has a request of its own, with its own binding, and it holds both cookies of the name.
    let victims = authorize(&app, &authorize_path(&[("state", "victim")], &[])).await;
    let own = binding(&victims);

    // Neither binding is trusted when two cookies of the name are sent, in either order: the request is not found, for reading and
    // for both decisions, and nothing is decided.
    for both in [format!("{injected}; {own}"), format!("{own}; {injected}")] {
        for (method, path) in [
            ("GET", consent_path(&request)),
            ("POST", format!("{}/approve", consent_path(&request))),
            ("POST", format!("{}/deny", consent_path(&request))),
        ] {
            let reply = send(
                app.clone(),
                bound(bare(method, &path, Some(&session)), &both),
            )
            .await;
            assert_eq!(
                reply.status,
                StatusCode::NOT_FOUND,
                "{method} {path} with the cookies {both}: {}",
                reply.text()
            );
        }
    }
    let still_pending: bool =
        sqlx::query_scalar("SELECT decided_at IS NULL FROM oauth_requests WHERE request_hash = $1")
            .bind(tokens::hash(&request))
            .fetch_one(&pool)
            .await
            .expect("the request");
    assert!(still_pending, "a refused decision decides nothing");

    // A cookie of the name without the prefix is not the binding of an https server.
    let plain = injected.replacen("__Host-", "", 1);
    let read = send(
        app.clone(),
        bound(bare("GET", &consent_path(&request), Some(&session)), &plain),
    )
    .await;
    assert_eq!(read.status, StatusCode::NOT_FOUND, "{}", read.text());

    // The browser that started R, with its one cookie, reads and approves it.
    let read = send(
        app.clone(),
        bound(
            bare("GET", &consent_path(&request), Some(&session)),
            &injected,
        ),
    )
    .await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.text());
}

#[sqlx::test(migrations = "./migrations")]
async fn on_plain_http_the_binding_cookie_has_its_own_name_and_path(pool: PgPool) {
    // A development server on plain http: the `__Host-` prefix cannot be used there, so the cookie keeps its name and its path (milestone
    // M5, review finding 3).
    let documents = documents_for_the_fixture_client();
    let (_, session) = admin_session(&pool).await;
    let mut state = AppState::new(
        pool.clone(),
        config_with(&[
            ("TASKEL_PUBLIC_URL", "http://127.0.0.1:8787"),
            ("TASKEL_WEB_URL", "http://127.0.0.1:8787"),
        ]),
    );
    state.client_metadata = Arc::new(ClientRegistry::new(documents.clone()));
    let app = build_app(state);

    let started = authorize(&app, &authorize_path(&[], &[])).await;
    assert_eq!(started.status, StatusCode::FOUND, "{}", started.text());
    let set = started
        .header(header::SET_COOKIE)
        .expect("the redirect sets the binding cookie");
    assert!(set.starts_with("qd_oauth_request="), "{set}");
    assert!(set.contains("Path=/api/v1/oauth/requests;"), "{set}");
    assert!(!set.contains("Secure"), "{set}");

    let read = send(
        app.clone(),
        bound(
            bare("GET", &consent_path(&request_id(&started)), Some(&session)),
            &binding(&started),
        ),
    )
    .await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.text());
}

#[sqlx::test(migrations = "./migrations")]
async fn a_request_with_one_hundred_and_one_parameters_is_a_page_that_says_so(pool: PgPool) {
    let documents = documents_for_the_fixture_client();
    let app = app_with_documents(pool.clone(), &documents);
    // The six parameters of a valid request and ninety-five that the endpoint ignores: 101 in all, one more than it may carry. The
    // client and its redirect are valid, but nothing is parsed, so the answer is a page with no redirect, and it names the cause.
    let names: Vec<String> = (0..95).map(|index| format!("extra{index}")).collect();
    let extras: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), "1")).collect();
    let mut english = get(&authorize_path(&extras, &[]));
    english
        .headers_mut()
        .insert(header::ACCEPT_LANGUAGE, HeaderValue::from_static("en"));
    let refused = send(app.clone(), english).await;
    assert_eq!(
        refused.status,
        StatusCode::BAD_REQUEST,
        "{}",
        refused.text()
    );
    assert!(
        refused.header(header::LOCATION).is_none(),
        "a page, never a redirect"
    );
    assert!(
        refused
            .text()
            .contains("The request has too many parameters."),
        "{}",
        refused.text()
    );

    // One hundred parameters are the most a request may carry, and that one is accepted.
    let accepted = authorize(&app, &authorize_path(&extras[..94], &[])).await;
    assert_eq!(accepted.status, StatusCode::FOUND, "{}", accepted.text());
}

#[sqlx::test(migrations = "./migrations")]
async fn a_request_with_very_many_parameters_is_refused_at_once(pool: PgPool) {
    let documents = documents_for_the_fixture_client();
    let app = app_with_documents(pool.clone(), &documents);
    // 200,000 distinct names in about 1.2 MB: under the body limit, so only the parameter limit can refuse them. Every form
    // parameter is read once in order, so a refusal that compares every pair with every other pair would take minutes.
    let form: String = (0..200_000_u32)
        .map(|index| format!("{}=&", name_of(index)))
        .collect();
    for path in ["/oauth/token", "/oauth/revoke"] {
        let started = std::time::Instant::now();
        let request = Request::builder()
            .method("POST")
            .uri(path)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(Body::from(form.clone()))
            .expect("the request is valid");
        let reply = send(app.clone(), request).await;
        let elapsed = started.elapsed();

        assert_eq!(
            reply.status,
            StatusCode::BAD_REQUEST,
            "{path}: {}",
            reply.text()
        );
        assert_eq!(reply.json()["error"], "invalid_request", "{path}");
        assert!(
            elapsed < std::time::Duration::from_secs(5),
            "{path} took {elapsed:?}"
        );
    }

    // A request line of the `http` crate holds at most 65,534 bytes, so the query is 10,000 names of six bytes each.
    let query: String = (0..10_000_u32)
        .map(|index| format!("{}=&", name_of(index)))
        .collect();
    let started = std::time::Instant::now();
    let reply = send(app, get(&format!("/oauth/authorize?{query}"))).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{}", reply.text());
    assert!(
        reply.header(header::LOCATION).is_none(),
        "a request with no valid client gets a page, never a redirect"
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}

/// A second client of the consent tests, whose consents are the dead grants of the limit tests (milestone M7-0S, item 2).
const OLD_CLIENT: &str = "https://old.example/m";

/// Approves the request that `started` stored, as the browser that started it does, with the staff session `session`.
async fn approve(app: &Router, session: &str, started: &Reply) -> Reply {
    send(
        app.clone(),
        bound(
            bare(
                "POST",
                &format!("{}/approve", consent_path(&request_id(started))),
                Some(session),
            ),
            &binding(started),
        ),
    )
    .await
}

/// Inserts `count` consents of `client_id` for `user`. They are not revoked and run for a year, and they are dead grants: no token of
/// them works (milestone M7-0S, item 2). With `token_ended` each holds an access token that has run out; without it, a consent holds
/// no token at all.
async fn insert_dead_grants(
    pool: &PgPool,
    user: Uuid,
    client_id: &str,
    count: i32,
    token_ended: bool,
) {
    sqlx::query(
        "WITH granted AS ( \
             INSERT INTO oauth_grants (id, user_id, client_id, client_host, scopes, created_at, expires_at) \
             SELECT gen_random_uuid(), $1, $2, 'old.example', ARRAY['mcp'], now(), now() + interval '1 year' \
             FROM generate_series(1, $3) RETURNING id) \
         INSERT INTO oauth_tokens (id, token_hash, grant_id, kind, created_at, expires_at) \
         SELECT gen_random_uuid(), gen_random_uuid()::text, id, 'access', now() - interval '2 hours', now() - interval '1 hour' \
         FROM granted WHERE $4",
    )
    .bind(user)
    .bind(client_id)
    .bind(count)
    .bind(token_ended)
    .execute(pool)
    .await
    .expect("the dead grants");
}

/// Inserts one consent of `client_id` for `user` that works: it is not revoked, runs for a year, and holds an access token that lasts an
/// hour. Returns its id.
async fn insert_live_grant(pool: &PgPool, user: Uuid, client_id: &str) -> Uuid {
    let grant = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO oauth_grants (id, user_id, client_id, client_host, scopes, created_at, expires_at) \
         VALUES ($1, $2, $3, 'claude.example', ARRAY['mcp'], now(), now() + interval '1 year')",
    )
    .bind(grant)
    .bind(user)
    .bind(client_id)
    .execute(pool)
    .await
    .expect("the live grant");
    sqlx::query(
        "INSERT INTO oauth_tokens (id, token_hash, grant_id, kind, created_at, expires_at) \
         VALUES ($1, $2, $3, 'access', now(), now() + interval '1 hour')",
    )
    .bind(Uuid::now_v7())
    .bind(tokens::hash(&format!("qda_{}", Uuid::now_v7())))
    .bind(grant)
    .execute(pool)
    .await
    .expect("its access token");
    grant
}

/// The number of consents of `user` for `client_id`, dead or alive.
async fn grants_for(pool: &PgPool, user: Uuid, client_id: &str) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM oauth_grants WHERE user_id = $1 AND client_id = $2")
        .bind(user)
        .bind(client_id)
        .fetch_one(pool)
        .await
        .expect("the count")
}

#[sqlx::test(migrations = "./migrations")]
async fn dead_grants_do_not_count_toward_the_limit_of_twenty(pool: PgPool) {
    let documents = documents_for_the_fixture_client();
    let (admin, session) = admin_session(&pool).await;
    // Twenty consents that work no more: ten with no token at all, and ten whose access token has run out (milestone M7-0S, item 2).
    insert_dead_grants(&pool, admin, OLD_CLIENT, 10, false).await;
    insert_dead_grants(&pool, admin, OLD_CLIENT, 10, true).await;
    let app = app_with_documents(pool.clone(), &documents);

    let started = authorize(&app, &authorize_path(&[], &[])).await;
    let approved = approve(&app, &session, &started).await;
    assert_eq!(
        approved.status,
        StatusCode::OK,
        "the dead consents are not counted: {}",
        approved.text()
    );
    assert_eq!(grants_for(&pool, admin, CLIENT).await, 1, "the new consent");
    // The approval removes the dead consents of its own client only; those of another client stay as they were.
    assert_eq!(grants_for(&pool, admin, OLD_CLIENT).await, 20);
}

#[sqlx::test(migrations = "./migrations")]
async fn an_approval_removes_the_dead_grants_of_its_own_client(pool: PgPool) {
    let documents = documents_for_the_fixture_client();
    let (admin, session) = admin_session(&pool).await;
    insert_dead_grants(&pool, admin, CLIENT, 10, false).await;
    insert_dead_grants(&pool, admin, CLIENT, 10, true).await;
    let app = app_with_documents(pool.clone(), &documents);

    let started = authorize(&app, &authorize_path(&[], &[])).await;
    let approved = approve(&app, &session, &started).await;
    assert_eq!(approved.status, StatusCode::OK, "{}", approved.text());
    assert_eq!(
        grants_for(&pool, admin, CLIENT).await,
        1,
        "the dead consents of the client are gone, and the new one stays"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn an_approval_never_touches_a_live_grant_of_the_same_client(pool: PgPool) {
    let documents = documents_for_the_fixture_client();
    let (admin, session) = admin_session(&pool).await;
    // The first installation of the client holds a consent that works. The second one left a dead consent behind.
    let live = insert_live_grant(&pool, admin, CLIENT).await;
    insert_dead_grants(&pool, admin, CLIENT, 1, true).await;
    let app = app_with_documents(pool.clone(), &documents);

    let started = authorize(&app, &authorize_path(&[], &[])).await;
    let approved = approve(&app, &session, &started).await;
    assert_eq!(approved.status, StatusCode::OK, "{}", approved.text());

    assert_eq!(
        grants_for(&pool, admin, CLIENT).await,
        2,
        "the live consent and the new one; the dead one is gone"
    );
    let revoked: bool =
        sqlx::query_scalar("SELECT revoked_at IS NOT NULL FROM oauth_grants WHERE id = $1")
            .bind(live)
            .fetch_one(&pool)
            .await
            .expect("the live consent");
    assert!(!revoked, "the other installation's consent is not revoked");
    let working: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM oauth_tokens WHERE grant_id = $1 AND retired_at IS NULL AND expires_at > now()",
    )
    .bind(live)
    .fetch_one(&pool)
    .await
    .expect("its tokens");
    assert_eq!(working, 1, "its token still works");
}

#[sqlx::test(migrations = "./migrations")]
async fn a_consent_whose_code_waits_for_its_exchange_is_not_a_dead_one(pool: PgPool) {
    let documents = documents_for_the_fixture_client();
    let (admin, session) = admin_session(&pool).await;
    let app = app_with_documents(pool.clone(), &documents);
    // The first installation has approved, and has not exchanged its code yet: its consent holds no token, but its code is alive.
    let first = authorize(&app, &authorize_path(&[], &[])).await;
    assert_eq!(approve(&app, &session, &first).await.status, StatusCode::OK);
    // The second installation approves the same client straight after. The first consent is live, so it stays.
    let second = authorize(&app, &authorize_path(&[("state", "second")], &[])).await;
    assert_eq!(
        approve(&app, &session, &second).await.status,
        StatusCode::OK
    );

    let waiting: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM oauth_codes c JOIN oauth_grants g ON g.id = c.grant_id \
         WHERE g.user_id = $1 AND c.used_at IS NULL AND c.expires_at > now()",
    )
    .bind(admin)
    .fetch_one(&pool)
    .await
    .expect("the count");
    assert_eq!(waiting, 2, "both codes still wait for their exchange");
    assert_eq!(
        grants_for(&pool, admin, CLIENT).await,
        2,
        "both consents stand"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn an_approval_refuses_a_person_deactivated_after_their_request_was_read(pool: PgPool) {
    let documents = documents_for_the_fixture_client();
    let (admin, session) = admin_session(&pool).await;
    let app = app_with_documents(pool.clone(), &documents);
    let started = authorize(&app, &authorize_path(&[], &[])).await;
    assert_eq!(started.status, StatusCode::FOUND, "{}", started.text());
    let request = request_id(&started);
    // The value of the binding cookie, which the consent endpoints compare with the hash they store.
    let cookie = binding(&started);
    let value = cookie.split_once('=').expect("a name and a value").1;

    // The request was authenticated while the person was active, and the person is deactivated before the approval runs. The approval
    // reads the person again under its lock (milestone M7-0S, item 3).
    let actor = seed::actor(&pool, &session).await;
    seed::set_user_active(&pool, admin, false).await;
    let refused =
        oauth_requests::approve(&pool, &actor, &request, Some(value), PUBLIC, Utc::now()).await;
    assert!(
        matches!(refused, Err(AppError::Unauthorized)),
        "a deactivated person approves nothing: {refused:?}"
    );
    assert_eq!(
        grants_for(&pool, admin, CLIENT).await,
        0,
        "a refused approval makes no consent"
    );
    let pending: i64 =
        sqlx::query_scalar("SELECT count(*) FROM oauth_requests WHERE decided_at IS NULL")
            .fetch_one(&pool)
            .await
            .expect("the count");
    assert_eq!(pending, 1, "the request stays pending");
}
