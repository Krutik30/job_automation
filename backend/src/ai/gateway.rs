//! Multi-provider AI gateway (docs/ai/AI_GATEWAY.md).
//!
//! Every AI feature (job analysis, Resume Studio, resume import, and future
//! cover letter / interview tasks) calls `jobs::ollama::chat`, which hands the
//! canonical request to [`execute`]. The gateway:
//!
//! 1. Maps the call's [`CallContext`](super::CallContext) to a **task**
//!    (`job_analysis_bulk`, `job_analysis`, `resume`, …).
//! 2. Reads that task's **route** (`ai_task_routes`): mode, per-target
//!    models, explicit fallback, and whether users may choose their own
//!    target.
//! 3. Plans an ordered list of **targets**:
//!    - Ollama: the existing behaviour, or a local/Oracle worker;
//!    - Gemini, OpenAI or Anthropic.
//!    Strict modes plan exactly one target.
//! 4. For each target, checks eligibility:
//!    - online targets: the kill switch, provider enabled with a key, the
//!      user's consent for that provider, monthly budgets, the rate limit
//!      and the concurrency limit;
//!    - Ollama targets: the existing worker availability.
//! 5. Executes the call (Ollama through the existing direct client or
//!    `ai_tasks` worker queue; online providers over HTTPS) and records
//!    usage metadata (never prompts).
//!
//! Deterministic rules scoring and career-evidence validation stay in the
//! features and never depend on which provider answered.

use serde::Serialize;
use serde_json::{Value, json};
use sqlx::{FromRow, PgPool};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock, RwLock},
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;
use uuid::Uuid;

use super::{
    CallContext, context, crypto,
    providers::{self, ProviderError, Reply},
};
use crate::{config::settings, jobs::ollama::{OllamaConfig, OllamaError}};

// ---------------------------------------------------------------------------
// Configuration snapshot (refreshed from the database every 30 s)
// ---------------------------------------------------------------------------

pub const TASKS: &[&str] = &["default", "job_analysis_bulk", "job_analysis", "resume", "resume_import", "cover_letter", "interview"];
pub const MODES: &[&str] = &[
    "ollama_default", "local_only", "oracle_only", "gemini_only", "openai_only", "anthropic_only", "local_preferred",
    "cloud_preferred", "any_available",
];
/// Target ids used in fallback orders and user choices.
pub const TARGETS: &[&str] = &["ollama", "ollama_local", "ollama_oracle", "gemini", "openai", "anthropic"];

/// A secret that never appears in `Debug` output or logs.
#[derive(Clone, Default)]
struct Secret(String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[redacted]")
    }
}

#[derive(Debug, Clone, Default)]
pub struct ProviderCfg {
    pub id: String,
    pub enabled: bool,
    /// Decrypted key (memory only; never serialized or logged).
    key: Option<Secret>,
    /// env | stored | none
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
}

impl ProviderCfg {
    pub fn has_key(&self) -> bool {
        self.key.is_some()
    }
    /// Key for a connectivity test (never returned to clients).
    pub(crate) fn key_for_test(&self) -> Option<String> {
        self.key.as_ref().map(|k| k.0.clone())
    }
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct RouteCfg {
    pub task: String,
    pub mode: String,
    pub models: Value,
    pub allow_fallback: bool,
    pub fallback_order: Vec<String>,
    pub user_selectable: bool,
}

impl RouteCfg {
    fn fallback_default(task: &str) -> Self {
        RouteCfg {
            task: task.to_string(),
            mode: "ollama_default".into(),
            models: json!({}),
            allow_fallback: false,
            fallback_order: Vec::new(),
            user_selectable: false,
        }
    }
}

#[derive(Debug, Default, Clone)]
struct Snapshot {
    providers: HashMap<String, ProviderCfg>,
    routes: HashMap<String, RouteCfg>,
}

fn snapshot() -> &'static RwLock<Snapshot> {
    static SNAP: OnceLock<RwLock<Snapshot>> = OnceLock::new();
    SNAP.get_or_init(|| RwLock::new(Snapshot::default()))
}

#[derive(FromRow)]
struct ProviderRow {
    id: String,
    enabled: bool,
    api_key_ciphertext: Option<Vec<u8>>,
    api_key_nonce: Option<Vec<u8>>,
    default_model: Option<String>,
    models: Vec<String>,
    timeout_secs: i32,
    max_retries: i32,
    max_output_tokens: i32,
    requests_per_minute: i32,
    max_concurrency: i32,
    input_usd_per_mtok: f64,
    output_usd_per_mtok: f64,
    paid_tier: bool,
}

/// Reload providers (decrypting keys) and routes.
pub async fn refresh(pool: &PgPool) -> Result<(), sqlx::Error> {
    let rows = sqlx::query_as::<_, ProviderRow>(
        "SELECT id, enabled, api_key_ciphertext, api_key_nonce, default_model, models, timeout_secs, max_retries,
                max_output_tokens, requests_per_minute, max_concurrency, input_usd_per_mtok::float8 AS input_usd_per_mtok,
                output_usd_per_mtok::float8 AS output_usd_per_mtok, paid_tier
         FROM ai_providers",
    )
    .fetch_all(pool)
    .await?;
    let mut providers = HashMap::new();
    for r in rows {
        let env_key = std::env::var(providers::env_key_name(&r.id)).ok().map(|k| k.trim().to_string()).filter(|k| !k.is_empty());
        let (key, source, key_error) = match (&r.api_key_ciphertext, &r.api_key_nonce, env_key) {
            (Some(ct), Some(nonce), _) => match crypto::decrypt(&r.id, ct, nonce) {
                Ok(k) => (Some(Secret(k)), "stored", None),
                Err(e) => (None, "stored", Some(e)),
            },
            (_, _, Some(k)) => (Some(Secret(k)), "env", None),
            _ => (None, "none", None),
        };
        providers.insert(
            r.id.clone(),
            ProviderCfg {
                id: r.id,
                enabled: r.enabled,
                key,
                key_source: source,
                key_error,
                default_model: r.default_model,
                models: r.models,
                timeout_secs: r.timeout_secs,
                max_retries: r.max_retries,
                max_output_tokens: r.max_output_tokens,
                requests_per_minute: r.requests_per_minute,
                max_concurrency: r.max_concurrency,
                input_usd_per_mtok: r.input_usd_per_mtok,
                output_usd_per_mtok: r.output_usd_per_mtok,
                paid_tier: r.paid_tier,
            },
        );
    }
    let routes = sqlx::query_as::<_, RouteCfg>(
        "SELECT task, mode, models, allow_fallback, fallback_order, user_selectable FROM ai_task_routes",
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|r| (r.task.clone(), r))
    .collect();
    if let Ok(mut snap) = snapshot().write() {
        *snap = Snapshot { providers, routes };
    }
    Ok(())
}

pub fn spawn_refresh(pool: PgPool) {
    tokio::spawn(async move {
        loop {
            if let Err(error) = refresh(&pool).await {
                tracing::warn!(%error, "Could not refresh AI gateway configuration");
            }
            tokio::time::sleep(Duration::from_secs(30)).await;
        }
    });
}

pub fn provider(id: &str) -> Option<ProviderCfg> {
    snapshot().read().ok()?.providers.get(id).cloned()
}

pub fn routes() -> Vec<RouteCfg> {
    let snap = snapshot().read().map(|s| s.clone()).unwrap_or_default();
    TASKS.iter().map(|t| snap.routes.get(*t).cloned().unwrap_or_else(|| RouteCfg::fallback_default(t))).collect()
}

fn route(task: &str) -> RouteCfg {
    let snap = snapshot().read().map(|s| s.clone()).unwrap_or_default();
    snap.routes.get(task).cloned().unwrap_or_else(|| RouteCfg::fallback_default(task))
}

/// Kill switch for every online provider (Operations → Configuration).
pub fn online_enabled() -> bool {
    settings::get_bool("ONLINE_AI_ENABLED", false)
}

/// At least one online provider could serve a request now (used to decide
/// whether AI features are available without Ollama).
pub fn online_configured() -> bool {
    crate::config::deployment::ai_execution_enabled()
        && online_enabled()
        && snapshot()
            .read()
            .map(|s| s.providers.values().any(|p| p.enabled && p.has_key() && p.default_model.is_some()))
            .unwrap_or(false)
}

// ---------------------------------------------------------------------------
// Planning (pure)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// Existing behaviour: `AI_EXECUTION` + worker routing policy.
    Ollama,
    OllamaLocal,
    OllamaOracle,
    Online(&'static str),
}

impl Target {
    pub fn parse(id: &str) -> Option<Target> {
        match id {
            "ollama" => Some(Target::Ollama),
            "ollama_local" => Some(Target::OllamaLocal),
            "ollama_oracle" => Some(Target::OllamaOracle),
            providers::GEMINI => Some(Target::Online(providers::GEMINI)),
            providers::OPENAI => Some(Target::Online(providers::OPENAI)),
            providers::ANTHROPIC => Some(Target::Online(providers::ANTHROPIC)),
            _ => None,
        }
    }
    pub fn id(&self) -> &'static str {
        match self {
            Target::Ollama => "ollama",
            Target::OllamaLocal => "ollama_local",
            Target::OllamaOracle => "ollama_oracle",
            Target::Online(p) => p,
        }
    }
    fn is_cloud(&self) -> bool {
        matches!(self, Target::OllamaOracle | Target::Online(_))
    }
}

const DEFAULT_ORDER: &[Target] = &[
    Target::OllamaLocal,
    Target::OllamaOracle,
    Target::Online(providers::GEMINI),
    Target::Online(providers::OPENAI),
    Target::Online(providers::ANTHROPIC),
];

fn order(route: &RouteCfg) -> Vec<Target> {
    let configured: Vec<Target> = route.fallback_order.iter().filter_map(|t| Target::parse(t)).collect();
    let mut out = if configured.is_empty() { DEFAULT_ORDER.to_vec() } else { configured };
    out.dedup();
    out
}

/// Ordered targets for one call. Strict modes (`*_only`, `ollama_default`,
/// a user's own choice) return exactly one target. Preferred modes add
/// further targets only when `allow_fallback` is set; `any_available` is an
/// explicit "use whatever is available" choice and always walks the order.
pub fn plan(route: &RouteCfg, user_choice: Option<&str>) -> Vec<Target> {
    if route.user_selectable
        && let Some(choice) = user_choice.and_then(Target::parse)
    {
        return vec![choice];
    }
    let ord = order(route);
    match route.mode.as_str() {
        "local_only" => vec![Target::OllamaLocal],
        "oracle_only" => vec![Target::OllamaOracle],
        "gemini_only" => vec![Target::Online(providers::GEMINI)],
        "openai_only" => vec![Target::Online(providers::OPENAI)],
        "anthropic_only" => vec![Target::Online(providers::ANTHROPIC)],
        "local_preferred" => {
            let mut v = vec![Target::OllamaLocal];
            if route.allow_fallback {
                v.extend(ord.into_iter().filter(|t| *t != Target::OllamaLocal));
            }
            v
        }
        "cloud_preferred" => {
            let cloud: Vec<Target> = ord.iter().copied().filter(Target::is_cloud).collect();
            let mut v = vec![cloud.first().copied().unwrap_or(Target::OllamaOracle)];
            if route.allow_fallback {
                v.extend(cloud.into_iter().skip(1));
                v.extend(ord.into_iter().filter(|t| !t.is_cloud()));
            }
            v.dedup();
            v
        }
        "any_available" => ord,
        _ => vec![Target::Ollama],
    }
}

/// Task key for a call context.
pub fn task_for(ctx: &CallContext) -> &'static str {
    match ctx.purpose {
        "jd_analysis" if ctx.priority <= 0 => "job_analysis_bulk",
        "jd_analysis" => "job_analysis",
        "resume" => "resume",
        "resume_import" => "resume_import",
        "cover_letter" => "cover_letter",
        "interview" => "interview",
        _ => "default",
    }
}

pub fn estimate_cost(p: &ProviderCfg, input_tokens: i64, output_tokens: i64) -> f64 {
    (input_tokens.max(0) as f64 * p.input_usd_per_mtok + output_tokens.max(0) as f64 * p.output_usd_per_mtok) / 1_000_000.0
}

// ---------------------------------------------------------------------------
// Eligibility
// ---------------------------------------------------------------------------

#[derive(Debug, Default, FromRow)]
struct Privacy {
    external_ai_consent: bool,
    external_ai_providers: Vec<String>,
    ai_preferred_target: Option<String>,
    ai_monthly_limit_usd: Option<f64>,
}

async fn privacy(pool: &PgPool, user: Option<Uuid>) -> Privacy {
    let Some(user) = user else { return Privacy::default() };
    sqlx::query_as::<_, Privacy>(
        "SELECT external_ai_consent, external_ai_providers, ai_preferred_target, ai_monthly_limit_usd::float8 AS ai_monthly_limit_usd
         FROM user_settings WHERE user_id = $1",
    )
    .bind(user)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
    .unwrap_or_default()
}

fn budget(key: &str, default: f64) -> f64 {
    settings::get(key).and_then(|v| v.parse::<f64>().ok()).unwrap_or(default).max(0.0)
}

/// Spend this calendar month (online providers only).
pub async fn month_spend(pool: &PgPool, user: Option<Uuid>) -> Result<f64, sqlx::Error> {
    sqlx::query_scalar::<_, f64>(
        "SELECT COALESCE(SUM(est_cost_usd), 0)::float8 FROM ai_usage
         WHERE provider <> 'ollama' AND created_at >= date_trunc('month', NOW())
           AND ($1::uuid IS NULL OR user_id = $1)",
    )
    .bind(user)
    .fetch_one(pool)
    .await
}

/// Monthly limit for a user (admin override, else instance default).
pub fn user_limit(override_usd: Option<f64>) -> f64 {
    override_usd.unwrap_or_else(|| budget("AI_USER_MONTHLY_BUDGET_USD", 5.0)).max(0.0)
}

/// Why an online target may not be used for this call (None = allowed).
async fn online_block(pool: &PgPool, p: &ProviderCfg, user: Option<Uuid>, privacy: &Privacy) -> Option<String> {
    if !online_enabled() {
        return Some("Online AI providers are switched off (ONLINE_AI_ENABLED)".into());
    }
    if !p.enabled {
        return Some(format!("{} is disabled", providers::display_name(&p.id)));
    }
    if !p.has_key() {
        return Some(format!("{} has no usable API key", providers::display_name(&p.id)));
    }
    let Some(user) = user else {
        return Some("Online AI needs a user's consent; this task has no user".into());
    };
    if !privacy.external_ai_consent || !privacy.external_ai_providers.iter().any(|x| x == &p.id) {
        return Some(format!("You have not allowed your data to be sent to {}", providers::display_name(&p.id)));
    }
    let global = budget("AI_MONTHLY_BUDGET_USD", 20.0);
    match month_spend(pool, None).await {
        Ok(spent) if spent >= global => return Some("The monthly online AI budget of this backend is used up".into()),
        Err(_) => return Some("Usage could not be checked; online AI paused for safety".into()),
        _ => {}
    }
    let limit = user_limit(privacy.ai_monthly_limit_usd);
    match month_spend(pool, Some(user)).await {
        Ok(spent) if spent >= limit => Some(format!("Your monthly online AI limit (${limit:.2}) is used up")),
        Err(_) => Some("Usage could not be checked; online AI paused for safety".into()),
        _ => None,
    }
}

fn semaphore(p: &ProviderCfg) -> Arc<Semaphore> {
    static MAP: OnceLock<Mutex<HashMap<String, (i32, Arc<Semaphore>)>>> = OnceLock::new();
    let mut map = MAP.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap_or_else(|e| e.into_inner());
    let size = p.max_concurrency.clamp(1, 32);
    let entry = map.entry(p.id.clone()).or_insert_with(|| (size, Arc::new(Semaphore::new(size as usize))));
    if entry.0 != size {
        *entry = (size, Arc::new(Semaphore::new(size as usize)));
    }
    entry.1.clone()
}

// ---------------------------------------------------------------------------
// Execution
// ---------------------------------------------------------------------------

struct Attempt<'a> {
    task: &'a str,
    user: Option<Uuid>,
    provider: &'a str,
    model: Option<&'a str>,
}

async fn record(pool: &PgPool, a: &Attempt<'_>, status: &str, error_kind: Option<&str>, tokens: (i64, i64), cost: f64, started: Instant) {
    let result = sqlx::query(
        "INSERT INTO ai_usage (user_id, task, provider, model, status, error_kind, input_tokens, output_tokens, est_cost_usd, latency_ms)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
    )
    .bind(a.user)
    .bind(a.task)
    .bind(a.provider)
    .bind(a.model)
    .bind(status)
    .bind(error_kind)
    .bind(tokens.0.clamp(0, i32::MAX as i64) as i32)
    .bind(tokens.1.clamp(0, i32::MAX as i64) as i32)
    .bind(cost)
    .bind(started.elapsed().as_millis().min(i32::MAX as u128) as i32)
    .execute(pool)
    .await;
    if let Err(error) = result {
        tracing::warn!(%error, "Could not record AI usage");
    }
}

/// Ollama-shaped answer so the caller's parsing stays unchanged.
fn ollama_shape(reply: &Reply) -> Value {
    json!({
        "message": { "role": "assistant", "content": reply.content },
        "done": true,
        "done_reason": if reply.truncated { "length" } else { "stop" },
        "prompt_eval_count": reply.input_tokens,
        "eval_count": reply.output_tokens
    })
}

async fn run_ollama(cfg: &OllamaConfig, body: &Value, target: Target) -> Result<(u16, Value), OllamaError> {
    if cfg.model.is_empty() {
        return Err(OllamaError::Unavailable("OLLAMA_MODEL is not set; Ollama cannot serve this task".into()));
    }
    let map = |e: super::DispatchError| match e {
        super::DispatchError::Unavailable(m) | super::DispatchError::Failed(m) => OllamaError::Unavailable(m),
        super::DispatchError::Timeout(m) => OllamaError::Timeout(m),
    };
    if super::workers_mode() {
        let policy = match target {
            Target::OllamaLocal => Some("local_only"),
            Target::OllamaOracle => Some("cloud_only"),
            _ => None,
        };
        return super::dispatch_with_policy(body.clone(), policy).await.map_err(map);
    }
    // Direct mode: the backend's own Ollama. OLLAMA_DIRECT_KIND says
    // whether it is "local" (Windows PC) or "cloud" (Oracle VM), so strict
    // local/Oracle routes are honoured.
    let kind = settings::get("OLLAMA_DIRECT_KIND").unwrap_or_else(|| "local".into()).to_ascii_lowercase();
    let mismatch = match target {
        Target::OllamaLocal => kind != "local",
        Target::OllamaOracle => kind != "cloud",
        _ => false,
    };
    if mismatch {
        return Err(OllamaError::Unavailable(format!(
            "This backend's Ollama is configured as '{kind}' (OLLAMA_DIRECT_KIND); the route needs the other one"
        )));
    }
    crate::jobs::ollama::direct(cfg, body).await
}

async fn run_online(pool: &PgPool, p: &ProviderCfg, model: &str, body: &Value, a: &Attempt<'_>) -> Result<(u16, Value), ProviderError> {
    let key = p.key.clone().map(|k| k.0).ok_or_else(|| ProviderError::Auth("No API key".into()))?;
    let mut req = providers::from_ollama_body(body);
    // Minimum data: contact details never leave the application.
    req.system = providers::redact(&req.system);
    req.user = providers::redact(&req.user);
    let permit = semaphore(p).acquire_owned().await.map_err(|_| ProviderError::Unavailable("Provider limiter closed".into()))?;
    let mut attempt = 0;
    loop {
        let started = Instant::now();
        if !crate::infrastructure::http::allow(&format!("ai:{}", p.id), p.requests_per_minute.max(1) as u32, Duration::from_secs(60)) {
            record(pool, a, "rate_limited", Some("local_rate_limit"), (0, 0), 0.0, started).await;
            return Err(ProviderError::RateLimited(format!("{} request limit per minute reached", providers::display_name(&p.id)), None));
        }
        let timeout = Duration::from_secs(p.timeout_secs.clamp(10, 600) as u64);
        let outcome = providers::call(&p.id, &key, model, &req, p.max_output_tokens.clamp(256, 64000) as u32, timeout).await;
        match outcome {
            Ok(reply) => {
                let cost = estimate_cost(p, reply.input_tokens, reply.output_tokens);
                record(pool, a, "ok", None, (reply.input_tokens, reply.output_tokens), cost, started).await;
                drop(permit);
                return Ok((200, ollama_shape(&reply)));
            }
            Err(error) => {
                let status = match &error {
                    ProviderError::RateLimited(..) => "rate_limited",
                    ProviderError::Timeout(_) => "timeout",
                    _ => "error",
                };
                record(pool, a, status, Some(error.kind()), (0, 0), 0.0, started).await;
                if error.retryable() && attempt < p.max_retries.clamp(0, 5) {
                    attempt += 1;
                    let wait = match &error {
                        ProviderError::RateLimited(_, Some(d)) => (*d).min(Duration::from_secs(20)),
                        _ => Duration::from_secs(1 << attempt.min(4)),
                    };
                    tokio::time::sleep(wait).await;
                    continue;
                }
                return Err(error);
            }
        }
    }
}

fn to_ollama_error(e: &ProviderError) -> OllamaError {
    match e {
        ProviderError::Timeout(m) => OllamaError::Timeout(m.clone()),
        ProviderError::Bad(m) | ProviderError::Refused(m) => OllamaError::BadResponse(m.clone()),
        ProviderError::RateLimited(m, _) | ProviderError::Auth(m) | ProviderError::Unavailable(m) => OllamaError::Unavailable(m.clone()),
    }
}

/// Execute one canonical (Ollama-format) chat request through the routed
/// target(s). Returns an Ollama-shaped `(status, body)`.
type SharedReply = Arc<tokio::sync::OnceCell<Result<(u16, Value), OllamaError>>>;

fn inflight() -> &'static Mutex<HashMap<String, SharedReply>> {
    static MAP: OnceLock<Mutex<HashMap<String, SharedReply>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Identity of a request for coalescing: same user, same purpose, same
/// body (model, prompts, schema). Never shared across users.
fn inflight_key(ctx: &CallContext, body: &Value) -> String {
    let user = ctx.user_id.map(|u| u.to_string()).unwrap_or_default();
    crate::storage::sha256_hex(format!("{user}\u{1f}{}\u{1f}{body}", ctx.purpose).as_bytes())
}

/// Every AI call of the application. Identical requests that are already
/// running (a double click, two tabs, a retry while the first attempt is
/// still in flight) wait for that one result instead of calling the model
/// again. Nothing is cached after completion.
pub async fn execute(cfg: &OllamaConfig, body: Value) -> Result<(u16, Value), OllamaError> {
    let key = inflight_key(&context(), &body);
    let cell = {
        let mut map = inflight().lock().unwrap_or_else(|e| e.into_inner());
        map.entry(key.clone()).or_default().clone()
    };
    let result = cell.get_or_init(|| execute_once(cfg, body)).await.clone();
    // Whoever finishes first removes the entry (only if it is still ours),
    // so the next identical request runs fresh.
    let mut map = inflight().lock().unwrap_or_else(|e| e.into_inner());
    if map.get(&key).is_some_and(|c| Arc::ptr_eq(c, &cell)) {
        map.remove(&key);
    }
    result
}

async fn execute_once(cfg: &OllamaConfig, body: Value) -> Result<(u16, Value), OllamaError> {
    // Defence in depth: callers normally stop earlier (`ollama::config()`
    // is None), but no target is ever contacted with the hard switch off.
    if !crate::config::deployment::ai_execution_enabled() {
        return Err(OllamaError::Unavailable(crate::config::deployment::AI_DISABLED_MESSAGE.into()));
    }
    let ctx = context();
    let task = task_for(&ctx);
    let route = route(task);
    let Some(pool) = super::POOL.get() else {
        // Not initialised (tests / tools): the original behaviour.
        return run_ollama(cfg, &body, Target::Ollama).await;
    };
    let privacy = privacy(pool, ctx.user_id).await;
    let targets = plan(&route, privacy.ai_preferred_target.as_deref());
    let strict = targets.len() == 1;
    let mut reasons: Vec<String> = Vec::new();

    for target in &targets {
        match target {
            Target::Online(id) => {
                let id: &'static str = id;
                let Some(p) = provider(id) else {
                    reasons.push(format!("{} is not configured", providers::display_name(id)));
                    continue;
                };
                if let Some(why) = online_block(pool, &p, ctx.user_id, &privacy).await {
                    let a = Attempt { task, user: ctx.user_id, provider: id, model: None };
                    record(pool, &a, "blocked", Some("not_permitted"), (0, 0), 0.0, Instant::now()).await;
                    reasons.push(why);
                    continue;
                }
                let model = route
                    .models
                    .get(id)
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| p.default_model.clone());
                let Some(model) = model else {
                    reasons.push(format!("{} has no model configured", providers::display_name(id)));
                    continue;
                };
                let a = Attempt { task, user: ctx.user_id, provider: id, model: Some(&model) };
                match run_online(pool, &p, &model, &body, &a).await {
                    Ok(result) => return Ok(result),
                    Err(error) => {
                        tracing::warn!(provider = id, task, kind = error.kind(), "Online AI call failed");
                        if strict {
                            return Err(to_ollama_error(&error));
                        }
                        reasons.push(error.message().to_string());
                    }
                }
            }
            ollama => {
                let started = Instant::now();
                let a = Attempt { task, user: ctx.user_id, provider: "ollama", model: Some(&cfg.model) };
                match run_ollama(cfg, &body, *ollama).await {
                    Ok((status, payload)) => {
                        let tokens = (
                            payload.get("prompt_eval_count").and_then(Value::as_i64).unwrap_or(0),
                            payload.get("eval_count").and_then(Value::as_i64).unwrap_or(0),
                        );
                        let ok = (200..300).contains(&status);
                        record(pool, &a, if ok { "ok" } else { "error" }, (!ok).then_some("http"), tokens, 0.0, started).await;
                        return Ok((status, payload));
                    }
                    Err(error) => {
                        record(pool, &a, "error", Some("unavailable"), (0, 0), 0.0, started).await;
                        if strict {
                            return Err(error);
                        }
                        reasons.push(error.message().to_string());
                    }
                }
            }
        }
    }
    reasons.dedup();
    Err(OllamaError::Unavailable(format!("No AI target could serve this task: {}", reasons.join("; "))))
}

#[cfg(test)]
mod tests {
    #[test]
    fn inflight_keys_separate_users_and_purposes() {
        let body = serde_json::json!({ "model": "m", "messages": [] });
        let a = super::CallContext { purpose: "resume", priority: 5, job_id: None, user_id: Some(uuid::Uuid::new_v4()) };
        let b = super::CallContext { user_id: Some(uuid::Uuid::new_v4()), ..a.clone() };
        let c = super::CallContext { purpose: "jd_analysis", ..a.clone() };
        assert_eq!(super::inflight_key(&a, &body), super::inflight_key(&a, &body));
        assert_ne!(super::inflight_key(&a, &body), super::inflight_key(&b, &body));
        assert_ne!(super::inflight_key(&a, &body), super::inflight_key(&c, &body));
    }

    use super::*;

    fn route(mode: &str, fallback: bool) -> RouteCfg {
        RouteCfg { mode: mode.into(), allow_fallback: fallback, ..RouteCfg::fallback_default("resume") }
    }

    #[test]
    fn strict_modes_plan_exactly_one_target() {
        assert_eq!(plan(&route("ollama_default", true), None), vec![Target::Ollama]);
        assert_eq!(plan(&route("local_only", true), None), vec![Target::OllamaLocal]);
        assert_eq!(plan(&route("oracle_only", true), None), vec![Target::OllamaOracle]);
        assert_eq!(plan(&route("gemini_only", true), None), vec![Target::Online("gemini")]);
        assert_eq!(plan(&route("openai_only", true), None), vec![Target::Online("openai")]);
        assert_eq!(plan(&route("anthropic_only", true), None), vec![Target::Online("anthropic")]);
    }

    #[test]
    fn preferred_modes_fall_back_only_when_allowed() {
        assert_eq!(plan(&route("local_preferred", false), None), vec![Target::OllamaLocal]);
        let lp = plan(&route("local_preferred", true), None);
        assert_eq!(lp[0], Target::OllamaLocal);
        assert_eq!(lp.len(), 5);
        assert_eq!(plan(&route("cloud_preferred", false), None), vec![Target::OllamaOracle]);
        let cp = plan(&route("cloud_preferred", true), None);
        assert_eq!(cp.last(), Some(&Target::OllamaLocal), "local only after every cloud target");
        let mut custom = route("cloud_preferred", true);
        custom.fallback_order = vec!["gemini".into(), "ollama_oracle".into()];
        assert_eq!(plan(&custom, None)[0], Target::Online("gemini"));
        assert_eq!(plan(&route("any_available", false), None).len(), 5, "any_available is an explicit choice");
    }

    #[test]
    fn user_choice_applies_only_to_user_selectable_tasks() {
        let mut r = route("ollama_default", false);
        assert_eq!(plan(&r, Some("gemini")), vec![Target::Ollama]);
        r.user_selectable = true;
        assert_eq!(plan(&r, Some("gemini")), vec![Target::Online("gemini")], "the user's choice is strict");
        assert_eq!(plan(&r, Some("not-a-target")), vec![Target::Ollama]);
    }

    #[test]
    fn tasks_and_costs() {
        let ctx = |purpose: &'static str, priority| CallContext { purpose, priority, job_id: None, user_id: None };
        assert_eq!(task_for(&ctx("jd_analysis", 0)), "job_analysis_bulk");
        assert_eq!(task_for(&ctx("jd_analysis", 10)), "job_analysis");
        assert_eq!(task_for(&ctx("resume", 5)), "resume");
        assert_eq!(task_for(&ctx("general", 5)), "default");
        let p = ProviderCfg { input_usd_per_mtok: 2.0, output_usd_per_mtok: 10.0, ..Default::default() };
        assert!((estimate_cost(&p, 1_000_000, 100_000) - 3.0).abs() < 1e-9);
    }

    #[test]
    fn online_answers_look_like_ollama_answers() {
        let shaped = ollama_shape(&Reply { content: "{}".into(), input_tokens: 5, output_tokens: 6, truncated: true });
        assert_eq!(shaped.pointer("/message/content").and_then(Value::as_str), Some("{}"));
        assert_eq!(shaped["done_reason"], "length");
    }
}
