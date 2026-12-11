//! Automated discovery (Milestone 3): twice-daily cycles over every enabled
//! search profile, using every live source.
//!
//! - Schedule: `DISCOVERY_TIMES` in IST (default "08:00,20:00"), checked by
//!   the existing profile scheduler loop (`profiles::spawn_scheduler`) — no
//!   second scheduler. Runs only while the backend runs.
//! - Missed slots: after a restart, the most recent missed slot runs once
//!   (`startup_catch_up`); older missed slots are not replayed.
//! - No overlap: one cycle at a time (DB unique index) and one search at a
//!   time (existing run lock); profile runs inside a cycle are sequential.
//! - Every profile run goes through the existing engine (normalization,
//!   dedup, source links, freshness, profile matches, analysis queue) with
//!   `show_all` criteria. Retries re-run only the sources that failed; dedup
//!   guarantees already collected jobs are not duplicated.

use chrono::{DateTime, Duration as ChronoDuration, FixedOffset, NaiveTime, TimeZone, Utc};
use serde::Serialize;
use serde_json::json;
use sqlx::{FromRow, PgPool};
use std::{collections::BTreeMap, sync::OnceLock, time::Duration};
use uuid::Uuid;

use super::{
    catalog,
    profiles::{self, ProfileError},
    search::{self, StartError},
    sources,
};

/// IST is UTC+05:30 all year (no daylight saving).
const IST_OFFSET_SECS: i32 = 5 * 3600 + 30 * 60;
const DEFAULT_TIMES: &str = "08:00,20:00";
/// How long a cycle waits for a manually started search to finish.
const LOCK_WAIT: Duration = Duration::from_secs(20 * 60);
const LOCK_POLL: Duration = Duration::from_secs(30);
/// A slot reached within this window after process start counts as a
/// regular run; older missed slots are reported as `startup_catch_up`.
const CATCH_UP_GRACE_MINUTES: i64 = 10;

static PROCESS_STARTED: OnceLock<DateTime<Utc>> = OnceLock::new();

pub fn ist() -> FixedOffset {
    FixedOffset::east_opt(IST_OFFSET_SECS).expect("valid IST offset")
}

/// `DISCOVERY_ENABLED` (default true).
pub fn enabled() -> bool {
    crate::config::settings::get_bool("DISCOVERY_ENABLED", true)
}

/// Daily slot times in IST from `DISCOVERY_TIMES` ("HH:MM,HH:MM"); invalid
/// entries are ignored, an empty result falls back to the default.
pub fn schedule_times() -> Vec<NaiveTime> {
    let raw = crate::config::settings::get("DISCOVERY_TIMES").unwrap_or_else(|| DEFAULT_TIMES.into());
    parse_times(&raw).unwrap_or_else(|| parse_times(DEFAULT_TIMES).unwrap_or_default())
}

pub fn parse_times(raw: &str) -> Option<Vec<NaiveTime>> {
    let mut times: Vec<NaiveTime> = raw
        .split(',')
        .filter_map(|t| NaiveTime::parse_from_str(t.trim(), "%H:%M").ok())
        .collect();
    times.sort();
    times.dedup();
    (!times.is_empty()).then_some(times)
}

/// Most recent slot at or before `now`.
pub fn latest_slot(now: DateTime<Utc>, times: &[NaiveTime]) -> Option<DateTime<Utc>> {
    let local = now.with_timezone(&ist());
    (0..=1)
        .flat_map(|days_back| {
            let date = local.date_naive() - ChronoDuration::days(days_back);
            times.iter().filter_map(move |t| ist().from_local_datetime(&date.and_time(*t)).single())
        })
        .map(|d| d.with_timezone(&Utc))
        .filter(|d| *d <= now)
        .max()
}

/// First slot strictly after `now`.
pub fn next_slot(now: DateTime<Utc>, times: &[NaiveTime]) -> Option<DateTime<Utc>> {
    let local = now.with_timezone(&ist());
    (0..=1)
        .flat_map(|days_ahead| {
            let date = local.date_naive() + ChronoDuration::days(days_ahead);
            times.iter().filter_map(move |t| ist().from_local_datetime(&date.and_time(*t)).single())
        })
        .map(|d| d.with_timezone(&Utc))
        .filter(|d| *d > now)
        .min()
}

/// Feed sources usable right now: integrated, configured (credentials
/// present when required) and not disabled.
pub async fn live_sources(pool: &PgPool) -> Result<Vec<String>, sqlx::Error> {
    let disabled = catalog::disabled(pool).await?;
    Ok(sources::FEED_SOURCES
        .iter()
        .filter(|id| sources::feed_ready(id) && !disabled.contains(**id))
        .map(|id| id.to_string())
        .collect())
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Cycle {
    pub id: Uuid,
    pub trigger: String,
    pub scheduled_for: Option<DateTime<Utc>>,
    pub status: String,
    pub started_at: DateTime<Utc>,
    pub completed_at: Option<DateTime<Utc>>,
    pub sources: Vec<String>,
    pub profiles_total: i32,
    pub profiles_completed: i32,
    pub run_ids: Vec<Uuid>,
    pub new_jobs: i32,
    pub updated_jobs: i32,
    pub failed_sources: Vec<String>,
    pub source_errors: serde_json::Value,
    pub error: Option<String>,
}

const CYCLE_COLUMNS: &str = "id, trigger, scheduled_for, status, started_at, completed_at, sources, profiles_total,
    profiles_completed, run_ids, new_jobs, updated_jobs, failed_sources, source_errors, error";

pub async fn list_cycles(pool: &PgPool, limit: i64) -> Result<Vec<Cycle>, sqlx::Error> {
    sqlx::query_as::<_, Cycle>(&format!(
        "SELECT {CYCLE_COLUMNS} FROM discovery_cycles ORDER BY started_at DESC LIMIT $1"
    ))
    .bind(limit.clamp(1, 100))
    .fetch_all(pool)
    .await
}

#[derive(Debug)]
pub enum CycleError {
    AlreadyRunning,
    NoSources,
    Db(sqlx::Error),
}

impl From<sqlx::Error> for CycleError {
    fn from(error: sqlx::Error) -> Self {
        CycleError::Db(error)
    }
}

/// Mark cycles left `running` by a stopped process as failed (called at
/// startup through the scheduler's first tick).
pub async fn recover_interrupted(pool: &PgPool) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE discovery_cycles SET status = 'failed', completed_at = NOW(),
                error = COALESCE(error, 'Interrupted: the backend stopped during discovery')
         WHERE status = 'running'",
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// Scheduler hook (every minute): start the cycle for the most recent slot
/// if no cycle covered it yet.
pub async fn tick(pool: &PgPool) -> Result<(), sqlx::Error> {
    let started = *PROCESS_STARTED.get_or_init(Utc::now);
    if !enabled() {
        return Ok(());
    }
    let now = Utc::now();
    let Some(slot) = latest_slot(now, &schedule_times()) else { return Ok(()) };
    let covered = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM discovery_cycles
                       WHERE scheduled_for >= $1 AND trigger IN ('scheduled', 'startup_catch_up'))",
    )
    .bind(slot)
    .fetch_one(pool)
    .await?;
    if covered {
        return Ok(());
    }
    let trigger = if slot < started - ChronoDuration::minutes(CATCH_UP_GRACE_MINUTES) { "startup_catch_up" } else { "scheduled" };
    match run_cycle(pool, trigger, Some(slot), None, None).await {
        Ok(cycle) => tracing::info!(id = %cycle.id, status = %cycle.status, new = cycle.new_jobs, "Discovery cycle finished"),
        Err(CycleError::AlreadyRunning) => {}
        Err(CycleError::NoSources) => tracing::warn!("Discovery skipped: no live job sources"),
        Err(CycleError::Db(error)) => return Err(error),
    }
    Ok(())
}

/// Sources that failed in the most recent finished cycle.
pub async fn last_failed_sources(pool: &PgPool) -> Result<Vec<String>, sqlx::Error> {
    Ok(sqlx::query_scalar::<_, Vec<String>>(
        "SELECT failed_sources FROM discovery_cycles WHERE status <> 'running' ORDER BY started_at DESC LIMIT 1",
    )
    .fetch_optional(pool)
    .await?
    .unwrap_or_default())
}

/// Run one discovery cycle to completion. `only_sources` restricts the
/// sources (retries); otherwise every live source is used.
pub async fn run_cycle(
    pool: &PgPool,
    trigger: &str,
    scheduled_for: Option<DateTime<Utc>>,
    only_sources: Option<Vec<String>>,
    only_user: Option<Uuid>,
) -> Result<Cycle, CycleError> {
    let mut sources_used = live_sources(pool).await?;
    if let Some(only) = &only_sources {
        sources_used.retain(|s| only.contains(s));
    }
    if sources_used.is_empty() {
        return Err(CycleError::NoSources);
    }
    // Every enabled profile of every enabled user (or of one user for a
    // manual "Discover now"). Each run is owned by the profile's user.
    let profile_ids: Vec<(Uuid, Uuid)> = sqlx::query_as::<_, (Uuid, Uuid)>(
        "SELECT p.id, p.user_id FROM job_search_profiles p JOIN users u ON u.id = p.user_id
         WHERE p.enabled AND u.enabled AND ($1::uuid IS NULL OR p.user_id = $1)
         ORDER BY p.user_id, LOWER(p.name)",
    )
    .bind(only_user)
    .fetch_all(pool)
    .await?;

    let inserted = sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO discovery_cycles (trigger, scheduled_for, sources, profiles_total, user_id)
         VALUES ($1, $2, $3, $4, $5) RETURNING id",
    )
    .bind(trigger)
    .bind(scheduled_for)
    .bind(&sources_used)
    .bind(profile_ids.len().max(1) as i32)
    .bind(only_user)
    .fetch_one(pool)
    .await;
    let cycle_id = match inserted {
        Ok(id) => id,
        Err(sqlx::Error::Database(e)) if e.code().as_deref() == Some("23505") => return Err(CycleError::AlreadyRunning),
        Err(e) => return Err(e.into()),
    };

    let mut run_ids: Vec<Uuid> = Vec::new();
    let mut errors: BTreeMap<String, String> = BTreeMap::new();
    let mut cycle_error: Option<String> = None;

    // Users with no enabled profile fall back to their quick-search
    // preferences (as before multi-user), each run owned by that user.
    let quick_users: Vec<Uuid> = sqlx::query_scalar::<_, Uuid>(
        "SELECT u.id FROM users u
         WHERE u.enabled AND ($1::uuid IS NULL OR u.id = $1)
           AND NOT EXISTS (SELECT 1 FROM job_search_profiles p WHERE p.user_id = u.id AND p.enabled)
         ORDER BY u.created_at",
    )
    .bind(only_user)
    .fetch_all(pool)
    .await?;
    for user in quick_users {
        match start_quick(pool, user, &sources_used).await {
            Ok(Some((run_id, prefs))) => {
                search::execute_search(pool.clone(), run_id, prefs).await;
                run_ids.push(run_id);
            }
            Ok(None) => {
                errors.insert(format!("quick:{user}"), "Another search kept running; quick search skipped".into());
            }
            Err(StartError::Db(e)) => cycle_error = Some(format!("Could not start a quick search: {e}")),
            Err(_) => cycle_error = Some("Could not start a quick search: no enabled sources".into()),
        }
        progress(pool, cycle_id, &run_ids).await?;
    }

    for (id, owner) in &profile_ids {
        match start_profile(pool, *owner, *id, &sources_used).await {
            Ok(Some((run_id, prefs, criteria))) => {
                search::execute_profile_search(pool.clone(), run_id, prefs, criteria).await;
                run_ids.push(run_id);
            }
            Ok(None) => {
                errors.insert(format!("profile:{id}"), "Another search kept running; profile skipped".into());
            }
            Err(ProfileError::Start(StartError::NoSources)) => {}
            Err(error) => {
                errors.insert(format!("profile:{id}"), error.to_string());
            }
        }
        progress(pool, cycle_id, &run_ids).await?;
    }

    // Aggregate run outcomes.
    let (mut new_jobs, mut updated_jobs) = (0i32, 0i32);
    for run_id in &run_ids {
        if let Some(view) = search::run_view(pool, *run_id, None).await? {
            new_jobs += view.inserted;
            updated_jobs += view.updated;
            for failure in view.sources_failed {
                errors.entry(failure.source).or_insert(failure.error);
            }
        }
    }
    let failed_sources: Vec<String> = errors.keys().filter(|k| !k.starts_with("profile:")).cloned().collect();
    let source_errors = json!(errors.iter().map(|(s, e)| json!({ "source": s, "error": e })).collect::<Vec<_>>());
    let status = if run_ids.is_empty() {
        "failed"
    } else if errors.is_empty() {
        "completed"
    } else {
        "partial"
    };
    let cycle = sqlx::query_as::<_, Cycle>(&format!(
        "UPDATE discovery_cycles SET status = $2, completed_at = NOW(), run_ids = $3, profiles_completed = $4,
                new_jobs = $5, updated_jobs = $6, failed_sources = $7, source_errors = $8, error = $9
         WHERE id = $1 RETURNING {CYCLE_COLUMNS}"
    ))
    .bind(cycle_id)
    .bind(status)
    .bind(&run_ids)
    .bind(run_ids.len() as i32)
    .bind(new_jobs)
    .bind(updated_jobs)
    .bind(&failed_sources)
    .bind(source_errors)
    .bind(cycle_error)
    .fetch_one(pool)
    .await?;
    Ok(cycle)
}

async fn progress(pool: &PgPool, cycle_id: Uuid, run_ids: &[Uuid]) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE discovery_cycles SET run_ids = $2, profiles_completed = $3 WHERE id = $1")
        .bind(cycle_id)
        .bind(run_ids)
        .bind(run_ids.len() as i32)
        .execute(pool)
        .await?;
    Ok(())
}

/// Discovery scope: every live source, India-wide unless the profile sets
/// locations (remote/worldwide jobs always pass the location filter), and
/// show-all matching.
fn discovery_scope(prefs: &mut search::SearchPreferences, sources_used: &[String]) {
    prefs.enabled_sources = sources_used.to_vec();
    // Every discovered job enters the analysis queue (Milestone 4).
    prefs.auto_analyze = true;
    if prefs.locations.is_empty() {
        prefs.locations = vec!["India".into()];
    }
}

/// Start a profile run, waiting while another search holds the lock.
/// `Ok(None)` = the lock was not released within [`LOCK_WAIT`].
async fn start_profile(
    pool: &PgPool,
    owner: Uuid,
    id: Uuid,
    sources_used: &[String],
) -> Result<Option<(Uuid, search::SearchPreferences, profiles::ProfileCriteria)>, ProfileError> {
    let deadline = tokio::time::Instant::now() + LOCK_WAIT;
    loop {
        let result = profiles::start_run_with(pool, owner, id, "discovery", |prefs, criteria| {
            discovery_scope(prefs, sources_used);
            criteria.show_all = true;
        })
        .await;
        match result {
            Ok(started) => return Ok(Some(started)),
            Err(ProfileError::Start(StartError::AlreadyRunning(_))) if tokio::time::Instant::now() < deadline => {
                tokio::time::sleep(LOCK_POLL).await;
            }
            Err(ProfileError::Start(StartError::AlreadyRunning(_))) => return Ok(None),
            Err(error) => return Err(error),
        }
    }
}

async fn start_quick(pool: &PgPool, user: Uuid, sources_used: &[String]) -> Result<Option<(Uuid, search::SearchPreferences)>, StartError> {
    let mut prefs = search::load_preferences(pool, user).await?;
    discovery_scope(&mut prefs, sources_used);
    let deadline = tokio::time::Instant::now() + LOCK_WAIT;
    loop {
        match search::begin_run(pool, user, "discovery", &prefs, None).await {
            Ok(run_id) => return Ok(Some((run_id, prefs))),
            Err(StartError::AlreadyRunning(_)) if tokio::time::Instant::now() < deadline => tokio::time::sleep(LOCK_POLL).await,
            Err(StartError::AlreadyRunning(_)) => return Ok(None),
            Err(error) => return Err(error),
        }
    }
}

/// Provider readiness for the status endpoint (no secrets, only variable names).
#[derive(Debug, Serialize)]
pub struct ProviderStatus {
    pub id: &'static str,
    pub name: &'static str,
    /// live (last sync succeeded) | configured (ready, never synced) |
    /// failing (last sync failed) | credentials_required | disabled
    pub status: &'static str,
    pub last_success_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    /// Environment variables to set in backend/.env (names only).
    pub required_env: &'static [&'static str],
}

pub async fn provider_statuses(pool: &PgPool) -> Result<Vec<ProviderStatus>, sqlx::Error> {
    let settings = catalog::all_settings(pool).await?;
    Ok(sources::FEED_SOURCES
        .iter()
        .map(|id| {
            let sync = settings.get(*id);
            let status = match sync {
                Some(s) if !s.enabled => "disabled",
                _ if !sources::feed_ready(id) => "credentials_required",
                Some(s) if s.consecutive_failures > 0 => "failing",
                Some(s) if s.last_success_at.is_some() => "live",
                _ => "configured",
            };
            ProviderStatus {
                id: *id,
                name: sources::source_name(id),
                status,
                last_success_at: sync.and_then(|s| s.last_success_at),
                last_error: sync.filter(|s| s.consecutive_failures > 0).and_then(|s| s.last_error.clone()),
                required_env: sources::feed_credentials(id),
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn slots_are_ist_twice_daily() {
        let times = parse_times("08:00, 20:00").unwrap();
        // 2026-12-11 10:00 IST = 04:30 UTC → latest 08:00 IST (02:30 UTC), next 20:00 IST (14:30 UTC).
        let now = at("2026-12-11T04:30:00Z");
        assert_eq!(latest_slot(now, &times), Some(at("2026-12-11T02:30:00Z")));
        assert_eq!(next_slot(now, &times), Some(at("2026-12-11T14:30:00Z")));
        // 2026-12-11 06:00 IST → latest is yesterday 20:00 IST.
        let early = at("2026-12-11T00:30:00Z");
        assert_eq!(latest_slot(early, &times), Some(at("2026-12-10T14:30:00Z")));
        assert_eq!(next_slot(early, &times), Some(at("2026-12-11T02:30:00Z")));
    }

    #[test]
    fn invalid_times_fall_back() {
        assert!(parse_times("25:00, nope").is_none());
        assert_eq!(parse_times("20:00,08:00,08:00").unwrap().len(), 2);
    }
}
