use axum::{Json, extract::State};
use serde::Serialize;

use crate::{errors::app_error::AppError, state::AppState};

#[derive(Serialize)]
pub struct HealthResponse {
    pub status: &'static str,
    pub application: String,
    pub version: &'static str,
    /// DEPLOYMENT_NAME (e.g. "Oracle Cloud", "Local PC") — public label used
    /// by the frontend's backend switcher. Nothing sensitive.
    pub deployment: String,
}

#[derive(Serialize)]
pub struct ReadinessResponse {
    pub status: &'static str,
    pub database: &'static str,
    /// direct | workers
    pub ai_execution: &'static str,
    /// AI_EXECUTION_ENABLED (environment / deployment profile).
    pub ai_execution_enabled: bool,
    /// AI can run now. Informational: the app is ready without AI.
    pub ai_available: bool,
    pub workers_online: i64,
    /// This instance runs schedulers and analysis.
    pub leader: bool,
}

pub async fn health(State(state): State<AppState>) -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "healthy",
        application: state.config.app_name.clone(),
        version: env!("CARGO_PKG_VERSION"),
        deployment: crate::api::system::deployment_name(),
    })
}

pub async fn ready(State(state): State<AppState>) -> Result<Json<ReadinessResponse>, AppError> {
    sqlx::query("SELECT 1")
        .execute(&state.db)
        .await
        .map_err(AppError::unavailable)?;

    // AI never affects readiness (execution independence).
    let workers_online = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM ai_workers WHERE enabled AND last_heartbeat_at > NOW() - INTERVAL '45 seconds'",
    )
    .fetch_one(&state.db)
    .await
    .unwrap_or(0);
    Ok(Json(ReadinessResponse {
        status: "ready",
        database: "connected",
        ai_execution: if crate::ai::workers_mode() { "workers" } else { "direct" },
        ai_execution_enabled: crate::config::deployment::ai_execution_enabled(),
        ai_available: crate::ai::ai_available().await,
        workers_online,
        leader: crate::infrastructure::leader::is_leader(),
    }))
}
