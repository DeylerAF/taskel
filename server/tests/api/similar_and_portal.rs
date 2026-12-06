//! Similar tickets and the portal's projects over HTTP (milestone M3-B): the search answers tickets of the caller's client only,
//! at most five of them, most similar first, with the client's fields; staff name the client, clients may not; and the portal lists
//! the active projects of the caller's client, by name, in pages.

use axum::{Router, http::StatusCode};
use serde_json::Value;
use sqlx::PgPool;
use taskel_server::domain::common::{UserKind, UserRole};
use uuid::Uuid;

use crate::common::{Reply, app, seed, tickets, work};

/// The callers of the tests: staff (an admin and a member), two client users of Acme and a client admin of Globex.
struct World {
    app: Router,
    admin: String,
    member: String,
    acme: Uuid,
    acme_admin: String,
    acme_user: String,
    globex_admin: String,
}

impl World {
    async fn new(pool: PgPool) -> Self {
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
        let app = app(pool.clone());
        let admin = seed::session_for(&pool, admin_id).await;
        work::project(&app, &admin, "ACM", Some(acme)).await;
        work::project(&app, &admin, "GLX", Some(globex)).await;
        Self {
            app,
            admin,
            member: seed::session_for(&pool, member_id).await,
            acme,
            acme_admin: seed::session_for(&pool, acme_admin_id).await,
            acme_user: seed::session_for(&pool, acme_user_id).await,
            globex_admin: seed::session_for(&pool, globex_admin_id).await,
        }
    }

    /// A ticket with `title`, filed by `token`. Returns its key.
    async fn ticket(&self, token: &str, title: &str) -> String {
        tickets::key(&tickets::create(&self.app, token, tickets::bug(title)).await)
    }

    /// The answer of `GET /tickets/similar` for `title` (and `client`, for staff), as `token`.
    async fn similar(&self, token: &str, title: &str, client: Option<Uuid>) -> Reply {
        let mut uri = format!(
            "/api/v1/tickets/similar?title={}",
            title.replace(' ', "%20")
        );
        if let Some(client) = client {
            uri.push_str(&format!("&client_id={client}"));
        }
        work::call(&self.app, "GET", &uri, Some(token), None).await
    }
}

/// The keys of the items of an answer, in order.
fn keys(answer: &Value) -> Vec<String> {
    answer["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["key"].as_str().expect("a key").to_owned())
        .collect()
}

#[sqlx::test(migrations = "./migrations")]
async fn similar_tickets_come_from_the_callers_client_only(pool: PgPool) {
    let w = World::new(pool).await;
    let acme_one = w.ticket(&w.acme_admin, "Login page shows an error").await;
    let globex_one = w.ticket(&w.globex_admin, "Login page shows an error").await;
    let acme_two = w
        .ticket(&w.acme_user, "Login page error after sign in")
        .await;
    let unrelated = w.ticket(&w.acme_user, "Export the monthly report").await;

    let found = w
        .similar(&w.acme_user, "Login page shows an error", None)
        .await;
    assert_eq!(found.status, StatusCode::OK, "{}", found.text());
    let answer = found.json();
    let listed = keys(&answer);
    assert!(listed.contains(&acme_one), "{listed:?}");
    assert!(listed.contains(&acme_two), "{listed:?}");
    assert!(
        !listed.contains(&globex_one),
        "another client's ticket is never listed"
    );
    assert!(!listed.contains(&unrelated), "{listed:?}");
    assert_eq!(answer["total"].as_u64(), Some(listed.len() as u64));
    assert_eq!(
        tickets::fields(&answer["items"][0]),
        ["created_at", "key", "kind", "status", "title", "updated_at"]
            .iter()
            .map(|name| (*name).to_owned())
            .collect::<Vec<_>>(),
        "the rows hold the fields a client may see, and no other"
    );

    let globex = w
        .similar(&w.globex_admin, "Login page shows an error", None)
        .await;
    assert_eq!(
        keys(&globex.json()),
        vec![globex_one],
        "Globex sees only its own"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_search_answers_five_at_most_and_counts_every_match(pool: PgPool) {
    let w = World::new(pool).await;
    let mut made = Vec::new();
    for _ in 0..7 {
        made.push(w.ticket(&w.acme_user, "Printer does not respond").await);
    }

    let found = w
        .similar(&w.acme_user, "Printer does not respond", None)
        .await;
    assert_eq!(found.status, StatusCode::OK, "{}", found.text());
    let answer = found.json();
    assert_eq!(answer["items"].as_array().expect("items").len(), 5);
    assert_eq!(answer["total"], 7, "the total counts every match");
    assert_eq!(
        keys(&answer)[0],
        made[6],
        "equally similar tickets come newest first"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn staff_name_the_client_and_clients_may_not_and_a_blank_title_finds_nothing(pool: PgPool) {
    let w = World::new(pool).await;
    let key = w.ticket(&w.acme_user, "Blank title search").await;

    let missing = w.similar(&w.member, "Blank title search", None).await;
    assert_eq!(
        missing.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        missing.text()
    );
    assert!(missing.json()["error"]["fields"]["client_id"].is_string());

    let named = w
        .similar(&w.member, "Blank title search", Some(w.acme))
        .await;
    assert_eq!(named.status, StatusCode::OK, "{}", named.text());
    assert_eq!(keys(&named.json()), vec![key]);

    let client_names = w
        .similar(&w.acme_user, "Blank title search", Some(w.acme))
        .await;
    assert_eq!(
        client_names.status,
        StatusCode::FORBIDDEN,
        "{}",
        client_names.text()
    );

    let blank = w.similar(&w.acme_user, "   ", None).await;
    assert_eq!(blank.status, StatusCode::OK, "{}", blank.text());
    assert_eq!(blank.json()["total"], 0);
    assert_eq!(blank.json()["items"], Value::Array(Vec::new()));

    let anonymous = w.similar("", "Blank title search", None).await;
    assert_eq!(
        anonymous.status,
        StatusCode::UNAUTHORIZED,
        "the bearer header is needed"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_portal_lists_the_active_projects_of_the_callers_client(pool: PgPool) {
    let w = World::new(pool.clone()).await;
    work::project(&w.app, &w.admin, "INT", None).await;
    work::project(&w.app, &w.admin, "ACMB", Some(w.acme)).await;
    let archived = work::call(
        &w.app,
        "PATCH",
        "/api/v1/projects/ACMB",
        Some(&w.admin),
        Some(serde_json::json!({ "is_archived": true })),
    )
    .await;
    assert_eq!(archived.status, StatusCode::OK, "{}", archived.text());

    let acme = work::call(
        &w.app,
        "GET",
        "/api/v1/portal/projects",
        Some(&w.acme_user),
        None,
    )
    .await;
    assert_eq!(acme.status, StatusCode::OK, "{}", acme.text());
    let answer = acme.json();
    assert_eq!(
        answer["total"], 1,
        "archived, internal and other clients' projects are left out"
    );
    assert_eq!(answer["items"][0]["key"], "ACM");
    assert_eq!(answer["items"][0]["name"], "Project ACM");
    assert_eq!(
        tickets::fields(&answer["items"][0]),
        vec!["key".to_owned(), "name".to_owned()],
        "a portal project names its key and its name, nothing else"
    );

    let globex = work::call(
        &w.app,
        "GET",
        "/api/v1/portal/projects",
        Some(&w.globex_admin),
        None,
    )
    .await;
    assert_eq!(globex.json()["items"][0]["key"], "GLX");
    assert_eq!(globex.json()["total"], 1);

    let staff = work::call(
        &w.app,
        "GET",
        "/api/v1/portal/projects",
        Some(&w.member),
        None,
    )
    .await;
    assert_eq!(staff.status, StatusCode::FORBIDDEN, "{}", staff.text());
    let anonymous = work::call(&w.app, "GET", "/api/v1/portal/projects", None, None).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);

    let second = work::project(&w.app, &w.admin, "ACMC", Some(w.acme)).await;
    assert_eq!(second["key"], "ACMC");
    let first_page = work::call(
        &w.app,
        "GET",
        "/api/v1/portal/projects?limit=1",
        Some(&w.acme_user),
        None,
    )
    .await;
    assert_eq!(first_page.json()["total"], 2);
    assert_eq!(first_page.json()["items"][0]["key"], "ACM");
    let next = work::call(
        &w.app,
        "GET",
        "/api/v1/portal/projects?limit=1&offset=1",
        Some(&w.acme_user),
        None,
    )
    .await;
    assert_eq!(next.json()["items"][0]["key"], "ACMC");
}
