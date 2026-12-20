//! HTTP API for Resume Blueprints (`/api/v1/blueprints`) and job-specific
//! career selections (`/api/v1/jobs/{id}/selection`). Every handler is
//! scoped to the signed-in user; another user's ids answer 404.

use axum::{
    Json,
    body::Bytes,
    extract::{Path, State},
    http::StatusCode,
};
use serde::de::DeserializeOwned;
use uuid::Uuid;

use crate::{
    auth::CurrentUser,
    composition::{
        blueprints::{self, Blueprint, BlueprintInput},
        selection::{self, AnalyzeInput, SaveInput, SelectionView},
    },
    errors::app_error::AppError,
    jobs::ollama,
    library::LibraryError,
    state::AppState,
};

fn err(e: LibraryError) -> AppError {
    match e {
        LibraryError::NotFound(m) => AppError::not_found(m),
        LibraryError::Invalid(m) => AppError::bad_request(m),
        LibraryError::Conflict(m) => AppError::conflict(m),
        LibraryError::Ai(e) => AppError::upstream(e.message()),
        LibraryError::Db(e) => AppError::internal(e),
    }
}

type ApiResult<T> = Result<Json<T>, AppError>;

/// JSON body that may be empty (treated as `{}`).
fn optional_body<T: DeserializeOwned + Default>(body: &Bytes) -> Result<T, AppError> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(T::default());
    }
    serde_json::from_slice(body).map_err(|e| AppError::bad_request(format!("Invalid request body: {e}")))
}

// ---------------------------------------------------------------------------
// Blueprints
// ---------------------------------------------------------------------------

pub async fn list_blueprints(State(s): State<AppState>, user: CurrentUser) -> ApiResult<Vec<Blueprint>> {
    blueprints::list(&s.db, user.id).await.map(Json).map_err(err)
}

pub async fn get_blueprint(State(s): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> ApiResult<Blueprint> {
    blueprints::get(&s.db, user.id, id).await.map(Json).map_err(err)
}

pub async fn create_blueprint(State(s): State<AppState>, user: CurrentUser, Json(b): Json<BlueprintInput>) -> Result<(StatusCode, Json<Blueprint>), AppError> {
    let bp = blueprints::create(&s.db, user.id, b).await.map_err(err)?;
    Ok((StatusCode::CREATED, Json(bp)))
}

pub async fn update_blueprint(State(s): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(b): Json<BlueprintInput>) -> ApiResult<Blueprint> {
    blueprints::update(&s.db, user.id, id, b).await.map(Json).map_err(err)
}

pub async fn duplicate_blueprint(State(s): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> Result<(StatusCode, Json<Blueprint>), AppError> {
    let bp = blueprints::duplicate(&s.db, user.id, id).await.map_err(err)?;
    Ok((StatusCode::CREATED, Json(bp)))
}

pub async fn delete_blueprint(State(s): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> Result<StatusCode, AppError> {
    blueprints::delete(&s.db, user.id, id).await.map_err(err)?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Job-specific selection
// ---------------------------------------------------------------------------

/// `GET /jobs/{id}/selection` — 404 until the job has been analysed.
pub async fn get_selection(State(s): State<AppState>, user: CurrentUser, Path(job): Path<Uuid>) -> ApiResult<SelectionView> {
    selection::get(&s.db, user.id, job).await.map(Json).map_err(err)
}

/// `POST /jobs/{id}/selection/analyze` — analyse the job and (re)build the
/// recommended selection, keeping the user's own choices. Uses the AI
/// gateway (the user's route, consent and budget) for the job analysis when
/// configured, the rules analyzer otherwise.
pub async fn analyze_selection(State(s): State<AppState>, user: CurrentUser, Path(job): Path<Uuid>, body: Bytes) -> ApiResult<SelectionView> {
    let input: AnalyzeInput = optional_body(&body)?;
    let cfg = ollama::config();
    selection::analyze(&s.db, cfg.as_ref(), user.id, job, input).await.map(Json).map_err(err)
}

/// `PUT /jobs/{id}/selection` — save include/exclude, order, wording and
/// settings choices.
pub async fn save_selection(State(s): State<AppState>, user: CurrentUser, Path(job): Path<Uuid>, Json(b): Json<SaveInput>) -> ApiResult<SelectionView> {
    selection::save(&s.db, user.id, job, b).await.map(Json).map_err(err)
}

/// `POST /jobs/{id}/selection/restore` — back to the recommendations.
pub async fn restore_selection(State(s): State<AppState>, user: CurrentUser, Path(job): Path<Uuid>) -> ApiResult<SelectionView> {
    let cfg = ollama::config();
    selection::restore(&s.db, cfg.as_ref(), user.id, job).await.map(Json).map_err(err)
}
