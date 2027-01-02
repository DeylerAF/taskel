//! Permissions of the team (docs/permissions.md): what each permission allows and refuses, what a scope hides, and the guards that
//! keep somebody from giving, or taking over, more than they have.

use axum::{Router, http::StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use taskel_server::domain::{
    access::{ADMIN_PROFILE, MEMBER_PROFILE, Permission},
    common::{UserKind, UserRole},
};
use uuid::Uuid;

use crate::common::{
    Reply, app, seed,
    tickets::{self, bug},
    work::{call, personal_token, project, task, task_keys},
};

/// Two clients with their projects and tickets, an internal project, and an administrator.
struct World {
    pool: PgPool,
    app: Router,
    admin: String,
    admin_id: Uuid,
    acme: Uuid,
    globex: Uuid,
    /// The ticket of Acme in its project ACM, the one in no project, and the one of Globex in GLO.
    in_acm: String,
    loose: String,
    in_glo: String,
}

async fn world(pool: PgPool) -> World {
    let app = app(pool.clone());
    let admin_id = seed::bare_user(
        &pool,
        "boss@taskel.test",
        UserKind::Staff,
        UserRole::Admin,
        None,
    )
    .await;
    let admin = seed::session_for(&pool, admin_id).await;
    let acme = seed::client(&pool, "Acme", "acme").await;
    let globex = seed::client(&pool, "Globex", "globex").await;
    for (key, client) in [
        ("ACM", Some(acme)),
        ("ACW", Some(acme)),
        ("GLO", Some(globex)),
        ("INT", None),
    ] {
        project(&app, &admin, key, client).await;
        task(&app, &admin, key, &format!("Work of {key}")).await;
    }
    let file = async |client: Uuid, project: Option<&str>, title: &str| {
        let mut body = bug(title);
        body["client_id"] = json!(client);
        body["project"] = json!(project);
        tickets::key(&tickets::create(&app, &admin, body).await)
    };
    let in_acm = file(acme, Some("ACM"), "The cart is empty").await;
    let loose = file(acme, None, "The cart is slow").await;
    let in_glo = file(globex, Some("GLO"), "The cart is red").await;
    World {
        in_acm,
        loose,
        in_glo,
        pool,
        app,
        admin,
        admin_id,
        acme,
        globex,
    }
}

impl World {
    async fn ask(&self, method: &str, path: &str, token: &str, body: Option<Value>) -> Reply {
        call(
            &self.app,
            method,
            &format!("/api/v1{path}"),
            Some(token),
            body,
        )
        .await
    }

    async fn get(&self, path: &str, token: &str) -> Reply {
        self.ask("GET", path, token, None).await
    }

    /// A profile with exactly `permissions`.
    async fn profile(&self, name: &str, permissions: &[Permission]) -> Uuid {
        let body = json!({ "name": name, "permissions": permissions });
        let reply = self.ask("POST", "/profiles", &self.admin, Some(body)).await;
        assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
        id(&reply.json())
    }

    /// A person of the team with a profile of exactly `permissions`, in `scope`. Returns the id and a session.
    async fn person(
        &self,
        name: &str,
        permissions: &[Permission],
        scope: Option<Value>,
    ) -> (Uuid, String) {
        let profile = self.profile(name, permissions).await;
        let person = seed::bare_user(
            &self.pool,
            &format!("{name}@taskel.test"),
            UserKind::Staff,
            UserRole::Member,
            None,
        )
        .await;
        self.give(
            person,
            json!({ "profile_id": profile, "scope": scope.unwrap_or(json!({ "all": true })) }),
        )
        .await;
        (person, seed::session_for(&self.pool, person).await)
    }

    async fn give(&self, person: Uuid, access: Value) {
        let reply = self
            .ask(
                "PATCH",
                &format!("/users/{person}"),
                &self.admin,
                Some(access),
            )
            .await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    }

    async fn project_id(&self, key: &str) -> Uuid {
        id(&self
            .get(&format!("/projects/{key}"), &self.admin)
            .await
            .json())
    }
}

fn id(value: &Value) -> Uuid {
    value["id"]
        .as_str()
        .and_then(|raw| Uuid::parse_str(raw).ok())
        .expect("an id")
}

fn total(reply: &Reply) -> i64 {
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    reply.json()["total"].as_i64().expect("a total")
}

fn without(permission: Permission) -> Vec<Permission> {
    Permission::ALL
        .into_iter()
        .filter(|one| *one != permission)
        .collect()
}

/// Every action behind a permission: with every other permission it is `forbidden`, and with the permission it is done.
#[sqlx::test(migrations = "./migrations")]
async fn each_permission_opens_its_actions_and_nothing_else_does(pool: PgPool) {
    let w = world(pool).await;
    let ana = seed::bare_user(
        &w.pool,
        "ana@acme.test",
        UserKind::Client,
        UserRole::ClientUser,
        Some(w.acme),
    )
    .await;
    let other = seed::bare_user(
        &w.pool,
        "other@taskel.test",
        UserKind::Staff,
        UserRole::Member,
        None,
    )
    .await;
    let ticket = format!("/tickets/{}", w.in_acm);
    let messages = format!("{ticket}/messages");
    let note = json!({ "body": "A note", "visibility": "internal" });
    let mut filed = bug("A new one");
    filed["client_id"] = json!(w.acme);
    let logged = |who: Option<Uuid>| json!({ "task": "ACM-1", "minutes": 30, "date": "2026-11-02", "user_id": who });
    let acme = format!("/clients/{}", w.acme);
    let (ana, other_path) = (format!("/users/{ana}"), format!("/users/{other}"));
    use Permission as P;
    let actions: Vec<(Permission, &str, &str, Option<Value>)> = vec![
        (P::TicketsWork, "POST", "/tickets", Some(filed)),
        (
            P::TicketsWork,
            "PATCH",
            &ticket,
            Some(json!({ "priority": "high" })),
        ),
        (P::TicketsWork, "POST", &messages, Some(note)),
        (
            P::TasksWork,
            "POST",
            "/tasks",
            Some(json!({ "project": "ACM", "title": "T" })),
        ),
        (
            P::TasksWork,
            "PATCH",
            "/tasks/ACM-1",
            Some(json!({ "priority": "low" })),
        ),
        (
            P::TasksWork,
            "POST",
            "/tasks/ACM-1/comments",
            Some(json!({ "body": "Hi" })),
        ),
        (P::TasksWork, "POST", "/time-entries", Some(logged(None))),
        (
            P::TimeManage,
            "POST",
            "/time-entries",
            Some(logged(Some(other))),
        ),
        (
            P::ProjectsManage,
            "PATCH",
            "/projects/ACM",
            Some(json!({ "name": "N" })),
        ),
        (P::ReportsView, "GET", "/reports/time", None),
        (P::ReportsView, "GET", "/reports/time.csv", None),
        (P::ReportsView, "GET", "/reports/tasks", None),
        (P::ReportsView, "GET", "/reports/tickets", None),
        (
            P::ClientAccounts,
            "PATCH",
            &ana,
            Some(json!({ "name": "Ana" })),
        ),
        (
            P::ClientsManage,
            "PATCH",
            &acme,
            Some(json!({ "name": "Acme Inc" })),
        ),
        (P::TeamManage, "GET", "/profiles", None),
        (
            P::TeamManage,
            "PATCH",
            &other_path,
            Some(json!({ "name": "Other" })),
        ),
        (P::IntegrationsManage, "GET", "/admin/agents", None),
        (P::IntegrationsManage, "GET", "/admin/webhooks", None),
    ];
    for permission in Permission::ALL {
        let mine: Vec<_> = actions.iter().filter(|a| a.0 == permission).collect();
        if mine.is_empty() {
            continue;
        }
        let name = permission.as_str();
        let (_, lacks) = w
            .person(&format!("no-{name}"), &without(permission), None)
            .await;
        let (_, holds) = w
            .person(&format!("all-{name}"), &Permission::ALL, None)
            .await;
        for (_, method, path, body) in mine {
            let refused = w.ask(method, path, &lacks, body.clone()).await;
            assert_eq!(
                refused.status,
                StatusCode::FORBIDDEN,
                "{name}: {method} {path}"
            );
            let done = w.ask(method, path, &holds, body.clone()).await;
            assert!(
                done.status.is_success(),
                "{name}: {method} {path}: {}",
                done.text()
            );
        }
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn a_profile_that_only_reads_changes_nothing_and_still_sees_the_work(pool: PgPool) {
    let w = world(pool).await;
    let (_, token) = w.person("reader", &[], None).await;
    assert_eq!(total(&w.get("/tickets", &token).await), 3);
    assert_eq!(total(&w.get("/tasks", &token).await), 4);
    assert_eq!(total(&w.get("/projects", &token).await), 4);
    let refused = w
        .ask(
            "PATCH",
            &format!("/tickets/{}", w.in_acm),
            &token,
            Some(json!({ "status": "closed" })),
        )
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);

    let me = w.get("/auth/me", &token).await.json();
    assert_eq!(me["permissions"], json!([]));
    assert_eq!(me["scope_all"], json!(true));
    assert_eq!(
        me["user"]["access"],
        Value::Null,
        "the access is for whoever manages the team"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_developer_leaves_a_draft_and_somebody_who_replies_sends_it(pool: PgPool) {
    let w = world(pool).await;
    let (_, dev) = w.person("dev", &[Permission::TicketsWork], None).await;
    let (_, support) = w
        .person(
            "replies",
            &[Permission::TicketsWork, Permission::TicketsReply],
            None,
        )
        .await;
    let messages = format!("/tickets/{}/messages", w.in_acm);

    let sent = json!({ "body": "Fixed", "visibility": "public", "draft": false });
    let refused = w.ask("POST", &messages, &dev, Some(sent)).await;
    assert_eq!(
        refused.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        refused.text()
    );
    assert!(refused.text().contains("does not reply to clients"));

    let reply = json!({ "body": "Fixed", "visibility": "public" });
    let draft = w.ask("POST", &messages, &dev, Some(reply)).await;
    assert_eq!(draft.status, StatusCode::CREATED, "{}", draft.text());
    assert_eq!(draft.json()["state"], "draft");

    let send = format!("{messages}/{}/send", id(&draft.json()));
    assert_eq!(
        w.ask("POST", &send, &dev, None).await.status,
        StatusCode::FORBIDDEN
    );
    let done = w.ask("POST", &send, &support, None).await;
    assert!(done.status.is_success(), "{}", done.text());
}

/// A client in the scope brings all its work; anything else does not exist for the person.
#[sqlx::test(migrations = "./migrations")]
async fn a_client_scope_hides_everything_of_the_others(pool: PgPool) {
    let w = world(pool).await;
    let scope = json!({ "all": false, "clients": [w.acme] });
    let (_, token) = w
        .person("limited", &without_company(&Permission::ALL), Some(scope))
        .await;

    assert_eq!(total(&w.get("/tickets", &token).await), 2);
    assert_eq!(total(&w.get("/tickets?q=cart", &token).await), 2);
    assert_eq!(total(&w.get("/projects", &token).await), 2);
    assert_eq!(total(&w.get("/clients", &token).await), 1);
    assert_eq!(
        task_keys(&w.get("/tasks?sort=key", &token).await),
        ["ACM-1", "ACW-1"]
    );
    let similar = format!(
        "/tickets/similar?title=The%20cart%20is&client_id={}",
        w.globex
    );
    assert_eq!(total(&w.get(&similar, &token).await), 0);

    for path in [
        format!("/tickets/{}", w.in_glo),
        format!("/tickets/{}/messages", w.in_glo),
        "/projects/GLO".to_owned(),
        "/projects/INT".to_owned(),
        "/tasks/GLO-1".to_owned(),
        "/tasks/INT-1/comments".to_owned(),
        format!("/clients/{}", w.globex),
    ] {
        assert_eq!(
            w.get(&path, &token).await.status,
            StatusCode::NOT_FOUND,
            "{path}"
        );
        assert!(
            w.get(&path, &w.admin).await.status.is_success(),
            "{path} exists"
        );
    }
    for (method, path, body) in [
        (
            "PATCH",
            format!("/tickets/{}", w.in_glo),
            json!({ "priority": "low" }),
        ),
        (
            "POST",
            format!("/tickets/{}/messages", w.in_glo),
            json!({ "body": "x", "visibility": "internal" }),
        ),
        (
            "PATCH",
            "/tasks/GLO-1".to_owned(),
            json!({ "priority": "low" }),
        ),
        (
            "PATCH",
            "/projects/GLO".to_owned(),
            json!({ "name": "Mine" }),
        ),
        (
            "PATCH",
            format!("/clients/{}", w.globex),
            json!({ "name": "Mine" }),
        ),
    ] {
        let reply = w.ask(method, &path, &token, Some(body)).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{method} {path}");
    }

    // Naming something outside the scope is the same as naming something that does not exist.
    let mut foreign = bug("Not mine");
    foreign["client_id"] = json!(w.globex);
    for (path, body) in [
        ("/tickets", foreign),
        ("/tasks", json!({ "project": "GLO", "title": "T" })),
        (
            "/time-entries",
            json!({ "task": "GLO-1", "minutes": 5, "date": "2026-11-02" }),
        ),
        (
            "/projects",
            json!({ "key": "NEW", "name": "New", "client_id": w.globex }),
        ),
        ("/projects", json!({ "key": "NEW", "name": "New" })),
    ] {
        let reply = w.ask("POST", path, &token, Some(body.clone())).await;
        assert_eq!(
            reply.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{path} {body}"
        );
    }
    // A new client would be in no scope, so only somebody with the whole one makes it.
    let client = json!({ "name": "New", "slug": "new" });
    assert_eq!(
        w.ask("POST", "/clients", &token, Some(client)).await.status,
        StatusCode::FORBIDDEN
    );

    // The same rule holds for a personal token, which is what Claude and the agents use.
    let person: Uuid =
        sqlx::query_scalar("SELECT id FROM users WHERE email = 'limited@taskel.test'")
            .fetch_one(&w.pool)
            .await
            .expect("the person");
    let token = personal_token(&w.pool, person).await;
    assert_eq!(
        task_keys(&w.get("/tasks?sort=key", &token).await),
        ["ACM-1", "ACW-1"]
    );
}

fn without_company(permissions: &[Permission]) -> Vec<Permission> {
    permissions
        .iter()
        .copied()
        .filter(|one| !one.needs_whole_scope())
        .collect()
}

#[sqlx::test(migrations = "./migrations")]
async fn a_project_scope_holds_its_own_work_and_not_the_rest_of_the_client(pool: PgPool) {
    let w = world(pool).await;
    let scope = json!({ "all": false, "projects": [w.project_id("ACM").await] });
    let (person, token) = w
        .person(
            "one-project",
            &without_company(&Permission::ALL),
            Some(scope),
        )
        .await;

    assert_eq!(total(&w.get("/tickets", &token).await), 1);
    assert_eq!(task_keys(&w.get("/tasks", &token).await), ["ACM-1"]);
    assert_eq!(total(&w.get("/projects", &token).await), 1);
    // The client is known, because the project names it, but it is not the person's to change.
    let acme = format!("/clients/{}", w.acme);
    assert_eq!(w.get(&acme, &token).await.status, StatusCode::OK);
    let rename = Some(json!({ "name": "Mine" }));
    assert_eq!(
        w.ask("PATCH", &acme, &token, rename).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        w.get(&format!("/tickets/{}", w.loose), &token).await.status,
        StatusCode::NOT_FOUND
    );

    // A ticket is filed in the project, and it does not leave it.
    let mut filed = bug("Mine");
    filed["client_id"] = json!(w.acme);
    let nowhere = w.ask("POST", "/tickets", &token, Some(filed.clone())).await;
    assert_eq!(nowhere.status, StatusCode::UNPROCESSABLE_ENTITY);
    filed["project"] = json!("ACM");
    let made = w.ask("POST", "/tickets", &token, Some(filed)).await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.text());
    let ticket = format!("/tickets/{}", w.in_acm);
    for project in [json!(null), json!("ACW")] {
        let moved = w
            .ask(
                "PATCH",
                &ticket,
                &token,
                Some(json!({ "project": project })),
            )
            .await;
        assert_eq!(moved.status, StatusCode::UNPROCESSABLE_ENTITY, "{project}");
    }

    // Nobody hands the person work that they do not see, and nobody takes the work away from under them.
    let loose = format!("/tickets/{}", w.loose);
    let assign = json!({ "assignee_id": person });
    let refused = w.ask("PATCH", &loose, &w.admin, Some(assign.clone())).await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        w.ask("PATCH", &ticket, &w.admin, Some(assign))
            .await
            .status
            .is_success()
    );
    let moved = w
        .ask(
            "PATCH",
            &ticket,
            &w.admin,
            Some(json!({ "project": "ACW" })),
        )
        .await;
    assert_eq!(moved.status, StatusCode::UNPROCESSABLE_ENTITY);
    let moved = w
        .ask(
            "PATCH",
            &ticket,
            &w.admin,
            Some(json!({ "project": "ACW", "assignee_id": null })),
        )
        .await;
    assert_eq!(moved.status, StatusCode::OK, "{}", moved.text());
}

#[sqlx::test(migrations = "./migrations")]
async fn work_is_given_only_to_somebody_who_may_do_it(pool: PgPool) {
    let w = world(pool).await;
    let (reader, _) = w
        .person("only-reads", &[Permission::ReportsView], None)
        .await;
    for path in [format!("/tickets/{}", w.in_acm), "/tasks/ACM-1".to_owned()] {
        let reply = w
            .ask(
                "PATCH",
                &path,
                &w.admin,
                Some(json!({ "assignee_id": reader })),
            )
            .await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{path}");
    }
    let lead = Some(json!({ "lead_id": reader }));
    let reply = w.ask("PATCH", "/projects/ACM", &w.admin, lead).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrations = "./migrations")]
async fn reports_and_history_hold_only_the_scope(pool: PgPool) {
    let w = world(pool).await;
    for task in ["ACM-1", "GLO-1"] {
        let body = json!({ "task": task, "minutes": 60, "date": "2026-11-02" });
        let reply = w.ask("POST", "/time-entries", &w.admin, Some(body)).await;
        assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
    }
    let scope = json!({ "all": false, "clients": [w.acme] });
    let (_, limited) = w
        .person("limited", &without_company(&Permission::ALL), Some(scope))
        .await;
    let range = "from=2026-11-01&to=2026-11-07";
    let minutes = async |token: &str| {
        w.get(&format!("/reports/time?{range}&group_by=project"), token)
            .await
            .json()["totals"]["minutes"]
            .clone()
    };
    assert_eq!(minutes(&w.admin).await, json!(120));
    assert_eq!(minutes(&limited).await, json!(60));
    assert!(
        !w.get(&format!("/reports/time.csv?{range}"), &limited)
            .await
            .text()
            .contains("GLO")
    );
    assert_eq!(
        total(&w.get("/time-entries?user_id=all", &limited).await),
        1
    );
    let summary = w
        .get(&format!("/reports/summary?{range}"), &limited)
        .await
        .json();
    assert_eq!(summary["team_minutes"], json!(60));
    assert_eq!(summary["tasks"]["open_all"], json!(2));
    let tickets = w.get("/reports/tickets", &limited).await.json();
    assert!(!tickets.to_string().contains("Globex"), "{tickets}");
    let tasks = w.get("/reports/tasks", &limited).await.json();
    assert_eq!(tasks["by_status"][1]["count"], json!(2), "{tasks}");

    let history = w.get("/activity?limit=100", &limited).await.json();
    let text = history.to_string();
    for hidden in [w.in_glo.as_str(), "GLO", "INT-1", "profile.created"] {
        assert!(!text.contains(hidden), "{hidden} is in {text}");
    }
    assert!(text.contains(&w.in_acm));
    assert!(
        !text.contains("\"access\""),
        "the access of others is for whoever manages the team"
    );
    let by_key = format!("/activity?entity_key={}", w.in_glo);
    assert_eq!(total(&w.get(&by_key, &limited).await), 0);
    assert!(
        w.get("/activity?limit=100", &w.admin)
            .await
            .text()
            .contains("\"access\"")
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_time_of_others_is_for_whoever_reads_the_reports(pool: PgPool) {
    let w = world(pool).await;
    let body = json!({ "task": "ACM-1", "minutes": 60, "date": "2026-11-02" });
    w.ask("POST", "/time-entries", &w.admin, Some(body.clone()))
        .await;
    let (me, token) = w.person("dev", &[Permission::TasksWork], None).await;
    assert_eq!(
        w.ask("POST", "/time-entries", &token, Some(body))
            .await
            .status,
        StatusCode::CREATED
    );

    assert_eq!(total(&w.get("/time-entries", &token).await), 1);
    let own = format!("/time-entries?user_id={me}");
    assert_eq!(total(&w.get(&own, &token).await), 1);
    for who in ["all".to_owned(), w.admin_id.to_string()] {
        let reply = w.get(&format!("/time-entries?user_id={who}"), &token).await;
        assert_eq!(reply.status, StatusCode::FORBIDDEN, "{who}");
    }
    let summary = w
        .get("/reports/summary?from=2026-11-01&to=2026-11-07", &token)
        .await
        .json();
    assert_eq!(summary["team_minutes"], json!(60), "only the caller's own");
    assert_eq!(summary["people_with_time"], json!(1));
    let history = w.get("/activity?entity_type=time_entry", &token).await;
    assert_eq!(total(&history), 1);
}

/// Nobody gives, takes over or changes what is above them.
#[sqlx::test(migrations = "./migrations")]
async fn nobody_goes_above_their_own_permissions(pool: PgPool) {
    let w = world(pool).await;
    let mine = [
        Permission::TicketsWork,
        Permission::TeamManage,
        Permission::ProjectsManage,
    ];
    let (me, token) = w.person("lead", &mine, None).await;
    let low = w.profile("low", &[Permission::TicketsWork]).await;
    let high = w.profile("high", &[Permission::ClientsManage]).await;
    let junior = seed::bare_user(
        &w.pool,
        "junior@taskel.test",
        UserKind::Staff,
        UserRole::Member,
        None,
    )
    .await;
    w.give(junior, json!({ "profile_id": low })).await;
    let junior = format!("/users/{junior}");

    // Giving more than one has, or making a profile with it.
    for body in [
        json!({ "profile_id": high }),
        json!({ "profile_id": ADMIN_PROFILE }),
        json!({ "role": "admin" }),
    ] {
        let reply = w.ask("PATCH", &junior, &token, Some(body.clone())).await;
        assert_eq!(reply.status, StatusCode::FORBIDDEN, "{body}");
    }
    let wide = json!({ "name": "wide", "permissions": ["clients_manage"] });
    assert_eq!(
        w.ask("POST", "/profiles", &token, Some(wide)).await.status,
        StatusCode::FORBIDDEN
    );
    let widen = Some(json!({ "permissions": ["tickets_work", "clients_manage"] }));
    assert_eq!(
        w.ask("PATCH", &format!("/profiles/{low}"), &token, widen)
            .await
            .status,
        StatusCode::FORBIDDEN
    );

    // Taking over an account that may do more: its name, its state and its password link.
    let admin = format!("/users/{}", w.admin_id);
    for body in [json!({ "name": "X" }), json!({ "is_active": false })] {
        assert_eq!(
            w.ask("PATCH", &admin, &token, Some(body)).await.status,
            StatusCode::FORBIDDEN
        );
    }
    assert_eq!(
        w.ask("POST", &format!("{admin}/invite"), &token, None)
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert!(
        w.ask("POST", &format!("{junior}/invite"), &token, None)
            .await
            .status
            .is_success()
    );

    // One's own access, and the profile one holds.
    let own = w
        .ask(
            "PATCH",
            &format!("/users/{me}"),
            &token,
            Some(json!({ "profile_id": low })),
        )
        .await;
    assert_eq!(own.status, StatusCode::CONFLICT, "{}", own.text());
    let held: Uuid = sqlx::query_scalar("SELECT profile_id FROM users WHERE id = $1")
        .bind(me)
        .fetch_one(&w.pool)
        .await
        .expect("a profile");
    let narrow = Some(json!({ "permissions": [] }));
    assert_eq!(
        w.ask("PATCH", &format!("/profiles/{held}"), &token, narrow)
            .await
            .status,
        StatusCode::CONFLICT
    );

    // What is below is theirs to manage, with a session and never with a token.
    let give = json!({ "scope": { "all": false, "clients": [w.acme] } });
    let bearer = personal_token(&w.pool, me).await;
    assert_eq!(
        w.ask("PATCH", &junior, &bearer, Some(give.clone()))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    let given = w.ask("PATCH", &junior, &token, Some(give)).await;
    assert_eq!(given.status, StatusCode::OK, "{}", given.text());
    assert_eq!(
        given.json()["access"]["scope"]["clients"][0]["name"],
        "Acme"
    );

    // An agent acts with everything a member may do, so its token is not for somebody who may do less.
    let (_, integrator) = w
        .person("integrator", &[Permission::IntegrationsManage], None)
        .await;
    let agent = json!({ "name": "Bot", "autonomy": "all" });
    assert_eq!(
        w.ask("POST", "/admin/agents", &integrator, Some(agent))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_profile_that_manages_the_company_goes_with_the_whole_scope(pool: PgPool) {
    let w = world(pool).await;
    let team = w.profile("team", &[Permission::TeamManage]).await;
    let small = w.profile("small", &[Permission::TicketsWork]).await;
    let person = seed::bare_user(
        &w.pool,
        "p@taskel.test",
        UserKind::Staff,
        UserRole::Member,
        None,
    )
    .await;
    let path = format!("/users/{person}");
    let some = json!({ "all": false, "clients": [w.acme] });
    for profile in [team, ADMIN_PROFILE] {
        let body = json!({ "profile_id": profile, "scope": some });
        let reply = w.ask("PATCH", &path, &w.admin, Some(body)).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    }
    for scope in [
        json!({ "all": false }),
        json!({ "all": true, "clients": [w.acme] }),
        json!({ "all": false, "clients": [Uuid::nil()] }),
    ] {
        let reply = w
            .ask(
                "PATCH",
                &path,
                &w.admin,
                Some(json!({ "scope": scope.clone() })),
            )
            .await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{scope}");
    }
    w.give(person, json!({ "profile_id": small, "scope": some }))
        .await;
    let grow = Some(json!({ "permissions": ["tickets_work", "integrations_manage"] }));
    let reply = w
        .ask("PATCH", &format!("/profiles/{small}"), &w.admin, grow)
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT, "{}", reply.text());

    // An administrator always has the whole scope, so the promotion brings it.
    w.give(person, json!({ "role": "admin" })).await;
    let user = w.get(&path, &w.admin).await.json();
    assert_eq!(user["role"], "admin");
    assert_eq!(user["access"]["scope"]["all"], json!(true));
    assert_eq!(user["access"]["profile_builtin"], "admin");
    // And losing the role goes back to the Member profile.
    w.give(person, json!({ "role": "member" })).await;
    let user = w.get(&path, &w.admin).await.json();
    assert_eq!(user["access"]["profile_id"], json!(MEMBER_PROFILE));
    let mismatch = json!({ "role": "member", "profile_id": ADMIN_PROFILE });
    let reply = w.ask("PATCH", &path, &w.admin, Some(mismatch)).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrations = "./migrations")]
async fn profiles_are_made_changed_and_deleted_and_the_ready_ones_stay(pool: PgPool) {
    let w = world(pool).await;
    let list = w.get("/profiles", &w.admin).await.json();
    let ready: Vec<&str> = list["items"]
        .as_array()
        .expect("items")
        .iter()
        .filter_map(|item| item["builtin"].as_str())
        .collect();
    assert_eq!(ready, ["admin", "support", "developer", "reader", "member"]);
    assert_eq!(list["items"][0]["permissions"], json!(Permission::ALL));
    assert_eq!(list["items"][4]["permissions"], json!(Permission::MEMBER));

    for method in ["PATCH", "DELETE"] {
        let body = (method == "PATCH").then(|| json!({ "name": "Mine" }));
        let path = format!("/profiles/{MEMBER_PROFILE}");
        assert_eq!(
            w.ask(method, &path, &w.admin, body).await.status,
            StatusCode::CONFLICT
        );
    }

    let (person, token) = w.person("QA", &[Permission::TasksWork], None).await;
    let qa = w.get(&format!("/users/{person}"), &w.admin).await.json()["access"]["profile_id"]
        .as_str()
        .expect("a profile")
        .to_owned();
    let path = format!("/profiles/{qa}");
    let again = json!({ "name": "qa", "permissions": [] });
    assert_eq!(
        w.ask("POST", "/profiles", &w.admin, Some(again))
            .await
            .status,
        StatusCode::CONFLICT
    );
    assert_eq!(
        w.ask("DELETE", &path, &w.admin, None).await.status,
        StatusCode::CONFLICT
    );

    // A change counts at once, for a session that was open before it.
    let task = Some(json!({ "project": "ACM", "title": "T" }));
    assert_eq!(
        w.ask("POST", "/tasks", &token, task.clone()).await.status,
        StatusCode::CREATED
    );
    let narrow = Some(json!({ "permissions": [] }));
    assert_eq!(
        w.ask("PATCH", &path, &w.admin, narrow).await.status,
        StatusCode::OK
    );
    assert_eq!(
        w.ask("POST", "/tasks", &token, task).await.status,
        StatusCode::FORBIDDEN
    );
    let history = w.get("/activity?entity_type=profile", &w.admin).await;
    assert!(history.text().contains("profile.updated"));

    w.give(person, json!({ "profile_id": MEMBER_PROFILE }))
        .await;
    assert_eq!(
        w.ask("DELETE", &path, &w.admin, None).await.status,
        StatusCode::NO_CONTENT
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn whoever_manages_client_accounts_does_it_in_their_scope_and_never_the_team(pool: PgPool) {
    let w = world(pool).await;
    let scope = json!({ "all": false, "clients": [w.acme] });
    let (_, token) = w
        .person("accounts", &[Permission::ClientAccounts], Some(scope))
        .await;
    let new = |email: &str, kind: &str, role: &str, client: Option<Uuid>| json!({ "email": email, "name": "New", "kind": kind, "role": role, "client_id": client });
    let made = w
        .ask(
            "POST",
            "/users",
            &token,
            Some(new("a@acme.test", "client", "client_admin", Some(w.acme))),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.text());
    let foreign = new("b@globex.test", "client", "client_user", Some(w.globex));
    assert_eq!(
        w.ask("POST", "/users", &token, Some(foreign)).await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let staff = new("c@taskel.test", "staff", "member", None);
    assert_eq!(
        w.ask("POST", "/users", &token, Some(staff)).await.status,
        StatusCode::FORBIDDEN
    );
    let profiled = json!({ "profile_id": MEMBER_PROFILE });
    let path = format!("/users/{}", id(&made.json()["user"]));
    assert_eq!(
        w.ask("PATCH", &path, &token, Some(profiled)).await.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a client user has no profile"
    );

    let bob = seed::bare_user(
        &w.pool,
        "bob@globex.test",
        UserKind::Client,
        UserRole::ClientUser,
        Some(w.globex),
    )
    .await;
    assert_eq!(
        w.get(&format!("/users/{bob}"), &token).await.status,
        StatusCode::NOT_FOUND
    );
    let list = w.get("/users?limit=100", &token).await.text();
    assert!(list.contains("a@acme.test") && !list.contains("bob@globex.test"));
}
