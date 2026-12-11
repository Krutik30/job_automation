//! HTTP API for Resume Studio: tailored resume versions, export and resume
//! import.

use axum::{
    Json,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::FromRow;
use uuid::Uuid;

use crate::{
    ai::{self, CallContext},
    auth::CurrentUser,
    errors::app_error::AppError,
    jobs::{ollama, text::truncate},
    resume::{
        ResumeContent, export,
        generate::Section,
        import::{self, Proposal},
        jd::{self, JdProfile},
        profile,
        store::{self, ResumeVersion, StoreError, VersionSummary},
    },
    state::AppState,
};

fn store_error(error: StoreError) -> AppError {
    match error {
        StoreError::NotFound(_) => AppError::not_found(error.to_string()),
        StoreError::NoProfile | StoreError::Invalid(_) => AppError::bad_request(error.to_string()),
        StoreError::ReadOnly | StoreError::Busy | StoreError::Blocked(_) | StoreError::Conflict(_) => {
            AppError::conflict(error.to_string())
        }
        StoreError::Ollama(_) => AppError::upstream(error.to_string()),
        StoreError::Db(e) => AppError::internal(e),
    }
}

// ---------------------------------------------------------------------------
// Versions
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct VersionsQuery {
    pub job_id: Option<Uuid>,
}

pub async fn list_versions(
    State(state): State<AppState>,
    user: CurrentUser,
    Query(q): Query<VersionsQuery>,
) -> Result<Json<Vec<VersionSummary>>, AppError> {
    Ok(Json(store::list(&state.db, user.id, q.job_id).await.map_err(store_error)?))
}

#[derive(Debug, Deserialize)]
pub struct GenerateRequest {
    pub job_id: Uuid,
}

#[derive(Debug, Serialize)]
pub struct JdAnalysisResponse {
    pub job_id: Uuid,
    pub analysis: JdProfile,
    pub warnings: Vec<String>,
}

/// Analyze a Job Inbox job's description for resume tailoring without
/// creating a version. Uses Ollama when configured; the deterministic rules
/// analyzer is the fallback. Nothing is stored.
pub async fn analyze_jd(
    State(state): State<AppState>,
    user: CurrentUser,
    Json(req): Json<GenerateRequest>,
) -> Result<Json<JdAnalysisResponse>, AppError> {
    let job = store::load_job(&state.db, user.id, req.job_id).await.map_err(store_error)?;
    let master = profile::load(&state.db, user.id).await.map_err(AppError::internal)?;
    let skill_names = master.skill_names();
    let mut warnings = Vec::new();
    if job.description.trim().chars().count() < 50 {
        warnings.push(
            "This job has little or no description, so the analysis is based mostly on the title.".to_string(),
        );
    }
    let analysis = match ollama::config() {
        Some(cfg) => match ai::with_context(
            CallContext { purpose: "resume", priority: 5, job_id: Some(job.id), user_id: Some(user.id) },
            jd::analyze(&cfg, &job, &skill_names),
        )
        .await
        {
            Ok(analysis) => analysis,
            Err(error) => {
                warnings.push(format!("Ollama analysis failed, rules-based analysis shown instead ({error})."));
                jd::from_rules(&job, &skill_names)
            }
        },
        None => {
            warnings.push("OLLAMA_MODEL is not set; rules-based analysis shown.".to_string());
            jd::from_rules(&job, &skill_names)
        }
    };
    Ok(Json(JdAnalysisResponse { job_id: job.id, analysis, warnings }))
}

/// Starts generation; poll `GET /resume/versions/{id}` until status != generating.
pub async fn generate_version(
    State(state): State<AppState>,
    user: CurrentUser,
    Json(req): Json<GenerateRequest>,
) -> Result<(StatusCode, Json<ResumeVersion>), AppError> {
    let id = store::start_generation(&state.db, user.id, req.job_id).await.map_err(store_error)?;
    let version = store::get(&state.db, user.id, id).await.map_err(store_error)?;
    Ok((StatusCode::ACCEPTED, Json(version)))
}

pub async fn get_version(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<ResumeVersion>, AppError> {
    Ok(Json(store::get(&state.db, user.id, id).await.map_err(store_error)?))
}

#[derive(Debug, Deserialize)]
pub struct SaveRequest {
    pub content: ResumeContent,
}

pub async fn save_version(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(req): Json<SaveRequest>,
) -> Result<Json<ResumeVersion>, AppError> {
    Ok(Json(store::save_content(&state.db, user.id, id, req.content).await.map_err(store_error)?))
}

#[derive(Debug, Deserialize)]
pub struct RegenerateRequest {
    pub section: Section,
    pub record_id: Option<Uuid>,
}

pub async fn regenerate_section(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(req): Json<RegenerateRequest>,
) -> Result<Json<ResumeVersion>, AppError> {
    Ok(Json(
        store::regenerate_section(&state.db, user.id, id, req.section, req.record_id)
            .await
            .map_err(store_error)?,
    ))
}

#[derive(Debug, Default, Deserialize)]
pub struct ConfirmRequest {
    pub note: Option<String>,
}

pub async fn confirm_claim(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((id, claim_id)): Path<(Uuid, String)>,
    body: axum::body::Bytes,
) -> Result<Json<ResumeVersion>, AppError> {
    let request: ConfirmRequest = if body.iter().all(u8::is_ascii_whitespace) {
        ConfirmRequest::default()
    } else {
        serde_json::from_slice(&body).map_err(|e| AppError::bad_request(format!("Invalid request body: {e}")))?
    };
    let note = request.note;
    Ok(Json(
        store::confirm_claim(&state.db, user.id, id, &claim_id, note.as_deref())
            .await
            .map_err(store_error)?,
    ))
}

pub async fn approve_version(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<ResumeVersion>, AppError> {
    Ok(Json(store::approve(&state.db, user.id, id).await.map_err(store_error)?))
}

pub async fn duplicate_version(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<(StatusCode, Json<ResumeVersion>), AppError> {
    let version = store::duplicate(&state.db, user.id, id).await.map_err(store_error)?;
    Ok((StatusCode::CREATED, Json(version)))
}

#[derive(Debug, Deserialize)]
pub struct ExportQuery {
    /// docx | pdf | txt
    pub format: String,
    /// `inline` opens in the browser (preview); default downloads.
    pub disposition: Option<String>,
}

pub async fn export_version(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Query(q): Query<ExportQuery>,
) -> Result<Response, AppError> {
    let version = store::get(&state.db, user.id, id).await.map_err(store_error)?;
    let content = version
        .content
        .ok_or_else(|| AppError::conflict("This version has no content yet."))?;
    let (bytes, content_type, ext) = match q.format.to_lowercase().as_str() {
        "docx" => (
            export::to_docx(&content),
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            "docx",
        ),
        "pdf" => (export::to_pdf(&content), "application/pdf", "pdf"),
        "txt" | "text" => (export::to_text(&content).into_bytes(), "text/plain; charset=utf-8", "txt"),
        _ => return Err(AppError::bad_request("format must be docx, pdf or txt")),
    };
    let file_name = export::file_name(&content, &version.job_title, ext);
    let disposition = if q.disposition.as_deref() == Some("inline") { "inline" } else { "attachment" };
    Ok((
        [
            (header::CONTENT_TYPE, content_type.to_string()),
            (header::CONTENT_DISPOSITION, format!("{disposition}; filename=\"{file_name}\"")),
            (header::CACHE_CONTROL, "no-store".to_string()),
        ],
        bytes,
    )
        .into_response())
}

// ---------------------------------------------------------------------------
// Imports
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize, FromRow)]
pub struct ImportSummary {
    pub id: Uuid,
    pub file_name: Option<String>,
    pub content_type: Option<String>,
    pub has_file: bool,
    pub text_preview: String,
    pub extraction_status: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
pub struct ImportView {
    pub id: Uuid,
    pub file_name: Option<String>,
    pub content_type: Option<String>,
    pub has_file: bool,
    pub original_text: String,
    pub extraction_status: String,
    pub extraction_error: Option<String>,
    pub proposals: Vec<Proposal>,
    pub model: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, FromRow)]
struct ImportRow {
    id: Uuid,
    file_name: Option<String>,
    content_type: Option<String>,
    has_file: bool,
    original_text: String,
    extraction_status: String,
    extraction_error: Option<String>,
    extracted: Option<Value>,
    model: Option<String>,
    created_at: DateTime<Utc>,
}

impl From<ImportRow> for ImportView {
    fn from(r: ImportRow) -> Self {
        Self {
            id: r.id,
            file_name: r.file_name,
            content_type: r.content_type,
            has_file: r.has_file,
            original_text: r.original_text,
            extraction_status: r.extraction_status,
            extraction_error: r.extraction_error,
            proposals: r.extracted.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default(),
            model: r.model,
            created_at: r.created_at,
        }
    }
}

/// An import of `user` (another user's id → 404: no IDOR).
async fn import_row(state: &AppState, user: Uuid, id: Uuid) -> Result<ImportRow, AppError> {
    sqlx::query_as::<_, ImportRow>(
        "SELECT id, file_name, content_type, original_file IS NOT NULL AS has_file, original_text,
                extraction_status, extraction_error, extracted, model, created_at
         FROM resume_imports WHERE id = $1 AND user_id = $2",
    )
    .bind(id)
    .bind(user)
    .fetch_optional(&state.db)
    .await
    .map_err(AppError::internal)?
    .ok_or_else(|| AppError::not_found("Imported resume not found"))
}

pub async fn list_imports(State(state): State<AppState>, user: CurrentUser) -> Result<Json<Vec<ImportSummary>>, AppError> {
    let rows = sqlx::query_as::<_, ImportSummary>(
        "SELECT id, file_name, content_type, original_file IS NOT NULL AS has_file,
                LEFT(original_text, 240) AS text_preview, extraction_status, created_at
         FROM resume_imports WHERE user_id = $1 ORDER BY created_at DESC LIMIT 50",
    )
    .bind(user.id)
    .fetch_all(&state.db)
    .await
    .map_err(AppError::internal)?;
    Ok(Json(rows))
}

pub async fn get_import(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> Result<Json<ImportView>, AppError> {
    Ok(Json(import_row(&state, user.id, id).await?.into()))
}

#[derive(Debug, Deserialize)]
pub struct ImportRequest {
    pub file_name: Option<String>,
    pub content_type: Option<String>,
    /// File bytes, base64 (data URLs accepted).
    pub data_base64: Option<String>,
    /// Pasted resume text (used when no file is sent).
    pub text: Option<String>,
}

pub async fn create_import(
    State(state): State<AppState>,
    user: CurrentUser,
    Json(req): Json<ImportRequest>,
) -> Result<(StatusCode, Json<ImportView>), AppError> {
    let file_name = req.file_name.map(|n| truncate(n.trim(), 250)).filter(|n| !n.is_empty());
    let content_type = req.content_type.map(|c| truncate(c.trim(), 140)).filter(|c| !c.is_empty());
    let (bytes, text) = match req.data_base64.as_deref().filter(|d| !d.trim().is_empty()) {
        Some(data) => {
            let bytes = import::decode_base64(data).map_err(AppError::bad_request)?;
            if bytes.len() > import::MAX_FILE_BYTES {
                return Err(AppError::bad_request("The file is larger than 8 MB."));
            }
            let text = import::extract_text(
                file_name.as_deref().unwrap_or(""),
                content_type.as_deref().unwrap_or(""),
                &bytes,
            )
            .map_err(AppError::bad_request)?;
            (Some(bytes), text)
        }
        None => (None, req.text.unwrap_or_default().trim().to_string()),
    };
    let length = text.chars().count();
    if length < 50 {
        return Err(AppError::bad_request("The resume text is too short to import (minimum 50 characters)."));
    }
    if length > import::MAX_TEXT_CHARS {
        return Err(AppError::bad_request(format!(
            "The resume text is too long to import (maximum {} characters).",
            import::MAX_TEXT_CHARS
        )));
    }
    let profile_id = sqlx::query_scalar::<_, Uuid>("SELECT id FROM user_profiles WHERE user_id = $1")
        .bind(user.id)
        .fetch_optional(&state.db)
        .await
        .map_err(AppError::internal)?;
    let id = sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO resume_imports (profile_id, file_name, content_type, original_file, original_text, user_id)
         VALUES ($1, $2, $3, $4, $5, $6) RETURNING id",
    )
    .bind(profile_id)
    .bind(&file_name)
    .bind(&content_type)
    .bind(bytes)
    .bind(&text)
    .bind(user.id)
    .fetch_one(&state.db)
    .await
    .map_err(AppError::internal)?;
    Ok((StatusCode::CREATED, Json(import_row(&state, user.id, id).await?.into())))
}

/// Ollama extracts records from the stored text for review. The original
/// file and text are not changed.
pub async fn extract_import(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> Result<Json<ImportView>, AppError> {
    let row = import_row(&state, user.id, id).await?;
    let cfg = ollama::config()
        .ok_or_else(|| AppError::bad_request("Set OLLAMA_MODEL in backend/.env to extract records with AI."))?;
    let master = profile::load(&state.db, user.id).await.map_err(AppError::internal)?;
    let call = CallContext { purpose: "resume_import", priority: 5, job_id: None, user_id: Some(user.id) };
    match ai::with_context(call, import::extract(&cfg, &row.original_text, &master)).await {
        Ok(proposals) => {
            sqlx::query(
                "UPDATE resume_imports SET extraction_status = 'completed', extraction_error = NULL,
                        extracted = $2, model = $3 WHERE id = $1 AND user_id = $4",
            )
            .bind(id)
            .bind(json!(proposals))
            .bind(&cfg.model)
            .bind(user.id)
            .execute(&state.db)
            .await
            .map_err(AppError::internal)?;
        }
        Err(error) => {
            sqlx::query("UPDATE resume_imports SET extraction_status = 'failed', extraction_error = $2 WHERE id = $1 AND user_id = $3")
                .bind(id)
                .bind(error.message())
                .bind(user.id)
                .execute(&state.db)
                .await
                .map_err(AppError::internal)?;
            return Err(AppError::upstream(error.message()));
        }
    }
    Ok(Json(import_row(&state, user.id, id).await?.into()))
}

#[derive(Debug, Deserialize)]
pub struct ApplyRequest {
    pub keys: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct ApplyResponse {
    pub inserted: Vec<Value>,
    pub skipped: Vec<String>,
    pub import: ImportView,
}

/// Add the selected extracted records to the profile (duplicates skipped).
pub async fn apply_import(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(req): Json<ApplyRequest>,
) -> Result<Json<ApplyResponse>, AppError> {
    let row = import_row(&state, user.id, id).await?;
    let mut proposals: Vec<Proposal> = row
        .extracted
        .clone()
        .and_then(|v| serde_json::from_value(v).ok())
        .ok_or_else(|| AppError::bad_request("Extract records from this resume first."))?;
    let master = profile::load(&state.db, user.id).await.map_err(AppError::internal)?;
    let profile_id = master
        .profile
        .as_ref()
        .map(|p| p.id)
        .ok_or_else(|| AppError::bad_request("Create your profile before adding records."))?;
    let accepted: Vec<Proposal> = proposals.iter().filter(|p| req.keys.contains(&p.key)).cloned().collect();
    let (inserted, skipped) = import::apply(&state.db, profile_id, &accepted).await.map_err(AppError::internal)?;
    for (kind, label, new_id) in &inserted {
        if let Some(p) = proposals.iter_mut().find(|p| &p.kind == kind && &p.label == label) {
            p.duplicate_of = Some(new_id.to_string());
        }
    }
    sqlx::query("UPDATE resume_imports SET extracted = $2 WHERE id = $1 AND user_id = $3")
        .bind(id)
        .bind(json!(proposals))
        .bind(user.id)
        .execute(&state.db)
        .await
        .map_err(AppError::internal)?;
    Ok(Json(ApplyResponse {
        inserted: inserted
            .into_iter()
            .map(|(kind, label, id)| json!({ "kind": kind, "label": label, "id": id }))
            .collect(),
        skipped,
        import: import_row(&state, user.id, id).await?.into(),
    }))
}
