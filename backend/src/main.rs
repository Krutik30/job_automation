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

    let database_url = std::env::var("DATABASE_URL")
        .context("DATABASE_URL is missing from environment configuration")?;

    // Connect to PostgreSQL.
    let db = create_pool(&database_url).await?;

    // Apply pending SQL migrations.
    run_migrations(&db).await?;

    // Initialize shared application state.
    let state = AppState::new(config.clone(), db);

    // Create API router.
    let app = create_router(state);

    let address = format!("{}:{}", config.host, config.port);

    let listener = TcpListener::bind(&address)
        .await
        .context("Failed to bind application address")?;

    tracing::info!("Application listening at http://{}", address);

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("HTTP server failed")?;

    Ok(())
}

async fn shutdown_signal() {
    tokio::signal::ctrl_c()
        .await
        .expect("Failed to listen for shutdown signal");

    tracing::info!("Shutdown signal received");
}
