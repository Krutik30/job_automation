//! Resume Store API (docs/architecture/RESUME_STORE.md). Every query is
//! scoped to the signed-in user; another user's ids answer 404.

use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use uuid::Uuid;

use crate::{
    auth::{AdminUser, CurrentUser},
    errors::app_error::AppError,
    resume::library::{self, Artifact, IntegrityReport, LibraryDetail, LibraryEntry, LibraryError, LibraryQuery, Manifest, MigrationReport},
    state::AppState,
};

pub fn error(e: LibraryError) -> AppError {
    match e {
        LibraryError::NotFound(what) => AppError::not_found(format!("{what} not found")),
        LibraryError::Invalid(m) => AppError::bad_request(m),
        LibraryError::NoContent => AppError::conflict("This version has no finished content yet."),
        LibraryError::Storage(m) => AppError::unavailable(format!("File storage: {m}")),
        LibraryError::Missing(m) => AppError::conflict(m),
        // Explained to the user; never silently replaced by a fresh render.
        LibraryError::Integrity(m) => AppError::conflict(m),
        LibraryError::Db(e) => AppError::internal(e),
    }
}

/// `GET /resume/library` — search and filter saved resume versions.
pub async fn list(State(s): State<AppState>, user: CurrentUser, Query(q): Query<LibraryQuery>) -> Result<Json<Vec<LibraryEntry>>, AppError> {
    library::list(&s.db, user.id, &q).await.map(Json).map_err(error)
}

/// `GET /resume/library/{id}` — one version with its saved files and history.
pub async fn detail(State(s): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> Result<Json<LibraryDetail>, AppError> {
    library::detail(&s.db, user.id, id).await.map(Json).map_err(error)
}

#[derive(Debug, Deserialize)]
pub struct LabelInput {
    pub label: Option<String>,
}

/// `PUT /resume/library/{id}/label` — name a version (metadata only).
pub async fn set_label(State(s): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(b): Json<LabelInput>) -> Result<StatusCode, AppError> {
    library::set_label(&s.db, user.id, id, b.label.as_deref()).await.map_err(error)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub struct FileQuery {
    /// inline (preview) | attachment (default)
    pub disposition: Option<String>,
}

/// File response with safe headers. HTML is served with a strict CSP and
/// `sandbox`, so a saved document can never run script in the app's origin.
pub fn file_response(a: &Artifact, bytes: Vec<u8>, inline: bool) -> Response {
    let disposition = if inline { "inline" } else { "attachment" };
    let mut response = (StatusCode::OK, bytes).into_response();
    let h = response.headers_mut();
    let set = |h: &mut axum::http::HeaderMap, k: header::HeaderName, v: String| {
        if let Ok(v) = HeaderValue::from_str(&v) {
            h.insert(k, v);
        }
    };
    set(h, header::CONTENT_TYPE, a.content_type.clone());
    set(h, header::CONTENT_DISPOSITION, format!("{disposition}; filename=\"{}\"", a.file_name.replace('"', "")));
    set(h, header::CACHE_CONTROL, "private, no-store".into());
    set(h, header::X_CONTENT_TYPE_OPTIONS, "nosniff".into());
    set(h, header::CONTENT_SECURITY_POLICY, "default-src 'none'; style-src 'unsafe-inline'; sandbox".into());
    set(h, header::HeaderName::from_static("x-resume-artifact-id"), a.id.to_string());
    set(h, header::HeaderName::from_static("x-content-sha256"), a.sha256.clone());
    response
}

/// `GET /resume/artifacts/{id}` — the saved bytes, exactly as stored.
pub async fn download(State(s): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Query(q): Query<FileQuery>) -> Result<Response, AppError> {
    let (a, bytes) = library::read(&s.db, user.id, id).await.map_err(error)?;
    Ok(file_response(&a, bytes, q.disposition.as_deref() == Some("inline")))
}

#[derive(Debug, Deserialize)]
pub struct ArtifactInput {
    pub format: String,
    /// Render again with the current renderer (creates a new artifact;
    /// earlier files are kept).
    #[serde(default)]
    pub rerender: bool,
}

/// `POST /resume/versions/{id}/artifacts` — save (or return) the file for a
/// format. `201` when a new artifact was created.
pub async fn create(State(s): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(b): Json<ArtifactInput>) -> Result<(StatusCode, Json<Artifact>), AppError> {
    let (a, _, created) = if b.rerender {
        library::rerender(&s.db, user.id, id, &b.format).await
    } else {
        library::ensure(&s.db, user.id, id, &b.format).await
    }
    .map_err(error)?;
    Ok((if created { StatusCode::CREATED } else { StatusCode::OK }, Json(a)))
}

#[derive(Debug, Deserialize)]
pub struct IntegrityQuery {
    pub limit: Option<i64>,
}

/// `GET /admin/resume-artifacts/integrity` — checksums and missing files of
/// the newest artifacts (ids and counts only; no content, no owners).
pub async fn integrity(State(s): State<AppState>, _admin: AdminUser, Query(q): Query<IntegrityQuery>) -> Result<Json<IntegrityReport>, AppError> {
    library::integrity(&s.db, q.limit.unwrap_or(200)).await.map(Json).map_err(error)
}

/// `GET /resume/artifacts/{id}/manifest` — how a saved file was produced.
pub async fn manifest(State(s): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> Result<Json<Manifest>, AppError> {
    library::manifest(&s.db, user.id, id).await.map(Json).map_err(error)
}

#[derive(Debug, Deserialize)]
pub struct MigrateQuery {
    pub batch: Option<i64>,
}

/// `POST /admin/resume-artifacts/migrate?batch=` — move a batch of
/// artifacts into the configured FILE_STORAGE backend (verified, resumable).
pub async fn migrate(State(s): State<AppState>, _admin: AdminUser, Query(q): Query<MigrateQuery>) -> Result<Json<MigrationReport>, AppError> {
    library::migrate_storage(&s.db, q.batch.unwrap_or(20)).await.map(Json).map_err(error)
}
