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
