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
use std::collections::HashMap;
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
    storage,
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
// Imports (resume onboarding). Every query is scoped by `user_id`: another
// user's import id answers 404 (no IDOR).
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize, FromRow)]
pub struct ImportSummary {
    pub id: Uuid,
    pub file_name: Option<String>,
    pub content_type: Option<String>,
    pub has_file: bool,
    pub file_size: Option<i32>,
    pub text_preview: String,
    pub extraction_status: String,
    pub extraction_method: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
pub struct ImportView {
    pub id: Uuid,
    pub file_name: Option<String>,
    pub content_type: Option<String>,
    pub has_file: bool,
    pub file_size: Option<i32>,
    pub file_deleted_at: Option<DateTime<Utc>>,
    pub original_text: String,
    pub extraction_status: String,
    /// Failure, or a notice such as "AI failed; basic rules were used".
    pub extraction_error: Option<String>,
    /// ai | basic
    pub extraction_method: Option<String>,
    pub proposals: Vec<Proposal>,
    pub model: Option<String>,
    /// AI extraction can be requested on this backend (otherwise basic).
    pub ai_configured: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, FromRow)]
struct ImportRow {
    id: Uuid,
    file_name: Option<String>,
    content_type: Option<String>,
    has_file: bool,
    file_size: Option<i32>,
    file_deleted_at: Option<DateTime<Utc>>,
    original_text: String,
    extraction_status: String,
    extraction_error: Option<String>,
    extraction_method: Option<String>,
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
            file_size: r.file_size,
            file_deleted_at: r.file_deleted_at,
            original_text: r.original_text,
            extraction_status: r.extraction_status,
            extraction_error: r.extraction_error,
            extraction_method: r.extraction_method,
            proposals: r.extracted.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default(),
            model: r.model,
            ai_configured: ollama::config().is_some(),
            created_at: r.created_at,
        }
    }
}

const HAS_FILE: &str = "(original_file IS NOT NULL OR storage_key IS NOT NULL)";

async fn import_row(state: &AppState, user: Uuid, id: Uuid) -> Result<ImportRow, AppError> {
    sqlx::query_as::<_, ImportRow>(&format!(
        "SELECT id, file_name, content_type, {HAS_FILE} AS has_file, file_size, file_deleted_at, original_text,
                extraction_status, extraction_error, extraction_method, extracted, model, created_at
         FROM resume_imports WHERE id = $1 AND user_id = $2"
    ))
    .bind(id)
    .bind(user)
    .fetch_optional(&state.db)
    .await
    .map_err(AppError::internal)?
    .ok_or_else(|| AppError::not_found("Imported resume not found"))
}

pub async fn list_imports(State(state): State<AppState>, user: CurrentUser) -> Result<Json<Vec<ImportSummary>>, AppError> {
    let rows = sqlx::query_as::<_, ImportSummary>(&format!(
        "SELECT id, file_name, content_type, {HAS_FILE} AS has_file, file_size,
                LEFT(original_text, 240) AS text_preview, extraction_status, extraction_method, created_at
         FROM resume_imports WHERE user_id = $1 ORDER BY created_at DESC LIMIT 50"
    ))
    .bind(user.id)
    .fetch_all(&state.db)
    .await
    .map_err(AppError::internal)?;
    Ok(Json(rows))
}

pub async fn get_import(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> Result<Json<ImportView>, AppError> {
    Ok(Json(import_row(&state, user.id, id).await?.into()))
}

/// `DELETE /api/v1/resume/imports/{id}` — remove an uploaded resume (file,
/// text and its traceability rows) of the caller (audit A-31). Records
/// already added to the profile and resume versions stay; versions lose
/// only the link.
pub async fn delete_import(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> Result<StatusCode, AppError> {
    let deleted = sqlx::query_as::<_, (String, Option<String>)>(
        "DELETE FROM resume_imports WHERE id = $1 AND user_id = $2 RETURNING storage_backend, storage_key",
    )
    .bind(id)
    .bind(user.id)
    .fetch_optional(&state.db)
    .await
    .map_err(AppError::internal)?
    .ok_or_else(|| AppError::not_found("Imported resume not found"))?;
    storage::discard(&deleted.0, deleted.1.as_deref()).await;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /api/v1/resume/imports/{id}/file` — download the original upload
/// (owner only, always as an attachment with the type detected at upload).
pub async fn download_import_file(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> Result<Response, AppError> {
    let (file_name, content_type, backend, key, inline) =
        sqlx::query_as::<_, (Option<String>, Option<String>, String, Option<String>, Option<Vec<u8>>)>(
            "SELECT file_name, content_type, storage_backend, storage_key, original_file
             FROM resume_imports WHERE id = $1 AND user_id = $2",
        )
        .bind(id)
        .bind(user.id)
        .fetch_optional(&state.db)
        .await
        .map_err(AppError::internal)?
        .ok_or_else(|| AppError::not_found("Imported resume not found"))?;
    let bytes = match storage::load(&backend, key.as_deref(), inline).await {
        Ok(b) => b,
        Err(storage::StorageError::NotFound) => return Err(AppError::not_found("No original file is stored for this import.")),
        Err(e) => return Err(AppError::internal(e)),
    };
    let format = import::format_of(content_type.as_deref());
    let name = import::safe_file_name(file_name.as_deref().unwrap_or("resume"), format);
    Ok((
        [
            (header::CONTENT_TYPE, format.content_type().to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}\"")),
            (header::CACHE_CONTROL, "no-store".to_string()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        ],
        bytes,
    )
        .into_response())
}

/// `DELETE /api/v1/resume/imports/{id}/file` — remove only the original
/// file; the extracted text, proposals and traceability stay.
pub async fn delete_import_file(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> Result<Json<ImportView>, AppError> {
    let old = sqlx::query_as::<_, (String, Option<String>)>(
        "WITH old AS (SELECT storage_backend, storage_key FROM resume_imports WHERE id = $1 AND user_id = $2 FOR UPDATE)
         UPDATE resume_imports t SET original_file = NULL, storage_key = NULL, storage_backend = 'database',
                file_deleted_at = NOW()
         FROM old WHERE t.id = $1 AND t.user_id = $2
         RETURNING old.storage_backend, old.storage_key",
    )
    .bind(id)
    .bind(user.id)
    .fetch_optional(&state.db)
    .await
    .map_err(AppError::internal)?
    .ok_or_else(|| AppError::not_found("Imported resume not found"))?;
    storage::discard(&old.0, old.1.as_deref()).await;
    Ok(Json(import_row(&state, user.id, id).await?.into()))
}

#[derive(Debug, Deserialize)]
pub struct ImportRequest {
    pub file_name: Option<String>,
    /// Hint only: the stored type comes from the file's content.
    pub content_type: Option<String>,
    /// File bytes, base64 (data URLs accepted). PDF, DOCX or TXT, ≤ 8 MB.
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
    let (upload, text) = match req.data_base64.as_deref().filter(|d| !d.trim().is_empty()) {
        Some(data) => {
            let bytes = import::decode_base64(data).map_err(AppError::bad_request)?;
            if bytes.len() > import::MAX_FILE_BYTES {
                return Err(AppError::bad_request("The file is larger than 8 MB."));
            }
            let format = import::detect_format(
                file_name.as_deref().unwrap_or(""),
                req.content_type.as_deref().unwrap_or(""),
                &bytes,
            )
            .map_err(AppError::bad_request)?;
            let text = import::extract_text(format, &bytes).await.map_err(AppError::bad_request)?;
            (Some((bytes, format)), text)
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
    // Store the original where the backend keeps durable files.
    let mut content_type = None;
    let (mut backend, mut key, mut inline, mut size, mut sha) = ("database", None, None, None, None);
    if let Some((bytes, format)) = upload {
        content_type = Some(format.content_type().to_string());
        size = Some(bytes.len() as i32);
        sha = Some(storage::sha256_hex(&bytes));
        match storage::backend().map_err(AppError::internal)? {
            storage::Backend::Database => inline = Some(bytes),
            storage::Backend::Filesystem(dir) => {
                let k = storage::new_key(user.id, "resume-imports", &import::safe_file_name("resume", format));
                storage::write(&dir, &k, &bytes).await.map_err(AppError::internal)?;
                backend = "filesystem";
                key = Some(k);
            }
        }
    }
    let profile_id = sqlx::query_scalar::<_, Uuid>("SELECT id FROM user_profiles WHERE user_id = $1")
        .bind(user.id)
        .fetch_optional(&state.db)
        .await
        .map_err(AppError::internal)?;
    let inserted = sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO resume_imports (profile_id, file_name, content_type, original_file, original_text, user_id,
                                     storage_backend, storage_key, file_size, file_sha256)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) RETURNING id",
    )
    .bind(profile_id)
    .bind(&file_name)
    .bind(&content_type)
    .bind(inline)
    .bind(&text)
    .bind(user.id)
    .bind(backend)
    .bind(&key)
    .bind(size)
    .bind(sha)
    .fetch_one(&state.db)
    .await;
    let id = match inserted {
        Ok(id) => id,
        Err(e) => {
            storage::discard(backend, key.as_deref()).await;
            return Err(AppError::internal(e));
        }
    };
    Ok((StatusCode::CREATED, Json(import_row(&state, user.id, id).await?.into())))
}

#[derive(Debug, Deserialize)]
pub struct ExtractQuery {
    /// auto (default: AI when configured, else or on failure basic rules)
    /// | ai | basic
    pub mode: Option<String>,
}

/// Propose profile records from the stored text, for review. The original
/// file and text are not changed. Decisions already made on earlier
/// proposals (added, updated, rejected) are kept.
pub async fn extract_import(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Query(q): Query<ExtractQuery>,
) -> Result<Json<ImportView>, AppError> {
    let mode = q.mode.as_deref().unwrap_or("auto");
    if !["auto", "ai", "basic"].contains(&mode) {
        return Err(AppError::bad_request("mode must be auto, ai or basic"));
    }
    let row = import_row(&state, user.id, id).await?;
    let master = profile::load(&state.db, user.id).await.map_err(AppError::internal)?;
    let cfg = if mode == "basic" { None } else { ollama::config() };
    let (fresh, method, model, notice) = match cfg {
        None if mode == "ai" => {
            return Err(AppError::bad_request("AI is not configured on this backend. Use basic extraction instead."));
        }
        None => {
            let notice = (mode == "auto").then(|| "AI is not configured, so basic text rules were used. Check every field.".to_string());
            (import::basic(&row.original_text, &master), "basic", None, notice)
        }
        Some(cfg) => {
            let call = CallContext { purpose: "resume_import", priority: 5, job_id: None, user_id: Some(user.id) };
            match ai::with_context(call, import::extract(&cfg, &row.original_text, &master)).await {
                Ok(p) => {
                    let model = if cfg.model.is_empty() { "AI gateway".to_string() } else { cfg.model.clone() };
                    (p, "ai", Some(model), None)
                }
                Err(error) if mode == "auto" => {
                    let notice = format!("AI extraction failed ({}). Basic text rules were used instead — check every field.", error.message());
                    (import::basic(&row.original_text, &master), "basic", None, Some(notice))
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
        }
    };
    // Keep earlier decisions: same key → same status; decided proposals the
    // new extraction no longer produces stay listed.
    let previous: Vec<Proposal> = row.extracted.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    let mut merged = fresh;
    for old in previous.into_iter().filter(|p| p.status != "pending") {
        match merged.iter_mut().find(|p| p.key == old.key) {
            Some(p) => {
                p.status = old.status;
                p.record_id = old.record_id;
            }
            None => merged.push(old),
        }
    }
    sqlx::query(
        "UPDATE resume_imports SET extraction_status = 'completed', extraction_error = $2, extracted = $3,
                model = $4, extraction_method = $5 WHERE id = $1 AND user_id = $6",
    )
    .bind(id)
    .bind(notice)
    .bind(json!(merged))
    .bind(model)
    .bind(method)
    .bind(user.id)
    .execute(&state.db)
    .await
    .map_err(AppError::internal)?;
    Ok(Json(import_row(&state, user.id, id).await?.into()))
}

#[derive(Debug, Deserialize)]
pub struct ApplyRequest {
    /// Proposals to approve.
    #[serde(default)]
    pub keys: Vec<String>,
    /// Field edits per proposal key, applied before approval.
    #[serde(default)]
    pub edits: HashMap<String, Value>,
    /// Approved proposals that may replace the matching existing record
    /// (or, for personal details, existing non-empty fields).
    #[serde(default)]
    pub replace: Vec<String>,
    /// Must be true whenever `replace` is not empty.
    #[serde(default)]
    pub confirm_replace: bool,
    /// Proposals the user rejects.
    #[serde(default)]
    pub reject: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct ApplyResponse {
    /// Records created or updated: { kind, label, id, action }.
    pub inserted: Vec<Value>,
    pub skipped: Vec<String>,
    pub import: ImportView,
}

/// Write the approved proposals to the profile in one transaction. Nothing
/// existing is changed unless the proposal is in `replace` and
/// `confirm_replace` is true. Duplicates are re-checked against the
/// current profile, and the import row is locked so a double submit cannot
/// add records twice.
pub async fn apply_import(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(req): Json<ApplyRequest>,
) -> Result<Json<ApplyResponse>, AppError> {
    if req.keys.len() + req.reject.len() + req.edits.len() > 2000 {
        return Err(AppError::bad_request("Too many records in one request."));
    }
    if !req.replace.is_empty() && !req.confirm_replace {
        return Err(AppError::bad_request("Confirm that the selected existing records should be replaced."));
    }
    let master = profile::load(&state.db, user.id).await.map_err(AppError::internal)?;
    let mut tx = state.db.begin().await.map_err(AppError::internal)?;
    let (extracted, original_text) = sqlx::query_as::<_, (Option<Value>, String)>(
        "SELECT extracted, original_text FROM resume_imports WHERE id = $1 AND user_id = $2 FOR UPDATE",
    )
    .bind(id)
    .bind(user.id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(AppError::internal)?
    .ok_or_else(|| AppError::not_found("Imported resume not found"))?;
    let mut proposals: Vec<Proposal> = extracted
        .and_then(|v| serde_json::from_value(v).ok())
        .ok_or_else(|| AppError::bad_request("Extract records from this resume first."))?;

    for (key, edit) in &req.edits {
        let p = proposals
            .iter_mut()
            .find(|p| &p.key == key && p.status == "pending")
            .ok_or_else(|| AppError::bad_request("An edited record is no longer awaiting review."))?;
        p.data = import::merge_edit(&p.kind, &p.data, edit).map_err(|e| AppError::bad_request(format!("{}: {e}", p.label)))?;
        p.notes.retain(|n| !n.starts_with("Edited by you"));
        import::review(p, &original_text);
        p.notes.push("Edited by you before approval.".into());
    }
    for p in proposals.iter_mut().filter(|p| p.status == "pending") {
        p.duplicate_of = import::find_duplicate(&p.kind, &p.data, &master).map(|d| d.to_string());
    }

    let mut profile_id = master.profile.as_ref().map(|p| p.id);
    let mut order: Vec<usize> = (0..proposals.len())
        .filter(|&i| proposals[i].status == "pending" && req.keys.contains(&proposals[i].key))
        .collect();
    order.sort_by_key(|&i| proposals[i].kind != "profile"); // profile first
    let (mut written, mut skipped) = (Vec::new(), Vec::new());
    for i in order {
        let replace = req.confirm_replace && req.replace.contains(&proposals[i].key);
        let outcome = import::apply_one(&mut tx, user.id, profile_id, &proposals[i], replace).await.map_err(AppError::internal)?;
        let (record, action) = match outcome {
            import::Outcome::Added(record) => (record, "created"),
            import::Outcome::Updated(record) => (record, "updated"),
            import::Outcome::Skipped(message) => {
                skipped.push(message);
                continue;
            }
        };
        let p = &mut proposals[i];
        if p.kind == "profile" {
            profile_id = Some(record);
        }
        sqlx::query(
            "INSERT INTO resume_import_records (import_id, user_id, record_kind, record_id, proposal_key, action, source_excerpt)
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(id)
        .bind(user.id)
        .bind(&p.kind)
        .bind(record)
        .bind(&p.key)
        .bind(action)
        .bind(&p.source_excerpt)
        .execute(&mut *tx)
        .await
        .map_err(AppError::internal)?;
        p.status = if action == "created" { "added".into() } else { "updated".into() };
        p.record_id = Some(record.to_string());
        written.push(json!({ "kind": p.kind, "label": p.label, "id": record, "action": action }));
    }
    for p in proposals.iter_mut().filter(|p| p.status == "pending" && req.reject.contains(&p.key)) {
        p.status = "rejected".into();
    }
    sqlx::query("UPDATE resume_imports SET extracted = $2, profile_id = COALESCE(profile_id, $4) WHERE id = $1 AND user_id = $3")
        .bind(id)
        .bind(json!(proposals))
        .bind(user.id)
        .bind(profile_id)
        .execute(&mut *tx)
        .await
        .map_err(AppError::internal)?;
    tx.commit().await.map_err(AppError::internal)?;
    Ok(Json(ApplyResponse { inserted: written, skipped, import: import_row(&state, user.id, id).await?.into() }))
}
