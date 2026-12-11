//! Operations → Configuration API (Milestone 5.1, admin only).
//!
//! One view of every setting with its effective value, where it comes from
//! (ui | environment | default | unset), whether it can be edited here and
//! whether a change needs a restart. Secrets are never returned: only
//! "configured" or null. Editable keys are validated on the backend and
//! stored in `app_settings`; infrastructure keys stay in the environment.

use axum::{
    Json,
    extract::{Path, State},
};
use serde::{Deserialize, Serialize};

use crate::{
    ai::{self, Effective, Overview},
    api::system::{self, SystemInfo},
    auth::AdminUser,
    config::settings::{self, View},
    errors::app_error::AppError,
    jobs::discovery::{self, ProviderStatus},
    state::AppState,
};

#[derive(Debug, Serialize)]
pub struct ConfigResponse {
    pub settings: Vec<View>,
    /// Routing policy, preferred worker/model, pause, allowed workers
    /// (managed through `PUT /ai/settings`).
    pub ai: Effective,
    /// Workers with credential source (env | provisioned | revoked).
    pub workers: Overview,
    /// Adzuna / Jooble configuration status (no keys).
    pub providers: Vec<ProviderStatus>,
    pub system: SystemInfo,
}

/// `GET /api/v1/config`
pub async fn get_config(State(state): State<AppState>, admin: AdminUser) -> Result<Json<ConfigResponse>, AppError> {
    let db = |e: sqlx::Error| AppError::internal(e);
    let Json(system) = system::info(State(state.clone()), admin.0).await?;
    Ok(Json(ConfigResponse {
        settings: settings::view(),
        ai: ai::effective(&state.db).await.map_err(db)?,
        workers: ai::overview(&state.db).await.map_err(db)?,
        providers: discovery::provider_statuses(&state.db).await.map_err(db)?,
        system,
    }))
}

#[derive(Debug, Deserialize)]
pub struct SetRequest {
    /// New value, or null to remove the UI override (environment/default
    /// applies again).
    pub value: Option<String>,
}

/// `PUT /api/v1/config/{key}` — validated on the backend. Changes apply on
/// this instance immediately and on other instances within 30 seconds.
pub async fn set_setting(
    State(state): State<AppState>,
    admin: AdminUser,
    Path(key): Path<String>,
    Json(req): Json<SetRequest>,
) -> Result<Json<Vec<View>>, AppError> {
    let key = key.trim().to_ascii_uppercase();
    let def = settings::def(&key).ok_or_else(|| AppError::not_found("Unknown setting"))?;
    if !def.editable {
        return Err(AppError::bad_request(format!(
            "{key} is infrastructure configuration: set it in the backend environment and restart"
        )));
    }
    settings::set(&state.db, &key, req.value.as_deref(), admin.0.id).await.map_err(AppError::bad_request)?;
    // Values are not logged (some may be personal); only the key.
    tracing::info!(setting = %key, by = %admin.0.id, "Configuration changed");
    Ok(Json(settings::view()))
}
