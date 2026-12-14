//! HTTP API for automated discovery status (Milestone 3). Read-mostly: the
//! scheduler runs discovery on its own; "run now" and "retry failed sources"
//! are conveniences.

use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{
    auth::{AdminUser, CurrentUser},
    errors::app_error::AppError,
    jobs::discovery::{self, Cycle, CycleError, ProviderStatus},
    state::AppState,
};

#[derive(Debug, Serialize)]
pub struct DiscoveryStatus {
    pub enabled: bool,
    pub timezone: &'static str,
    /// Daily run times, "HH:MM" in IST.
    pub schedule: Vec<String>,
    pub running: Option<Cycle>,
    /// Most recent finished cycle.
    pub last: Option<Cycle>,
    pub last_success_at: Option<DateTime<Utc>>,
    pub next_scheduled_at: Option<DateTime<Utc>>,
    /// Feed providers and their readiness (env variable names only, never values).
    pub providers: Vec<ProviderStatus>,
}

fn db(error: sqlx::Error) -> AppError {
    AppError::internal(error)
}

/// Replace a cycle's totals with the caller's own share (other users'
/// counts and errors are never shown).
async fn scoped(state: &AppState, user: uuid::Uuid, mut cycle: Cycle) -> Result<Cycle, AppError> {
    let mine = sqlx::query_as::<_, (i64, i64, i64, Vec<String>)>(
        "SELECT COUNT(*), COALESCE(SUM(inserted), 0), COALESCE(SUM(updated), 0),
                COALESCE(ARRAY(SELECT DISTINCT e->>'source' FROM job_search_runs r2,
                         jsonb_array_elements(r2.source_results) e
                         WHERE r2.id = ANY($1) AND r2.user_id = $2 AND e->>'status' = 'failed'), '{}')
         FROM job_search_runs WHERE id = ANY($1) AND user_id = $2",
    )
    .bind(&cycle.run_ids)
    .bind(user)
    .fetch_one(&state.db)
    .await
    .map_err(db)?;
    cycle.profiles_completed = mine.0 as i32;
    cycle.new_jobs = mine.1 as i32;
    cycle.updated_jobs = mine.2 as i32;
    cycle.source_errors = serde_json::json!(mine.3.iter().map(|s| serde_json::json!({ "source": s, "error": "failed" })).collect::<Vec<_>>());
    cycle.failed_sources = mine.3;
    cycle.run_ids.clear();
    cycle.error = None;
    Ok(cycle)
}

/// `GET /api/v1/discovery/status` — schedule, providers and the caller's own
/// results from the latest cycles.
pub async fn status(State(state): State<AppState>, user: CurrentUser) -> Result<Json<DiscoveryStatus>, AppError> {
    let cycles = discovery::list_cycles(&state.db, 20).await.map_err(db)?;
    let running = match cycles.iter().find(|c| c.status == "running").cloned() {
        Some(c) => Some(scoped(&state, user.id, c).await?),
        None => None,
    };
    let last = match cycles.iter().find(|c| c.status != "running").cloned() {
        Some(c) => Some(scoped(&state, user.id, c).await?),
        None => None,
    };
    let last_success_at = cycles
        .iter()
        .find(|c| c.status == "completed" || c.status == "partial")
        .and_then(|c| c.completed_at);
    let times = discovery::schedule_times();
    Ok(Json(DiscoveryStatus {
        enabled: discovery::enabled(),
        timezone: "Asia/Kolkata (IST)",
        schedule: times.iter().map(|t| t.format("%H:%M").to_string()).collect(),
        running,
        last,
        last_success_at,
        next_scheduled_at: discovery::enabled().then(|| discovery::next_slot(Utc::now(), &times)).flatten(),
        providers: discovery::provider_statuses(&state.db).await.map_err(db)?,
    }))
}

#[derive(Debug, Deserialize)]
pub struct CyclesQuery {
    pub limit: Option<i64>,
}

/// `GET /api/v1/discovery/cycles` — execution history (admin: all users).
pub async fn cycles(State(state): State<AppState>, _admin: AdminUser, Query(q): Query<CyclesQuery>) -> Result<Json<Vec<Cycle>>, AppError> {
    Ok(Json(discovery::list_cycles(&state.db, q.limit.unwrap_or(20)).await.map_err(db)?))
}

#[derive(Debug, Serialize)]
pub struct StartResponse {
    pub started: bool,
    pub message: String,
}

async fn ensure_idle(state: &AppState) -> Result<(), AppError> {
    let running = sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM discovery_cycles WHERE status = 'running')")
        .fetch_one(&state.db)
        .await
        .map_err(db)?;
    if running {
        return Err(AppError::conflict("Discovery is already running"));
    }
    if discovery::live_sources(&state.db).await.map_err(db)?.is_empty() {
        return Err(AppError::bad_request("No job sources are available right now"));
    }
    Ok(())
}

fn spawn(state: &AppState, trigger: &'static str, only: Option<Vec<String>>, user: Option<uuid::Uuid>) {
    let pool = state.db.clone();
    tokio::spawn(async move {
        match discovery::run_cycle(&pool, trigger, None, only, user).await {
            Ok(cycle) => tracing::info!(id = %cycle.id, status = %cycle.status, "Discovery cycle finished"),
            Err(CycleError::Db(error)) => tracing::error!(%error, "Discovery cycle failed"),
            Err(_) => {}
        }
    });
}

/// `POST /api/v1/discovery/run` — discover now for the caller's own
/// profiles (returns immediately).
pub async fn run_now(State(state): State<AppState>, user: CurrentUser) -> Result<(StatusCode, Json<StartResponse>), AppError> {
    ensure_idle(&state).await?;
    spawn(&state, "manual", None, Some(user.id));
    Ok((StatusCode::ACCEPTED, Json(StartResponse { started: true, message: "Discovery started".into() })))
}

/// `POST /api/v1/discovery/retry` — re-run only the sources that failed in
/// the last cycle. Deduplication prevents duplicate jobs.
/// Retries the sources that failed last time: for every user when an admin
/// asks, otherwise only for the caller's own profiles.
pub async fn retry_failed(State(state): State<AppState>, user: CurrentUser) -> Result<(StatusCode, Json<StartResponse>), AppError> {
    let failed = discovery::last_failed_sources(&state.db).await.map_err(db)?;
    if failed.is_empty() {
        return Err(AppError::bad_request("The last discovery had no failed sources"));
    }
    ensure_idle(&state).await?;
    let message = format!("Retrying {}", failed.join(", "));
    let scope = if user.is_admin() { None } else { Some(user.id) };
    spawn(&state, "retry", Some(failed), scope);
    Ok((StatusCode::ACCEPTED, Json(StartResponse { started: true, message })))
}

// ---------------------------------------------------------------------------
// Discovery dashboard (internet discovery observability)
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct LayerView {
    pub id: &'static str,
    pub name: &'static str,
    pub active: bool,
    pub detail: String,
}

#[derive(Debug, Default, Serialize)]
pub struct SourceTotals {
    pub source: String,
    pub name: String,
    pub runs: u32,
    pub failed_runs: u32,
    pub fetched: u64,
    pub valid: u64,
    pub accepted: u64,
    pub inserted: u64,
    pub duplicates: u64,
    pub rejected: u64,
    pub failed: u64,
    pub last_success_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    /// Summed discovery counters (queries, boards, pages, robots, …).
    pub discovery: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct UniqueJobs {
    pub source: String,
    pub jobs: i64,
    pub seen_7d: i64,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct ProfileCoverage {
    pub profile_id: uuid::Uuid,
    pub name: String,
    pub matched_jobs: i64,
    pub sources: i64,
}

#[derive(Debug, Serialize)]
pub struct ProviderUsageView {
    pub provider: String,
    pub requests_today: i32,
    pub daily_limit: i64,
    pub results_today: i32,
    pub rate_limited_today: i32,
    pub errors_today: i32,
    pub last_error: Option<String>,
    pub last_success_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize)]
pub struct Dashboard {
    /// Which discovery methods are actually active on this backend.
    pub layers: Vec<LayerView>,
    pub providers: Vec<ProviderUsageView>,
    /// Shared company/career-site registry (public data).
    pub registry: Vec<crate::jobs::web::registry::RegistrySummary>,
    /// The caller's last runs, per source.
    pub runs_considered: usize,
    pub sources: Vec<SourceTotals>,
    /// The caller's unique jobs per source (a job found by several sources
    /// counts once per source).
    pub unique_jobs: Vec<UniqueJobs>,
    pub profiles: Vec<ProfileCoverage>,
    pub analysis_queued: i64,
    pub expired_jobs: i64,
    pub low_confidence_jobs: i64,
}

/// `GET /api/v1/discovery/dashboard` — what discovery did for the caller.
pub async fn dashboard(State(state): State<AppState>, user: CurrentUser) -> Result<Json<Dashboard>, AppError> {
    use crate::jobs::web;
    let pool = &state.db;
    let names = [
        (web::WEB_SEARCH, "Web search"),
        (web::ATS_BOARDS, "Company ATS boards"),
        (web::CAREER_PAGES, "Career page crawl"),
    ];
    let layers = web::layer_status()
        .into_iter()
        .map(|(id, active, detail)| LayerView {
            id,
            name: names.iter().find(|(n, _)| *n == id).map(|(_, l)| *l).unwrap_or(id),
            active,
            detail,
        })
        .collect();

    let usage = web::provider::usage_today(pool).await.map_err(db)?;
    let mut providers: Vec<ProviderUsageView> = web::provider::configured()
        .into_iter()
        .map(|p| {
            let u = usage.iter().find(|u| u.provider == p);
            ProviderUsageView {
                provider: p.to_string(),
                requests_today: u.map_or(0, |u| u.requests),
                daily_limit: web::provider::limit_for(p),
                results_today: u.map_or(0, |u| u.results),
                rate_limited_today: u.map_or(0, |u| u.rate_limited),
                errors_today: u.map_or(0, |u| u.errors),
                last_error: u.and_then(|u| u.last_error.clone()),
                last_success_at: u.and_then(|u| u.last_success_at),
            }
        })
        .collect();
    providers.sort_by(|a, b| a.provider.cmp(&b.provider));

    // The caller's recent runs (their own data only).
    let runs = sqlx::query_as::<_, (Option<DateTime<Utc>>, serde_json::Value)>(
        "SELECT COALESCE(completed_at, started_at), source_results FROM job_search_runs
         WHERE user_id = $1 ORDER BY started_at DESC LIMIT 20",
    )
    .bind(user.id)
    .fetch_all(pool)
    .await
    .map_err(db)?;
    let mut totals: Vec<SourceTotals> = Vec::new();
    for (at, results) in &runs {
        for r in results.as_array().into_iter().flatten() {
            let source = r.get("source").and_then(|v| v.as_str()).unwrap_or("").to_string();
            if source.is_empty() {
                continue;
            }
            let i = match totals.iter().position(|t| t.source == source) {
                Some(i) => i,
                None => {
                    totals.push(SourceTotals {
                        name: crate::jobs::sources::source_name(&source).to_string(),
                        source: source.clone(),
                        ..Default::default()
                    });
                    totals.len() - 1
                }
            };
            let t = &mut totals[i];
            let n = |k: &str| r.get(k).and_then(|v| v.as_u64()).unwrap_or(0);
            t.runs += 1;
            t.fetched += n("fetched");
            t.valid += n("valid");
            t.accepted += n("matched");
            t.inserted += n("inserted");
            t.duplicates += n("duplicates");
            t.rejected += n("rejected");
            t.failed += n("failed");
            if r.get("status").and_then(|v| v.as_str()) == Some("ok") {
                if t.last_success_at.is_none() {
                    t.last_success_at = *at;
                }
            } else {
                t.failed_runs += 1;
                if t.last_error.is_none() {
                    t.last_error = r.get("error").and_then(|v| v.as_str()).map(str::to_string);
                }
            }
            if let Some(d) = r.get("discovery").and_then(|v| v.as_object()) {
                for (k, v) in d {
                    if let Some(x) = v.as_u64() {
                        let cur = t.discovery.get(k).and_then(|c| c.as_u64()).unwrap_or(0);
                        t.discovery.insert(k.clone(), serde_json::json!(cur + x));
                    } else if v.as_bool() == Some(true) {
                        t.discovery.insert(k.clone(), serde_json::json!(true));
                    }
                }
            }
        }
    }

    let unique_jobs = sqlx::query_as::<_, UniqueJobs>(
        "SELECT l.source, COUNT(DISTINCT l.job_id) AS jobs,
                COUNT(DISTINCT l.job_id) FILTER (WHERE l.last_seen_at > NOW() - INTERVAL '7 days') AS seen_7d
         FROM job_source_links l JOIN jobs j ON j.id = l.job_id
         WHERE j.user_id = $1 GROUP BY l.source ORDER BY jobs DESC",
    )
    .bind(user.id)
    .fetch_all(pool)
    .await
    .map_err(db)?;
    let profiles = sqlx::query_as::<_, ProfileCoverage>(
        "SELECT p.id AS profile_id, p.name, COUNT(DISTINCT m.job_id) AS matched_jobs,
                COUNT(DISTINCT l.source) AS sources
         FROM job_search_profiles p
         LEFT JOIN job_search_profile_matches m ON m.profile_id = p.id
         LEFT JOIN job_source_links l ON l.job_id = m.job_id
         WHERE p.user_id = $1 GROUP BY p.id, p.name ORDER BY p.name",
    )
    .bind(user.id)
    .fetch_all(pool)
    .await
    .map_err(db)?;
    let (analysis_queued, expired_jobs, low_confidence_jobs) = sqlx::query_as::<_, (i64, i64, i64)>(
        "SELECT COUNT(*) FILTER (WHERE analysis_status IN ('pending', 'running')),
                COUNT(*) FILTER (WHERE missed_checks >= $2 OR source_closed_at IS NOT NULL OR lifecycle_override = 'expired'),
                COUNT(*) FILTER (WHERE source_metadata->>'extraction_confidence' = 'low')
         FROM jobs WHERE user_id = $1",
    )
    .bind(user.id)
    .bind(crate::jobs::freshness::EXPIRED_MISSES)
    .fetch_one(pool)
    .await
    .map_err(db)?;

    Ok(Json(Dashboard {
        layers,
        providers,
        registry: web::registry::summary(pool).await.map_err(db)?,
        runs_considered: runs.len(),
        sources: totals,
        unique_jobs,
        profiles,
        analysis_queued,
        expired_jobs,
        low_confidence_jobs,
    }))
}
