//! The permission rules of milestone M2 over HTTP: staff of both roles read and write projects, tasks and comments; client
//! users get `forbidden` on every endpoint of the work; anonymous callers get `unauthorized`. A personal token is a staff
//! credential too (the MCP one), and the rows it writes name the channel `api`.

use axum::{Router, http::StatusCode};
use serde_json::json;
use sqlx::PgPool;
use taskel_server::domain::common::{UserKind, UserRole};

use crate::common::{app, seed, work};

/// The callers of the matrix: sessions of the admin, the member and the two client users of Acme, and a personal token of
/// the member.
struct World {
    app: Router,
    admin: String,
    member: String,
    personal: String,
    client_admin: String,
    client_user: String,
}

async fn world(pool: &PgPool) -> World {
    let admin = seed::bare_user(
        pool,
        "admin@taskel.test",
        UserKind::Staff,
        UserRole::Admin,
        None,
    )
    .await;
    let member = seed::bare_user(
        pool,
        "member@taskel.test",
        UserKind::Staff,
        UserRole::Member,
        None,
    )
    .await;
    let acme = seed::client(pool, "Acme", "acme").await;
    let client_admin = seed::bare_user(
        pool,
        "admin@acme.test",
        UserKind::Client,
        UserRole::ClientAdmin,
        Some(acme),
    )
    .await;
    let client_user = seed::bare_user(
        pool,
        "user@acme.test",
        UserKind::Client,
        UserRole::ClientUser,
        Some(acme),
    )
    .await;
    let app = app(pool.clone());
    let admin_token = seed::session_for(pool, admin).await;
    work::project(&app, &admin_token, "WEB", None).await;
    work::task(&app, &admin_token, "WEB", "Seeded task").await;
    World {
        app,
        admin: admin_token,
        member: seed::session_for(pool, member).await,
        personal: work::personal_token(pool, member).await,
        client_admin: seed::session_for(pool, client_admin).await,
        client_user: seed::session_for(pool, client_user).await,
    }
}

/// The reads of the work, each answered 200 for staff.
const READS: [&str; 5] = [
    "/api/v1/projects",
    "/api/v1/projects/WEB",
    "/api/v1/tasks",
    "/api/v1/tasks/WEB-1",
    "/api/v1/activity?entity_key=WEB-1",
];

#[sqlx::test(migrations = "./migrations")]
async fn reads_pass_for_staff_and_are_forbidden_to_clients(pool: PgPool) {
    let w = world(&pool).await;
    for uri in READS {
        for token in [&w.admin, &w.member, &w.personal] {
            let reply = work::call(&w.app, "GET", uri, Some(token), None).await;
            assert_eq!(reply.status, StatusCode::OK, "{uri}: {}", reply.text());
        }
        for token in [&w.client_admin, &w.client_user] {
            let reply = work::call(&w.app, "GET", uri, Some(token), None).await;
            assert_eq!(
                reply.status,
                StatusCode::FORBIDDEN,
                "{uri} for a client user"
            );
        }
        let anonymous = work::call(&w.app, "GET", uri, None, None).await;
        assert_eq!(
            anonymous.status,
            StatusCode::UNAUTHORIZED,
            "{uri} without a token"
        );
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn writes_pass_for_staff_and_clients_are_refused_before_anything_is_written(pool: PgPool) {
    let w = world(&pool).await;
    // Each staff caller writes under its own label, so no two of them collide on a key or a title.
    for (token, label) in [(&w.admin, "PA"), (&w.member, "PM"), (&w.personal, "PT")] {
        let project = work::call(
            &w.app,
            "POST",
            "/api/v1/projects",
            Some(token),
            Some(json!({ "key": label, "name": format!("Project {label}") })),
        )
        .await;
        assert_eq!(
            project.status,
            StatusCode::CREATED,
            "{label}: {}",
            project.text()
        );
        let task = work::call(
            &w.app,
            "POST",
            "/api/v1/tasks",
            Some(token),
            Some(json!({ "project": "WEB", "title": format!("Task {label}") })),
        )
        .await;
        assert_eq!(task.status, StatusCode::CREATED, "{label}: {}", task.text());
        let edited = work::call(
            &w.app,
            "PATCH",
            "/api/v1/tasks/WEB-1",
            Some(token),
            Some(json!({ "title": format!("Edited by {label}") })),
        )
        .await;
        assert_eq!(edited.status, StatusCode::OK, "{label}: {}", edited.text());
        let commented = work::call(
            &w.app,
            "POST",
            "/api/v1/tasks/WEB-1/comments",
            Some(token),
            Some(json!({ "body": format!("Comment by {label}") })),
        )
        .await;
        assert_eq!(
            commented.status,
            StatusCode::CREATED,
            "{label}: {}",
            commented.text()
        );
        let renamed = work::call(
            &w.app,
            "PATCH",
            "/api/v1/projects/WEB",
            Some(token),
            Some(json!({ "name": format!("Web by {label}") })),
        )
        .await;
        assert_eq!(
            renamed.status,
            StatusCode::OK,
            "{label}: {}",
            renamed.text()
        );
    }

    for token in [&w.client_admin, &w.client_user] {
        let writes = [
            (
                "POST",
                "/api/v1/projects",
                json!({ "key": "PC", "name": "Clients" }),
            ),
            (
                "PATCH",
                "/api/v1/projects/WEB",
                json!({ "name": "Clients" }),
            ),
            (
                "POST",
                "/api/v1/tasks",
                json!({ "project": "WEB", "title": "Clients" }),
            ),
            (
                "PATCH",
                "/api/v1/tasks/WEB-1",
                json!({ "title": "Clients" }),
            ),
            (
                "POST",
                "/api/v1/tasks/WEB-1/comments",
                json!({ "body": "Clients" }),
            ),
        ];
        for (method, uri, body) in writes {
            let refused = work::call(&w.app, method, uri, Some(token), Some(body)).await;
            assert_eq!(refused.status, StatusCode::FORBIDDEN, "{method} {uri}");
        }
    }
    for (method, uri, body) in [
        (
            "POST",
            "/api/v1/projects",
            json!({ "key": "PX", "name": "Anonymous" }),
        ),
        (
            "POST",
            "/api/v1/tasks",
            json!({ "project": "WEB", "title": "Anonymous" }),
        ),
        (
            "PATCH",
            "/api/v1/tasks/WEB-1",
            json!({ "title": "Anonymous" }),
        ),
        (
            "POST",
            "/api/v1/tasks/WEB-1/comments",
            json!({ "body": "Anonymous" }),
        ),
    ] {
        let anonymous = work::call(&w.app, method, uri, None, Some(body)).await;
        assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED, "{method} {uri}");
    }

    let refused_rows: i64 =
        sqlx::query_scalar("SELECT count(*) FROM projects WHERE key IN ('PC', 'PX')")
            .fetch_one(&pool)
            .await
            .expect("the count");
    assert_eq!(refused_rows, 0, "no refused write left a project behind");

    let by_token: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM activity WHERE via = 'api' AND action = 'task.created'",
    )
    .fetch_one(&pool)
    .await
    .expect("the count");
    assert_eq!(
        by_token, 1,
        "the personal token's task names the channel api"
    );
}
