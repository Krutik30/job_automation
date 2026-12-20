pub mod ai;
pub mod api;
pub mod applications;
pub mod auth;
pub mod composition;
pub mod config;
pub mod errors;
pub mod infrastructure;
pub mod jobs;
pub mod library;
pub mod profile;
pub mod resume;
pub mod state;
pub mod storage;
pub mod vectors;

use axum::{Router, routing::get};
use state::AppState;
use tower_http::trace::TraceLayer;

pub fn create_router(state: AppState) -> Router {
    let auth_state = state.clone();
    Router::new()
        .route("/api/v1/health", get(api::health::health))
        .route("/api/v1/ready", get(api::health::ready))
        // Authentication and accounts (Milestone 5.1).
        .route("/api/v1/auth/setup-status", get(api::auth::setup_status))
        .route("/api/v1/auth/setup", axum::routing::post(api::auth::setup))
        .route("/api/v1/auth/login", axum::routing::post(api::auth::login))
        .route("/api/v1/auth/logout", axum::routing::post(api::auth::logout))
        .route("/api/v1/auth/logout-all", axum::routing::post(api::auth::logout_all))
        .route("/api/v1/auth/me", get(api::auth::me))
        .route("/api/v1/auth/password", axum::routing::post(api::auth::change_password))
        .route("/api/v1/auth/reset", axum::routing::post(api::auth::complete_reset))
        .route("/api/v1/auth/sessions", get(api::auth::sessions))
        .route("/api/v1/auth/sessions/{id}", axum::routing::delete(api::auth::revoke_session))
        .route(
            "/api/v1/account/ai",
            get(api::ai_gateway::get_account_ai).put(api::ai_gateway::update_account_ai),
        )
        .route(
            "/api/v1/account/settings",
            get(api::auth::get_settings).put(api::auth::update_settings),
        )
        // Admin: accounts only (never other users' data).
        .route(
            "/api/v1/admin/users",
            get(api::admin::list_users).post(api::admin::create_user),
        )
        .route("/api/v1/admin/users/{id}", axum::routing::put(api::admin::update_user))
        .route("/api/v1/admin/users/{id}/reset", axum::routing::post(api::admin::issue_reset))
        .route("/api/v1/admin/users/{id}/ai-limit", axum::routing::put(api::ai_gateway::set_user_limit))
        .route(
            "/api/v1/admin/users/{id}/revoke-sessions",
            axum::routing::post(api::admin::revoke_sessions),
        )
        // Operations → Configuration (admin).
        .route("/api/v1/config", get(api::config::get_config))
        .route("/api/v1/config/{key}", axum::routing::put(api::config::set_setting))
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
        // Career Library (Phase 1): contributions, tracks, tags, evidence
        // links and presentation variants over the existing profile records.
        .route("/api/v1/library", get(api::library::get_library))
        .route("/api/v1/library/contributions", axum::routing::post(api::library::create_contribution))
        .route(
            "/api/v1/library/contributions/{id}",
            axum::routing::put(api::library::update_contribution).delete(api::library::delete_contribution),
        )
        .route("/api/v1/library/contributions/{id}/variants", axum::routing::post(api::library::create_variant))
        .route("/api/v1/library/contributions/{id}/variants/draft", axum::routing::post(api::library::draft_variant))
        .route(
            "/api/v1/library/variants/{id}",
            axum::routing::put(api::library::update_variant).delete(api::library::delete_variant),
        )
        .route("/api/v1/library/variants/{id}/approve", axum::routing::post(api::library::approve_variant))
        .route("/api/v1/library/variants/{id}/reject", axum::routing::post(api::library::reject_variant))
        .route("/api/v1/library/tracks", axum::routing::post(api::library::create_track))
        .route(
            "/api/v1/library/tracks/{id}",
            axum::routing::put(api::library::update_track).delete(api::library::delete_track),
        )
        .route(
            "/api/v1/library/tracks/{id}/items/{asset_type}/{asset_id}",
            axum::routing::put(api::library::set_track_item).delete(api::library::remove_track_item),
        )
        .route("/api/v1/library/tags", axum::routing::post(api::library::create_tag))
        .route(
            "/api/v1/library/tags/{id}",
            axum::routing::put(api::library::update_tag).delete(api::library::delete_tag),
        )
        .route(
            "/api/v1/library/tags/{id}/links/{asset_type}/{asset_id}",
            axum::routing::put(api::library::link_tag).delete(api::library::unlink_tag),
        )
        .route(
            "/api/v1/library/evidence/{id}/links/{asset_type}/{asset_id}",
            axum::routing::put(api::library::link_evidence).delete(api::library::unlink_evidence),
        )
        // Resume Blueprints and job-specific career selections (Phase 2).
        .route(
            "/api/v1/blueprints",
            get(api::composition::list_blueprints).post(api::composition::create_blueprint),
        )
        .route(
            "/api/v1/blueprints/{id}",
            get(api::composition::get_blueprint)
                .put(api::composition::update_blueprint)
                .delete(api::composition::delete_blueprint),
        )
        .route("/api/v1/blueprints/{id}/duplicate", axum::routing::post(api::composition::duplicate_blueprint))
        .route(
            "/api/v1/jobs/{id}/selection",
            get(api::composition::get_selection).put(api::composition::save_selection),
        )
        .route("/api/v1/jobs/{id}/selection/analyze", axum::routing::post(api::composition::analyze_selection))
        .route("/api/v1/jobs/{id}/selection/restore", axum::routing::post(api::composition::restore_selection))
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
        // Automated discovery (Milestone 3).
        .route("/api/v1/discovery/status", get(api::discovery::status))
        .route("/api/v1/discovery/dashboard", get(api::discovery::dashboard))
        .route("/api/v1/discovery/cycles", get(api::discovery::cycles))
        .route("/api/v1/discovery/run", axum::routing::post(api::discovery::run_now))
        .route("/api/v1/discovery/retry", axum::routing::post(api::discovery::retry_failed))
        // India / Global, possible duplicates, Discovery Intelligence.
        .route("/api/v1/discovery/scopes", get(api::discovery_intel::scopes))
        .route("/api/v1/discovery/scopes/{scope}", axum::routing::put(api::discovery_intel::save_scope))
        .route("/api/v1/discovery/intelligence", get(api::discovery_intel::intelligence))
        .route("/api/v1/discovery/intelligence/admin", get(api::discovery_intel::intelligence_admin))
        .route("/api/v1/discovery/providers/searxng/health", axum::routing::post(api::discovery_intel::searxng_health))
        .route("/api/v1/jobs/duplicates", get(api::discovery_intel::list_duplicates))
        .route("/api/v1/jobs/duplicates/{id}", axum::routing::post(api::discovery_intel::decide_duplicate))
        // Job-to-application pipeline (Milestone 4).
        .route("/api/v1/applications", get(api::applications::list).post(api::applications::prepare))
        .route("/api/v1/applications/{id}", get(api::applications::package).put(api::applications::save))
        .route("/api/v1/applications/{id}/approve", axum::routing::post(api::applications::approve))
        .route("/api/v1/applications/{id}/open", axum::routing::post(api::applications::open_apply))
        .route("/api/v1/applications/{id}/submitted", axum::routing::post(api::applications::submitted))
        .route("/api/v1/applications/{id}/withdraw", axum::routing::post(api::applications::withdraw))
        // Distributed AI workers (Milestone 5). Worker routes use worker
        // credentials (never user sessions); /ai/* routes require an admin.
        .route("/api/v1/worker/heartbeat", axum::routing::post(api::workers::heartbeat))
        .route("/api/v1/worker/claim", axum::routing::post(api::workers::claim))
        .route("/api/v1/worker/tasks/{id}/result", axum::routing::post(api::workers::result))
        .route("/api/v1/worker/tasks/{id}/release", axum::routing::post(api::workers::release))
        .route("/api/v1/system", get(api::system::info))
        .route("/api/v1/system/vectors", get(api::semantic::status))
        .route("/api/v1/search/semantic", get(api::semantic::search))
        // Admin-only live diagnostics (System Configuration page).
        .route("/api/v1/system/diagnostics", get(api::system::diagnostics))
        .route("/api/v1/ai/overview", get(api::workers::overview))
        .route("/api/v1/ai/settings", axum::routing::put(api::workers::update_settings))
        // AI gateway (admin): online providers, task routes, usage.
        .route("/api/v1/ai/providers", get(api::ai_gateway::list_providers))
        .route("/api/v1/ai/providers/{id}", axum::routing::put(api::ai_gateway::update_provider))
        .route(
            "/api/v1/ai/providers/{id}/key",
            axum::routing::put(api::ai_gateway::set_key).delete(api::ai_gateway::delete_key),
        )
        .route("/api/v1/ai/providers/{id}/test", axum::routing::post(api::ai_gateway::test_provider))
        .route("/api/v1/ai/routes/{task}", axum::routing::put(api::ai_gateway::update_route))
        .route("/api/v1/ai/usage", get(api::ai_gateway::usage))
        .route("/api/v1/ai/workers", axum::routing::post(api::workers::provision))
        .route("/api/v1/ai/workers/{id}", axum::routing::put(api::workers::update_worker))
        .route("/api/v1/ai/workers/{id}/credentials", axum::routing::delete(api::workers::revoke))
        .route("/api/v1/ai/tasks/{id}/retry", axum::routing::post(api::workers::retry_task))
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
        // Resume Store (docs/architecture/RESUME_STORE.md).
        .route("/api/v1/resume/library", get(api::resume_library::list))
        .route("/api/v1/resume/library/{id}", get(api::resume_library::detail))
        .route("/api/v1/resume/library/{id}/label", axum::routing::put(api::resume_library::set_label))
        .route("/api/v1/resume/artifacts/{id}", get(api::resume_library::download))
        .route("/api/v1/resume/versions/{id}/artifacts", axum::routing::post(api::resume_library::create))
        .route("/api/v1/admin/resume-artifacts/integrity", get(api::resume_library::integrity))
        .route("/api/v1/admin/resume-artifacts/migrate", axum::routing::post(api::resume_library::migrate))
        .route("/api/v1/resume/artifacts/{id}/manifest", get(api::resume_library::manifest))
        .route(
            "/api/v1/resume/imports",
            get(api::resume::list_imports)
                .post(api::resume::create_import)
                .layer(axum::extract::DefaultBodyLimit::max(12 * 1024 * 1024)),
        )
        .route(
            "/api/v1/resume/imports/{id}",
            get(api::resume::get_import).delete(api::resume::delete_import),
        )
        .route(
            "/api/v1/resume/imports/{id}/file",
            get(api::resume::download_import_file).delete(api::resume::delete_import_file),
        )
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
        // Innermost first: auth → CORS (answers preflight) → tracing →
        // request id (outermost, so every log line carries it).
        .layer(axum::middleware::from_fn_with_state(auth_state, infrastructure::http::authenticate))
        .layer(axum::middleware::from_fn(infrastructure::http::cors))
        .layer(TraceLayer::new_for_http())
        .layer(axum::middleware::from_fn(infrastructure::http::request_id))
}
