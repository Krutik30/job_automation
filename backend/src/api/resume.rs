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
        ResumeContent,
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
    /// docx | pdf | html | txt
    pub format: String,
    /// `inline` opens in the browser (preview); default downloads.
    pub disposition: Option<String>,
}

/// `GET /resume/versions/{id}/export?format=` — the saved file for the
/// version's current content (Resume Store). The first export of a content
/// state renders and saves it; every later request returns the saved bytes
/// unchanged (checksum verified), never a fresh rendering.
pub async fn export_version(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Query(q): Query<ExportQuery>,
) -> Result<Response, AppError> {
    let (artifact, bytes, _) = crate::resume::library::ensure(&state.db, user.id, id, &q.format)
        .await
        .map_err(crate::api::resume_library::error)?;
    Ok(crate::api::resume_library::file_response(&artifact, bytes, q.disposition.as_deref() == Some("inline")))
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
        let stored = storage::put(user.id, "resume-imports", &import::safe_file_name("resume", format), bytes)
            .await
            .map_err(AppError::internal)?;
        backend = stored.backend;
        key = stored.key;
        inline = stored.inline;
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
            return Err(AppError::bad_request(crate::config::deployment::ai_missing_message(
                "AI is not configured on this backend. Use basic extraction instead.",
            )));
        }
        None => {
            let notice = (mode == "auto").then(|| {
                format!(
                    "{} Basic text rules were used; check every field.",
                    crate::config::deployment::ai_missing_message("AI is not configured on this backend.")
                )
            });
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

/// Imported project outcome text → contribution lines (bullets stripped,
/// duplicates removed, at most 30).
fn outcome_lines(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let t = line.trim().trim_start_matches(['•', '-', '*', '·', '–', '—', '▪', '●']).trim();
        if !t.is_empty() && t.chars().count() <= 2000 && !out.iter().any(|o| o == t) {
            out.push(t.to_string());
        }
        if out.len() >= 30 {
            break;
        }
    }
    out
}

/// Write the approved proposals to the profile in one transaction. Nothing
/// existing is changed unless the proposal is in `replace` and
/// `confirm_replace` is true. Duplicates are re-checked against the
/// current profile, and the import row is locked so a double submit cannot
/// add records twice. Imported employment lines and project outcomes become
/// Career Library contributions traced to this import.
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
        // Replacing an existing employment appends new achievement lines.
        // A line the user reworded since an earlier import (it is the
        // first-recorded text of an active contribution with different
        // wording) is not appended again. A line the user archived is
        // appended, and the sync trigger restores that same contribution
        // (with its tags, tracks, evidence and wordings).
        let mut to_apply = proposals[i].clone();
        if replace
            && to_apply.kind == "experience"
            && let Some(existing) = to_apply.duplicate_of.as_deref().and_then(|d| Uuid::parse_str(d).ok())
            && let Some(lines) = to_apply.data.get("achievements").and_then(Value::as_array).cloned()
        {
            let known: Vec<String> = sqlx::query_scalar::<_, String>(
                "SELECT source_text FROM career_contributions
                 WHERE experience_id = $1 AND user_id = $2 AND archived_at IS NULL
                   AND source_text IS NOT NULL AND source_text <> text",
            )
            .bind(existing)
            .bind(user.id)
            .fetch_all(&mut *tx)
            .await
            .map_err(AppError::internal)?;
            let kept: Vec<Value> = lines
                .into_iter()
                .filter(|l| l.as_str().is_none_or(|t| !known.iter().any(|k| k.trim() == t.trim())))
                .collect();
            if let Some(obj) = to_apply.data.as_object_mut() {
                obj.insert("achievements".into(), Value::Array(kept));
            }
        }
        let outcome = import::apply_one(&mut tx, user.id, profile_id, &to_apply, replace).await.map_err(AppError::internal)?;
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
        if p.kind == "experience" {
            // Career Library: the database trigger turned new achievement
            // lines into contributions inside this transaction (NOW() is the
            // transaction time); record that they came from this import.
            sqlx::query(
                "UPDATE career_contributions SET source = 'import', source_import_id = $2
                 WHERE experience_id = $1 AND user_id = $3 AND source = 'profile' AND created_at = NOW()",
            )
            .bind(record)
            .bind(id)
            .bind(user.id)
            .execute(&mut *tx)
            .await
            .map_err(AppError::internal)?;
        }
        if p.kind == "project" {
            // Career Library (Phase 2): each imported project outcome line
            // becomes a selectable project contribution traced to this
            // import. Identical lines are not repeated, lines the user
            // reworded are not re-added, and an archived contribution with
            // the same text is restored (keeping its associations) instead of
            // creating a new one. Existing texts are never changed.
            let lines = outcome_lines(p.data.get("outcomes").and_then(Value::as_str).unwrap_or(""));
            if !lines.is_empty() {
                sqlx::query(
                    "UPDATE career_contributions c SET archived_at = NULL, updated_at = NOW()
                     WHERE c.project_id = $1 AND c.user_id = $2 AND c.archived_at IS NOT NULL AND c.text = ANY($3::text[])
                       AND c.id = (SELECT x.id FROM career_contributions x
                                   WHERE x.project_id = $1 AND x.text = c.text ORDER BY x.archived_at DESC NULLS LAST LIMIT 1)
                       AND NOT EXISTS (SELECT 1 FROM career_contributions y
                                       WHERE y.project_id = $1 AND y.text = c.text AND y.archived_at IS NULL)",
                )
                .bind(record)
                .bind(user.id)
                .bind(&lines)
                .execute(&mut *tx)
                .await
                .map_err(AppError::internal)?;
                sqlx::query(
                    "INSERT INTO career_contributions (user_id, profile_id, project_id, kind, text, source, source_import_id, display_order)
                     SELECT $3, x.profile_id, $1, 'achievement', l.t, 'import', $2,
                            COALESCE((SELECT MAX(display_order) FROM career_contributions WHERE project_id = $1), 0) + l.ord::int
                     FROM projects x
                     CROSS JOIN (SELECT DISTINCT ON (t) t, ord FROM unnest($4::text[]) WITH ORDINALITY AS u(t, ord) ORDER BY t, ord) l
                     WHERE x.id = $1
                       AND NOT EXISTS (SELECT 1 FROM career_contributions c
                                       WHERE c.project_id = $1
                                         AND (c.text = l.t OR (c.archived_at IS NULL AND c.source_text = l.t)))",
                )
                .bind(record)
                .bind(id)
                .bind(user.id)
                .bind(&lines)
                .execute(&mut *tx)
                .await
                .map_err(AppError::internal)?;
            }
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

#[cfg(test)]
mod tests {
    #[test]
    fn outcome_lines_split_bullets() {
        assert_eq!(super::outcome_lines("• Cut costs\n- Shipped v2\n\n• Cut costs"), vec!["Cut costs", "Shipped v2"]);
    }
}
