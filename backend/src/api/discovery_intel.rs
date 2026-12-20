//! India / Global scope settings, possible duplicates and Discovery
//! Intelligence (docs/discovery/DISCOVERY_INTELLIGENCE.md).

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    auth::{AdminUser, CurrentUser},
    errors::app_error::AppError,
    jobs::{
        discovery_metrics::{self, AdminView, MetricsQuery, Overview},
        duplicates::{self, CandidateView, DecideError, Decision},
        scope::{self, ScopeSettings, SourceInfo},
        web::provider,
    },
    state::AppState,
};

#[derive(Debug, Serialize)]
pub struct ScopesView {
    pub scopes: &'static [&'static str],
    pub sources: Vec<SourceInfo>,
    pub settings: Vec<ScopeSettings>,
}

/// `GET /discovery/scopes` — sources per scope and your own choices.
pub async fn scopes(State(s): State<AppState>, user: CurrentUser) -> Result<Json<ScopesView>, AppError> {
    let settings = scope::settings(&s.db, user.id).await.map_err(AppError::internal)?;
    Ok(Json(ScopesView { scopes: scope::SCOPES, sources: scope::catalog(), settings }))
}

#[derive(Debug, Deserialize)]
pub struct ScopeInput {
    /// `null` = every source that serves the scope.
    pub enabled_sources: Option<Vec<String>>,
}

/// `PUT /discovery/scopes/{scope}` — your sources for India or Global.
pub async fn save_scope(State(s): State<AppState>, user: CurrentUser, Path(name): Path<String>, Json(b): Json<ScopeInput>) -> Result<Json<ScopesView>, AppError> {
    scope::save(&s.db, user.id, name.trim(), b.enabled_sources).await.map_err(AppError::bad_request)?;
    scopes(State(s), user).await
}

#[derive(Debug, Deserialize)]
pub struct DuplicatesQuery {
    pub status: Option<String>,
    pub limit: Option<i64>,
}

/// `GET /jobs/duplicates?status=pending` — possible duplicates to review.
pub async fn list_duplicates(State(s): State<AppState>, user: CurrentUser, Query(q): Query<DuplicatesQuery>) -> Result<Json<Vec<CandidateView>>, AppError> {
    duplicates::list(&s.db, user.id, q.status.as_deref().unwrap_or("pending"), q.limit.unwrap_or(50))
        .await
        .map(Json)
        .map_err(AppError::bad_request)
}

/// `POST /jobs/duplicates/{id}` — `{decision: confirm, keep}` | `{decision: dismiss}` | `{decision: reopen}`.
pub async fn decide_duplicate(State(s): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(d): Json<Decision>) -> Result<StatusCode, AppError> {
    duplicates::decide(&s.db, user.id, id, d).await.map_err(|e| match e {
        DecideError::NotFound => AppError::not_found("Suggestion not found"),
        DecideError::Invalid(m) => AppError::bad_request(m),
        DecideError::Db(e) => AppError::internal(e),
    })?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /discovery/intelligence` — your runs, sources and regions.
pub async fn intelligence(State(s): State<AppState>, user: CurrentUser, Query(q): Query<MetricsQuery>) -> Result<Json<Overview>, AppError> {
    discovery_metrics::overview(&s.db, user.id, &q).await.map(Json).map_err(AppError::bad_request)
}

/// `GET /discovery/intelligence/admin` — metered providers and the shared
/// registry (administrators; counts only, no secrets or private hosts).
pub async fn intelligence_admin(State(s): State<AppState>, _admin: AdminUser) -> Result<Json<AdminView>, AppError> {
    discovery_metrics::admin_view(&s.db).await.map(Json).map_err(AppError::internal)
}

#[derive(Debug, Serialize)]
pub struct HealthResult {
    pub ok: bool,
    pub results: Option<usize>,
    pub error: Option<String>,
}

/// `POST /discovery/providers/searxng/health` — one test query (admin, on
/// demand; counted against the SearXNG daily cap).
pub async fn searxng_health(State(s): State<AppState>, _admin: AdminUser) -> Json<HealthResult> {
    match provider::searxng_health(&s.db).await {
        Ok(n) => Json(HealthResult { ok: true, results: Some(n), error: None }),
        Err(e) => Json(HealthResult { ok: false, results: None, error: Some(e) }),
    }
}
