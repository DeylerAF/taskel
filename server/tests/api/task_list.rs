//! The task list over HTTP (milestone M2): every filter, the sort whitelist, and paging. The same five tasks serve each test:
//! WEB-1 (todo, medium, assigned to the member, due 2026-12-01), WEB-2 (in progress, urgent bug, assigned to the admin, due
//! 2026-11-20), WEB-3 (backlog, low, unassigned, no due date), INT-1 (done, high, assigned to the member, due 2026-12-15) and
//! INT-2 (canceled, medium, unassigned, no due date).

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use taskel_server::domain::common::{UserKind, UserRole};
use uuid::Uuid;

use crate::common::{app, seed, work};

/// The five tasks of the list tests, created in the order above. Returns the admin's and the member's tokens and ids.
async fn five_tasks(pool: &PgPool) -> (String, String, Uuid, Uuid) {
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
    let admin_token = seed::session_for(pool, admin).await;
    let member_token = seed::session_for(pool, member).await;
    let app = app(pool.clone());
    work::project(&app, &admin_token, "WEB", None).await;
    work::project(&app, &admin_token, "INT", None).await;
    let seeds = [
        json!({ "project": "WEB", "title": "Alpha widget", "assignee_id": member, "due_date": "2026-12-01", "estimate_minutes": 30 }),
        json!({ "project": "WEB", "title": "beta contact form", "status": "in_progress", "priority": "urgent", "kind": "bug", "assignee_id": admin, "due_date": "2026-11-20" }),
        json!({ "project": "WEB", "title": "Gamma onboarding", "status": "backlog", "priority": "low", "kind": "improvement" }),
        json!({ "project": "INT", "title": "Invoice tool", "status": "done", "priority": "high", "assignee_id": member, "due_date": "2026-12-15" }),
        json!({ "project": "INT", "title": "zeta backup", "status": "canceled" }),
    ];
    for body in seeds {
        let created = work::call(
            &app,
            "POST",
            "/api/v1/tasks",
            Some(&admin_token),
            Some(body),
        )
        .await;
        assert_eq!(created.status, StatusCode::CREATED, "{}", created.text());
    }
    (admin_token, member_token, admin, member)
}

/// The keys of a list answer, sorted, so that a set can be compared.
fn sorted(reply: &crate::common::Reply) -> Vec<String> {
    let mut keys = work::task_keys(reply);
    keys.sort();
    keys
}

#[sqlx::test(migrations = "./migrations")]
async fn filters_combine_by_project_status_assignee_priority_kind_and_text(pool: PgPool) {
    let (token, member_token, admin, member) = five_tasks(&pool).await;
    let app = app(pool.clone());
    let list = |uri: String, token: String| {
        let app = app.clone();
        async move { work::call(&app, "GET", &uri, Some(&token), None).await }
    };

    assert_eq!(
        sorted(&list("/api/v1/tasks?project=web".into(), token.clone()).await),
        ["WEB-1", "WEB-2", "WEB-3"]
    );
    assert_eq!(
        sorted(
            &list(
                "/api/v1/tasks?status=todo&status=in_progress".into(),
                token.clone()
            )
            .await
        ),
        ["WEB-1", "WEB-2"],
        "a repeated status keeps every value named"
    );
    assert_eq!(
        sorted(&list("/api/v1/tasks?status=done".into(), token.clone()).await),
        ["INT-1"]
    );
    assert_eq!(
        sorted(&list("/api/v1/tasks?assignee=me".into(), member_token.clone()).await),
        ["INT-1", "WEB-1"],
        "me is the caller"
    );
    assert_eq!(
        sorted(&list("/api/v1/tasks?assignee=none".into(), token.clone()).await),
        ["INT-2", "WEB-3"]
    );
    assert_eq!(
        sorted(&list(format!("/api/v1/tasks?assignee={admin}"), token.clone()).await),
        ["WEB-2"]
    );
    let by_member = list(format!("/api/v1/tasks?assignee={member}"), token.clone()).await;
    assert_eq!(
        sorted(&by_member),
        ["INT-1", "WEB-1"],
        "a team member by id"
    );
    assert_eq!(
        sorted(&list("/api/v1/tasks?priority=urgent".into(), token.clone()).await),
        ["WEB-2"]
    );
    assert_eq!(
        sorted(&list("/api/v1/tasks?kind=task".into(), token.clone()).await),
        ["INT-1", "INT-2", "WEB-1"]
    );
    assert_eq!(
        sorted(
            &list(
                "/api/v1/tasks?kind=bug&priority=urgent".into(),
                token.clone()
            )
            .await
        ),
        ["WEB-2"]
    );
    assert_eq!(
        sorted(&list("/api/v1/tasks?q=invoice".into(), token.clone()).await),
        ["INT-1"]
    );
    assert_eq!(
        sorted(&list("/api/v1/tasks?q=CONTACT".into(), token.clone()).await),
        ["WEB-2"],
        "text ignores case"
    );
    assert_eq!(
        sorted(&list("/api/v1/tasks?q=web-2".into(), token.clone()).await),
        ["WEB-2"],
        "the key is searched"
    );
    assert_eq!(
        sorted(&list("/api/v1/tasks?due_before=2026-12-01".into(), token.clone()).await),
        ["WEB-2"],
        "due_before is strict: a task due that day is left out"
    );
    assert_eq!(
        sorted(
            &list(
                "/api/v1/tasks?project=WEB&status=todo&assignee=me".into(),
                member_token.clone()
            )
            .await
        ),
        ["WEB-1"],
        "the filters combine, and me is the member who asks"
    );
    assert_eq!(
        sorted(&list("/api/v1/tasks?project=NOPE".into(), token.clone()).await),
        Vec::<String>::new(),
        "an unknown project matches nothing"
    );

    sqlx::query("UPDATE tasks SET updated_at = '2020-01-01T00:00:00Z' WHERE number = 3 AND project_id = (SELECT id FROM projects WHERE key = 'WEB')")
        .execute(&pool)
        .await
        .expect("the update");
    let recent = list(
        "/api/v1/tasks?updated_since=2026-01-01T00:00:00Z".into(),
        token.clone(),
    )
    .await;
    assert_eq!(
        sorted(&recent),
        ["INT-1", "INT-2", "WEB-1", "WEB-2"],
        "updated_since keeps the tasks updated at or after it"
    );

    for bad in [
        "/api/v1/tasks?status=bogus",
        "/api/v1/tasks?assignee=everyone",
        "/api/v1/tasks?project=x",
        "/api/v1/tasks?due_before=tomorrow",
        "/api/v1/tasks?priority=critical",
    ] {
        let refused = list(bad.into(), token.clone()).await;
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    }
    let named = list("/api/v1/tasks?status=bogus".into(), token.clone()).await;
    assert!(
        named.json()["error"]["fields"]["status"].is_string(),
        "the bad status is named"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn sorts_follow_the_whitelist_and_missing_dates_go_last(pool: PgPool) {
    let (token, _, _, _) = five_tasks(&pool).await;
    let app = app(pool.clone());
    let order = |uri: &'static str| {
        let app = app.clone();
        let token = token.clone();
        async move {
            let reply = work::call(&app, "GET", uri, Some(&token), None).await;
            assert_eq!(reply.status, StatusCode::OK, "{uri}: {}", reply.text());
            work::task_keys(&reply)
        }
    };

    // Priorities: WEB-2 urgent, INT-1 high, WEB-1 and INT-2 medium (a tie, so only its ends are fixed), WEB-3 low.
    let urgent_first = order("/api/v1/tasks?sort=-priority").await;
    assert_eq!(urgent_first[0], "WEB-2", "urgent first");
    assert_eq!(urgent_first[1], "INT-1", "then high");
    assert_eq!(urgent_first[4], "WEB-3", "low last");
    let low_first = order("/api/v1/tasks?sort=priority").await;
    assert_eq!(low_first[0], "WEB-3", "low first");
    assert_eq!(low_first[4], "WEB-2", "urgent last");

    assert_eq!(
        order("/api/v1/tasks?sort=title").await,
        ["WEB-1", "WEB-2", "WEB-3", "INT-1", "INT-2"],
        "titles ignore case"
    );
    assert_eq!(
        order("/api/v1/tasks?sort=-key").await,
        ["WEB-3", "WEB-2", "WEB-1", "INT-2", "INT-1"],
        "key, then number, descending"
    );
    assert_eq!(
        order("/api/v1/tasks?sort=status").await,
        ["WEB-3", "WEB-1", "WEB-2", "INT-1", "INT-2"],
        "the workflow order"
    );

    let by_due = order("/api/v1/tasks?sort=due_date").await;
    assert_eq!(
        by_due[..3],
        ["WEB-2", "WEB-1", "INT-1"],
        "earliest due first"
    );
    let mut without_due: Vec<String> = by_due[3..].to_vec();
    without_due.sort();
    assert_eq!(without_due, ["INT-2", "WEB-3"], "no due date goes last");

    let by_due_desc = order("/api/v1/tasks?sort=-due_date").await;
    assert_eq!(
        by_due_desc[..3],
        ["INT-1", "WEB-1", "WEB-2"],
        "latest due first"
    );
    let mut still_without_due: Vec<String> = by_due_desc[3..].to_vec();
    still_without_due.sort();
    assert_eq!(
        still_without_due,
        ["INT-2", "WEB-3"],
        "no due date stays last"
    );

    let by_estimate = order("/api/v1/tasks?sort=estimate_minutes").await;
    assert_eq!(by_estimate[0], "WEB-1", "the smallest estimate first");
    assert_eq!(
        order("/api/v1/tasks").await[0],
        "INT-2",
        "by default the latest update comes first"
    );

    for bad in [
        "bogus",
        "-",
        "updated_at desc",
        "title;drop table tasks",
        "id",
    ] {
        let uri = format!(
            "/api/v1/tasks?sort={}",
            bad.replace(' ', "%20").replace(';', "%3B")
        );
        let refused = work::call(&app, "GET", &uri, Some(&token), None).await;
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
        assert!(
            refused.json()["error"]["fields"]["sort"].is_string(),
            "{bad} names the sort"
        );
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn a_list_pages_and_counts_the_whole_set(pool: PgPool) {
    let (token, _, _, _) = five_tasks(&pool).await;
    let app = app(pool.clone());
    let page = |uri: &'static str| {
        let app = app.clone();
        let token = token.clone();
        async move {
            let reply = work::call(&app, "GET", uri, Some(&token), None).await;
            (reply.status, reply.json())
        }
    };

    let (status, first) = page("/api/v1/tasks?limit=2").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first["items"].as_array().map(Vec::len), Some(2));
    assert_eq!(first["total"], 5, "the total is the whole set");
    let (_, last) = page("/api/v1/tasks?limit=2&offset=4").await;
    assert_eq!(last["items"].as_array().map(Vec::len), Some(1));
    assert_eq!(last["total"], 5);
    let (_, beyond) = page("/api/v1/tasks?offset=10").await;
    assert_eq!(beyond["items"].as_array().map(Vec::len), Some(0));
    assert_eq!(beyond["total"], 5);
    let (capped, _) = page("/api/v1/tasks?limit=500").await;
    assert_eq!(
        capped,
        StatusCode::OK,
        "a limit above 200 is capped, not refused"
    );
    for bad in ["/api/v1/tasks?limit=0", "/api/v1/tasks?offset=-1"] {
        let (refused, _) = page(bad).await;
        assert_eq!(refused, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    }
    let items: Vec<Value> = first["items"].as_array().cloned().unwrap_or_default();
    assert!(
        items.iter().all(|item| item.get("description").is_none()),
        "a list row carries no description"
    );
}
