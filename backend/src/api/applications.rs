//! HTTP API for the job-to-application pipeline (Milestone 4). The app
//! prepares and tracks; it never submits an application.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    applications::{self, Application, Package},
    auth::CurrentUser,
    errors::app_error::AppError,
    state::AppState,
};

/// `GET /api/v1/applications`
pub async fn list(State(state): State<AppState>, user: CurrentUser) -> Result<Json<Vec<Application>>, AppError> {
    Ok(Json(applications::list(&state.db, user.id).await?))
}

#[derive(Debug, Deserialize)]
pub struct PrepareRequest {
    pub job_id: Uuid,
}

/// `POST /api/v1/applications` `{job_id}` — start or resume preparation
/// (idempotent: one application per job).
pub async fn prepare(State(state): State<AppState>, user: CurrentUser, Json(request): Json<PrepareRequest>) -> Result<(StatusCode, Json<Application>), AppError> {
    let app = applications::prepare(&state.db, user.id, request.job_id, "prepare").await?;
    Ok((StatusCode::ACCEPTED, Json(app)))
}

/// `GET /api/v1/applications/{id}` — the review package.
pub async fn package(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> Result<Json<Package>, AppError> {
    Ok(Json(applications::package(&state.db, user.id, id).await?))
}

#[derive(Debug, Deserialize)]
pub struct SaveRequest {
    pub cover_letter: String,
    pub notes: Option<String>,
}

/// `PUT /api/v1/applications/{id}` — edit the cover letter / notes.
pub async fn save(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(request): Json<SaveRequest>) -> Result<Json<Application>, AppError> {
    Ok(Json(applications::save_cover_letter(&state.db, user.id, id, &request.cover_letter, request.notes.as_deref()).await?))
}

/// `POST /api/v1/applications/{id}/approve` — approve resume + package.
pub async fn approve(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> Result<Json<Application>, AppError> {
    Ok(Json(applications::approve(&state.db, user.id, id).await?))
}

#[derive(Debug, Serialize)]
pub struct OpenResponse {
    pub application: Application,
    /// Original application page: open it yourself to apply.
    pub apply_url: String,
}

/// `POST /api/v1/applications/{id}/open` — record that you are going to the
/// employer's application page and return its URL.
pub async fn open_apply(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> Result<Json<OpenResponse>, AppError> {
    let (application, apply_url) = applications::open_apply(&state.db, user.id, id).await?;
    Ok(Json(OpenResponse { application, apply_url }))
}

/// `POST /api/v1/applications/{id}/submitted` — you confirm you submitted it
/// (self-reported; the app cannot verify external submission).
pub async fn submitted(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> Result<Json<Application>, AppError> {
    Ok(Json(applications::mark_submitted(&state.db, user.id, id).await?))
}

/// `POST /api/v1/applications/{id}/withdraw`
pub async fn withdraw(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> Result<Json<Application>, AppError> {
    Ok(Json(applications::withdraw(&state.db, user.id, id).await?))
}
