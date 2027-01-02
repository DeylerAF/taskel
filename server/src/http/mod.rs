//! HTTP adapters (SPEC section 3). Handlers stay thin: they call `domain` and turn the result into JSON.

pub mod activity;
pub mod agents;
pub mod assistant;
pub mod attachments;
pub mod auth;
pub mod clients;
pub mod extract;
pub mod health;
pub mod meta;
pub mod model_connections;
pub mod oauth;
pub mod portal;
pub mod profiles;
pub mod projects;
pub mod reports;
pub mod tasks;
pub mod tickets;
pub mod time;
pub mod users;
pub mod webhooks;

use axum::{
    Router,
    http::header,
    routing::{delete, get, patch, post},
};
use chrono::Utc;

use crate::{AppError, AppState, actor::Actor, domain::common::UserKind};

/// Headers of an answer that carries a credential (a session token, a personal token, an invitation link): it must not
/// be cached by the browser or by a proxy. A handler puts it in its answer, next to the status and the body.
pub const NO_STORE: [(header::HeaderName, &str); 1] = [(header::CACHE_CONTROL, "no-store")];

/// Counts one write of a client user against its limit (`AppState::client_writes`, milestone M3, security review), so that a
/// client cannot file, write or upload without bound. Staff are not limited here. A write over the limit answers
/// `rate_limited` with the seconds to wait, in `Retry-After`.
pub fn count_client_write(state: &AppState, actor: &Actor) -> Result<(), AppError> {
    if actor.kind != UserKind::Client {
        return Ok(());
    }
    state
        .client_writes
        .begin_attempt(&actor.user_id.to_string(), Utc::now())
        .map_err(|retry_after_secs| AppError::RateLimited { retry_after_secs })
}

/// Routes below `/api`, mounted there by `build_app`. Unknown paths below it answer with the JSON `not_found` error,
/// never with the static web app.
pub fn api_router() -> Router<AppState> {
    Router::new()
        .route("/v1/meta", get(meta::meta))
        .route("/v1/clients", get(clients::list).post(clients::create))
        .route(
            "/v1/clients/{id}",
            get(clients::read).patch(clients::update),
        )
        .route("/v1/projects", get(projects::list).post(projects::create))
        .route(
            "/v1/projects/{key}",
            get(projects::read).patch(projects::update),
        )
        .route("/v1/tasks", get(tasks::list).post(tasks::create))
        .route("/v1/tasks/{key}", get(tasks::read).patch(tasks::update))
        .route(
            "/v1/tasks/{key}/comments",
            get(tasks::comments).post(tasks::comment),
        )
        .route("/v1/tickets", get(tickets::list).post(tickets::create))
        .route(
            "/v1/tickets/{key}",
            get(tickets::read).patch(tickets::update),
        )
        .route("/v1/tickets/similar", get(tickets::similar))
        .route(
            "/v1/tickets/{key}/messages",
            get(tickets::messages).post(tickets::add_message),
        )
        .route(
            "/v1/tickets/{key}/messages/{id}",
            patch(tickets::edit_message).delete(tickets::discard_message),
        )
        .route(
            "/v1/tickets/{key}/messages/{id}/send",
            post(tickets::send_message),
        )
        .route(
            "/v1/tickets/{key}/solutions/{id}/answer",
            post(tickets::answer_solution),
        )
        .route(
            "/v1/tickets/{key}/solutions/{id}/release",
            post(tickets::authorize_release),
        )
        .route("/v1/tickets/{key}/read", post(tickets::mark_read))
        .route("/v1/tickets/{key}/tasks", post(tickets::create_task))
        .route("/v1/attachments/{id}", get(attachments::download))
        .route("/v1/portal/projects", get(portal::list))
        .route("/v1/portal/summary", get(portal::summary))
        .route("/v1/reports/summary", get(reports::summary))
        .route("/v1/reports/time", get(reports::time))
        .route("/v1/reports/time.csv", get(reports::time_csv))
        .route("/v1/reports/tasks", get(reports::tasks))
        .route("/v1/reports/tickets", get(reports::tickets))
        .route("/v1/timer", get(time::current))
        .route("/v1/timer/start", post(time::start))
        .route("/v1/timer/stop", post(time::stop))
        .route("/v1/time-entries", get(time::list).post(time::log))
        .route(
            "/v1/time-entries/{id}",
            patch(time::update).delete(time::delete),
        )
        .route("/v1/profiles", get(profiles::list).post(profiles::create))
        .route(
            "/v1/profiles/{id}",
            patch(profiles::update).delete(profiles::delete),
        )
        .route("/v1/users", get(users::list).post(users::create))
        .route("/v1/users/{id}", get(users::read).patch(users::update))
        .route("/v1/users/{id}/invite", post(users::invite))
        .route("/v1/activity", get(activity::list))
        .route(
            "/v1/admin/model-connections",
            get(model_connections::list).post(model_connections::create),
        )
        .route(
            "/v1/admin/model-connections/{id}",
            patch(model_connections::update).delete(model_connections::remove),
        )
        .route(
            "/v1/admin/model-connections/{id}/test",
            post(model_connections::test),
        )
        .route(
            "/v1/admin/assistant",
            get(assistant::read).put(assistant::replace),
        )
        .route("/v1/admin/agents", get(agents::list).post(agents::create))
        .route("/v1/admin/agents/{id}", patch(agents::update))
        .route(
            "/v1/admin/agents/{id}/token",
            post(agents::new_token).delete(agents::revoke_token),
        )
        .route(
            "/v1/admin/webhooks",
            get(webhooks::list).post(webhooks::create),
        )
        .route(
            "/v1/admin/webhooks/{id}",
            patch(webhooks::update).delete(webhooks::remove),
        )
        .route(
            "/v1/admin/webhooks/{id}/deliveries",
            get(webhooks::deliveries),
        )
        .route(
            "/v1/admin/webhooks/{id}/deliveries/{delivery}/resend",
            post(webhooks::resend),
        )
        .route("/v1/assistant/status", get(assistant::status))
        .route("/v1/assistant/sessions", post(assistant::start))
        .route("/v1/assistant/sessions/{id}", get(assistant::read_session))
        .route(
            "/v1/assistant/sessions/{id}/messages",
            post(assistant::message),
        )
        .route("/v1/oauth/requests/{id}", get(oauth::consent_request))
        .route("/v1/oauth/requests/{id}/approve", post(oauth::approve))
        .route("/v1/oauth/requests/{id}/deny", post(oauth::deny))
        .route("/v1/oauth/grants", get(oauth::grants))
        .route("/v1/oauth/grants/{id}", delete(oauth::disconnect))
        .route("/v1/auth/login", post(auth::login))
        .route("/v1/auth/logout", post(auth::logout))
        .route("/v1/auth/me", get(auth::me).patch(auth::update_me))
        .route("/v1/auth/password", post(auth::change_password))
        .route("/v1/auth/sessions", get(auth::list_sessions))
        .route("/v1/auth/sessions/{id}", delete(auth::revoke_session))
        .route(
            "/v1/auth/tokens",
            get(auth::list_tokens).post(auth::create_token),
        )
        .route("/v1/auth/tokens/{id}", delete(auth::revoke_token))
        .route("/v1/auth/invites/lookup", post(auth::lookup_invite))
        .route("/v1/auth/invites/accept", post(auth::accept_invite))
        .fallback(not_found)
}

/// Fallback for unknown paths when no web app is served: the JSON `not_found` error.
pub async fn not_found() -> AppError {
    AppError::NotFound
}
