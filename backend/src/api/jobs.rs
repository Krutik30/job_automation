//! HTTP API for job collection, review, and analysis.

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::FromRow;
use std::{collections::hash_map::DefaultHasher, hash::{Hash, Hasher}};
use uuid::Uuid;

use crate::{
    errors::app_error::AppError,
    jobs::{
        self, Job, JobInput,
        analysis::{self, FitAnalysis, JdAnalysis},
        ai,
        fit,
        sources,
    },
    state::AppState,
};

fn db_error(error: sqlx::Error) -> AppError { AppError::internal(error) }

#[derive(Debug, Deserialize)]
pub struct ListJobsQuery {
    pub status: Option<String>,
    pub search: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct JobEvent {
    pub id: Uuid,
    pub job_id: Uuid,
    pub event_type: String,
    pub from_status: Option<String>,
    pub to_status: Option<String>,
    pub note: Option<String>,
    pub created_at: chrono::DateTime<Utc>,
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
    pub fetched: usize,
    pub imported: usize,
    pub duplicates: usize,
    pub jobs: Vec<Job>,
}

#[derive(Debug, Serialize)]
pub struct AnalysisResponse {
    pub job_id: Uuid,
    pub method: String,
    pub model: Option<String>,
    pub jd_analysis: JdAnalysis,
    pub fit_analysis: FitAnalysis,
    pub fit_score: Option<i16>,
    pub fit_label: String,
    pub description_hash: String,
    pub warnings: Vec<String>,
    pub created_at: chrono::DateTime<Utc>,
    pub updated_at: chrono::DateTime<Utc>,
}

fn description_hash(description: &str) -> String {
    let mut hasher = DefaultHasher::new();
    description.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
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

async fn insert_clean_job(state: &AppState, input: JobInput) -> Result<Option<Job>, AppError> {
    let clean = input.clean().map_err(AppError::bad_request)?;

    // Prefer exact URL identity. Fingerprint is a fallback for manually entered
    // records without a URL; it is not used to collapse distinct URLs.
    let duplicate_exists = if let Some(url) = &clean.url_normalized {
        sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM jobs WHERE url_normalized = $1)",
        )
        .bind(url)
        .fetch_one(&state.db)
        .await
        .map_err(db_error)?
    } else {
        sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM jobs WHERE fingerprint = $1 AND job_url IS NULL)",
        )
        .bind(&clean.fingerprint)
        .fetch_one(&state.db)
        .await
        .map_err(db_error)?
    };
    if duplicate_exists { return Ok(None); }

    let inserted = sqlx::query_as::<_, Job>(
        "INSERT INTO jobs (
            company, title, location, work_arrangement, employment_type, salary_text,
            salary_min, salary_max, salary_currency, source, source_job_id, job_url,
            url_normalized, fingerprint, description, notes, posted_at
         ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17)
         ON CONFLICT DO NOTHING
         RETURNING id, company, title, location, work_arrangement, employment_type,
                   salary_text, salary_min, salary_max, salary_currency, source,
                   source_job_id, job_url, description, status, decision_notes, notes,
                   posted_at, reviewed_at, created_at, updated_at",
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
    .bind(&clean.notes)
    .bind(clean.posted_at)
    .fetch_optional(&state.db)
    .await
    .map_err(db_error)?;

    if let Some(job) = &inserted {
        record_event(state, job.id, "created", None, Some(&job.status), Some("Job saved")).await?;
    }
    Ok(inserted)
}

pub async fn list_jobs(
    State(state): State<AppState>,
    Query(params): Query<ListJobsQuery>,
) -> Result<Json<Vec<jobs::JobListItem>>, AppError> {
    if let Some(status) = params.status.as_deref() {
        if !jobs::JOB_STATUSES.contains(&status) {
            return Err(AppError::bad_request("Invalid job status"));
        }
    }
    let limit = params.limit.unwrap_or(50).clamp(1, 100);
    let offset = params.offset.unwrap_or(0).max(0);
    let search = params.search.as_deref().unwrap_or("").trim();
    let rows = sqlx::query_as::<_, jobs::JobListItem>(
        "SELECT j.id, j.company, j.title, j.location, j.work_arrangement,
                j.employment_type, j.salary_text, j.source, j.job_url, j.status,
                j.posted_at, j.created_at, j.updated_at,
                LEFT(j.description, 320) AS description_preview,
                a.fit_score, a.fit_label, a.method AS analysis_method,
                a.updated_at AS analyzed_at
         FROM jobs j LEFT JOIN job_analyses a ON a.job_id = j.id
         WHERE ($1::text IS NULL OR j.status = $1)
           AND ($2 = '' OR j.company ILIKE '%' || $2 || '%'
                OR j.title ILIKE '%' || $2 || '%' OR COALESCE(j.location,'') ILIKE '%' || $2 || '%')
         ORDER BY j.created_at DESC LIMIT $3 OFFSET $4",
    )
    .bind(params.status)
    .bind(search)
    .bind(limit)
    .bind(offset)
    .fetch_all(&state.db)
    .await
    .map_err(db_error)?;
    Ok(Json(rows))
}

pub async fn create_job(
    State(state): State<AppState>,
    Json(input): Json<JobInput>,
) -> Result<(StatusCode, Json<Job>), AppError> {
    let job = insert_clean_job(&state, input).await?
        .ok_or_else(|| AppError::conflict("This job appears to have already been saved"))?;
    Ok((StatusCode::CREATED, Json(job)))
}

pub async fn get_job(
    State(state): State<AppState>, Path(id): Path<Uuid>,
) -> Result<Json<Job>, AppError> {
    let job = sqlx::query_as::<_, Job>(
        "SELECT id, company, title, location, work_arrangement, employment_type,
                salary_text, salary_min, salary_max, salary_currency, source,
                source_job_id, job_url, description, status, decision_notes, notes,
                posted_at, reviewed_at, created_at, updated_at
         FROM jobs WHERE id = $1",
    )
    .bind(id).fetch_optional(&state.db).await.map_err(db_error)?
    .ok_or_else(|| AppError::not_found("Job not found"))?;
    Ok(Json(job))
}

pub async fn update_job(
    State(state): State<AppState>, Path(id): Path<Uuid>, Json(input): Json<UpdateJobRequest>,
) -> Result<Json<Job>, AppError> {
    if let Some(status) = input.status.as_deref() {
        if !jobs::JOB_STATUSES.contains(&status) { return Err(AppError::bad_request("Invalid job status")); }
    }
    let clean = input.job.clean().map_err(AppError::bad_request)?;
    let previous = sqlx::query_as::<_, Job>(
        "SELECT id, company, title, location, work_arrangement, employment_type,
                salary_text, salary_min, salary_max, salary_currency, source,
                source_job_id, job_url, description, status, decision_notes, notes,
                posted_at, reviewed_at, created_at, updated_at FROM jobs WHERE id = $1",
    ).bind(id).fetch_optional(&state.db).await.map_err(db_error)?
      .ok_or_else(|| AppError::not_found("Job not found"))?;
    let status = input.status.unwrap_or_else(|| previous.status.clone());
    let job = sqlx::query_as::<_, Job>(
        "UPDATE jobs SET company=$2, title=$3, location=$4, work_arrangement=$5,
            employment_type=$6, salary_text=$7, salary_min=$8, salary_max=$9,
            salary_currency=$10, source=$11, source_job_id=$12, job_url=$13,
            url_normalized=$14, fingerprint=$15, description=$16, notes=$17,
            posted_at=$18, status=$19, decision_notes=COALESCE($20, decision_notes),
            reviewed_at=CASE WHEN $19 IN ('reviewed','shortlisted','rejected') THEN NOW() ELSE reviewed_at END,
            updated_at=NOW()
         WHERE id=$1
         RETURNING id, company, title, location, work_arrangement, employment_type,
            salary_text, salary_min, salary_max, salary_currency, source, source_job_id,
            job_url, description, status, decision_notes, notes, posted_at, reviewed_at,
            created_at, updated_at",
    )
    .bind(id).bind(&clean.company).bind(&clean.title).bind(&clean.location)
    .bind(&clean.work_arrangement).bind(&clean.employment_type).bind(&clean.salary_text)
    .bind(clean.salary_min).bind(clean.salary_max).bind(&clean.salary_currency)
    .bind(&clean.source).bind(&clean.source_job_id).bind(&clean.job_url)
    .bind(&clean.url_normalized).bind(&clean.fingerprint).bind(&clean.description)
    .bind(&clean.notes).bind(clean.posted_at).bind(&status).bind(input.decision_notes)
    .fetch_one(&state.db).await.map_err(db_error)?;
    if previous.status != job.status {
        record_event(&state, id, "status_changed", Some(&previous.status), Some(&job.status), job.decision_notes.as_deref()).await?;
    } else {
        record_event(&state, id, "updated", Some(&previous.status), Some(&job.status), Some("Job details updated")).await?;
    }
    Ok(Json(job))
}

pub async fn delete_job(
    State(state): State<AppState>, Path(id): Path<Uuid>,
) -> Result<StatusCode, AppError> {
    let result = sqlx::query("DELETE FROM jobs WHERE id=$1").bind(id).execute(&state.db).await.map_err(db_error)?;
    if result.rows_affected() == 0 { return Err(AppError::not_found("Job not found")); }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn extract_job(
    Json(request): Json<ExtractRequest>,
) -> Result<Json<jobs::extract::ExtractResult>, AppError> {
    let result = jobs::extract::extract_from_url(&request.url).await.map_err(AppError::bad_request)?;
    Ok(Json(result))
}

pub async fn import_board(
    State(state): State<AppState>, Json(request): Json<ImportBoardRequest>,
) -> Result<Json<ImportBoardResponse>, AppError> {
    let mut inputs = sources::fetch_board(&request.source, &request.board).await.map_err(AppError::bad_request)?;
    let fetched = inputs.len();
    inputs = sources::filter_jobs(inputs, &request.keywords, &request.location);
    let mut imported_jobs = Vec::new();
    let mut duplicates = 0usize;
    for input in inputs {
        match insert_clean_job(&state, input).await? {
            Some(job) => imported_jobs.push(job),
            None => duplicates += 1,
        }
    }
    Ok(Json(ImportBoardResponse { source: request.source, fetched, imported: imported_jobs.len(), duplicates, jobs: imported_jobs }))
}

pub async fn analyze_job(
    State(state): State<AppState>, Path(id): Path<Uuid>,
) -> Result<Json<AnalysisResponse>, AppError> {
    let job = sqlx::query_as::<_, Job>(
        "SELECT id, company, title, location, work_arrangement, employment_type,
                salary_text, salary_min, salary_max, salary_currency, source,
                source_job_id, job_url, description, status, decision_notes, notes,
                posted_at, reviewed_at, created_at, updated_at FROM jobs WHERE id=$1",
    ).bind(id).fetch_optional(&state.db).await.map_err(db_error)?
      .ok_or_else(|| AppError::not_found("Job not found"))?;

    let candidate = fit::load_candidate(&state.db).await.map_err(db_error)?;
    let extra_skills = candidate.skill_names();
    let baseline_jd = analysis::analyze_jd(&job, &extra_skills);
    let baseline_fit = fit::analyze_fit(&job, &baseline_jd, &candidate);

    let (method, model, jd, fit_result, warnings) = if let Some(config) = ai::config() {
        match ai::analyze(&config, &job, &candidate, &baseline_jd, &baseline_fit).await {
            Ok(result) => ("ai".to_string(), Some(result.model), result.jd, result.fit, result.warnings),
            Err(error) => ("rules".to_string(), None, baseline_jd, baseline_fit, vec![format!("AI analysis unavailable; rules analysis used instead: {error}")]),
        }
    } else {
        ("rules".to_string(), None, baseline_jd, baseline_fit, Vec::new())
    };

    let jd_json = serde_json::to_value(&jd).map_err(AppError::internal)?;
    let fit_json = serde_json::to_value(&fit_result).map_err(AppError::internal)?;
    let score = fit_result.score.map(i16::from);
    let fit_label = if fit_result.label.is_empty() { "insufficient_profile".to_string() } else { fit_result.label.clone() };
    let hash = description_hash(&job.description);
    let row = sqlx::query_as::<_, AnalysisDbRow>(
        "INSERT INTO job_analyses (job_id, method, model, jd_analysis, fit_analysis,
            fit_score, fit_label, description_hash, warnings)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)
         ON CONFLICT (job_id) DO UPDATE SET method=EXCLUDED.method, model=EXCLUDED.model,
            jd_analysis=EXCLUDED.jd_analysis, fit_analysis=EXCLUDED.fit_analysis,
            fit_score=EXCLUDED.fit_score, fit_label=EXCLUDED.fit_label,
            description_hash=EXCLUDED.description_hash, warnings=EXCLUDED.warnings,
            updated_at=NOW()
         RETURNING job_id, method, model, jd_analysis, fit_analysis, fit_score,
            fit_label, description_hash, warnings, created_at, updated_at",
    )
    .bind(id).bind(&method).bind(&model).bind(jd_json).bind(fit_json)
    .bind(score).bind(&fit_label).bind(&hash).bind(&warnings)
    .fetch_one(&state.db).await.map_err(db_error)?;
    record_event(&state, id, "analyzed", Some(&job.status), Some(&job.status), Some(&format!("Job analyzed using {}", row.method))).await?;

    Ok(Json(AnalysisResponse {
        job_id: id, method: row.method, model: row.model,
        jd_analysis: serde_json::from_value(row.jd_analysis).map_err(AppError::internal)?,
        fit_analysis: serde_json::from_value(row.fit_analysis).map_err(AppError::internal)?,
        fit_score: row.fit_score, fit_label: row.fit_label,
        description_hash: row.description_hash, warnings: row.warnings,
        created_at: row.created_at, updated_at: row.updated_at,
    }))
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
    created_at: chrono::DateTime<Utc>,
    updated_at: chrono::DateTime<Utc>,
}

pub async fn get_analysis(
    State(state): State<AppState>, Path(id): Path<Uuid>,
) -> Result<Json<AnalysisResponse>, AppError> {
    let row = sqlx::query_as::<_, AnalysisDbRow>(
        "SELECT job_id, method, model, jd_analysis, fit_analysis, fit_score, fit_label,
                description_hash, warnings, created_at, updated_at
         FROM job_analyses WHERE job_id=$1",
    ).bind(id).fetch_optional(&state.db).await.map_err(db_error)?
      .ok_or_else(|| AppError::not_found("This job has not been analyzed yet"))?;
    Ok(Json(AnalysisResponse {
        job_id: row.job_id, method: row.method, model: row.model,
        jd_analysis: serde_json::from_value(row.jd_analysis).map_err(AppError::internal)?,
        fit_analysis: serde_json::from_value(row.fit_analysis).map_err(AppError::internal)?,
        fit_score: row.fit_score, fit_label: row.fit_label,
        description_hash: row.description_hash, warnings: row.warnings,
        created_at: row.created_at, updated_at: row.updated_at,
    }))
}

pub async fn list_events(
    State(state): State<AppState>, Path(id): Path<Uuid>,
) -> Result<Json<Vec<JobEvent>>, AppError> {
    let exists = sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM jobs WHERE id=$1)")
        .bind(id).fetch_one(&state.db).await.map_err(db_error)?;
    if !exists { return Err(AppError::not_found("Job not found")); }
    let events = sqlx::query_as::<_, JobEvent>(
        "SELECT id, job_id, event_type, from_status, to_status, note, created_at
         FROM job_events WHERE job_id=$1 ORDER BY created_at DESC",
    ).bind(id).fetch_all(&state.db).await.map_err(db_error)?;
    Ok(Json(events))
}
