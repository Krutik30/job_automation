//! Job search engine (MVP).
//!
//! `POST /api/v1/jobs/search` calls [`start_search`] (creates a
//! `job_search_runs` row) and then [`execute_search`] in the background:
//!
//! 1. load search preferences (`job_search_preferences`, single row),
//! 2. fetch every enabled free feed concurrently, one task per source with a
//!    timeout, so one failing source never stops the others,
//! 3. filter by preferences and dedupe within the run and against saved jobs,
//! 4. upsert into the canonical `jobs` table keyed by
//!    `(source, source_job_id)`; `content_hash` tells updated from unchanged;
//!    other sources' copies are linked conservatively ([`super::dedup`]) and
//!    recorded in `job_source_links`,
//! 5. queue new/changed jobs for analysis and start the analysis worker
//!    ([`spawn_analysis`], see [`super::worker`]). Analysis problems never
//!    fail a search.

use chrono::{DateTime, Duration as ChronoDuration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{FromRow, PgPool};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use tokio::task::JoinSet;
use uuid::Uuid;

pub use super::worker::{analysis_worker_active, spawn_analysis};

use super::{
    CleanJob, dedup,
    ollama,
    profiles::ProfileCriteria,
    sources::{
        self, BoardFetch, FeedQuery, SourceContext, SourceError, SourceErrorKind, SourcePosting,
        jobicy, remotive,
    },
    text::contains_term,
};

/// Upper bound for one source (all its requests and retries).
const SOURCE_TIMEOUT: Duration = Duration::from_secs(120);
/// Search-capable feeds get one request per keyword up to this many keywords;
/// beyond that the feed is fetched once and filtered locally.
const MAX_KEYWORD_REQUESTS: usize = 3;
const KEYWORD_REQUEST_DELAY: Duration = Duration::from_millis(500);
pub const NO_MODEL_MESSAGE: &str = "AI-assisted extraction is not configured (OLLAMA_MODEL is empty): \
     jobs get rules-based analysis and a deterministic Job Fit Score.";
pub const NO_PROFILE_MESSAGE: &str = "Your profile has no skills, work experience or projects yet. \
     Add them under My Profile, then click Search Now again to analyze pending jobs.";

// ---------------------------------------------------------------------------
// Preferences
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct SearchPreferences {
    pub keywords: Vec<String>,
    pub locations: Vec<String>,
    pub work_modes: Vec<String>,
    pub excluded_keywords: Vec<String>,
    pub excluded_companies: Vec<String>,
    pub enabled_sources: Vec<String>,
    pub max_results_per_source: i32,
    pub max_age_days: i32,
    pub auto_analyze: bool,
    pub updated_at: DateTime<Utc>,
    /// Discovery scope of this run: india | global | all. Empty for quick
    /// searches and runs from before scopes (treated as `all`).
    #[sqlx(default)]
    pub scope: String,
    /// The user's own sources for this scope (empty = every source that
    /// serves it). Filled by profile runs; never stored with preferences.
    #[sqlx(default)]
    #[serde(skip)]
    pub scope_sources: Vec<String>,
}

impl Default for SearchPreferences {
    /// Mirrors the column defaults in the migration.
    fn default() -> Self {
        Self {
            keywords: Vec::new(),
            locations: Vec::new(),
            work_modes: Vec::new(),
            excluded_keywords: Vec::new(),
            excluded_companies: Vec::new(),
            enabled_sources: sources::FEED_SOURCES.iter().map(|s| s.to_string()).collect(),
            max_results_per_source: 50,
            max_age_days: 30,
            auto_analyze: true,
            updated_at: Utc::now(),
            scope: String::new(),
            scope_sources: Vec::new(),
        }
    }
}

const PREF_COLUMNS: &str = "keywords, locations, work_modes, excluded_keywords, excluded_companies, \
     enabled_sources, max_results_per_source, max_age_days, auto_analyze, updated_at";

/// The user's quick-search preferences (created on first use).
pub async fn load_preferences(pool: &PgPool, user_id: Uuid) -> Result<SearchPreferences, sqlx::Error> {
    sqlx::query("INSERT INTO job_search_preferences (user_id) VALUES ($1) ON CONFLICT (user_id) DO NOTHING")
        .bind(user_id)
        .execute(pool)
        .await?;
    sqlx::query_as::<_, SearchPreferences>(&format!(
        "SELECT {PREF_COLUMNS} FROM job_search_preferences WHERE user_id = $1"
    ))
    .bind(user_id)
    .fetch_one(pool)
    .await
}

#[derive(Debug, Default, Deserialize)]
pub struct PreferencesUpdate {
    pub keywords: Option<Vec<String>>,
    pub locations: Option<Vec<String>>,
    pub work_modes: Option<Vec<String>>,
    pub excluded_keywords: Option<Vec<String>>,
    pub excluded_companies: Option<Vec<String>>,
    pub enabled_sources: Option<Vec<String>>,
    pub max_results_per_source: Option<i32>,
    pub max_age_days: Option<i32>,
    pub auto_analyze: Option<bool>,
}

pub fn validate_update(update: &PreferencesUpdate) -> Result<(), String> {
    if let Some(list) = &update.enabled_sources {
        for source in list {
            let id = source.trim().to_ascii_lowercase();
            if !sources::FEED_SOURCES.contains(&id.as_str()) {
                return Err(format!(
                    "Unsupported source '{source}'. Supported: {}",
                    sources::FEED_SOURCES.join(", ")
                ));
            }
        }
    }
    if let Some(list) = &update.work_modes {
        for mode in list {
            let mode_lower = mode.trim().to_ascii_lowercase();
            if !["remote", "hybrid", "onsite"].contains(&mode_lower.as_str()) {
                return Err(format!("Unsupported work mode '{mode}'. Use remote, hybrid or onsite."));
            }
        }
    }
    if update.max_results_per_source.is_some_and(|v| !(1..=500).contains(&v)) {
        return Err("max_results_per_source must be between 1 and 500".into());
    }
    if update.max_age_days.is_some_and(|v| !(1..=365).contains(&v)) {
        return Err("max_age_days must be between 1 and 365".into());
    }
    Ok(())
}

/// Trim, drop empties and case-insensitive duplicates, cap the length.
fn clean_list(list: Option<Vec<String>>, lowercase: bool) -> Option<Vec<String>> {
    list.map(|items| {
        let mut out: Vec<String> = Vec::new();
        for item in items {
            let item = item.trim();
            let item = if lowercase { item.to_ascii_lowercase() } else { item.to_string() };
            if !item.is_empty()
                && item.chars().count() <= 100
                && !out.iter().any(|o| o.eq_ignore_ascii_case(&item))
            {
                out.push(item);
            }
            if out.len() >= 25 {
                break;
            }
        }
        out
    })
}

pub async fn update_preferences(
    pool: &PgPool,
    user_id: Uuid,
    update: PreferencesUpdate,
) -> Result<SearchPreferences, sqlx::Error> {
    load_preferences(pool, user_id).await?;
    sqlx::query_as::<_, SearchPreferences>(&format!(
        "UPDATE job_search_preferences SET
            keywords = COALESCE($1, keywords),
            locations = COALESCE($2, locations),
            work_modes = COALESCE($3, work_modes),
            excluded_keywords = COALESCE($4, excluded_keywords),
            excluded_companies = COALESCE($5, excluded_companies),
            enabled_sources = COALESCE($6, enabled_sources),
            max_results_per_source = COALESCE($7, max_results_per_source),
            max_age_days = COALESCE($8, max_age_days),
            auto_analyze = COALESCE($9, auto_analyze),
            updated_at = NOW()
         WHERE user_id = $10
         RETURNING {PREF_COLUMNS}"
    ))
    .bind(clean_list(update.keywords, false))
    .bind(clean_list(update.locations, false))
    .bind(clean_list(update.work_modes, true))
    .bind(clean_list(update.excluded_keywords, false))
    .bind(clean_list(update.excluded_companies, false))
    .bind(clean_list(update.enabled_sources, true))
    .bind(update.max_results_per_source)
    .bind(update.max_age_days)
    .bind(update.auto_analyze)
    .bind(user_id)
    .fetch_one(pool)
    .await
}

/// Enabled feed ids in the configured order, without unknown ids, repeats or
/// feeds whose credentials are missing (e.g. Adzuna/Jooble without keys).
pub fn enabled_feed_sources(prefs: &SearchPreferences) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for source in &prefs.enabled_sources {
        let id = source.trim().to_ascii_lowercase();
        if sources::FEED_SOURCES.contains(&id.as_str()) && sources::feed_ready(&id) && !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

/// Lowercased, trimmed, de-duplicated keywords.
pub fn normalized_keywords(prefs: &SearchPreferences) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for keyword in &prefs.keywords {
        let k = keyword.trim().to_lowercase();
        if !k.is_empty() && !out.contains(&k) {
            out.push(k);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Runs
// ---------------------------------------------------------------------------

/// Per-source outcome, stored in `job_search_runs.source_results`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SourceResult {
    pub source: String,
    pub name: String,
    /// running | ok | failed
    pub status: String,
    pub error: Option<String>,
    pub error_kind: Option<String>,
    pub requests: u32,
    /// Records returned by the source.
    pub fetched: usize,
    /// Records that passed validation.
    pub valid: usize,
    /// Records that failed validation.
    pub rejected: usize,
    /// Source-skipped records plus postings filtered out by preferences.
    pub skipped: usize,
    /// Postings that matched the preferences.
    pub matched: usize,
    pub inserted: usize,
    pub updated: usize,
    pub unchanged: usize,
    pub duplicates: usize,
    /// Postings that could not be saved.
    pub failed: usize,
    pub warnings: Vec<String>,
    pub duration_ms: u64,
    /// Discovery-layer counters (queries, boards, pages, robots, quota…).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discovery: Option<Value>,
    // --- Discovery Intelligence (metrics_version 1; absent in older runs) ---
    /// Saved postings with an empty description.
    pub missing_description: usize,
    /// Postings dropped because they are clearly in the other scope.
    pub outside_scope: usize,
    /// Saved postings by region (india, remote_india, …).
    pub regions: std::collections::BTreeMap<String, usize>,
    /// Postings not saved, by reason (filter reasons, invalid_record, …).
    pub reject_reasons: std::collections::BTreeMap<String, usize>,
    /// Saved postings whose extraction was flagged low confidence (v2).
    pub low_confidence: usize,
}

/// Version of the run metrics recorded in `job_search_runs.metrics_version`
/// and `source_results`. Runs before it have `NULL` and are shown as
/// "not recorded" (never estimated).
/// 2: adds `job_search_runs.metrics` (sources selected / zero results,
/// unique employers, retained, low-confidence extractions).
pub const METRICS_VERSION: i16 = 2;

/// Parser version of the shared posting normalisation (`JobInput::clean`
/// and the source adapters), stored on each source link. Bump when
/// extraction or normalisation changes how fields are produced.
pub const PARSER_VERSION: i16 = 1;

impl SourceResult {
    fn new(source: &str) -> Self {
        Self {
            source: source.to_string(),
            name: sources::source_name(source).to_string(),
            status: "running".into(),
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone, FromRow)]
struct RunRow {
    id: Uuid,
    /// Owner (Milestone 5.1).
    user_id: Option<Uuid>,
    status: String,
    trigger: String,
    started_at: DateTime<Utc>,
    completed_at: Option<DateTime<Utc>>,
    discovered: i32,
    matched: i32,
    inserted: i32,
    updated: i32,
    unchanged: i32,
    duplicates: i32,
    skipped: i32,
    failed: i32,
    rejected: i32,
    queued_for_analysis: i32,
    analyzed: i32,
    analysis_failed: i32,
    analysis_state: String,
    analysis_message: Option<String>,
    source_results: Value,
    error: Option<String>,
    profile_id: Option<Uuid>,
    profile_name: Option<String>,
}

const RUN_COLUMNS: &str = "id, status, \"trigger\", started_at, completed_at, discovered, matched, \
     inserted, updated, unchanged, duplicates, skipped, failed, rejected, queued_for_analysis, \
     analyzed, analysis_failed, analysis_state, analysis_message, source_results, error, \
     profile_id, profile_name, user_id";

#[derive(Debug, Serialize)]
pub struct SourceFailure {
    pub source: String,
    pub name: String,
    pub error: String,
}

#[derive(Debug, Serialize)]
pub struct SearchRunView {
    pub id: Uuid,
    /// running | completed | partial | failed
    pub status: String,
    pub trigger: String,
    pub started_at: DateTime<Utc>,
    pub completed_at: Option<DateTime<Utc>>,
    pub sources_attempted: Vec<String>,
    pub sources_succeeded: Vec<String>,
    pub sources_failed: Vec<SourceFailure>,
    pub discovered: i32,
    pub matched: i32,
    pub inserted: i32,
    pub updated: i32,
    pub unchanged: i32,
    pub duplicates: i32,
    pub skipped: i32,
    pub rejected: i32,
    pub failed: i32,
    pub queued_for_analysis: i32,
    pub analyzed: i32,
    pub analysis_failed: i32,
    /// Jobs currently waiting for AI analysis (all runs, live count).
    pub awaiting_analysis: i64,
    /// idle | running | completed | skipped | stopped | handed_off
    pub analysis_state: String,
    pub analysis_message: Option<String>,
    pub ai_model: Option<String>,
    pub source_results: Vec<SourceResult>,
    pub error: Option<String>,
    /// Search profile this run was for (`null` = quick search with the
    /// saved preferences). The name is a snapshot taken when the run started.
    pub profile_id: Option<Uuid>,
    pub profile_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
}

fn view_from(row: RunRow, awaiting: i64) -> SearchRunView {
    let results: Vec<SourceResult> = serde_json::from_value(row.source_results).unwrap_or_default();
    SearchRunView {
        id: row.id,
        status: row.status,
        trigger: row.trigger,
        started_at: row.started_at,
        completed_at: row.completed_at,
        sources_attempted: results.iter().map(|s| s.source.clone()).collect(),
        sources_succeeded: results
            .iter()
            .filter(|s| s.status == "ok")
            .map(|s| s.source.clone())
            .collect(),
        sources_failed: results
            .iter()
            .filter(|s| s.status == "failed")
            .map(|s| SourceFailure {
                source: s.source.clone(),
                name: s.name.clone(),
                error: s.error.clone().unwrap_or_else(|| "Unknown error".into()),
            })
            .collect(),
        discovered: row.discovered,
        matched: row.matched,
        inserted: row.inserted,
        updated: row.updated,
        unchanged: row.unchanged,
        duplicates: row.duplicates,
        skipped: row.skipped,
        rejected: row.rejected,
        failed: row.failed,
        queued_for_analysis: row.queued_for_analysis,
        analyzed: row.analyzed,
        analysis_failed: row.analysis_failed,
        awaiting_analysis: awaiting,
        analysis_state: row.analysis_state,
        analysis_message: row.analysis_message,
        ai_model: ollama::config().map(|c| c.model),
        source_results: results,
        error: row.error,
        profile_id: row.profile_id,
        profile_name: row.profile_name,
        notice: None,
    }
}

/// The user's jobs waiting for analysis.
async fn awaiting_analysis(pool: &PgPool, user_id: Option<Uuid>) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM jobs WHERE analysis_status IN ('pending', 'running') AND user_id IS NOT DISTINCT FROM $1",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await
}

/// One run. `owner = Some(user)` restricts it to that user's runs (API);
/// `None` is for internal callers that already know the run.
pub async fn run_view(pool: &PgPool, id: Uuid, owner: Option<Uuid>) -> Result<Option<SearchRunView>, sqlx::Error> {
    let row = sqlx::query_as::<_, RunRow>(&format!(
        "SELECT {RUN_COLUMNS} FROM job_search_runs WHERE id = $1 AND ($2::uuid IS NULL OR user_id = $2)"
    ))
    .bind(id)
    .bind(owner)
    .fetch_optional(pool)
    .await?;
    match row {
        Some(row) => {
            let awaiting = awaiting_analysis(pool, row.user_id).await?;
            Ok(Some(view_from(row, awaiting)))
        }
        None => Ok(None),
    }
}

pub async fn list_run_views(pool: &PgPool, user_id: Uuid, limit: i64) -> Result<Vec<SearchRunView>, sqlx::Error> {
    list_run_views_for(pool, user_id, limit, None).await
}

/// Recent runs, optionally only those of one search profile.
pub async fn list_run_views_for(
    pool: &PgPool,
    user_id: Uuid,
    limit: i64,
    profile_id: Option<Uuid>,
) -> Result<Vec<SearchRunView>, sqlx::Error> {
    let rows = sqlx::query_as::<_, RunRow>(&format!(
        "SELECT {RUN_COLUMNS} FROM job_search_runs
         WHERE user_id = $3 AND ($2::uuid IS NULL OR profile_id = $2)
         ORDER BY started_at DESC LIMIT $1"
    ))
    .bind(limit.clamp(1, 100))
    .bind(profile_id)
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    let awaiting = awaiting_analysis(pool, Some(user_id)).await?;
    Ok(rows.into_iter().map(|row| view_from(row, awaiting)).collect())
}

#[derive(Debug)]
pub enum StartError {
    AlreadyRunning(Uuid),
    NoSources,
    Db(sqlx::Error),
}

impl From<sqlx::Error> for StartError {
    fn from(error: sqlx::Error) -> Self {
        StartError::Db(error)
    }
}

/// Search profile a run belongs to (stored on the run row).
#[derive(Debug, Clone)]
pub struct RunProfile {
    pub id: Uuid,
    pub name: String,
    /// Snapshot of the profile criteria used for this run.
    pub criteria: Value,
}

/// Create a run row for the saved quick-search preferences. Only one search
/// may run at a time (`uq_job_search_runs_running`).
pub async fn start_search(
    pool: &PgPool,
    user_id: Uuid,
    trigger: &str,
) -> Result<(Uuid, SearchPreferences), StartError> {
    let prefs = load_preferences(pool, user_id).await?;
    let id = begin_run(pool, user_id, trigger, &prefs, None).await?;
    Ok((id, prefs))
}

/// Create a run row for `prefs` (quick search or a search profile).
pub async fn begin_run(
    pool: &PgPool,
    user_id: Uuid,
    trigger: &str,
    prefs: &SearchPreferences,
    profile: Option<&RunProfile>,
) -> Result<Uuid, StartError> {
    // Sources disabled in Source Management are skipped by every search.
    let disabled = super::catalog::disabled(pool).await?;
    let enabled: Vec<String> = enabled_feed_sources(prefs)
        .into_iter()
        .filter(|s| !disabled.contains(s) && super::scope::allowed(&prefs.scope, s, &prefs.scope_sources))
        .collect();
    // A scope may have no feed (e.g. India without an Adzuna key) and still
    // run its discovery layers (career pages, ATS boards, web search).
    let layers = super::web::layer_status()
        .iter()
        .any(|(id, on, _)| *on && super::scope::allowed(&prefs.scope, id, &prefs.scope_sources));
    if enabled.is_empty() && (prefs.scope.is_empty() || !layers) {
        return Err(StartError::NoSources);
    }

    // A run stuck in `running` for this long was interrupted.
    sqlx::query(
        "UPDATE job_search_runs
         SET status = 'failed', completed_at = NOW(),
             error = 'Interrupted: the search did not finish'
         WHERE status = 'running' AND started_at < NOW() - INTERVAL '15 minutes'",
    )
    .execute(pool)
    .await?;

    let initial: Vec<SourceResult> = enabled.iter().map(|s| SourceResult::new(s)).collect();
    let inserted = sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO job_search_runs (status, \"trigger\", source_results, profile_id, profile_name, criteria, user_id, scope)
         VALUES ('running', $1, $2, $3, $4, $5, $6, $7) RETURNING id",
    )
    .bind(trigger)
    .bind(json!(initial))
    .bind(profile.map(|p| p.id))
    .bind(profile.map(|p| p.name.clone()))
    .bind(profile.map(|p| p.criteria.clone()))
    .bind(user_id)
    .bind(Some(prefs.scope.as_str()).filter(|s| !s.is_empty()).map(super::scope::of))
    .fetch_one(pool)
    .await;

    match inserted {
        Ok(id) => Ok(id),
        Err(sqlx::Error::Database(db)) if db.code().as_deref() == Some("23505") => {
            let running = sqlx::query_scalar::<_, Uuid>(
                "SELECT id FROM job_search_runs WHERE status = 'running' AND user_id = $1
                 ORDER BY started_at DESC LIMIT 1",
            )
            .bind(user_id)
            .fetch_optional(pool)
            .await?;
            match running {
                Some(id) => Err(StartError::AlreadyRunning(id)),
                None => Err(StartError::Db(sqlx::Error::Database(db))),
            }
        }
        Err(e) => Err(e.into()),
    }
}

/// Run the search to completion (fetch, filter, save) and then start the
/// analysis worker. Never panics on source or Ollama failures; a database
/// failure marks the run `failed`.
pub async fn execute_search(pool: PgPool, run_id: Uuid, prefs: SearchPreferences) {
    execute(pool, run_id, prefs, None).await
}

/// Like [`execute_search`], for a search profile: postings must also pass the
/// profile criteria, and matched jobs are linked to the profile.
pub async fn execute_profile_search(pool: PgPool, run_id: Uuid, prefs: SearchPreferences, criteria: ProfileCriteria) {
    execute(pool, run_id, prefs, Some(criteria)).await
}

async fn execute(pool: PgPool, run_id: Uuid, prefs: SearchPreferences, criteria: Option<ProfileCriteria>) {
    if let Err(error) = run_search(&pool, run_id, &prefs, criteria.as_ref()).await {
        tracing::error!(%run_id, %error, "Job search failed");
        let _ = sqlx::query(
            "UPDATE job_search_runs
             SET status = 'failed', completed_at = NOW(), error = $2,
                 analysis_state = CASE WHEN analysis_state = 'idle' THEN 'skipped' ELSE analysis_state END
             WHERE id = $1",
        )
        .bind(run_id)
        .bind(format!("Database error while saving jobs: {error}"))
        .execute(&pool)
        .await;
    }
}

/// Mark runs and analyses left `running` by a previous backend process.
pub async fn recover_interrupted(pool: &PgPool) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE job_search_runs
         SET status = 'failed', completed_at = NOW(),
             error = 'Interrupted: the backend stopped during this search'
         WHERE status = 'running'",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "UPDATE job_search_runs
         SET analysis_state = 'stopped', analysis_message = 'Interrupted: the backend restarted.'
         WHERE analysis_state = 'running'",
    )
    .execute(pool)
    .await?;
    // Analyses left `running` are re-queued with priority (or failed after
    // repeated interruptions); the watchdog started in main.rs runs them.
    let recovered = super::worker::recover_on_startup(pool).await?;
    if recovered > 0 {
        tracing::info!(recovered, "Re-queued analyses interrupted by the previous backend process");
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Fetching
// ---------------------------------------------------------------------------

/// Result of fetching one source for a search.
#[derive(Debug)]
pub struct SourceFetch {
    pub fetch: BoardFetch,
    pub requests: u32,
    /// The source already applied the keyword search server-side.
    pub server_filtered: bool,
    /// Discovery-layer counters (web search, ATS registry, career pages).
    pub discovery: Option<Value>,
}

#[derive(Debug)]
pub struct FetchedSource {
    pub source: String,
    pub result: Result<SourceFetch, SourceError>,
    pub elapsed: Duration,
}

fn supports_search(source: &str) -> bool {
    [remotive::ID, jobicy::ID, sources::adzuna::ID, sources::jooble::ID].contains(&source)
}

fn merge_fetch(target: &mut BoardFetch, other: BoardFetch) {
    target.pages += other.pages;
    target.raw_count += other.raw_count;
    for posting in other.postings {
        if !target.postings.iter().any(|p| p.external_id == posting.external_id) {
            target.postings.push(posting);
        }
    }
    target.rejected.extend(other.rejected);
    target.skipped.extend(other.skipped);
    target.warnings.extend(other.warnings);
}

/// Location sent to sources that take one: the first configured location
/// (India-wide default happens in the adapter).
fn feed_location(prefs: &SearchPreferences) -> Option<String> {
    prefs.locations.iter().map(|l| l.trim()).find(|l| !l.is_empty()).map(str::to_string)
}

async fn fetch_source(
    ctx: &SourceContext,
    source: &str,
    prefs: &SearchPreferences,
) -> Result<SourceFetch, SourceError> {
    let limit = prefs.max_results_per_source.clamp(1, 500) as usize;
    let keywords = normalized_keywords(prefs);

    if supports_search(source) && !keywords.is_empty() && keywords.len() <= MAX_KEYWORD_REQUESTS {
        let mut merged: Option<BoardFetch> = None;
        let mut first_error: Option<SourceError> = None;
        let mut failures = Vec::new();
        let mut requests = 0u32;
        for (index, keyword) in keywords.iter().enumerate() {
            if index > 0 {
                tokio::time::sleep(KEYWORD_REQUEST_DELAY).await;
            }
            requests += 1;
            let query = FeedQuery { keywords: vec![keyword.clone()], limit, location: feed_location(prefs) };
            match sources::fetch_feed(ctx, source, &query).await {
                Ok(fetch) => {
                    merged = Some(match merged.take() {
                        Some(mut target) => {
                            merge_fetch(&mut target, fetch);
                            target
                        }
                        None => fetch,
                    });
                }
                Err(error) => {
                    failures.push(format!("Search for '{keyword}' failed: {}", error.message));
                    if first_error.is_none() {
                        first_error = Some(error);
                    }
                }
            }
        }
        return match merged {
            Some(mut fetch) => {
                fetch.warnings.extend(failures);
                Ok(SourceFetch { fetch, requests, server_filtered: true, discovery: None })
            }
            None => Err(first_error
                .unwrap_or_else(|| SourceError::invalid_response("The source returned no response"))),
        };
    }

    let query = FeedQuery { keywords, limit, location: feed_location(prefs) };
    let fetch = sources::fetch_feed(ctx, source, &query).await?;
    Ok(SourceFetch { fetch, requests: 1, server_filtered: false, discovery: None })
}

/// Fetch all enabled feeds concurrently. Every enabled source gets exactly
/// one entry, in the configured order, whether it succeeded or not.
pub async fn fetch_sources(ctx: &SourceContext, prefs: &SearchPreferences) -> Vec<FetchedSource> {
    let enabled = enabled_feed_sources(prefs);
    // DISCOVERY_MAX_CONCURRENT_SOURCES (0 = all at once, the default):
    // small servers bound parallel HTTP fetches and parsed responses.
    let limit = crate::config::deployment::current().discovery_max_concurrent_sources;
    let permits = (limit > 0).then(|| std::sync::Arc::new(tokio::sync::Semaphore::new(limit)));
    let mut set = JoinSet::new();
    for source in enabled.iter().cloned() {
        let ctx = ctx.clone();
        let prefs = prefs.clone();
        let permits = permits.clone();
        set.spawn(async move {
            // The per-source timeout starts once a slot is free.
            let _permit = match &permits {
                Some(p) => p.clone().acquire_owned().await.ok(),
                None => None,
            };
            let started = Instant::now();
            let result = match tokio::time::timeout(SOURCE_TIMEOUT, fetch_source(&ctx, &source, &prefs)).await {
                Ok(result) => result,
                Err(_) => Err(SourceError::new(
                    SourceErrorKind::Network,
                    format!(
                        "{} did not respond within {} seconds",
                        sources::source_name(&source),
                        SOURCE_TIMEOUT.as_secs()
                    ),
                )),
            };
            FetchedSource { source, result, elapsed: started.elapsed() }
        });
    }

    let mut done: HashMap<String, FetchedSource> = HashMap::new();
    while let Some(joined) = set.join_next().await {
        match joined {
            Ok(fetched) => {
                done.insert(fetched.source.clone(), fetched);
            }
            Err(error) => tracing::error!(%error, "Job source task failed"),
        }
    }

    enabled
        .into_iter()
        .map(|source| {
            done.remove(&source).unwrap_or_else(|| FetchedSource {
                result: Err(SourceError::new(
                    SourceErrorKind::Network,
                    "Internal error while fetching this source",
                )),
                source,
                elapsed: Duration::ZERO,
            })
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Filtering
// ---------------------------------------------------------------------------

/// A job location is allowed when no locations are configured, the job has
/// no location, it is open worldwide, or it mentions a preferred location.
fn location_allowed(location: Option<&str>, preferred: &[String]) -> bool {
    let Some(location) = location else { return true };
    if preferred.is_empty() {
        return true;
    }
    let location = location.to_lowercase();
    let open = location.trim() == "remote"
        || ["worldwide", "anywhere", "global"].iter().any(|w| location.contains(w));
    // Indian city aliases (Bangalore/Bengaluru, Gurgaon/Gurugram, Delhi NCR…).
    open || preferred.iter().any(|l| !l.trim().is_empty() && super::locations::location_matches(l, &location))
}

pub struct Filter<'a> {
    pub prefs: &'a SearchPreferences,
    /// Lowercased keywords to match locally (empty = no keyword filter).
    pub keywords: &'a [String],
    pub cutoff: NaiveDate,
    /// Extra search-profile criteria (titles, phrases, employment type,
    /// experience, salary). `None` for the quick search.
    pub criteria: Option<&'a ProfileCriteria>,
}

impl Filter<'_> {
    /// Discovery cycles: only explicit exclusions, location scope and age
    /// filter; relevance is used for ranking only.
    pub fn show_all(&self) -> bool {
        self.criteria.is_some_and(|c| c.show_all)
    }

    /// Why a posting does not match the preferences, if it does not.
    pub fn reject_reason(&self, posting: &SourcePosting) -> Option<&'static str> {
        let job = &posting.job;
        let title = job.title.to_lowercase();
        let company = job.company.to_lowercase();

        let excluded_company = self.prefs.excluded_companies.iter().any(|c| {
            let c = c.trim().to_lowercase();
            !c.is_empty() && company.contains(&c)
        });
        if excluded_company {
            return Some("excluded company");
        }
        let excluded_keyword = self.prefs.excluded_keywords.iter().any(|k| {
            let k = k.trim().to_lowercase();
            !k.is_empty() && contains_term(&title, &k)
        });
        if excluded_keyword {
            return Some("excluded keyword");
        }
        if job.posted_at.is_some_and(|d| d < self.cutoff) {
            return Some("older than the maximum age");
        }
        if !self.prefs.work_modes.is_empty() {
            let mode = job.work_arrangement.as_deref().unwrap_or("unknown");
            if mode != "unknown" && !self.prefs.work_modes.iter().any(|m| m.eq_ignore_ascii_case(mode)) {
                return Some("work mode");
            }
        }
        if !location_allowed(job.location.as_deref(), &self.prefs.locations) {
            return Some("location");
        }
        // Show-all discovery (Milestone 4): keywords only rank, never exclude.
        if !self.keywords.is_empty() && !self.show_all() {
            let tags: Vec<String> = sources::strings_of(posting.metadata.get("tags"))
                .into_iter()
                .map(|t| t.to_lowercase())
                .collect();
            let description = job.description.as_deref().unwrap_or("").to_lowercase();
            let hit = self.keywords.iter().any(|k| {
                contains_term(&title, k)
                    || tags.iter().any(|t| t == k)
                    // Without tags, fall back to the description.
                    || (tags.is_empty() && contains_term(&description, k))
            });
            if !hit {
                return Some("keywords");
            }
        }
        if let Some(criteria) = self.criteria {
            return criteria.reject_reason(posting);
        }
        None
    }
}

// ---------------------------------------------------------------------------
// Saving
// ---------------------------------------------------------------------------

/// Outcome of saving one posting, with the canonical job id when known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Upsert {
    Inserted(Uuid),
    Updated(Uuid),
    /// `None` when the row was inserted concurrently by another request.
    Unchanged(Option<Uuid>),
    /// The existing job this posting duplicates.
    Duplicate(Uuid),
}

impl Upsert {
    pub fn job_id(&self) -> Option<Uuid> {
        match self {
            Upsert::Inserted(id) | Upsert::Updated(id) | Upsert::Duplicate(id) => Some(*id),
            Upsert::Unchanged(id) => *id,
        }
    }
}

/// Link a saved job to the search profile that found it.
async fn record_profile_match(
    pool: &PgPool,
    job_id: Uuid,
    run_id: Uuid,
    criteria: &ProfileCriteria,
    terms: &Value,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO job_search_profile_matches (job_id, profile_id, first_run_id, last_run_id, matched_terms)
         VALUES ($1, $2, $3, $3, $4)
         ON CONFLICT (job_id, profile_id) DO UPDATE SET
            last_run_id = EXCLUDED.last_run_id,
            matched_terms = EXCLUDED.matched_terms,
            last_matched_at = NOW()",
    )
    .bind(job_id)
    .bind(criteria.profile_id)
    .bind(run_id)
    .bind(terms)
    .execute(pool)
    .await?;
    Ok(())
}

async fn record_event(
    pool: &PgPool,
    job_id: Uuid,
    event_type: &str,
    note: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO job_events (job_id, event_type, note) VALUES ($1, $2, $3)")
        .bind(job_id)
        .bind(event_type)
        .bind(note)
        .execute(pool)
        .await?;
    Ok(())
}

fn source_metadata(posting: &SourcePosting) -> Value {
    let mut meta = match &posting.metadata {
        Value::Object(map) => map.clone(),
        _ => serde_json::Map::new(),
    };
    meta.insert("external_id".into(), json!(posting.external_id));
    meta.insert("source_name".into(), json!(sources::source_name(&posting.source)));
    if !posting.board.trim().is_empty() {
        // Lets a later full-board import tell which postings disappeared.
        meta.insert("board".into(), json!(posting.board));
    }
    if let Some(department) = &posting.department {
        meta.insert("department".into(), json!(department));
    }
    if !posting.warnings.is_empty() {
        meta.insert("warnings".into(), json!(posting.warnings));
    }
    Value::Object(meta)
}

/// Record (or refresh) where a canonical job was seen.
async fn upsert_link(
    pool: &PgPool,
    user_id: Uuid,
    job_id: Uuid,
    posting: &SourcePosting,
    clean: &CleanJob,
    reason: &str,
) -> Result<(), sqlx::Error> {
    if clean.source_job_id.is_none() {
        return Ok(());
    }
    // Provenance (Discovery Intelligence): canonical URL, content hash,
    // how the fields were extracted and by which parser version. The first
    // discovery time is never changed; last seen / fetched move forward.
    let method = posting
        .metadata
        .get("extraction_method")
        .and_then(Value::as_str)
        .map(|m| m.chars().take(30).collect::<String>())
        .unwrap_or_else(|| if posting.source == "manual" { "manual".into() } else { "source_api".into() });
    sqlx::query(
        "INSERT INTO job_source_links (job_id, source, source_job_id, job_url, apply_url, posted_at, match_reason, user_id,
                                       canonical_url, content_hash, extraction_method, parser_version, last_fetched_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, NOW())
         ON CONFLICT (user_id, source, source_job_id) WHERE source_job_id IS NOT NULL DO UPDATE SET
            last_seen_at = NOW(),
            last_fetched_at = NOW(),
            listing_status = 'active',
            job_url = COALESCE(EXCLUDED.job_url, job_source_links.job_url),
            apply_url = COALESCE(EXCLUDED.apply_url, job_source_links.apply_url),
            posted_at = COALESCE(EXCLUDED.posted_at, job_source_links.posted_at),
            canonical_url = COALESCE(EXCLUDED.canonical_url, job_source_links.canonical_url),
            content_hash = EXCLUDED.content_hash,
            extraction_method = EXCLUDED.extraction_method,
            parser_version = EXCLUDED.parser_version",
    )
    .bind(job_id)
    .bind(&clean.source)
    .bind(&clean.source_job_id)
    .bind(&clean.job_url)
    .bind(super::safe_http_url(posting.apply_url.as_deref()))
    .bind(clean.posted_at)
    .bind(reason)
    .bind(user_id)
    .bind(&clean.url_normalized)
    .bind(&posting.content_hash)
    .bind(method)
    .bind(PARSER_VERSION)
    .execute(pool)
    .await?;
    Ok(())
}

/// Record that `job` may duplicate `other` (pending review). Stored once per
/// pair, whatever the order.
pub async fn record_duplicate_candidate(
    pool: &PgPool,
    user_id: Uuid,
    job: Uuid,
    other: Uuid,
    score: f32,
    reasons: &[&str],
) -> Result<(), sqlx::Error> {
    if job == other {
        return Ok(());
    }
    sqlx::query(
        "INSERT INTO job_duplicate_candidates (user_id, job_id, candidate_job_id, score, reasons, rules_version)
         VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (user_id, LEAST(job_id, candidate_job_id), GREATEST(job_id, candidate_job_id)) DO NOTHING",
    )
    .bind(user_id)
    .bind(job)
    .bind(other)
    .bind(score)
    .bind(reasons.iter().map(|r| r.to_string()).collect::<Vec<_>>())
    .bind(DEDUP_RULES_VERSION)
    .execute(pool)
    .await?;
    record_event(pool, job, "possible_duplicate", "Possibly the same vacancy as another saved job; review it under Possible duplicates").await?;
    Ok(())
}

/// Version of the duplicate rules (`dedup.rs`) stored with each candidate.
pub const DEDUP_RULES_VERSION: i16 = 1;

/// An existing job considered as a possible duplicate of a new posting.
#[derive(Debug, FromRow)]
struct DuplicateCandidate {
    id: Uuid,
    source: String,
    source_job_id: Option<String>,
    fingerprint: String,
    url_normalized: Option<String>,
    location: Option<String>,
    description: String,
    requisition: Option<String>,
}

/// Employer requisition id from source metadata (Greenhouse
/// `requisition_id`; other keys when an adapter provides them).
pub fn requisition_of(metadata: &Value) -> Option<&str> {
    ["requisition_id", "req_id", "requisitionId", "job_req_id"]
        .iter()
        .find_map(|k| metadata.get(*k).and_then(Value::as_str))
        .map(str::trim)
        .filter(|r| !r.is_empty() && r.len() <= 100)
}

async fn insert_job(
    pool: &PgPool,
    user_id: Uuid,
    posting: &SourcePosting,
    clean: &CleanJob,
    metadata: &Value,
    auto_analyze: bool,
    repost_of: Option<Uuid>,
) -> Result<Option<Uuid>, sqlx::Error> {
    let (analysis_status, requested_at, trigger) = if auto_analyze {
        ("pending", Some(Utc::now()), Some("search"))
    } else {
        ("not_requested", None, None)
    };
    sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO jobs (
            company, title, location, work_arrangement, employment_type, salary_text,
            salary_min, salary_max, salary_currency, source, source_job_id, job_url,
            url_normalized, fingerprint, description, posted_at, apply_url, source_metadata,
            content_hash, last_seen_at, last_verified_at, analysis_status, analysis_requested_at,
            analysis_trigger, repost_of, reposted_at, user_id
         ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,NOW(),NOW(),$20,$21,$22,$23,
                   CASE WHEN $23::uuid IS NULL THEN NULL ELSE NOW() END, $24)
         ON CONFLICT (user_id, source, source_job_id) WHERE source_job_id IS NOT NULL DO NOTHING
         RETURNING id",
    )
    .bind(&clean.company)
    .bind(&clean.title)
    .bind(&clean.location)
    .bind(&clean.work_arrangement)
    .bind(&clean.employment_type)
    .bind(&clean.salary_text)
    .bind(clean.salary_min)
    .bind(clean.salary_max)
    .bind(&clean.salary_currency)
    .bind(&clean.source)
    .bind(&clean.source_job_id)
    .bind(&clean.job_url)
    .bind(&clean.url_normalized)
    .bind(&clean.fingerprint)
    .bind(&clean.description)
    .bind(clean.posted_at)
    .bind(super::safe_http_url(posting.apply_url.as_deref()))
    .bind(metadata)
    .bind(&posting.content_hash)
    .bind(analysis_status)
    .bind(requested_at)
    .bind(trigger)
    .bind(repost_of)
    .bind(user_id)
    .fetch_optional(pool)
    .await
}

/// Save one source posting into the canonical `jobs` table.
///
/// 1. Same source + source id as a canonical job → refresh it (freshness,
///    changed content, repost by a moved posting date). A shorter/empty
///    description never replaces a complete one.
/// 2. Same source + source id already linked to another canonical job → only
///    refresh the link and `last_seen_at`.
/// 3. New posting → conservative duplicate check ([`dedup::classify`]):
///    confident duplicates are linked to the existing job (its data,
///    including manual edits, is kept); a same-source copy with a new id and
///    near-identical content is saved as a new job marked as a repost of the
///    old one; anything uncertain is saved as a separate job.
/// All lookups and writes are scoped to `user_id`: two users discovering
/// the same posting get separate job rows (Milestone 5.1).
pub async fn upsert_posting(
    pool: &PgPool,
    user_id: Uuid,
    posting: &SourcePosting,
    clean: &CleanJob,
    auto_analyze: bool,
) -> Result<Upsert, sqlx::Error> {
    let name = sources::source_name(&clean.source);
    let metadata = source_metadata(posting);

    // --- 1. This exact posting is a canonical job ----------------------------
    let existing = sqlx::query_as::<_, (Uuid, Option<String>, Option<NaiveDate>, String)>(
        "SELECT id, content_hash, posted_at, description FROM jobs WHERE source = $1 AND source_job_id = $2 AND user_id = $3",
    )
    .bind(&clean.source)
    .bind(&clean.source_job_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await?;

    if let Some((id, hash, old_posted, old_description)) = existing {
        upsert_link(pool, user_id, id, posting, clean, "origin").await?;
        if hash.as_deref() == Some(posting.content_hash.as_str()) {
            sqlx::query(
                "UPDATE jobs SET last_seen_at = NOW(), last_verified_at = NOW(), missed_checks = 0 WHERE id = $1",
            )
            .bind(id)
            .execute(pool)
            .await?;
            return Ok(Upsert::Unchanged(Some(id)));
        }
        let reposted = dedup::is_repost_date(old_posted, clean.posted_at);
        let keep_description = dedup::keep_existing_description(&old_description, &clean.description);
        let description = if keep_description { &old_description } else { &clean.description };
        // Content changed: refresh source fields, keep the user's status and
        // notes, and queue a new analysis (unless one is already queued or
        // running).
        sqlx::query(
            "UPDATE jobs SET
                company = $2, title = $3, location = $4, work_arrangement = $5,
                employment_type = $6, salary_text = $7, salary_min = $8, salary_max = $9,
                salary_currency = $10, job_url = $11, url_normalized = $12, fingerprint = $13,
                description = $14, posted_at = COALESCE($15, posted_at), apply_url = $16, source_metadata = $17,
                content_hash = $18, last_seen_at = NOW(), last_verified_at = NOW(), missed_checks = 0,
                updated_at = NOW(),
                reposted_at = CASE WHEN $20 THEN NOW() ELSE reposted_at END,
                repost_count = repost_count + CASE WHEN $20 THEN 1 ELSE 0 END,
                analysis_trigger = CASE WHEN $19 AND analysis_status NOT IN ('pending', 'running')
                                        THEN 'search' ELSE analysis_trigger END,
                analysis_requested_at = CASE WHEN $19 AND analysis_status NOT IN ('pending', 'running')
                                             THEN NOW() ELSE analysis_requested_at END,
                analysis_attempts = CASE WHEN $19 AND analysis_status NOT IN ('pending', 'running')
                                         THEN 0 ELSE analysis_attempts END,
                analysis_error = CASE WHEN $19 AND analysis_status NOT IN ('pending', 'running')
                                      THEN NULL ELSE analysis_error END,
                analysis_status = CASE WHEN $19 AND analysis_status <> 'running'
                                       THEN 'pending' ELSE analysis_status END
             WHERE id = $1",
        )
        .bind(id)
        .bind(&clean.company)
        .bind(&clean.title)
        .bind(&clean.location)
        .bind(&clean.work_arrangement)
        .bind(&clean.employment_type)
        .bind(&clean.salary_text)
        .bind(clean.salary_min)
        .bind(clean.salary_max)
        .bind(&clean.salary_currency)
        .bind(&clean.job_url)
        .bind(&clean.url_normalized)
        .bind(&clean.fingerprint)
        .bind(description)
        .bind(clean.posted_at)
        .bind(super::safe_http_url(posting.apply_url.as_deref()))
        .bind(&metadata)
        .bind(&posting.content_hash)
        .bind(auto_analyze)
        .bind(reposted)
        .execute(pool)
        .await?;
        let mut note = format!("Posting changed on {name}; details refreshed");
        if keep_description {
            note.push_str(" (the new description was empty or much shorter, so the existing one was kept)");
        }
        record_event(pool, id, "source_updated", &note).await?;
        if reposted {
            record_event(
                pool,
                id,
                "reposted",
                &format!(
                    "{name} moved the posting date from {} to {}",
                    old_posted.map(|d| d.to_string()).unwrap_or_default(),
                    clean.posted_at.map(|d| d.to_string()).unwrap_or_default()
                ),
            )
            .await?;
        }
        return Ok(Upsert::Updated(id));
    }

    // --- 2. Already linked to a canonical job as a duplicate ------------------
    if clean.source_job_id.is_some() {
        let linked = sqlx::query_scalar::<_, Uuid>(
            "SELECT job_id FROM job_source_links WHERE source = $1 AND source_job_id = $2 AND user_id = $3",
        )
        .bind(&clean.source)
        .bind(&clean.source_job_id)
        .bind(user_id)
        .fetch_optional(pool)
        .await?;
        if let Some(job_id) = linked {
            upsert_link(pool, user_id, job_id, posting, clean, "same_url").await?;
            sqlx::query("UPDATE jobs SET last_seen_at = NOW() WHERE id = $1")
                .bind(job_id)
                .execute(pool)
                .await?;
            return Ok(Upsert::Duplicate(job_id));
        }
    }

    // --- 3. New posting: conservative duplicate / repost detection -------------
    let candidates = sqlx::query_as::<_, DuplicateCandidate>(
        "SELECT id, source, source_job_id, fingerprint, url_normalized, location, description,
                COALESCE(source_metadata->>'requisition_id', source_metadata->>'req_id', source_metadata->>'requisitionId',
                         source_metadata->>'job_req_id') AS requisition
         FROM jobs
         WHERE user_id = $3 AND (($1::text IS NOT NULL AND url_normalized = $1) OR fingerprint = $2)
         ORDER BY created_at
         LIMIT 20",
    )
    .bind(&clean.url_normalized)
    .bind(&clean.fingerprint)
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    let incoming = dedup::Posting {
        fingerprint: &clean.fingerprint,
        url_normalized: clean.url_normalized.as_deref(),
        location: clean.location.as_deref(),
        description: &clean.description,
        requisition: requisition_of(&posting.metadata),
    };
    let mut decision: Option<(DuplicateCandidate, dedup::Match)> = None;
    // Level 4: possible duplicates (recorded for review, never merged).
    let mut probable: Vec<(Uuid, f32, Vec<&'static str>)> = Vec::new();
    for candidate in candidates {
        let existing = dedup::Posting {
            fingerprint: &candidate.fingerprint,
            url_normalized: candidate.url_normalized.as_deref(),
            location: candidate.location.as_deref(),
            description: &candidate.description,
            requisition: candidate.requisition.as_deref(),
        };
        if let Some(kind) = dedup::classify(&incoming, &existing) {
            decision = Some((candidate, kind));
            break;
        }
        if let Some((score, reasons)) = dedup::probable(&incoming, &existing) {
            probable.push((candidate.id, score, reasons));
        }
    }

    match decision {
        // Same source, new id, same content: a repost. Keep both records.
        Some((old, dedup::Match::SameContent))
            if old.source == clean.source && old.source_job_id != clean.source_job_id =>
        {
            let Some(id) = insert_job(pool, user_id, posting, clean, &metadata, auto_analyze, Some(old.id)).await? else {
                return Ok(Upsert::Unchanged(None));
            };
            upsert_link(pool, user_id, id, posting, clean, "origin").await?;
            record_event(pool, id, "reposted", &format!("Reposted on {name} under a new id; earlier posting kept as history")).await?;
            record_event(pool, old.id, "reposted", &format!("A newer copy of this posting appeared on {name}")).await?;
            Ok(Upsert::Inserted(id))
        }
        Some((existing, kind)) => {
            upsert_link(pool, user_id, existing.id, posting, clean, kind.reason()).await?;
            // Never touch manually entered jobs; fill an empty description only.
            let fill = existing.source != "manual"
                && existing.description.trim().is_empty()
                && !clean.description.trim().is_empty();
            sqlx::query(
                "UPDATE jobs SET last_seen_at = NOW(),
                        description = CASE WHEN $2 THEN $3 ELSE description END
                 WHERE id = $1",
            )
            .bind(existing.id)
            .bind(fill)
            .bind(&clean.description)
            .execute(pool)
            .await?;
            let reason = match kind {
                dedup::Match::SameRequisition => "same employer requisition id",
                dedup::Match::SameUrl => "same URL",
                dedup::Match::SameContent => "same company, title, location and description",
            };
            record_event(pool, existing.id, "source_linked", &format!("Also listed on {name} ({reason})")).await?;
            Ok(Upsert::Duplicate(existing.id))
        }
        None => match insert_job(pool, user_id, posting, clean, &metadata, auto_analyze, None).await? {
            Some(id) => {
                upsert_link(pool, user_id, id, posting, clean, "origin").await?;
                record_event(pool, id, "created", &format!("Discovered via {name}")).await?;
                for (other, score, reasons) in &probable {
                    record_duplicate_candidate(pool, user_id, id, *other, *score, reasons).await?;
                }
                Ok(Upsert::Inserted(id))
            }
            // Inserted concurrently by another request.
            None => Ok(Upsert::Unchanged(None)),
        },
    }
}

/// Mark postings seen without changing them (board imports that filtered a
/// posting out still prove it is listed).
pub async fn touch_seen(pool: &PgPool, user_id: Uuid, source: &str, source_job_ids: &[String]) -> Result<(), sqlx::Error> {
    if source_job_ids.is_empty() {
        return Ok(());
    }
    sqlx::query(
        "UPDATE jobs SET last_seen_at = NOW(), last_verified_at = NOW(), missed_checks = 0
         WHERE source = $1 AND source_job_id = ANY($2) AND user_id = $3",
    )
    .bind(source)
    .bind(source_job_ids)
    .bind(user_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// After a *successful full* company-board fetch: postings of that board
/// that were not in the response get one more missed check (1-2 = possibly
/// expired, 3+ = expired, inferred). Returns how many jobs were missing.
pub async fn record_board_check(
    pool: &PgPool,
    user_id: Uuid,
    source: &str,
    board: &str,
    present_source_ids: &[String],
) -> Result<u64, sqlx::Error> {
    let missing = sqlx::query_as::<_, (Uuid, i32)>(
        "UPDATE jobs SET missed_checks = missed_checks + 1
         WHERE source = $1 AND source_metadata->>'board' = $2 AND user_id = $4
           AND source_job_id IS NOT NULL AND NOT (source_job_id = ANY($3))
           AND source_closed_at IS NULL
         RETURNING id, missed_checks",
    )
    .bind(source)
    .bind(board)
    .bind(present_source_ids)
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    // Provenance: this source no longer lists these postings.
    let ids: Vec<Uuid> = missing.iter().map(|(id, _)| *id).collect();
    if !ids.is_empty() {
        sqlx::query("UPDATE job_source_links SET listing_status = 'not_seen' WHERE job_id = ANY($1) AND source = $2 AND user_id = $3")
            .bind(&ids)
            .bind(source)
            .bind(user_id)
            .execute(pool)
            .await?;
    }
    let name = sources::source_name(source);
    for (id, misses) in &missing {
        let note = match *misses {
            1 => format!("Not found on the {name} board '{board}' (possibly expired)"),
            m if m == super::freshness::EXPIRED_MISSES => {
                format!("Not found on the {name} board '{board}' in {m} consecutive checks (inferred expired)")
            }
            _ => continue,
        };
        record_event(pool, *id, "source_missing", &note).await?;
    }
    Ok(missing.len() as u64)
}

/// Store a source-published closing date (`metadata.expires_at`, RFC 3339 or
/// `YYYY-MM-DD`). Never inferred; adapters set it only when the source
/// provides one. Failures are logged, never fatal.
pub async fn record_expiry(pool: &PgPool, job_id: Uuid, posting: &SourcePosting) {
    let Some(raw) = posting.metadata.get("expires_at").and_then(Value::as_str) else { return };
    let parsed = DateTime::parse_from_rfc3339(raw.trim())
        .map(|d| d.with_timezone(&Utc))
        .ok()
        .or_else(|| {
            chrono::NaiveDate::parse_from_str(raw.get(..10)?, "%Y-%m-%d")
                .ok()
                .and_then(|d| d.and_hms_opt(23, 59, 59))
                .map(|d| d.and_utc())
        });
    let Some(expires) = parsed else { return };
    if let Err(error) = sqlx::query("UPDATE jobs SET expires_at = $2 WHERE id = $1 AND expires_at IS DISTINCT FROM $2")
        .bind(job_id)
        .bind(expires)
        .execute(pool)
        .await
    {
        tracing::warn!(%job_id, %error, "Could not store the source closing date");
    }
}

fn error_kind_name(kind: SourceErrorKind) -> Option<String> {
    serde_json::to_value(kind)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
}

/// Classify up to `batch` jobs that have no region yet (jobs saved before
/// regions existed, manual jobs). Called by the leader's watchdog; bounded
/// so a large backlog never loads at once. Returns how many were done.
pub async fn classify_unclassified(pool: &PgPool, batch: i64) -> Result<usize, sqlx::Error> {
    let rows = sqlx::query_as::<_, (Uuid, Option<String>, String, Option<String>)>(
        "SELECT id, location, work_arrangement, source_metadata->>'country'
         FROM jobs WHERE region IS NULL OR region_rules_version IS NULL OR region_rules_version < $2
         ORDER BY created_at DESC LIMIT $1",
    )
    .bind(batch.clamp(1, 1000))
    .bind(super::region::RULES_VERSION)
    .fetch_all(pool)
    .await?;
    for (id, location, arrangement, country) in &rows {
        let class = super::region::classify(location.as_deref(), arrangement, country.as_deref());
        set_region(pool, *id, &class).await?;
    }
    Ok(rows.len())
}

/// Scope of a run (`all` for quick searches and older runs).
fn active_scope(prefs: &SearchPreferences) -> String {
    super::scope::of(&prefs.scope).to_string()
}

/// Store a job's region classification (rules version included).
pub async fn set_region(pool: &PgPool, job_id: Uuid, class: &super::region::Classification) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE jobs SET region = $2, country_code = $3, eligibility = $4, region_rules_version = $5, india_eligible = $6 WHERE id = $1",
    )
    .bind(job_id)
    .bind(class.region.id())
    .bind(class.country_code)
    .bind(&class.eligibility)
    .bind(super::region::RULES_VERSION)
    .bind(class.india_eligible)
    .execute(pool)
    .await?;
    Ok(())
}

async fn run_search(
    pool: &PgPool,
    run_id: Uuid,
    prefs: &SearchPreferences,
    criteria: Option<&ProfileCriteria>,
) -> Result<(), sqlx::Error> {
    // Every job this run saves belongs to the run's owner.
    let user_id = sqlx::query_scalar::<_, Option<Uuid>>("SELECT user_id FROM job_search_runs WHERE id = $1")
        .bind(run_id)
        .fetch_one(pool)
        .await?
        .ok_or_else(|| sqlx::Error::Protocol("search run has no owner".into()))?;
    let disabled = super::catalog::disabled(pool).await?;
    let mut active = prefs.clone();
    active.enabled_sources.retain(|s| {
        let id = s.trim().to_ascii_lowercase();
        !disabled.contains(&id) && super::scope::allowed(&active_scope(prefs), &id, &prefs.scope_sources)
    });
    let prefs = &active;
    let run_started = Utc::now();
    let mut employers: std::collections::HashSet<String> = std::collections::HashSet::new();
    let ctx = SourceContext::default();
    let mut fetched = fetch_sources(&ctx, prefs).await;
    // Internet discovery layers (web search, ATS registry, career pages)
    // feed the same filtering, dedup, saving and analysis below.
    let skills = super::profiles::career_skill_names(pool, user_id).await.unwrap_or_default();
    fetched.extend(super::web::discover(pool, &ctx, user_id, prefs, &skills).await);

    let cutoff = Utc::now().date_naive() - ChronoDuration::days(i64::from(prefs.max_age_days.clamp(1, 365)));
    let limit = prefs.max_results_per_source.clamp(1, 500) as usize;
    let keywords = normalized_keywords(prefs);
    let mut results: Vec<SourceResult> = Vec::new();

    for item in fetched {
        let source = item.source;
        let mut sr = SourceResult::new(&source);
        sr.duration_ms = item.elapsed.as_millis() as u64;

        let sf = match item.result {
            Ok(sf) => sf,
            Err(error) => {
                tracing::warn!(%source, kind = ?error.kind, error = %error.message, "Job source failed");
                super::catalog::record_sync(pool, &source, Err(&error.message)).await;
                sr.status = "failed".into();
                sr.error = Some(error.message);
                sr.error_kind = error_kind_name(error.kind);
                results.push(sr);
                continue;
            }
        };

        sr.status = "ok".into();
        sr.discovery = sf.discovery.clone();
        if !sf.fetch.rejected.is_empty() {
            sr.reject_reasons.insert("invalid_source_record".into(), sf.fetch.rejected.len());
        }
        super::catalog::record_sync(pool, &source, Ok(sf.fetch.raw_count)).await;
        sr.requests = sf.requests;
        sr.fetched = sf.fetch.raw_count;
        sr.valid = sf.fetch.postings.len();
        sr.rejected = sf.fetch.rejected.len();
        sr.skipped = sf.fetch.skipped.len();
        sr.warnings = sf.fetch.warnings.iter().take(5).cloned().collect();

        // Server-side keyword search already applied: do not filter again.
        // Profile runs match terms through the profile criteria instead
        // (title-word matching, keywords, exact phrases).
        let local_keywords: &[String] =
            if sf.server_filtered || criteria.is_some() { &keywords[..0] } else { &keywords[..] };
        let filter = Filter { prefs, keywords: local_keywords, cutoff, criteria };

        for posting in sf.fetch.postings {
            if let Some(reason) = filter.reject_reason(&posting) {
                sr.skipped += 1;
                *sr.reject_reasons.entry(reason.to_string()).or_default() += 1;
                continue;
            }
            if sr.matched >= limit && !filter.show_all() {
                sr.skipped += 1;
                *sr.reject_reasons.entry("per_source_limit".into()).or_default() += 1;
                continue;
            }
            sr.matched += 1;

            let clean = match posting.job.clone().clean() {
                Ok(clean) => clean,
                Err(_) => {
                    sr.rejected += 1;
                    *sr.reject_reasons.entry("invalid_record".into()).or_default() += 1;
                    continue;
                }
            };
            // Region (India / Global) from the location, the work
            // arrangement and the source's own eligibility hint.
            let hint = posting.metadata.get("country").and_then(Value::as_str);
            let class = super::region::classify(clean.location.as_deref(), &clean.work_arrangement, hint);
            if !super::scope::region_allowed(&active_scope(prefs), class.region, class.india_eligible) {
                sr.matched -= 1;
                sr.skipped += 1;
                sr.outside_scope += 1;
                *sr.reject_reasons.entry("outside_scope".into()).or_default() += 1;
                continue;
            }
            if clean.description.trim().is_empty() {
                sr.missing_description += 1;
            }
            // Cross-source copies (also within this run) are detected
            // conservatively in `upsert_posting`; a matching title alone is
            // not enough to merge.
            let saved = upsert_posting(pool, user_id, &posting, &clean, prefs.auto_analyze).await;
            if let Some(job_id) = saved.as_ref().ok().and_then(Upsert::job_id) {
                record_expiry(pool, job_id, &posting).await;
            }
            if let (Some(criteria), Some(job_id)) = (criteria, saved.as_ref().ok().and_then(Upsert::job_id)) {
                let terms = criteria.matched_terms(&posting);
                if let Err(error) = record_profile_match(pool, job_id, run_id, criteria, &terms).await {
                    tracing::warn!(%job_id, %error, "Could not link job to search profile");
                }
            }
            if let Ok(Upsert::Inserted(id) | Upsert::Updated(id)) = &saved {
                if let Err(error) = set_region(pool, *id, &class).await {
                    tracing::warn!(job_id = %id, %error, "Could not store the job's region");
                }
            }
            if saved.is_ok() {
                *sr.regions.entry(class.region.id().to_string()).or_default() += 1;
                employers.insert(clean.company.trim().to_lowercase());
                if posting.metadata.get("extraction_confidence").and_then(Value::as_str) == Some("low") {
                    sr.low_confidence += 1;
                }
            }
            match saved {
                Ok(Upsert::Inserted(_)) => sr.inserted += 1,
                Ok(Upsert::Updated(_)) => sr.updated += 1,
                Ok(Upsert::Unchanged(_)) => sr.unchanged += 1,
                Ok(Upsert::Duplicate(_)) => sr.duplicates += 1,
                Err(error) => {
                    tracing::error!(%source, external_id = %posting.external_id, %error, "Could not save job");
                    if sr.failed == 0 {
                        sr.warnings.push(format!("Could not save some jobs: {error}"));
                    }
                    sr.failed += 1;
                }
            }
        }
        tracing::info!(
            %source, fetched = sr.fetched, matched = sr.matched, inserted = sr.inserted,
            updated = sr.updated, unchanged = sr.unchanged, duplicates = sr.duplicates,
            "Job source processed"
        );
        results.push(sr);
    }

    let sum = |f: fn(&SourceResult) -> usize| results.iter().map(f).sum::<usize>() as i32;
    let discovered = sum(|r| r.fetched);
    let matched = sum(|r| r.matched);
    let inserted = sum(|r| r.inserted);
    let updated = sum(|r| r.updated);
    let unchanged = sum(|r| r.unchanged);
    let duplicates = sum(|r| r.duplicates);
    let skipped = sum(|r| r.skipped);
    let rejected = sum(|r| r.rejected);
    let failed = sum(|r| r.failed);
    let queued = if prefs.auto_analyze { inserted + updated } else { 0 };

    let failed_sources = results.iter().filter(|r| r.status == "failed").count();
    let (status, error) = if failed_sources == results.len() {
        ("failed", Some("All job sources failed. See source errors.".to_string()))
    } else if failed_sources > 0 {
        ("partial", None)
    } else {
        ("completed", None)
    };

    // Without OLLAMA_MODEL the worker still produces rules-based analyses.
    let (analysis_state, analysis_message) = if !prefs.auto_analyze {
        ("skipped", Some("Automatic analysis is turned off in search preferences.".to_string()))
    } else if ollama::config().is_none() {
        ("running", Some(NO_MODEL_MESSAGE.to_string()))
    } else {
        ("running", None)
    };

    // Discovery Intelligence: run-level aggregates. Duplicate candidates
    // and expiries are counted from rows written since this run started
    // (one search runs per user at a time).
    let mut reasons: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    let mut regions: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for r in &results {
        for (k, v) in &r.reject_reasons {
            *reasons.entry(k.clone()).or_default() += v;
        }
        for (k, v) in &r.regions {
            *regions.entry(k.clone()).or_default() += v;
        }
    }
    let candidates = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM job_duplicate_candidates WHERE user_id = $1 AND created_at >= $2",
    )
    .bind(user_id)
    .bind(run_started)
    .fetch_one(pool)
    .await
    .unwrap_or(0);
    // Postings inferred expired during this run (missing from their board
    // in consecutive checks; see `record_board_check`).
    let expired = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM job_events e JOIN jobs j ON j.id = e.job_id
         WHERE j.user_id = $1 AND e.event_type = 'source_missing' AND e.note LIKE '%inferred expired%'
           AND e.created_at >= $2",
    )
    .bind(user_id)
    .bind(run_started)
    .fetch_one(pool)
    .await
    .unwrap_or(0);
    let outside: usize = results.iter().map(|r| r.outside_scope).sum();
    let metrics = json!({
        "sources_selected": prefs.enabled_sources.len(),
        "sources_attempted": results.len(),
        "sources_succeeded": results.iter().filter(|r| r.status == "ok").count(),
        "sources_failed": results.iter().filter(|r| r.status == "failed").count(),
        "sources_zero_results": results.iter().filter(|r| r.status == "ok" && r.fetched == 0).count(),
        "unique_employers": employers.len(),
        "retained": results.iter().map(|r| r.inserted + r.updated + r.unchanged + r.duplicates).sum::<usize>(),
        "low_confidence": results.iter().map(|r| r.low_confidence).sum::<usize>(),
    });
    sqlx::query(
        "UPDATE job_search_runs SET metrics_version = $2, rejected_reasons = $3, region_counts = $4,
                duplicate_candidates = $5, expired = $6, outside_scope = $7, metrics = $8
         WHERE id = $1",
    )
    .bind(run_id)
    .bind(METRICS_VERSION)
    .bind(json!(reasons))
    .bind(json!(regions))
    .bind(candidates as i32)
    .bind(expired as i32)
    .bind(outside as i32)
    .bind(&metrics)
    .execute(pool)
    .await?;

    sqlx::query(
        "UPDATE job_search_runs SET
            status = $2, completed_at = NOW(), discovered = $3, matched = $4, inserted = $5,
            updated = $6, unchanged = $7, duplicates = $8, skipped = $9, failed = $10,
            rejected = $11, queued_for_analysis = $12, source_results = $13, error = $14,
            analysis_state = $15, analysis_message = $16
         WHERE id = $1",
    )
    .bind(run_id)
    .bind(status)
    .bind(discovered)
    .bind(matched)
    .bind(inserted)
    .bind(updated)
    .bind(unchanged)
    .bind(duplicates)
    .bind(skipped)
    .bind(failed)
    .bind(rejected)
    .bind(queued)
    .bind(json!(results))
    .bind(error)
    .bind(analysis_state)
    .bind(analysis_message)
    .execute(pool)
    .await?;

    tracing::info!(
        %run_id, status, discovered, inserted, updated, unchanged, duplicates, skipped, rejected,
        failed, "Job search finished"
    );

    if analysis_state == "running" {
        spawn_analysis(pool.clone(), Some(run_id)).await;
    }
    Ok(())
}

// AI analysis lives in `super::worker` (queue, worker, recovery) and
// `super::intelligence` (one analysis end to end).

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::sources::ParseOutcome;

    fn posting(value: Value) -> SourcePosting {
        match remotive::parse_job(&value) {
            ParseOutcome::Accepted(p) => *p,
            _ => panic!("fixture posting should be valid"),
        }
    }

    fn rust_job() -> SourcePosting {
        posting(json!({
            "id": 1, "url": "https://remotive.com/remote-jobs/x/1", "title": "Senior Rust Engineer",
            "company_name": "Acme", "candidate_required_location": "Europe",
            "publication_date": Utc::now().format("%Y-%m-%dT%H:%M:%S").to_string(),
            "tags": ["rust", "postgres"], "description": "<p>Build services.</p>"
        }))
    }

    fn filter_for(prefs: &SearchPreferences, keywords: &[String]) -> Option<&'static str> {
        let cutoff = Utc::now().date_naive() - ChronoDuration::days(i64::from(prefs.max_age_days));
        Filter { prefs, keywords, cutoff, criteria: None }.reject_reason(&rust_job())
    }

    #[test]
    fn profile_criteria_apply_after_preferences() {
        let prefs = SearchPreferences::default();
        let cutoff = Utc::now().date_naive() - ChronoDuration::days(30);
        let matching = ProfileCriteria { include_keywords: vec!["rust".into()], ..Default::default() };
        let filter = Filter { prefs: &prefs, keywords: &[], cutoff, criteria: Some(&matching) };
        assert_eq!(filter.reject_reason(&rust_job()), None);
        let other = ProfileCriteria { titles: vec!["Data Scientist".into()], ..Default::default() };
        let filter = Filter { prefs: &prefs, keywords: &[], cutoff, criteria: Some(&other) };
        assert_eq!(filter.reject_reason(&rust_job()), Some("profile titles / keywords"));
    }

    #[test]
    fn filters_by_preferences() {
        let prefs = SearchPreferences::default();
        assert_eq!(filter_for(&prefs, &[]), None);
        assert_eq!(filter_for(&prefs, &["rust".to_string()]), None);
        assert_eq!(filter_for(&prefs, &["postgres".to_string()]), None, "tag match");
        assert_eq!(filter_for(&prefs, &["python".to_string()]), Some("keywords"));

        let prefs = SearchPreferences { excluded_keywords: vec!["Senior".into()], ..Default::default() };
        assert_eq!(filter_for(&prefs, &[]), Some("excluded keyword"));

        let prefs = SearchPreferences { excluded_companies: vec!["acme".into()], ..Default::default() };
        assert_eq!(filter_for(&prefs, &[]), Some("excluded company"));

        let prefs = SearchPreferences { locations: vec!["India".into()], ..Default::default() };
        assert_eq!(filter_for(&prefs, &[]), Some("location"));
        let prefs = SearchPreferences { locations: vec!["europe".into()], ..Default::default() };
        assert_eq!(filter_for(&prefs, &[]), None);

        let prefs = SearchPreferences { work_modes: vec!["onsite".into()], ..Default::default() };
        assert_eq!(filter_for(&prefs, &[]), Some("work mode"));
    }

    #[test]
    fn old_postings_are_filtered() {
        let prefs = SearchPreferences::default();
        let old = posting(json!({
            "id": 2, "url": "https://remotive.com/remote-jobs/x/2", "title": "Engineer",
            "company_name": "Acme", "publication_date": "2020-01-01T00:00:00"
        }));
        let cutoff = Utc::now().date_naive() - ChronoDuration::days(30);
        let filter = Filter { prefs: &prefs, keywords: &[], cutoff, criteria: None };
        assert_eq!(filter.reject_reason(&old), Some("older than the maximum age"));
    }

    #[test]
    fn merge_dedupes_postings() {
        let mut a = BoardFetch::new("remotive", "");
        a.raw_count = 1;
        a.postings.push(rust_job());
        let mut b = BoardFetch::new("remotive", "");
        b.raw_count = 1;
        b.postings.push(rust_job());
        b.warnings.push("w".into());
        merge_fetch(&mut a, b);
        assert_eq!(a.raw_count, 2);
        assert_eq!(a.postings.len(), 1);
        assert_eq!(a.warnings, vec!["w"]);
    }

    #[test]
    fn preference_normalization() {
        let prefs = SearchPreferences {
            keywords: vec![" Rust ".into(), "rust".into(), "".into(), "Go".into()],
            enabled_sources: vec!["RemoteOK".into(), "remotive".into(), "remotive".into(), "workday".into()],
            ..Default::default()
        };
        assert_eq!(normalized_keywords(&prefs), vec!["rust", "go"]);
        assert_eq!(enabled_feed_sources(&prefs), vec!["remoteok", "remotive"]);
        assert_eq!(
            clean_list(Some(vec![" a ".into(), "A".into(), "".into()]), false),
            Some(vec!["a".to_string()])
        );
    }

    #[test]
    fn validates_preference_updates() {
        assert!(validate_update(&PreferencesUpdate::default()).is_ok());
        let bad_source = PreferencesUpdate { enabled_sources: Some(vec!["linkedin".into()]), ..Default::default() };
        assert!(validate_update(&bad_source).is_err());
        let bad_mode = PreferencesUpdate { work_modes: Some(vec!["moon".into()]), ..Default::default() };
        assert!(validate_update(&bad_mode).is_err());
        let bad_limit = PreferencesUpdate { max_results_per_source: Some(0), ..Default::default() };
        assert!(validate_update(&bad_limit).is_err());
    }

    #[test]
    fn view_reports_source_outcomes() {
        let mut ok = SourceResult::new("remotive");
        ok.status = "ok".into();
        let mut failed = SourceResult::new("remoteok");
        failed.status = "failed".into();
        failed.error = Some("HTTP 503".into());
        let row = RunRow {
            user_id: None,
            id: Uuid::nil(),
            profile_id: None,
            profile_name: None,
            status: "partial".into(),
            trigger: "manual".into(),
            started_at: Utc::now(),
            completed_at: None,
            discovered: 10,
            matched: 5,
            inserted: 3,
            updated: 1,
            unchanged: 1,
            duplicates: 0,
            skipped: 5,
            failed: 0,
            rejected: 0,
            queued_for_analysis: 4,
            analyzed: 2,
            analysis_failed: 0,
            analysis_state: "running".into(),
            analysis_message: None,
            source_results: json!([ok, failed]),
            error: None,
        };
        let view = view_from(row, 2);
        assert_eq!(view.sources_attempted, vec!["remotive", "remoteok"]);
        assert_eq!(view.sources_succeeded, vec!["remotive"]);
        assert_eq!(view.sources_failed.len(), 1);
        assert_eq!(view.sources_failed[0].name, "Remote OK");
        assert_eq!(view.sources_failed[0].error, "HTTP 503");
        assert_eq!(view.awaiting_analysis, 2);
    }
}
