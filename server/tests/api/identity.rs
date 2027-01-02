//! The service layer of the identity area, exercised through its functions: who may create users, which invitation and
//! account rules hold, what happens to credentials on deactivation, and who may read the activity log.

use axum::http::StatusCode;
use chrono::Utc;
use sqlx::PgPool;
use taskel_server::{
    AppError,
    domain::{
        activity::{self, Filter},
        auth,
        common::{Page, UserKind, UserRole},
        users::{self, CreateUser},
    },
};
use uuid::Uuid;

use crate::common::{
    app, bare, json,
    seed::{self, WEB_URL},
    send,
};

fn new_user(email: &str, kind: UserKind, role: UserRole, client_id: Option<Uuid>) -> CreateUser {
    CreateUser {
        email: email.to_owned(),
        name: "Created Person".to_owned(),
        kind,
        role,
        client_id,
        locale: None,
        timezone: None,
        profile_id: None,
        scope: None,
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn an_admin_creates_a_staff_member_with_an_invitation_and_two_activity_rows(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let session = seed::sign_in(&app(pool.clone()), "admin@taskel.test").await;
    let admin = seed::actor(&pool, &session).await;

    let created = users::create(
        &pool,
        &admin,
        new_user("ana@taskel.test", UserKind::Staff, UserRole::Member, None),
        WEB_URL,
        Utc::now(),
    )
    .await
    .expect("the admin creates the user");

    assert_eq!(created.user.kind, UserKind::Staff);
    assert_eq!(created.user.role, UserRole::Member);
    assert!(!created.user.has_password);
    let actions: Vec<String> =
        sqlx::query_scalar("SELECT action FROM activity WHERE entity_id = $1 ORDER BY action")
            .bind(created.user.id)
            .fetch_all(&pool)
            .await
            .expect("the rows");
    assert_eq!(actions, ["user.created", "user.invited"]);
    let by_admin: i64 =
        sqlx::query_scalar("SELECT count(*) FROM activity WHERE entity_id = $1 AND actor_id = $2")
            .bind(created.user.id)
            .bind(admin.user_id)
            .fetch_one(&pool)
            .await
            .expect("count");
    assert_eq!(by_admin, 2);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_member_and_a_client_user_cannot_create_users(pool: PgPool) {
    seed::staff(&pool, "member@taskel.test", UserRole::Member).await;
    let acme = seed::client(&pool, "Acme", "acme").await;
    seed::client_user(&pool, acme, "user@acme.test", UserRole::ClientUser).await;
    let app = app(pool.clone());
    let member = seed::actor(&pool, &seed::sign_in(&app, "member@taskel.test").await).await;
    let client_user = seed::actor(&pool, &seed::sign_in(&app, "user@acme.test").await).await;

    for actor in [&member, &client_user] {
        let refused = users::create(
            &pool,
            actor,
            new_user("new@taskel.test", UserKind::Staff, UserRole::Member, None),
            WEB_URL,
            Utc::now(),
        )
        .await
        .expect_err("creation is refused");
        assert!(matches!(refused, AppError::Forbidden), "{refused:?}");
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn a_client_admin_invites_client_users_into_their_own_client_only(pool: PgPool) {
    let acme = seed::client(&pool, "Acme", "acme").await;
    let globex = seed::client(&pool, "Globex", "globex").await;
    seed::client_user(&pool, acme, "admin@acme.test", UserRole::ClientAdmin).await;
    let app = app(pool.clone());
    let acme_admin = seed::actor(&pool, &seed::sign_in(&app, "admin@acme.test").await).await;

    let own = users::create(
        &pool,
        &acme_admin,
        new_user(
            "user@acme.test",
            UserKind::Client,
            UserRole::ClientUser,
            Some(acme),
        ),
        WEB_URL,
        Utc::now(),
    )
    .await
    .expect("a client user of the own client is allowed");
    assert_eq!(own.user.client_id, Some(acme));

    let other_client = users::create(
        &pool,
        &acme_admin,
        new_user(
            "user@globex.test",
            UserKind::Client,
            UserRole::ClientUser,
            Some(globex),
        ),
        WEB_URL,
        Utc::now(),
    )
    .await
    .expect_err("another client is not visible");
    assert!(
        matches!(other_client, AppError::NotFound),
        "{other_client:?}"
    );

    let staff = users::create(
        &pool,
        &acme_admin,
        new_user("ana@acme.test", UserKind::Staff, UserRole::Member, None),
        WEB_URL,
        Utc::now(),
    )
    .await
    .expect_err("staff are not created by a client admin");
    assert!(matches!(staff, AppError::Forbidden), "{staff:?}");

    let promoted = users::create(
        &pool,
        &acme_admin,
        new_user(
            "boss@acme.test",
            UserKind::Client,
            UserRole::ClientAdmin,
            Some(acme),
        ),
        WEB_URL,
        Utc::now(),
    )
    .await
    .expect_err("a client admin does not create client admins");
    assert!(matches!(promoted, AppError::Forbidden), "{promoted:?}");
}

#[sqlx::test(migrations = "./migrations")]
async fn creation_checks_the_fields_and_how_they_belong_together(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let acme = seed::client(&pool, "Acme", "acme").await;
    let admin = seed::actor(
        &pool,
        &seed::sign_in(&app(pool.clone()), "admin@taskel.test").await,
    )
    .await;

    let bad_email = users::create(
        &pool,
        &admin,
        new_user("not-an-address", UserKind::Staff, UserRole::Member, None),
        WEB_URL,
        Utc::now(),
    )
    .await
    .expect_err("the address is invalid");
    let staff_with_client = users::create(
        &pool,
        &admin,
        new_user(
            "ana@taskel.test",
            UserKind::Staff,
            UserRole::Member,
            Some(acme),
        ),
        WEB_URL,
        Utc::now(),
    )
    .await
    .expect_err("staff belong to no client");
    let client_without_client = users::create(
        &pool,
        &admin,
        new_user(
            "user@acme.test",
            UserKind::Client,
            UserRole::ClientUser,
            None,
        ),
        WEB_URL,
        Utc::now(),
    )
    .await
    .expect_err("a client user needs a client");
    let unknown_client = users::create(
        &pool,
        &admin,
        new_user(
            "user@acme.test",
            UserKind::Client,
            UserRole::ClientUser,
            Some(Uuid::now_v7()),
        ),
        WEB_URL,
        Utc::now(),
    )
    .await
    .expect_err("the client must exist");
    let wrong_role = users::create(
        &pool,
        &admin,
        new_user(
            "ana@taskel.test",
            UserKind::Staff,
            UserRole::ClientUser,
            None,
        ),
        WEB_URL,
        Utc::now(),
    )
    .await
    .expect_err("the role must fit the kind");

    for (refused, field) in [
        (bad_email, "email"),
        (staff_with_client, "client_id"),
        (client_without_client, "client_id"),
        (unknown_client, "client_id"),
        (wrong_role, "role"),
    ] {
        match refused {
            AppError::Validation(fields) => {
                assert!(fields.contains_key(field), "{field}: {fields:?}")
            }
            other => panic!("expected a validation error for {field}, got {other:?}"),
        }
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn an_address_already_in_use_in_any_case_is_a_conflict(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let admin = seed::actor(
        &pool,
        &seed::sign_in(&app(pool.clone()), "admin@taskel.test").await,
    )
    .await;
    users::create(
        &pool,
        &admin,
        new_user("ana@taskel.test", UserKind::Staff, UserRole::Member, None),
        WEB_URL,
        Utc::now(),
    )
    .await
    .expect("the first user is created");

    let again = users::create(
        &pool,
        &admin,
        new_user("ANA@taskel.test", UserKind::Staff, UserRole::Member, None),
        WEB_URL,
        Utc::now(),
    )
    .await
    .expect_err("the address is taken");

    assert!(matches!(again, AppError::Conflict(_)), "{again:?}");
}

#[sqlx::test(migrations = "./migrations")]
async fn deactivating_a_user_revokes_their_sessions_and_personal_tokens(pool: PgPool) {
    let member = seed::staff(&pool, "member@taskel.test", UserRole::Member).await;
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool.clone());
    let member_session = seed::sign_in(&app, "member@taskel.test").await;
    let admin_session = seed::sign_in(&app, "admin@taskel.test").await;
    let created = send(
        app.clone(),
        json(
            "POST",
            "/api/v1/auth/tokens",
            Some(&member_session),
            &serde_json::json!({ "name": "script" }),
        ),
    )
    .await;
    let token = created.json()["token"]
        .as_str()
        .expect("a token")
        .to_owned();

    let mut conn = pool.acquire().await.expect("a connection");
    auth::revoke_user_credentials(&mut conn, member, Utc::now())
        .await
        .expect("the credentials are revoked");
    drop(conn);

    let session = send(
        app.clone(),
        bare("GET", "/api/v1/auth/me", Some(&member_session)),
    )
    .await;
    let personal = send(app.clone(), bare("GET", "/api/v1/auth/me", Some(&token))).await;
    let admin = send(app, bare("GET", "/api/v1/auth/me", Some(&admin_session))).await;
    assert_eq!(session.status, StatusCode::UNAUTHORIZED);
    assert_eq!(personal.status, StatusCode::UNAUTHORIZED);
    assert_eq!(admin.status, StatusCode::OK);
}

#[sqlx::test(migrations = "./migrations")]
async fn deactivating_a_client_revokes_the_credentials_of_its_users(pool: PgPool) {
    let acme = seed::client(&pool, "Acme", "acme").await;
    let globex = seed::client(&pool, "Globex", "globex").await;
    seed::client_user(&pool, acme, "admin@acme.test", UserRole::ClientAdmin).await;
    seed::client_user(&pool, acme, "user@acme.test", UserRole::ClientUser).await;
    seed::client_user(&pool, globex, "admin@globex.test", UserRole::ClientAdmin).await;
    let app = app(pool.clone());
    let acme_admin = seed::sign_in(&app, "admin@acme.test").await;
    let acme_user = seed::sign_in(&app, "user@acme.test").await;
    let globex_admin = seed::sign_in(&app, "admin@globex.test").await;

    let mut conn = pool.acquire().await.expect("a connection");
    auth::revoke_client_credentials(&mut conn, acme, Utc::now())
        .await
        .expect("the credentials are revoked");
    drop(conn);

    for token in [&acme_admin, &acme_user] {
        let reply = send(
            app.clone(),
            bare("GET", "/api/v1/auth/me", Some(token.as_str())),
        )
        .await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    }
    let other = send(app, bare("GET", "/api/v1/auth/me", Some(&globex_admin))).await;
    assert_eq!(other.status, StatusCode::OK);
}

#[sqlx::test(migrations = "./migrations")]
async fn the_activity_log_is_for_staff_and_filters_by_entity(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    seed::staff(&pool, "member@taskel.test", UserRole::Member).await;
    let acme = seed::client(&pool, "Acme", "acme").await;
    seed::client_user(&pool, acme, "admin@acme.test", UserRole::ClientAdmin).await;
    let app = app(pool.clone());
    let admin = seed::actor(&pool, &seed::sign_in(&app, "admin@taskel.test").await).await;
    let member = seed::actor(&pool, &seed::sign_in(&app, "member@taskel.test").await).await;
    let client_admin = seed::actor(&pool, &seed::sign_in(&app, "admin@acme.test").await).await;
    let created = users::create(
        &pool,
        &admin,
        new_user("ana@taskel.test", UserKind::Staff, UserRole::Member, None),
        WEB_URL,
        Utc::now(),
    )
    .await
    .expect("created");

    let filter = Filter {
        entity_type: Some("user".to_owned()),
        entity_id: Some(created.user.id),
        actor_id: None,
        ..Default::default()
    };
    let for_admin = activity::list(
        &pool,
        &admin,
        filter.clone(),
        Page::new(None, None).expect("a page"),
    )
    .await
    .expect("staff read the log");
    let for_member = activity::list(
        &pool,
        &member,
        filter.clone(),
        Page::new(None, None).expect("a page"),
    )
    .await
    .expect("staff read the log");
    let for_client = activity::list(
        &pool,
        &client_admin,
        filter,
        Page::new(None, None).expect("a page"),
    )
    .await
    .expect_err("client users do not read it");

    assert_eq!(for_admin.total, 2);
    assert_eq!(for_member.total, 2);
    assert!(matches!(for_client, AppError::Forbidden), "{for_client:?}");
    assert!(
        for_admin
            .items
            .iter()
            .all(|row| row.entity_id == Some(created.user.id))
    );
    assert!(
        for_admin
            .items
            .iter()
            .any(|row| row.actor_name.as_deref() == Some("Staff Fixture"))
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn an_account_created_by_the_operator_is_logged_as_system(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;

    let row: (String, bool) =
        sqlx::query_as("SELECT via, actor_id IS NULL FROM activity WHERE action = 'user.created'")
            .fetch_one(&pool)
            .await
            .expect("one creation row");

    assert_eq!(row, ("system".to_owned(), true));
}
