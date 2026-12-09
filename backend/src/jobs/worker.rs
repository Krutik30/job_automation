//! Background job-analysis worker.
//!
//! - One worker at a time, one job at a time (local Ollama serializes
//!   requests anyway), so there are never parallel analyses of a job.
//! - Jobs are claimed atomically (`pending` → `running`); a job that is
//!   already running cannot be claimed again.
//! - Manual requests (Analyze / Retry) and recovered jobs are processed
//!   before search-queued jobs, oldest request first.
//! - Every job has a hard time limit (Ollama timeout + margin); when it is
//!   exceeded the job is marked `failed`.
//! - A watchdog (every 30 s) fails or re-queues jobs stuck in `running` and
//!   starts the worker when manual/recovered jobs are waiting, so requests
//!   that race with the end of a pass, or survive a restart, are processed.
//! - Search-queued jobs are capped per pass by `OLLAMA_MAX_ANALYSES_PER_RUN`
//!   (default 40); the rest stay queued until the next search.

use sqlx::PgPool;
use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use uuid::Uuid;

use super::{
    intelligence::{self, AiMode, FitContext},
    ollama,
};

const DEFAULT_MAX_SEARCH_ANALYSES: usize = 40;
const WATCHDOG_INTERVAL: Duration = Duration::from_secs(30);
/// Extra time on top of the Ollama timeout for rules, scoring and saving.
const HARD_LIMIT_MARGIN: Duration = Duration::from_secs(60);
/// Hard limit when Ollama is not configured (rules only).
const RULES_ONLY_LIMIT: Duration = Duration::from_secs(120);
/// Recovered jobs interrupted this many times are failed instead of retried.
pub const MAX_RECOVERY_ATTEMPTS: i32 = 3;

static WORKER_ACTIVE: AtomicBool = AtomicBool::new(false);
/// Search run whose counters the worker updates.
static CURRENT_RUN: Mutex<Option<Uuid>> = Mutex::new(None);

/// Resets the active flag even if the pass panics.
struct WorkerGuard;

impl Drop for WorkerGuard {
    fn drop(&mut self) {
        WORKER_ACTIVE.store(false, Ordering::SeqCst);
    }
}

fn current_run() -> Option<Uuid> {
    CURRENT_RUN.lock().ok().and_then(|guard| *guard)
}

pub fn analysis_worker_active() -> bool {
    WORKER_ACTIVE.load(Ordering::SeqCst)
}

fn max_search_analyses() -> usize {
    std::env::var("OLLAMA_MAX_ANALYSES_PER_RUN")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .map(|v| v.clamp(1, 1000))
        .unwrap_or(DEFAULT_MAX_SEARCH_ANALYSES)
}

/// Longest one job may take before it is failed.
pub fn hard_limit() -> Duration {
    match ollama::config() {
        Some(cfg) => cfg.timeout + HARD_LIMIT_MARGIN,
        None => RULES_ONLY_LIMIT,
    }
}

/// SQL: manual and recovered jobs first.
const PRIORITY: &str = "COALESCE(analysis_trigger IN ('manual', 'recovery'), FALSE)";

async fn has_priority_pending(pool: &PgPool) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar::<_, bool>(&format!(
        "SELECT EXISTS(SELECT 1 FROM jobs WHERE analysis_status = 'pending' AND {PRIORITY})"
    ))
    .fetch_one(pool)
    .await
}

/// Start the worker if it is not running. With `run_id`, progress of
/// search-queued jobs is attributed to that search run from now on.
pub async fn spawn_analysis(pool: PgPool, run_id: Option<Uuid>) {
    let previous = match run_id {
        Some(id) => CURRENT_RUN.lock().ok().and_then(|mut guard| guard.replace(id)),
        None => None,
    };
    if WORKER_ACTIVE.swap(true, Ordering::SeqCst) {
        if let (Some(previous), Some(id)) = (previous, run_id) {
            if previous != id {
                let _ = sqlx::query(
                    "UPDATE job_search_runs
                     SET analysis_state = 'handed_off',
                         analysis_message = 'Analysis continues under a newer search run.'
                     WHERE id = $1 AND analysis_state = 'running'",
                )
                .bind(previous)
                .execute(&pool)
                .await;
            }
        }
        return;
    }
    tokio::spawn(async move {
        loop {
            {
                let _guard = WorkerGuard;
                let outcome = analysis_pass(&pool).await;
                tracing::info!(state = outcome.state, message = ?outcome.message, "Analysis pass finished");
                if let Some(run) = current_run() {
                    let _ = sqlx::query(
                        "UPDATE job_search_runs SET analysis_state = $2, analysis_message = $3
                         WHERE id = $1 AND analysis_state = 'running'",
                    )
                    .bind(run)
                    .bind(outcome.state)
                    .bind(outcome.message)
                    .execute(&pool)
                    .await;
                }
            }
            // A manual request may have arrived while the pass was ending.
            match has_priority_pending(&pool).await {
                Ok(true) if !WORKER_ACTIVE.swap(true, Ordering::SeqCst) => continue,
                _ => break,
            }
        }
    });
}

struct PassOutcome {
    state: &'static str,
    message: Option<String>,
}

async fn bump_run(pool: &PgPool, failed: bool) {
    let Some(run) = current_run() else { return };
    let sql = if failed {
        "UPDATE job_search_runs SET analysis_failed = analysis_failed + 1 WHERE id = $1"
    } else {
        "UPDATE job_search_runs SET analyzed = analyzed + 1 WHERE id = $1"
    };
    let _ = sqlx::query(sql).bind(run).execute(pool).await;
}

/// Decide once per pass whether the Ollama step can run.
async fn ai_mode() -> AiMode {
    let Some(cfg) = ollama::config() else {
        return AiMode::NotConfigured;
    };
    let status = ollama::status(Some(&cfg)).await;
    if status.reachable && status.model_available == Some(true) {
        AiMode::Ready(cfg)
    } else {
        AiMode::Unavailable(status.error.unwrap_or_else(|| "Ollama is not available.".into()))
    }
}

async fn analysis_pass(pool: &PgPool) -> PassOutcome {
    let ai = ai_mode().await;
    let ctx = match FitContext::load(pool).await {
        Ok(ctx) => ctx,
        Err(error) => {
            return PassOutcome { state: "stopped", message: Some(format!("Could not load your career profile: {error}")) };
        }
    };
    let limit = hard_limit();
    let max_search = max_search_analyses();
    let mut search_done = 0usize;
    let mut attempted: Vec<Uuid> = Vec::new();
    let (mut analyzed, mut failed) = (0usize, 0usize);

    loop {
        let allow_search = search_done < max_search;
        let next = sqlx::query_as::<_, (Uuid, Option<String>)>(&format!(
            "SELECT id, analysis_trigger FROM jobs
             WHERE analysis_status = 'pending' AND NOT (id = ANY($1)) AND ({PRIORITY} OR $2)
             ORDER BY {PRIORITY} DESC, analysis_requested_at ASC NULLS LAST, created_at ASC
             LIMIT 1"
        ))
        .bind(&attempted)
        .bind(allow_search)
        .fetch_optional(pool)
        .await;
        let (job_id, trigger) = match next {
            Ok(Some(row)) => row,
            Ok(None) => break,
            Err(error) => return PassOutcome { state: "stopped", message: Some(format!("Database error: {error}")) },
        };
        attempted.push(job_id);
        let trigger = trigger.unwrap_or_else(|| "search".into());
        let is_search = trigger == "search";

        // Atomic claim: only a pending job becomes running.
        let claimed = sqlx::query(
            "UPDATE jobs SET analysis_status = 'running', analysis_started_at = NOW(),
                    analysis_finished_at = NULL, analysis_attempts = analysis_attempts + 1
             WHERE id = $1 AND analysis_status = 'pending'",
        )
        .bind(job_id)
        .execute(pool)
        .await;
        match claimed {
            Ok(r) if r.rows_affected() == 1 => {}
            Ok(_) => continue,
            Err(error) => return PassOutcome { state: "stopped", message: Some(format!("Database error: {error}")) },
        }
        if is_search {
            search_done += 1;
        }

        let result = tokio::time::timeout(limit, intelligence::analyze_and_store(pool, &ai, &ctx, job_id, &trigger)).await;
        let ok = match result {
            Ok(Ok(outcome)) if outcome.missing => continue,
            Ok(Ok(outcome)) => outcome.ai_error.is_none(),
            Ok(Err(error)) => {
                tracing::error!(%job_id, %error, "Analysis could not be saved");
                intelligence::mark_failed(pool, job_id, &format!("Database error while saving the analysis: {error}")).await;
                false
            }
            Err(_) => {
                tracing::warn!(%job_id, limit_secs = limit.as_secs(), "Analysis exceeded its time limit");
                intelligence::mark_failed(
                    pool,
                    job_id,
                    &format!("The analysis did not finish within {} seconds and was stopped.", limit.as_secs()),
                )
                .await;
                false
            }
        };
        if ok {
            analyzed += 1;
        } else {
            failed += 1;
        }
        if is_search {
            bump_run(pool, !ok).await;
        }
    }

    let remaining_search = sqlx::query_scalar::<_, i64>(&format!(
        "SELECT COUNT(*) FROM jobs WHERE analysis_status = 'pending' AND NOT {PRIORITY}"
    ))
    .fetch_one(pool)
    .await
    .unwrap_or(0);

    let mode = match &ai {
        AiMode::Ready(cfg) => format!("with Ollama ({})", cfg.model),
        AiMode::NotConfigured => "rules-only (OLLAMA_MODEL not set)".to_string(),
        AiMode::Unavailable(reason) => format!("rules-only because Ollama was unavailable: {reason}"),
    };
    let mut message = format!("Analyzed {analyzed} job(s) {mode}; {failed} failed.");
    if remaining_search > 0 && search_done >= max_search {
        message.push_str(&format!(
            " Stopped at the limit of {max_search} search-queued analyses per pass (OLLAMA_MAX_ANALYSES_PER_RUN); \
             {remaining_search} remain queued for the next search."
        ));
    }
    PassOutcome { state: "completed", message: Some(message) }
}

// ---------------------------------------------------------------------------
// Recovery
// ---------------------------------------------------------------------------

/// At startup: analyses left `running` by a previous process are re-queued
/// with priority, or failed after repeated interruptions.
pub async fn recover_on_startup(pool: &PgPool) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE jobs SET
            analysis_status = CASE WHEN analysis_attempts >= $1 THEN 'failed' ELSE 'pending' END,
            analysis_trigger = 'recovery',
            analysis_error = CASE WHEN analysis_attempts >= $1
                THEN 'The analysis was interrupted repeatedly by backend restarts. Click Retry.'
                ELSE 'Re-queued: the backend restarted during the analysis.' END,
            analysis_finished_at = CASE WHEN analysis_attempts >= $1 THEN NOW() ELSE NULL END,
            analysis_started_at = NULL
         WHERE analysis_status = 'running'",
    )
    .bind(MAX_RECOVERY_ATTEMPTS)
    .execute(pool)
    .await?;
    Ok(result.rows_affected())
}

/// One watchdog check. Returns how many stuck jobs were handled.
pub async fn watchdog_tick(pool: &PgPool) -> Result<u64, sqlx::Error> {
    let limit_secs = (hard_limit() + HARD_LIMIT_MARGIN).as_secs() as f64;
    let handled = if analysis_worker_active() {
        // The worker enforces its own limit; anything far beyond it is stuck.
        sqlx::query(
            "UPDATE jobs SET analysis_status = 'failed', analysis_finished_at = NOW(),
                    analysis_error = 'The analysis stopped responding and was abandoned. Click Retry.'
             WHERE analysis_status = 'running'
               AND analysis_started_at < NOW() - make_interval(secs => $1)",
        )
        .bind(limit_secs)
        .execute(pool)
        .await?
        .rows_affected()
    } else {
        // No worker: nothing can legitimately be running. The 60 s grace
        // avoids touching a job a just-started worker has claimed.
        sqlx::query(
            "UPDATE jobs SET
                analysis_status = CASE WHEN analysis_attempts >= $1 THEN 'failed' ELSE 'pending' END,
                analysis_trigger = 'recovery',
                analysis_error = CASE WHEN analysis_attempts >= $1
                    THEN 'The analysis was interrupted repeatedly. Click Retry.'
                    ELSE 'Re-queued: the previous analysis attempt was interrupted.' END,
                analysis_finished_at = CASE WHEN analysis_attempts >= $1 THEN NOW() ELSE NULL END,
                analysis_started_at = NULL
             WHERE analysis_status = 'running'
               AND (analysis_started_at IS NULL OR analysis_started_at < NOW() - INTERVAL '60 seconds')",
        )
        .bind(MAX_RECOVERY_ATTEMPTS)
        .execute(pool)
        .await?
        .rows_affected()
    };
    if handled > 0 {
        tracing::warn!(handled, "Watchdog handled stuck analyses");
    }
    if !analysis_worker_active() && has_priority_pending(pool).await? {
        spawn_analysis(pool.clone(), None).await;
    }
    Ok(handled)
}

/// Run [`watchdog_tick`] every 30 seconds while the backend runs. The first
/// tick runs immediately, so recovered jobs start right after startup.
pub fn spawn_watchdog(pool: PgPool) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(WATCHDOG_INTERVAL);
        loop {
            interval.tick().await;
            if let Err(error) = watchdog_tick(&pool).await {
                tracing::warn!(%error, "Analysis watchdog check failed");
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hard_limit_exceeds_ollama_timeout() {
        // Without OLLAMA_MODEL in the test environment the rules limit applies;
        // with it, the limit is the timeout plus a margin.
        let limit = hard_limit();
        match ollama::config() {
            Some(cfg) => assert!(limit > cfg.timeout),
            None => assert_eq!(limit, RULES_ONLY_LIMIT),
        }
    }

    #[test]
    fn priority_sql_treats_legacy_rows_as_search() {
        assert!(PRIORITY.starts_with("COALESCE("));
        assert!(PRIORITY.ends_with("FALSE)"));
    }
}
