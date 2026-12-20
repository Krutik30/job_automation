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
    crate::config::settings::get("OLLAMA_MAX_ANALYSES_PER_RUN")
        .and_then(|v| v.trim().parse::<usize>().ok())
        .map(|v| v.clamp(1, 1000))
        .unwrap_or(DEFAULT_MAX_SEARCH_ANALYSES)
}

/// `ANALYSIS_RULES_PRESCORE` (default true): score search jobs beyond
/// `OLLAMA_MAX_ANALYSES_PER_RUN` with rules only instead of leaving them queued.
fn rules_prescore() -> bool {
    crate::config::settings::get_bool("ANALYSIS_RULES_PRESCORE", true)
}

/// Longest one job may take before it is failed.
pub fn hard_limit() -> Duration {
    if crate::ai::workers_mode() && ollama::config().is_some() {
        // Queue wait + every attempt on a remote worker.
        return crate::ai::dispatch_limit() + HARD_LIMIT_MARGIN;
    }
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
    // Analysis runs only on the leader instance; elsewhere the job stays
    // pending and the leader's watchdog picks it up within 30 seconds.
    if !crate::infrastructure::leader::is_leader() {
        return;
    }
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
    // Workers mode: AI is available when an eligible worker is online and
    // processing is not paused; otherwise work waits (never lost).
    if crate::ai::workers_mode() {
        let Some(cfg) = ollama::config() else { return AiMode::NotConfigured };
        return if crate::ai::ai_available().await {
            AiMode::Ready(cfg)
        } else {
            AiMode::Unavailable("Waiting for an AI worker to come online".into())
        };
    }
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
    // Career data is loaded per job OWNER (Milestone 5.1): a job is only
    // ever compared with its own user's profile.
    let mut contexts: std::collections::HashMap<Uuid, FitContext> = std::collections::HashMap::new();
    let limit = hard_limit();
    let max_search = max_search_analyses();
    let mut search_done = 0usize;
    let mut attempted: Vec<Uuid> = Vec::new();
    let (mut analyzed, mut failed) = (0usize, 0usize);

    let prescore = rules_prescore();
    let rules_mode = AiMode::NotConfigured;
    // Workers mode with no worker online: manual/recovery analyses stay
    // queued (they wait for a worker); search jobs get the rules score now
    // and are upgraded later by the AI backfill.
    let waiting = crate::ai::workers_mode() && matches!(ai, AiMode::Unavailable(_));
    loop {
        let allow_search = search_done < max_search;
        let next = sqlx::query_as::<_, (Uuid, Option<String>, Uuid)>(&format!(
            "SELECT id, analysis_trigger, user_id FROM jobs
             WHERE analysis_status = 'pending' AND user_id IS NOT NULL
               AND NOT (id = ANY($1)) AND ({PRIORITY} OR $2)
               AND NOT ($3 AND {PRIORITY})
             ORDER BY {PRIORITY} DESC, analysis_requested_at ASC NULLS LAST, created_at ASC
             LIMIT 1"
        ))
        .bind(&attempted)
        .bind(allow_search || prescore || waiting)
        .bind(waiting)
        .fetch_optional(pool)
        .await;
        let (job_id, trigger, owner) = match next {
            Ok(Some(row)) => row,
            Ok(None) => break,
            Err(error) => return PassOutcome { state: "stopped", message: Some(format!("Database error: {error}")) },
        };
        attempted.push(job_id);
        let trigger = trigger.unwrap_or_else(|| "search".into());
        let is_search = trigger == "search";
        if let std::collections::hash_map::Entry::Vacant(slot) = contexts.entry(owner) {
            match FitContext::load(pool, owner).await {
                Ok(ctx) => {
                    slot.insert(ctx);
                }
                Err(error) => {
                    tracing::warn!(%job_id, %error, "Could not load the job owner's career profile; skipped");
                    continue;
                }
            }
        }
        let Some(ctx) = contexts.get(&owner) else { continue };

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
        // Beyond the per-pass AI cap, search jobs get a rules-only score
        // (deterministic Job Fit, no model call) so every discovered job can
        // be ranked; "Analyze" later refines it with AI.
        let rules_only = is_search && (!allow_search || waiting);
        if is_search && allow_search {
            search_done += 1;
        }
        let mode = if rules_only { &rules_mode } else { &ai };

        // Tag model calls for routing/priority on the operations page.
        let call = crate::ai::CallContext { purpose: "jd_analysis", priority: if is_search { 0 } else { 10 }, job_id: Some(job_id), user_id: Some(owner) };
        let result = tokio::time::timeout(
            limit,
            crate::ai::with_context(call, intelligence::analyze_and_store(pool, mode, ctx, job_id, &trigger)),
        )
        .await;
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
    } else if !analysis_worker_active() && queue_backfill(pool).await? > 0 {
        spawn_analysis(pool.clone(), None).await;
    }
    Ok(handled)
}

/// Jobs re-queued per idle watchdog tick for AI backfill (≤ the per-pass AI cap).
const BACKFILL_BATCH: i64 = 10;

/// AI backfill (Milestone 4): when nothing is queued and Ollama is
/// configured, re-queue a small batch of discovered jobs that only have a
/// rules-only pre-score, newest first, so every job eventually gets the
/// AI-assisted JD analysis. Each job is upgraded at most once
/// (`analysis_attempts < 2`); unchanged descriptions reuse stored AI
/// extractions (`jd_extract` input hash). Disable with
/// `ANALYSIS_AI_BACKFILL=false`.
async fn queue_backfill(pool: &PgPool) -> Result<u64, sqlx::Error> {
    let enabled = crate::config::settings::get_bool("ANALYSIS_AI_BACKFILL", true);
    if !enabled || !crate::ai::ai_available().await {
        return Ok(0);
    }
    let pending = sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM jobs WHERE analysis_status IN ('pending', 'running'))")
        .fetch_one(pool)
        .await?;
    if pending {
        return Ok(0);
    }
    let queued = sqlx::query(
        "UPDATE jobs SET analysis_status = 'pending', analysis_trigger = 'search',
                analysis_requested_at = NOW(), analysis_error = NULL
         WHERE id IN (
             SELECT j.id FROM jobs j JOIN job_analyses a ON a.job_id = j.id
             WHERE j.analysis_status = 'completed' AND a.method = 'rules'
               AND j.analysis_attempts < 2 AND j.status <> 'rejected'
               AND char_length(j.description) >= 80
             ORDER BY j.first_seen_at DESC
             LIMIT $1)",
    )
    .bind(BACKFILL_BATCH)
    .execute(pool)
    .await?
    .rows_affected();
    if queued > 0 {
        tracing::info!(queued, "Queued rules-only jobs for AI analysis backfill");
    }
    Ok(queued)
}

/// Run [`watchdog_tick`] every 30 seconds while the backend runs. The first
/// tick runs immediately, so recovered jobs start right after startup.
pub fn spawn_watchdog(pool: PgPool) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(WATCHDOG_INTERVAL);
        loop {
            interval.tick().await;
            if !crate::infrastructure::leader::is_leader() {
                continue;
            }
            // Expired worker leases go back to the queue (Milestone 5).
            if let Err(error) = crate::ai::recover(&pool).await {
                tracing::warn!(%error, "AI task recovery failed");
            }
            if let Err(error) = watchdog_tick(&pool).await {
                tracing::warn!(%error, "Analysis watchdog check failed");
            }
            // India / Global: classify older jobs a little at a time.
            if let Err(error) = super::search::classify_unclassified(&pool, 200).await {
                tracing::warn!(%error, "Region classification batch failed");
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
