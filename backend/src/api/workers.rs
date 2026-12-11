//! Worker API (`/api/v1/worker/*`, worker credentials) and the operations
//! API (`/api/v1/ai/*`, admin session). Milestone 5 / 5.1.

use axum::{
    Json,
    extract::{FromRequestParts, Path, State},
    http::{StatusCode, request::Parts},
};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use uuid::Uuid;

use crate::{
    ai::{self, Claimed, Heartbeat, HeartbeatReply, Overview, SettingsUpdate, SubmitError, SubmitReply, TaskResult, WorkerCred},
    auth::AdminUser,
    errors::app_error::AppError,
    infrastructure::http,
    jobs::{intelligence, worker as analysis_worker},
    state::AppState,
};

/// Authenticated worker (`Authorization: Bearer <secret>` + `X-Worker-Id`).
/// Requests are rate limited per worker id (including failed attempts).
/// Credentials come from `AI_WORKERS` (env) or are provisioned in
/// Operations → Configuration (hash in `ai_workers.secret_hash`).
pub struct AuthWorker(pub WorkerCred);

impl FromRequestParts<AppState> for AuthWorker {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        let id = parts.headers.get("x-worker-id").and_then(|v| v.to_str().ok()).unwrap_or("").chars().take(64).collect::<String>();
        if !http::allow(&format!("worker:{id}"), 240, Duration::from_secs(60)) {
            return Err(AppError::rate_limited("Too many worker requests"));
        }
        let secret = http::bearer(&parts.headers).unwrap_or("");
        match ai::authenticate_any(&state.db, &id, secret).await.map_err(db)? {
            Some(cred) => Ok(AuthWorker(cred)),
            None => {
                tracing::warn!(worker = %id, "Rejected worker request with invalid credentials");
                Err(AppError::unauthorized("Invalid worker credentials"))
            }
        }
    }
}

fn db(e: sqlx::Error) -> AppError {
    AppError::internal(e)
}

fn workers_only() -> Result<(), AppError> {
    if ai::workers_mode() {
        Ok(())
    } else {
        Err(AppError::conflict("The backend runs AI directly (AI_EXECUTION=direct); workers are not used"))
    }
}

/// `POST /api/v1/worker/heartbeat` — register/refresh, report models,
/// extend leases of running tasks.
pub async fn heartbeat(State(state): State<AppState>, AuthWorker(cred): AuthWorker, Json(hb): Json<Heartbeat>) -> Result<Json<HeartbeatReply>, AppError> {
    Ok(Json(ai::heartbeat(&state.db, &cred, hb).await.map_err(db)?))
}

#[derive(Debug, Deserialize, Default)]
pub struct ClaimRequest {
    pub max: Option<i64>,
}

/// `POST /api/v1/worker/claim` — lease up to `max` tasks (default 1).
pub async fn claim(State(state): State<AppState>, AuthWorker(cred): AuthWorker, Json(req): Json<ClaimRequest>) -> Result<Json<Vec<Claimed>>, AppError> {
    workers_only()?;
    Ok(Json(ai::claim(&state.db, &cred, req.max.unwrap_or(1).clamp(1, 16)).await.map_err(db)?))
}

/// `POST /api/v1/worker/tasks/{id}/result` — idempotent result submission.
pub async fn result(
    State(state): State<AppState>,
    AuthWorker(cred): AuthWorker,
    Path(id): Path<Uuid>,
    Json(r): Json<TaskResult>,
) -> Result<Json<SubmitReply>, AppError> {
    match ai::submit(&state.db, &cred, id, r).await {
        Ok(reply) => Ok(Json(reply)),
        Err(SubmitError::Stale) => Err(AppError::conflict("This task's lease is no longer yours; the result was discarded")),
        Err(SubmitError::Db(e)) => Err(db(e)),
    }
}

#[derive(Debug, Deserialize)]
pub struct ReleaseRequest {
    pub lease_token: Uuid,
}

/// `POST /api/v1/worker/tasks/{id}/release` — hand a task back (shutdown).
pub async fn release(
    State(state): State<AppState>,
    AuthWorker(cred): AuthWorker,
    Path(id): Path<Uuid>,
    Json(r): Json<ReleaseRequest>,
) -> Result<StatusCode, AppError> {
    ai::release(&state.db, &cred, id, r.lease_token).await.map_err(db)?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Operations (app token)
// ---------------------------------------------------------------------------

/// `GET /api/v1/ai/overview` — workers, queue, history, settings (no secrets).
pub async fn overview(State(state): State<AppState>, _admin: AdminUser) -> Result<Json<Overview>, AppError> {
    Ok(Json(ai::overview(&state.db).await.map_err(db)?))
}

#[derive(Debug, Deserialize)]
pub struct WorkerUpdate {
    pub enabled: Option<bool>,
    pub max_concurrent: Option<i32>,
}

/// `PUT /api/v1/ai/workers/{id}` — enable/disable, concurrency.
pub async fn update_worker(State(state): State<AppState>, _admin: AdminUser, Path(id): Path<String>, Json(u): Json<WorkerUpdate>) -> Result<StatusCode, AppError> {
    if ai::update_worker(&state.db, &id, u.enabled, u.max_concurrent).await.map_err(db)? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(AppError::not_found("Worker not found (it appears after its first heartbeat)"))
    }
}

/// `PUT /api/v1/ai/settings` — pause/resume, default routing policy,
/// preferred worker/model (empty string clears an override).
pub async fn update_settings(State(state): State<AppState>, _admin: AdminUser, Json(u): Json<SettingsUpdate>) -> Result<Json<ai::Effective>, AppError> {
    Ok(Json(ai::update_settings(&state.db, u).await.map_err(AppError::bad_request)?))
}

/// `POST /api/v1/ai/tasks/{id}/retry` — re-queue the job analysis that
/// produced a failed task (model calls themselves are not replayed: their
/// caller has already moved on).
pub async fn retry_task(State(state): State<AppState>, _admin: AdminUser, Path(id): Path<Uuid>) -> Result<StatusCode, AppError> {
    let job = ai::task_job(&state.db, id)
        .await
        .map_err(db)?
        .ok_or_else(|| AppError::not_found("Task not found"))?
        .ok_or_else(|| AppError::bad_request("This task was not a job analysis; repeat the action that started it (e.g. regenerate the resume)"))?;
    intelligence::request_analysis(&state.db, job)
        .await
        .map_err(db)?
        .ok_or_else(|| AppError::not_found("The job no longer exists"))?;
    analysis_worker::spawn_analysis(state.db.clone(), None).await;
    Ok(StatusCode::ACCEPTED)
}

// ---------------------------------------------------------------------------
// Worker credential provisioning (Milestone 5.1, admin)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct ProvisionRequest {
    pub id: String,
    pub kind: String,
}

/// Returned once; the secret is never readable again.
#[derive(Debug, Serialize)]
pub struct ProvisionResponse {
    pub id: String,
    pub kind: String,
    pub secret: String,
    pub note: &'static str,
}

/// `POST /api/v1/ai/workers` — create a worker credential (or re-key an
/// existing provisioned worker). The secret is in this response only.
pub async fn provision(State(state): State<AppState>, admin: AdminUser, Json(req): Json<ProvisionRequest>) -> Result<(StatusCode, Json<ProvisionResponse>), AppError> {
    let id = req.id.trim().to_string();
    let kind = req.kind.trim().to_ascii_lowercase();
    let secret = ai::provision_worker(&state.db, &id, &kind).await.map_err(AppError::bad_request)?;
    tracing::info!(worker = %id, by = %admin.0.id, "Worker credential provisioned");
    Ok((
        StatusCode::CREATED,
        Json(ProvisionResponse {
            id,
            kind,
            secret,
            note: "Copy this secret into the worker's WORKER_SECRET now. It is not shown again.",
        }),
    ))
}

/// `DELETE /api/v1/ai/workers/{id}/credentials` — revoke a provisioned
/// credential (env-configured workers are managed in AI_WORKERS).
pub async fn revoke(State(state): State<AppState>, admin: AdminUser, Path(id): Path<String>) -> Result<StatusCode, AppError> {
    if ai::revoke_worker(&state.db, &id).await.map_err(db)? {
        tracing::info!(worker = %id, by = %admin.0.id, "Worker credential revoked");
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(AppError::not_found("No provisioned credential for this worker"))
    }
}
