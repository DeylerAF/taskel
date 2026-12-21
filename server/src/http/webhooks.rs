//! The `/admin/webhooks` endpoints (docs/webhooks.md): administrators with a session, through `domain::webhooks`. Each handler
//! reads its input and calls the domain, which decides what the caller may do.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
};
use chrono::Utc;

use crate::{
    AppState,
    actor::Actor,
    domain::webhooks::{
        self, CreateWebhook, UpdateWebhook, WebhookDeliveryDto, WebhookDeliveryList, WebhookDto,
        WebhookList,
    },
    error::AppError,
    http::{
        NO_STORE,
        extract::{ApiJson, ApiQuery, PageQuery, resource_id},
    },
};

/// `GET /admin/webhooks`.
pub async fn list(
    State(state): State<AppState>,
    actor: Actor,
    ApiQuery(query): ApiQuery<PageQuery>,
) -> Result<Json<WebhookList>, AppError> {
    let page = query.page()?;
    Ok(Json(webhooks::list(&state.db, &actor, page).await?))
}

/// `POST /admin/webhooks`. Answers 201 with the webhook and its secret, which no other answer holds.
pub async fn create(
    State(state): State<AppState>,
    actor: Actor,
    ApiJson(body): ApiJson<CreateWebhook>,
) -> Result<impl IntoResponse, AppError> {
    let created = webhooks::create(
        &state.db,
        state.cipher.as_deref(),
        &state.config.webhook_private_origins,
        &actor,
        body,
        Utc::now(),
    )
    .await?;
    Ok((StatusCode::CREATED, NO_STORE, Json(created)))
}

/// `PATCH /admin/webhooks/{id}`.
pub async fn update(
    State(state): State<AppState>,
    actor: Actor,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<UpdateWebhook>,
) -> Result<Json<WebhookDto>, AppError> {
    let origins = &state.config.webhook_private_origins;
    Ok(Json(
        webhooks::update(
            &state.db,
            origins,
            &actor,
            resource_id(&id)?,
            body,
            Utc::now(),
        )
        .await?,
    ))
}

/// `DELETE /admin/webhooks/{id}`. Answers 204.
pub async fn remove(
    State(state): State<AppState>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    webhooks::remove(&state.db, &actor, resource_id(&id)?, Utc::now()).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /admin/webhooks/{id}/deliveries`.
pub async fn deliveries(
    State(state): State<AppState>,
    actor: Actor,
    Path(id): Path<String>,
    ApiQuery(query): ApiQuery<PageQuery>,
) -> Result<Json<WebhookDeliveryList>, AppError> {
    let page = query.page()?;
    Ok(Json(
        webhooks::deliveries(&state.db, &actor, resource_id(&id)?, page).await?,
    ))
}

/// `POST /admin/webhooks/{id}/deliveries/{delivery}/resend`.
pub async fn resend(
    State(state): State<AppState>,
    actor: Actor,
    Path((id, delivery)): Path<(String, String)>,
) -> Result<Json<WebhookDeliveryDto>, AppError> {
    Ok(Json(
        webhooks::resend(
            &state.db,
            &actor,
            resource_id(&id)?,
            resource_id(&delivery)?,
            Utc::now(),
        )
        .await?,
    ))
}
