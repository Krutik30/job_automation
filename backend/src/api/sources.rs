//! HTTP API for job sources: list adapters, the source catalog with sync
//! health, enable/disable, and preview a board without saving anything.

use axum::{
    Json,
    extract::{Path, State},
};
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

use crate::{
    auth::AdminUser,
    errors::app_error::AppError,
    jobs::catalog::{self, CatalogEntry, Integration, SourceSettings},
    state::AppState,
    jobs::sources::{
        self, RejectedRecord, SkippedRecord, SourceCapabilities, SourceContext, SourceError,
        SourceErrorKind, SourcePosting,
    },
};

/// Map adapter errors to HTTP errors with user-facing messages.
pub fn source_error(error: SourceError) -> AppError {
    match error.kind {
        SourceErrorKind::InvalidBoard | SourceErrorKind::Unsupported => {
            AppError::bad_request(error.message)
        }
        SourceErrorKind::NotFound => AppError::not_found(error.message),
        _ => AppError::upstream(error.message),
    }
}

#[derive(Debug, Serialize)]
pub struct SourceInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub board_hint: &'static str,
    pub capabilities: SourceCapabilities,
}

pub async fn list_sources() -> Json<Vec<SourceInfo>> {
    Json(
        sources::registry()
            .iter()
            .map(|a| SourceInfo {
                id: a.id(),
                name: a.display_name(),
                board_hint: a.board_hint(),
                capabilities: a.capabilities(),
            })
            .collect(),
    )
}

#[derive(Debug, Deserialize)]
pub struct PreviewRequest {
    /// Optional when `board` is a board URL.
    pub source: Option<String>,
    /// Board slug or board / posting URL.
    pub board: String,
    /// Max postings returned in the response (default 50, max 200).
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct PostingPreview {
    pub external_id: String,
    pub source_job_id: Option<String>,
    pub title: String,
    pub company: String,
    pub location: Option<String>,
    pub work_arrangement: Option<String>,
    pub employment_type: Option<String>,
    pub salary_text: Option<String>,
    pub posted_at: Option<NaiveDate>,
    pub job_url: Option<String>,
    pub apply_url: Option<String>,
    pub department: Option<String>,
    pub team: Option<String>,
    pub source_updated_at: Option<DateTime<Utc>>,
    pub description_chars: usize,
    pub content_hash: String,
    pub warnings: Vec<String>,
}

impl From<SourcePosting> for PostingPreview {
    fn from(p: SourcePosting) -> Self {
        Self {
            external_id: p.external_id,
            source_job_id: p.job.source_job_id,
            title: p.job.title,
            company: p.job.company,
            location: p.job.location,
            work_arrangement: p.job.work_arrangement,
            employment_type: p.job.employment_type,
            salary_text: p.job.salary_text,
            posted_at: p.job.posted_at,
            job_url: p.job.job_url,
            apply_url: p.apply_url,
            department: p.department,
            team: p.team,
            source_updated_at: p.source_updated_at,
            description_chars: p.job.description.as_deref().map_or(0, |d| d.chars().count()),
            content_hash: p.content_hash,
            warnings: p.warnings,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct PreviewResponse {
    pub source: String,
    pub board: String,
    pub company_name: Option<String>,
    pub pages: u32,
    pub fetched: usize,
    pub valid: usize,
    pub rejected: usize,
    pub skipped: usize,
    pub warnings: Vec<String>,
    pub postings: Vec<PostingPreview>,
    pub rejected_records: Vec<RejectedRecord>,
    pub skipped_records: Vec<SkippedRecord>,
}

pub async fn preview_board(
    State(state): State<AppState>,
    Json(request): Json<PreviewRequest>,
) -> Result<Json<PreviewResponse>, AppError> {
    let limit = request.limit.unwrap_or(50).clamp(1, 200);
    let (adapter, board) =
        sources::resolve_board(request.source.as_deref(), &request.board).map_err(source_error)?;
    ensure_enabled(&state, adapter.id()).await?;
    let fetch = adapter
        .fetch_board(&SourceContext::default(), &board)
        .await
        .map_err(source_error)?;

    Ok(Json(PreviewResponse {
        source: fetch.source,
        board: fetch.board,
        company_name: fetch.company_name,
        pages: fetch.pages,
        fetched: fetch.raw_count,
        valid: fetch.postings.len(),
        rejected: fetch.rejected.len(),
        skipped: fetch.skipped.len(),
        warnings: fetch.warnings,
        postings: fetch.postings.into_iter().take(limit).map(PostingPreview::from).collect(),
        rejected_records: fetch.rejected,
        skipped_records: fetch.skipped,
    }))
}

/// Reject use of a source the user disabled in Source Management.
pub async fn ensure_enabled(state: &AppState, source: &str) -> Result<(), AppError> {
    if catalog::is_enabled(&state.db, source).await.map_err(AppError::internal)? {
        Ok(())
    } else {
        Err(AppError::bad_request(format!(
            "{} is disabled. Enable it in Source Management first.",
            sources::source_name(source)
        )))
    }
}

/// One catalog entry with the user's settings and sync health.
#[derive(Debug, Serialize)]
pub struct CatalogItem {
    #[serde(flatten)]
    pub entry: &'static CatalogEntry,
    /// Only integrated sources can be enabled/disabled.
    pub enabled: bool,
    pub filters_applied_locally: &'static [&'static str],
    pub board_hint: Option<&'static str>,
    pub sync: Option<SourceSettings>,
}

/// `GET /api/v1/sources/catalog` — every known source, integrated or not.
pub async fn list_catalog(State(state): State<AppState>) -> Result<Json<Vec<CatalogItem>>, AppError> {
    let mut settings = catalog::all_settings(&state.db).await.map_err(AppError::internal)?;
    Ok(Json(
        catalog::catalog()
            .iter()
            .map(|entry| {
                let sync = settings.remove(entry.id);
                let integrated = entry.integration == Integration::Integrated;
                CatalogItem {
                    entry,
                    enabled: integrated && sync.as_ref().is_none_or(|s| s.enabled),
                    filters_applied_locally: if integrated { catalog::LOCAL_FILTERS } else { &[] },
                    board_hint: sources::adapter(entry.id).map(|a| a.board_hint()),
                    sync,
                }
            })
            .collect(),
    ))
}

#[derive(Debug, Deserialize)]
pub struct SourceSettingsRequest {
    pub enabled: bool,
}

/// `PUT /api/v1/sources/{id}/settings` — enable/disable an integrated source.
pub async fn update_source_settings(
    State(state): State<AppState>,
    _admin: AdminUser,
    Path(id): Path<String>,
    Json(request): Json<SourceSettingsRequest>,
) -> Result<Json<CatalogItem>, AppError> {
    let id = id.trim().to_ascii_lowercase();
    let entry = catalog::entry(&id).ok_or_else(|| AppError::not_found("Unknown source"))?;
    if entry.integration != Integration::Integrated {
        return Err(AppError::bad_request(format!(
            "{} is not integrated (no permitted API), so it cannot be enabled.",
            entry.name
        )));
    }
    catalog::set_enabled(&state.db, entry.id, request.enabled).await.map_err(AppError::internal)?;
    let sync = catalog::all_settings(&state.db).await.map_err(AppError::internal)?.remove(entry.id);
    Ok(Json(CatalogItem {
        entry,
        enabled: request.enabled,
        filters_applied_locally: catalog::LOCAL_FILTERS,
        board_hint: sources::adapter(entry.id).map(|a| a.board_hint()),
        sync,
    }))
}
