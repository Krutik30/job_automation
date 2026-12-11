//! Single-instance protection for background work (Milestone 5).
//!
//! Several backend instances may share the production database. Only the
//! instance holding a PostgreSQL session advisory lock runs the scheduler
//! (discovery cycles, scheduled profiles) and the analysis watchdog/worker.
//! The lock lives on one dedicated connection: if the process dies or the
//! connection drops, PostgreSQL releases it and another instance takes
//! over within one check interval. API requests are served by every instance.

use sqlx::{Connection, PgConnection, PgPool};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

/// Arbitrary constant key for `pg_try_advisory_lock`.
const LOCK_KEY: i64 = 0x4a53_4f53_4c45_4144; // "JSOSLEAD"
const CHECK_EVERY: Duration = Duration::from_secs(15);

static LEADER: AtomicBool = AtomicBool::new(false);

/// True while this process holds the leader lock.
pub fn is_leader() -> bool {
    LEADER.load(Ordering::SeqCst)
}

/// Keep trying to become (and stay) the leader. Returns immediately; the
/// first attempt happens before it returns so a single instance is leader
/// right after startup.
pub async fn start(pool: PgPool) {
    let mut conn = try_acquire(&pool).await;
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(CHECK_EVERY).await;
            conn = match conn.take() {
                // Still alive? A failed ping means the session (and lock) is gone.
                Some(mut c) => match c.ping().await {
                    Ok(()) => Some(c),
                    Err(error) => {
                        tracing::warn!(%error, "Lost the leader connection; background work paused on this instance");
                        LEADER.store(false, Ordering::SeqCst);
                        None
                    }
                },
                None => try_acquire(&pool).await,
            };
        }
    });
}

async fn try_acquire(pool: &PgPool) -> Option<PgConnection> {
    let mut conn = match pool.acquire().await {
        Ok(c) => c.detach(),
        Err(error) => {
            tracing::warn!(%error, "Could not get a connection for the leader lock");
            return None;
        }
    };
    match sqlx::query_scalar::<_, bool>("SELECT pg_try_advisory_lock($1)").bind(LOCK_KEY).fetch_one(&mut conn).await {
        Ok(true) => {
            if !LEADER.swap(true, Ordering::SeqCst) {
                tracing::info!("This instance is the leader: running schedulers and analysis");
            }
            Some(conn)
        }
        Ok(false) => {
            LEADER.store(false, Ordering::SeqCst);
            None
        }
        Err(error) => {
            tracing::warn!(%error, "Leader lock query failed");
            None
        }
    }
}
