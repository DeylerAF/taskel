//! The ticket assistant's settings and their availability (milestone M6-S, docs/milestones/M6-assistant.md, "Model connections and
//! the administration panel" and "Rules of the assistant"). This part holds the settings that the panel saves, the reason the
//! assistant is off, and the opening of a session, whose provider, model and connection are fixed when it opens. The exchange
//! with the model and the session endpoints follow in M6-A, in this module.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{PgConnection, PgPool};
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    actor::Actor,
    config::AssistantLimits,
    domain::{
        activity::{self, Changes, Entry},
        assistant_draft::{self, AssistantDraft},
        assistant_exchange::MAX_MESSAGE_CHARS,
        assistant_session::{self, AssistantSessionDto},
        common::{Clearable, UserKind},
        model_connections::{
            self, ConnectionRow, Context, ModelProvider, address_listed, effective_base,
        },
        validation,
    },
    error::AppError,
    secrets::ApiKey,
};

/// The effort the model spends (`output_config.effort`, or `reasoning_effort` for Gemini). The Meta profile takes the first four
/// levels, the Anthropic profile all five, the Gemini profile the first three (milestone M6, Providers).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum Effort {
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

impl Effort {
    /// True when `provider` accepts this effort. Meta's documentation lists `low`, `medium`, `high` and `xhigh`; Gemini's
    /// `reasoning_effort` takes `low`, `medium` and `high`.
    pub fn accepted_by(self, provider: ModelProvider) -> bool {
        match provider {
            ModelProvider::Anthropic => true,
            ModelProvider::Meta => self != Self::Max,
            ModelProvider::Gemini => matches!(self, Self::Low | Self::Medium | Self::High),
        }
    }

    /// The highest effort `provider` accepts: what an exchange uses when the settings name one above it.
    pub const fn highest_for(provider: ModelProvider) -> Self {
        match provider {
            ModelProvider::Anthropic => Self::Max,
            ModelProvider::Meta => Self::Xhigh,
            ModelProvider::Gemini => Self::High,
        }
    }

    /// This effort when `provider` accepts it, and otherwise the highest it accepts.
    pub fn for_provider(self, provider: ModelProvider) -> Self {
        if self.accepted_by(provider) {
            self
        } else {
            Self::highest_for(provider)
        }
    }

    /// The sentence of a refused effort: the efforts `provider` accepts.
    fn refusal(provider: ModelProvider) -> &'static str {
        match provider {
            ModelProvider::Gemini => {
                "This provider does not accept that effort. Choose low, medium or high."
            }
            ModelProvider::Meta | ModelProvider::Anthropic => {
                "This provider does not accept the effort max. Choose low, medium, high or xhigh."
            }
        }
    }
}

/// Why the assistant is off, as the panel shows it. A client asks `GET /assistant/status` instead (M6-A).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum OffReason {
    /// No connection is chosen.
    NotConfigured,
    /// A connection is chosen, but no model is.
    ModelMissing,
    /// The master key cannot open the chosen connection's key: the administrator replaces it.
    KeyUnreadable,
    /// The chosen connection carries an address that the operator no longer lists (`TASKEL_ASSISTANT_CUSTOM_ORIGINS`). No call goes to
    /// it, so the assistant is off until the connection is changed or the operator lists the address again (milestone M6, security
    /// review).
    AddressRefused,
    /// The daily budget is `0`, which turns the assistant off.
    BudgetOff,
    /// The tokens of today reached the daily budget; the assistant is back tomorrow (UTC).
    BudgetSpent,
}

/// The facts that decide whether the assistant can answer. [`off_reason`] reads them in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Availability {
    pub has_connection: bool,
    pub has_model: bool,
    pub key_readable: bool,
    /// Whether the chosen connection's address is one the operator lists, or the connection has none of its own.
    pub address_listed: bool,
    pub budget: u64,
    pub tokens_today: i64,
}

/// The reason the assistant is off, or `None` when it can answer. The order is the order of the panel's explanation: a missing
/// choice before a broken key, and a switched-off budget before a spent one.
pub fn off_reason(state: Availability) -> Option<OffReason> {
    if !state.has_connection {
        Some(OffReason::NotConfigured)
    } else if !state.has_model {
        Some(OffReason::ModelMissing)
    } else if !state.key_readable {
        Some(OffReason::KeyUnreadable)
    } else if !state.address_listed {
        Some(OffReason::AddressRefused)
    } else if state.budget == 0 {
        Some(OffReason::BudgetOff)
    } else if u64::try_from(state.tokens_today.max(0)).unwrap_or(u64::MAX) >= state.budget {
        Some(OffReason::BudgetSpent)
    } else {
        None
    }
}

/// The operator's limits as the administration panel shows them (read-only).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AssistantLimitsDto {
    /// The origins that a connection's own address may be (`TASKEL_ASSISTANT_CUSTOM_ORIGINS`). Empty: no connection carries one.
    pub custom_origins: Vec<String>,
    pub max_tokens: i64,
    pub messages_per_hour: i64,
    pub max_turns: i64,
    pub max_tool_iterations: i64,
    pub daily_token_budget: i64,
    /// Tokens one conversation may spend (`TASKEL_ASSISTANT_SESSION_TOKENS`).
    pub session_tokens: i64,
    /// Tokens one user may spend in a UTC day, the running calls included (`TASKEL_ASSISTANT_USER_DAILY_TOKENS`).
    pub user_daily_tokens: i64,
}

/// The assistant's settings and whether it is on, as `GET /admin/assistant` answers them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AssistantSettingsDto {
    pub connection_id: Option<Uuid>,
    pub connection_label: Option<String>,
    pub provider: Option<ModelProvider>,
    /// The model ID. Empty when none is chosen.
    pub model: String,
    pub effort: Effort,
    pub allow_training: bool,
    /// True when the chosen model trains on the content it receives (a Meta `-contributor` model, or any Gemini model).
    pub trains_on_content: bool,
    pub available: bool,
    pub reason: Option<OffReason>,
    pub input_tokens_today: i64,
    pub output_tokens_today: i64,
    pub limits: AssistantLimitsDto,
    pub updated_at: DateTime<Utc>,
}

/// Body of `PUT /admin/assistant`. Every field is required. `connection_id: null` switches the assistant off.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct UpdateAssistantSettings {
    #[serde(default)]
    #[ts(type = "string | null")]
    pub connection_id: Clearable<Uuid>,
    pub model: String,
    pub effort: Effort,
    pub allow_training: bool,
}

/// Why a client cannot use the assistant, as `GET /assistant/status` says it. A switch of the operator or a choice of the panel that is
/// not in place (no connection, no model, an unreadable key, or the daily budget switched off) reads as `not_configured`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum AssistantStatusReason {
    NotConfigured,
    NoConsent,
    /// The day's budget of the whole server is spent (its reservations included).
    BudgetSpent,
    /// The caller's share of today is spent (`TASKEL_ASSISTANT_USER_DAILY_TOKENS`, milestone M5-0S, item 6). The server's day is not.
    UserBudgetSpent,
}

/// The assistant as one client user sees it (`GET /assistant/status`): whether it is available to the caller, and when it is not,
/// why. The provider and the training mark are given only when the assistant is available, and the limits the client has to know.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AssistantStatusDto {
    pub available: bool,
    pub reason: Option<AssistantStatusReason>,
    pub provider: Option<ModelProvider>,
    pub trains_on_content: bool,
    pub max_turns: i64,
    pub messages_per_hour: i64,
    pub message_max_chars: i64,
}

/// Body of `POST /assistant/sessions`: the draft as the form holds it now, which the session starts from.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct OpenAssistantSession {
    pub draft: AssistantDraft,
}

/// The settings row, as it is stored.
#[derive(sqlx::FromRow)]
struct SettingsRow {
    connection_id: Option<Uuid>,
    model: String,
    effort: Effort,
    allow_training: bool,
    updated_at: DateTime<Utc>,
}

/// Reads the settings row and the chosen connection. `lock` takes the row for a change.
async fn read_settings(
    conn: &mut PgConnection,
    lock: bool,
) -> Result<(SettingsRow, Option<ConnectionRow>), AppError> {
    let sql = if lock {
        "SELECT connection_id, model, effort, allow_training, updated_at FROM assistant_settings WHERE id = 1 FOR UPDATE"
    } else {
        "SELECT connection_id, model, effort, allow_training, updated_at FROM assistant_settings WHERE id = 1"
    };
    let row = sqlx::query_as::<_, SettingsRow>(sql)
        .fetch_one(&mut *conn)
        .await?;
    let connection = match row.connection_id {
        Some(id) => model_connections::load(&mut *conn, id).await?,
        None => None,
    };
    Ok((row, connection))
}

/// The tokens the server spent on the assistant today (UTC): input, output, and the reservations of the calls that run now. The
/// reservations count as spent, because the budget must hold while they run (milestone M5-0S, item 6).
async fn tokens_today(
    conn: &mut PgConnection,
    now: DateTime<Utc>,
) -> Result<(i64, i64, i64), AppError> {
    let row: Option<(i64, i64, i64)> = sqlx::query_as(
        "SELECT input_tokens, output_tokens, reserved_tokens FROM assistant_usage WHERE day = $1",
    )
    .bind(now.date_naive())
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row.unwrap_or((0, 0, 0)))
}

/// Whether the user's share of today is spent: the tokens the user spent today and the reservations of the user's running calls reach
/// the operator's share (`TASKEL_ASSISTANT_USER_DAILY_TOKENS`, milestone M5-0S, item 6). The day's budget is checked before it.
async fn user_share_spent(
    conn: &mut PgConnection,
    user_id: Uuid,
    now: DateTime<Utc>,
    share: u64,
) -> Result<bool, AppError> {
    let spent: Option<i64> = sqlx::query_scalar(
        "SELECT input_tokens + output_tokens + reserved_tokens FROM assistant_user_usage WHERE user_id = $1 AND day = $2",
    )
    .bind(user_id)
    .bind(now.date_naive())
    .fetch_optional(&mut *conn)
    .await?;
    Ok(spent.is_some_and(|spent| u64::try_from(spent.max(0)).unwrap_or(u64::MAX) >= share))
}

/// The availability facts of a settings row and its connection. `tokens` are the day's (input, output, reserved) tokens.
fn availability(
    settings: &SettingsRow,
    connection: Option<&ConnectionRow>,
    ctx: Context<'_>,
    tokens: (i64, i64, i64),
) -> Option<OffReason> {
    off_reason(Availability {
        has_connection: connection.is_some(),
        has_model: !settings.model.is_empty(),
        key_readable: connection.is_some_and(|connection| connection.api_key(ctx.cipher).is_some()),
        address_listed: connection
            .is_none_or(|connection| address_listed(ctx.limits, connection.base_url())),
        budget: ctx.limits.daily_token_budget,
        tokens_today: spent_of(tokens),
    })
}

/// The tokens of one day that count against the budget: input, output and the reservations together.
fn spent_of(tokens: (i64, i64, i64)) -> i64 {
    tokens.0.saturating_add(tokens.1).saturating_add(tokens.2)
}

fn limits_dto(limits: &AssistantLimits) -> AssistantLimitsDto {
    AssistantLimitsDto {
        custom_origins: limits.custom_origins.clone(),
        max_tokens: i64::from(limits.max_tokens),
        messages_per_hour: i64::from(limits.messages_per_hour),
        max_turns: i64::from(limits.max_turns),
        max_tool_iterations: i64::from(limits.max_tool_iterations),
        daily_token_budget: i64::try_from(limits.daily_token_budget).unwrap_or(i64::MAX),
        session_tokens: i64::try_from(limits.session_tokens).unwrap_or(i64::MAX),
        user_daily_tokens: i64::try_from(limits.user_daily_tokens).unwrap_or(i64::MAX),
    }
}

/// The settings as the panel shows them, read now.
async fn settings_dto(
    db: &PgPool,
    ctx: Context<'_>,
    now: DateTime<Utc>,
) -> Result<AssistantSettingsDto, AppError> {
    let mut conn = db.acquire().await?;
    let (settings, connection) = read_settings(&mut conn, false).await?;
    let tokens = tokens_today(&mut conn, now).await?;
    let reason = availability(&settings, connection.as_ref(), ctx, tokens);
    let provider = connection.as_ref().map(|connection| connection.provider);
    Ok(AssistantSettingsDto {
        connection_id: settings.connection_id,
        connection_label: connection
            .as_ref()
            .map(|connection| connection.label.clone()),
        provider,
        trains_on_content: provider
            .is_some_and(|provider| provider.trains_on_content(&settings.model)),
        model: settings.model,
        effort: settings.effort,
        allow_training: settings.allow_training,
        available: reason.is_none(),
        reason,
        input_tokens_today: tokens.0,
        output_tokens_today: tokens.1,
        limits: limits_dto(ctx.limits),
        updated_at: settings.updated_at,
    })
}

/// `GET /admin/assistant`: the settings, whether the assistant is on and why not, today's tokens and the operator's limits.
/// Administrators with a session only.
pub async fn read(
    db: &PgPool,
    ctx: Context<'_>,
    actor: &Actor,
    now: DateTime<Utc>,
) -> Result<AssistantSettingsDto, AppError> {
    actor.require_admin_session()?;
    settings_dto(db, ctx, now).await
}

/// `PUT /admin/assistant`: saves the connection, the model, the effort and the training switch, and answers the settings as they
/// now are. A model that trains on the content needs the switch (`validation` on `allow_training`). An effort that the chosen
/// provider does not accept is `validation` on `effort`. A change is recorded with its old and new values. A session that is
/// open keeps the provider and model it started with (see [`open_session`]).
pub async fn replace(
    db: &PgPool,
    ctx: Context<'_>,
    actor: &Actor,
    input: UpdateAssistantSettings,
    now: DateTime<Utc>,
) -> Result<AssistantSettingsDto, AppError> {
    actor.require_admin_session()?;
    let connection_id = match input.connection_id {
        Clearable::Keep => {
            return Err(AppError::field(
                "connection_id",
                "Send the id of a connection, or null to switch the assistant off.",
            ));
        }
        Clearable::Clear => None,
        Clearable::Set(id) => Some(id),
    };
    let model = match input.model.trim() {
        "" => String::new(),
        raw => validation::model_id(raw)?,
    };
    if connection_id.is_some() && model.is_empty() {
        return Err(AppError::field("model", "Choose a model."));
    }

    let mut tx = db.begin().await?;
    let provider = match connection_id {
        Some(id) => Some(
            sqlx::query_scalar::<_, ModelProvider>(
                "SELECT provider FROM model_connections WHERE id = $1",
            )
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| AppError::field("connection_id", "Choose a connection that exists."))?,
        ),
        None => None,
    };
    if let Some(provider) = provider
        && !input.effort.accepted_by(provider)
    {
        return Err(AppError::field("effort", Effort::refusal(provider)));
    }
    let trains = provider
        .unwrap_or(ModelProvider::Meta)
        .trains_on_content(&model);
    if trains && !input.allow_training {
        return Err(AppError::field(
            "allow_training",
            "This model trains on the content it receives. Turn on the switch that allows such models, or choose another model.",
        ));
    }

    let (current, _) = read_settings(&mut tx, true).await?;
    let mut changes = Changes::default();
    if current.connection_id != connection_id {
        changes.record(
            "connection_id",
            json!(current.connection_id),
            json!(connection_id),
        );
    }
    if current.model != model {
        changes.record("model", json!(current.model), json!(model));
    }
    if current.effort != input.effort {
        changes.record("effort", json!(current.effort), json!(input.effort));
    }
    if current.allow_training != input.allow_training {
        changes.record(
            "allow_training",
            json!(current.allow_training),
            json!(input.allow_training),
        );
    }
    if !changes.is_empty() {
        sqlx::query(
            "UPDATE assistant_settings SET connection_id = $1, model = $2, effort = $3, allow_training = $4, \
             updated_by = $5, updated_at = $6 WHERE id = 1",
        )
        .bind(connection_id)
        .bind(&model)
        .bind(input.effort)
        .bind(input.allow_training)
        .bind(actor.user_id)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|err| match err.as_database_error() {
            // The connection was removed after it was checked above.
            Some(database) if database.is_foreign_key_violation() => {
                AppError::field("connection_id", "Choose a connection that exists.")
            }
            _ => AppError::from(err),
        })?;
        activity::record(
            &mut tx,
            Entry {
                actor_id: Some(actor.user_id),
                via: actor.via,
                client_label: actor.client_label.as_deref(),
                entity_type: "assistant",
                entity_id: None,
                action: "assistant.updated",
                data: changes.into_data(),
            },
            now,
        )
        .await?;
    }
    tx.commit().await?;
    settings_dto(db, ctx, now).await
}

/// Whether the assistant is configured on this server: a model is chosen, and the chosen connection has a key the master key can
/// open and an address the operator lists (or none of its own). The daily budget and the clients' consent are not part of it. The
/// meta endpoint reports it.
pub async fn configured(db: &PgPool, ctx: Context<'_>) -> Result<bool, AppError> {
    let mut conn = db.acquire().await?;
    let (settings, connection) = read_settings(&mut conn, false).await?;
    Ok(!settings.model.is_empty()
        && connection.is_some_and(|connection| {
            connection.api_key(ctx.cipher).is_some()
                && address_listed(ctx.limits, connection.base_url())
        }))
}

/// Whether the assistant's model trains on the content it receives: a chosen connection whose provider takes the model as a training
/// tier (milestone M6, Providers). Without a connection the assistant is off, so nothing is sent and nothing is trained on.
pub fn trains_on_content(connection: Option<ModelProvider>, model: &str) -> bool {
    connection.is_some_and(|provider| provider.trains_on_content(model))
}

/// Logs a warning at the start of the server while the active model trains on the content it receives (milestone M6, Providers).
/// Only the model's name is logged: no key and no message.
pub async fn warn_if_training(db: &PgPool) -> Result<(), AppError> {
    let mut conn = db.acquire().await?;
    let (settings, connection) = read_settings(&mut conn, false).await?;
    if trains_on_content(
        connection.as_ref().map(|connection| connection.provider),
        &settings.model,
    ) {
        tracing::warn!(
            model = %settings.model,
            "the assistant's model trains on the content it receives: its conversations may be used to train the provider's models"
        );
    }
    Ok(())
}

/// Opens an assistant session for the caller (milestone M6-S, "A change of model applies to new assistant sessions"; M6-A, the session
/// endpoint). Only a client user with a session of a client whose AI consent is on may open one, and the assistant must be available:
/// otherwise `forbidden` or `conflict`. The session fixes its provider, model and connection now, and starts from the draft that the
/// form holds, checked with the ticket rules.
pub async fn open_session(
    db: &PgPool,
    ctx: Context<'_>,
    actor: &Actor,
    draft: AssistantDraft,
    now: DateTime<Utc>,
) -> Result<AssistantSessionDto, AppError> {
    if actor.kind != UserKind::Client {
        return Err(AppError::Forbidden);
    }
    actor.require_session()?;
    let client_id = actor.client_id.ok_or(AppError::Forbidden)?;
    let consent: Option<bool> =
        sqlx::query_scalar("SELECT ai_enabled FROM clients WHERE id = $1 AND is_active")
            .bind(client_id)
            .fetch_optional(db)
            .await?;
    if consent != Some(true) {
        return Err(AppError::Forbidden);
    }

    let mut tx = db.begin().await?;
    let (settings, connection) = read_settings(&mut tx, true).await?;
    let tokens = tokens_today(&mut tx, now).await?;
    let connection = match availability(&settings, connection.as_ref(), ctx, tokens) {
        None => connection,
        Some(_) => {
            return Err(AppError::Conflict(
                "The assistant is not available.".to_owned(),
            ));
        }
    }
    .ok_or_else(|| AppError::Internal("an available assistant has a connection".to_owned()))?;
    let draft = assistant_draft::check(&mut tx, client_id, draft).await?;

    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO assistant_sessions (id, user_id, client_id, status, draft, connection_id, provider, model, language, \
         user_messages, input_tokens, output_tokens, created_at, updated_at) \
         VALUES ($1, $2, $3, 'open', $4, $5, $6, $7, $8, 0, 0, 0, $9, $9)",
    )
    .bind(id)
    .bind(actor.user_id)
    .bind(client_id)
    .bind(draft.to_json())
    .bind(connection.id)
    .bind(connection.provider)
    .bind(&settings.model)
    .bind(actor.locale)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    let mut conn = db.acquire().await?;
    let row = assistant_session::owned(&mut conn, actor.user_id, id, false).await?;
    assistant_session::dto(&mut conn, &row, i64::from(ctx.limits.max_turns), now).await
}

/// The connection an assistant session answers with: its provider, its address and its key. The session keeps the connection it
/// opened with, not the one the settings name now. The connection must still exist, have a key that the master key opens, carry an
/// address the operator still lists, and leave budget for a turn; otherwise the answer is `conflict`.
pub(crate) struct Answering {
    pub provider: ModelProvider,
    pub base: String,
    pub key: ApiKey,
}

/// Reads the connection of a session for one exchange (see [`Answering`]).
pub(crate) async fn answering(
    conn: &mut PgConnection,
    ctx: Context<'_>,
    connection_id: Option<Uuid>,
    now: DateTime<Utc>,
) -> Result<Answering, AppError> {
    // Switching the assistant off stops the conversations that are open as well: no assistant endpoint works while it is off
    // (milestone M6, Rules of the assistant). A switch to another connection leaves them on their own.
    let on: bool =
        sqlx::query_scalar("SELECT connection_id IS NOT NULL FROM assistant_settings WHERE id = 1")
            .fetch_one(&mut *conn)
            .await?;
    if !on {
        return Err(AppError::Conflict(
            "The assistant is not available right now.".to_owned(),
        ));
    }
    let connection = match connection_id {
        Some(id) => model_connections::load(conn, id).await?,
        None => None,
    };
    let tokens = tokens_today(conn, now).await?;
    let key = connection
        .as_ref()
        .and_then(|connection| connection.api_key(ctx.cipher));
    let reason = off_reason(Availability {
        has_connection: connection.is_some(),
        // A session has its model from the moment it opens.
        has_model: true,
        key_readable: key.is_some(),
        address_listed: connection
            .as_ref()
            .is_none_or(|connection| address_listed(ctx.limits, connection.base_url())),
        budget: ctx.limits.daily_token_budget,
        tokens_today: spent_of(tokens),
    });
    match (reason, connection, key) {
        (None, Some(connection), Some(key)) => {
            match effective_base(ctx.limits, connection.provider, connection.base_url()) {
                Some(base) => Ok(Answering {
                    provider: connection.provider,
                    base,
                    key,
                }),
                // An address the operator no longer lists is never called, and the key is never sent to it (milestone M6, security
                // review). The check of `off_reason` above has already refused it; this one holds even if the two ever diverge.
                None => Err(AppError::Conflict(
                    "The assistant is not available right now.".to_owned(),
                )),
            }
        }
        (Some(OffReason::BudgetOff | OffReason::BudgetSpent), _, _) => Err(AppError::Conflict(
            "The assistant is not available today.".to_owned(),
        )),
        _ => Err(AppError::Conflict(
            "The assistant is not available right now.".to_owned(),
        )),
    }
}

/// Whether a connection still exists and its key can be read. A conversation whose connection fails this takes no more messages
/// (milestone M6, security review).
pub(crate) async fn connection_readable(
    conn: &mut PgConnection,
    ctx: Context<'_>,
    connection_id: Uuid,
) -> Result<bool, AppError> {
    Ok(match model_connections::load(conn, connection_id).await? {
        Some(connection) => connection.api_key(ctx.cipher).is_some(),
        None => false,
    })
}

/// The effort the settings name now. An exchange takes it when it starts.
pub(crate) async fn current_effort(conn: &mut PgConnection) -> Result<Effort, AppError> {
    let effort: Effort = sqlx::query_scalar("SELECT effort FROM assistant_settings WHERE id = 1")
        .fetch_one(conn)
        .await?;
    Ok(effort)
}

/// `GET /assistant/status` for the caller. Staff hold no assistant, so they get `available: false` without a reason. A client without
/// AI consent gets `no_consent`, whatever the settings say. Otherwise the settings decide, as the panel shows them.
pub async fn client_status(
    db: &PgPool,
    ctx: Context<'_>,
    actor: &Actor,
    now: DateTime<Utc>,
) -> Result<AssistantStatusDto, AppError> {
    let mut status = AssistantStatusDto {
        available: false,
        reason: None,
        provider: None,
        trains_on_content: false,
        max_turns: i64::from(ctx.limits.max_turns),
        messages_per_hour: i64::from(ctx.limits.messages_per_hour),
        message_max_chars: i64::try_from(MAX_MESSAGE_CHARS).unwrap_or(i64::MAX),
    };
    let Some(client_id) = actor.client_id.filter(|_| actor.kind == UserKind::Client) else {
        return Ok(status);
    };
    let consent: Option<bool> =
        sqlx::query_scalar("SELECT ai_enabled FROM clients WHERE id = $1 AND is_active")
            .bind(client_id)
            .fetch_optional(db)
            .await?;
    if consent != Some(true) {
        status.reason = Some(AssistantStatusReason::NoConsent);
        return Ok(status);
    }
    let mut conn = db.acquire().await?;
    let (settings, connection) = read_settings(&mut conn, false).await?;
    let tokens = tokens_today(&mut conn, now).await?;
    match availability(&settings, connection.as_ref(), ctx, tokens) {
        None => {
            // The day is open to the server, so the caller's own share decides (milestone M5-0S, item 6).
            if user_share_spent(&mut conn, actor.user_id, now, ctx.limits.user_daily_tokens).await?
            {
                status.reason = Some(AssistantStatusReason::UserBudgetSpent);
            } else {
                let provider = connection.as_ref().map(|connection| connection.provider);
                status.available = true;
                status.provider = provider;
                status.trains_on_content = trains_on_content(provider, &settings.model);
            }
        }
        Some(OffReason::BudgetSpent) => {
            status.reason = Some(AssistantStatusReason::BudgetSpent);
        }
        Some(_) => status.reason = Some(AssistantStatusReason::NotConfigured),
    }
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(
        connection: bool,
        model: bool,
        readable: bool,
        budget: u64,
        tokens: i64,
    ) -> Availability {
        Availability {
            has_connection: connection,
            has_model: model,
            key_readable: readable,
            address_listed: true,
            budget,
            tokens_today: tokens,
        }
    }

    #[test]
    fn the_reasons_come_in_the_order_of_the_panel() {
        assert_eq!(
            off_reason(state(false, false, false, 1, 0)),
            Some(OffReason::NotConfigured)
        );
        assert_eq!(
            off_reason(state(true, false, true, 1, 0)),
            Some(OffReason::ModelMissing)
        );
        assert_eq!(
            off_reason(state(true, true, false, 1, 0)),
            Some(OffReason::KeyUnreadable)
        );
        assert_eq!(
            off_reason(Availability {
                address_listed: false,
                ..state(true, true, true, 1, 0)
            }),
            Some(OffReason::AddressRefused),
            "an address the operator no longer lists turns it off before the budget is read"
        );
        assert_eq!(
            off_reason(state(true, true, true, 0, 0)),
            Some(OffReason::BudgetOff),
            "a budget of 0 turns it off, before any spending"
        );
        assert_eq!(
            off_reason(state(true, true, true, 100, 100)),
            Some(OffReason::BudgetSpent)
        );
        assert_eq!(off_reason(state(true, true, true, 100, 99)), None);
    }

    #[test]
    fn only_claude_takes_the_effort_max() {
        assert!(Effort::Max.accepted_by(ModelProvider::Anthropic));
        assert!(!Effort::Max.accepted_by(ModelProvider::Meta));
        assert!(Effort::Xhigh.accepted_by(ModelProvider::Meta));
        assert!(!Effort::Max.accepted_by(ModelProvider::Gemini));
    }

    #[test]
    fn gemini_takes_low_medium_and_high_and_a_higher_effort_becomes_high() {
        for effort in [Effort::Low, Effort::Medium, Effort::High] {
            assert!(effort.accepted_by(ModelProvider::Gemini), "{effort:?}");
            assert_eq!(effort.for_provider(ModelProvider::Gemini), effort);
        }
        for effort in [Effort::Xhigh, Effort::Max] {
            assert!(!effort.accepted_by(ModelProvider::Gemini), "{effort:?}");
            assert_eq!(effort.for_provider(ModelProvider::Gemini), Effort::High);
        }
        assert_eq!(
            Effort::Max.for_provider(ModelProvider::Meta),
            Effort::Xhigh,
            "Meta keeps its rule"
        );
        assert_eq!(
            Effort::Max.for_provider(ModelProvider::Anthropic),
            Effort::Max
        );
    }

    #[test]
    fn the_limits_are_read_from_the_operator_configuration() {
        let dto = limits_dto(&AssistantLimits::default());
        assert_eq!(dto.max_tokens, 16_000);
        assert_eq!(dto.daily_token_budget, 2_000_000);
        assert!(
            dto.custom_origins.is_empty(),
            "no origin is listed by default"
        );
    }

    #[test]
    fn the_training_warning_is_for_a_training_model_of_a_chosen_connection() {
        assert!(trains_on_content(
            Some(ModelProvider::Meta),
            "muse-spark-1.3-contributor"
        ));
        assert!(!trains_on_content(
            Some(ModelProvider::Meta),
            "muse-spark-1.3"
        ));
        assert!(!trains_on_content(
            Some(ModelProvider::Anthropic),
            "claude-haiku-5-5"
        ));
        assert!(trains_on_content(
            Some(ModelProvider::Gemini),
            "gemini-3.8-flash"
        ));
        assert!(
            !trains_on_content(None, "muse-spark-1.3-contributor"),
            "without a connection the assistant is off"
        );
    }
}
