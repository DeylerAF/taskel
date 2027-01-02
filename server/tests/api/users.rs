//! User management of milestone M1 over HTTP: the lists and their filters, the reads and edits of each kind of caller, the
//! safety rails, the credentials that deactivation revokes, the invitation links, and the activity rows of every change.

use axum::http::StatusCode;
use chrono::{Duration, Utc};
use serde_json::{Value, json};
use sqlx::PgPool;
use taskel_server::{
    AppError,
    actor::{Actor, Credential},
    domain::{
        access::Permission,
        common::{Locale, UserKind, UserRole, Via},
        users::{self, DEFAULT_TIMEZONE, NewUser, UpdateUser},
    },
};
use uuid::Uuid;

use crate::common::{
    app, bare, json as request_json,
    seed::{self, PASSWORD},
    send,
};

/// An account with a name of its own, created through the domain with no actor.
async fn named(
    pool: &PgPool,
    email: &str,
    name: &str,
    kind: UserKind,
    role: UserRole,
    client_id: Option<Uuid>,
) -> Uuid {
    users::bootstrap(
        pool,
        NewUser {
            email: email.to_owned(),
            name: name.to_owned(),
            kind,
            role,
            client_id,
            locale: Locale::Es,
            timezone: DEFAULT_TIMEZONE.to_owned(),
        },
        Utc::now(),
    )
    .await
    .expect("the account is created")
}

/// The actions of the activity rows of one entity, sorted.
async fn actions_of(pool: &PgPool, entity_id: Uuid) -> Vec<String> {
    let mut actions: Vec<String> =
        sqlx::query_scalar("SELECT action FROM activity WHERE entity_id = $1")
            .bind(entity_id)
            .fetch_all(pool)
            .await
            .expect("the rows");
    actions.sort();
    actions
}

/// How many activity rows of `action` one entity has.
async fn count_of(pool: &PgPool, entity_id: Uuid, action: &str) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM activity WHERE entity_id = $1 AND action = $2")
        .bind(entity_id)
        .bind(action)
        .fetch_one(pool)
        .await
        .expect("the count")
}

/// The `data` of the activity rows of `action` for one entity, in the order written.
async fn data_of(pool: &PgPool, entity_id: Uuid, action: &str) -> Vec<Value> {
    sqlx::query_scalar("SELECT data FROM activity WHERE entity_id = $1 AND action = $2 ORDER BY id")
        .bind(entity_id)
        .bind(action)
        .fetch_all(pool)
        .await
        .expect("the rows")
}

#[sqlx::test(migrations = "./migrations")]
async fn the_user_list_filters_and_pages_for_staff(pool: PgPool) {
    let acme = seed::client(&pool, "Acme", "acme").await;
    let globex = seed::client(&pool, "Globex", "globex").await;
    let admin = named(
        &pool,
        "admin@taskel.test",
        "Ada Admin",
        UserKind::Staff,
        UserRole::Admin,
        None,
    )
    .await;
    let member = named(
        &pool,
        "member@taskel.test",
        "Mara Member",
        UserKind::Staff,
        UserRole::Member,
        None,
    )
    .await;
    named(
        &pool,
        "admin@acme.test",
        "Acme Admin",
        UserKind::Client,
        UserRole::ClientAdmin,
        Some(acme),
    )
    .await;
    named(
        &pool,
        "user@acme.test",
        "Acme User",
        UserKind::Client,
        UserRole::ClientUser,
        Some(acme),
    )
    .await;
    named(
        &pool,
        "admin@globex.test",
        "Globex Admin",
        UserKind::Client,
        UserRole::ClientAdmin,
        Some(globex),
    )
    .await;
    named(
        &pool,
        "user@globex.test",
        "Globex User",
        UserKind::Client,
        UserRole::ClientUser,
        Some(globex),
    )
    .await;
    let token = seed::session_for(&pool, admin).await;
    let app = app(pool.clone());

    let all = send(app.clone(), bare("GET", "/api/v1/users", Some(&token))).await;
    assert_eq!(all.status, StatusCode::OK, "{}", all.text());
    assert_eq!(all.json()["total"], 6);
    assert_eq!(all.json()["items"].as_array().map(Vec::len), Some(6));

    let clients_only = send(
        app.clone(),
        bare("GET", "/api/v1/users?kind=client", Some(&token)),
    )
    .await;
    assert_eq!(clients_only.json()["total"], 4);

    let acme_only = send(
        app.clone(),
        bare(
            "GET",
            &format!("/api/v1/users?client_id={acme}&kind=client"),
            Some(&token),
        ),
    )
    .await;
    assert_eq!(acme_only.json()["total"], 2);

    let search = send(
        app.clone(),
        bare("GET", "/api/v1/users?q=user", Some(&token)),
    )
    .await;
    assert_eq!(
        search.json()["total"],
        2,
        "the name and the address are both searched"
    );
    // An underscore is a literal character in a search, so nothing matches it here.
    let underscore = send(
        app.clone(),
        bare("GET", "/api/v1/users?q=%5F", Some(&token)),
    )
    .await;
    assert_eq!(underscore.json()["total"], 0);

    let off = send(
        app.clone(),
        request_json(
            "PATCH",
            &format!("/api/v1/users/{member}"),
            Some(&token),
            &json!({ "is_active": false }),
        ),
    )
    .await;
    assert_eq!(off.status, StatusCode::OK);
    let inactive = send(
        app.clone(),
        bare("GET", "/api/v1/users?active=false", Some(&token)),
    )
    .await;
    assert_eq!(inactive.json()["total"], 1);

    let page = send(
        app.clone(),
        bare("GET", "/api/v1/users?limit=2&offset=2", Some(&token)),
    )
    .await;
    assert_eq!(page.json()["total"], 6, "the total ignores the page");
    assert_eq!(page.json()["items"].as_array().map(Vec::len), Some(2));

    let capped = send(
        app.clone(),
        bare("GET", "/api/v1/users?limit=500", Some(&token)),
    )
    .await;
    assert_eq!(
        capped.status,
        StatusCode::OK,
        "a large limit is capped, not refused"
    );

    for bad in [
        "/api/v1/users?client_id=nope",
        "/api/v1/users?active=maybe",
        "/api/v1/users?kind=robot",
    ] {
        let refused = send(app.clone(), bare("GET", bad, Some(&token))).await;
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn a_client_admin_lists_only_its_own_client_and_another_client_is_not_found(pool: PgPool) {
    let acme = seed::client(&pool, "Acme", "acme").await;
    let globex = seed::client(&pool, "Globex", "globex").await;
    named(
        &pool,
        "admin@acme.test",
        "Acme Admin",
        UserKind::Client,
        UserRole::ClientAdmin,
        Some(acme),
    )
    .await;
    named(
        &pool,
        "user@acme.test",
        "Acme User",
        UserKind::Client,
        UserRole::ClientUser,
        Some(acme),
    )
    .await;
    named(
        &pool,
        "admin@globex.test",
        "Globex Admin",
        UserKind::Client,
        UserRole::ClientAdmin,
        Some(globex),
    )
    .await;
    named(
        &pool,
        "ana@taskel.test",
        "Ana Staff",
        UserKind::Staff,
        UserRole::Member,
        None,
    )
    .await;
    let acme_admin = named(
        &pool,
        "boss@acme.test",
        "Acme Boss",
        UserKind::Client,
        UserRole::ClientAdmin,
        Some(acme),
    )
    .await;
    let acme_user = named(
        &pool,
        "worker@acme.test",
        "Acme Worker",
        UserKind::Client,
        UserRole::ClientUser,
        Some(acme),
    )
    .await;
    let token = seed::session_for(&pool, acme_admin).await;
    let user_token = seed::session_for(&pool, acme_user).await;
    let app = app(pool.clone());

    let own = send(app.clone(), bare("GET", "/api/v1/users", Some(&token))).await;
    assert_eq!(own.status, StatusCode::OK, "{}", own.text());
    assert_eq!(
        own.json()["total"],
        4,
        "the three Acme accounts and the Acme Worker"
    );
    let every_client = own.json()["items"]
        .as_array()
        .expect("items")
        .iter()
        .all(|item| item["client_id"] == json!(acme));
    assert!(
        every_client,
        "only Acme accounts are listed: {}",
        own.text()
    );

    let other = send(
        app.clone(),
        bare(
            "GET",
            &format!("/api/v1/users?client_id={globex}"),
            Some(&token),
        ),
    )
    .await;
    assert_eq!(
        other.status,
        StatusCode::NOT_FOUND,
        "another client does not show"
    );

    let staff = send(
        app.clone(),
        bare("GET", "/api/v1/users?kind=staff", Some(&token)),
    )
    .await;
    assert_eq!(
        staff.json()["total"],
        0,
        "no staff account belongs to a client"
    );

    let refused = send(app, bare("GET", "/api/v1/users", Some(&user_token))).await;
    assert_eq!(
        refused.status,
        StatusCode::FORBIDDEN,
        "a client user lists no users"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn an_admin_changes_name_role_and_timezone_and_each_change_is_logged(pool: PgPool) {
    let admin = named(
        &pool,
        "admin@taskel.test",
        "Ada Admin",
        UserKind::Staff,
        UserRole::Admin,
        None,
    )
    .await;
    let member = named(
        &pool,
        "member@taskel.test",
        "Mara Member",
        UserKind::Staff,
        UserRole::Member,
        None,
    )
    .await;
    let token = seed::session_for(&pool, admin).await;
    let app = app(pool.clone());
    let path = format!("/api/v1/users/{member}");

    let changed = send(
        app.clone(),
        request_json(
            "PATCH",
            &path,
            Some(&token),
            &json!({ "name": "Mara Renamed", "role": "admin", "locale": "en", "timezone": "America/Bogota" }),
        ),
    )
    .await;
    assert_eq!(changed.status, StatusCode::OK, "{}", changed.text());
    assert_eq!(changed.json()["name"], "Mara Renamed");
    assert_eq!(changed.json()["role"], "admin");
    assert_eq!(changed.json()["locale"], "en");
    assert_eq!(changed.json()["timezone"], "America/Bogota");
    let data = data_of(&pool, member, "user.updated").await;
    assert_eq!(data.len(), 1);
    assert_eq!(
        data[0]["fields"],
        json!(["name", "role", "locale", "timezone", "profile"])
    );
    assert_eq!(data[0]["access"]["old"]["profile_builtin"], "member");
    assert_eq!(data[0]["access"]["new"]["profile_builtin"], "admin");

    // The same values again change nothing, so no row is written.
    let same = send(
        app.clone(),
        request_json(
            "PATCH",
            &path,
            Some(&token),
            &json!({ "name": "Mara Renamed", "role": "admin", "locale": "en", "timezone": "America/Bogota" }),
        ),
    )
    .await;
    assert_eq!(same.status, StatusCode::OK);
    assert_eq!(count_of(&pool, member, "user.updated").await, 1);

    let zone = send(
        app.clone(),
        request_json(
            "PATCH",
            &path,
            Some(&token),
            &json!({ "timezone": "Mars/Olympus" }),
        ),
    )
    .await;
    assert_eq!(zone.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(zone.json()["error"]["fields"]["timezone"].is_string());

    let role = send(
        app.clone(),
        request_json(
            "PATCH",
            &path,
            Some(&token),
            &json!({ "role": "client_user" }),
        ),
    )
    .await;
    assert_eq!(
        role.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a client role is not a staff role"
    );
    assert!(role.json()["error"]["fields"]["role"].is_string());

    let blank = send(
        app.clone(),
        request_json("PATCH", &path, Some(&token), &json!({ "name": "   " })),
    )
    .await;
    assert_eq!(blank.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(blank.json()["error"]["fields"]["name"].is_string());

    // `kind` and `client_id` never change, so the API does not accept them at all.
    for body in [json!({ "kind": "client" }), json!({ "client_id": admin })] {
        let refused = send(
            app.clone(),
            request_json("PATCH", &path, Some(&token), &body),
        )
        .await;
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(
            refused.json()["error"]["fields"],
            json!({}),
            "no field is named"
        );
    }

    assert_eq!(
        actions_of(&pool, member).await,
        ["user.created", "user.updated"],
        "only the creation and the one real change are logged"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_safety_rails_refuse_self_deactivation_and_self_demotion(pool: PgPool) {
    let admin = named(
        &pool,
        "admin@taskel.test",
        "Ada Admin",
        UserKind::Staff,
        UserRole::Admin,
        None,
    )
    .await;
    let token = seed::session_for(&pool, admin).await;
    let app = app(pool.clone());
    let path = format!("/api/v1/users/{admin}");

    let off = send(
        app.clone(),
        request_json("PATCH", &path, Some(&token), &json!({ "is_active": false })),
    )
    .await;
    assert_eq!(off.status, StatusCode::CONFLICT, "{}", off.text());
    assert_eq!(off.json()["error"]["code"], "conflict");
    let demote = send(
        app.clone(),
        request_json("PATCH", &path, Some(&token), &json!({ "role": "member" })),
    )
    .await;
    assert_eq!(demote.status, StatusCode::CONFLICT, "{}", demote.text());

    let still_here = send(app.clone(), bare("GET", "/api/v1/auth/me", Some(&token))).await;
    assert_eq!(
        still_here.status,
        StatusCode::OK,
        "the refused change did not happen"
    );
    assert_eq!(
        actions_of(&pool, admin).await,
        ["user.created"],
        "a refused change writes no row"
    );

    // Another admin may be demoted while the caller stays an active admin. The new role applies on the next request.
    let second = named(
        &pool,
        "second@taskel.test",
        "Second Admin",
        UserKind::Staff,
        UserRole::Admin,
        None,
    )
    .await;
    let second_token = seed::session_for(&pool, second).await;
    let demoted = send(
        app.clone(),
        request_json(
            "PATCH",
            &format!("/api/v1/users/{second}"),
            Some(&token),
            &json!({ "role": "member" }),
        ),
    )
    .await;
    assert_eq!(demoted.status, StatusCode::OK, "{}", demoted.text());
    assert_eq!(count_of(&pool, second, "user.updated").await, 1);
    let as_member = send(
        app.clone(),
        request_json(
            "POST",
            "/api/v1/clients",
            Some(&second_token),
            &json!({ "name": "Not Created" }),
        ),
    )
    .await;
    assert_eq!(
        as_member.status,
        StatusCode::FORBIDDEN,
        "the demoted account is a member at once"
    );

    let renamed = send(
        app,
        request_json(
            "PATCH",
            &path,
            Some(&token),
            &json!({ "name": "Ada Renamed" }),
        ),
    )
    .await;
    assert_eq!(
        renamed.status,
        StatusCode::OK,
        "an admin may still rename themselves"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_last_active_admin_stays_even_when_the_guard_is_reached_directly(pool: PgPool) {
    let first = named(
        &pool,
        "first@taskel.test",
        "First Admin",
        UserKind::Staff,
        UserRole::Admin,
        None,
    )
    .await;
    let second = named(
        &pool,
        "second@taskel.test",
        "Second Admin",
        UserKind::Staff,
        UserRole::Admin,
        None,
    )
    .await;
    // The first admin is no longer active, so the second one is the last active admin. The HTTP path cannot reach this
    // state (the caller must be an active admin), so the service guard is called with an actor built by hand.
    sqlx::query("UPDATE users SET is_active = false WHERE id = $1")
        .bind(first)
        .execute(&pool)
        .await
        .expect("the first admin is deactivated");
    let actor = Actor {
        user_id: first,
        kind: UserKind::Staff,
        role: UserRole::Admin,
        client_id: None,
        permissions: Permission::ALL.to_vec(),
        scope_all: true,
        via: Via::Web,
        client_label: None,
        locale: Locale::Es,
        tz: chrono_tz::UTC,
        credential: Credential::Session(Uuid::nil()),
    };
    let deactivate = users::update(
        &pool,
        &actor,
        second,
        UpdateUser {
            name: None,
            role: None,
            is_active: Some(false),
            locale: None,
            timezone: None,
            profile_id: None,
            scope: None,
        },
        Utc::now(),
    )
    .await;
    assert!(
        matches!(&deactivate, Err(AppError::Conflict(message)) if message == "At least one active admin must remain."),
        "{deactivate:?}"
    );
    let demote = users::update(
        &pool,
        &actor,
        second,
        UpdateUser {
            name: None,
            role: Some(UserRole::Member),
            is_active: None,
            locale: None,
            timezone: None,
            profile_id: None,
            scope: None,
        },
        Utc::now(),
    )
    .await;
    assert!(matches!(demote, Err(AppError::Conflict(_))), "{demote:?}");
    let still_admin: (bool, String) =
        sqlx::query_as("SELECT is_active, role FROM users WHERE id = $1")
            .bind(second)
            .fetch_one(&pool)
            .await
            .expect("the row");
    assert_eq!(still_admin, (true, "admin".to_owned()));
}

#[sqlx::test(migrations = "./migrations")]
async fn an_admin_deactivates_another_admin_who_is_signed_out_and_reactivation_allows_a_new_sign_in(
    pool: PgPool,
) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let other = seed::staff(&pool, "other@taskel.test", UserRole::Admin).await;
    let app = app(pool.clone());
    let admin_token = seed::sign_in(&app, "admin@taskel.test").await;
    let other_token = seed::sign_in(&app, "other@taskel.test").await;
    let personal = send(
        app.clone(),
        request_json(
            "POST",
            "/api/v1/auth/tokens",
            Some(&other_token),
            &json!({ "name": "script" }),
        ),
    )
    .await
    .json()["token"]
        .as_str()
        .expect("a token")
        .to_owned();
    let path = format!("/api/v1/users/{other}");

    let off = send(
        app.clone(),
        request_json(
            "PATCH",
            &path,
            Some(&admin_token),
            &json!({ "is_active": false }),
        ),
    )
    .await;
    assert_eq!(off.status, StatusCode::OK, "{}", off.text());
    assert_eq!(off.json()["is_active"], false);
    assert_eq!(count_of(&pool, other, "user.deactivated").await, 1);
    assert_eq!(
        send(
            app.clone(),
            bare("GET", "/api/v1/auth/me", Some(&other_token))
        )
        .await
        .status,
        StatusCode::UNAUTHORIZED,
        "the session is revoked"
    );
    assert_eq!(
        send(app.clone(), bare("GET", "/api/v1/auth/me", Some(&personal)))
            .await
            .status,
        StatusCode::UNAUTHORIZED,
        "the personal token is revoked"
    );
    let refused = seed::attempt_sign_in(&app, "other@taskel.test", PASSWORD).await;
    assert_eq!(
        refused.status,
        StatusCode::UNAUTHORIZED,
        "an inactive admin cannot sign in"
    );

    let on = send(
        app.clone(),
        request_json(
            "PATCH",
            &path,
            Some(&admin_token),
            &json!({ "is_active": true }),
        ),
    )
    .await;
    assert_eq!(on.status, StatusCode::OK);
    assert_eq!(count_of(&pool, other, "user.activated").await, 1);
    assert_eq!(
        send(
            app.clone(),
            bare("GET", "/api/v1/auth/me", Some(&other_token))
        )
        .await
        .status,
        StatusCode::UNAUTHORIZED,
        "reactivation does not restore the revoked session"
    );
    let again = seed::sign_in(&app, "other@taskel.test").await;
    assert_eq!(
        send(app, bare("GET", "/api/v1/auth/me", Some(&again)))
            .await
            .status,
        StatusCode::OK,
        "a new sign-in works"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_client_admin_edits_only_the_name_and_active_flag_of_its_client_users(pool: PgPool) {
    let acme = seed::client(&pool, "Acme", "acme").await;
    let globex = seed::client(&pool, "Globex", "globex").await;
    let acme_admin = named(
        &pool,
        "admin@acme.test",
        "Acme Admin",
        UserKind::Client,
        UserRole::ClientAdmin,
        Some(acme),
    )
    .await;
    let acme_user = named(
        &pool,
        "user@acme.test",
        "Acme User",
        UserKind::Client,
        UserRole::ClientUser,
        Some(acme),
    )
    .await;
    let globex_user = named(
        &pool,
        "user@globex.test",
        "Globex User",
        UserKind::Client,
        UserRole::ClientUser,
        Some(globex),
    )
    .await;
    let admin_token = seed::session_for(&pool, acme_admin).await;
    let user_session = seed::session_for(&pool, acme_user).await;
    let app = app(pool.clone());
    let path = format!("/api/v1/users/{acme_user}");

    let renamed = send(
        app.clone(),
        request_json(
            "PATCH",
            &path,
            Some(&admin_token),
            &json!({ "name": "Acme Renamed" }),
        ),
    )
    .await;
    assert_eq!(renamed.status, StatusCode::OK, "{}", renamed.text());
    // Role, language and time zone are the admin's to change; a client admin gets `forbidden` for each of them.
    for body in [
        json!({ "role": "client_admin" }),
        json!({ "locale": "en" }),
        json!({ "timezone": "America/Bogota" }),
    ] {
        let answer = send(
            app.clone(),
            request_json("PATCH", &path, Some(&admin_token), &body),
        )
        .await;
        assert_eq!(
            answer.status,
            StatusCode::FORBIDDEN,
            "{body}: {}",
            answer.text()
        );
    }

    let deactivated = send(
        app.clone(),
        request_json(
            "PATCH",
            &path,
            Some(&admin_token),
            &json!({ "is_active": false }),
        ),
    )
    .await;
    assert_eq!(deactivated.status, StatusCode::OK);
    assert_eq!(
        send(
            app.clone(),
            bare("GET", "/api/v1/auth/me", Some(&user_session))
        )
        .await
        .status,
        StatusCode::UNAUTHORIZED,
        "deactivating a client user revokes its session"
    );

    // A client admin's own account is outside its rights here: its own profile goes through /auth/me.
    let self_edit = send(
        app.clone(),
        request_json(
            "PATCH",
            &format!("/api/v1/users/{acme_admin}"),
            Some(&admin_token),
            &json!({ "name": "x" }),
        ),
    )
    .await;
    assert_eq!(
        self_edit.status,
        StatusCode::FORBIDDEN,
        "a client admin cannot edit a client admin"
    );
    let other_client = send(
        app.clone(),
        request_json(
            "PATCH",
            &format!("/api/v1/users/{globex_user}"),
            Some(&admin_token),
            &json!({ "name": "x" }),
        ),
    )
    .await;
    assert_eq!(other_client.status, StatusCode::NOT_FOUND);

    assert_eq!(
        count_of(&pool, acme_user, "user.updated").await,
        1,
        "the one rename"
    );
    assert_eq!(count_of(&pool, acme_user, "user.deactivated").await, 1);
    assert_eq!(
        count_of(&pool, acme_admin, "user.updated").await,
        0,
        "the refused edits wrote nothing"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn an_invitation_link_is_reissued_and_the_older_link_stops_working(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let app = app(pool.clone());
    let token = seed::sign_in(&app, "admin@taskel.test").await;

    let created = send(
        app.clone(),
        request_json(
            "POST",
            "/api/v1/users",
            Some(&token),
            &json!({ "email": "ana@taskel.test", "name": "Ana", "kind": "staff", "role": "member" }),
        ),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.text());
    let user = created.json()["user"]["id"]
        .as_str()
        .expect("an id")
        .to_owned();
    let first = seed::token_from_link(created.json()["invite_url"].as_str().expect("a link"));

    let lookup = |link: String| {
        request_json(
            "POST",
            "/api/v1/auth/invites/lookup",
            None,
            &json!({ "token": link }),
        )
    };
    assert_eq!(
        send(app.clone(), lookup(first.clone())).await.status,
        StatusCode::OK
    );

    let reissued = send(
        app.clone(),
        bare(
            "POST",
            &format!("/api/v1/users/{user}/invite"),
            Some(&token),
        ),
    )
    .await;
    assert_eq!(reissued.status, StatusCode::OK, "{}", reissued.text());
    let second = seed::token_from_link(reissued.json()["invite_url"].as_str().expect("a link"));

    assert_eq!(
        send(app.clone(), lookup(first)).await.status,
        StatusCode::NOT_FOUND,
        "the older link is superseded"
    );
    let fresh = send(app.clone(), lookup(second)).await;
    assert_eq!(fresh.status, StatusCode::OK);
    assert_eq!(fresh.json()["purpose"], "invite");

    let user_id: Uuid = user.parse().expect("a UUID");
    assert_eq!(
        count_of(&pool, user_id, "user.invited").await,
        2,
        "the creation and the reissue"
    );
    assert_eq!(
        data_of(&pool, user_id, "user.invited").await[1]["purpose"],
        "invite"
    );

    let unknown = send(
        app.clone(),
        bare(
            "POST",
            &format!("/api/v1/users/{}/invite", Uuid::now_v7()),
            Some(&token),
        ),
    )
    .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    let malformed = send(
        app,
        bare("POST", "/api/v1/users/not-an-id/invite", Some(&token)),
    )
    .await;
    assert_eq!(malformed.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_reset_link_lasts_a_day_and_an_account_that_cannot_sign_in_gets_conflict(pool: PgPool) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let member = seed::staff(&pool, "member@taskel.test", UserRole::Member).await;
    let acme = seed::client(&pool, "Acme", "acme").await;
    let acme_user = named(
        &pool,
        "user@acme.test",
        "Acme User",
        UserKind::Client,
        UserRole::ClientUser,
        Some(acme),
    )
    .await;
    let app = app(pool.clone());
    let token = seed::sign_in(&app, "admin@taskel.test").await;

    let reset = send(
        app.clone(),
        bare(
            "POST",
            &format!("/api/v1/users/{member}/invite"),
            Some(&token),
        ),
    )
    .await;
    assert_eq!(reset.status, StatusCode::OK, "{}", reset.text());
    let link_token = seed::token_from_link(reset.json()["invite_url"].as_str().expect("a link"));
    let lookup = send(
        app.clone(),
        request_json(
            "POST",
            "/api/v1/auth/invites/lookup",
            None,
            &json!({ "token": link_token }),
        ),
    )
    .await;
    assert_eq!(
        lookup.json()["purpose"],
        "reset",
        "a user with a password gets a reset"
    );
    let expires: chrono::DateTime<Utc> =
        sqlx::query_scalar("SELECT expires_at FROM invites WHERE user_id = $1 AND used_at IS NULL")
            .bind(member)
            .fetch_one(&pool)
            .await
            .expect("the invitation");
    let lifetime = expires - Utc::now();
    assert!(
        lifetime > Duration::hours(23) && lifetime <= Duration::hours(24),
        "a reset lasts 24 hours, not {lifetime:?}"
    );

    let off = send(
        app.clone(),
        request_json(
            "PATCH",
            &format!("/api/v1/users/{member}"),
            Some(&token),
            &json!({ "is_active": false }),
        ),
    )
    .await;
    assert_eq!(off.status, StatusCode::OK);
    let inactive = send(
        app.clone(),
        bare(
            "POST",
            &format!("/api/v1/users/{member}/invite"),
            Some(&token),
        ),
    )
    .await;
    assert_eq!(
        inactive.status,
        StatusCode::CONFLICT,
        "an inactive account gets no link"
    );

    seed::set_client_active(&pool, acme, false).await;
    let blocked = send(
        app.clone(),
        bare(
            "POST",
            &format!("/api/v1/users/{acme_user}/invite"),
            Some(&token),
        ),
    )
    .await;
    assert_eq!(
        blocked.status,
        StatusCode::CONFLICT,
        "a user of an inactive client gets no link"
    );

    let before: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(&pool)
        .await
        .expect("count");
    let created = send(
        app,
        request_json(
            "POST",
            "/api/v1/users",
            Some(&token),
            &json!({ "email": "new@acme.test", "name": "New", "kind": "client", "role": "client_user", "client_id": acme }),
        ),
    )
    .await;
    assert_eq!(created.status, StatusCode::CONFLICT, "{}", created.text());
    let after: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(&pool)
        .await
        .expect("count");
    assert_eq!(
        before, after,
        "the refused creation leaves no account behind"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn deactivation_ends_the_personal_tokens_of_a_member_and_a_refused_edit_writes_nothing(
    pool: PgPool,
) {
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    let member = seed::staff(&pool, "member@taskel.test", UserRole::Member).await;
    let app = app(pool.clone());
    let admin = seed::sign_in(&app, "admin@taskel.test").await;
    let member_session = seed::sign_in(&app, "member@taskel.test").await;
    let personal = send(
        app.clone(),
        request_json(
            "POST",
            "/api/v1/auth/tokens",
            Some(&member_session),
            &json!({ "name": "script" }),
        ),
    )
    .await
    .json()["token"]
        .as_str()
        .expect("a token")
        .to_owned();

    let refused = send(
        app.clone(),
        request_json(
            "PATCH",
            &format!("/api/v1/users/{member}"),
            Some(&member_session),
            &json!({ "name": "Self" }),
        ),
    )
    .await;
    assert_eq!(
        refused.status,
        StatusCode::FORBIDDEN,
        "a member edits no user, not even itself"
    );
    assert_eq!(count_of(&pool, member, "user.updated").await, 0);

    let off = send(
        app.clone(),
        request_json(
            "PATCH",
            &format!("/api/v1/users/{member}"),
            Some(&admin),
            &json!({ "is_active": false }),
        ),
    )
    .await;
    assert_eq!(off.status, StatusCode::OK);
    assert_eq!(
        send(
            app.clone(),
            bare("GET", "/api/v1/auth/me", Some(&member_session))
        )
        .await
        .status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        send(app.clone(), bare("GET", "/api/v1/auth/me", Some(&personal)))
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        send(app, bare("GET", "/api/v1/auth/me", Some(&admin)))
            .await
            .status,
        StatusCode::OK
    );
}
