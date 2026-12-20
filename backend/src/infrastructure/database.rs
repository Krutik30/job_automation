use anyhow::{Context, Result};
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::time::Duration;

/// Pool size: `DATABASE_MAX_CONNECTIONS`, else the deployment profile's
/// default (10, or 5 on the cloud profiles). Idle connections close after
/// five minutes so a quiet small server does not hold PostgreSQL backends
/// (each one costs PostgreSQL memory).
pub async fn create_pool(database_url: &str) -> Result<PgPool> {
    let max = crate::config::deployment::current().database_max_connections;
    let pool = PgPoolOptions::new()
        .max_connections(max)
        .min_connections(0)
        .idle_timeout(Some(Duration::from_secs(300)))
        .acquire_timeout(Duration::from_secs(10))
        .connect(database_url)
        .await
        .context("Failed to connect to PostgreSQL")?;

    tracing::info!(max_connections = max, "Connected to PostgreSQL");

    Ok(pool)
}

pub async fn run_migrations(pool: &PgPool) -> Result<()> {
    sqlx::migrate!("./migrations")
        .run(pool)
        .await
        .context("Failed to execute database migrations")?;

    tracing::info!("Database migrations completed");

    Ok(())
}

/// Hosts accepted by `REQUIRE_LOCAL_DATABASE=true`: this machine, or the
/// database service of the local development compose stack.
const LOCAL_DB_HOSTS: &[&str] = &["localhost", "127.0.0.1", "::1", "[::1]", "postgres", "db"];

/// Host of a `postgres://user:pass@host:port/db?...` URL (no parsing of the
/// password beyond skipping it). Unix-socket URLs (`host=/path` or no host)
/// count as local.
pub fn is_local_url(url: &str) -> bool {
    let Some(rest) = url.split_once("://").map(|(_, r)| r) else { return false };
    let authority = rest.split(['/', '?']).next().unwrap_or("");
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = if host_port.starts_with('[') {
        host_port.split_once(']').map_or(host_port, |(h, _)| h).trim_start_matches('[')
    } else {
        host_port.split(':').next().unwrap_or("")
    };
    if host.is_empty() {
        // postgres:///db or ?host=/var/run/postgresql → local socket.
        return !rest.contains("host=") || rest.contains("host=/");
    }
    LOCAL_DB_HOSTS.contains(&host.to_ascii_lowercase().as_str())
}

#[cfg(test)]
mod tests {
    use super::is_local_url;

    #[test]
    fn recognises_local_databases() {
        assert!(is_local_url("postgres://jsos:pw@localhost:5432/jsos"));
        assert!(is_local_url("postgresql://jsos:p%40ss@127.0.0.1/jsos"));
        assert!(is_local_url("postgres://jsos:pw@postgres:5432/jsos"));
        assert!(is_local_url("postgres://jsos:pw@[::1]:5432/jsos"));
        assert!(is_local_url("postgres:///jsos"));
        assert!(!is_local_url("postgres://jsos:pw@10.0.0.5:5432/jsos"));
        assert!(!is_local_url("postgres://jsos:pw@db.example.com/jsos"));
        assert!(!is_local_url("postgres://jsos:pw@localhost.evil.com/jsos"));
        assert!(!is_local_url("postgres:///jsos?host=db.example.com"));
        assert!(!is_local_url("not a url"));
    }
}
