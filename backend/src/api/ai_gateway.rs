//! AI gateway administration (Operations → Configuration → AI Providers)
//! and per-user AI privacy settings (Account).
//!
//! API keys are write-only: they are encrypted before storage and no
//! endpoint ever returns them (only whether a key is configured and where it
//! comes from). Usage endpoints show metadata only, never prompts.

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::FromRow;
use uuid::Uuid;

use crate::{
    ai::{crypto, gateway, providers},
    auth::{AdminUser, CurrentUser},
    errors::app_error::AppError,
    state::AppState,
};

fn db(e: sqlx::Error) -> AppError {
    AppError::internal(e)
}

/// Data-use summary shown wherever a provider can be chosen. Summaries of
/// the providers' published terms (checked December 2026). Always link the
/// source; terms change.
pub fn data_policy(id: &str) -> (&'static str, &'static str) {
    match id {
        providers::GEMINI => (
            "Free (unpaid) Gemini API use: Google may use prompts and responses to improve its products, and human reviewers may read them. \
             Paid use (a Cloud project with active billing): prompts and responses are not used to improve products; check the terms for how long they are logged for abuse monitoring. \
             Different rules apply in the EEA, Switzerland and the UK.",
            "https://ai.google.dev/gemini-api/terms",
        ),
        providers::OPENAI => (
            "API data is not used to train OpenAI models unless you opt in. Abuse-monitoring logs are kept for up to 30 days; zero data retention needs OpenAI's approval.",
            "https://developers.openai.com/api/docs/guides/your-data",
        ),
        _ => (
            "Anthropic's API data use and retention rules (including which models require 30-day retention) are on its API and data retention page.",
            "https://platform.claude.com/docs/en/manage-claude/api-and-data-retention",
        ),
    }
}

// ---------------------------------------------------------------------------
// Providers (admin)
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize, FromRow)]
struct ProviderStatusRow {
    id: String,
    last_test_at: Option<DateTime<Utc>>,
    last_test_ok: Option<bool>,
    last_error: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ProviderView {
    pub id: String,
    pub name: &'static str,
    pub enabled: bool,
    pub key_configured: bool,
    /// env | stored | none — the key itself is never returned.
    pub key_source: &'static str,
    pub key_error: Option<String>,
    pub default_model: Option<String>,
    pub models: Vec<String>,
    pub timeout_secs: i32,
    pub max_retries: i32,
    pub max_output_tokens: i32,
    pub requests_per_minute: i32,
    pub max_concurrency: i32,
    pub input_usd_per_mtok: f64,
    pub output_usd_per_mtok: f64,
    pub paid_tier: bool,
    pub data_policy: &'static str,
    pub data_policy_url: &'static str,
    pub last_test_at: Option<DateTime<Utc>>,
    pub last_test_ok: Option<bool>,
    pub last_error: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ProvidersResponse {
    pub online_enabled: bool,
    pub can_store_keys: bool,
    pub providers: Vec<ProviderView>,
    pub routes: Vec<gateway::RouteCfg>,
    pub tasks: &'static [&'static str],
    pub modes: &'static [&'static str],
    pub targets: &'static [&'static str],
}

async fn providers_response(state: &AppState) -> Result<ProvidersResponse, AppError> {
    gateway::refresh(&state.db).await.map_err(db)?;
    let status = sqlx::query_as::<_, ProviderStatusRow>("SELECT id, last_test_at, last_test_ok, last_error FROM ai_providers")
        .fetch_all(&state.db)
        .await
        .map_err(db)?;
    let providers = providers::IDS
        .iter()
        .filter_map(|id| gateway::provider(id))
        .map(|p| {
            let s = status.iter().find(|s| s.id == p.id);
            let (policy, url) = data_policy(&p.id);
            ProviderView {
                name: providers::display_name(&p.id),
                key_configured: p.has_key(),
                key_source: p.key_source,
                key_error: p.key_error.clone(),
                enabled: p.enabled,
                default_model: p.default_model.clone(),
                models: p.models.clone(),
                timeout_secs: p.timeout_secs,
                max_retries: p.max_retries,
                max_output_tokens: p.max_output_tokens,
                requests_per_minute: p.requests_per_minute,
                max_concurrency: p.max_concurrency,
                input_usd_per_mtok: p.input_usd_per_mtok,
                output_usd_per_mtok: p.output_usd_per_mtok,
                paid_tier: p.paid_tier,
                data_policy: policy,
                data_policy_url: url,
                last_test_at: s.and_then(|s| s.last_test_at),
                last_test_ok: s.and_then(|s| s.last_test_ok),
                last_error: s.and_then(|s| s.last_error.clone()),
                id: p.id,
            }
        })
        .collect();
    Ok(ProvidersResponse {
        online_enabled: gateway::online_enabled(),
        can_store_keys: crypto::available(),
        providers,
        routes: gateway::routes(),
        tasks: gateway::TASKS,
        modes: gateway::MODES,
        targets: gateway::TARGETS,
    })
}

/// `GET /api/v1/ai/providers`
pub async fn list_providers(State(state): State<AppState>, _admin: AdminUser) -> Result<Json<ProvidersResponse>, AppError> {
    Ok(Json(providers_response(&state).await?))
}

fn valid_model(m: &str) -> bool {
    !m.is_empty() && m.len() <= 120 && m.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | ':'))
}

#[derive(Debug, Deserialize)]
pub struct ProviderUpdate {
    pub enabled: bool,
    pub default_model: Option<String>,
    #[serde(default)]
    pub models: Vec<String>,
    pub timeout_secs: i32,
    pub max_retries: i32,
    pub max_output_tokens: i32,
    pub requests_per_minute: i32,
    pub max_concurrency: i32,
    pub input_usd_per_mtok: f64,
    pub output_usd_per_mtok: f64,
    pub paid_tier: bool,
}

fn known(id: &str) -> Result<(), AppError> {
    if providers::IDS.contains(&id) { Ok(()) } else { Err(AppError::not_found("Unknown provider")) }
}

/// `PUT /api/v1/ai/providers/{id}` — settings (validated); not the key.
pub async fn update_provider(
    State(state): State<AppState>,
    admin: AdminUser,
    Path(id): Path<String>,
    Json(u): Json<ProviderUpdate>,
) -> Result<Json<ProvidersResponse>, AppError> {
    known(&id)?;
    let default_model = u.default_model.map(|m| m.trim().to_string()).filter(|m| !m.is_empty());
    if default_model.as_deref().is_some_and(|m| !valid_model(m)) || u.models.iter().any(|m| !valid_model(m.trim())) || u.models.len() > 50 {
        return Err(AppError::bad_request("Model names: letters, digits, '-', '.', '_' or ':' (max 120 characters, 50 models)"));
    }
    if u.enabled && default_model.is_none() {
        return Err(AppError::bad_request("Choose a default model before enabling the provider"));
    }
    let checks = [
        ((10..=600).contains(&u.timeout_secs), "Timeout: 10–600 seconds"),
        ((0..=5).contains(&u.max_retries), "Retries: 0–5"),
        ((256..=64000).contains(&u.max_output_tokens), "Output token limit: 256–64000"),
        ((1..=10000).contains(&u.requests_per_minute), "Requests per minute: 1–10000"),
        ((1..=32).contains(&u.max_concurrency), "Concurrency: 1–32"),
        (
            (0.0..=1000.0).contains(&u.input_usd_per_mtok) && (0.0..=1000.0).contains(&u.output_usd_per_mtok),
            "Prices: 0–1000 USD per million tokens",
        ),
    ];
    if let Some((_, msg)) = checks.iter().find(|(ok, _)| !ok) {
        return Err(AppError::bad_request(*msg));
    }
    let models: Vec<String> = u.models.iter().map(|m| m.trim().to_string()).collect();
    sqlx::query(
        "UPDATE ai_providers SET enabled = $2, default_model = $3, models = $4, timeout_secs = $5, max_retries = $6,
                max_output_tokens = $7, requests_per_minute = $8, max_concurrency = $9, input_usd_per_mtok = $10,
                output_usd_per_mtok = $11, paid_tier = $12, updated_at = NOW(), updated_by = $13
         WHERE id = $1",
    )
    .bind(&id)
    .bind(u.enabled)
    .bind(&default_model)
    .bind(&models)
    .bind(u.timeout_secs)
    .bind(u.max_retries)
    .bind(u.max_output_tokens)
    .bind(u.requests_per_minute)
    .bind(u.max_concurrency)
    .bind(u.input_usd_per_mtok)
    .bind(u.output_usd_per_mtok)
    .bind(u.paid_tier)
    .bind(admin.0.id)
    .execute(&state.db)
    .await
    .map_err(db)?;
    tracing::info!(provider = %id, by = %admin.0.id, enabled = u.enabled, "AI provider settings changed");
    Ok(Json(providers_response(&state).await?))
}

#[derive(Debug, Deserialize)]
pub struct KeyRequest {
    pub api_key: String,
}

/// `PUT /api/v1/ai/providers/{id}/key` — write-only; encrypted at rest.
pub async fn set_key(
    State(state): State<AppState>,
    admin: AdminUser,
    Path(id): Path<String>,
    Json(req): Json<KeyRequest>,
) -> Result<StatusCode, AppError> {
    known(&id)?;
    let key = req.api_key.trim();
    if key.len() < 20 || key.len() > 400 || key.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(AppError::bad_request("That does not look like an API key"));
    }
    let (ciphertext, nonce) = crypto::encrypt(&id, key).map_err(AppError::bad_request)?;
    sqlx::query(
        "UPDATE ai_providers SET api_key_ciphertext = $2, api_key_nonce = $3, last_test_ok = NULL, last_error = NULL,
                updated_at = NOW(), updated_by = $4 WHERE id = $1",
    )
    .bind(&id)
    .bind(ciphertext)
    .bind(nonce)
    .bind(admin.0.id)
    .execute(&state.db)
    .await
    .map_err(db)?;
    gateway::refresh(&state.db).await.map_err(db)?;
    // The key is never logged; only the event.
    tracing::info!(provider = %id, by = %admin.0.id, "AI provider key replaced");
    Ok(StatusCode::NO_CONTENT)
}

/// `DELETE /api/v1/ai/providers/{id}/key` — remove the stored key (and
/// disable the provider unless an environment key exists).
pub async fn delete_key(State(state): State<AppState>, admin: AdminUser, Path(id): Path<String>) -> Result<StatusCode, AppError> {
    known(&id)?;
    let env_key = std::env::var(providers::env_key_name(&id)).map(|k| !k.trim().is_empty()).unwrap_or(false);
    sqlx::query(
        "UPDATE ai_providers SET api_key_ciphertext = NULL, api_key_nonce = NULL,
                enabled = CASE WHEN $2 THEN enabled ELSE FALSE END, updated_at = NOW(), updated_by = $3 WHERE id = $1",
    )
    .bind(&id)
    .bind(env_key)
    .bind(admin.0.id)
    .execute(&state.db)
    .await
    .map_err(db)?;
    gateway::refresh(&state.db).await.map_err(db)?;
    tracing::info!(provider = %id, by = %admin.0.id, "AI provider key removed");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize)]
pub struct TestResult {
    pub ok: bool,
    pub models: Vec<String>,
    pub message: String,
}

/// `POST /api/v1/ai/providers/{id}/test` — checks the key by listing models
/// (free endpoints; no text is generated, nothing is billed).
pub async fn test_provider(State(state): State<AppState>, _admin: AdminUser, Path(id): Path<String>) -> Result<Json<TestResult>, AppError> {
    known(&id)?;
    gateway::refresh(&state.db).await.map_err(db)?;
    let p = gateway::provider(&id).ok_or_else(|| AppError::not_found("Unknown provider"))?;
    let key = p.key_for_test().ok_or_else(|| AppError::bad_request("No API key is configured for this provider"))?;
    let result = providers::list_models(&id, &key).await;
    let (ok, models, message) = match result {
        Ok(models) => {
            let note = match &p.default_model {
                Some(m) if !models.iter().any(|x| x == m) => format!("Connected. Note: the default model '{m}' is not in the provider's list."),
                _ => format!("Connected. {} models available.", models.len()),
            };
            (true, models, note)
        }
        Err(e) => (false, Vec::new(), e.message().to_string()),
    };
    sqlx::query("UPDATE ai_providers SET last_test_at = NOW(), last_test_ok = $2, last_error = $3 WHERE id = $1")
        .bind(&id)
        .bind(ok)
        .bind((!ok).then(|| message.clone()))
        .execute(&state.db)
        .await
        .map_err(db)?;
    Ok(Json(TestResult { ok, models, message }))
}

// ---------------------------------------------------------------------------
// Task routes (admin)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct RouteUpdate {
    pub mode: String,
    #[serde(default)]
    pub models: serde_json::Map<String, Value>,
    pub allow_fallback: bool,
    #[serde(default)]
    pub fallback_order: Vec<String>,
    pub user_selectable: bool,
}

/// `PUT /api/v1/ai/routes/{task}`
pub async fn update_route(
    State(state): State<AppState>,
    admin: AdminUser,
    Path(task): Path<String>,
    Json(u): Json<RouteUpdate>,
) -> Result<Json<ProvidersResponse>, AppError> {
    if !gateway::TASKS.contains(&task.as_str()) {
        return Err(AppError::not_found("Unknown task"));
    }
    if !gateway::MODES.contains(&u.mode.as_str()) {
        return Err(AppError::bad_request(format!("Mode must be one of: {}", gateway::MODES.join(", "))));
    }
    if u.fallback_order.iter().any(|t| !gateway::TARGETS.contains(&t.as_str())) || u.fallback_order.len() > 6 {
        return Err(AppError::bad_request(format!("Fallback targets must be among: {}", gateway::TARGETS.join(", "))));
    }
    for (target, model) in &u.models {
        let ok = providers::IDS.contains(&target.as_str()) && model.as_str().is_some_and(valid_model);
        if !ok {
            return Err(AppError::bad_request("Per-task models: {\"gemini\"|\"openai\"|\"anthropic\": \"model-name\"}"));
        }
    }
    sqlx::query(
        "INSERT INTO ai_task_routes (task, mode, models, allow_fallback, fallback_order, user_selectable, updated_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7)
         ON CONFLICT (task) DO UPDATE SET mode = EXCLUDED.mode, models = EXCLUDED.models,
             allow_fallback = EXCLUDED.allow_fallback, fallback_order = EXCLUDED.fallback_order,
             user_selectable = EXCLUDED.user_selectable, updated_by = EXCLUDED.updated_by, updated_at = NOW()",
    )
    .bind(&task)
    .bind(&u.mode)
    .bind(Value::Object(u.models))
    .bind(u.allow_fallback)
    .bind(&u.fallback_order)
    .bind(u.user_selectable)
    .bind(admin.0.id)
    .execute(&state.db)
    .await
    .map_err(db)?;
    tracing::info!(task = %task, mode = %u.mode, by = %admin.0.id, "AI task route changed");
    Ok(Json(providers_response(&state).await?))
}

// ---------------------------------------------------------------------------
// Usage dashboard (admin)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct UsageQuery {
    pub days: Option<i32>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct UsageGroup {
    pub key: String,
    pub requests: i64,
    pub ok: i64,
    pub failed: i64,
    pub rate_limited: i64,
    pub blocked: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cost_usd: f64,
    pub avg_latency_ms: f64,
}

#[derive(Debug, Serialize, FromRow)]
pub struct UserUsage {
    pub user_id: Uuid,
    pub email: String,
    pub requests: i64,
    pub cost_usd: f64,
    pub month_cost_usd: f64,
    pub limit_override_usd: Option<f64>,
    pub consent: bool,
}

#[derive(Debug, Serialize)]
pub struct UserUsageView {
    #[serde(flatten)]
    pub usage: UserUsage,
    pub monthly_limit_usd: f64,
    pub remaining_usd: f64,
}

#[derive(Debug, Serialize)]
pub struct UsageDashboard {
    pub days: i32,
    pub online_enabled: bool,
    pub monthly_budget_usd: f64,
    pub month_spend_usd: f64,
    pub month_remaining_usd: f64,
    pub by_provider: Vec<UsageGroup>,
    pub by_model: Vec<UsageGroup>,
    pub by_task: Vec<UsageGroup>,
    pub by_user: Vec<UserUsageView>,
}

const GROUP_SELECT: &str = "COUNT(*) AS requests,
    COUNT(*) FILTER (WHERE status = 'ok') AS ok,
    COUNT(*) FILTER (WHERE status IN ('error', 'timeout')) AS failed,
    COUNT(*) FILTER (WHERE status = 'rate_limited') AS rate_limited,
    COUNT(*) FILTER (WHERE status = 'blocked') AS blocked,
    COALESCE(SUM(input_tokens), 0)::int8 AS input_tokens,
    COALESCE(SUM(output_tokens), 0)::int8 AS output_tokens,
    COALESCE(SUM(est_cost_usd), 0)::float8 AS cost_usd,
    COALESCE(AVG(latency_ms) FILTER (WHERE status = 'ok'), 0)::float8 AS avg_latency_ms";

/// `GET /api/v1/ai/usage?days=30` — metadata only (no prompts, no keys).
pub async fn usage(State(state): State<AppState>, _admin: AdminUser, Query(q): Query<UsageQuery>) -> Result<Json<UsageDashboard>, AppError> {
    let days = q.days.unwrap_or(30).clamp(1, 366);
    let group = |col: &str| {
        format!(
            "SELECT COALESCE({col}, '—') AS key, {GROUP_SELECT} FROM ai_usage
             WHERE created_at > NOW() - make_interval(days => $1) GROUP BY 1 ORDER BY requests DESC LIMIT 50"
        )
    };
    let fetch = |sql: String| {
        let pool = state.db.clone();
        async move { sqlx::query_as::<_, UsageGroup>(&sql).bind(days).fetch_all(&pool).await }
    };
    let by_provider = fetch(group("provider")).await.map_err(db)?;
    let by_model = fetch(group("provider || ' · ' || model")).await.map_err(db)?;
    let by_task = fetch(group("task")).await.map_err(db)?;
    let users = sqlx::query_as::<_, UserUsage>(
        "SELECT u.id AS user_id, u.email,
                COUNT(a.id) FILTER (WHERE a.created_at > NOW() - make_interval(days => $1)) AS requests,
                COALESCE(SUM(a.est_cost_usd) FILTER (WHERE a.created_at > NOW() - make_interval(days => $1)), 0)::float8 AS cost_usd,
                COALESCE(SUM(a.est_cost_usd) FILTER (WHERE a.provider <> 'ollama' AND a.created_at >= date_trunc('month', NOW())), 0)::float8 AS month_cost_usd,
                MAX(s.ai_monthly_limit_usd)::float8 AS limit_override_usd,
                COALESCE(BOOL_OR(s.external_ai_consent), FALSE) AS consent
         FROM users u
         LEFT JOIN ai_usage a ON a.user_id = u.id
         LEFT JOIN user_settings s ON s.user_id = u.id
         GROUP BY u.id, u.email ORDER BY cost_usd DESC, u.email",
    )
    .bind(days)
    .fetch_all(&state.db)
    .await
    .map_err(db)?;
    let by_user = users
        .into_iter()
        .map(|u| {
            let limit = gateway::user_limit(u.limit_override_usd);
            UserUsageView { remaining_usd: (limit - u.month_cost_usd).max(0.0), monthly_limit_usd: limit, usage: u }
        })
        .collect();
    let budget = crate::config::settings::get("AI_MONTHLY_BUDGET_USD").and_then(|v| v.parse::<f64>().ok()).unwrap_or(20.0);
    let spent = gateway::month_spend(&state.db, None).await.map_err(db)?;
    Ok(Json(UsageDashboard {
        days,
        online_enabled: gateway::online_enabled(),
        monthly_budget_usd: budget,
        month_spend_usd: spent,
        month_remaining_usd: (budget - spent).max(0.0),
        by_provider,
        by_model,
        by_task,
        by_user,
    }))
}

#[derive(Debug, Deserialize)]
pub struct LimitRequest {
    /// USD per month, or null for the instance default.
    pub monthly_limit_usd: Option<f64>,
}

/// `PUT /api/v1/admin/users/{id}/ai-limit`
pub async fn set_user_limit(
    State(state): State<AppState>,
    admin: AdminUser,
    Path(id): Path<Uuid>,
    Json(req): Json<LimitRequest>,
) -> Result<StatusCode, AppError> {
    if req.monthly_limit_usd.is_some_and(|v| !(0.0..=10000.0).contains(&v)) {
        return Err(AppError::bad_request("Monthly limit: 0–10000 USD"));
    }
    crate::auth::get_user(&state.db, id).await?;
    sqlx::query(
        "INSERT INTO user_settings (user_id, ai_monthly_limit_usd) VALUES ($1, $2)
         ON CONFLICT (user_id) DO UPDATE SET ai_monthly_limit_usd = EXCLUDED.ai_monthly_limit_usd, updated_at = NOW()",
    )
    .bind(id)
    .bind(req.monthly_limit_usd)
    .execute(&state.db)
    .await
    .map_err(db)?;
    tracing::info!(user = %id, by = %admin.0.id, "AI monthly limit changed");
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Per-user privacy (Account)
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct ProviderChoice {
    pub id: &'static str,
    pub name: &'static str,
    /// Enabled by the administrator, with a key (the kill switch is separate).
    pub available: bool,
    pub paid_tier: bool,
    pub data_policy: &'static str,
    pub data_policy_url: &'static str,
}

#[derive(Debug, Serialize)]
pub struct AccountAi {
    pub online_enabled: bool,
    pub consent: bool,
    pub consent_at: Option<DateTime<Utc>>,
    pub allowed_providers: Vec<String>,
    pub preferred_target: Option<String>,
    /// Tasks where your own choice is used.
    pub selectable_tasks: Vec<String>,
    pub providers: Vec<ProviderChoice>,
    pub month_spend_usd: f64,
    pub monthly_limit_usd: f64,
    pub remaining_usd: f64,
    /// What is sent when you allow a provider.
    pub data_sent: &'static str,
}

const DATA_SENT: &str = "For the AI task you start (or that discovery runs for you): the job description, and the parts of your own career profile the task needs (skills, experience, projects, education). \
Emails and phone numbers are removed first. Never: other users' data, passwords, sessions or keys.";

async fn account_ai(state: &AppState, user: Uuid) -> Result<AccountAi, AppError> {
    let row = sqlx::query_as::<_, (bool, Option<DateTime<Utc>>, Vec<String>, Option<String>, Option<f64>)>(
        "SELECT external_ai_consent, external_ai_consent_at, external_ai_providers, ai_preferred_target, ai_monthly_limit_usd::float8
         FROM user_settings WHERE user_id = $1",
    )
    .bind(user)
    .fetch_optional(&state.db)
    .await
    .map_err(db)?
    .unwrap_or((false, None, Vec::new(), None, None));
    let spent = gateway::month_spend(&state.db, Some(user)).await.map_err(db)?;
    let limit = gateway::user_limit(row.4);
    Ok(AccountAi {
        online_enabled: gateway::online_enabled(),
        consent: row.0,
        consent_at: row.1,
        allowed_providers: row.2,
        preferred_target: row.3,
        selectable_tasks: gateway::routes().into_iter().filter(|r| r.user_selectable).map(|r| r.task).collect(),
        providers: providers::IDS
            .iter()
            .map(|id| {
                let p = gateway::provider(id);
                let (policy, url) = data_policy(id);
                ProviderChoice {
                    id,
                    name: providers::display_name(id),
                    available: p.as_ref().is_some_and(|p| p.enabled && p.has_key()),
                    paid_tier: p.as_ref().is_some_and(|p| p.paid_tier),
                    data_policy: policy,
                    data_policy_url: url,
                }
            })
            .collect(),
        month_spend_usd: spent,
        monthly_limit_usd: limit,
        remaining_usd: (limit - spent).max(0.0),
        data_sent: DATA_SENT,
    })
}

/// `GET /api/v1/account/ai`
pub async fn get_account_ai(State(state): State<AppState>, user: CurrentUser) -> Result<Json<AccountAi>, AppError> {
    Ok(Json(account_ai(&state, user.id).await?))
}

#[derive(Debug, Deserialize)]
pub struct AccountAiUpdate {
    pub consent: bool,
    #[serde(default)]
    pub allowed_providers: Vec<String>,
    pub preferred_target: Option<String>,
}

/// `PUT /api/v1/account/ai` — consent is per user and per provider; turning
/// it off takes effect on the next AI call.
pub async fn update_account_ai(State(state): State<AppState>, user: CurrentUser, Json(u): Json<AccountAiUpdate>) -> Result<Json<AccountAi>, AppError> {
    if u.allowed_providers.iter().any(|p| !providers::IDS.contains(&p.as_str())) {
        return Err(AppError::bad_request("Unknown provider"));
    }
    let preferred = u.preferred_target.filter(|t| !t.is_empty());
    if preferred.as_deref().is_some_and(|t| !gateway::TARGETS.contains(&t)) {
        return Err(AppError::bad_request("Unknown AI target"));
    }
    let allowed: Vec<String> = if u.consent { u.allowed_providers } else { Vec::new() };
    sqlx::query(
        "INSERT INTO user_settings (user_id, external_ai_consent, external_ai_consent_at, external_ai_providers, ai_preferred_target)
         VALUES ($1, $2, CASE WHEN $2 THEN NOW() END, $3, $4)
         ON CONFLICT (user_id) DO UPDATE SET external_ai_consent = EXCLUDED.external_ai_consent,
             external_ai_consent_at = CASE WHEN EXCLUDED.external_ai_consent AND NOT user_settings.external_ai_consent THEN NOW()
                                           WHEN EXCLUDED.external_ai_consent THEN user_settings.external_ai_consent_at END,
             external_ai_providers = EXCLUDED.external_ai_providers,
             ai_preferred_target = EXCLUDED.ai_preferred_target, updated_at = NOW()",
    )
    .bind(user.id)
    .bind(u.consent)
    .bind(&allowed)
    .bind(&preferred)
    .execute(&state.db)
    .await
    .map_err(db)?;
    tracing::info!(user = %user.id, consent = u.consent, "External AI consent changed");
    Ok(Json(account_ai(&state, user.id).await?))
}
