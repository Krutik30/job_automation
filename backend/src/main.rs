use anyhow::Context;
use job_search_os_backend::{
    config::AppConfig,
    create_router,
    infrastructure::database::{create_pool, run_migrations},
    state::AppState,
};
use tokio::net::TcpListener;
use tracing_subscriber::{EnvFilter, layer::SubscriberExt, util::SubscriberInitExt};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();

    tracing_subscriber::registry()
        .with(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .with(tracing_subscriber::fmt::layer())
        .init();

    let config = AppConfig::from_env()?;

    // Deployment profile (docs/deployment/CLOUD_LIGHTWEIGHT.md): reported,
    // never enforced beyond its defaults.
    let profile = job_search_os_backend::config::deployment::view();
    tracing::info!(
        profile = profile.id.unwrap_or("unset"),
        ai_execution_enabled = profile.ai_execution_enabled,
        database_max_connections = profile.database_max_connections,
        discovery_max_concurrent_sources = profile.discovery_max_concurrent_sources,
        "Deployment profile"
    );
    for warning in job_search_os_backend::config::deployment::warnings(&|k| {
        std::env::var(k).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
    }) {
        tracing::warn!("{warning}");
    }

    let database_url = std::env::var("DATABASE_URL")
        .context("DATABASE_URL is missing from environment configuration")?;

    // The local development stack sets REQUIRE_LOCAL_DATABASE=true so a
    // copied production DATABASE_URL can never be written from it.
    if std::env::var("REQUIRE_LOCAL_DATABASE").is_ok_and(|v| v.trim().eq_ignore_ascii_case("true"))
        && !job_search_os_backend::infrastructure::database::is_local_url(&database_url)
    {
        anyhow::bail!(
            "REQUIRE_LOCAL_DATABASE=true but DATABASE_URL does not point at this machine or the local \
             compose database. Refusing to start so development never writes to production."
        );
    }

    // Connect to PostgreSQL.
    let db = create_pool(&database_url).await?;

    // Apply pending SQL migrations.
    run_migrations(&db).await?;

    // Runtime configuration overrides (Operations → Configuration) before
    // anything reads a setting (audit A-07).
    job_search_os_backend::config::settings::reload(&db).await.context("Failed to load configuration overrides")?;
    job_search_os_backend::config::settings::spawn_reload(db.clone());
    // AI gateway: online providers (keys decrypted in memory) and task routes.
    if let Err(error) = job_search_os_backend::ai::gateway::refresh(&db).await {
        tracing::warn!(%error, "AI gateway configuration could not be loaded; Ollama-only until the next refresh");
    }
    job_search_os_backend::ai::gateway::spawn_refresh(db.clone());

    job_search_os_backend::ai::init(db.clone());
    // Leader election (PostgreSQL advisory lock): only the leader runs the
    // schedulers, the analysis worker and startup recovery.
    job_search_os_backend::infrastructure::leader::start(db.clone()).await;

    // Searches/analyses left running by a previous process cannot resume.
    // Only the leader recovers, so a second instance never resets work
    // another instance is still doing.
    if job_search_os_backend::infrastructure::leader::is_leader() {
        job_search_os_backend::jobs::search::recover_interrupted(&db)
            .await
            .context("Failed to reset interrupted job searches")?;
        job_search_os_backend::jobs::discovery::recover_interrupted(&db)
            .await
            .context("Failed to reset interrupted discovery cycles")?;
        job_search_os_backend::resume::store::recover_interrupted(&db)
            .await
            .context("Failed to reset interrupted resume generations")?;
    } else {
        tracing::info!("Another instance is the leader: background work stays there");
    }
    if job_search_os_backend::ai::workers_mode() && profile.ai_execution_enabled {
        let env_workers = job_search_os_backend::ai::worker_creds().len() as i64;
        let provisioned = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM ai_workers WHERE secret_hash IS NOT NULL")
            .fetch_one(&db)
            .await
            .unwrap_or(0);
        tracing::info!(env_workers, provisioned, "AI_EXECUTION=workers: Ollama calls are executed by registered workers");
        if env_workers + provisioned == 0 {
            tracing::warn!("No AI worker credentials (AI_WORKERS or Operations → Configuration): AI work will wait");
        }
    }
    if job_search_os_backend::auth::needs_setup(&db).await.unwrap_or(false) {
        tracing::warn!("No user accounts yet: open the app and complete setup with SETUP_TOKEN (existing data is assigned to that administrator)");
    }
    match job_search_os_backend::jobs::ollama::config() {
        _ if !profile.ai_execution_enabled => {
            tracing::info!("AI_EXECUTION_ENABLED=false: no Ollama, worker or online AI calls; rules-only analysis")
        }
        Some(cfg) => tracing::info!(
            model = %cfg.model,
            base_url = %cfg.base_url,
            timeout_secs = cfg.timeout.as_secs(),
            num_ctx = cfg.num_ctx,
            num_predict = cfg.num_predict,
            "Ollama analysis enabled"
        ),
        None => tracing::warn!("OLLAMA_MODEL is not set: jobs get rules-based analysis only"),
    }

    // Analysis watchdog: runs queued/recovered analyses and fails stuck ones.
    job_search_os_backend::jobs::worker::spawn_watchdog(db.clone());

    // Vector indexing (idle unless EMBEDDING_EXECUTION enables it).
    job_search_os_backend::vectors::spawn_indexer(db.clone());

    // Scheduled search profiles (only while this process runs).
    job_search_os_backend::jobs::profiles::spawn_scheduler(db.clone());

    // Initialize shared application state.
    let state = AppState::new(config.clone(), db);

    // Create API router.
    let app = create_router(state);

    let address = format!("{}:{}", config.host, config.port);

    let listener = TcpListener::bind(&address)
        .await
        .context("Failed to bind application address")?;

    tracing::info!("Application listening at http://{}", address);

    // Peer addresses feed the rate limiter (audit A-04).
    axum::serve(listener, app.into_make_service_with_connect_info::<std::net::SocketAddr>())
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("HTTP server failed")?;

    Ok(())
}

/// Ctrl+C everywhere; SIGTERM on Unix (systemd stop/restart). In-flight
/// requests finish; leases of tasks held by workers expire and are re-queued
/// by the next leader; the advisory lock is released with the connection.
async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(error) = tokio::signal::ctrl_c().await {
            tracing::error!(%error, "Failed to listen for Ctrl+C");
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(error) => {
                tracing::error!(%error, "Failed to listen for SIGTERM");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    tracing::info!("Shutdown signal received");
}
