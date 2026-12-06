//! The permission table of milestone M1 as a test matrix. Each row is one action of the table, and each column one caller:
//! admin, member, client admin of client A, client user of client A, client admin of client B, and anonymous. A cell
//! asserts the outcome the table gives: the status of the allowed answer, `forbidden` (403), `not_found` (404) for
//! another client's data, or `unauthorized` (401) for anonymous. An input that is allowed but refused on its value answers
//! 422, so those cells prove the permission check passed. A row that changes its target gives every caller a target of
//! its own, so each cell is decided by the permission and not by an earlier change.

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use serde_json::json;
use sqlx::PgPool;
use taskel_server::domain::common::{UserKind, UserRole};
use uuid::Uuid;

use crate::common::{self, app, seed, send};

const OK: StatusCode = StatusCode::OK;
const CREATED: StatusCode = StatusCode::CREATED;
const INVALID: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
const FORBIDDEN: StatusCode = StatusCode::FORBIDDEN;
const NOT_FOUND: StatusCode = StatusCode::NOT_FOUND;
const UNAUTHORIZED: StatusCode = StatusCode::UNAUTHORIZED;
const NO_CONTENT: StatusCode = StatusCode::NO_CONTENT;

/// The callers of the matrix, in the order of the columns of every row.
const CALLERS: [&str; 6] = [
    "admin",
    "member",
    "client admin of client A",
    "client user of client A",
    "client admin of client B",
    "anonymous",
];

/// The people and the clients the rows act on.
struct World {
    pool: PgPool,
    app: Router,
    /// One token per caller; `None` for anonymous.
    tokens: [Option<String>; 6],
    acme: Uuid,
    globex: Uuid,
    /// A client user of client A that the rows only read.
    acme_user: Uuid,
    /// A client user of client B, the cross-tenant target.
    globex_user: Uuid,
    /// A staff member, a target outside every client.
    member: Uuid,
    /// The account of each caller of the matrix; `None` for anonymous.
    callers: [Option<Uuid>; 6],
}

async fn world(pool: PgPool) -> World {
    let acme = seed::client(&pool, "Acme", "acme").await;
    let globex = seed::client(&pool, "Globex", "globex").await;
    let admin = seed::bare_user(
        &pool,
        "admin@taskel.test",
        UserKind::Staff,
        UserRole::Admin,
        None,
    )
    .await;
    let member = seed::bare_user(
        &pool,
        "member@taskel.test",
        UserKind::Staff,
        UserRole::Member,
        None,
    )
    .await;
    let acme_admin = seed::bare_user(
        &pool,
        "admin@acme.test",
        UserKind::Client,
        UserRole::ClientAdmin,
        Some(acme),
    )
    .await;
    let acme_user = seed::bare_user(
        &pool,
        "user@acme.test",
        UserKind::Client,
        UserRole::ClientUser,
        Some(acme),
    )
    .await;
    let globex_admin = seed::bare_user(
        &pool,
        "admin@globex.test",
        UserKind::Client,
        UserRole::ClientAdmin,
        Some(globex),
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
    let tokens = [
        Some(seed::session_for(&pool, admin).await),
        Some(seed::session_for(&pool, member).await),
        Some(seed::session_for(&pool, acme_admin).await),
        Some(seed::session_for(&pool, acme_user).await),
        Some(seed::session_for(&pool, globex_admin).await),
        None,
    ];
    World {
        app: app(pool.clone()),
        pool,
        tokens,
        acme,
        globex,
        acme_user,
        globex_user,
        member,
        callers: [
            Some(admin),
            Some(member),
            Some(acme_admin),
            Some(acme_user),
            Some(globex_admin),
            None,
        ],
    }
}

impl World {
    /// One fresh client user of client A for each caller, so a row can change its target without touching another cell.
    async fn fresh_client_users(&self, label: &str) -> [Uuid; 6] {
        let mut ids = [Uuid::nil(); 6];
        for (index, id) in ids.iter_mut().enumerate() {
            *id = seed::bare_user(
                &self.pool,
                &format!("{label}{index}@acme.test"),
                UserKind::Client,
                UserRole::ClientUser,
                Some(self.acme),
            )
            .await;
        }
        ids
    }

    /// One fresh staff member for each caller, for the same reason.
    async fn fresh_staff(&self, label: &str) -> [Uuid; 6] {
        let mut ids = [Uuid::nil(); 6];
        for (index, id) in ids.iter_mut().enumerate() {
            *id = seed::bare_user(
                &self.pool,
                &format!("{label}{index}@taskel.test"),
                UserKind::Staff,
                UserRole::Member,
                None,
            )
            .await;
        }
        ids
    }

    /// Runs one row. `expected` gives the status of each caller, and `request` builds the request of caller `index`
    /// with its token.
    async fn check(
        &self,
        row: &str,
        expected: [StatusCode; 6],
        request: impl Fn(usize, Option<&str>) -> Request<Body>,
    ) {
        for (index, status) in expected.into_iter().enumerate() {
            let reply = send(
                self.app.clone(),
                request(index, self.tokens[index].as_deref()),
            )
            .await;
            assert_eq!(
                reply.status,
                status,
                "{row}, as the {}: {}",
                CALLERS[index],
                reply.text()
            );
        }
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn sign_in_profile_password_and_sessions_are_for_everyone_signed_in(pool: PgPool) {
    let world = world(pool).await;

    world
        .check(
            "read the own profile",
            [OK, OK, OK, OK, OK, UNAUTHORIZED],
            |_, token| common::bare("GET", "/api/v1/auth/me", token),
        )
        .await;
    world
        .check(
            "edit the own profile",
            [OK, OK, OK, OK, OK, UNAUTHORIZED],
            |_, token| {
                common::json(
                    "PATCH",
                    "/api/v1/auth/me",
                    token,
                    &json!({ "name": "Renamed Caller" }),
                )
            },
        )
        .await;
    world
        .check(
            "list the own sessions",
            [OK, OK, OK, OK, OK, UNAUTHORIZED],
            |_, token| common::bare("GET", "/api/v1/auth/sessions", token),
        )
        .await;
    // The wrong current password is refused on its value, after the permission check has passed.
    world
        .check(
            "change the own password (allowed, refused on the input)",
            [INVALID, INVALID, INVALID, INVALID, INVALID, UNAUTHORIZED],
            |_, token| {
                common::json(
                    "POST",
                    "/api/v1/auth/password",
                    token,
                    &json!({ "current_password": "not the password", "new_password": "short" }),
                )
            },
        )
        .await;
}

#[sqlx::test(migrations = "./migrations")]
async fn personal_tokens_are_for_staff_only(pool: PgPool) {
    let world = world(pool).await;

    world
        .check(
            "list the personal tokens",
            [OK, OK, FORBIDDEN, FORBIDDEN, FORBIDDEN, UNAUTHORIZED],
            |_, token| common::bare("GET", "/api/v1/auth/tokens", token),
        )
        .await;
    world
        .check(
            "create a personal token",
            [
                CREATED,
                CREATED,
                FORBIDDEN,
                FORBIDDEN,
                FORBIDDEN,
                UNAUTHORIZED,
            ],
            |_, token| {
                common::json(
                    "POST",
                    "/api/v1/auth/tokens",
                    token,
                    &json!({ "name": "matrix" }),
                )
            },
        )
        .await;
}

#[sqlx::test(migrations = "./migrations")]
async fn clients_are_read_by_staff_and_only_admins_change_them(pool: PgPool) {
    let world = world(pool).await;
    let acme = world.acme;
    let globex = world.globex;

    world
        .check(
            "list the clients",
            [OK, OK, FORBIDDEN, FORBIDDEN, FORBIDDEN, UNAUTHORIZED],
            |_, token| common::bare("GET", "/api/v1/clients", token),
        )
        .await;
    world
        .check(
            "read client A",
            [OK, OK, FORBIDDEN, FORBIDDEN, NOT_FOUND, UNAUTHORIZED],
            |_, token| common::bare("GET", &format!("/api/v1/clients/{acme}"), token),
        )
        .await;
    world
        .check(
            "read client B",
            [OK, OK, NOT_FOUND, NOT_FOUND, FORBIDDEN, UNAUTHORIZED],
            |_, token| common::bare("GET", &format!("/api/v1/clients/{globex}"), token),
        )
        .await;
    world
        .check(
            "create a client",
            [
                CREATED,
                FORBIDDEN,
                FORBIDDEN,
                FORBIDDEN,
                FORBIDDEN,
                UNAUTHORIZED,
            ],
            |index, token| {
                common::json(
                    "POST",
                    "/api/v1/clients",
                    token,
                    &json!({ "name": format!("Matrix {index}") }),
                )
            },
        )
        .await;
    // The same name keeps the client as it is, so an allowed edit is a plain 200 with no change.
    world
        .check(
            "edit client A",
            [OK, FORBIDDEN, FORBIDDEN, FORBIDDEN, NOT_FOUND, UNAUTHORIZED],
            |_, token| {
                common::json(
                    "PATCH",
                    &format!("/api/v1/clients/{acme}"),
                    token,
                    &json!({ "name": "Acme" }),
                )
            },
        )
        .await;
}

#[sqlx::test(migrations = "./migrations")]
async fn users_are_read_within_the_caller_s_client(pool: PgPool) {
    let world = world(pool).await;
    let acme_user = world.acme_user;
    let globex_user = world.globex_user;
    let member = world.member;

    world
        .check(
            "list the users",
            [OK, OK, OK, FORBIDDEN, OK, UNAUTHORIZED],
            |_, token| common::bare("GET", "/api/v1/users", token),
        )
        .await;
    world
        .check(
            "read a user of client A",
            [OK, OK, OK, FORBIDDEN, NOT_FOUND, UNAUTHORIZED],
            |_, token| common::bare("GET", &format!("/api/v1/users/{acme_user}"), token),
        )
        .await;
    world
        .check(
            "read a user of client B (cross-tenant)",
            [OK, OK, NOT_FOUND, NOT_FOUND, OK, UNAUTHORIZED],
            |_, token| common::bare("GET", &format!("/api/v1/users/{globex_user}"), token),
        )
        .await;
    world
        .check(
            "read a staff member",
            [OK, OK, NOT_FOUND, NOT_FOUND, NOT_FOUND, UNAUTHORIZED],
            |_, token| common::bare("GET", &format!("/api/v1/users/{member}"), token),
        )
        .await;
}

#[sqlx::test(migrations = "./migrations")]
async fn users_and_invitation_links_are_created_within_the_caller_s_client(pool: PgPool) {
    let world = world(pool).await;
    let acme = world.acme;
    let acme_user = world.acme_user;
    let member = world.member;

    world
        .check(
            "create a client user of client A",
            [
                CREATED,
                FORBIDDEN,
                CREATED,
                FORBIDDEN,
                NOT_FOUND,
                UNAUTHORIZED,
            ],
            |index, token| {
                common::json(
                    "POST",
                    "/api/v1/users",
                    token,
                    &json!({
                        "email": format!("new{index}@acme.test"),
                        "name": "New Client User",
                        "kind": "client",
                        "role": "client_user",
                        "client_id": acme,
                    }),
                )
            },
        )
        .await;
    world
        .check(
            "create a staff member",
            [
                CREATED,
                FORBIDDEN,
                FORBIDDEN,
                FORBIDDEN,
                FORBIDDEN,
                UNAUTHORIZED,
            ],
            |index, token| {
                common::json(
                    "POST",
                    "/api/v1/users",
                    token,
                    &json!({
                        "email": format!("staff{index}@taskel.test"),
                        "name": "New Staff Member",
                        "kind": "staff",
                        "role": "member",
                    }),
                )
            },
        )
        .await;
    world
        .check(
            "issue an invitation link for a client user of client A",
            [OK, FORBIDDEN, OK, FORBIDDEN, NOT_FOUND, UNAUTHORIZED],
            |_, token| common::bare("POST", &format!("/api/v1/users/{acme_user}/invite"), token),
        )
        .await;
    world
        .check(
            "issue an invitation link for a staff member",
            [OK, FORBIDDEN, NOT_FOUND, NOT_FOUND, NOT_FOUND, UNAUTHORIZED],
            |_, token| common::bare("POST", &format!("/api/v1/users/{member}/invite"), token),
        )
        .await;
}

#[sqlx::test(migrations = "./migrations")]
async fn users_are_edited_within_the_safety_rails_of_the_caller(pool: PgPool) {
    let world = world(pool).await;

    let renamed = world.fresh_client_users("rename").await;
    world
        .check(
            "edit the name of a client user of client A",
            [OK, FORBIDDEN, OK, FORBIDDEN, NOT_FOUND, UNAUTHORIZED],
            |index, token| {
                common::json(
                    "PATCH",
                    &format!("/api/v1/users/{}", renamed[index]),
                    token,
                    &json!({ "name": "Renamed Client User" }),
                )
            },
        )
        .await;

    let deactivated = world.fresh_client_users("deactivate").await;
    world
        .check(
            "deactivate a client user of client A",
            [OK, FORBIDDEN, OK, FORBIDDEN, NOT_FOUND, UNAUTHORIZED],
            |index, token| {
                common::json(
                    "PATCH",
                    &format!("/api/v1/users/{}", deactivated[index]),
                    token,
                    &json!({ "is_active": false }),
                )
            },
        )
        .await;

    let promoted = world.fresh_client_users("promote").await;
    world
        .check(
            "change the role of a client user (client admins may not)",
            [OK, FORBIDDEN, FORBIDDEN, FORBIDDEN, NOT_FOUND, UNAUTHORIZED],
            |index, token| {
                common::json(
                    "PATCH",
                    &format!("/api/v1/users/{}", promoted[index]),
                    token,
                    &json!({ "role": "client_admin" }),
                )
            },
        )
        .await;

    let staff = world.fresh_staff("staffrole").await;
    world
        .check(
            "change the role of a staff member",
            [OK, FORBIDDEN, NOT_FOUND, NOT_FOUND, NOT_FOUND, UNAUTHORIZED],
            |index, token| {
                common::json(
                    "PATCH",
                    &format!("/api/v1/users/{}", staff[index]),
                    token,
                    &json!({ "role": "admin" }),
                )
            },
        )
        .await;
}

#[sqlx::test(migrations = "./migrations")]
async fn the_activity_log_is_for_staff(pool: PgPool) {
    let world = world(pool).await;

    world
        .check(
            "read the activity log",
            [OK, OK, FORBIDDEN, FORBIDDEN, FORBIDDEN, UNAUTHORIZED],
            |_, token| common::bare("GET", "/api/v1/activity", token),
        )
        .await;
}

/// Every role signs in with its own password, and a wrong password gives the same `unauthorized` answer for each.
#[sqlx::test(migrations = "./migrations")]
async fn sign_in_is_open_to_every_role_and_refused_with_a_wrong_password(pool: PgPool) {
    let acme = seed::client(&pool, "Acme", "acme").await;
    seed::staff(&pool, "admin@taskel.test", UserRole::Admin).await;
    seed::staff(&pool, "member@taskel.test", UserRole::Member).await;
    seed::client_user(&pool, acme, "admin@acme.test", UserRole::ClientAdmin).await;
    seed::client_user(&pool, acme, "user@acme.test", UserRole::ClientUser).await;
    let app = app(pool.clone());

    for email in [
        "admin@taskel.test",
        "member@taskel.test",
        "admin@acme.test",
        "user@acme.test",
    ] {
        let token = seed::sign_in(&app, email).await;
        let me = send(
            app.clone(),
            common::bare("GET", "/api/v1/auth/me", Some(&token)),
        )
        .await;
        assert_eq!(me.status, OK, "{email}: {}", me.text());
        assert_eq!(me.json()["user"]["email"], email);

        let refused = seed::attempt_sign_in(&app, email, "not the password").await;
        assert_eq!(refused.status, UNAUTHORIZED, "{email}: {}", refused.text());
        assert_eq!(refused.json()["error"]["code"], "unauthorized");
    }
}

/// The sessions of the table: each caller revokes one of its own sessions (allowed for every role), and no caller can
/// revoke a session of another person (`not_found`, whatever the role). Anonymous is `unauthorized`.
#[sqlx::test(migrations = "./migrations")]
async fn own_sessions_are_revoked_by_their_owner_and_only_by_them(pool: PgPool) {
    let world = world(pool).await;
    // Each signed-in caller opens a second session of its own. That session is the one it revokes, so the caller
    // keeps the session it checks with.
    let mut extra_ids = [Uuid::nil(); 6];
    let mut extra_tokens: [Option<String>; 6] = std::array::from_fn(|_| None);
    for (index, caller) in world.callers.iter().enumerate().take(5) {
        let user = caller.expect("a signed-in caller has an account");
        let token = seed::session_for(&world.pool, user).await;
        extra_ids[index] = seed::session_id(&world.pool, &token).await;
        extra_tokens[index] = Some(token);
    }

    world
        .check(
            "revoke one of the own sessions",
            [
                NO_CONTENT,
                NO_CONTENT,
                NO_CONTENT,
                NO_CONTENT,
                NO_CONTENT,
                UNAUTHORIZED,
            ],
            |index, token| {
                common::bare(
                    "DELETE",
                    &format!("/api/v1/auth/sessions/{}", extra_ids[index]),
                    token,
                )
            },
        )
        .await;
    // The revoked sessions stop working at once; the sessions the callers checked with still work.
    for (index, token) in extra_tokens.iter().enumerate().take(5) {
        let token = token.as_deref().expect("the session was opened");
        let gone = send(
            world.app.clone(),
            common::bare("GET", "/api/v1/auth/me", Some(token)),
        )
        .await;
        assert_eq!(
            gone.status, UNAUTHORIZED,
            "revoked session of {}",
            CALLERS[index]
        );
        let kept = send(
            world.app.clone(),
            common::bare("GET", "/api/v1/auth/me", world.tokens[index].as_deref()),
        )
        .await;
        assert_eq!(
            kept.status, OK,
            "the checking session of {}",
            CALLERS[index]
        );
    }

    let theirs = seed::session_for(&world.pool, world.globex_user).await;
    let theirs_id = seed::session_id(&world.pool, &theirs).await;
    world
        .check(
            "revoke a session of another person",
            [
                NOT_FOUND,
                NOT_FOUND,
                NOT_FOUND,
                NOT_FOUND,
                NOT_FOUND,
                UNAUTHORIZED,
            ],
            |_, token| {
                common::bare(
                    "DELETE",
                    &format!("/api/v1/auth/sessions/{theirs_id}"),
                    token,
                )
            },
        )
        .await;
}

/// Opens a personal token of the signed-in caller `session` and returns its id and its value.
async fn create_personal_token(app: &Router, session: &str, name: &str) -> (String, String) {
    let reply = send(
        app.clone(),
        common::json(
            "POST",
            "/api/v1/auth/tokens",
            Some(session),
            &json!({ "name": name }),
        ),
    )
    .await;
    assert_eq!(reply.status, CREATED, "{}", reply.text());
    let id = reply.json()["item"]["id"]
        .as_str()
        .expect("the token has an id")
        .to_owned();
    let value = reply.json()["token"]
        .as_str()
        .expect("the answer has the token")
        .to_owned();
    (id, value)
}

/// The personal tokens of the table: staff revoke their own (allowed for admins and members), a client user has none
/// to revoke (`forbidden`, whatever the id), and a token of another staff member is `not_found` for every staff caller.
#[sqlx::test(migrations = "./migrations")]
async fn own_personal_tokens_are_revoked_by_their_staff_owner_only(pool: PgPool) {
    let world = world(pool).await;
    let app = world.app.clone();

    // The two staff callers each create a token of their own. Client callers have no token and send a nil id, which
    // is refused on the permission before the id is read.
    let mut own_ids: [String; 6] = std::array::from_fn(|_| Uuid::nil().to_string());
    let mut own_values: [Option<String>; 6] = std::array::from_fn(|_| None);
    for (index, session) in world.tokens.iter().enumerate().take(2) {
        let session = session.as_deref().expect("a staff caller has a session");
        let (id, value) = create_personal_token(&app, session, "owned by the caller").await;
        own_ids[index] = id;
        own_values[index] = Some(value);
    }
    world
        .check(
            "revoke one of the own personal tokens",
            [
                NO_CONTENT,
                NO_CONTENT,
                FORBIDDEN,
                FORBIDDEN,
                FORBIDDEN,
                UNAUTHORIZED,
            ],
            |index, token| {
                common::bare(
                    "DELETE",
                    &format!("/api/v1/auth/tokens/{}", own_ids[index]),
                    token,
                )
            },
        )
        .await;
    for (index, value) in own_values.iter().enumerate().take(2) {
        let value = value.as_deref().expect("the token was created");
        let gone = send(
            app.clone(),
            common::bare("GET", "/api/v1/auth/me", Some(value)),
        )
        .await;
        assert_eq!(
            gone.status, UNAUTHORIZED,
            "revoked token of {}",
            CALLERS[index]
        );
    }

    // A token of a staff member who is not one of the callers: `not_found` for each staff caller.
    let outsider = seed::bare_user(
        &world.pool,
        "outsider@taskel.test",
        UserKind::Staff,
        UserRole::Member,
        None,
    )
    .await;
    let outsider_session = seed::session_for(&world.pool, outsider).await;
    let (outsider_id, outsider_value) =
        create_personal_token(&app, &outsider_session, "not the callers'").await;
    world
        .check(
            "revoke a personal token of another person",
            [
                NOT_FOUND,
                NOT_FOUND,
                FORBIDDEN,
                FORBIDDEN,
                FORBIDDEN,
                UNAUTHORIZED,
            ],
            |_, token| {
                common::bare(
                    "DELETE",
                    &format!("/api/v1/auth/tokens/{outsider_id}"),
                    token,
                )
            },
        )
        .await;
    let still = send(
        app.clone(),
        common::bare("GET", "/api/v1/auth/me", Some(&outsider_value)),
    )
    .await;
    assert_eq!(still.status, OK, "the other person's token was not touched");
}

/// A reset is for staff. A client admin may invite a client user who has no password yet (the matrix above), but a reset
/// of an account that has one is `forbidden` for it. Its link would sign the holder in, so it is the staff's to issue.
#[sqlx::test(migrations = "./migrations")]
async fn a_reset_link_for_a_client_user_with_a_password_is_for_staff_only(pool: PgPool) {
    let world = world(pool).await;
    // Each caller gets its own client user of client A with a password, so no cell changes the target of another.
    let mut targets = [Uuid::nil(); 6];
    for (index, target) in targets.iter_mut().enumerate() {
        *target = seed::client_user(
            &world.pool,
            world.acme,
            &format!("reset{index}@acme.test"),
            UserRole::ClientUser,
        )
        .await;
    }

    world
        .check(
            "issue a reset link for a client user of client A who has a password",
            [OK, FORBIDDEN, FORBIDDEN, FORBIDDEN, NOT_FOUND, UNAUTHORIZED],
            |index, token| {
                common::bare(
                    "POST",
                    &format!("/api/v1/users/{}/invite", targets[index]),
                    token,
                )
            },
        )
        .await;
}

/// A personal token is a credential too: it cannot add an account or issue an invitation link, not even for an admin.
/// The answer is `forbidden` before anything is read or written, so a leaked token cannot mint an account that signs in
/// with a session of its own.
#[sqlx::test(migrations = "./migrations")]
async fn a_personal_token_cannot_create_accounts_or_issue_invitation_links(pool: PgPool) {
    let world = world(pool).await;
    let admin_session = world.tokens[0].clone().expect("the admin has a session");
    let (_, admin_token) = create_personal_token(&world.app, &admin_session, "script").await;
    let acme_user = world.acme_user;

    let created = send(
        world.app.clone(),
        common::json(
            "POST",
            "/api/v1/users",
            Some(&admin_token),
            &json!({
                "email": "minted@taskel.test",
                "name": "Minted",
                "kind": "staff",
                "role": "admin",
            }),
        ),
    )
    .await;
    assert_eq!(created.status, FORBIDDEN, "{}", created.text());
    let link = send(
        world.app.clone(),
        common::bare(
            "POST",
            &format!("/api/v1/users/{acme_user}/invite"),
            Some(&admin_token),
        ),
    )
    .await;
    assert_eq!(link.status, FORBIDDEN, "{}", link.text());

    let minted: i64 =
        sqlx::query_scalar("SELECT count(*) FROM users WHERE email = 'minted@taskel.test'")
            .fetch_one(&world.pool)
            .await
            .expect("the count");
    assert_eq!(minted, 0, "the refused creation left no account behind");
}
