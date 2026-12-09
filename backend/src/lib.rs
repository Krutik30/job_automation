pub mod api;
pub mod config;
pub mod errors;
pub mod infrastructure;
pub mod jobs;
pub mod profile;
pub mod resume;
pub mod state;

use axum::{Router, routing::get};
use state::AppState;
use tower_http::trace::TraceLayer;

pub fn create_router(state: AppState) -> Router {
    Router::new()
        .route("/api/v1/health", get(api::health::health))
        .route("/api/v1/ready", get(api::health::ready))
        .route(
            "/api/v1/profile",
            get(api::profile::get_profile)
                .post(api::profile::create_profile)
                .put(api::profile::update_profile),
        )
        .route(
            "/api/v1/experiences",
            get(api::career::list_experiences).post(api::career::create_experience),
        )
        .route(
            "/api/v1/experiences/{id}",
            axum::routing::put(api::career::update_experience)
                .delete(api::career::delete_experience),
        )
        .route(
            "/api/v1/projects",
            get(api::career::list_projects).post(api::career::create_project),
        )
        .route(
            "/api/v1/projects/{id}",
            axum::routing::put(api::career::update_project)
                .delete(api::career::delete_project),
        )
        .route(
            "/api/v1/skills",
            get(api::career::list_skills).post(api::career::create_skill),
        )
        .route(
            "/api/v1/skills/{id}",
            axum::routing::put(api::career::update_skill)
                .delete(api::career::delete_skill),
        )
        .route(
            "/api/v1/education",
            get(api::career::list_education).post(api::career::create_education),
        )
        .route(
            "/api/v1/education/{id}",
            axum::routing::put(api::career::update_education)
                .delete(api::career::delete_education),
        )
        .route(
            "/api/v1/certifications",
            get(api::career::list_certifications).post(api::career::create_certification),
        )
        .route(
            "/api/v1/certifications/{id}",
            axum::routing::put(api::career::update_certification)
                .delete(api::career::delete_certification),
        )
        .route(
            "/api/v1/evidence",
            get(api::career::list_evidence).post(api::career::create_evidence),
        )
        .route(
            "/api/v1/evidence/{id}",
            axum::routing::put(api::career::update_evidence)
                .delete(api::career::delete_evidence),
        )
        // Job sources (public job board adapters).
        .route("/api/v1/sources", get(api::sources::list_sources))
        .route(
            "/api/v1/sources/preview",
            axum::routing::post(api::sources::preview_board),
        )
        .route("/api/v1/sources/catalog", get(api::sources::list_catalog))
        .route(
            "/api/v1/sources/{id}/settings",
            axum::routing::put(api::sources::update_source_settings),
        )
        // Job collection and intelligence.
        .route(
            "/api/v1/jobs",
            get(api::jobs::list_jobs).post(api::jobs::create_job),
        )
        .route(
            "/api/v1/jobs/extract",
            axum::routing::post(api::jobs::extract_job),
        )
        .route(
            "/api/v1/jobs/import",
            axum::routing::post(api::jobs::import_board),
        )
        // Job search engine (free public feeds + Ollama analysis).
        .route(
            "/api/v1/jobs/search",
            axum::routing::post(api::search::start_search),
        )
        .route("/api/v1/jobs/search/runs", get(api::search::list_runs))
        .route(
            "/api/v1/jobs/search/runs/latest",
            get(api::search::latest_run),
        )
        .route("/api/v1/jobs/search/runs/{id}", get(api::search::get_run))
        .route(
            "/api/v1/jobs/search/preferences",
            get(api::search::get_preferences).put(api::search::update_preferences),
        )
        // Search profiles (Milestone 1).
        .route(
            "/api/v1/jobs/search/profiles",
            get(api::search::list_profiles).post(api::search::create_profile),
        )
        .route(
            "/api/v1/jobs/search/profiles/career-defaults",
            get(api::search::career_defaults),
        )
        .route(
            "/api/v1/jobs/search/profiles/{id}",
            get(api::search::get_profile)
                .put(api::search::update_profile)
                .delete(api::search::delete_profile),
        )
        .route(
            "/api/v1/jobs/search/profiles/{id}/duplicate",
            axum::routing::post(api::search::duplicate_profile),
        )
        .route(
            "/api/v1/jobs/search/profiles/{id}/run",
            axum::routing::post(api::search::run_profile),
        )
        .route("/api/v1/ai/status", get(api::search::ai_status))
        // Resume Studio.
        .route(
            "/api/v1/resume/jd-analysis",
            axum::routing::post(api::resume::analyze_jd),
        )
        .route(
            "/api/v1/resume/versions",
            get(api::resume::list_versions).post(api::resume::generate_version),
        )
        .route(
            "/api/v1/resume/versions/{id}",
            get(api::resume::get_version).put(api::resume::save_version),
        )
        .route(
            "/api/v1/resume/versions/{id}/regenerate",
            axum::routing::post(api::resume::regenerate_section),
        )
        .route(
            "/api/v1/resume/versions/{id}/claims/{claim_id}/confirm",
            axum::routing::post(api::resume::confirm_claim),
        )
        .route(
            "/api/v1/resume/versions/{id}/approve",
            axum::routing::post(api::resume::approve_version),
        )
        .route(
            "/api/v1/resume/versions/{id}/duplicate",
            axum::routing::post(api::resume::duplicate_version),
        )
        .route(
            "/api/v1/resume/versions/{id}/export",
            get(api::resume::export_version),
        )
        .route(
            "/api/v1/resume/imports",
            get(api::resume::list_imports)
                .post(api::resume::create_import)
                .layer(axum::extract::DefaultBodyLimit::max(12 * 1024 * 1024)),
        )
        .route("/api/v1/resume/imports/{id}", get(api::resume::get_import))
        .route(
            "/api/v1/resume/imports/{id}/extract",
            axum::routing::post(api::resume::extract_import),
        )
        .route(
            "/api/v1/resume/imports/{id}/apply",
            axum::routing::post(api::resume::apply_import),
        )
        // Job intelligence (Milestone 2): queued analysis, freshness, workspace.
        .route(
            "/api/v1/jobs/analysis/retry-failed",
            axum::routing::post(api::jobs::retry_failed),
        )
        .route(
            "/api/v1/jobs/{id}/analyze",
            axum::routing::post(api::jobs::analyze_job),
        )
        .route(
            "/api/v1/jobs/{id}/analysis",
            get(api::jobs::get_analysis),
        )
        .route(
            "/api/v1/jobs/{id}/analysis/status",
            get(api::jobs::analysis_status),
        )
        .route(
            "/api/v1/jobs/{id}/lifecycle",
            axum::routing::put(api::jobs::update_lifecycle),
        )
        .route(
            "/api/v1/jobs/{id}/workspace",
            get(api::jobs::get_workspace),
        )
        .route(
            "/api/v1/jobs/{id}/events",
            get(api::jobs::list_events),
        )
        .route(
            "/api/v1/jobs/{id}",
            get(api::jobs::get_job)
                .put(api::jobs::update_job)
                .patch(api::jobs::patch_job)
                .delete(api::jobs::delete_job),
        )
        .with_state(state)
        .layer(TraceLayer::new_for_http())
}
