//! `GET /api/v1/system` (authenticated): which backend, which database and
//! which AI workers this frontend is talking to. No credentials, hosts of
//! private services or secrets are returned.

use axum::{Json, extract::State};
use serde::Serialize;
use uuid::Uuid;

use crate::{
    auth::{AdminUser, CurrentUser},
    errors::app_error::AppError,
    state::AppState,
};

/// `DEPLOYMENT_NAME` (e.g. "Oracle Cloud", "Local PC"); defaults from APP_ENV.
pub fn deployment_name() -> String {
    std::env::var("DEPLOYMENT_NAME")
        .ok()
        .map(|v| v.trim().chars().take(60).collect::<String>())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| {
            match std::env::var("APP_ENV").unwrap_or_default().trim().to_ascii_lowercase().as_str() {
                "production" => "Production".into(),
                _ => "Local development".into(),
            }
        })
}

/// "local" when DATABASE_URL points at this machine, otherwise "remote".
/// The URL itself (credentials, host) is never returned.
fn database_location() -> &'static str {
    let url = std::env::var("DATABASE_URL").unwrap_or_default();
    let host = url.split('@').nth(1).unwrap_or("").split(['/', ':', '?']).next().unwrap_or("");
    if matches!(host, "localhost" | "127.0.0.1" | "::1" | "[::1]") || host.is_empty() { "local" } else { "remote" }
}

#[derive(Debug, Serialize)]
pub struct DatabaseInfo {
    /// DATABASE_LABEL or a default ("Local PostgreSQL" / "PostgreSQL").
    pub label: String,
    pub name: String,
    /// Stable id of this database (system_meta): different backends show
    /// different ids — their data is separate and never merged.
    pub database_id: Option<Uuid>,
    /// local | remote (relative to the backend server)
    pub location: &'static str,
    pub latest_migration: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct WorkerSummary {
    pub id: String,
    pub kind: String,
    pub online: bool,
    pub enabled: bool,
    pub models: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct SystemInfo {
    pub deployment: String,
    pub environment: String,
    pub version: &'static str,
    pub database: DatabaseInfo,
    /// direct | workers
    pub ai_execution: &'static str,
    /// Routing policy for new AI tasks on THIS backend (independent of
    /// which backend the frontend selects).
    pub ai_policy: String,
    pub ai_available: bool,
    pub ollama_model: Option<String>,
    pub workers: Vec<WorkerSummary>,
    /// Hard switch (environment / profile): false = this backend runs no AI.
    pub ai_execution_enabled: bool,
    /// Online provider kill switch (ONLINE_AI_ENABLED).
    pub online_ai_enabled: bool,
    pub deployment_profile: ProfileSummary,
    /// Effective intelligence mode (rules_only when AI execution is off).
    pub intelligence_mode: &'static str,
    /// What administrators configured (may differ from the effective mode).
    pub configured_intelligence_mode: &'static str,
}

/// Public part of the deployment profile (label and description only).
#[derive(Debug, Serialize)]
pub struct ProfileSummary {
    pub id: Option<&'static str>,
    pub label: &'static str,
    pub summary: &'static str,
}

pub async fn info(State(state): State<AppState>, _user: CurrentUser) -> Result<Json<SystemInfo>, AppError> {
    let db = |e: sqlx::Error| AppError::internal(e);
    let name = sqlx::query_scalar::<_, String>("SELECT current_database()")
        .fetch_one(&state.db)
        .await
        .map_err(db)?;
    let database_id = sqlx::query_scalar::<_, Uuid>("SELECT database_id FROM system_meta WHERE id = 1")
        .fetch_optional(&state.db)
        .await
        .map_err(db)?;
    let latest_migration = sqlx::query_scalar::<_, i64>("SELECT MAX(version) FROM _sqlx_migrations WHERE success")
        .fetch_optional(&state.db)
        .await
        .ok()
        .flatten();
    let rows = sqlx::query_as::<_, (String, String, bool, bool, Vec<String>)>(
        "SELECT id, kind, (enabled AND last_heartbeat_at > NOW() - INTERVAL '45 seconds') AS online, enabled, models
         FROM ai_workers ORDER BY kind, id",
    )
    .fetch_all(&state.db)
    .await
    .map_err(db)?;
    let policy = crate::ai::effective(&state.db).await.map_err(db)?.policy;
    let location = database_location();
    Ok(Json(SystemInfo {
        deployment: deployment_name(),
        environment: std::env::var("APP_ENV").unwrap_or_else(|_| "development".into()),
        version: env!("CARGO_PKG_VERSION"),
        database: DatabaseInfo {
            label: std::env::var("DATABASE_LABEL")
                .ok()
                .map(|v| v.trim().chars().take(60).collect::<String>())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| if location == "local" { "Local PostgreSQL".into() } else { "PostgreSQL".into() }),
            name,
            database_id,
            location,
            latest_migration,
        },
        ai_execution: if crate::ai::workers_mode() { "workers" } else { "direct" },
        ai_policy: policy,
        ai_available: crate::ai::ai_available().await,
        ollama_model: crate::jobs::ollama::config().map(|c| c.model),
        workers: rows
            .into_iter()
            .map(|(id, kind, online, enabled, models)| WorkerSummary { id, kind, online, enabled, models })
            .collect(),
        ai_execution_enabled: crate::config::deployment::ai_execution_enabled(),
        online_ai_enabled: crate::ai::gateway::online_enabled(),
        deployment_profile: {
            let p = crate::config::deployment::view();
            ProfileSummary { id: p.id, label: p.label, summary: p.summary }
        },
        intelligence_mode: crate::ai::policy::mode().id(),
        configured_intelligence_mode: crate::ai::policy::configured_mode().id(),
    }))
}

// ---------------------------------------------------------------------------
// Diagnostics (administrators only)
// ---------------------------------------------------------------------------

/// A value read from the running system right now.
#[derive(Debug, Serialize)]
pub struct Measured<T: Serialize> {
    pub value: T,
    /// Always "measured": the UI labels these differently from configuration.
    pub source: &'static str,
}

fn measured<T: Serialize>(value: T) -> Measured<T> {
    Measured { value, source: "measured" }
}

#[derive(Debug, Serialize)]
pub struct DbDiagnostics {
    pub connected: Measured<bool>,
    pub round_trip_ms: Option<Measured<u64>>,
    pub pool_open: Measured<u32>,
    pub pool_idle: Measured<usize>,
    pub size_bytes: Option<Measured<i64>>,
    pub latest_migration: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct AiDiagnostics {
    pub execution_enabled: bool,
    pub execution_source: &'static str,
    /// direct | workers (only meaningful when execution is enabled)
    pub mode: &'static str,
    pub ai_enabled_setting: bool,
    pub ollama_model_configured: bool,
    pub online_kill_switch: bool,
    /// Online providers enabled with a key and a default model (ids only).
    pub online_providers_ready: Vec<String>,
    pub available_now: Measured<bool>,
    pub workers_online: Measured<i64>,
    pub tasks_pending: Measured<i64>,
}

#[derive(Debug, Serialize)]
pub struct SchedulerDiagnostics {
    pub discovery_enabled: bool,
    pub discovery_times_ist: Vec<String>,
    /// This instance holds the scheduler lock (runs discovery and analysis).
    pub leader: Measured<bool>,
    pub last_cycle_status: Option<String>,
    pub last_cycle_started_at: Option<chrono::DateTime<chrono::Utc>>,
    pub last_cycle_completed_at: Option<chrono::DateTime<chrono::Utc>>,
    pub searches_running: Measured<i64>,
    pub analyses_waiting: Measured<i64>,
}

#[derive(Debug, Serialize)]
pub struct StorageDiagnostics {
    /// database | filesystem | misconfigured
    pub backend: String,
    pub problem: Option<String>,
    /// Filesystem storage: the directory exists and accepts a write.
    pub writable: Option<Measured<bool>>,
}

/// Process and host memory, read from /proc on Linux only. `None`
/// elsewhere: nothing is estimated or invented.
#[derive(Debug, Serialize)]
pub struct MemoryDiagnostics {
    pub process_rss_bytes: Option<Measured<u64>>,
    pub host_total_bytes: Option<Measured<u64>>,
    pub host_available_bytes: Option<Measured<u64>>,
    pub swap_total_bytes: Option<Measured<u64>>,
    pub swap_free_bytes: Option<Measured<u64>>,
    pub note: &'static str,
}

#[derive(Debug, Serialize)]
pub struct Diagnostics {
    pub checked_at: chrono::DateTime<chrono::Utc>,
    pub version: &'static str,
    pub profile: crate::config::deployment::ProfileView,
    pub tokio_worker_threads: Option<String>,
    pub database: DbDiagnostics,
    pub ai: AiDiagnostics,
    pub scheduler: SchedulerDiagnostics,
    pub storage: StorageDiagnostics,
    pub memory: MemoryDiagnostics,
    /// Vector index across all users (counts only).
    pub vectors: crate::vectors::VectorStatus,
}

/// `/proc/meminfo` / `/proc/self/status` value in kB → bytes.
pub fn proc_kb(text: &str, key: &str) -> Option<u64> {
    text.lines()
        .find_map(|l| l.strip_prefix(key)?.strip_prefix(':'))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|n| n.parse::<u64>().ok())
        .map(|kb| kb * 1024)
}

fn memory() -> MemoryDiagnostics {
    let status = std::fs::read_to_string("/proc/self/status").ok();
    let meminfo = std::fs::read_to_string("/proc/meminfo").ok();
    let m = |text: &Option<String>, key: &str| text.as_deref().and_then(|t| proc_kb(t, key)).map(measured);
    MemoryDiagnostics {
        process_rss_bytes: m(&status, "VmRSS"),
        host_total_bytes: m(&meminfo, "MemTotal"),
        host_available_bytes: m(&meminfo, "MemAvailable"),
        swap_total_bytes: m(&meminfo, "SwapTotal"),
        swap_free_bytes: m(&meminfo, "SwapFree"),
        note: "Read from /proc on Linux. Inside a container the host values are the container's view; empty on other systems.",
    }
}

async fn storage() -> StorageDiagnostics {
    match crate::storage::backend() {
        Ok(crate::storage::Backend::Database) => StorageDiagnostics { backend: "database".into(), problem: None, writable: None },
        Ok(crate::storage::Backend::Filesystem(dir)) => {
            // Create and remove a probe file (no user data involved).
            let probe = dir.join(format!(".jsos-probe-{}", Uuid::new_v4()));
            let ok = tokio::fs::write(&probe, b"ok").await.is_ok();
            let _ = tokio::fs::remove_file(&probe).await;
            StorageDiagnostics {
                backend: "filesystem".into(),
                problem: (!ok).then(|| "The storage directory is missing or not writable".to_string()),
                writable: Some(measured(ok)),
            }
        }
        // Object storage: configuration only (a probe would create objects
        // in the bucket on every page view).
        Ok(crate::storage::Backend::Object(cfg)) => {
            StorageDiagnostics { backend: format!("object (bucket {})", cfg.bucket()), problem: None, writable: None }
        }
        Err(e) => StorageDiagnostics { backend: "misconfigured".into(), problem: Some(e.to_string()), writable: None },
    }
}

/// `GET /api/v1/system/diagnostics` (administrators). Live checks are
/// labelled `measured`; everything else is configuration. No connection
/// strings, hosts, keys, user identities or career data are returned.
pub async fn diagnostics(State(state): State<AppState>, _admin: AdminUser) -> Result<Json<Diagnostics>, AppError> {
    let started = std::time::Instant::now();
    let connected = sqlx::query("SELECT 1").execute(&state.db).await.is_ok();
    let round_trip = connected.then(|| measured(started.elapsed().as_millis().min(u64::MAX as u128) as u64));
    let scalar = |sql: &'static str| {
        let db = state.db.clone();
        async move { sqlx::query_scalar::<_, i64>(sql).fetch_one(&db).await.ok() }
    };
    let size = scalar("SELECT pg_database_size(current_database())").await;
    let latest_migration = scalar("SELECT MAX(version) FROM _sqlx_migrations WHERE success").await;
    let workers_online = scalar("SELECT COUNT(*) FROM ai_workers WHERE enabled AND last_heartbeat_at > NOW() - INTERVAL '45 seconds'").await;
    let tasks_pending = scalar("SELECT COUNT(*) FROM ai_tasks WHERE status = 'pending'").await;
    let searches_running = scalar("SELECT COUNT(*) FROM job_search_runs WHERE status = 'running'").await;
    let analyses_waiting = scalar("SELECT COUNT(*) FROM jobs WHERE analysis_status IN ('pending', 'running')").await;
    let last_cycle = sqlx::query_as::<_, (String, chrono::DateTime<chrono::Utc>, Option<chrono::DateTime<chrono::Utc>>)>(
        "SELECT status, started_at, completed_at FROM discovery_cycles ORDER BY started_at DESC LIMIT 1",
    )
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten();

    let profile = crate::config::deployment::view();
    let ready: Vec<String> = if profile.ai_execution_enabled && crate::ai::gateway::online_enabled() {
        crate::ai::gateway::TARGETS
            .iter()
            .filter_map(|id| crate::ai::gateway::provider(id))
            .filter(|p| p.enabled && p.has_key() && p.default_model.is_some())
            .map(|p| p.id.clone())
            .collect()
    } else {
        Vec::new()
    };
    Ok(Json(Diagnostics {
        checked_at: chrono::Utc::now(),
        version: env!("CARGO_PKG_VERSION"),
        tokio_worker_threads: std::env::var("TOKIO_WORKER_THREADS").ok().filter(|v| v.trim().parse::<u16>().is_ok()),
        database: DbDiagnostics {
            connected: measured(connected),
            round_trip_ms: round_trip,
            pool_open: measured(state.db.size()),
            pool_idle: measured(state.db.num_idle()),
            size_bytes: size.map(measured),
            latest_migration,
        },
        ai: AiDiagnostics {
            execution_enabled: profile.ai_execution_enabled,
            execution_source: profile.ai_execution_source,
            mode: if crate::ai::workers_mode() { "workers" } else { "direct" },
            ai_enabled_setting: crate::config::settings::get_bool("AI_ENABLED", true),
            ollama_model_configured: crate::config::settings::get("OLLAMA_MODEL").is_some(),
            online_kill_switch: crate::ai::gateway::online_enabled(),
            online_providers_ready: ready,
            available_now: measured(crate::ai::ai_available().await),
            workers_online: measured(workers_online.unwrap_or(0)),
            tasks_pending: measured(tasks_pending.unwrap_or(0)),
        },
        scheduler: SchedulerDiagnostics {
            discovery_enabled: crate::jobs::discovery::enabled(),
            discovery_times_ist: crate::jobs::discovery::schedule_times().iter().map(|t| t.format("%H:%M").to_string()).collect(),
            leader: measured(crate::infrastructure::leader::is_leader()),
            last_cycle_status: last_cycle.as_ref().map(|c| c.0.clone()),
            last_cycle_started_at: last_cycle.as_ref().map(|c| c.1),
            last_cycle_completed_at: last_cycle.and_then(|c| c.2),
            searches_running: measured(searches_running.unwrap_or(0)),
            analyses_waiting: measured(analyses_waiting.unwrap_or(0)),
        },
        storage: storage().await,
        memory: memory(),
        vectors: crate::vectors::status(&state.db, None).await,
        profile,
    }))
}

#[cfg(test)]
mod tests {
    use super::proc_kb;

    #[test]
    fn reads_proc_values_in_bytes() {
        let meminfo = "MemTotal:        2014312 kB\nMemAvailable:     812000 kB\nSwapTotal: 0 kB\n";
        assert_eq!(proc_kb(meminfo, "MemTotal"), Some(2014312 * 1024));
        assert_eq!(proc_kb(meminfo, "MemAvailable"), Some(812000 * 1024));
        assert_eq!(proc_kb(meminfo, "SwapTotal"), Some(0));
        assert_eq!(proc_kb(meminfo, "SwapFree"), None);
        assert_eq!(proc_kb("VmRSSx: 5 kB", "VmRSS"), None, "exact key only");
    }
}
