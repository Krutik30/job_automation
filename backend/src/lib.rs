pub mod api;
pub mod config;
pub mod errors;
pub mod infrastructure;
pub mod jobs;
pub mod profile;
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
        .route(
            "/api/v1/jobs/{id}/analyze",
            axum::routing::post(api::jobs::analyze_job),
        )
        .route(
            "/api/v1/jobs/{id}/analysis",
            get(api::jobs::get_analysis),
        )
        .route(
            "/api/v1/jobs/{id}/events",
            get(api::jobs::list_events),
        )
        .route(
            "/api/v1/jobs/{id}",
            get(api::jobs::get_job)
                .put(api::jobs::update_job)
                .delete(api::jobs::delete_job),
        )
        .with_state(state)
        .layer(TraceLayer::new_for_http())
}
