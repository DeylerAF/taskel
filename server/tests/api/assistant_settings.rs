//! Integration tests of the assistant's settings (milestone M6-S, docs/milestones/M6-assistant.md, "Tests" → "Connections and
//! settings"): why the assistant is off, the daily budget, the training switch, the effort of each provider, the audit rows of a
//! change, and the rule that a session keeps the provider and the model it opened with.

use axum::http::StatusCode;
use chrono::Utc;
use serde_json::json;
use sqlx::PgPool;
use taskel_server::{
    AppError, AppState,
    domain::{assistant, assistant_draft::AssistantDraft, common::UserRole},
};
use uuid::Uuid;

use crate::common::{self, app, app_with, bare, config_with, seed, send, tickets};

/// The model a session was opened with, as the table holds it.
async fn model_of(pool: &PgPool, session: Uuid) -> String {
    sqlx::query_scalar("SELECT model FROM assistant_sessions WHERE id = $1")
        .bind(session)
        .fetch_one(pool)
        .await
        .expect("the session exists")
}

const KEY: &str = "sk-valid-stand-in-key-1234";

/// An administrator's session token.
async fn admin_token(pool: &PgPool) -> String {
    let id = seed::staff(pool, "owner@example.test", UserRole::Admin).await;
    seed::session_for(pool, id).await
}

/// Creates a Meta connection, answers its id.
async fn meta_connection(app: &axum::Router, token: &str) -> String {
    let reply = send(
        app.clone(),
        common::json(
            "POST",
            "/api/v1/admin/model-connections",
            Some(token),
            &json!({ "label": "Meta main", "provider": "meta", "api_key": KEY }),
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
    reply.json()["id"].as_str().expect("the id").to_owned()
}

/// Saves the settings and answers the reply.
async fn save(app: &axum::Router, token: &str, body: serde_json::Value) -> common::Reply {
    send(
        app.clone(),
        common::json("PUT", "/api/v1/admin/assistant", Some(token), &body),
    )
    .await
}

#[sqlx::test(migrations = "./migrations")]
async fn the_settings_say_why_the_assistant_is_off(pool: PgPool) {
    let token = admin_token(&pool).await;
    let app = app(pool.clone());

    let settings = send(
        app.clone(),
        bare("GET", "/api/v1/admin/assistant", Some(token.as_str())),
    )
    .await;
    assert_eq!(settings.status, StatusCode::OK, "{}", settings.text());
    assert_eq!(settings.json()["available"], false);
    assert_eq!(settings.json()["reason"], "not_configured");
    assert_eq!(settings.json()["effort"], "low");
    assert_eq!(settings.json()["model"], "");
    assert_eq!(settings.json()["input_tokens_today"], 0);
    assert_eq!(settings.json()["output_tokens_today"], 0);
    assert_eq!(settings.json()["limits"]["max_tokens"], 16_000);
    assert_eq!(settings.json()["limits"]["messages_per_hour"], 40);
    assert_eq!(settings.json()["limits"]["max_turns"], 30);
    assert_eq!(settings.json()["limits"]["max_tool_iterations"], 4);
    assert_eq!(settings.json()["limits"]["daily_token_budget"], 2_000_000);
    assert_eq!(settings.json()["limits"]["custom_origins"], json!([]));

    let id = meta_connection(&app, &token).await;
    let no_model = save(
        &app,
        &token,
        json!({ "connection_id": id, "model": "", "effort": "low", "allow_training": false }),
    )
    .await;
    assert_eq!(
        no_model.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a connection needs a model"
    );
    assert!(no_model.json()["error"]["fields"]["model"].is_string());

    let chosen = save(
        &app,
        &token,
        json!({ "connection_id": id, "model": "muse-ember-1.0", "effort": "low", "allow_training": false }),
    )
    .await;
    assert_eq!(chosen.status, StatusCode::OK, "{}", chosen.text());
    assert_eq!(
        chosen.json()["available"],
        true,
        "the key is readable and the budget is not spent"
    );
    assert_eq!(chosen.json()["reason"], json!(null));
    assert_eq!(chosen.json()["connection_label"], "Meta main");
    assert_eq!(chosen.json()["provider"], "meta");
    assert_eq!(chosen.json()["trains_on_content"], false);
}

#[sqlx::test(migrations = "./migrations")]
async fn the_daily_budget_turns_the_assistant_off_or_spends_it(pool: PgPool) {
    let token = admin_token(&pool).await;
    let setup = app(pool.clone());
    let id = meta_connection(&setup, &token).await;
    save(
        &setup,
        &token,
        json!({ "connection_id": id, "model": "muse-ember-1.0", "effort": "low", "allow_training": false }),
    )
    .await;

    let off = app_with(
        pool.clone(),
        &[("TASKEL_ASSISTANT_DAILY_TOKEN_BUDGET", "0")],
    );
    let settings = send(
        off,
        bare("GET", "/api/v1/admin/assistant", Some(token.as_str())),
    )
    .await;
    assert_eq!(
        settings.json()["reason"],
        "budget_off",
        "0 turns the assistant off"
    );

    sqlx::query("INSERT INTO assistant_usage (day, input_tokens, output_tokens) VALUES ($1, 1500000, 500000)")
        .bind(Utc::now().date_naive())
        .execute(&pool)
        .await
        .expect("the usage of today is written");
    let spent = app_with(
        pool.clone(),
        &[("TASKEL_ASSISTANT_DAILY_TOKEN_BUDGET", "2000000")],
    );
    let settings = send(
        spent.clone(),
        bare("GET", "/api/v1/admin/assistant", Some(token.as_str())),
    )
    .await;
    assert_eq!(settings.json()["reason"], "budget_spent");
    assert_eq!(settings.json()["input_tokens_today"], 1_500_000);
    assert_eq!(settings.json()["output_tokens_today"], 500_000);
    assert_eq!(settings.json()["limits"]["daily_token_budget"], 2_000_000);

    let more = app_with(pool, &[("TASKEL_ASSISTANT_DAILY_TOKEN_BUDGET", "2000001")]);
    let settings = send(
        more,
        bare("GET", "/api/v1/admin/assistant", Some(token.as_str())),
    )
    .await;
    assert_eq!(
        settings.json()["available"],
        true,
        "one token more and the assistant answers"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_training_model_needs_the_switch_and_the_effort_must_fit_the_provider(pool: PgPool) {
    let token = admin_token(&pool).await;
    let app = app(pool.clone());
    let id = meta_connection(&app, &token).await;

    let refused = save(
        &app,
        &token,
        json!({ "connection_id": id, "model": "muse-spark-1.3-contributor", "effort": "low", "allow_training": false }),
    )
    .await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(refused.json()["error"]["fields"]["allow_training"].is_string());

    let max_on_meta = save(
        &app,
        &token,
        json!({ "connection_id": id, "model": "muse-ember-1.0", "effort": "max", "allow_training": false }),
    )
    .await;
    assert_eq!(max_on_meta.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(max_on_meta.json()["error"]["fields"]["effort"].is_string());

    let allowed = save(
        &app,
        &token,
        json!({ "connection_id": id, "model": "muse-spark-1.3-contributor", "effort": "xhigh", "allow_training": true }),
    )
    .await;
    assert_eq!(allowed.status, StatusCode::OK, "{}", allowed.text());
    assert_eq!(allowed.json()["trains_on_content"], true);
    assert_eq!(allowed.json()["allow_training"], true);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_gemini_model_needs_the_switch_and_takes_low_medium_or_high(pool: PgPool) {
    let token = admin_token(&pool).await;
    let app = app(pool.clone());
    let created = send(
        app.clone(),
        common::json(
            "POST",
            "/api/v1/admin/model-connections",
            Some(token.as_str()),
            &json!({ "label": "Gemini free tier", "provider": "gemini", "api_key": KEY }),
        ),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.text());
    assert_eq!(created.json()["provider"], "gemini");
    let id = created.json()["id"].as_str().expect("the id").to_owned();

    // On the free tier Google uses what it receives to improve its products: every Gemini model needs the switch.
    let refused = save(
        &app,
        &token,
        json!({ "connection_id": id, "model": "gemini-3.8-flash", "effort": "low", "allow_training": false }),
    )
    .await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(refused.json()["error"]["fields"]["allow_training"].is_string());

    for effort in ["xhigh", "max"] {
        let too_high = save(
            &app,
            &token,
            json!({ "connection_id": id, "model": "gemini-3.8-flash", "effort": effort, "allow_training": true }),
        )
        .await;
        assert_eq!(
            too_high.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{effort}"
        );
        assert_eq!(
            too_high.json()["error"]["fields"]["effort"],
            "This provider does not accept that effort. Choose low, medium or high.",
            "{effort}"
        );
    }

    let allowed = save(
        &app,
        &token,
        json!({ "connection_id": id, "model": "gemini-3.8-flash", "effort": "high", "allow_training": true }),
    )
    .await;
    assert_eq!(allowed.status, StatusCode::OK, "{}", allowed.text());
    assert_eq!(allowed.json()["provider"], "gemini");
    assert_eq!(allowed.json()["trains_on_content"], true);
    assert_eq!(allowed.json()["available"], true);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_stored_address_the_operator_no_longer_lists_turns_the_assistant_off(pool: PgPool) {
    let token = admin_token(&pool).await;
    // While the operator lists the origin, the connection carries it and the assistant uses it.
    let listed = app_with(
        pool.clone(),
        &[(
            "TASKEL_ASSISTANT_CUSTOM_ORIGINS",
            "https://models.example.com",
        )],
    );
    let created = send(
        listed.clone(),
        common::json(
            "POST",
            "/api/v1/admin/model-connections",
            Some(token.as_str()),
            &json!({ "label": "Own address", "provider": "meta", "api_key": KEY, "base_url": "https://models.example.com" }),
        ),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.text());
    let id = created.json()["id"].as_str().expect("the id").to_owned();
    let chosen = save(
        &listed,
        &token,
        json!({ "connection_id": id, "model": "muse-ember-1.0", "effort": "low", "allow_training": false }),
    )
    .await;
    assert_eq!(chosen.json()["available"], true, "{}", chosen.text());

    // The operator takes the origin off the list and restarts the server: the assistant is off, for the panel and for the meta
    // answer, and no call goes to the address.
    let unlisted = app(pool.clone());
    let settings = send(
        unlisted.clone(),
        bare("GET", "/api/v1/admin/assistant", Some(token.as_str())),
    )
    .await;
    assert_eq!(settings.json()["available"], false);
    assert_eq!(settings.json()["reason"], "address_refused");
    assert_eq!(
        send(unlisted, bare("GET", "/api/v1/meta", None))
            .await
            .json()["assistant_enabled"],
        json!(false)
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_change_of_the_settings_is_recorded_with_its_old_and_new_values(pool: PgPool) {
    let token = admin_token(&pool).await;
    let app = app(pool.clone());
    let id = meta_connection(&app, &token).await;
    save(
        &app,
        &token,
        json!({ "connection_id": id, "model": "muse-ember-1.0", "effort": "low", "allow_training": false }),
    )
    .await;

    let activity = send(
        app,
        bare(
            "GET",
            "/api/v1/activity?entity_type=assistant",
            Some(token.as_str()),
        ),
    )
    .await;
    assert_eq!(activity.status, StatusCode::OK);
    let entry = &activity.json()["items"][0];
    assert_eq!(entry["action"], "assistant.updated");
    assert_eq!(entry["data"]["changes"]["model"]["old"], "");
    assert_eq!(entry["data"]["changes"]["model"]["new"], "muse-ember-1.0");
    assert_eq!(
        entry["data"]["changes"]["connection_id"]["new"],
        id.as_str()
    );
    assert!(
        entry["data"]["changes"].get("effort").is_none(),
        "an unchanged value is not recorded"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_settings_check_their_body(pool: PgPool) {
    let token = admin_token(&pool).await;
    let app = app(pool.clone());

    let without_connection = save(
        &app,
        &token,
        json!({ "model": "muse-ember-1.0", "effort": "low", "allow_training": false }),
    )
    .await;
    assert_eq!(without_connection.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        without_connection.json()["error"]["fields"]["connection_id"].is_string(),
        "an absent connection_id is refused: a missing field must not switch the assistant off"
    );

    let unknown = save(
        &app,
        &token,
        json!({ "connection_id": null, "model": "", "effort": "low", "allow_training": false, "temperature": 1 }),
    )
    .await;
    assert_eq!(unknown.status, StatusCode::UNPROCESSABLE_ENTITY);

    let missing_connection = save(
        &app,
        &token,
        json!({ "connection_id": uuid::Uuid::now_v7(), "model": "muse-ember-1.0", "effort": "low", "allow_training": false }),
    )
    .await;
    assert_eq!(missing_connection.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(missing_connection.json()["error"]["fields"]["connection_id"].is_string());
}

#[sqlx::test(migrations = "./migrations")]
async fn a_change_of_model_reaches_the_next_session_and_not_an_open_one(pool: PgPool) {
    let token = admin_token(&pool).await;
    let app = app(pool.clone());
    let id = meta_connection(&app, &token).await;
    save(
        &app,
        &token,
        json!({ "connection_id": id, "model": "muse-ember-1.0", "effort": "low", "allow_training": false }),
    )
    .await;

    let client = seed::client(&pool, "Acme", "acme").await;
    tickets::set_ai_consent(&pool, client, true).await;
    let ana = seed::client_user(
        &pool,
        client,
        "ana@acme.example.test",
        UserRole::ClientAdmin,
    )
    .await;
    let ana_token = seed::session_for(&pool, ana).await;
    let actor = seed::actor(&pool, &ana_token).await;
    let state = AppState::new(pool.clone(), config_with(&[]));
    let now = Utc::now();

    let first = assistant::open_session(
        &pool,
        state.assistant_context(),
        &actor,
        AssistantDraft::default(),
        now,
    )
    .await
    .expect("the first session opens")
    .id;
    let changed = save(
        &app,
        &token,
        json!({ "connection_id": id, "model": "muse-spark-1.2", "effort": "low", "allow_training": false }),
    )
    .await;
    assert_eq!(changed.status, StatusCode::OK);
    let second = assistant::open_session(
        &pool,
        state.assistant_context(),
        &actor,
        AssistantDraft::default(),
        now,
    )
    .await
    .expect("the second session opens")
    .id;

    assert_eq!(
        model_of(&pool, first).await,
        "muse-ember-1.0",
        "an open session keeps its model"
    );
    assert_eq!(
        model_of(&pool, second).await,
        "muse-spark-1.2",
        "the next session takes the new one"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_session_needs_consent_and_an_available_assistant(pool: PgPool) {
    let state = AppState::new(pool.clone(), config_with(&[]));
    let client = seed::client(&pool, "Globex", "globex").await;
    let ana = seed::client_user(
        &pool,
        client,
        "ana@globex.example.test",
        UserRole::ClientAdmin,
    )
    .await;
    let ana_token = seed::session_for(&pool, ana).await;
    let actor = seed::actor(&pool, &ana_token).await;
    let now = Utc::now();

    let no_consent = assistant::open_session(
        &pool,
        state.assistant_context(),
        &actor,
        AssistantDraft::default(),
        now,
    )
    .await;
    assert!(
        matches!(no_consent, Err(AppError::Forbidden)),
        "a client without AI consent is forbidden"
    );

    tickets::set_ai_consent(&pool, client, true).await;
    let not_available = assistant::open_session(
        &pool,
        state.assistant_context(),
        &actor,
        AssistantDraft::default(),
        now,
    )
    .await;
    assert!(
        matches!(not_available, Err(AppError::Conflict(_))),
        "with consent but no configured assistant the session is refused as a conflict"
    );

    let admin = admin_token(&pool).await;
    let staff_actor = seed::actor(&pool, &admin).await;
    let staff = assistant::open_session(
        &pool,
        state.assistant_context(),
        &staff_actor,
        AssistantDraft::default(),
        now,
    )
    .await;
    assert!(
        matches!(staff, Err(AppError::Forbidden)),
        "staff do not use the assistant"
    );
}
