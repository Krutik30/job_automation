//! Distributed Ollama execution (Milestone 5).
//!
//! `AI_EXECUTION=direct` (default) keeps the original behaviour: the backend
//! calls `OLLAMA_BASE_URL` itself (local Windows development).
//!
//! `AI_EXECUTION=workers`: every Ollama `/api/chat` call made anywhere in the
//! backend (`jobs::ollama::chat` — job analysis, Resume Studio, import) is
//! turned into an `ai_tasks` row and executed by an authenticated worker
//! (`src/bin/ai_worker.rs`) on Oracle Cloud or your Windows PC. Workers
//! connect outbound over HTTPS to the backend API; they never touch
//! PostgreSQL and their Ollama is never exposed.
//!
//! The job analysis queue is still `jobs.analysis_status`; `ai_tasks` only
//! tracks where each model call runs (leases, retries, routing, history).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{FromRow, PgPool};
use std::{future::Future, sync::OnceLock, time::Duration};
use uuid::Uuid;

pub mod crypto;
pub mod gateway;
pub mod policy;
pub mod providers;

/// Execution preferences:
/// - `local_only` / `cloud_only`: only workers of that kind (waits otherwise),
/// - `local_preferred` / `cloud_preferred`: that kind first, the other as fallback,
/// - `any_available`: automatic.
pub const POLICIES: &[&str] = &["local_only", "cloud_only", "local_preferred", "cloud_preferred", "any_available"];

/// Worker kind a strict policy is limited to.
pub fn policy_kind(policy: &str) -> Option<&'static str> {
    match policy {
        "local_only" => Some("local"),
        "cloud_only" => Some("cloud"),
        _ => None,
    }
}
/// A worker is online when its last heartbeat is newer than this.
const ONLINE_SECS: i64 = 45;
/// Lease granted per claim and per heartbeat extension (bounded by the task timeout).
const LEASE_SECS: i64 = 90;
const POLL: Duration = Duration::from_millis(750);
/// Extra time a dispatcher waits for a worker to pick a task up.
const QUEUE_WAIT_SECS: u64 = 120;

static POOL: OnceLock<PgPool> = OnceLock::new();

/// Called once at startup.
pub fn init(pool: PgPool) {
    let _ = POOL.set(pool);
}

/// Runtime setting (UI override, else environment).
fn env(key: &str) -> Option<String> {
    crate::config::settings::get(key)
}

/// `AI_EXECUTION=workers` routes Ollama calls to registered workers.
pub fn workers_mode() -> bool {
    env("AI_EXECUTION").is_some_and(|v| v.eq_ignore_ascii_case("workers"))
}

// ---------------------------------------------------------------------------
// Worker credentials (AI_WORKERS="id:kind:secret,…" — backend env only)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct WorkerCred {
    pub id: String,
    pub kind: String,
    secret: String,
}

pub fn parse_workers(raw: &str) -> Vec<WorkerCred> {
    raw.split(',')
        .filter_map(|entry| {
            let mut parts = entry.trim().splitn(3, ':');
            let (id, kind, secret) = (parts.next()?.trim(), parts.next()?.trim(), parts.next()?.trim());
            let id_ok = !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
            let kind_ok = kind == "cloud" || kind == "local";
            if !(id_ok && kind_ok && secret.len() >= 32) {
                tracing::warn!(worker = %id, "Ignoring invalid AI_WORKERS entry (need id:cloud|local:secret of 32+ chars)");
                return None;
            }
            Some(WorkerCred { id: id.to_string(), kind: kind.to_string(), secret: secret.to_string() })
        })
        .collect()
}

pub fn worker_creds() -> &'static [WorkerCred] {
    static CREDS: OnceLock<Vec<WorkerCred>> = OnceLock::new();
    CREDS.get_or_init(|| env("AI_WORKERS").map(|raw| parse_workers(&raw)).unwrap_or_default())
}

/// Constant-time comparison (no early exit on the first differing byte).
pub fn ct_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut diff = (a.len() ^ b.len()) as u8 | u8::from(a.len() != b.len());
    for i in 0..a.len().max(b.len()) {
        diff |= a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0);
    }
    diff == 0
}

pub fn authenticate(id: &str, secret: &str) -> Option<&'static WorkerCred> {
    // Compare against every entry so timing does not reveal which ids exist.
    let mut found = None;
    for cred in worker_creds() {
        if ct_eq(&cred.id, id) & ct_eq(&cred.secret, secret) {
            found = Some(cred);
        }
    }
    found
}

// ---------------------------------------------------------------------------
// UI-provisioned worker credentials (Milestone 5.1). Only the SHA-256 of the
// secret is stored (`ai_workers.secret_hash`); the secret is shown once.
// Worker identity is machine-to-machine and fully separate from user sessions.
// ---------------------------------------------------------------------------

pub fn valid_worker_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Env credentials first (`AI_WORKERS`), then provisioned ones.
pub async fn authenticate_any(pool: &PgPool, id: &str, secret: &str) -> Result<Option<WorkerCred>, sqlx::Error> {
    if let Some(cred) = authenticate(id, secret) {
        return Ok(Some(cred.clone()));
    }
    if !valid_worker_id(id) || secret.len() < 32 {
        return Ok(None);
    }
    let row = sqlx::query_as::<_, (String, String)>(
        "SELECT kind, secret_hash FROM ai_workers WHERE id = $1 AND secret_hash IS NOT NULL",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    let presented = crate::auth::sha256_hex(secret);
    Ok(match row {
        Some((kind, hash)) if ct_eq(hash.trim(), &presented) => {
            Some(WorkerCred { id: id.to_string(), kind, secret: String::new() })
        }
        _ => None,
    })
}

/// Create or re-key a worker; returns the new secret (shown once). Refuses
/// ids that are configured in `AI_WORKERS` (manage those in the env).
pub async fn provision_worker(pool: &PgPool, id: &str, kind: &str) -> Result<String, String> {
    if !valid_worker_id(id) {
        return Err("Worker id: 1-64 letters, digits, '-' or '_'".into());
    }
    if kind != "cloud" && kind != "local" {
        return Err("kind must be cloud or local".into());
    }
    if worker_creds().iter().any(|c| c.id == id) {
        return Err("This worker is configured in AI_WORKERS on the backend; change it there".into());
    }
    let secret = crate::auth::random_token();
    sqlx::query(
        "INSERT INTO ai_workers (id, kind, secret_hash, provisioned_at) VALUES ($1, $2, $3, NOW())
         ON CONFLICT (id) DO UPDATE SET kind = EXCLUDED.kind, secret_hash = EXCLUDED.secret_hash, enabled = TRUE,
             provisioned_at = NOW(), updated_at = NOW()",
    )
    .bind(id)
    .bind(kind)
    .bind(crate::auth::sha256_hex(&secret))
    .execute(pool)
    .await
    .map_err(|e| format!("Could not save the worker: {e}"))?;
    Ok(secret)
}

/// Revoke a provisioned credential: the worker can no longer authenticate
/// and its running tasks are released back to the queue.
pub async fn revoke_worker(pool: &PgPool, id: &str) -> Result<bool, sqlx::Error> {
    let updated = sqlx::query(
        "UPDATE ai_workers SET secret_hash = NULL, enabled = FALSE, updated_at = NOW() WHERE id = $1 AND secret_hash IS NOT NULL",
    )
    .bind(id)
    .execute(pool)
    .await?
    .rows_affected();
    if updated > 0 {
        sqlx::query(
            "UPDATE ai_tasks SET status = 'pending', worker_id = NULL, lease_token = NULL, lease_expires_at = NULL
             WHERE worker_id = $1 AND status = 'running'",
        )
        .bind(id)
        .execute(pool)
        .await?;
    }
    Ok(updated > 0)
}

// ---------------------------------------------------------------------------
// Settings (env defaults + ai_settings overrides)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct Effective {
    pub paused: bool,
    pub policy: String,
    pub preferred_worker: Option<String>,
    pub preferred_model: Option<String>,
    pub allowed_workers: Vec<String>,
    pub timeout_secs: i32,
    pub max_attempts: i32,
}

/// Task timeout and attempts from the environment (also used to size the
/// analysis worker's hard limit).
pub fn env_limits() -> (i32, i32) {
    let timeout = env("AI_TASK_TIMEOUT_SECONDS")
        .or_else(|| env("OLLAMA_TIMEOUT_SECONDS"))
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or(300)
        .clamp(10, 3600);
    let attempts = env("AI_TASK_MAX_ATTEMPTS").and_then(|v| v.parse::<i32>().ok()).unwrap_or(3).clamp(1, 10);
    (timeout, attempts)
}

/// Longest a dispatcher waits for one call (all attempts + queue wait).
pub fn dispatch_limit() -> Duration {
    let (timeout, attempts) = env_limits();
    Duration::from_secs((timeout as u64 + 30) * attempts as u64 + QUEUE_WAIT_SECS)
}

fn valid_policy(p: &str) -> bool {
    POLICIES.contains(&p)
}

pub async fn effective(pool: &PgPool) -> Result<Effective, sqlx::Error> {
    let row = sqlx::query_as::<_, (bool, Option<String>, Option<String>, Option<String>)>(
        "SELECT paused, default_policy, preferred_worker, preferred_model FROM ai_settings WHERE id = 1",
    )
    .fetch_optional(pool)
    .await?
    .unwrap_or((false, None, None, None));
    let (timeout_secs, max_attempts) = env_limits();
    let env_policy = env("AI_ROUTING_POLICY").filter(|p| valid_policy(p)).unwrap_or_else(|| "any_available".into());
    Ok(Effective {
        paused: row.0,
        policy: row.1.filter(|p| valid_policy(p)).unwrap_or(env_policy),
        preferred_worker: row.2.or_else(|| env("AI_PREFERRED_WORKER")),
        preferred_model: row.3.or_else(|| env("AI_PREFERRED_MODEL")),
        allowed_workers: env("AI_ALLOWED_WORKERS")
            .map(|v| v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
            .unwrap_or_default(),
        timeout_secs,
        max_attempts,
    })
}

#[derive(Debug, Deserialize, Default)]
pub struct SettingsUpdate {
    pub paused: Option<bool>,
    /// Empty string clears the override (back to the environment default).
    pub default_policy: Option<String>,
    pub preferred_worker: Option<String>,
    pub preferred_model: Option<String>,
}

pub async fn update_settings(pool: &PgPool, u: SettingsUpdate) -> Result<Effective, String> {
    if let Some(p) = u.default_policy.as_deref().filter(|p| !p.is_empty())
        && !valid_policy(p)
    {
        return Err(format!("Invalid policy. Use one of: {}", POLICIES.join(", ")));
    }
    for v in [&u.preferred_worker, &u.preferred_model].into_iter().flatten() {
        if v.chars().count() > 100 {
            return Err("Value too long".into());
        }
    }
    // Some(value): set (empty = clear); None: keep.
    sqlx::query(
        "UPDATE ai_settings SET
            paused = COALESCE($1, paused),
            default_policy = CASE WHEN $2::text IS NULL THEN default_policy ELSE NULLIF($2, '') END,
            preferred_worker = CASE WHEN $3::text IS NULL THEN preferred_worker ELSE NULLIF($3, '') END,
            preferred_model = CASE WHEN $4::text IS NULL THEN preferred_model ELSE NULLIF($4, '') END,
            updated_at = NOW()
         WHERE id = 1",
    )
    .bind(u.paused)
    .bind(u.default_policy)
    .bind(u.preferred_worker)
    .bind(u.preferred_model)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    effective(pool).await.map_err(|e| e.to_string())
}

const ONLINE: &str = "w.enabled AND w.last_heartbeat_at > NOW() - make_interval(secs => 45)";

/// Task purposes a compute node can advertise (`WORKER_TASK_TYPES`).
pub const PURPOSES: &[&str] = &["jd_analysis", "resume", "resume_import", "general"];

/// An enabled, online worker can run `model`, is allowed, accepts the task
/// purpose (when given) and (for strict policies) is of the required kind.
pub async fn available(pool: &PgPool, model: Option<&str>, allowed: &[String], policy: &str, purpose: Option<&str>) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar::<_, bool>(&format!(
        "SELECT EXISTS(SELECT 1 FROM ai_workers w WHERE {ONLINE}
            AND ($1::text IS NULL OR $1 = ANY(w.models))
            AND (cardinality($2::text[]) = 0 OR w.id = ANY($2))
            AND ($3::text IS NULL OR w.kind = $3)
            AND ($4::text IS NULL OR cardinality(w.task_types) = 0 OR $4 = ANY(w.task_types)))"
    ))
    .bind(model)
    .bind(allowed)
    .bind(policy_kind(policy))
    .bind(purpose)
    .fetch_one(pool)
    .await
}

/// Queued tasks waiting for a worker (runaway-queue protection).
async fn pending_count(pool: &PgPool) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM ai_tasks WHERE status = 'pending'").fetch_one(pool).await
}

/// Can AI work run right now? Direct mode: Ollama configured. Workers
/// mode: not paused and an eligible worker with the model is online.
pub async fn ai_available() -> bool {
    let Some(cfg) = crate::jobs::ollama::config() else { return false };
    // An online provider configured through the AI gateway also counts
    // (whether a given task may use it is decided per call: route,
    // consent, budget).
    if gateway::online_configured() {
        return true;
    }
    if !workers_mode() {
        return true;
    }
    let Some(pool) = POOL.get() else { return false };
    match effective(pool).await {
        Ok(eff) if !eff.paused => {
            let model = eff.preferred_model.clone().unwrap_or(cfg.model);
            available(pool, Some(&model), &eff.allowed_workers, &eff.policy, None).await.unwrap_or(false)
        }
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// Dispatch (backend side)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct CallContext {
    pub purpose: &'static str,
    pub priority: i32,
    pub job_id: Option<Uuid>,
    /// Owner of the data in the prompt (tenant context for the task).
    pub user_id: Option<Uuid>,
}

tokio::task_local! {
    static CONTEXT: CallContext;
}

/// Tag model calls made inside `fut` (purpose, priority, job) for routing
/// and the operations page.
pub async fn with_context<F: Future>(ctx: CallContext, fut: F) -> F::Output {
    CONTEXT.scope(ctx, fut).await
}

pub fn context() -> CallContext {
    CONTEXT
        .try_with(Clone::clone)
        .unwrap_or(CallContext { purpose: "general", priority: 5, job_id: None, user_id: None })
}

#[derive(Debug)]
pub enum DispatchError {
    /// Not queued: paused or no eligible worker online.
    Unavailable(String),
    Failed(String),
    Timeout(String),
}

/// Queue one `/api/chat` body for a worker and wait for its result.
/// Returns Ollama's HTTP status and JSON body exactly as the worker got them.
pub async fn dispatch(body: Value) -> Result<(u16, Value), DispatchError> {
    dispatch_with_policy(body, None).await
}

/// Like [`dispatch`], with the worker routing policy forced (the AI gateway's
/// `local_only` / `oracle_only` task routes use `local_only` / `cloud_only`).
pub async fn dispatch_with_policy(mut body: Value, policy: Option<&str>) -> Result<(u16, Value), DispatchError> {
    if !crate::config::deployment::ai_execution_enabled() {
        return Err(DispatchError::Unavailable(crate::config::deployment::AI_DISABLED_MESSAGE.into()));
    }
    let pool = POOL.get().ok_or_else(|| DispatchError::Unavailable("AI broker not initialised".into()))?;
    let db = |e: sqlx::Error| DispatchError::Failed(format!("Database error: {e}"));
    let mut eff = effective(pool).await.map_err(db)?;
    if let Some(p) = policy.filter(|p| POLICIES.contains(p)) {
        eff.policy = p.to_string();
    }
    if eff.paused {
        return Err(DispatchError::Unavailable("AI processing is paused (Operations page).".into()));
    }
    if let Some(model) = &eff.preferred_model {
        body["model"] = json!(model);
    }
    let model = body.get("model").and_then(Value::as_str).map(str::to_string);
    let ctx = context();
    if !available(pool, model.as_deref(), &eff.allowed_workers, &eff.policy, Some(ctx.purpose)).await.map_err(db)? {
        return Err(DispatchError::Unavailable(format!(
            "No AI worker with model {} that accepts {} tasks is online. AI work waits until one connects.",
            model.as_deref().unwrap_or("(any)"),
            ctx.purpose
        )));
    }
    // Never let an offline or slow compute node build up an unbounded queue:
    // beyond the cap, callers fall back to their rules-only result.
    let cap = crate::config::settings::get("AI_MAX_PENDING_TASKS").and_then(|v| v.parse::<i64>().ok()).unwrap_or(200).clamp(10, 10_000);
    if pending_count(pool).await.map_err(db)? >= cap {
        return Err(DispatchError::Unavailable(format!(
            "{cap} AI tasks are already waiting for a worker; new AI work is skipped until the queue drains."
        )));
    }
    let id = sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO ai_tasks (purpose, job_id, policy, preferred_worker, allowed_workers, model, priority,
                               payload, max_attempts, timeout_secs, user_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11) RETURNING id",
    )
    .bind(ctx.purpose)
    .bind(ctx.job_id)
    .bind(&eff.policy)
    .bind(&eff.preferred_worker)
    .bind(&eff.allowed_workers)
    .bind(&model)
    .bind(ctx.priority)
    .bind(&body)
    .bind(eff.max_attempts)
    .bind(eff.timeout_secs)
    .bind(ctx.user_id)
    .fetch_one(pool)
    .await
    .map_err(db)?;

    let deadline = tokio::time::Instant::now() + dispatch_limit();
    loop {
        tokio::time::sleep(POLL).await;
        let row = sqlx::query_as::<_, (String, Option<Value>, Option<i32>, Option<String>)>(
            "SELECT status, result, result_status, error FROM ai_tasks WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(db)?;
        let Some((status, result, code, error)) = row else {
            return Err(DispatchError::Failed("The AI task disappeared".into()));
        };
        match status.as_str() {
            "completed" => return Ok((code.unwrap_or(200).clamp(100, 599) as u16, result.unwrap_or(Value::Null))),
            "failed" | "cancelled" => return Err(DispatchError::Failed(error.unwrap_or_else(|| "The AI worker reported a failure".into()))),
            _ if tokio::time::Instant::now() >= deadline => {
                sqlx::query(
                    "UPDATE ai_tasks SET status = 'cancelled', error = 'No worker finished the task in time',
                            completed_at = NOW(), updated_at = NOW()
                     WHERE id = $1 AND status IN ('pending', 'running')",
                )
                .bind(id)
                .execute(pool)
                .await
                .map_err(db)?;
                return Err(DispatchError::Timeout("No AI worker finished the task in time; it can be retried.".into()));
            }
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------
// Worker side (called by /api/v1/worker/* handlers)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, Default)]
pub struct Heartbeat {
    #[serde(default)]
    pub models: Vec<String>,
    pub ollama_version: Option<String>,
    pub worker_version: Option<String>,
    pub status_message: Option<String>,
    /// Tasks the worker is still executing (their leases are extended).
    #[serde(default)]
    pub running: Vec<Uuid>,
    /// Task purposes this compute node accepts (empty = all).
    #[serde(default)]
    pub task_types: Vec<String>,
    /// Hardware/profile summary for the Operations page (display only).
    #[serde(default)]
    pub capabilities: Value,
}

/// Keep only known purposes (unknown ones would never match a task).
pub fn clean_task_types(types: &[String]) -> Vec<String> {
    let mut out: Vec<String> = types.iter().map(|t| t.trim().to_ascii_lowercase()).filter(|t| PURPOSES.contains(&t.as_str())).collect();
    out.sort();
    out.dedup();
    out
}

/// Bounded, display-only capability object (known keys, short values).
pub fn clean_capabilities(v: &Value) -> Value {
    let mut out = serde_json::Map::new();
    let Some(obj) = v.as_object() else { return Value::Object(out) };
    for key in ["label", "profile", "platform", "gpu", "gpu_name", "cpus", "memory_gb", "vram_gb", "max_concurrent"] {
        match obj.get(key) {
            Some(Value::String(s)) => {
                out.insert(key.into(), json!(s.chars().filter(|c| !c.is_control()).take(80).collect::<String>()));
            }
            Some(v @ (Value::Bool(_) | Value::Number(_))) => {
                out.insert(key.into(), v.clone());
            }
            _ => {}
        }
    }
    Value::Object(out)
}

#[derive(Debug, Serialize)]
pub struct HeartbeatReply {
    pub enabled: bool,
    pub paused: bool,
    pub max_concurrent: i32,
    /// Running tasks whose lease this worker no longer holds (stop them).
    pub revoked: Vec<Uuid>,
}

pub async fn heartbeat(pool: &PgPool, cred: &WorkerCred, hb: Heartbeat) -> Result<HeartbeatReply, sqlx::Error> {
    let models: Vec<String> = hb.models.into_iter().filter(|m| !m.is_empty() && m.len() <= 100).take(100).collect();
    let (enabled, max_concurrent) = sqlx::query_as::<_, (bool, i32)>(
        "INSERT INTO ai_workers (id, kind, models, ollama_version, worker_version, status_message, last_heartbeat_at,
                                 task_types, capabilities)
         VALUES ($1, $2, $3, $4, $5, $6, NOW(), $7, $8)
         ON CONFLICT (id) DO UPDATE SET kind = EXCLUDED.kind, models = EXCLUDED.models,
             ollama_version = EXCLUDED.ollama_version, worker_version = EXCLUDED.worker_version,
             status_message = EXCLUDED.status_message, last_heartbeat_at = NOW(), updated_at = NOW(),
             task_types = EXCLUDED.task_types, capabilities = EXCLUDED.capabilities
         RETURNING enabled, max_concurrent",
    )
    .bind(&cred.id)
    .bind(&cred.kind)
    .bind(&models)
    .bind(hb.ollama_version.map(|v| v.chars().take(50).collect::<String>()))
    .bind(hb.worker_version.map(|v| v.chars().take(50).collect::<String>()))
    .bind(hb.status_message.map(|v| v.chars().take(500).collect::<String>()))
    .bind(clean_task_types(&hb.task_types))
    .bind(clean_capabilities(&hb.capabilities))
    .fetch_one(pool)
    .await?;
    // Extend leases of tasks this worker still runs (bounded by the timeout).
    let held = sqlx::query_scalar::<_, Uuid>(
        "UPDATE ai_tasks SET lease_expires_at = LEAST(NOW() + make_interval(secs => $3),
                                                     claimed_at + make_interval(secs => timeout_secs + 30))
         WHERE worker_id = $1 AND status = 'running' AND id = ANY($2) RETURNING id",
    )
    .bind(&cred.id)
    .bind(&hb.running)
    .bind(LEASE_SECS as f64)
    .fetch_all(pool)
    .await?;
    let revoked = hb.running.into_iter().filter(|id| !held.contains(id)).collect();
    let paused = effective(pool).await?.paused;
    Ok(HeartbeatReply { enabled, paused, max_concurrent, revoked })
}

#[derive(Debug, Serialize, FromRow)]
pub struct Claimed {
    pub id: Uuid,
    pub lease_token: Uuid,
    /// Complete Ollama `/api/chat` request body.
    pub payload: Value,
    pub timeout_secs: i32,
    pub model: Option<String>,
}

/// Claim up to `wanted` tasks for this worker, atomically (SKIP LOCKED: a
/// task can never be claimed by two workers), honouring each task's
/// routing policy, preferred worker, allowed workers and model.
pub async fn claim(pool: &PgPool, cred: &WorkerCred, wanted: i64) -> Result<Vec<Claimed>, sqlx::Error> {
    if effective(pool).await?.paused {
        return Ok(Vec::new());
    }
    let Some((enabled, max_concurrent)) = sqlx::query_as::<_, (bool, i32)>("SELECT enabled, max_concurrent FROM ai_workers WHERE id = $1")
        .bind(&cred.id)
        .fetch_optional(pool)
        .await?
    else {
        return Ok(Vec::new()); // heartbeat first
    };
    let running = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM ai_tasks WHERE worker_id = $1 AND status = 'running'")
        .bind(&cred.id)
        .fetch_one(pool)
        .await?;
    let slots = wanted.min(i64::from(max_concurrent) - running);
    if !enabled || slots <= 0 {
        return Ok(Vec::new());
    }
    // A worker of kind K is "free" for task c when it is online, can run
    // c's model, is allowed, and has spare capacity.
    let free = |alias: &str, extra: &str| {
        format!(
            "EXISTS (SELECT 1 FROM ai_workers {alias} WHERE {online} {extra}
                AND (c.model IS NULL OR c.model = ANY({alias}.models))
                AND (cardinality(c.allowed_workers) = 0 OR {alias}.id = ANY(c.allowed_workers))
                AND (cardinality({alias}.task_types) = 0 OR c.purpose = ANY({alias}.task_types))
                AND (SELECT COUNT(*) FROM ai_tasks r WHERE r.worker_id = {alias}.id AND r.status = 'running') < {alias}.max_concurrent)",
            online = ONLINE.replace("w.", &format!("{alias}.")),
        )
    };
    let sql = format!(
        "UPDATE ai_tasks t SET status = 'running', worker_id = $1, lease_token = gen_random_uuid(), claimed_at = NOW(),
                lease_expires_at = NOW() + make_interval(secs => LEAST($4::float8, t.timeout_secs + 30)),
                attempts = t.attempts + 1, updated_at = NOW()
         WHERE t.id IN (
            SELECT c.id FROM ai_tasks c
            WHERE c.status = 'pending'
              AND (c.model IS NULL OR c.model = ANY($3))
              AND (cardinality(c.allowed_workers) = 0 OR $1 = ANY(c.allowed_workers))
              AND (cardinality($6::text[]) = 0 OR c.purpose = ANY($6))
              AND (c.preferred_worker IS NULL OR c.preferred_worker = $1 OR NOT {preferred_free})
              AND (c.policy = 'any_available'
                   OR (c.policy = 'local_only' AND $2 = 'local')
                   OR (c.policy = 'cloud_only' AND $2 = 'cloud')
                   OR (c.policy = 'cloud_preferred' AND ($2 = 'cloud' OR NOT {cloud_free}))
                   OR (c.policy = 'local_preferred' AND ($2 = 'local' OR NOT {local_free})))
            ORDER BY c.priority DESC, c.created_at
            LIMIT $5
            FOR UPDATE SKIP LOCKED)
         RETURNING t.id, t.lease_token, t.payload, t.timeout_secs, t.model",
        preferred_free = free("p", "AND p.id = c.preferred_worker"),
        cloud_free = free("o", "AND o.kind = 'cloud'"),
        local_free = free("o", "AND o.kind = 'local'"),
    );
    let (models, task_types) = sqlx::query_as::<_, (Vec<String>, Vec<String>)>("SELECT models, task_types FROM ai_workers WHERE id = $1")
        .bind(&cred.id)
        .fetch_one(pool)
        .await?;
    sqlx::query_as::<_, Claimed>(&sql)
        .bind(&cred.id)
        .bind(&cred.kind)
        .bind(&models)
        .bind(LEASE_SECS as f64)
        .bind(slots)
        .bind(&task_types)
        .fetch_all(pool)
        .await
}

#[derive(Debug, Deserialize)]
pub struct TaskResult {
    pub lease_token: Uuid,
    /// The worker reached Ollama and got an HTTP answer (any status).
    pub ok: bool,
    pub status_code: Option<u16>,
    pub response: Option<Value>,
    pub error: Option<String>,
    /// For `ok = false`: the error is transient (Ollama down, timeout) and
    /// another attempt may succeed.
    #[serde(default)]
    pub retryable: bool,
}

#[derive(Debug, Serialize)]
pub struct SubmitReply {
    /// completed | failed | pending (re-queued for another attempt)
    pub status: String,
    /// The same result was already recorded (idempotent resubmission).
    pub duplicate: bool,
}

pub enum SubmitError {
    /// The lease was reassigned (expired) — the result is discarded.
    Stale,
    Db(sqlx::Error),
}

/// Record a worker's result. Accepted only with the current lease token;
/// resubmitting the same result is a no-op.
pub async fn submit(pool: &PgPool, cred: &WorkerCred, task: Uuid, r: TaskResult) -> Result<SubmitReply, SubmitError> {
    let db = SubmitError::Db;
    let error: Option<String> = r.error.map(|e| e.chars().take(2000).collect());
    let status = sqlx::query_scalar::<_, String>(
        "UPDATE ai_tasks SET
            status = CASE WHEN $4 THEN 'completed'
                          WHEN $5 AND attempts < max_attempts THEN 'pending' ELSE 'failed' END,
            result = CASE WHEN $4 THEN $6::jsonb ELSE NULL END,
            result_status = $7::int,
            error = $8::text,
            completed_at = CASE WHEN $4 OR NOT ($5 AND attempts < max_attempts) THEN NOW() ELSE NULL END,
            worker_id = CASE WHEN NOT $4 AND $5 AND attempts < max_attempts THEN NULL ELSE worker_id END,
            lease_token = CASE WHEN NOT $4 AND $5 AND attempts < max_attempts THEN NULL ELSE lease_token END,
            lease_expires_at = NULL, updated_at = NOW()
         WHERE id = $1 AND worker_id = $2 AND lease_token = $3 AND status = 'running'
         RETURNING status",
    )
    .bind(task)
    .bind(&cred.id)
    .bind(r.lease_token)
    .bind(r.ok)
    .bind(r.retryable)
    .bind(&r.response)
    .bind(r.status_code.map(i32::from))
    .bind(&error)
    .fetch_optional(pool)
    .await
    .map_err(db)?;
    match status {
        Some(status) => {
            let column = match status.as_str() {
                "completed" => Some("tasks_completed"),
                "failed" => Some("tasks_failed"),
                _ => None,
            };
            if let Some(column) = column {
                sqlx::query(&format!("UPDATE ai_workers SET {column} = {column} + 1 WHERE id = $1"))
                    .bind(&cred.id)
                    .execute(pool)
                    .await
                    .map_err(db)?;
            }
            Ok(SubmitReply { status, duplicate: false })
        }
        None => {
            // Same token already finalized → idempotent success.
            let done = sqlx::query_scalar::<_, String>(
                "SELECT status FROM ai_tasks WHERE id = $1 AND worker_id = $2 AND lease_token = $3
                   AND status IN ('completed', 'failed')",
            )
            .bind(task)
            .bind(&cred.id)
            .bind(r.lease_token)
            .fetch_optional(pool)
            .await
            .map_err(db)?;
            done.map(|status| SubmitReply { status, duplicate: true }).ok_or(SubmitError::Stale)
        }
    }
}

/// Give a task back (worker shutting down) without counting the attempt.
pub async fn release(pool: &PgPool, cred: &WorkerCred, task: Uuid, lease_token: Uuid) -> Result<bool, sqlx::Error> {
    Ok(sqlx::query(
        "UPDATE ai_tasks SET status = 'pending', worker_id = NULL, lease_token = NULL, lease_expires_at = NULL,
                attempts = GREATEST(attempts - 1, 0), updated_at = NOW()
         WHERE id = $1 AND worker_id = $2 AND lease_token = $3 AND status = 'running'",
    )
    .bind(task)
    .bind(&cred.id)
    .bind(lease_token)
    .execute(pool)
    .await?
    .rows_affected()
        == 1)
}

/// Watchdog: expired leases go back to the queue (or fail after the last
/// attempt); tasks nobody is waiting for any more are cancelled.
pub async fn recover(pool: &PgPool) -> Result<u64, sqlx::Error> {
    let expired = sqlx::query(
        "UPDATE ai_tasks SET
            status = CASE WHEN attempts >= max_attempts THEN 'failed' ELSE 'pending' END,
            error = 'Worker lease expired (worker offline, stopped or over the time limit)',
            completed_at = CASE WHEN attempts >= max_attempts THEN NOW() ELSE NULL END,
            worker_id = CASE WHEN attempts >= max_attempts THEN worker_id ELSE NULL END,
            lease_token = CASE WHEN attempts >= max_attempts THEN lease_token ELSE NULL END,
            lease_expires_at = NULL, updated_at = NOW()
         WHERE status = 'running' AND lease_expires_at < NOW()",
    )
    .execute(pool)
    .await?
    .rows_affected();
    let orphaned = sqlx::query(
        "UPDATE ai_tasks SET status = 'cancelled', error = 'Abandoned: nobody is waiting for this result any more',
                completed_at = NOW(), updated_at = NOW()
         WHERE status IN ('pending', 'running')
           AND created_at < NOW() - make_interval(secs => (timeout_secs + 30) * max_attempts + $1)",
    )
    .bind((QUEUE_WAIT_SECS + 600) as f64)
    .execute(pool)
    .await?
    .rows_affected();
    // Retention (audit A-06): prompts and responses contain a user's job and
    // career text. Keep them only while useful for troubleshooting.
    sqlx::query(
        "UPDATE ai_tasks SET payload = '{}'::jsonb, result = NULL, updated_at = NOW()
         WHERE status IN ('completed', 'failed', 'cancelled')
           AND completed_at < NOW() - make_interval(days => $1)
           AND payload <> '{}'::jsonb",
    )
    .bind(AI_TASK_RETENTION_DAYS)
    .execute(pool)
    .await?;
    Ok(expired + orphaned)
}

/// Days a finished task keeps its prompt and response (then they are cleared;
/// the task row with its metadata stays for the Operations history).
pub const AI_TASK_RETENTION_DAYS: i32 = 7;

// ---------------------------------------------------------------------------
// Operations page
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize, FromRow)]
pub struct WorkerView {
    pub id: String,
    pub kind: String,
    pub enabled: bool,
    pub online: bool,
    pub max_concurrent: i32,
    pub models: Vec<String>,
    pub ollama_version: Option<String>,
    pub worker_version: Option<String>,
    pub last_heartbeat_at: Option<DateTime<Utc>>,
    pub status_message: Option<String>,
    pub tasks_completed: i64,
    pub tasks_failed: i64,
    pub running: i64,
    pub current_task: Option<Value>,
    /// env (AI_WORKERS) | provisioned (UI, hash stored) | revoked
    pub credential: String,
    /// Task purposes accepted (empty = all) and advertised hardware.
    pub task_types: Vec<String>,
    pub capabilities: Value,
    /// Processing history over the last 24 hours.
    pub completed_24h: i64,
    pub failed_24h: i64,
    pub avg_seconds_24h: Option<f64>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct TaskView {
    pub id: Uuid,
    pub purpose: String,
    pub job_id: Option<Uuid>,
    pub status: String,
    pub policy: String,
    pub model: Option<String>,
    pub priority: i32,
    pub worker_id: Option<String>,
    pub attempts: i32,
    pub max_attempts: i32,
    pub error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub claimed_at: Option<DateTime<Utc>>,
    pub completed_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize)]
pub struct Overview {
    /// direct | workers
    pub execution: &'static str,
    pub ai_configured: bool,
    pub ai_available: bool,
    pub settings: Effective,
    pub workers: Vec<WorkerView>,
    /// Worker ids in AI_WORKERS that never connected.
    pub configured_not_seen: Vec<String>,
    pub counts: Value,
    pub recent: Vec<TaskView>,
    pub failed: Vec<TaskView>,
    /// Job analyses waiting (the job queue, not individual model calls).
    pub analyses_waiting: i64,
}

const TASK_COLUMNS: &str = "id, purpose, job_id, status, policy, model, priority, worker_id, attempts, max_attempts,
    error, created_at, claimed_at, completed_at";

pub async fn overview(pool: &PgPool) -> Result<Overview, sqlx::Error> {
    let workers = sqlx::query_as::<_, WorkerView>(&format!(
        "SELECT w.id, w.kind, w.enabled, ({ONLINE}) AS online, w.max_concurrent, w.models, w.ollama_version,
                w.worker_version, w.last_heartbeat_at, w.status_message, w.tasks_completed, w.tasks_failed,
                (SELECT COUNT(*) FROM ai_tasks r WHERE r.worker_id = w.id AND r.status = 'running') AS running,
                (SELECT jsonb_build_object('id', r.id, 'purpose', r.purpose, 'model', r.model, 'claimed_at', r.claimed_at)
                 FROM ai_tasks r WHERE r.worker_id = w.id AND r.status = 'running' ORDER BY r.claimed_at LIMIT 1) AS current_task,
                CASE WHEN w.secret_hash IS NOT NULL THEN 'provisioned'
                     WHEN w.provisioned_at IS NOT NULL THEN 'revoked' ELSE 'env' END AS credential,
                w.task_types, w.capabilities,
                COALESCE(h.completed, 0) AS completed_24h, COALESCE(h.failed, 0) AS failed_24h, h.avg_seconds AS avg_seconds_24h
         FROM ai_workers w
         LEFT JOIN LATERAL (
             SELECT COUNT(*) FILTER (WHERE t.status = 'completed') AS completed,
                    COUNT(*) FILTER (WHERE t.status = 'failed') AS failed,
                    (AVG(EXTRACT(EPOCH FROM (t.completed_at - t.claimed_at))) FILTER (WHERE t.status = 'completed'))::float8 AS avg_seconds
             FROM ai_tasks t WHERE t.worker_id = w.id AND t.completed_at > NOW() - INTERVAL '24 hours'
         ) h ON TRUE
         ORDER BY w.kind, w.id"
    ))
    .fetch_all(pool)
    .await?;
    let configured_not_seen = worker_creds()
        .iter()
        .filter(|c| !workers.iter().any(|w| w.id == c.id))
        .map(|c| c.id.clone())
        .collect();
    let counts = sqlx::query_scalar::<_, Value>(
        "SELECT jsonb_build_object(
            'pending', COUNT(*) FILTER (WHERE status = 'pending'),
            'running', COUNT(*) FILTER (WHERE status = 'running'),
            'completed_24h', COUNT(*) FILTER (WHERE status = 'completed' AND completed_at > NOW() - INTERVAL '24 hours'),
            'failed_24h', COUNT(*) FILTER (WHERE status = 'failed' AND completed_at > NOW() - INTERVAL '24 hours'),
            'cancelled_24h', COUNT(*) FILTER (WHERE status = 'cancelled' AND completed_at > NOW() - INTERVAL '24 hours'))
         FROM ai_tasks",
    )
    .fetch_one(pool)
    .await?;
    let recent = sqlx::query_as::<_, TaskView>(&format!("SELECT {TASK_COLUMNS} FROM ai_tasks ORDER BY created_at DESC LIMIT 30"))
        .fetch_all(pool)
        .await?;
    let failed = sqlx::query_as::<_, TaskView>(&format!(
        "SELECT {TASK_COLUMNS} FROM ai_tasks WHERE status IN ('failed', 'cancelled') ORDER BY completed_at DESC NULLS LAST LIMIT 20"
    ))
    .fetch_all(pool)
    .await?;
    let analyses_waiting = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM jobs WHERE analysis_status IN ('pending', 'running')")
        .fetch_one(pool)
        .await?;
    Ok(Overview {
        execution: if workers_mode() { "workers" } else { "direct" },
        ai_configured: crate::jobs::ollama::config().is_some(),
        ai_available: ai_available().await,
        settings: effective(pool).await?,
        workers,
        configured_not_seen,
        counts,
        recent,
        failed,
        analyses_waiting,
    })
}

pub async fn update_worker(pool: &PgPool, id: &str, enabled: Option<bool>, max_concurrent: Option<i32>) -> Result<bool, sqlx::Error> {
    Ok(sqlx::query(
        "UPDATE ai_workers SET enabled = COALESCE($2, enabled), max_concurrent = COALESCE($3, max_concurrent), updated_at = NOW()
         WHERE id = $1",
    )
    .bind(id)
    .bind(enabled)
    .bind(max_concurrent.map(|m| m.clamp(1, 16)))
    .execute(pool)
    .await?
    .rows_affected()
        == 1)
}

/// The job whose analysis produced a failed task (for "retry" on the ops page).
pub async fn task_job(pool: &PgPool, id: Uuid) -> Result<Option<Option<Uuid>>, sqlx::Error> {
    sqlx::query_scalar::<_, Option<Uuid>>("SELECT job_id FROM ai_tasks WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_worker_credentials_strictly() {
        let secret = "s".repeat(40);
        let creds = parse_workers(&format!("oracle-1:cloud:{secret}, windows-pc:local:{secret}, bad:gpu:{secret}, short:local:abc, x y:local:{secret}"));
        let ids: Vec<&str> = creds.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, vec!["oracle-1", "windows-pc"]);
        assert_eq!(creds[1].kind, "local");
    }

    #[test]
    fn secrets_with_colons_are_kept_whole() {
        let creds = parse_workers("w1:cloud:abc:def:0123456789012345678901234567890");
        assert_eq!(creds.len(), 1);
        assert_eq!(creds[0].secret, "abc:def:0123456789012345678901234567890");
    }

    #[test]
    fn constant_time_compare() {
        assert!(ct_eq("abc", "abc"));
        assert!(!ct_eq("abc", "abd"));
        assert!(!ct_eq("abc", "abcd"));
        assert!(!ct_eq("", "a"));
    }

    #[test]
    fn strict_policies_name_a_kind() {
        assert_eq!(policy_kind("local_only"), Some("local"));
        assert_eq!(policy_kind("cloud_only"), Some("cloud"));
        assert_eq!(policy_kind("cloud_preferred"), None);
        assert!(POLICIES.iter().all(|p| valid_policy(p)));
    }
}
