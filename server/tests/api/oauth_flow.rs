//! The OAuth flow of milestone M5-B (`docs/milestones/M5-oauth.md`): the token endpoint with both grants, the PKCE and binding checks of
//! a code, rotation and reuse, revocation (RFC 7009), the grants list and its disconnect, OAuth tokens on `/mcp` and their refusal
//! everywhere else, the actor and the label of an OAuth call, the revocation that a deactivation or a password reset makes, and the
//! host check of the endpoint. No test reaches the network: the client metadata comes from the table of `common::oauth`.

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use serde_json::json;
use sqlx::PgPool;
use taskel_server::{
    auth::tokens,
    domain::{
        common::UserRole,
        oauth_requests::{CLIENT_REQUESTS_PER_MINUTE, SOURCE_REQUESTS_PER_MINUTE},
    },
};
use url::{Url, form_urlencoded};
use uuid::Uuid;

use crate::common::{
    Reply, bare, get,
    mcp::{self, PROTOCOL},
    oauth::{
        CALLBACK, CLIENT, Documents, PUBLIC, app_with_documents, authorize_path, binding, bound,
        document, fixture_document, from_source, param, request_id,
    },
    seed, send, tickets, work,
};

/// The PKCE verifier of the fixtures: the worked example of RFC 7636, Appendix B. Its S256 challenge is the fixtures' `CHALLENGE`.
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";

/// The host of the fixture client, which the consent shows and which labels its calls.
const CLIENT_HOST: &str = "claude.example";

/// A second client of the tests, for the binding and revocation checks. Its document lists its own callback.
const OTHER_CLIENT: &str = "https://other.example/oauth/metadata";

/// The form fields of a request, in their order.
type Form = Vec<(String, String)>;

/// The fields of a `(name, value)` list.
fn form(list: &[(&str, &str)]) -> Form {
    list.iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect()
}

/// Replaces or adds the `changes` fields of `fields`, and drops the `omit` ones.
fn apply(fields: &mut Form, changes: &[(&str, &str)], omit: &[&str]) {
    fields.retain(|(name, _)| {
        !omit.contains(&name.as_str())
            && !changes.iter().any(|(changed, _)| *changed == name.as_str())
    });
    for (name, value) in changes {
        fields.push(((*name).to_owned(), (*value).to_owned()));
    }
}

/// The fields of a code exchange (RFC 6749, section 4.1.3) with the fixtures' verifier, changed as `changes` says and without `omit`.
fn code_exchange(code: &str, changes: &[(&str, &str)], omit: &[&str]) -> Form {
    let mut fields = form(&[
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", CALLBACK),
        ("client_id", CLIENT),
        ("code_verifier", VERIFIER),
    ]);
    apply(&mut fields, changes, omit);
    fields
}

/// The fields of a refresh (RFC 6749, section 6).
fn refresh_request(refresh: &str, changes: &[(&str, &str)], omit: &[&str]) -> Form {
    let mut fields = form(&[
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh),
        ("client_id", CLIENT),
    ]);
    apply(&mut fields, changes, omit);
    fields
}

/// A form-encoded POST to `path` with `fields`.
async fn post_form(app: &Router, path: &str, fields: &Form) -> Reply {
    let mut body = form_urlencoded::Serializer::new(String::new());
    for (name, value) in fields {
        body.append_pair(name, value);
    }
    let request = Request::builder()
        .method("POST")
        .uri(path)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(body.finish()))
        .expect("the request is valid");
    send(app.clone(), request).await
}

/// The same form-encoded POST, as sent from `ip` (the source the OAuth limits count, milestone M5, review finding 1).
async fn post_form_from(app: &Router, ip: &str, path: &str, fields: &Form) -> Reply {
    let mut body = form_urlencoded::Serializer::new(String::new());
    for (name, value) in fields {
        body.append_pair(name, value);
    }
    let request = Request::builder()
        .method("POST")
        .uri(path)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(body.finish()))
        .expect("the request is valid");
    send(app.clone(), from_source(request, ip)).await
}

/// A token request with `fields`.
async fn token(app: &Router, fields: &Form) -> Reply {
    post_form(app, "/oauth/token", fields).await
}

/// `count` parameters that the endpoints ignore, so that a request can carry a chosen number of them.
fn padding(count: usize) -> Form {
    (0..count)
        .map(|index| (format!("extra{index}"), "1".to_owned()))
        .collect()
}

/// The fixtures' server and an administrator with a session. The client's document is the fixture one, and the other client's too.
async fn setup(pool: &PgPool) -> (Router, Uuid, String) {
    let documents = Documents::new();
    documents.serve(CLIENT, &fixture_document());
    documents.serve(
        OTHER_CLIENT,
        &document(OTHER_CLIENT, &["https://other.example/cb"]),
    );
    let admin = seed::staff(pool, "admin@taskel.test", UserRole::Admin).await;
    let session = seed::session_for(pool, admin).await;
    (app_with_documents(pool.clone(), &documents), admin, session)
}

/// The `(name, value)` pairs of an absolute address's query.
fn query_of(address: &str) -> Vec<(String, String)> {
    Url::parse(address)
        .expect("an absolute address")
        .query_pairs()
        .map(|(name, value)| (name.into_owned(), value.into_owned()))
        .collect()
}

/// Starts an authorization request with `overrides` of the fixtures, and approves it with `session`. Returns the authorization code.
async fn approve_code(app: &Router, session: &str, overrides: &[(&str, &str)]) -> String {
    let started = send(app.clone(), get(&authorize_path(overrides, &[]))).await;
    assert_eq!(started.status, StatusCode::FOUND, "{}", started.text());
    let request = request_id(&started);
    let cookie = binding(&started);
    let approved = send(
        app.clone(),
        bound(
            bare(
                "POST",
                &format!("/api/v1/oauth/requests/{request}/approve"),
                Some(session),
            ),
            &cookie,
        ),
    )
    .await;
    assert_eq!(approved.status, StatusCode::OK, "{}", approved.text());
    let redirect = approved.json()["redirect_to"]
        .as_str()
        .expect("the redirect")
        .to_owned();
    param(&query_of(&redirect), "code")
        .expect("the code")
        .to_owned()
}

/// The access token and the refresh token (when there is one) of a successful token answer.
fn tokens_of(reply: &Reply) -> (String, Option<String>) {
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let answer = reply.json();
    (
        answer["access_token"]
            .as_str()
            .expect("an access token")
            .to_owned(),
        answer["refresh_token"].as_str().map(str::to_owned),
    )
}

/// The `error` code of a refused token request.
fn refusal_of(reply: &Reply) -> String {
    assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{}", reply.text());
    reply.json()["error"]
        .as_str()
        .expect("an RFC 6749 error")
        .to_owned()
}

/// Asserts that the MCP endpoint lets `token` in: a `tools/list` answers 200.
async fn mcp_accepts(app: &Router, token: &str, case: &str) {
    let reply = mcp::post_with(
        app,
        Some(token),
        &mcp::request("tools/list", json!({})),
        &[],
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{case}: {}", reply.text());
}

/// Asserts that the MCP endpoint refuses `token` with the JSON envelope and the challenge of a sent, invalid token.
async fn mcp_refuses(app: &Router, token: &str, case: &str) {
    let reply = mcp::post_with(
        app,
        Some(token),
        &mcp::request("tools/list", json!({})),
        &[],
    )
    .await;
    assert_eq!(
        reply.status,
        StatusCode::UNAUTHORIZED,
        "{case}: {}",
        reply.text()
    );
    assert_eq!(reply.json()["error"]["code"], "unauthorized", "{case}");
}

/// The grants list of the caller with `session`, as the settings page reads it.
async fn grants_of(app: &Router, session: &str) -> serde_json::Value {
    send(
        app.clone(),
        bare("GET", "/api/v1/oauth/grants", Some(session)),
    )
    .await
    .json()
}

/// The id of the grant that the newest consent of `user_id` made.
async fn newest_grant(pool: &PgPool, user_id: Uuid) -> Uuid {
    sqlx::query_scalar(
        "SELECT id FROM oauth_grants WHERE user_id = $1 ORDER BY created_at DESC, id DESC LIMIT 1",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await
    .expect("the grant")
}

/// Whether a grant is revoked.
async fn is_revoked(pool: &PgPool, grant: Uuid) -> bool {
    sqlx::query_scalar::<_, bool>("SELECT revoked_at IS NOT NULL FROM oauth_grants WHERE id = $1")
        .bind(grant)
        .fetch_one(pool)
        .await
        .expect("the grant")
}

#[sqlx::test(migrations = "./migrations")]
async fn the_whole_flow_ends_in_mcp_calls_and_a_refresh_keeps_the_connection(pool: PgPool) {
    let (app, _, session) = setup(&pool).await;
    let code = approve_code(&app, &session, &[("scope", "offline_access")]).await;

    let issued = token(&app, &code_exchange(&code, &[], &[])).await;
    assert_eq!(
        issued.header(header::CACHE_CONTROL).as_deref(),
        Some("no-store")
    );
    let answer = issued.json();
    assert_eq!(answer["token_type"], "Bearer");
    assert_eq!(answer["expires_in"], 3600, "{answer}");
    assert_eq!(answer["scope"], "mcp offline_access");
    let access = answer["access_token"]
        .as_str()
        .expect("an access token")
        .to_owned();
    let refresh = answer["refresh_token"]
        .as_str()
        .expect("a refresh token")
        .to_owned();
    assert!(access.starts_with("qda_"), "{access}");
    assert!(refresh.starts_with("qdr_"), "{refresh}");

    mcp_accepts(&app, &access, "the first access token").await;
    let call = mcp::call(&app, &access, "get_me", json!({})).await;
    assert!(!mcp::failed(&call), "{call}");

    let refreshed = token(&app, &refresh_request(&refresh, &[], &[])).await;
    let (access_two, refresh_two) = tokens_of(&refreshed);
    let refresh_two = refresh_two.expect("the refresh replaces the refresh token");
    assert_ne!(access_two, access);
    assert_ne!(refresh_two, refresh);
    mcp_accepts(&app, &access_two, "the access token of the refresh").await;
    mcp_accepts(&app, &access, "the first access token until its hour ends").await;
}

#[sqlx::test(migrations = "./migrations")]
async fn the_access_token_lasts_an_hour_and_a_grant_that_ends_sooner_caps_its_tokens(pool: PgPool) {
    let (app, admin, session) = setup(&pool).await;
    let code = approve_code(&app, &session, &[("scope", "offline_access")]).await;

    let (access, _) = tokens_of(&token(&app, &code_exchange(&code, &[], &[])).await);
    let grant = newest_grant(&pool, admin).await;
    let access_lifetime: i64 = sqlx::query_scalar(
        "SELECT (EXTRACT(EPOCH FROM (expires_at - created_at)))::bigint FROM oauth_tokens \
         WHERE grant_id = $1 AND kind = 'access'",
    )
    .bind(grant)
    .fetch_one(&pool)
    .await
    .expect("the access token");
    assert_eq!(access_lifetime, 3600, "an hour");
    let refresh_days: i64 = sqlx::query_scalar(
        "SELECT (EXTRACT(EPOCH FROM (expires_at - created_at)) / 86400)::bigint FROM oauth_tokens \
         WHERE grant_id = $1 AND kind = 'refresh'",
    )
    .bind(grant)
    .fetch_one(&pool)
    .await
    .expect("the refresh token");
    assert_eq!(refresh_days, 30, "thirty days at most");
    mcp_accepts(&app, &access, "the access token").await;

    // A grant that ends in ten minutes caps its tokens at its end.
    let second_code = approve_code(&app, &session, &[("scope", "offline_access")]).await;
    let second = newest_grant(&pool, admin).await;
    sqlx::query("UPDATE oauth_grants SET expires_at = now() + interval '10 minutes' WHERE id = $1")
        .bind(second)
        .execute(&pool)
        .await
        .expect("the grant ends sooner");
    let capped = token(&app, &code_exchange(&second_code, &[], &[])).await;
    let expires_in = capped.json()["expires_in"].as_i64().expect("the lifetime");
    assert!((500..=600).contains(&expires_in), "{expires_in}");
    let same_end: bool = sqlx::query_scalar(
        "SELECT bool_and(t.expires_at = g.expires_at) FROM oauth_tokens t \
         JOIN oauth_grants g ON g.id = t.grant_id WHERE g.id = $1",
    )
    .bind(second)
    .fetch_one(&pool)
    .await
    .expect("the tokens");
    assert!(same_end, "every token of the grant ends with it");
}

#[sqlx::test(migrations = "./migrations")]
async fn a_code_is_used_once_and_its_second_use_revokes_the_grant_and_its_tokens(pool: PgPool) {
    let (app, admin, session) = setup(&pool).await;
    let code = approve_code(&app, &session, &[("scope", "offline_access")]).await;
    let (access, refresh) = tokens_of(&token(&app, &code_exchange(&code, &[], &[])).await);
    let refresh = refresh.expect("a refresh token");

    let again = token(&app, &code_exchange(&code, &[], &[])).await;
    assert_eq!(refusal_of(&again), "invalid_grant", "{}", again.text());
    assert_eq!(
        again.header(header::CACHE_CONTROL).as_deref(),
        Some("no-store")
    );

    let grant = newest_grant(&pool, admin).await;
    assert!(
        is_revoked(&pool, grant).await,
        "a second use revokes the grant"
    );
    mcp_refuses(&app, &access, "the access token of the first use").await;
    assert_eq!(
        refusal_of(&token(&app, &refresh_request(&refresh, &[], &[])).await),
        "invalid_grant",
        "the refresh token of the grant stops too"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_used_code_is_kept_while_its_grant_lives_so_its_replay_revokes_the_grant(pool: PgPool) {
    let (app, admin, session) = setup(&pool).await;
    let code = approve_code(&app, &session, &[("scope", "offline_access")]).await;
    let (access, _) = tokens_of(&token(&app, &code_exchange(&code, &[], &[])).await);
    let grant = newest_grant(&pool, admin).await;

    // The used code has run out, and a new authorization request sweeps the expired codes.
    sqlx::query(
        "UPDATE oauth_codes SET expires_at = now() - interval '1 hour' WHERE grant_id = $1",
    )
    .bind(grant)
    .execute(&pool)
    .await
    .expect("the code has run out");
    let started = send(app.clone(), get(&authorize_path(&[], &[]))).await;
    assert_eq!(started.status, StatusCode::FOUND, "{}", started.text());

    let again = token(&app, &code_exchange(&code, &[], &[])).await;
    assert_eq!(refusal_of(&again), "invalid_grant", "{}", again.text());
    assert!(
        is_revoked(&pool, grant).await,
        "the second use of a used code revokes its grant, even after the sweep"
    );
    mcp_refuses(&app, &access, "the access token of the first use").await;
}

#[sqlx::test(migrations = "./migrations")]
async fn a_retired_refresh_token_is_kept_until_its_grant_ends_so_its_reuse_revokes_it(
    pool: PgPool,
) {
    let (app, admin, session) = setup(&pool).await;
    let code = approve_code(&app, &session, &[("scope", "offline_access")]).await;
    let (_, first) = tokens_of(&token(&app, &code_exchange(&code, &[], &[])).await);
    let first = first.expect("a refresh token");
    let (_, second) = tokens_of(&token(&app, &refresh_request(&first, &[], &[])).await);
    let second = second.expect("the refresh replaces the refresh token");
    let grant = newest_grant(&pool, admin).await;

    // The retired token has run out. The next refresh issues tokens, which must not delete the retired one.
    sqlx::query(
        "UPDATE oauth_tokens SET expires_at = now() - interval '1 hour' \
         WHERE grant_id = $1 AND retired_at IS NOT NULL",
    )
    .bind(grant)
    .execute(&pool)
    .await
    .expect("the retired token has run out");
    let (_, third) = tokens_of(&token(&app, &refresh_request(&second, &[], &[])).await);
    assert!(third.is_some(), "the grant still refreshes");
    assert!(
        !is_revoked(&pool, grant).await,
        "the grant is live before the reuse"
    );

    // The reuse comes after the grace window of the retirement (M7-0S, item 1), so it is a reuse and not a lost answer.
    sqlx::query(
        "UPDATE oauth_tokens SET retired_at = now() - interval '31 seconds' WHERE token_hash = $1",
    )
    .bind(tokens::hash(&first))
    .execute(&pool)
    .await
    .expect("the retirement is 31 seconds old");
    assert_eq!(
        refusal_of(&token(&app, &refresh_request(&first, &[], &[])).await),
        "invalid_grant"
    );
    assert!(
        is_revoked(&pool, grant).await,
        "the reuse of a retired token revokes the grant, even after the token has run out"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_refresh_whose_answer_was_lost_is_repeated_within_the_grace_window(pool: PgPool) {
    let (app, admin, session) = setup(&pool).await;
    let code = approve_code(&app, &session, &[("scope", "offline_access")]).await;
    let (_, first) = tokens_of(&token(&app, &code_exchange(&code, &[], &[])).await);
    let first = first.expect("a refresh token");
    // The answer of this refresh never reaches the client, which still holds `first`.
    let (_, second) = tokens_of(&token(&app, &refresh_request(&first, &[], &[])).await);
    assert!(second.is_some(), "the replacement of the first refresh");
    let grant = newest_grant(&pool, admin).await;

    // Straight after, the client repeats the request with `first`. Inside the grace window the grant answers with new tokens.
    let (access, third) = tokens_of(&token(&app, &refresh_request(&first, &[], &[])).await);
    let third = third.expect("a refresh token");
    assert!(
        !is_revoked(&pool, grant).await,
        "a lost answer costs no connection"
    );
    mcp_accepts(&app, &access, "the access token of the repeated refresh").await;
    // The repeat retires the replacement that the lost answer left behind, so the grant keeps one live refresh token.
    let live: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM oauth_tokens WHERE grant_id = $1 AND kind = 'refresh' AND retired_at IS NULL",
    )
    .bind(grant)
    .fetch_one(&pool)
    .await
    .expect("the count");
    assert_eq!(live, 1, "one live refresh token per grant");
    let (_, fourth) = tokens_of(&token(&app, &refresh_request(&third, &[], &[])).await);
    assert!(fourth.is_some(), "the chain goes on from the repeat");
    assert!(!is_revoked(&pool, grant).await);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_repeated_refresh_token_is_answered_once_and_its_second_use_revokes_the_grant(
    pool: PgPool,
) {
    // Milestone M7 review: inside the grace window the repeat of a retired token is answered once. The repeat marks the token, so a
    // second use of the same retired token, still inside the window, is a reuse: it revokes the grant and every token of it.
    let (app, admin, session) = setup(&pool).await;
    let code = approve_code(&app, &session, &[("scope", "offline_access")]).await;
    let (_, first) = tokens_of(&token(&app, &code_exchange(&code, &[], &[])).await);
    let first = first.expect("a refresh token");
    // The answer of this refresh never reaches the client, which still holds `first`.
    let (_, _second) = tokens_of(&token(&app, &refresh_request(&first, &[], &[])).await);
    let grant = newest_grant(&pool, admin).await;

    // The first repeat, straight after the retirement, is answered with new tokens.
    let (access, third) = tokens_of(&token(&app, &refresh_request(&first, &[], &[])).await);
    let third = third.expect("a refresh token");
    assert!(
        !is_revoked(&pool, grant).await,
        "the first repeat costs no connection"
    );

    // The same retired token comes back again inside the window: a second use of it is a reuse, and the grant goes.
    assert_eq!(
        refusal_of(&token(&app, &refresh_request(&first, &[], &[])).await),
        "invalid_grant",
        "a second repeat of the same token is refused"
    );
    assert!(
        is_revoked(&pool, grant).await,
        "the second use of a repeated token revokes the grant"
    );
    mcp_refuses(&app, &access, "the access token of the first repeat").await;
    assert_eq!(
        refusal_of(&token(&app, &refresh_request(&third, &[], &[])).await),
        "invalid_grant",
        "the refresh token of the first repeat stops with the grant"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_retired_refresh_token_revokes_its_grant_only_after_the_grace_window(pool: PgPool) {
    let (app, admin, session) = setup(&pool).await;
    let code = approve_code(&app, &session, &[("scope", "offline_access")]).await;
    let (_, first) = tokens_of(&token(&app, &code_exchange(&code, &[], &[])).await);
    let first = first.expect("a refresh token");
    let (_, second) = tokens_of(&token(&app, &refresh_request(&first, &[], &[])).await);
    let second = second.expect("the replacement");
    let grant = newest_grant(&pool, admin).await;

    // `first` was retired 29 seconds ago, so its use is inside the window: it refreshes the grant once more.
    sqlx::query(
        "UPDATE oauth_tokens SET retired_at = now() - interval '29 seconds' WHERE token_hash = $1",
    )
    .bind(tokens::hash(&first))
    .execute(&pool)
    .await
    .expect("the retirement is 29 seconds old");
    let (access, third) = tokens_of(&token(&app, &refresh_request(&first, &[], &[])).await);
    let third = third.expect("a refresh token");
    assert!(!is_revoked(&pool, grant).await, "inside the window");

    // That repeat retired `second`. Its use 31 seconds after its retirement is outside the window: it revokes the grant and every
    // token of it.
    sqlx::query(
        "UPDATE oauth_tokens SET retired_at = now() - interval '31 seconds' WHERE token_hash = $1",
    )
    .bind(tokens::hash(&second))
    .execute(&pool)
    .await
    .expect("the retirement is 31 seconds old");
    assert_eq!(
        refusal_of(&token(&app, &refresh_request(&second, &[], &[])).await),
        "invalid_grant"
    );
    assert!(
        is_revoked(&pool, grant).await,
        "a reuse after the window revokes the grant"
    );
    mcp_refuses(&app, &access, "the access token of the repeated refresh").await;
    assert_eq!(
        refusal_of(&token(&app, &refresh_request(&third, &[], &[])).await),
        "invalid_grant",
        "the live refresh token of the revoked grant stops too"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_retired_refresh_token_inside_the_window_refreshes_only_for_its_own_client(pool: PgPool) {
    let (app, admin, session) = setup(&pool).await;
    let code = approve_code(&app, &session, &[("scope", "offline_access")]).await;
    let (_, first) = tokens_of(&token(&app, &code_exchange(&code, &[], &[])).await);
    let first = first.expect("a refresh token");
    let (_, _second) = tokens_of(&token(&app, &refresh_request(&first, &[], &[])).await);
    let grant = newest_grant(&pool, admin).await;

    // Inside the window, another client holding the retired token is refused, and the grant is not revoked by it.
    let other = token(
        &app,
        &refresh_request(&first, &[("client_id", OTHER_CLIENT)], &[]),
    )
    .await;
    assert_eq!(refusal_of(&other), "invalid_grant", "{}", other.text());
    assert!(
        !is_revoked(&pool, grant).await,
        "a refusal of another client revokes nothing"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_client_that_asks_the_token_endpoint_too_often_is_answered_429(pool: PgPool) {
    let (app, _, _) = setup(&pool).await;
    // The client's share is spent by three sources of twenty requests each (milestone M5, review finding 1). Each request reaches the
    // database and is refused there. The next one is refused before it reaches it.
    for index in 0..CLIENT_REQUESTS_PER_MINUTE {
        let source = format!("203.0.113.{}", 10 + index / SOURCE_REQUESTS_PER_MINUTE);
        let reply = post_form_from(
            &app,
            &source,
            "/oauth/token",
            &code_exchange("qdc_not-a-code", &[], &[]),
        )
        .await;
        assert_eq!(refusal_of(&reply), "invalid_grant", "{}", reply.text());
    }

    let limited = post_form_from(
        &app,
        "203.0.113.90",
        "/oauth/token",
        &code_exchange("qdc_not-a-code", &[], &[]),
    )
    .await;
    assert_eq!(
        limited.status,
        StatusCode::TOO_MANY_REQUESTS,
        "{}",
        limited.text()
    );
    assert!(
        limited.header(header::RETRY_AFTER).is_some(),
        "the answer says when to try again"
    );
    // An RFC 6749 section 5.2 code, as the checklist of the connectors asks (milestone M5, review finding 6).
    assert_eq!(limited.json()["error"], "invalid_request");
    assert_eq!(
        limited.header(header::CACHE_CONTROL).as_deref(),
        Some("no-store")
    );

    let other = post_form_from(
        &app,
        "203.0.113.91",
        "/oauth/token",
        &code_exchange("qdc_not-a-code", &[("client_id", OTHER_CLIENT)], &[]),
    )
    .await;
    assert_eq!(
        refusal_of(&other),
        "invalid_grant",
        "another client has its own budget"
    );
    // The client's own sixty are spent, so a new source of the same client is refused too: the client's count is the backstop of the
    // sources' shares. A second source connects while the first is limited only while the client has room (see the server's
    // `a_second_source_connects_while_the_first_is_limited`).
    let new_source = post_form_from(
        &app,
        "203.0.113.92",
        "/oauth/token",
        &code_exchange("qdc_not-a-code", &[], &[]),
    )
    .await;
    assert_eq!(
        new_source.status,
        StatusCode::TOO_MANY_REQUESTS,
        "the client's sixty are spent for every source: {}",
        new_source.text()
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_revocation_is_limited_per_client_and_per_source_and_so_is_one_without_a_client(
    pool: PgPool,
) {
    let (app, _, _) = setup(&pool).await;
    let unknown = format!("qdr_{}", "a".repeat(43));
    // Sixty revocations of the client from three sources, each answered 200 whether its token is known or not (review finding 5).
    for index in 0..CLIENT_REQUESTS_PER_MINUTE {
        let source = format!("203.0.113.{}", 10 + index / SOURCE_REQUESTS_PER_MINUTE);
        let reply = post_form_from(
            &app,
            &source,
            "/oauth/revoke",
            &form(&[("token", &unknown), ("client_id", CLIENT)]),
        )
        .await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    }
    let limited = post_form_from(
        &app,
        "203.0.113.90",
        "/oauth/revoke",
        &form(&[("token", &unknown), ("client_id", CLIENT)]),
    )
    .await;
    assert_eq!(
        limited.status,
        StatusCode::TOO_MANY_REQUESTS,
        "the 61st revocation of the client: {}",
        limited.text()
    );
    assert!(
        limited.header(header::RETRY_AFTER).is_some(),
        "and it says when to try again"
    );
    assert_eq!(limited.json()["error"], "invalid_request");

    // A revocation that names no client is counted for its source, so it is limited too (review finding 5).
    for _ in 0..SOURCE_REQUESTS_PER_MINUTE {
        let reply = post_form_from(
            &app,
            "203.0.113.91",
            "/oauth/revoke",
            &form(&[("token", &unknown)]),
        )
        .await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    }
    let anonymous = post_form_from(
        &app,
        "203.0.113.91",
        "/oauth/revoke",
        &form(&[("token", &unknown)]),
    )
    .await;
    assert_eq!(
        anonymous.status,
        StatusCode::TOO_MANY_REQUESTS,
        "a revocation without a client, past its source's share: {}",
        anonymous.text()
    );
    assert!(anonymous.header(header::RETRY_AFTER).is_some());
    let other_source = post_form_from(
        &app,
        "203.0.113.92",
        "/oauth/revoke",
        &form(&[("token", &unknown)]),
    )
    .await;
    assert_eq!(
        other_source.status,
        StatusCode::OK,
        "another source is not limited by it"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_revocation_that_names_an_invalid_client_is_refused_before_it_is_counted(pool: PgPool) {
    let (app, _, _) = setup(&pool).await;
    let unknown = format!("qdr_{}", "a".repeat(43));
    // A client_id that is not a client identifier is refused, so the limit never keeps such a key (review finding 4). Its token is not
    // revoked either.
    let refused = post_form(
        &app,
        "/oauth/revoke",
        &form(&[("token", &unknown), ("client_id", "not a client")]),
    )
    .await;
    assert_eq!(refusal_of(&refused), "invalid_client", "{}", refused.text());
}

#[sqlx::test(migrations = "./migrations")]
async fn a_request_of_one_hundred_and_one_parameters_is_refused_before_it_is_read(pool: PgPool) {
    let (app, _, session) = setup(&pool).await;
    let code = approve_code(&app, &session, &[]).await;

    // The five fields of an exchange and ninety-six that the endpoint ignores: one more parameter than a request may carry. The answer
    // names the cause, and the code is not read, so the request of one hundred parameters still uses it (review finding 7).
    let mut too_many = code_exchange(&code, &[], &[]);
    too_many.extend(padding(96));
    let refused = token(&app, &too_many).await;
    assert_eq!(
        refused.status,
        StatusCode::BAD_REQUEST,
        "{}",
        refused.text()
    );
    assert_eq!(refused.json()["error"], "invalid_request");
    assert_eq!(
        refused.json()["error_description"],
        "The request has too many parameters."
    );

    let mut at_the_limit = code_exchange(&code, &[], &[]);
    at_the_limit.extend(padding(95));
    let (access, _) = tokens_of(&token(&app, &at_the_limit).await);
    mcp_accepts(&app, &access, "a request of one hundred parameters").await;

    // The same for revocation: a refused request revokes nothing.
    let (access, refresh) = {
        let code = approve_code(&app, &session, &[("scope", "offline_access")]).await;
        let (access, refresh) = tokens_of(&token(&app, &code_exchange(&code, &[], &[])).await);
        (access, refresh.expect("a refresh token"))
    };
    let mut revoking = form(&[("token", &refresh)]);
    revoking.extend(padding(100));
    let refused = post_form(&app, "/oauth/revoke", &revoking).await;
    assert_eq!(
        refused.status,
        StatusCode::BAD_REQUEST,
        "{}",
        refused.text()
    );
    assert_eq!(
        refused.json()["error_description"],
        "The request has too many parameters."
    );
    mcp_accepts(&app, &access, "after a refused revocation").await;
}

#[sqlx::test(migrations = "./migrations")]
async fn a_grant_without_a_working_token_is_listed_as_needing_approval(pool: PgPool) {
    let (app, admin, session) = setup(&pool).await;
    let code = approve_code(&app, &session, &[("scope", "offline_access")]).await;
    let (_, refresh) = tokens_of(&token(&app, &code_exchange(&code, &[], &[])).await);
    let refresh = refresh.expect("a refresh token");
    let grant = newest_grant(&pool, admin).await;
    assert_eq!(
        grants_of(&app, &session).await["items"][0]["connected"],
        true
    );

    // The refresh token has run out, but the access token works for its hour: the application is still connected.
    sqlx::query(
        "UPDATE oauth_tokens SET expires_at = now() - interval '1 minute' \
         WHERE grant_id = $1 AND kind = 'refresh'",
    )
    .bind(grant)
    .execute(&pool)
    .await
    .expect("the refresh token has run out");
    assert_eq!(
        grants_of(&app, &session).await["items"][0]["connected"],
        true
    );

    // Both tokens have run out: the server refuses them, so the list says the application needs approval again. It still
    // holds a slot until it is disconnected, and it can be disconnected.
    sqlx::query(
        "UPDATE oauth_tokens SET expires_at = now() - interval '1 minute' WHERE grant_id = $1",
    )
    .bind(grant)
    .execute(&pool)
    .await
    .expect("the access token has run out");
    assert_eq!(
        refusal_of(&token(&app, &refresh_request(&refresh, &[], &[])).await),
        "invalid_grant"
    );
    let listed = grants_of(&app, &session).await;
    assert_eq!(listed["total"], 1, "{listed}");
    assert_eq!(listed["items"][0]["id"], grant.to_string(), "{listed}");
    assert_eq!(listed["items"][0]["connected"], false, "{listed}");
    let gone = send(
        app.clone(),
        bare(
            "DELETE",
            &format!("/api/v1/oauth/grants/{grant}"),
            Some(&session),
        ),
    )
    .await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT, "{}", gone.text());
    assert_eq!(grants_of(&app, &session).await["total"], 0);
}

#[sqlx::test(migrations = "./migrations")]
async fn pkce_refusals_keep_the_code_for_the_right_verifier(pool: PgPool) {
    let (app, _, session) = setup(&pool).await;
    let code = approve_code(&app, &session, &[]).await;

    let missing = token(&app, &code_exchange(&code, &[], &["code_verifier"])).await;
    assert_eq!(
        refusal_of(&missing),
        "invalid_request",
        "{}",
        missing.text()
    );

    let short = "a".repeat(42);
    let too_short = token(
        &app,
        &code_exchange(&code, &[("code_verifier", &short)], &[]),
    )
    .await;
    assert_eq!(
        refusal_of(&too_short),
        "invalid_request",
        "{}",
        too_short.text()
    );

    let outside = format!("{}+", "a".repeat(42));
    let not_unreserved = token(
        &app,
        &code_exchange(&code, &[("code_verifier", &outside)], &[]),
    )
    .await;
    assert_eq!(refusal_of(&not_unreserved), "invalid_request");

    let wrong = "b".repeat(43);
    let mismatch = token(
        &app,
        &code_exchange(&code, &[("code_verifier", &wrong)], &[]),
    )
    .await;
    assert_eq!(
        refusal_of(&mismatch),
        "invalid_grant",
        "{}",
        mismatch.text()
    );

    // None of the refusals used the code: the right verifier still exchanges it.
    tokens_of(&token(&app, &code_exchange(&code, &[], &[])).await);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_code_is_bound_to_its_client_redirect_and_resource(pool: PgPool) {
    let (app, _, session) = setup(&pool).await;
    let code = approve_code(&app, &session, &[]).await;

    let another_client = token(
        &app,
        &code_exchange(&code, &[("client_id", OTHER_CLIENT)], &[]),
    )
    .await;
    assert_eq!(
        refusal_of(&another_client),
        "invalid_grant",
        "{}",
        another_client.text()
    );

    let another_redirect = token(
        &app,
        &code_exchange(
            &code,
            &[("redirect_uri", "https://claude.example/other")],
            &[],
        ),
    )
    .await;
    assert_eq!(refusal_of(&another_redirect), "invalid_grant");

    let other_resource = token(
        &app,
        &code_exchange(&code, &[("resource", "https://elsewhere.example/mcp")], &[]),
    )
    .await;
    let error = other_resource.json();
    assert_eq!(error["error"], "invalid_target", "{error}");

    let malformed = token(
        &app,
        &code_exchange(&code, &[("client_id", "http://claude.example/m")], &[]),
    )
    .await;
    assert_eq!(
        refusal_of(&malformed),
        "invalid_client",
        "{}",
        malformed.text()
    );

    // The refusals used no code, and the right request with the resource of this server exchanges it.
    let resource = format!("{PUBLIC}/mcp");
    tokens_of(&token(&app, &code_exchange(&code, &[("resource", &resource)], &[])).await);
}

#[sqlx::test(migrations = "./migrations")]
async fn an_expired_code_is_refused_and_does_not_revoke_the_grant(pool: PgPool) {
    let (app, admin, session) = setup(&pool).await;
    let code = approve_code(&app, &session, &[]).await;
    sqlx::query(
        "UPDATE oauth_codes SET expires_at = now() - interval '1 second' WHERE code_hash = $1",
    )
    .bind(tokens::hash(&code))
    .execute(&pool)
    .await
    .expect("the code expires");

    let late = token(&app, &code_exchange(&code, &[], &[])).await;
    assert_eq!(refusal_of(&late), "invalid_grant", "{}", late.text());
    assert!(
        !is_revoked(&pool, newest_grant(&pool, admin).await).await,
        "an expired code is not a reuse"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_refresh_token_is_replaced_and_a_retired_one_revokes_the_whole_grant(pool: PgPool) {
    let (app, admin, session) = setup(&pool).await;
    let code = approve_code(&app, &session, &[("scope", "offline_access")]).await;
    let (access_one, refresh_one) = tokens_of(&token(&app, &code_exchange(&code, &[], &[])).await);
    let refresh_one = refresh_one.expect("a refresh token");

    let (access_two, refresh_two) =
        tokens_of(&token(&app, &refresh_request(&refresh_one, &[], &[])).await);
    let refresh_two = refresh_two.expect("the replacement");

    // The retired token comes back after the grace window of its retirement (M7-0S, item 1): the grant and every token of it stop.
    sqlx::query(
        "UPDATE oauth_tokens SET retired_at = now() - interval '31 seconds' WHERE token_hash = $1",
    )
    .bind(tokens::hash(&refresh_one))
    .execute(&pool)
    .await
    .expect("the retirement is 31 seconds old");
    let reused = token(&app, &refresh_request(&refresh_one, &[], &[])).await;
    assert_eq!(refusal_of(&reused), "invalid_grant", "{}", reused.text());
    assert!(is_revoked(&pool, newest_grant(&pool, admin).await).await);
    mcp_refuses(&app, &access_two, "the access token of the rotation").await;
    mcp_refuses(&app, &access_one, "the access token of the first exchange").await;
    assert_eq!(
        refusal_of(&token(&app, &refresh_request(&refresh_two, &[], &[])).await),
        "invalid_grant",
        "the replacement stops with the grant"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_refresh_token_is_issued_only_with_offline_access_and_only_refreshes(pool: PgPool) {
    let (app, _, session) = setup(&pool).await;
    let code = approve_code(&app, &session, &[]).await;

    let (access, refresh) = tokens_of(&token(&app, &code_exchange(&code, &[], &[])).await);
    assert!(refresh.is_none(), "no refresh token without offline_access");
    mcp_accepts(&app, &access, "the access token").await;

    // An access token is not a refresh token, and the refusal changes nothing: the access token still works.
    let as_refresh = token(&app, &refresh_request(&access, &[], &[])).await;
    assert_eq!(
        refusal_of(&as_refresh),
        "invalid_grant",
        "{}",
        as_refresh.text()
    );
    mcp_accepts(&app, &access, "the access token after the refusal").await;
}

#[sqlx::test(migrations = "./migrations")]
async fn a_refresh_request_cannot_ask_for_more_than_the_grant_holds(pool: PgPool) {
    let (app, _, session) = setup(&pool).await;
    let plain = approve_code(&app, &session, &[]).await;
    tokens_of(&token(&app, &code_exchange(&plain, &[], &[])).await);
    let offline = approve_code(&app, &session, &[("scope", "offline_access")]).await;
    let (_, refresh) = tokens_of(&token(&app, &code_exchange(&offline, &[], &[])).await);
    let refresh = refresh.expect("a refresh token");

    let unknown = token(
        &app,
        &refresh_request(&refresh, &[("scope", "mcp admin")], &[]),
    )
    .await;
    assert_eq!(refusal_of(&unknown), "invalid_scope", "{}", unknown.text());
    // Asking for what the grant holds is fine, and the refusal used nothing.
    let within = token(
        &app,
        &refresh_request(&refresh, &[("scope", "mcp offline_access")], &[]),
    )
    .await;
    tokens_of(&within);

    let unsupported = token(
        &app,
        &form(&[("grant_type", "password"), ("client_id", CLIENT)]),
    )
    .await;
    assert_eq!(
        refusal_of(&unsupported),
        "unsupported_grant_type",
        "{}",
        unsupported.text()
    );
    let missing_grant = token(&app, &form(&[("client_id", CLIENT)])).await;
    assert_eq!(
        refusal_of(&missing_grant),
        "invalid_request",
        "{}",
        missing_grant.text()
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_token_endpoint_takes_form_encoding_only_and_its_answers_are_no_store(pool: PgPool) {
    let (app, _, session) = setup(&pool).await;
    let code = approve_code(&app, &session, &[]).await;

    let json_body = Request::builder()
        .method("POST")
        .uri("/oauth/token")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "grant_type": "authorization_code" }).to_string(),
        ))
        .expect("the request is valid");
    let refused = send(app.clone(), json_body).await;
    assert_eq!(
        refusal_of(&refused),
        "invalid_request",
        "{}",
        refused.text()
    );
    assert_eq!(
        refused.header(header::CACHE_CONTROL).as_deref(),
        Some("no-store")
    );

    let bare_body = Request::builder()
        .method("POST")
        .uri("/oauth/token")
        .body(Body::from("grant_type=authorization_code"))
        .expect("the request is valid");
    assert_eq!(
        refusal_of(&send(app.clone(), bare_body).await),
        "invalid_request"
    );

    let repeated = token(
        &app,
        &code_exchange(&code, &[], &[])
            .into_iter()
            .chain([("code".to_owned(), "x".to_owned())])
            .collect(),
    )
    .await;
    assert_eq!(
        refusal_of(&repeated),
        "invalid_request",
        "{}",
        repeated.text()
    );
    assert_eq!(
        repeated.json()["error_description"],
        "A parameter is repeated."
    );

    let issued = token(&app, &code_exchange(&code, &[], &[])).await;
    assert_eq!(
        issued.header(header::CACHE_CONTROL).as_deref(),
        Some("no-store")
    );
    assert!(issued.json().get("error").is_none());
}

#[sqlx::test(migrations = "./migrations")]
async fn an_oauth_token_is_refused_on_the_api_and_a_session_on_mcp(pool: PgPool) {
    let (app, _, session) = setup(&pool).await;
    let code = approve_code(&app, &session, &[("scope", "offline_access")]).await;
    let (access, refresh) = tokens_of(&token(&app, &code_exchange(&code, &[], &[])).await);
    let refresh = refresh.expect("a refresh token");

    for (case, bearer) in [
        ("the access token", &access),
        ("the refresh token", &refresh),
    ] {
        let reply = send(
            app.clone(),
            bare("GET", "/api/v1/auth/me", Some(bearer.as_str())),
        )
        .await;
        assert_eq!(
            reply.status,
            StatusCode::UNAUTHORIZED,
            "{case}: {}",
            reply.text()
        );
        assert_eq!(reply.json()["error"]["code"], "unauthorized", "{case}");
        let grants = send(
            app.clone(),
            bare("GET", "/api/v1/oauth/grants", Some(bearer.as_str())),
        )
        .await;
        assert_eq!(
            grants.status,
            StatusCode::UNAUTHORIZED,
            "{case}: {}",
            grants.text()
        );
    }

    let refused = mcp::post_with(
        &app,
        Some(session.as_str()),
        &mcp::request("tools/list", json!({})),
        &[],
    )
    .await;
    assert_eq!(
        refused.status,
        StatusCode::UNAUTHORIZED,
        "{}",
        refused.text()
    );
    assert!(
        refused
            .header(header::WWW_AUTHENTICATE)
            .is_some_and(|value| value.contains("error=\"invalid_token\"")),
        "a session on /mcp is an invalid token"
    );
    mcp_accepts(&app, &access, "the access token on /mcp").await;
}

#[sqlx::test(migrations = "./migrations")]
async fn an_oauth_token_cannot_reach_the_administration_endpoints(pool: PgPool) {
    let (app, _, session) = setup(&pool).await;
    let code = approve_code(&app, &session, &[]).await;
    let (access, _) = tokens_of(&token(&app, &code_exchange(&code, &[], &[])).await);

    let writes = [
        ("POST", "/api/v1/admin/model-connections"),
        ("PUT", "/api/v1/admin/assistant"),
    ];
    for (method, path) in writes {
        let reply = send(app.clone(), bare(method, path, Some(access.as_str()))).await;
        assert_eq!(
            reply.status,
            StatusCode::UNAUTHORIZED,
            "{method} {path}: {}",
            reply.text()
        );
    }
    let read = send(
        app.clone(),
        bare(
            "GET",
            "/api/v1/admin/model-connections",
            Some(access.as_str()),
        ),
    )
    .await;
    assert_eq!(read.status, StatusCode::UNAUTHORIZED, "{}", read.text());

    let connections: i64 = sqlx::query_scalar("SELECT count(*) FROM model_connections")
        .fetch_one(&pool)
        .await
        .expect("the count");
    assert_eq!(connections, 0, "no connection was written");
}

#[sqlx::test(migrations = "./migrations")]
async fn an_oauth_token_cannot_approve_or_deny_a_request(pool: PgPool) {
    let (app, _, session) = setup(&pool).await;
    let first = approve_code(&app, &session, &[("scope", "offline_access")]).await;
    let (access, refresh) = tokens_of(&token(&app, &code_exchange(&first, &[], &[])).await);
    let refresh = refresh.expect("a refresh token");

    let started = send(app.clone(), get(&authorize_path(&[], &[]))).await;
    let request = request_id(&started);
    let cookie = binding(&started);
    for (case, bearer) in [
        ("the access token", &access),
        ("the refresh token", &refresh),
    ] {
        for decision in ["approve", "deny"] {
            let reply = send(
                app.clone(),
                bound(
                    bare(
                        "POST",
                        &format!("/api/v1/oauth/requests/{request}/{decision}"),
                        Some(bearer.as_str()),
                    ),
                    &cookie,
                ),
            )
            .await;
            assert_eq!(
                reply.status,
                StatusCode::UNAUTHORIZED,
                "{case} {decision}: {}",
                reply.text()
            );
        }
    }

    let pending: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("SELECT decided_at FROM oauth_requests WHERE request_hash = $1")
            .bind(tokens::hash(&request))
            .fetch_one(&pool)
            .await
            .expect("the request");
    assert!(pending.is_none(), "the request stays pending");
}

#[sqlx::test(migrations = "./migrations")]
async fn an_oauth_call_acts_as_its_staff_member_under_the_clients_host(pool: PgPool) {
    let (app, admin, session) = setup(&pool).await;
    work::project(&app, &session, "WEB", None).await;
    let code = approve_code(&app, &session, &[]).await;
    let (access, _) = tokens_of(&token(&app, &code_exchange(&code, &[], &[])).await);

    // The client names itself differently in the request: the label is still the host of its consent.
    let message = mcp::request(
        "tools/call",
        json!({
            "name": "create_task",
            "arguments": { "project": "WEB", "title": "Written through Claude" },
            "_meta": { "io.modelcontextprotocol/clientInfo": { "name": "Spoofed Client", "version": "9" } },
        }),
    );
    let reply = mcp::post_with(&app, Some(access.as_str()), &message, &[]).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    assert!(
        !reply.json()["result"]["isError"].as_bool().unwrap_or(false),
        "{}",
        reply.text()
    );

    let calls: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT tool, client_label FROM mcp_calls WHERE user_id = $1 ORDER BY at, id",
    )
    .bind(admin)
    .fetch_all(&pool)
    .await
    .expect("the call log");
    assert_eq!(
        calls,
        [("create_task".to_owned(), Some(CLIENT_HOST.to_owned()))],
        "the call log names the host"
    );

    let activity: Vec<(String, Option<String>, Uuid)> = sqlx::query_as(
        "SELECT via::text, client_label, actor_id FROM activity WHERE action = 'task.created'",
    )
    .fetch_all(&pool)
    .await
    .expect("the activity");
    assert_eq!(activity.len(), 1, "{activity:?}");
    assert_eq!(activity[0].0, "mcp");
    assert_eq!(activity[0].1.as_deref(), Some(CLIENT_HOST));
    assert_eq!(activity[0].2, admin, "the staff member did it");

    // A personal token keeps the name its client gives (the behaviour of milestone M2 is unchanged).
    let personal_token = work::personal_token(&pool, admin).await;
    let personal = mcp::post_with(&app, Some(personal_token.as_str()), &mcp::request(
        "tools/call",
        json!({
            "name": "get_me",
            "arguments": {},
            "_meta": { "io.modelcontextprotocol/clientInfo": { "name": "Spoofed Client", "version": "9" } },
        }),
    ), &[])
    .await;
    assert_eq!(personal.status, StatusCode::OK, "{}", personal.text());
    let labels: Vec<Option<String>> = sqlx::query_scalar(
        "SELECT client_label FROM mcp_calls WHERE user_id = $1 AND tool = 'get_me'",
    )
    .bind(admin)
    .fetch_all(&pool)
    .await
    .expect("the labels");
    assert_eq!(labels, [Some("Spoofed Client".to_owned())]);
}

#[sqlx::test(migrations = "./migrations")]
async fn an_oauth_caller_keeps_the_ai_consent_rules_of_a_personal_token(pool: PgPool) {
    let (app, _, session) = setup(&pool).await;
    // Globex has no AI consent (the default of a new client): its tickets are not for an AI caller.
    let globex = seed::client(&pool, "Globex", "globex").await;
    let globex_user =
        seed::client_user(&pool, globex, "user@globex.test", UserRole::ClientUser).await;
    let globex_session = seed::session_for(&pool, globex_user).await;
    let ticket = tickets::create(&app, &globex_session, tickets::bug("The March export")).await;
    let key = tickets::key(&ticket);

    let code = approve_code(&app, &session, &[]).await;
    let (access, _) = tokens_of(&token(&app, &code_exchange(&code, &[], &[])).await);

    let search = mcp::data(&mcp::call(&app, &access, "search_tickets", json!({})).await);
    assert_eq!(search["excluded_clients"], 1, "{search}");
    assert!(!search.to_string().contains(&key), "{search}");
    let refused = mcp::call(&app, &access, "get_ticket", json!({ "key": key })).await;
    assert!(mcp::failed(&refused), "{refused}");
}

#[sqlx::test(migrations = "./migrations")]
async fn revoke_ends_the_grant_and_answers_ok_whatever_the_token_is(pool: PgPool) {
    let (app, admin, session) = setup(&pool).await;
    let code = approve_code(&app, &session, &[("scope", "offline_access")]).await;
    let (access, refresh) = tokens_of(&token(&app, &code_exchange(&code, &[], &[])).await);
    let refresh = refresh.expect("a refresh token");

    // Another client's name does not revoke the grant, and the answer is still 200.
    let named_other = post_form(
        &app,
        "/oauth/revoke",
        &form(&[("token", &refresh), ("client_id", OTHER_CLIENT)]),
    )
    .await;
    assert_eq!(named_other.status, StatusCode::OK, "{}", named_other.text());
    mcp_accepts(&app, &access, "after another client's revoke").await;

    let unknown = format!("qdr_{}", "a".repeat(43));
    let unknown_answer = post_form(&app, "/oauth/revoke", &form(&[("token", &unknown)])).await;
    assert_eq!(
        unknown_answer.status,
        StatusCode::OK,
        "{}",
        unknown_answer.text()
    );
    assert!(unknown_answer.body.is_empty(), "an empty answer");

    let revoked = post_form(&app, "/oauth/revoke", &form(&[("token", &refresh)])).await;
    assert_eq!(revoked.status, StatusCode::OK, "{}", revoked.text());
    assert_eq!(
        revoked.header(header::CACHE_CONTROL).as_deref(),
        Some("no-store")
    );
    assert!(is_revoked(&pool, newest_grant(&pool, admin).await).await);
    mcp_refuses(&app, &access, "the access token after revoke").await;
    assert_eq!(
        refusal_of(&token(&app, &refresh_request(&refresh, &[], &[])).await),
        "invalid_grant"
    );

    let missing = post_form(&app, "/oauth/revoke", &form(&[])).await;
    assert_eq!(
        refusal_of(&missing),
        "invalid_request",
        "{}",
        missing.text()
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_grants_list_shows_the_callers_grants_and_disconnect_ends_one(pool: PgPool) {
    let (app, admin, session) = setup(&pool).await;
    let member = seed::staff(&pool, "member@taskel.test", UserRole::Member).await;
    let member_session = seed::session_for(&pool, member).await;

    let first_code = approve_code(&app, &session, &[("scope", "offline_access")]).await;
    let (first, _) = tokens_of(&token(&app, &code_exchange(&first_code, &[], &[])).await);
    let second_code = approve_code(&app, &session, &[]).await;
    let (second, _) = tokens_of(&token(&app, &code_exchange(&second_code, &[], &[])).await);
    let member_code = approve_code(&app, &member_session, &[]).await;
    let (member_access, _) = tokens_of(&token(&app, &code_exchange(&member_code, &[], &[])).await);
    let member_grant = newest_grant(&pool, member).await;

    let listed = send(
        app.clone(),
        bare("GET", "/api/v1/oauth/grants", Some(session.as_str())),
    )
    .await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.text());
    let list = listed.json();
    assert_eq!(list["total"], 2, "{list}");
    let items = list["items"].as_array().expect("the items");
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["client_host"], CLIENT_HOST);
    assert_eq!(items[0]["client_name"], "Claude Code");
    assert_eq!(items[0]["scopes"], json!(["mcp"]), "the newest first");
    assert_eq!(items[1]["scopes"], json!(["mcp", "offline_access"]));
    assert!(
        items[0]["expires_at"].is_string() && items[0]["created_at"].is_string(),
        "{list}"
    );
    assert!(
        items
            .iter()
            .all(|item| item["id"] != member_grant.to_string()),
        "another person's grant is not listed"
    );

    let personal = work::personal_token(&pool, admin).await;
    let by_token = send(
        app.clone(),
        bare("GET", "/api/v1/oauth/grants", Some(personal.as_str())),
    )
    .await;
    assert_eq!(
        by_token.status,
        StatusCode::FORBIDDEN,
        "{}",
        by_token.text()
    );
    let by_oauth = send(
        app.clone(),
        bare("GET", "/api/v1/oauth/grants", Some(first.as_str())),
    )
    .await;
    assert_eq!(
        by_oauth.status,
        StatusCode::UNAUTHORIZED,
        "{}",
        by_oauth.text()
    );

    let member_grant_path = format!("/api/v1/oauth/grants/{member_grant}");
    let not_mine = send(
        app.clone(),
        bare("DELETE", &member_grant_path, Some(session.as_str())),
    )
    .await;
    assert_eq!(
        not_mine.status,
        StatusCode::NOT_FOUND,
        "{}",
        not_mine.text()
    );
    mcp_accepts(
        &app,
        &member_access,
        "the member's grant after an admin's attempt",
    )
    .await;

    let first_grant: Uuid = sqlx::query_scalar(
        "SELECT id FROM oauth_grants WHERE user_id = $1 AND scopes = ARRAY['mcp', 'offline_access']::text[]",
    )
    .bind(admin)
    .fetch_one(&pool)
    .await
    .expect("the first grant");
    let disconnected = send(
        app.clone(),
        bare(
            "DELETE",
            &format!("/api/v1/oauth/grants/{first_grant}"),
            Some(session.as_str()),
        ),
    )
    .await;
    assert_eq!(
        disconnected.status,
        StatusCode::NO_CONTENT,
        "{}",
        disconnected.text()
    );
    let again = send(
        app.clone(),
        bare(
            "DELETE",
            &format!("/api/v1/oauth/grants/{first_grant}"),
            Some(session.as_str()),
        ),
    )
    .await;
    assert_eq!(
        again.status,
        StatusCode::NO_CONTENT,
        "disconnecting twice changes nothing"
    );
    let bad_id = send(
        app.clone(),
        bare(
            "DELETE",
            "/api/v1/oauth/grants/not-an-id",
            Some(session.as_str()),
        ),
    )
    .await;
    assert_eq!(bad_id.status, StatusCode::NOT_FOUND, "{}", bad_id.text());

    mcp_refuses(&app, &first, "the disconnected application").await;
    mcp_accepts(&app, &second, "the other application stays connected").await;
    let after = send(
        app.clone(),
        bare("GET", "/api/v1/oauth/grants", Some(session.as_str())),
    )
    .await;
    assert_eq!(after.json()["total"], 1, "{}", after.text());

    let client = seed::client(&pool, "Acme", "acme").await;
    let client_user =
        seed::client_user(&pool, client, "user@acme.test", UserRole::ClientUser).await;
    let client_session = seed::session_for(&pool, client_user).await;
    let forbidden = send(
        app.clone(),
        bare("GET", "/api/v1/oauth/grants", Some(client_session.as_str())),
    )
    .await;
    assert_eq!(
        forbidden.status,
        StatusCode::FORBIDDEN,
        "{}",
        forbidden.text()
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn deactivating_a_person_or_resetting_their_password_revokes_their_grants(pool: PgPool) {
    let (app, admin, session) = setup(&pool).await;
    let colleague = seed::staff(&pool, "colleague@taskel.test", UserRole::Member).await;
    let colleague_session = seed::session_for(&pool, colleague).await;
    let deactivated = seed::staff(&pool, "leaving@taskel.test", UserRole::Member).await;
    let deactivated_session = seed::session_for(&pool, deactivated).await;

    let code = approve_code(&app, &colleague_session, &[("scope", "offline_access")]).await;
    let (colleague_access, colleague_refresh) =
        tokens_of(&token(&app, &code_exchange(&code, &[], &[])).await);
    let colleague_refresh = colleague_refresh.expect("a refresh token");
    let leaving_code =
        approve_code(&app, &deactivated_session, &[("scope", "offline_access")]).await;
    let (leaving_access, leaving_refresh) =
        tokens_of(&token(&app, &code_exchange(&leaving_code, &[], &[])).await);
    let leaving_refresh = leaving_refresh.expect("a refresh token");

    // Deactivating the person: the grants and their tokens stop in the same change.
    let switched_off = work::call(
        &app,
        "PATCH",
        &format!("/api/v1/users/{deactivated}"),
        Some(session.as_str()),
        Some(json!({ "is_active": false })),
    )
    .await;
    assert_eq!(
        switched_off.status,
        StatusCode::OK,
        "{}",
        switched_off.text()
    );
    mcp_refuses(
        &app,
        &leaving_access,
        "the access token of a deactivated person",
    )
    .await;
    assert_eq!(
        refusal_of(&token(&app, &refresh_request(&leaving_refresh, &[], &[])).await),
        "invalid_grant",
        "the refresh token of a deactivated person"
    );

    // A password reset of the colleague: the invitation that the administrator issues, accepted with a new password.
    let invite = work::call(
        &app,
        "POST",
        &format!("/api/v1/users/{colleague}/invite"),
        Some(session.as_str()),
        None,
    )
    .await;
    assert_eq!(invite.status, StatusCode::OK, "{}", invite.text());
    let link = invite.json()["invite_url"]
        .as_str()
        .expect("the link")
        .to_owned();
    let accepted = work::call(
        &app,
        "POST",
        "/api/v1/auth/invites/accept",
        None,
        Some(json!({
            "token": seed::token_from_link(&link),
            "password": "a new password for the colleague",
        })),
    )
    .await;
    assert_eq!(accepted.status, StatusCode::OK, "{}", accepted.text());
    mcp_refuses(
        &app,
        &colleague_access,
        "the access token after a password reset",
    )
    .await;
    assert_eq!(
        refusal_of(&token(&app, &refresh_request(&colleague_refresh, &[], &[])).await),
        "invalid_grant"
    );

    // Deactivating a client leaves the staff grants alone: the grants belong to staff, not to the client's users.
    let remaining_code = approve_code(&app, &session, &[]).await;
    let (remaining, _) = tokens_of(&token(&app, &code_exchange(&remaining_code, &[], &[])).await);
    let client = seed::client(&pool, "Acme", "acme").await;
    let switched = work::call(
        &app,
        "PATCH",
        &format!("/api/v1/clients/{client}"),
        Some(session.as_str()),
        Some(json!({ "is_active": false })),
    )
    .await;
    assert_eq!(switched.status, StatusCode::OK, "{}", switched.text());
    mcp_accepts(
        &app,
        &remaining,
        "a staff grant after a client is deactivated",
    )
    .await;
    assert!(!is_revoked(&pool, newest_grant(&pool, admin).await).await);
}

#[sqlx::test(migrations = "./migrations")]
async fn the_endpoint_accepts_the_host_of_the_public_url_and_refuses_others(pool: PgPool) {
    let (app, _, session) = setup(&pool).await;
    let code = approve_code(&app, &session, &[]).await;
    let (access, _) = tokens_of(&token(&app, &code_exchange(&code, &[], &[])).await);

    let host_call = |host: &str| {
        Request::builder()
            .method("POST")
            .uri("/mcp")
            .header(header::HOST, host)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, "application/json, text/event-stream")
            .header("mcp-protocol-version", PROTOCOL)
            .header(header::AUTHORIZATION, format!("Bearer {access}"))
            .body(Body::from(
                mcp::request("tools/list", json!({})).to_string(),
            ))
            .expect("the request is valid")
    };
    let public = send(app.clone(), host_call("desk.example")).await;
    assert_eq!(
        public.status,
        StatusCode::OK,
        "the public host: {}",
        public.text()
    );
    let loopback = send(app.clone(), host_call("127.0.0.1:8787")).await;
    assert_eq!(
        loopback.status,
        StatusCode::OK,
        "the loopback name: {}",
        loopback.text()
    );
    let foreign = send(app.clone(), host_call("evil.example")).await;
    assert_eq!(
        foreign.status,
        StatusCode::FORBIDDEN,
        "another host: {}",
        foreign.text()
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_refusals_on_mcp_name_the_metadata_in_both_forms(pool: PgPool) {
    let (app, _, session) = setup(&pool).await;
    let metadata = format!("{PUBLIC}/.well-known/oauth-protected-resource/mcp");

    let without = mcp::post_with(&app, None, &mcp::request("tools/list", json!({})), &[]).await;
    assert_eq!(
        without.status,
        StatusCode::UNAUTHORIZED,
        "{}",
        without.text()
    );
    assert_eq!(
        without.header(header::WWW_AUTHENTICATE).as_deref(),
        Some(format!("Bearer resource_metadata=\"{metadata}\", scope=\"mcp\"").as_str())
    );

    let garbage = mcp::post_with(
        &app,
        Some("qda_not-a-real-token"),
        &mcp::request("tools/list", json!({})),
        &[],
    )
    .await;
    assert_eq!(
        garbage.status,
        StatusCode::UNAUTHORIZED,
        "{}",
        garbage.text()
    );
    assert_eq!(
        garbage.header(header::WWW_AUTHENTICATE).as_deref(),
        Some(
            format!(
                "Bearer error=\"invalid_token\", error_description=\"The bearer token is not valid.\", \
                 resource_metadata=\"{metadata}\", scope=\"mcp\""
            )
            .as_str()
        )
    );

    // Its own token is not valid either once the grant is gone: the challenge names the error, as the spec requires.
    let code = approve_code(&app, &session, &[]).await;
    let (access, _) = tokens_of(&token(&app, &code_exchange(&code, &[], &[])).await);
    sqlx::query("UPDATE oauth_grants SET revoked_at = now()")
        .execute(&pool)
        .await
        .expect("the grant is revoked");
    let revoked = mcp::post_with(
        &app,
        Some(access.as_str()),
        &mcp::request("tools/list", json!({})),
        &[],
    )
    .await;
    assert_eq!(revoked.status, StatusCode::UNAUTHORIZED);
    assert!(
        revoked
            .header(header::WWW_AUTHENTICATE)
            .is_some_and(|value| value.starts_with("Bearer error=\"invalid_token\"")),
        "{:?}",
        revoked.header(header::WWW_AUTHENTICATE)
    );
}

/// Checklist item 10 (`docs/research/mcp-claude-connectors.md`): Claude signs in again only after a 403 that carries the challenge
/// `insufficient_scope`, and any other 403 ends the connection. This server never sends that challenge, because every tool needs
/// `mcp`, which every grant holds. The one 403 that an OAuth token can get is `forbidden` for the token of a client account, and it
/// carries no challenge. A grant belongs to staff, so the test makes the person of a grant a client user with a direct write.
#[sqlx::test(migrations = "./migrations")]
async fn a_forbidden_answer_of_mcp_carries_no_scope_challenge(pool: PgPool) {
    let (app, admin, session) = setup(&pool).await;
    let code = approve_code(&app, &session, &[]).await;
    let (access, _) = tokens_of(&token(&app, &code_exchange(&code, &[], &[])).await);
    let client = seed::client(&pool, "Acme", "acme").await;
    sqlx::query(
        "UPDATE users SET kind = 'client', role = 'client_user', profile_id = NULL, client_id = $2 WHERE id = $1",
    )
    .bind(admin)
    .bind(client)
    .execute(&pool)
    .await
    .expect("the person becomes a client user");

    let reply = mcp::post_with(
        &app,
        Some(access.as_str()),
        &mcp::request("tools/list", json!({})),
        &[],
    )
    .await;

    assert_eq!(reply.status, StatusCode::FORBIDDEN, "{}", reply.text());
    assert_eq!(reply.json()["error"]["code"], "forbidden");
    assert_eq!(
        reply.header(header::WWW_AUTHENTICATE),
        None,
        "a terminal 403 names no scope to sign in again for"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn an_expired_access_token_or_a_grant_past_its_end_is_refused(pool: PgPool) {
    let (app, admin, session) = setup(&pool).await;
    let code = approve_code(&app, &session, &[("scope", "offline_access")]).await;
    let (access, refresh) = tokens_of(&token(&app, &code_exchange(&code, &[], &[])).await);
    let refresh = refresh.expect("a refresh token");

    sqlx::query(
        "UPDATE oauth_tokens SET expires_at = now() - interval '1 second' WHERE token_hash = $1",
    )
    .bind(tokens::hash(&access))
    .execute(&pool)
    .await
    .expect("the access token expires");
    mcp_refuses(&app, &access, "the expired access token").await;

    let grant = newest_grant(&pool, admin).await;
    sqlx::query("UPDATE oauth_grants SET expires_at = now() - interval '1 second' WHERE id = $1")
        .bind(grant)
        .execute(&pool)
        .await
        .expect("the grant ends");
    mcp_refuses(&app, &access, "the grant past its end").await;
    assert_eq!(
        refusal_of(&token(&app, &refresh_request(&refresh, &[], &[])).await),
        "invalid_grant",
        "a refresh of a grant past its end"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn tokens_are_stored_only_as_their_hashes(pool: PgPool) {
    let (app, admin, session) = setup(&pool).await;
    let code = approve_code(&app, &session, &[("scope", "offline_access")]).await;
    let (access, refresh) = tokens_of(&token(&app, &code_exchange(&code, &[], &[])).await);
    let refresh = refresh.expect("a refresh token");

    let grant = newest_grant(&pool, admin).await;
    for token_text in [&access, &refresh] {
        let stored: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM oauth_tokens WHERE grant_id = $1 AND token_hash = $2",
        )
        .bind(grant)
        .bind(tokens::hash(token_text))
        .fetch_one(&pool)
        .await
        .expect("the count");
        assert_eq!(stored, 1, "the hash is stored");
        let plain: i64 =
            sqlx::query_scalar("SELECT count(*) FROM oauth_tokens WHERE token_hash = $1")
                .bind(token_text)
                .fetch_one(&pool)
                .await
                .expect("the count");
        assert_eq!(plain, 0, "the token itself is never stored");
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn the_sweep_of_expired_tokens_finds_them_through_an_index(pool: PgPool) {
    // Every authorization sweeps the tokens that have run out, by their expiry. With sequential scans off, the plan of that scan must
    // use an index on the expiry (milestone M7-0S, item 5).
    let mut tx = pool.begin().await.expect("a transaction");
    sqlx::query("SET LOCAL enable_seqscan = off")
        .execute(&mut *tx)
        .await
        .expect("the planner setting");
    let plan: Vec<String> = sqlx::query_scalar(
        "EXPLAIN DELETE FROM oauth_tokens WHERE expires_at <= '2030-01-01T00:00:00Z' AND retired_at IS NULL",
    )
    .fetch_all(&mut *tx)
    .await
    .expect("the plan");
    tx.rollback().await.expect("the rollback");
    let plan = plan.join("\n");
    assert!(
        plan.contains("oauth_tokens_expires_at_idx"),
        "the sweep scans the whole table:\n{plan}"
    );
}
