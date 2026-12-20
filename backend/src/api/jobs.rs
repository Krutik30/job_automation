//! HTTP API for job collection, review, analysis and the job workspace.

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::FromRow;
use std::collections::HashSet;
use uuid::Uuid;

use crate::{
    api::sources::source_error,
    auth::CurrentUser,
    errors::app_error::AppError,
    jobs::{
        self, Job, JobInput, catalog,
        analysis::{FitAnalysis, JdAnalysis},
        freshness,
        intelligence::{self, AnalysisStatusView},
        search::{self, Upsert},
        sources,
    },
    state::AppState,
};

fn db_error(error: sqlx::Error) -> AppError { AppError::internal(error) }

/// IDOR guard (Milestone 5.1): the job must belong to the caller. Another
/// user's job answers exactly like a missing one (404).
async fn owns_job(state: &AppState, user: &CurrentUser, id: Uuid) -> Result<(), AppError> {
    let owned = sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM jobs WHERE id = $1 AND user_id = $2)")
        .bind(id)
        .bind(user.id)
        .fetch_one(&state.db)
        .await
        .map_err(db_error)?;
    if owned { Ok(()) } else { Err(AppError::not_found("Job not found")) }
}

const JOB_COLUMNS: &str = "id, company, title, location, work_arrangement, employment_type,
    salary_text, salary_min, salary_max, salary_currency, source, source_job_id, job_url,
    description, status, decision_notes, notes, posted_at, reviewed_at, created_at, updated_at";

#[derive(Debug, Deserialize)]
pub struct ListJobsQuery {
    pub status: Option<String>,
    pub search: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
    /// Only jobs found by this search profile.
    pub search_profile_id: Option<Uuid>,
    /// Inbox view: new | recent | reposted | possibly_expired | expired |
    /// high_fit | needs_analysis | analysis_failed | shortlisted | rejected.
    pub view: Option<String>,
    /// newest (default, backward compatible) | match | posted | discovered | company.
    /// `match` ranks strong → good → stretch → weak → not scored, then freshness.
    pub sort: Option<String>,
    /// 1 | 3 | 7 | 14 | 30: posted within N days (jobs whose source gives
    /// no posting date use their discovery date instead; flagged in the UI).
    pub posted_within_days: Option<i32>,
    /// india | global | all (default): regional scope of the list. Jobs with
    /// an unknown or not-yet-classified region appear under `all` only.
    pub scope: Option<String>,
    /// One region (india, remote_india, hybrid_india, global_remote,
    /// country, unknown).
    pub region: Option<String>,
    /// Include jobs you confirmed as duplicates (hidden by default).
    pub include_duplicates: Option<bool>,
}

/// Fixed ORDER BY clauses (only these constants are interpolated).
fn sort_sql(sort: Option<&str>) -> Result<&'static str, AppError> {
    Ok(match sort.map(str::trim).unwrap_or("newest") {
        "" | "newest" => "x.created_at DESC",
        "match" => "x.match_tier ASC, x.fit_score DESC NULLS LAST, COALESCE(x.posted_at, x.first_seen_at::date) DESC, x.first_seen_at DESC",
        "posted" => "x.posted_at DESC NULLS LAST, x.first_seen_at DESC",
        "discovered" => "x.first_seen_at DESC",
        "company" => "LOWER(x.company) ASC, LOWER(x.title) ASC",
        _ => return Err(AppError::bad_request("Invalid sort. Use newest, match, posted, discovered or company")),
    })
}

#[derive(Debug, Serialize, FromRow)]
pub struct JobEvent {
    pub id: Uuid,
    pub job_id: Uuid,
    pub event_type: String,
    pub from_status: Option<String>,
    pub to_status: Option<String>,
    pub note: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateJobRequest {
    #[serde(flatten)]
    pub job: JobInput,
    pub status: Option<String>,
    pub decision_notes: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ExtractRequest { pub url: String }

#[derive(Debug, Deserialize)]
pub struct ImportBoardRequest {
    pub source: String,
    pub board: String,
    #[serde(default)]
    pub keywords: String,
    #[serde(default)]
    pub location: String,
}

#[derive(Debug, Serialize)]
pub struct ImportBoardResponse {
    pub source: String,
    pub board: String,
    pub fetched: usize,
    pub imported: usize,
    /// Postings linked to an existing job from another source / URL.
    pub duplicates: usize,
    /// Postings already saved from this board (refreshed).
    pub updated: usize,
    pub unchanged: usize,
    /// Source records that failed validation (missing id/title, malformed).
    pub rejected: usize,
    /// Source records intentionally ignored (unlisted, repeated ids).
    pub skipped: usize,
    /// Saved jobs of this board that were not in this (successful) fetch.
    pub missing_from_board: u64,
    pub jobs: Vec<Job>,
}

#[derive(Debug, Serialize)]
pub struct AnalysisResponse {
    pub job_id: Uuid,
    /// ai (Ollama-assisted extraction) | rules
    pub method: String,
    pub model: Option<String>,
    pub jd_analysis: JdAnalysis,
    pub fit_analysis: FitAnalysis,
    pub fit_score: Option<i16>,
    pub fit_label: String,
    pub description_hash: String,
    pub warnings: Vec<String>,
    /// Legacy (pre-Milestone 2) Ollama match result; `null` for new analyses.
    pub match_details: Option<Value>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

async fn record_event(
    state: &AppState,
    job_id: Uuid,
    event_type: &str,
    from_status: Option<&str>,
    to_status: Option<&str>,
    note: Option<&str>,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO job_events (job_id, event_type, from_status, to_status, note)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(job_id)
    .bind(event_type)
    .bind(from_status)
    .bind(to_status)
    .bind(note)
    .execute(&state.db)
    .await
    .map_err(db_error)?;
    Ok(())
}

/// Save a manually entered job. Manual jobs are never merged with or
/// overwritten by discovered postings.
async fn insert_clean_job(state: &AppState, user: &CurrentUser, input: JobInput) -> Result<Option<Job>, AppError> {
    let clean = input.clean().map_err(AppError::bad_request)?;

    // Prefer exact URL identity. Fingerprint is a fallback for manually entered
    // records without a URL; it is not used to collapse distinct URLs.
    let duplicate_exists = if let Some(url) = &clean.url_normalized {
        sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM jobs WHERE url_normalized = $1 AND user_id = $2)",
        )
        .bind(url)
        .bind(user.id)
        .fetch_one(&state.db)
        .await
        .map_err(db_error)?
    } else {
        sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM jobs WHERE fingerprint = $1 AND job_url IS NULL AND user_id = $2)",
        )
        .bind(&clean.fingerprint)
        .bind(user.id)
        .fetch_one(&state.db)
        .await
        .map_err(db_error)?
    };
    if duplicate_exists { return Ok(None); }

    let inserted = sqlx::query_as::<_, Job>(&format!(
        "INSERT INTO jobs (
            company, title, location, work_arrangement, employment_type, salary_text,
            salary_min, salary_max, salary_currency, source, source_job_id, job_url,
            url_normalized, fingerprint, description, notes, posted_at, user_id
         ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18)
         ON CONFLICT DO NOTHING
         RETURNING {JOB_COLUMNS}"
    ))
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
    .bind(&clean.notes)
    .bind(clean.posted_at)
    .bind(user.id)
    .fetch_optional(&state.db)
    .await
    .map_err(db_error)?;

    if let Some(job) = &inserted {
        record_event(state, job.id, "created", None, Some(&job.status), Some("Job saved")).await?;
    }
    Ok(inserted)
}

/// `GET /api/v1/jobs` — inbox list. Filters compose: `status`, `search`,
/// `search_profile_id` and `view`.
pub async fn list_jobs(
    State(state): State<AppState>,
    user: CurrentUser,
    Query(params): Query<ListJobsQuery>,
) -> Result<Json<Vec<jobs::JobListItem>>, AppError> {
    if let Some(status) = params.status.as_deref()
        && !jobs::JOB_STATUSES.contains(&status)
    {
        return Err(AppError::bad_request("Invalid job status"));
    }
    let view_sql = match params.view.as_deref().map(str::trim).filter(|v| !v.is_empty() && *v != "all") {
        None => "TRUE",
        Some(view) => freshness::view_condition(view).ok_or_else(|| {
            AppError::bad_request(format!("Invalid view. Use one of: all, {}", freshness::VIEWS.join(", ")))
        })?,
    };
    let order_sql = sort_sql(params.sort.as_deref())?;
    if params.posted_within_days.is_some_and(|d| ![1, 3, 7, 14, 30].contains(&d)) {
        return Err(AppError::bad_request("posted_within_days must be 1, 3, 7, 14 or 30"));
    }
    let limit = params.limit.unwrap_or(50).clamp(1, 500);
    let offset = params.offset.unwrap_or(0).max(0);
    let search = params.search.as_deref().unwrap_or("").trim();
    let scope_raw = params.scope.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("all");
    if !jobs::scope::valid(scope_raw) {
        return Err(AppError::bad_request("scope must be india, global or all"));
    }
    let scope_sql = jobs::scope::region_sql(scope_raw);
    let region = params.region.as_deref().map(str::trim).filter(|r| !r.is_empty());
    if region.is_some_and(|r| !jobs::region::REGION_IDS.contains(&r)) {
        return Err(AppError::bad_request("Unknown region"));
    }
    let duplicates_sql = if params.include_duplicates.unwrap_or(false) { "TRUE" } else { "j.duplicate_of IS NULL" };
    let sql = format!(
        "SELECT x.* FROM (
            SELECT j.id, j.company, j.title, j.location, j.work_arrangement,
                j.employment_type, j.salary_text, j.source, j.job_url, j.status,
                j.posted_at, j.created_at, j.updated_at,
                LEFT(j.description, 320) AS description_preview,
                a.fit_score, a.fit_label, a.method AS analysis_method,
                a.updated_at AS analyzed_at,
                j.apply_url, j.analysis_status, j.analysis_error,
                a.model AS analysis_model,
                COALESCE(a.match_details -> 'matching_skills',
                    (SELECT jsonb_agg(s ->> 'skill')
                     FROM jsonb_array_elements(COALESCE(a.fit_analysis -> 'skills', '[]'::jsonb)) s
                     WHERE s ->> 'status' = 'demonstrated')) AS matching_skills,
                COALESCE(a.match_details -> 'missing_required_skills',
                    (SELECT jsonb_agg(s ->> 'skill')
                     FROM jsonb_array_elements(COALESCE(a.fit_analysis -> 'skills', '[]'::jsonb)) s
                     WHERE s ->> 'importance' = 'required'
                       AND s ->> 'status' IN ('not_evidenced', 'learning'))) AS missing_skills,
                COALESCE(a.match_details ->> 'explanation', a.fit_analysis ->> 'summary') AS match_explanation,
                j.analysis_requested_at, j.analysis_started_at, j.analysis_finished_at,
                {state} AS freshness, {reason} AS freshness_reason,
                j.first_seen_at, j.last_seen_at, j.last_verified_at, j.reposted_at, j.lifecycle_override,
                (SELECT COUNT(*) FROM job_source_links l WHERE l.job_id = j.id) AS source_count,
                a.fit_analysis ->> 'confidence' AS fit_confidence,
                -- Internet discovery: how the posting was extracted.
                j.source_metadata ->> 'extraction_method' AS extraction_method,
                j.source_metadata ->> 'extraction_confidence' AS extraction_confidence,
                -- Milestone 3: card fields and ranking tier.
                j.salary_min, j.salary_max, j.salary_currency, j.expires_at,
                (a.jd_analysis -> 'experience' ->> 'min_years')::float8 AS experience_min,
                (a.jd_analysis -> 'experience' ->> 'max_years')::float8 AS experience_max,
                a.jd_analysis -> 'required_skills' AS required_skills,
                (SELECT array_agg(p.name ORDER BY p.name) FROM job_search_profile_matches m
                 JOIN job_search_profiles p ON p.id = m.profile_id WHERE m.job_id = j.id) AS profile_names,
                CASE a.fit_label WHEN 'strong_fit' THEN 1 WHEN 'good_fit' THEN 2 WHEN 'stretch' THEN 3
                                 WHEN 'weak_fit' THEN 4 ELSE 5 END AS match_tier,
                j.region, j.country_code::text AS country_code, j.eligibility, j.duplicate_of,
                (SELECT COUNT(*) FROM job_duplicate_candidates c
                 WHERE c.status = 'pending' AND c.user_id = j.user_id
                   AND (c.job_id = j.id OR c.candidate_job_id = j.id)) AS possible_duplicates
            FROM jobs j LEFT JOIN job_analyses a ON a.job_id = j.id
            WHERE j.user_id = $7 AND ($1::text IS NULL OR j.status = $1)
              AND {scope_sql} AND {duplicates_sql}
              AND ($8::text IS NULL OR COALESCE(j.region, 'unknown') = $8)
              AND ($2 = '' OR j.company ILIKE '%' || $2 || '%'
                   OR j.title ILIKE '%' || $2 || '%' OR COALESCE(j.location,'') ILIKE '%' || $2 || '%')
              AND ($5::uuid IS NULL OR EXISTS (
                   SELECT 1 FROM job_search_profile_matches m
                   WHERE m.job_id = j.id AND m.profile_id = $5))
         ) x
         WHERE {view_sql}
           AND ($6::int IS NULL OR x.posted_at >= CURRENT_DATE - $6::int
                OR (x.posted_at IS NULL AND x.first_seen_at >= NOW() - make_interval(days => $6::int)))
         ORDER BY {order_sql} LIMIT $3 OFFSET $4",
        state = freshness::STATE_SQL,
        reason = freshness::REASON_SQL,
    );
    let rows = sqlx::query_as::<_, jobs::JobListItem>(&sql)
        .bind(params.status)
        .bind(search)
        .bind(limit)
        .bind(offset)
        .bind(params.search_profile_id)
        .bind(params.posted_within_days)
        .bind(user.id)
        .bind(region)
        .fetch_all(&state.db)
        .await
        .map_err(db_error)?;
    Ok(Json(rows))
}

pub async fn create_job(
    State(state): State<AppState>,
    user: CurrentUser,
    Json(input): Json<JobInput>,
) -> Result<(StatusCode, Json<Job>), AppError> {
    let job = insert_clean_job(&state, &user, input).await?
        .ok_or_else(|| AppError::conflict("This job appears to have already been saved"))?;
    Ok((StatusCode::CREATED, Json(job)))
}

async fn fetch_job(state: &AppState, user: &CurrentUser, id: Uuid) -> Result<Job, AppError> {
    sqlx::query_as::<_, Job>(&format!("SELECT {JOB_COLUMNS} FROM jobs WHERE id = $1 AND user_id = $2"))
        .bind(id)
        .bind(user.id)
        .fetch_optional(&state.db)
        .await
        .map_err(db_error)?
        .ok_or_else(|| AppError::not_found("Job not found"))
}

pub async fn get_job(
    State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>,
) -> Result<Json<Job>, AppError> {
    Ok(Json(fetch_job(&state, &user, id).await?))
}

pub async fn update_job(
    State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(input): Json<UpdateJobRequest>,
) -> Result<Json<Job>, AppError> {
    if let Some(status) = input.status.as_deref() {
        if !jobs::JOB_STATUSES.contains(&status) { return Err(AppError::bad_request("Invalid job status")); }
    }
    let clean = input.job.clean().map_err(AppError::bad_request)?;
    let previous = fetch_job(&state, &user, id).await?;
    let status = input.status.unwrap_or_else(|| previous.status.clone());
    let job = sqlx::query_as::<_, Job>(&format!(
        "UPDATE jobs SET company=$2, title=$3, location=$4, work_arrangement=$5,
            employment_type=$6, salary_text=$7, salary_min=$8, salary_max=$9,
            salary_currency=$10, source=$11, source_job_id=$12, job_url=$13,
            url_normalized=$14, fingerprint=$15, description=$16, notes=$17,
            posted_at=$18, status=$19, decision_notes=COALESCE($20, decision_notes),
            reviewed_at=CASE WHEN $19 IN ('reviewed','shortlisted','rejected') THEN NOW() ELSE reviewed_at END,
            updated_at=NOW()
         WHERE id=$1 AND user_id=$21
         RETURNING {JOB_COLUMNS}"
    ))
    .bind(id).bind(&clean.company).bind(&clean.title).bind(&clean.location)
    .bind(&clean.work_arrangement).bind(&clean.employment_type).bind(&clean.salary_text)
    .bind(clean.salary_min).bind(clean.salary_max).bind(&clean.salary_currency)
    .bind(&clean.source).bind(&clean.source_job_id).bind(&clean.job_url)
    .bind(&clean.url_normalized).bind(&clean.fingerprint).bind(&clean.description)
    .bind(&clean.notes).bind(clean.posted_at).bind(&status).bind(input.decision_notes).bind(user.id)
    .fetch_one(&state.db).await.map_err(db_error)?;
    if previous.status != job.status {
        record_event(&state, id, "status_changed", Some(&previous.status), Some(&job.status), job.decision_notes.as_deref()).await?;
    } else {
        record_event(&state, id, "updated", Some(&previous.status), Some(&job.status), Some("Job details updated")).await?;
    }
    Ok(Json(job))
}

/// `PATCH /api/v1/jobs/{id}` body. Every field is optional; omitted fields
/// keep their value. An empty `notes` / `decision_notes` string clears it.
#[derive(Debug, Default, Deserialize)]
pub struct PatchJobRequest {
    pub status: Option<String>,
    pub decision_notes: Option<String>,
    pub notes: Option<String>,
}

const MAX_NOTES_CHARS: usize = 10_000;

/// Validate a patch: known status, bounded notes, at least one field.
pub fn validate_patch(request: &PatchJobRequest) -> Result<(), String> {
    if request.status.is_none() && request.decision_notes.is_none() && request.notes.is_none() {
        return Err("Nothing to update: send status, notes or decision_notes".into());
    }
    if let Some(status) = request.status.as_deref()
        && !jobs::JOB_STATUSES.contains(&status)
    {
        return Err(format!("Invalid job status. Use one of: {}", jobs::JOB_STATUSES.join(", ")));
    }
    for (name, value) in [("notes", &request.notes), ("decision_notes", &request.decision_notes)] {
        if value.as_deref().is_some_and(|v| v.chars().count() > MAX_NOTES_CHARS) {
            return Err(format!("{name} must not exceed {MAX_NOTES_CHARS} characters"));
        }
    }
    Ok(())
}

/// `PATCH /api/v1/jobs/{id}` — quick triage (status, notes) without sending
/// the whole job. `PUT` stays the full-replacement edit.
pub async fn patch_job(
    State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(request): Json<PatchJobRequest>,
) -> Result<Json<Job>, AppError> {
    validate_patch(&request).map_err(AppError::bad_request)?;
    let previous = fetch_job(&state, &user, id).await?;
    let job = sqlx::query_as::<_, Job>(&format!(
        "UPDATE jobs SET
            status = COALESCE($2, status),
            decision_notes = CASE WHEN $3::text IS NULL THEN decision_notes ELSE NULLIF(BTRIM($3), '') END,
            notes = CASE WHEN $4::text IS NULL THEN notes ELSE NULLIF(BTRIM($4), '') END,
            reviewed_at = CASE WHEN $2 IN ('reviewed','shortlisted','rejected') THEN NOW() ELSE reviewed_at END,
            updated_at = NOW()
         WHERE id = $1 AND user_id = $5
         RETURNING {JOB_COLUMNS}"
    ))
    .bind(id)
    .bind(&request.status)
    .bind(&request.decision_notes)
    .bind(&request.notes)
    .bind(user.id)
    .fetch_one(&state.db)
    .await
    .map_err(db_error)?;
    if previous.status != job.status {
        record_event(&state, id, "status_changed", Some(&previous.status), Some(&job.status), job.decision_notes.as_deref()).await?;
        // Interested (saved/shortlisted) → prepare the application in the
        // background (analysis + tailored resume draft). Never submits.
        if job.status == "shortlisted" && crate::auth::auto_prepare_for(&state.db, user.id).await {
            let pool = state.db.clone();
            let owner = user.id;
            tokio::spawn(async move {
                if let Err(error) = crate::applications::prepare(&pool, owner, id, "interest").await {
                    tracing::warn!(job_id = %id, error = %error.detail(), "Automatic application preparation failed");
                }
            });
        }
    } else if request.notes.is_some() || request.decision_notes.is_some() {
        record_event(&state, id, "notes_updated", Some(&job.status), Some(&job.status), Some("Notes updated")).await?;
    }
    Ok(Json(job))
}

pub async fn delete_job(
    State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>,
) -> Result<StatusCode, AppError> {
    let result = sqlx::query("DELETE FROM jobs WHERE id=$1 AND user_id=$2").bind(id).bind(user.id).execute(&state.db).await.map_err(db_error)?;
    if result.rows_affected() == 0 { return Err(AppError::not_found("Job not found")); }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn extract_job(
    Json(request): Json<ExtractRequest>,
) -> Result<Json<jobs::extract::ExtractResult>, AppError> {
    let result = jobs::extract::extract_from_url(&request.url).await.map_err(AppError::bad_request)?;
    Ok(Json(result))
}

/// `POST /api/v1/jobs/import` — import a company board (Greenhouse, Lever,
/// Ashby). The fetch is a full listing of the board, so saved postings of
/// that board that are absent get a missed check (freshness).
pub async fn import_board(
    State(state): State<AppState>, user: CurrentUser, Json(request): Json<ImportBoardRequest>,
) -> Result<Json<ImportBoardResponse>, AppError> {
    let source = Some(request.source.as_str()).filter(|s| !s.trim().is_empty());
    let (adapter, board) = sources::resolve_board(source, &request.board).map_err(source_error)?;
    crate::api::sources::ensure_enabled(&state, adapter.id()).await?;
    let fetch = match adapter.fetch_board(&sources::SourceContext::default(), &board).await {
        Ok(fetch) => {
            catalog::record_sync(&state.db, adapter.id(), Ok(fetch.raw_count)).await;
            fetch
        }
        Err(error) => {
            catalog::record_sync(&state.db, adapter.id(), Err(&error.message)).await;
            return Err(source_error(error));
        }
    };
    let source_id = adapter.id().to_string();
    // Add the company to the shared discovery registry, so it is kept in
    // sync automatically from now on (audit-safe: public board, no user data).
    if let Err(error) = crate::jobs::web::registry::register(&state.db, "ats_board", adapter.id(), &board, None, "manual_import").await {
        tracing::warn!(%error, "Could not register the imported board for discovery");
    }

    // Every posting id the board listed (accepted or intentionally skipped).
    let mut present: Vec<String> = fetch.postings.iter().filter_map(|p| p.job.source_job_id.clone()).collect();
    for skipped in &fetch.skipped {
        if let Some(id) = &skipped.external_id {
            present.push(id.clone());
            present.push(format!("{board}:{id}"));
        }
    }

    let wanted: HashSet<Option<String>> = sources::filter_jobs(
        fetch.postings.iter().map(|p| p.job.clone()).collect(),
        &request.keywords,
        &request.location,
    )
    .into_iter()
    .map(|job| job.source_job_id)
    .collect();

    let mut imported_ids: Vec<Uuid> = Vec::new();
    let (mut duplicates, mut updated, mut unchanged, mut rejected) = (0usize, 0usize, 0usize, fetch.rejected.len());
    let mut not_selected: Vec<String> = Vec::new();
    for posting in &fetch.postings {
        if !wanted.contains(&posting.job.source_job_id) {
            if let Some(id) = &posting.job.source_job_id {
                not_selected.push(id.clone());
            }
            continue;
        }
        let Ok(clean) = posting.job.clone().clean() else {
            rejected += 1;
            continue;
        };
        let saved = search::upsert_posting(&state.db, user.id, posting, &clean, false).await.map_err(db_error)?;
        if let Some(job_id) = saved.job_id() {
            search::record_expiry(&state.db, job_id, posting).await;
        }
        match saved {
            Upsert::Inserted(id) => imported_ids.push(id),
            Upsert::Updated(_) => updated += 1,
            Upsert::Unchanged(_) => unchanged += 1,
            Upsert::Duplicate(_) => duplicates += 1,
        }
    }
    search::touch_seen(&state.db, user.id, &source_id, &not_selected).await.map_err(db_error)?;
    let missing_from_board = search::record_board_check(&state.db, user.id, &source_id, &board, &present)
        .await
        .map_err(db_error)?;

    let jobs = sqlx::query_as::<_, Job>(&format!(
        "SELECT {JOB_COLUMNS} FROM jobs WHERE id = ANY($1) AND user_id = $2 ORDER BY created_at DESC"
    ))
    .bind(&imported_ids)
    .bind(user.id)
    .fetch_all(&state.db)
    .await
    .map_err(db_error)?;

    Ok(Json(ImportBoardResponse {
        source: source_id,
        board,
        fetched: fetch.raw_count,
        imported: jobs.len(),
        duplicates,
        updated,
        unchanged,
        rejected,
        skipped: fetch.skipped.len(),
        missing_from_board,
        jobs,
    }))
}

// ---------------------------------------------------------------------------
// Analysis
// ---------------------------------------------------------------------------

async fn status_or_404(state: &AppState, id: Uuid) -> Result<AnalysisStatusView, AppError> {
    intelligence::status_view(&state.db, id)
        .await
        .map_err(db_error)?
        .ok_or_else(|| AppError::not_found("Job not found"))
}

/// `POST /api/v1/jobs/{id}/analyze` — queue an analysis and return `202`
/// immediately with its status. Never waits for the model. Calling it while
/// the job is queued or being analyzed does not start a second analysis.
pub async fn analyze_job(
    State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>,
) -> Result<(StatusCode, Json<AnalysisStatusView>), AppError> {
    owns_job(&state, &user, id).await?;
    let previous = intelligence::request_analysis(&state.db, id)
        .await
        .map_err(db_error)?
        .ok_or_else(|| AppError::not_found("Job not found"))?;
    if previous != "running" {
        search::spawn_analysis(state.db.clone(), None).await;
    }
    Ok((StatusCode::ACCEPTED, Json(status_or_404(&state, id).await?)))
}

/// `GET /api/v1/jobs/{id}/analysis/status` — lifecycle state for polling.
pub async fn analysis_status(
    State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>,
) -> Result<Json<AnalysisStatusView>, AppError> {
    owns_job(&state, &user, id).await?;
    Ok(Json(status_or_404(&state, id).await?))
}

#[derive(Debug, Serialize)]
pub struct RetryFailedResponse { pub queued: u64 }

/// `POST /api/v1/jobs/analysis/retry-failed` — queue every failed analysis.
pub async fn retry_failed(State(state): State<AppState>, user: CurrentUser) -> Result<(StatusCode, Json<RetryFailedResponse>), AppError> {
    let queued = intelligence::retry_failed(&state.db, user.id).await.map_err(db_error)?;
    if queued > 0 {
        search::spawn_analysis(state.db.clone(), None).await;
    }
    Ok((StatusCode::ACCEPTED, Json(RetryFailedResponse { queued })))
}

#[derive(Debug, FromRow)]
struct AnalysisDbRow {
    job_id: Uuid,
    method: String,
    model: Option<String>,
    jd_analysis: Value,
    fit_analysis: Value,
    fit_score: Option<i16>,
    fit_label: String,
    description_hash: String,
    warnings: Vec<String>,
    match_details: Option<Value>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

async fn load_analysis(state: &AppState, id: Uuid) -> Result<Option<AnalysisResponse>, AppError> {
    let row = sqlx::query_as::<_, AnalysisDbRow>(
        "SELECT job_id, method, model, jd_analysis, fit_analysis, fit_score, fit_label,
                description_hash, warnings, match_details, created_at, updated_at
         FROM job_analyses WHERE job_id=$1",
    ).bind(id).fetch_optional(&state.db).await.map_err(db_error)?;
    let Some(row) = row else { return Ok(None) };
    Ok(Some(AnalysisResponse {
        job_id: row.job_id, method: row.method, model: row.model,
        jd_analysis: serde_json::from_value(row.jd_analysis).map_err(AppError::internal)?,
        fit_analysis: serde_json::from_value(row.fit_analysis).map_err(AppError::internal)?,
        fit_score: row.fit_score, fit_label: row.fit_label,
        description_hash: row.description_hash, warnings: row.warnings,
        match_details: row.match_details,
        created_at: row.created_at, updated_at: row.updated_at,
    }))
}

/// `GET /api/v1/jobs/{id}/analysis` — the stored analysis (`404` when none).
pub async fn get_analysis(
    State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>,
) -> Result<Json<AnalysisResponse>, AppError> {
    owns_job(&state, &user, id).await?;
    load_analysis(&state, id)
        .await?
        .map(Json)
        .ok_or_else(|| AppError::not_found("This job has not been analyzed yet"))
}

async fn load_events(state: &AppState, id: Uuid) -> Result<Vec<JobEvent>, AppError> {
    sqlx::query_as::<_, JobEvent>(
        "SELECT id, job_id, event_type, from_status, to_status, note, created_at
         FROM job_events WHERE job_id=$1 ORDER BY created_at DESC",
    ).bind(id).fetch_all(&state.db).await.map_err(db_error)
}

pub async fn list_events(
    State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>,
) -> Result<Json<Vec<JobEvent>>, AppError> {
    owns_job(&state, &user, id).await?;
    Ok(Json(load_events(&state, id).await?))
}

// ---------------------------------------------------------------------------
// Freshness / lifecycle
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize, FromRow)]
pub struct FreshnessView {
    /// new | active | possibly_expired | expired | reposted | closed
    pub state: String,
    pub reason: String,
    pub first_seen_at: DateTime<Utc>,
    /// Last time any linked source returned the posting.
    pub last_seen_at: Option<DateTime<Utc>>,
    /// Last time the job's own source confirmed the posting.
    pub last_verified_at: Option<DateTime<Utc>>,
    /// Posting date reported by the source (never inferred).
    pub posted_at: Option<NaiveDate>,
    pub missed_checks: i32,
    pub source_closed_at: Option<DateTime<Utc>>,
    pub reposted_at: Option<DateTime<Utc>>,
    pub repost_count: i32,
    pub repost_of: Option<Uuid>,
    pub lifecycle_override: Option<String>,
    pub lifecycle_note: Option<String>,
    /// Source details shown with freshness.
    pub apply_url: Option<String>,
    pub source_metadata: Value,
}

async fn load_freshness(state: &AppState, id: Uuid) -> Result<FreshnessView, AppError> {
    sqlx::query_as::<_, FreshnessView>(&format!(
        "SELECT {state_sql} AS state, {reason_sql} AS reason, j.first_seen_at, j.last_seen_at,
                j.last_verified_at, j.posted_at, j.missed_checks, j.source_closed_at, j.reposted_at,
                j.repost_count, j.repost_of, j.lifecycle_override, j.lifecycle_note, j.apply_url,
                j.source_metadata
         FROM jobs j WHERE j.id = $1",
        state_sql = freshness::STATE_SQL,
        reason_sql = freshness::REASON_SQL,
    ))
    .bind(id)
    .fetch_optional(&state.db)
    .await
    .map_err(db_error)?
    .ok_or_else(|| AppError::not_found("Job not found"))
}

#[derive(Debug, Deserialize)]
pub struct LifecycleRequest {
    /// active | expired | closed, or `null` to return to automatic freshness.
    pub state: Option<String>,
    pub note: Option<String>,
}

/// `PUT /api/v1/jobs/{id}/lifecycle` — manual freshness correction.
pub async fn update_lifecycle(
    State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(request): Json<LifecycleRequest>,
) -> Result<Json<FreshnessView>, AppError> {
    let value = request.state.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_ascii_lowercase);
    if let Some(v) = &value {
        if !freshness::LIFECYCLE_OVERRIDES.contains(&v.as_str()) {
            return Err(AppError::bad_request(format!(
                "Invalid state. Use one of {} or null for automatic.",
                freshness::LIFECYCLE_OVERRIDES.join(", ")
            )));
        }
    }
    let note = jobs::clean_opt(request.note).map(|n| n.chars().take(500).collect::<String>());
    let result = sqlx::query("UPDATE jobs SET lifecycle_override = $2, lifecycle_note = $3, updated_at = NOW() WHERE id = $1 AND user_id = $4")
        .bind(id)
        .bind(&value)
        .bind(if value.is_some() { note.clone() } else { None })
        .bind(user.id)
        .execute(&state.db)
        .await
        .map_err(db_error)?;
    if result.rows_affected() == 0 {
        return Err(AppError::not_found("Job not found"));
    }
    let event_note = match &value {
        Some(v) => format!("Freshness set manually to {v}{}", note.map(|n| format!(": {n}")).unwrap_or_default()),
        None => "Manual freshness correction removed; automatic freshness restored".to_string(),
    };
    record_event(&state, id, "lifecycle_corrected", None, None, Some(&event_note)).await?;
    Ok(Json(load_freshness(&state, id).await?))
}

// ---------------------------------------------------------------------------
// Job Opportunity Workspace
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize, FromRow)]
pub struct SourceLinkView {
    pub id: Uuid,
    pub source: String,
    pub source_job_id: Option<String>,
    pub job_url: Option<String>,
    pub apply_url: Option<String>,
    pub posted_at: Option<NaiveDate>,
    /// origin | same_url | same_content
    pub match_reason: String,
    pub first_seen_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct ProfileMatchView {
    pub profile_id: Uuid,
    pub profile_name: String,
    pub matched_terms: Value,
    pub first_matched_at: DateTime<Utc>,
    pub last_matched_at: DateTime<Utc>,
    pub first_run_id: Option<Uuid>,
    pub last_run_id: Option<Uuid>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct RelatedJob {
    pub id: Uuid,
    pub title: String,
    pub company: String,
    pub source: String,
    pub location: Option<String>,
    pub status: String,
    pub first_seen_at: DateTime<Utc>,
    /// possible_duplicate | repost_of | reposted_as
    pub relation: String,
}

#[derive(Debug, Serialize)]
pub struct WorkspaceResponse {
    pub job: Job,
    pub freshness: FreshnessView,
    pub analysis_status: AnalysisStatusView,
    pub analysis: Option<AnalysisResponse>,
    /// Every source posting linked to this canonical job.
    pub sources: Vec<SourceLinkView>,
    /// Search profiles that found this job.
    pub profile_matches: Vec<ProfileMatchView>,
    /// Reposts and uncertain same-title matches kept as separate jobs.
    pub related_jobs: Vec<RelatedJob>,
    pub events: Vec<JobEvent>,
}

/// `GET /api/v1/jobs/{id}/workspace` — everything about one canonical job
/// in one response (no data is copied; all from existing tables).
pub async fn get_workspace(
    State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>,
) -> Result<Json<WorkspaceResponse>, AppError> {
    let job = fetch_job(&state, &user, id).await?;
    let freshness = load_freshness(&state, id).await?;
    let analysis_status = status_or_404(&state, id).await?;
    let analysis = load_analysis(&state, id).await?;
    let sources = sqlx::query_as::<_, SourceLinkView>(
        "SELECT id, source, source_job_id, job_url, apply_url, posted_at, match_reason, first_seen_at, last_seen_at
         FROM job_source_links WHERE job_id = $1 ORDER BY first_seen_at",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await
    .map_err(db_error)?;
    let profile_matches = sqlx::query_as::<_, ProfileMatchView>(
        "SELECT m.profile_id, p.name AS profile_name, m.matched_terms, m.first_matched_at,
                m.last_matched_at, m.first_run_id, m.last_run_id
         FROM job_search_profile_matches m JOIN job_search_profiles p ON p.id = m.profile_id
         WHERE m.job_id = $1 ORDER BY m.last_matched_at DESC",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await
    .map_err(db_error)?;
    let related_jobs = sqlx::query_as::<_, RelatedJob>(
        "SELECT o.id, o.title, o.company, o.source, o.location, o.status, o.first_seen_at,
                CASE WHEN o.id = j.repost_of THEN 'repost_of'
                     WHEN o.repost_of = j.id THEN 'reposted_as'
                     ELSE 'possible_duplicate' END AS relation
         FROM jobs j JOIN jobs o ON o.id <> j.id AND o.user_id = j.user_id
              AND (o.id = j.repost_of OR o.repost_of = j.id OR o.fingerprint = j.fingerprint)
         WHERE j.id = $1
         ORDER BY o.first_seen_at DESC
         LIMIT 20",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await
    .map_err(db_error)?;
    let events = load_events(&state, id).await?;
    Ok(Json(WorkspaceResponse { job, freshness, analysis_status, analysis, sources, profile_matches, related_jobs, events }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patch(status: Option<&str>, notes: Option<&str>) -> PatchJobRequest {
        PatchJobRequest { status: status.map(Into::into), notes: notes.map(Into::into), decision_notes: None }
    }

    #[test]
    fn patch_requires_a_field_and_a_known_status() {
        assert!(validate_patch(&PatchJobRequest::default()).is_err());
        assert!(validate_patch(&patch(Some("shortlisted"), None)).is_ok());
        assert!(validate_patch(&patch(Some("archived"), None)).is_err());
        // Empty notes are allowed: they clear the field.
        assert!(validate_patch(&patch(None, Some(""))).is_ok());
        assert!(validate_patch(&patch(None, Some(&"x".repeat(MAX_NOTES_CHARS + 1)))).is_err());
    }

    #[test]
    fn sort_is_whitelisted() {
        // AppError has no Debug impl, so compare through `ok()`.
        assert_eq!(sort_sql(None).ok(), Some("x.created_at DESC"));
        assert!(sort_sql(Some("match")).ok().is_some_and(|s| s.starts_with("x.match_tier")));
        assert!(sort_sql(Some("company; DROP TABLE jobs")).is_err());
    }
}
