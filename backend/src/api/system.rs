//! `GET /api/v1/system` (authenticated): which backend, which database and
//! which AI workers this frontend is talking to. No credentials, hosts of
//! private services or secrets are returned.

use axum::{Json, extract::State};
use serde::Serialize;
use uuid::Uuid;

use crate::{auth::CurrentUser, errors::app_error::AppError, state::AppState};

/// `DEPLOYMENT_NAME` (e.g. "Oracle Cloud", "Local PC"); defaults from APP_ENV.
pub fn deployment_name() -> String {
    std::env::var("DEPLOYMENT_NAME")
        .ok()
        .map(|v| v.trim().chars().take(60).collect::<String>())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| {
            match std::env::var("APP_ENV").unwrap_or_default().trim().to_ascii_lowercase().as_str() {
                "production" => "Production".into(),
                _ => "Local development".into(),
            }
        })
}

/// "local" when DATABASE_URL points at this machine, otherwise "remote".
/// The URL itself (credentials, host) is never returned.
fn database_location() -> &'static str {
    let url = std::env::var("DATABASE_URL").unwrap_or_default();
    let host = url.split('@').nth(1).unwrap_or("").split(['/', ':', '?']).next().unwrap_or("");
    if matches!(host, "localhost" | "127.0.0.1" | "::1" | "[::1]") || host.is_empty() { "local" } else { "remote" }
}

#[derive(Debug, Serialize)]
pub struct DatabaseInfo {
    /// DATABASE_LABEL or a default ("Local PostgreSQL" / "PostgreSQL").
    pub label: String,
    pub name: String,
    /// Stable id of this database (system_meta): different backends show
    /// different ids — their data is separate and never merged.
    pub database_id: Option<Uuid>,
    /// local | remote (relative to the backend server)
    pub location: &'static str,
    pub latest_migration: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct WorkerSummary {
    pub id: String,
    pub kind: String,
    pub online: bool,
    pub enabled: bool,
    pub models: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct SystemInfo {
    pub deployment: String,
    pub environment: String,
    pub version: &'static str,
    pub database: DatabaseInfo,
    /// direct | workers
    pub ai_execution: &'static str,
    /// Routing policy for new AI tasks on THIS backend (independent of
    /// which backend the frontend selects).
    pub ai_policy: String,
    pub ai_available: bool,
    pub ollama_model: Option<String>,
    pub workers: Vec<WorkerSummary>,
}

pub async fn info(State(state): State<AppState>, _user: CurrentUser) -> Result<Json<SystemInfo>, AppError> {
    let db = |e: sqlx::Error| AppError::internal(e);
    let name = sqlx::query_scalar::<_, String>("SELECT current_database()")
        .fetch_one(&state.db)
        .await
        .map_err(db)?;
    let database_id = sqlx::query_scalar::<_, Uuid>("SELECT database_id FROM system_meta WHERE id = 1")
        .fetch_optional(&state.db)
        .await
        .map_err(db)?;
    let latest_migration = sqlx::query_scalar::<_, i64>("SELECT MAX(version) FROM _sqlx_migrations WHERE success")
        .fetch_optional(&state.db)
        .await
        .ok()
        .flatten();
    let rows = sqlx::query_as::<_, (String, String, bool, bool, Vec<String>)>(
        "SELECT id, kind, (enabled AND last_heartbeat_at > NOW() - INTERVAL '45 seconds') AS online, enabled, models
         FROM ai_workers ORDER BY kind, id",
    )
    .fetch_all(&state.db)
    .await
    .map_err(db)?;
    let policy = crate::ai::effective(&state.db).await.map_err(db)?.policy;
    let location = database_location();
    Ok(Json(SystemInfo {
        deployment: deployment_name(),
        environment: std::env::var("APP_ENV").unwrap_or_else(|_| "development".into()),
        version: env!("CARGO_PKG_VERSION"),
        database: DatabaseInfo {
            label: std::env::var("DATABASE_LABEL")
                .ok()
                .map(|v| v.trim().chars().take(60).collect::<String>())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| if location == "local" { "Local PostgreSQL".into() } else { "PostgreSQL".into() }),
            name,
            database_id,
            location,
            latest_migration,
        },
        ai_execution: if crate::ai::workers_mode() { "workers" } else { "direct" },
        ai_policy: policy,
        ai_available: crate::ai::ai_available().await,
        ollama_model: crate::jobs::ollama::config().map(|c| c.model),
        workers: rows
            .into_iter()
            .map(|(id, kind, online, enabled, models)| WorkerSummary { id, kind, online, enabled, models })
            .collect(),
    }))
}
