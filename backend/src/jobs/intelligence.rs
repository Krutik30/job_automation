//! One job analysis, end to end, and its status.
//!
//! Lifecycle (`jobs.analysis_status`):
//!
//! ```text
//! not_requested ──Analyze──▶ pending ──worker claims──▶ running ──▶ completed
//!  (not analyzed)            (queued)                   (analyzing)  └──▶ failed
//!        ▲                                                                 │
//!        └──────────────────────── Retry (back to pending) ◀───────────────┘
//! ```
//!
//! The HTTP request never waits for the model: `POST /jobs/{id}/analyze`
//! queues the job and returns `202`; the background worker
//! ([`super::worker`]) runs [`analyze_and_store`] and the UI polls
//! `GET /jobs/{id}/analysis/status`.
//!
//! Pipeline for one job:
//! 1. deterministic rules JD analysis (always),
//! 2. Ollama JD extraction (posting text only, bounded output, timeout) and
//!    validation against the posting text,
//! 3. deterministic Job Fit Score from the career evidence,
//! 4. persist into `job_analyses` (one current analysis per job) and finish
//!    the job's status.
//! If the Ollama step fails, the rules-based analysis is still saved and the
//! job is marked `failed` with the reason, so the user sees both the problem
//! and a usable fallback, and can retry.

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use sqlx::{FromRow, PgPool};
use std::time::Instant;
use uuid::Uuid;

use super::{
    Job,
    analysis::{self, AiJdNotes, JdAnalysis},
    fit::{self, CandidateData},
    jd_extract,
    ollama::{self, OllamaConfig},
    sources::fnv1a64,
};

pub const JOB_SELECT: &str = "SELECT id, company, title, location, work_arrangement, employment_type, \
     salary_text, salary_min, salary_max, salary_currency, source, source_job_id, job_url, \
     description, status, decision_notes, notes, posted_at, reviewed_at, created_at, updated_at \
     FROM jobs WHERE id = $1";

/// Descriptions shorter than this are not sent to Ollama (nothing to extract).
pub const MIN_AI_DESCRIPTION_CHARS: usize = 80;

/// Career data shared by every analysis in one worker pass.
pub struct FitContext {
    pub candidate: CandidateData,
    /// Skills marked learning/interested in search profiles.
    pub learning: Vec<String>,
}

impl FitContext {
    /// Career data of the job's owner only.
    pub async fn load(pool: &PgPool, user_id: Uuid) -> Result<Self, sqlx::Error> {
        Ok(Self {
            candidate: fit::load_candidate(pool, user_id).await?,
            learning: fit::load_learning_skills(pool, user_id).await?,
        })
    }
}

/// Whether the Ollama step can run in this worker pass.
#[derive(Debug, Clone)]
pub enum AiMode {
    Ready(OllamaConfig),
    /// `OLLAMA_MODEL` is not set: rules-only analysis is the intended mode.
    NotConfigured,
    /// Configured but not usable right now (pre-flight check failed).
    Unavailable(String),
}

#[derive(Debug, Clone)]
pub struct Outcome {
    /// ai | rules
    pub method: &'static str,
    /// Why the AI step did not produce a result (job is then `failed`).
    pub ai_error: Option<String>,
    pub fit_score: Option<u8>,
    pub elapsed_secs: u64,
    /// The job was deleted while queued.
    pub missing: bool,
}

/// Hash of everything that influences the AI extraction.
pub fn ai_input_hash(model: &str, job: &Job) -> String {
    fnv1a64(&[
        jd_extract::PROMPT_VERSION,
        model,
        &job.title,
        &job.company,
        job.location.as_deref().unwrap_or(""),
        &job.work_arrangement,
        job.employment_type.as_deref().unwrap_or(""),
        job.salary_text.as_deref().unwrap_or(""),
        &job.description,
    ])
}

/// A stored AI extraction for exactly this input, if any.
async fn reusable_ai(pool: &PgPool, job_id: Uuid, hash: &str) -> Result<Option<AiJdNotes>, sqlx::Error> {
    let stored = sqlx::query_scalar::<_, Value>(
        "SELECT jd_analysis FROM job_analyses WHERE job_id = $1 AND method = 'ai' AND input_hash = $2",
    )
    .bind(job_id)
    .bind(hash)
    .fetch_optional(pool)
    .await?;
    Ok(stored
        .and_then(|v| serde_json::from_value::<JdAnalysis>(v).ok())
        .and_then(|jd| jd.ai)
        .filter(|ai| ai.prompt_version == jd_extract::PROMPT_VERSION))
}

/// Analyze one already-claimed (`running`) job and persist the result.
///
/// Returns `Err` only for database errors; the caller then marks the job
/// failed. `trigger` = manual | search | recovery: only automatic triggers
/// reuse a stored AI extraction for unchanged posting text.
pub async fn analyze_and_store(
    pool: &PgPool,
    ai: &AiMode,
    ctx: &FitContext,
    job_id: Uuid,
    trigger: &str,
) -> Result<Outcome, sqlx::Error> {
    let started = Instant::now();
    let Some(job) = sqlx::query_as::<_, Job>(JOB_SELECT).bind(job_id).fetch_optional(pool).await? else {
        return Ok(Outcome { method: "rules", ai_error: None, fit_score: None, elapsed_secs: 0, missing: true });
    };

    let rules = analysis::analyze_jd(&job, &ctx.candidate.skill_names());
    let mut warnings: Vec<String> = Vec::new();
    let too_short = job.description.trim().chars().count() < MIN_AI_DESCRIPTION_CHARS;

    // Hybrid orchestration: ask the model only about what the rules could
    // not resolve (or when the user explicitly clicked Analyze). Never
    // because the job scores low for the user.
    let decision = crate::ai::policy::decide(
        crate::ai::policy::mode(),
        trigger == "manual",
        crate::ai::policy::jd_uncertainty(&crate::ai::policy::JdFacts {
            description: &job.description,
            required: rules.required_skills.len(),
            preferred: rules.preferred_skills.len(),
            responsibilities: rules.responsibilities.len(),
            seniority_known: rules.seniority != "not_specified",
            min_years: rules.experience.min_years,
            ambiguities: rules.ambiguities.len(),
        }),
    );
    let ai_skipped = matches!(ai, AiMode::Ready(_)) && !decision.calls();
    if let (AiMode::Ready(_), crate::ai::policy::Decision::Call(dims)) = (ai, &decision) {
        if !dims.is_empty() {
            warnings.push(format!("AI was used to resolve: {}.", crate::ai::policy::describe(dims)));
        }
    }
    if let (true, crate::ai::policy::Decision::Skip(reason)) = (ai_skipped, &decision) {
        warnings.push((*reason).to_string());
    }

    let (jd, model, ai_error, input_hash) = match ai {
        _ if ai_skipped => (rules, None, None, None),
        AiMode::NotConfigured => (rules, None, None, None),
        _ if too_short => {
            warnings.push("The saved description is too short for AI extraction; rules-based analysis only. Paste the full description and analyze again.".into());
            (rules, None, None, None)
        }
        AiMode::Unavailable(message) => (rules, None, Some(message.clone()), None),
        AiMode::Ready(cfg) => {
            let hash = ai_input_hash(&cfg.model, &job);
            let stored = if trigger == "manual" { None } else { reusable_ai(pool, job_id, &hash).await? };
            match stored {
                Some(notes) => (jd_extract::reapply(rules, &notes, &job), Some(cfg.model.clone()), None, Some(hash)),
                None => match jd_extract::extract(cfg, &job).await {
                    Ok(raw) => (jd_extract::merge(rules, raw, &job, &cfg.model), Some(cfg.model.clone()), None, Some(hash)),
                    Err(error) => {
                        tracing::warn!(%job_id, model = %cfg.model, %error, "Ollama JD extraction failed");
                        (rules, None, Some(error.message().to_string()), None)
                    }
                },
            }
        }
    };

    if let Some(error) = &ai_error {
        warnings.push(format!("AI-assisted extraction failed: {error} The rules-based analysis below was saved instead."));
    }
    if let Some(notes) = &jd.ai {
        if !notes.rejected.is_empty() {
            warnings.push(format!(
                "{} AI claim(s) were dropped because they could not be found in the posting.",
                notes.rejected.len()
            ));
        }
    }

    let fit_result = fit::analyze_fit(&job, &jd, &ctx.candidate, &ctx.learning);
    let method: &'static str = if jd.method == "ai_assisted" { "ai" } else { "rules" };
    let component = |key: &str| {
        fit_result.components.iter().find(|c| c.key == key).and_then(|c| c.score).map(i16::from)
    };
    let fit_label = if fit_result.label.is_empty() { "insufficient_profile".to_string() } else { fit_result.label.clone() };
    let jd_json = serde_json::to_value(&jd).unwrap_or(Value::Null);
    let fit_json = serde_json::to_value(&fit_result).unwrap_or(Value::Null);

    sqlx::query(
        "INSERT INTO job_analyses (
            job_id, method, model, jd_analysis, fit_analysis, fit_score, fit_label,
            description_hash, warnings, skill_score, experience_score, role_score,
            location_score, input_hash, match_details
         ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, NULL, $13, NULL)
         ON CONFLICT (job_id) DO UPDATE SET
            method = EXCLUDED.method, model = EXCLUDED.model,
            jd_analysis = EXCLUDED.jd_analysis, fit_analysis = EXCLUDED.fit_analysis,
            fit_score = EXCLUDED.fit_score, fit_label = EXCLUDED.fit_label,
            description_hash = EXCLUDED.description_hash, warnings = EXCLUDED.warnings,
            skill_score = EXCLUDED.skill_score, experience_score = EXCLUDED.experience_score,
            role_score = EXCLUDED.role_score, location_score = NULL,
            input_hash = EXCLUDED.input_hash, match_details = NULL,
            updated_at = NOW()",
    )
    .bind(job_id)
    .bind(method)
    .bind(&model)
    .bind(jd_json)
    .bind(fit_json)
    .bind(fit_result.score.map(i16::from))
    .bind(&fit_label)
    .bind(fnv1a64(&[&job.description]))
    .bind(&warnings)
    .bind(component("required_skills"))
    .bind(component("experience"))
    .bind(component("title"))
    .bind(&input_hash)
    .execute(pool)
    .await?;

    let elapsed_secs = started.elapsed().as_secs();
    let failed = ai_error.is_some();
    sqlx::query(
        "UPDATE jobs SET analysis_status = $2, analysis_error = $3, analysis_finished_at = NOW()
         WHERE id = $1",
    )
    .bind(job_id)
    .bind(if failed { "failed" } else { "completed" })
    .bind(&ai_error)
    .execute(pool)
    .await?;

    let score_text = fit_result.score.map(|s| format!("{s}/100")).unwrap_or_else(|| "not scored".into());
    let (event, note) = match (&ai_error, &model) {
        (Some(error), _) => (
            "analysis_failed",
            format!("AI-assisted analysis failed after {elapsed_secs}s: {error} Rules-based analysis saved (Job Fit {score_text})."),
        ),
        (None, Some(model)) => (
            "analyzed",
            format!("Analyzed with Ollama ({model}) in {elapsed_secs}s; Job Fit {score_text}."),
        ),
        (None, None) => ("analyzed", format!("Rules-based analysis in {elapsed_secs}s; Job Fit {score_text}.")),
    };
    sqlx::query("INSERT INTO job_events (job_id, event_type, note) VALUES ($1, $2, $3)")
        .bind(job_id)
        .bind(event)
        .bind(&note)
        .execute(pool)
        .await?;

    tracing::info!(%job_id, method, score = ?fit_result.score, failed, elapsed_secs, "Job analysis finished");
    Ok(Outcome { method, ai_error, fit_score: fit_result.score, elapsed_secs, missing: false })
}

/// Mark a job failed after an unexpected problem (database error, hard
/// time limit). Best effort.
pub async fn mark_failed(pool: &PgPool, job_id: Uuid, message: &str) {
    let result = sqlx::query(
        "UPDATE jobs SET analysis_status = 'failed', analysis_error = $2, analysis_finished_at = NOW()
         WHERE id = $1 AND analysis_status IN ('pending', 'running')",
    )
    .bind(job_id)
    .bind(message)
    .execute(pool)
    .await;
    if let Err(error) = result {
        tracing::error!(%job_id, %error, "Could not mark analysis as failed");
        return;
    }
    let _ = sqlx::query("INSERT INTO job_events (job_id, event_type, note) VALUES ($1, 'analysis_failed', $2)")
        .bind(job_id)
        .bind(message)
        .execute(pool)
        .await;
}

// ---------------------------------------------------------------------------
// Requests and status
// ---------------------------------------------------------------------------

/// Queue a job for analysis on the user's request.
///
/// Idempotent: a job that is already queued stays queued (and is promoted to
/// the manual-priority queue); a job that is being analyzed is left alone, so
/// there are never two analyses of the same job. Returns the previous status,
/// or `None` when the job does not exist.
pub async fn request_analysis(pool: &PgPool, job_id: Uuid) -> Result<Option<String>, sqlx::Error> {
    let previous = sqlx::query_scalar::<_, String>(
        "WITH prev AS (SELECT id, analysis_status AS prev_status FROM jobs WHERE id = $1 FOR UPDATE)
         UPDATE jobs j SET
            analysis_trigger = CASE WHEN j.analysis_status = 'running' THEN j.analysis_trigger ELSE 'manual' END,
            analysis_requested_at = CASE WHEN j.analysis_status IN ('pending', 'running')
                                         THEN COALESCE(j.analysis_requested_at, NOW()) ELSE NOW() END,
            analysis_status = CASE WHEN j.analysis_status = 'running' THEN 'running' ELSE 'pending' END,
            analysis_error = CASE WHEN j.analysis_status = 'running' THEN j.analysis_error ELSE NULL END,
            analysis_attempts = CASE WHEN j.analysis_status IN ('pending', 'running') THEN j.analysis_attempts ELSE 0 END,
            analysis_started_at = CASE WHEN j.analysis_status = 'running' THEN j.analysis_started_at ELSE NULL END,
            analysis_finished_at = CASE WHEN j.analysis_status = 'running' THEN j.analysis_finished_at ELSE NULL END
         FROM prev
         WHERE j.id = prev.id
         RETURNING prev.prev_status",
    )
    .bind(job_id)
    .fetch_optional(pool)
    .await?;

    if let Some(prev) = &previous {
        if prev != "pending" && prev != "running" {
            sqlx::query("INSERT INTO job_events (job_id, event_type, note) VALUES ($1, 'analysis_requested', $2)")
                .bind(job_id)
                .bind(if prev == "failed" { "Analysis retried" } else { "Analysis requested" })
                .execute(pool)
                .await?;
        }
    }
    Ok(previous)
}

/// Queue every failed analysis again. Returns how many were queued.
/// Re-queue the user's failed analyses.
pub async fn retry_failed(pool: &PgPool, user_id: Uuid) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE jobs SET analysis_status = 'pending', analysis_trigger = 'manual', analysis_requested_at = NOW(),
                analysis_error = NULL, analysis_attempts = 0, analysis_started_at = NULL, analysis_finished_at = NULL
         WHERE analysis_status = 'failed' AND user_id = $1",
    )
    .bind(user_id)
    .execute(pool)
    .await?;
    Ok(result.rows_affected())
}

#[derive(Debug, FromRow)]
struct StatusRow {
    id: Uuid,
    analysis_status: String,
    analysis_error: Option<String>,
    analysis_attempts: i32,
    analysis_trigger: Option<String>,
    analysis_requested_at: Option<DateTime<Utc>>,
    analysis_started_at: Option<DateTime<Utc>>,
    analysis_finished_at: Option<DateTime<Utc>>,
    has_result: bool,
    method: Option<String>,
    model: Option<String>,
    result_updated_at: Option<DateTime<Utc>>,
    queue_ahead: i64,
    running_count: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct AnalysisStatusView {
    pub job_id: Uuid,
    /// not_requested | pending | running | completed | failed
    pub status: String,
    /// Not analyzed | Queued | Analyzing | Completed | Failed
    pub label: &'static str,
    /// Queued, but no AI worker is online (workers mode). The job keeps its
    /// place and runs when a worker connects.
    pub waiting_for_worker: bool,
    pub error: Option<String>,
    pub attempts: i32,
    /// manual | search | recovery
    pub trigger: Option<String>,
    pub requested_at: Option<DateTime<Utc>>,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
    /// Seconds since the analysis started (running) or how long it took.
    pub elapsed_seconds: Option<i64>,
    /// Per-request Ollama limit; the worker's hard limit adds a margin.
    pub timeout_seconds: Option<u64>,
    /// Jobs ahead of this one (queued only).
    pub queue_position: Option<i64>,
    pub worker_active: bool,
    pub ai_configured: bool,
    pub model: Option<String>,
    /// A stored analysis exists (possibly from an earlier run).
    pub has_result: bool,
    /// ai | rules — method of the stored analysis.
    pub method: Option<String>,
    pub result_model: Option<String>,
    pub result_updated_at: Option<DateTime<Utc>>,
    /// Suggested polling interval while queued/analyzing (0 = stop).
    pub poll_after_ms: u64,
}

pub fn status_label(status: &str) -> &'static str {
    match status {
        "pending" => "Queued",
        "running" => "Analyzing",
        "completed" => "Completed",
        "failed" => "Failed",
        _ => "Not analyzed",
    }
}

const PRIORITY_SQL: &str = "COALESCE(%.analysis_trigger IN ('manual', 'recovery'), FALSE)";

fn priority(alias: &str) -> String {
    PRIORITY_SQL.replace('%', alias)
}

pub async fn status_view(pool: &PgPool, job_id: Uuid) -> Result<Option<AnalysisStatusView>, sqlx::Error> {
    let sql = format!(
        "SELECT j.id, j.analysis_status, j.analysis_error, j.analysis_attempts, j.analysis_trigger,
                j.analysis_requested_at, j.analysis_started_at, j.analysis_finished_at,
                (a.job_id IS NOT NULL) AS has_result, a.method, a.model, a.updated_at AS result_updated_at,
                (SELECT COUNT(*) FROM jobs p
                  WHERE p.analysis_status = 'pending' AND p.id <> j.id
                    AND ({pp} > {pj}
                         OR ({pp} = {pj} AND p.analysis_requested_at < j.analysis_requested_at))) AS queue_ahead,
                (SELECT COUNT(*) FROM jobs r WHERE r.analysis_status = 'running') AS running_count
         FROM jobs j LEFT JOIN job_analyses a ON a.job_id = j.id
         WHERE j.id = $1",
        pp = priority("p"),
        pj = priority("j"),
    );
    let Some(row) = sqlx::query_as::<_, StatusRow>(&sql).bind(job_id).fetch_optional(pool).await? else {
        return Ok(None);
    };
    let mut view = view_from(row, Utc::now());
    // Workers mode: tell the UI the analysis is waiting for a worker.
    if view.status == "pending" && crate::ai::workers_mode() && !crate::ai::ai_available().await {
        view.waiting_for_worker = true;
        view.label = "Waiting for an AI worker";
    }
    Ok(Some(view))
}

fn view_from(row: StatusRow, now: DateTime<Utc>) -> AnalysisStatusView {
    let cfg = ollama::config();
    let elapsed_seconds = match (row.analysis_status.as_str(), row.analysis_started_at, row.analysis_finished_at) {
        ("running", Some(start), _) => Some((now - start).num_seconds().max(0)),
        (_, Some(start), Some(end)) if end >= start => Some((end - start).num_seconds()),
        _ => None,
    };
    let active = matches!(row.analysis_status.as_str(), "pending" | "running");
    AnalysisStatusView {
        job_id: row.id,
        label: status_label(&row.analysis_status),
        queue_position: (row.analysis_status == "pending").then_some(row.queue_ahead + row.running_count),
        poll_after_ms: if active { 2000 } else { 0 },
        status: row.analysis_status,
        error: row.analysis_error,
        attempts: row.analysis_attempts,
        trigger: row.analysis_trigger,
        requested_at: row.analysis_requested_at,
        started_at: row.analysis_started_at,
        finished_at: row.analysis_finished_at,
        elapsed_seconds,
        timeout_seconds: cfg.as_ref().map(|c| c.timeout.as_secs()),
        worker_active: super::worker::analysis_worker_active(),
        ai_configured: cfg.is_some(),
        model: cfg.map(|c| c.model),
        has_result: row.has_result,
        method: row.method,
        result_model: row.model,
        result_updated_at: row.result_updated_at,
        waiting_for_worker: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unchanged_postings_reuse_the_stored_ai_result() {
        let mut job = Job {
            id: Uuid::nil(), company: "Acme".into(), title: "Backend Engineer".into(), location: None,
            work_arrangement: "unknown".into(), employment_type: None, salary_text: None, salary_min: None,
            salary_max: None, salary_currency: None, source: "manual".into(), source_job_id: None, job_url: None,
            description: "Rust services".into(), status: "new".into(), decision_notes: None, notes: None,
            posted_at: None, reviewed_at: None, created_at: Utc::now(), updated_at: Utc::now(),
        };
        let h1 = ai_input_hash("m1", &job);
        assert_eq!(h1, ai_input_hash("m1", &job), "same input → reused");
        assert_ne!(h1, ai_input_hash("m2", &job), "model change → new analysis");
        job.description.push_str(" and Kafka");
        assert_ne!(h1, ai_input_hash("m1", &job), "content change → new analysis");
    }
    use chrono::Duration;

    fn row(status: &str) -> StatusRow {
        StatusRow {
            id: Uuid::nil(),
            analysis_status: status.into(),
            analysis_error: None,
            analysis_attempts: 1,
            analysis_trigger: Some("manual".into()),
            analysis_requested_at: Some(Utc::now()),
            analysis_started_at: None,
            analysis_finished_at: None,
            has_result: false,
            method: None,
            model: None,
            result_updated_at: None,
            queue_ahead: 2,
            running_count: 1,
        }
    }

    #[test]
    fn labels_cover_every_status() {
        assert_eq!(status_label("not_requested"), "Not analyzed");
        assert_eq!(status_label("pending"), "Queued");
        assert_eq!(status_label("running"), "Analyzing");
        assert_eq!(status_label("completed"), "Completed");
        assert_eq!(status_label("failed"), "Failed");
    }

    #[test]
    fn queued_view_reports_position_and_polling() {
        let view = view_from(row("pending"), Utc::now());
        assert_eq!(view.queue_position, Some(3));
        assert_eq!(view.poll_after_ms, 2000);
        assert_eq!(view.elapsed_seconds, None);
    }

    #[test]
    fn running_view_reports_elapsed_and_terminal_stops_polling() {
        let now = Utc::now();
        let mut r = row("running");
        r.analysis_started_at = Some(now - Duration::seconds(42));
        let view = view_from(r, now);
        assert_eq!(view.elapsed_seconds, Some(42));
        assert_eq!(view.queue_position, None);

        let mut done = row("completed");
        done.analysis_started_at = Some(now - Duration::seconds(30));
        done.analysis_finished_at = Some(now - Duration::seconds(5));
        let view = view_from(done, now);
        assert_eq!(view.elapsed_seconds, Some(25));
        assert_eq!(view.poll_after_ms, 0);
    }

    #[test]
    fn priority_sql_uses_alias() {
        assert_eq!(priority("p"), "COALESCE(p.analysis_trigger IN ('manual', 'recovery'), FALSE)");
    }
}
