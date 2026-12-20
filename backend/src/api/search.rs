//! HTTP API for the job search engine, search preferences and Ollama status.

use axum::{
    Json,
    body::Bytes,
    extract::{Path, Query, State},
    http::StatusCode,
};
use serde::Deserialize;
use std::time::Duration;
use uuid::Uuid;

use crate::{
    auth::CurrentUser,
    errors::app_error::AppError,
    jobs::{
        ollama,
        profiles::{self, CareerDefaults, ProfileError, ProfileInput, SearchProfile},
        search::{self, PreferencesUpdate, SearchPreferences, SearchRunView, StartError},
    },
    state::AppState,
};

/// Seconds to wait for fetch+save before answering (default 60, max 120).
fn wait_duration(wait_seconds: Option<u64>) -> Duration {
    Duration::from_secs(wait_seconds.unwrap_or(60).min(120))
}

/// Parse an optional JSON body (empty body = defaults).
fn optional_body<T: Default + serde::de::DeserializeOwned>(body: &Bytes) -> Result<T, AppError> {
    if body.iter().all(u8::is_ascii_whitespace) {
        Ok(T::default())
    } else {
        serde_json::from_slice(body).map_err(|e| AppError::bad_request(format!("Invalid request body: {e}")))
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct SearchRequest {
    /// Replaces the saved keywords before searching (optional).
    pub keywords: Option<Vec<String>>,
    /// Seconds to wait for fetching/saving to finish before answering
    /// (default 60, max 120). `0` returns immediately; poll the run.
    pub wait_seconds: Option<u64>,
}

/// `POST /api/v1/jobs/search` — start a search run.
///
/// Returns `200` with final counts when fetching and saving finished within
/// `wait_seconds`, otherwise `202` with the running state. AI analysis
/// continues in the background; poll `GET /api/v1/jobs/search/runs/{id}`.
pub async fn start_search(
    State(state): State<AppState>,
    user: CurrentUser,
    body: Bytes,
) -> Result<(StatusCode, Json<SearchRunView>), AppError> {
    let request: SearchRequest = optional_body(&body)?;

    if let Some(keywords) = request.keywords {
        let update = PreferencesUpdate { keywords: Some(keywords), ..Default::default() };
        search::validate_update(&update).map_err(AppError::bad_request)?;
        search::update_preferences(&state.db, user.id, update)
            .await
            .map_err(AppError::internal)?;
    }

    let (run_id, prefs) = match search::start_search(&state.db, user.id, "manual").await {
        Ok(started) => started,
        Err(StartError::AlreadyRunning(id)) => {
            let mut view = search::run_view(&state.db, id, Some(user.id))
                .await
                .map_err(AppError::internal)?
                .ok_or_else(|| AppError::conflict("A search is already running"))?;
            view.notice = Some("A search was already running; showing its progress.".into());
            return Ok((StatusCode::ACCEPTED, Json(view)));
        }
        Err(StartError::NoSources) => {
            return Err(AppError::bad_request(
                "No enabled job sources: enable a source in the search preferences and in Source Management.",
            ));
        }
        Err(StartError::Db(error)) => return Err(AppError::internal(error)),
    };

    // The search keeps running if the client disconnects or the wait ends.
    let handle = tokio::spawn(search::execute_search(state.db.clone(), run_id, prefs));
    let wait = wait_duration(request.wait_seconds);
    if !wait.is_zero() {
        let _ = tokio::time::timeout(wait, handle).await;
    }

    let view = search::run_view(&state.db, run_id, Some(user.id))
        .await
        .map_err(AppError::internal)?
        .ok_or_else(|| AppError::not_found("Search run not found"))?;
    let status = if view.status == "running" { StatusCode::ACCEPTED } else { StatusCode::OK };
    Ok((status, Json(view)))
}

#[derive(Debug, Deserialize)]
pub struct RunsQuery {
    pub limit: Option<i64>,
    /// Only runs of this search profile.
    pub profile_id: Option<Uuid>,
}

/// `GET /api/v1/jobs/search/runs` — recent search runs, newest first.
pub async fn list_runs(
    State(state): State<AppState>,
    user: CurrentUser,
    Query(query): Query<RunsQuery>,
) -> Result<Json<Vec<SearchRunView>>, AppError> {
    let runs = search::list_run_views_for(&state.db, user.id, query.limit.unwrap_or(20), query.profile_id)
        .await
        .map_err(AppError::internal)?;
    Ok(Json(runs))
}

// ---------------------------------------------------------------------------
// Search profiles
// ---------------------------------------------------------------------------

fn profile_error(error: ProfileError) -> AppError {
    match error {
        ProfileError::NotFound => AppError::not_found(error.to_string()),
        ProfileError::Invalid(_) | ProfileError::Start(StartError::NoSources) => AppError::bad_request(error.to_string()),
        ProfileError::Conflict(_) | ProfileError::Start(StartError::AlreadyRunning(_)) => {
            AppError::conflict(error.to_string())
        }
        ProfileError::Start(StartError::Db(e)) | ProfileError::Db(e) => AppError::internal(e),
    }
}

/// `GET /api/v1/jobs/search/profiles`
pub async fn list_profiles(State(state): State<AppState>, user: CurrentUser) -> Result<Json<Vec<SearchProfile>>, AppError> {
    Ok(Json(profiles::list(&state.db, user.id).await.map_err(AppError::internal)?))
}

/// `POST /api/v1/jobs/search/profiles`
pub async fn create_profile(
    State(state): State<AppState>,
    user: CurrentUser,
    Json(input): Json<ProfileInput>,
) -> Result<(StatusCode, Json<SearchProfile>), AppError> {
    let profile = profiles::create(&state.db, user.id, input).await.map_err(profile_error)?;
    Ok((StatusCode::CREATED, Json(profile)))
}

/// `GET /api/v1/jobs/search/profiles/{id}`
pub async fn get_profile(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<SearchProfile>, AppError> {
    Ok(Json(profiles::get(&state.db, user.id, id).await.map_err(profile_error)?))
}

/// `PUT /api/v1/jobs/search/profiles/{id}` — full replacement of the
/// editable fields (send the whole profile; omitted fields take defaults).
pub async fn update_profile(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(input): Json<ProfileInput>,
) -> Result<Json<SearchProfile>, AppError> {
    Ok(Json(profiles::update(&state.db, user.id, id, input).await.map_err(profile_error)?))
}

/// `DELETE /api/v1/jobs/search/profiles/{id}` — jobs and run history are kept.
pub async fn delete_profile(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, AppError> {
    profiles::delete(&state.db, user.id, id).await.map_err(profile_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/v1/jobs/search/profiles/{id}/duplicate`
pub async fn duplicate_profile(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<(StatusCode, Json<SearchProfile>), AppError> {
    let profile = profiles::duplicate(&state.db, user.id, id).await.map_err(profile_error)?;
    Ok((StatusCode::CREATED, Json(profile)))
}

/// `GET /api/v1/jobs/search/profiles/career-defaults` — values inferred from
/// the career profile (experience years, recent titles, career skills).
pub async fn career_defaults(State(state): State<AppState>, user: CurrentUser) -> Result<Json<CareerDefaults>, AppError> {
    Ok(Json(profiles::career_defaults(&state.db, user.id).await.map_err(AppError::internal)?))
}

#[derive(Debug, Default, Deserialize)]
pub struct RunProfileRequest {
    /// Same as `POST /jobs/search` (default 60, max 120, `0` = return now).
    pub wait_seconds: Option<u64>,
}

/// `POST /api/v1/jobs/search/profiles/{id}/run` — run a profile now.
/// Same response contract as `POST /api/v1/jobs/search` (`200` finished,
/// `202` still running; a search already running is returned with a notice).
pub async fn run_profile(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    body: Bytes,
) -> Result<(StatusCode, Json<SearchRunView>), AppError> {
    let request: RunProfileRequest = optional_body(&body)?;
    let (run_id, prefs, criteria) = match profiles::start_run(&state.db, user.id, id, "manual").await {
        Ok(started) => started,
        Err(ProfileError::Start(StartError::AlreadyRunning(running))) => {
            let mut view = search::run_view(&state.db, running, Some(user.id))
                .await
                .map_err(AppError::internal)?
                .ok_or_else(|| AppError::conflict("A search is already running"))?;
            view.notice = Some("Another search is already running; showing its progress. Try again when it finishes.".into());
            return Ok((StatusCode::ACCEPTED, Json(view)));
        }
        Err(error) => return Err(profile_error(error)),
    };

    let handle = tokio::spawn(search::execute_profile_search(state.db.clone(), run_id, prefs, criteria));
    let wait = wait_duration(request.wait_seconds);
    if !wait.is_zero() {
        let _ = tokio::time::timeout(wait, handle).await;
    }
    let view = search::run_view(&state.db, run_id, Some(user.id))
        .await
        .map_err(AppError::internal)?
        .ok_or_else(|| AppError::not_found("Search run not found"))?;
    let status = if view.status == "running" { StatusCode::ACCEPTED } else { StatusCode::OK };
    Ok((status, Json(view)))
}

/// `GET /api/v1/jobs/search/runs/latest`
pub async fn latest_run(State(state): State<AppState>, user: CurrentUser) -> Result<Json<SearchRunView>, AppError> {
    search::list_run_views(&state.db, user.id, 1)
        .await
        .map_err(AppError::internal)?
        .into_iter()
        .next()
        .map(Json)
        .ok_or_else(|| AppError::not_found("No searches have been run yet"))
}

/// `GET /api/v1/jobs/search/runs/{id}`
pub async fn get_run(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<SearchRunView>, AppError> {
    search::run_view(&state.db, id, Some(user.id))
        .await
        .map_err(AppError::internal)?
        .map(Json)
        .ok_or_else(|| AppError::not_found("Search run not found"))
}

/// `GET /api/v1/jobs/search/preferences`
pub async fn get_preferences(
    State(state): State<AppState>,
    user: CurrentUser,
) -> Result<Json<SearchPreferences>, AppError> {
    let prefs = search::load_preferences(&state.db, user.id)
        .await
        .map_err(AppError::internal)?;
    Ok(Json(prefs))
}

/// `PUT /api/v1/jobs/search/preferences` — partial update; omitted fields
/// keep their value.
pub async fn update_preferences(
    State(state): State<AppState>,
    user: CurrentUser,
    Json(update): Json<PreferencesUpdate>,
) -> Result<Json<SearchPreferences>, AppError> {
    search::validate_update(&update).map_err(AppError::bad_request)?;
    let prefs = search::update_preferences(&state.db, user.id, update)
        .await
        .map_err(AppError::internal)?;
    Ok(Json(prefs))
}

/// `GET /api/v1/ai/status` — Ollama reachability and configured model.
pub async fn ai_status() -> Json<ollama::OllamaStatus> {
    let config = ollama::config();
    if !crate::config::deployment::ai_execution_enabled() || crate::ai::policy::mode() == crate::ai::policy::Mode::RulesOnly {
        // ollama::status returns at once without contacting anything.
        return Json(ollama::status(None).await);
    }
    if crate::ai::workers_mode() {
        // Workers mode: the backend itself may have no Ollama; report
        // whether an eligible worker is online instead.
        let available = crate::ai::ai_available().await;
        let mut status = ollama::status(None).await;
        status.configured = config.is_some();
        status.model = config.map(|c| c.model);
        status.reachable = available;
        status.model_available = Some(available);
        status.error = (!available).then(|| "No AI worker is online; AI work waits in the queue.".to_string());
        return Json(status);
    }
    Json(ollama::status(config.as_ref()).await)
}
