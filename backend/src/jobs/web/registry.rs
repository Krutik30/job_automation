//! Company / ATS board registry (`discovery_targets`) and URL classification.
//!
//! Boards and career sites are **public** employer information, shared by
//! every user of this backend (no user id is stored). Which jobs a user sees
//! is still decided per user by their own search profile; discovered jobs are
//! saved per user like every other source.

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{FromRow, PgPool};

use crate::jobs::sources::{self, ParsedUrl};

/// What a URL found by search or crawling points to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UrlKind {
    /// A supported ATS board (or a posting on it): synced through the
    /// official public board API of that ATS.
    AtsBoard { source: &'static str, board: String },
    /// A job board / portal whose terms or robots policy bar automated
    /// collection (see `docs/discovery/SOURCE_COVERAGE.md`). Never fetched.
    Restricted { host: String },
    /// Probably a single job posting on an employer (or unsupported-ATS)
    /// site: fetched once, robots permitting, and parsed (JSON-LD first).
    JobPage { host: String },
    /// An employer careers page: registered for periodic crawling.
    CareerPage { host: String },
    /// Anything else (news, blogs, profiles…): ignored.
    Other,
}

/// Hosts never fetched automatically. Their postings can still be added with
/// "Import from a job URL" (one user-initiated fetch) or manually.
/// Evidence: docs/discovery/indian-sources.md and docs/discovery/SOURCE_COVERAGE.md.
const RESTRICTED_HOSTS: &[&str] = &[
    "linkedin.com", "naukri.com", "indeed.com", "indeed.co.in", "glassdoor.com", "glassdoor.co.in",
    "foundit.in", "monster.com", "monsterindia.com", "timesjobs.com", "shine.com", "iimjobs.com",
    "hirist.com", "hirist.tech", "instahyre.com", "cutshort.io", "wellfound.com", "angel.co",
    "internshala.com", "freshersworld.com", "apna.co", "workindia.in", "careerjet.co.in", "careerjet.com",
    "ziprecruiter.com", "simplyhired.com", "simplyhired.co.in", "careerbuilder.com", "jooble.org",
    "adzuna.in", "adzuna.com", "remotive.com", "jobicy.com", "remoteok.com", "google.com",
    "facebook.com", "x.com", "twitter.com", "reddit.com", "quora.com", "youtube.com",
];

fn host_matches(host: &str, domain: &str) -> bool {
    host == domain || host.ends_with(&format!(".{domain}"))
}

pub fn is_restricted(host: &str) -> bool {
    let host = host.trim_start_matches("www.");
    RESTRICTED_HOSTS.iter().any(|d| host_matches(host, d))
        // Country variants such as in.indeed.com / glassdoor.co.uk.
        || ["indeed.", "glassdoor.", "linkedin.", "naukri."].iter().any(|p| host.contains(p))
}

const JOB_PATH_HINTS: &[&str] = &[
    "/job/", "/jobs/", "/job-", "/careers/", "/career/", "/position", "/opening", "/vacanc", "/requisition",
    "/role/", "/roles/", "/apply/", "jobid=", "job_id=", "gh_jid=", "/o/",
];
const CAREER_ROOT_HINTS: &[&str] = &["/careers", "/career", "/jobs", "/join-us", "/joinus", "/work-with-us", "/open-positions"];

/// Classify a URL. Board detection reuses each adapter's own
/// `board_from_url`, so new adapters are picked up automatically.
pub fn classify(url: &str) -> UrlKind {
    let Some(parsed) = sources::parse_http_url(url) else { return UrlKind::Other };
    let host = parsed.host.trim_start_matches("www.").to_string();
    if is_restricted(&host) {
        return UrlKind::Restricted { host };
    }
    if let Some((source, board)) = ats_board(&parsed) {
        return UrlKind::AtsBoard { source, board };
    }
    let lower = url.to_ascii_lowercase();
    let path_and_query = lower.split_once(&host).map(|(_, rest)| rest.to_string()).unwrap_or_default();
    let segments = parsed.segments.len();
    if JOB_PATH_HINTS.iter().any(|h| path_and_query.contains(h)) && segments >= 2 {
        return UrlKind::JobPage { host };
    }
    if CAREER_ROOT_HINTS.iter().any(|h| path_and_query.starts_with(h)) || host.starts_with("careers.") || host.starts_with("jobs.") {
        return UrlKind::CareerPage { host };
    }
    UrlKind::Other
}

fn ats_board(parsed: &ParsedUrl) -> Option<(&'static str, String)> {
    sources::registry()
        .iter()
        .find_map(|a| a.board_from_url(parsed).filter(|b| sources::valid_slug(b)).map(|b| (a.id(), b)))
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Target {
    pub id: uuid::Uuid,
    /// ats_board | career_site
    pub kind: String,
    pub source: String,
    pub identifier: String,
    pub url: Option<String>,
    pub company_name: Option<String>,
    pub discovered_via: String,
    pub status: String,
    pub discovered_at: DateTime<Utc>,
    pub last_attempt_at: Option<DateTime<Utc>>,
    pub last_success_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    pub consecutive_failures: i32,
    pub jobs_last_seen: i32,
}

const TARGET_COLUMNS: &str = "id, kind, source, identifier, url, company_name, discovered_via, status, discovered_at,
    last_attempt_at, last_success_at, last_error, consecutive_failures, jobs_last_seen";

/// Register a board/site; returns true when it is new.
pub async fn register(
    pool: &PgPool,
    kind: &str,
    source: &str,
    identifier: &str,
    url: Option<&str>,
    discovered_via: &str,
) -> Result<bool, sqlx::Error> {
    // SmartRecruiters company identifiers keep their case (they are used as
    // written in public URLs); every other identifier is case-insensitive.
    let identifier = if source == crate::jobs::sources::smartrecruiters::ID {
        identifier.trim().to_string()
    } else {
        identifier.trim().to_ascii_lowercase()
    };
    if identifier.is_empty() || identifier.len() > 255 {
        return Ok(false);
    }
    let inserted = sqlx::query(
        "INSERT INTO discovery_targets (kind, source, identifier, url, discovered_via)
         VALUES ($1, $2, $3, $4, $5) ON CONFLICT (source, identifier) DO NOTHING",
    )
    .bind(kind)
    .bind(source)
    .bind(&identifier)
    .bind(url.map(|u| u.chars().take(2048).collect::<String>()))
    .bind(discovered_via)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(inserted > 0)
}

/// Targets to sync in one of `user`'s runs: the ones named first (just
/// discovered), then those this user has not synced for 6 hours, never
/// synced first. The registry is shared, but each user's jobs come from
/// their own syncs, so every user benefits from every discovered board.
/// Failing targets back off globally (retry after `consecutive_failures`
/// days, at most a week); blocked/disabled ones are skipped.
pub async fn due(
    pool: &PgPool,
    user: uuid::Uuid,
    kind: &str,
    first: &[(String, String)],
    limit: i64,
) -> Result<Vec<Target>, sqlx::Error> {
    if limit <= 0 {
        return Ok(Vec::new());
    }
    let (sources_first, ids_first): (Vec<String>, Vec<String>) = first.iter().cloned().unzip();
    let columns = TARGET_COLUMNS.split(',').map(|c| format!("t.{}", c.trim())).collect::<Vec<_>>().join(", ");
    sqlx::query_as::<_, Target>(&format!(
        "SELECT {columns} FROM discovery_targets t
         LEFT JOIN discovery_target_syncs s ON s.target_id = t.id AND s.user_id = $5
         WHERE t.kind = $1 AND t.status IN ('active', 'empty', 'failing')
           AND (t.consecutive_failures = 0 OR t.last_attempt_at IS NULL
                OR t.last_attempt_at < NOW() - make_interval(days => LEAST(t.consecutive_failures, 7)))
           AND (s.last_synced_at IS NULL OR s.last_synced_at < NOW() - INTERVAL '6 hours')
         ORDER BY (t.source, t.identifier) IN (SELECT * FROM UNNEST($2::text[], $3::text[])) DESC,
                  s.last_synced_at NULLS FIRST, t.status = 'active' DESC, t.discovered_at DESC
         LIMIT $4"
    ))
    .bind(kind)
    .bind(&sources_first)
    .bind(&ids_first)
    .bind(limit)
    .bind(user)
    .fetch_all(pool)
    .await
}

/// Remember that `user`'s run synced this target.
pub async fn mark_synced(pool: &PgPool, user: uuid::Uuid, target: uuid::Uuid) {
    let _ = sqlx::query(
        "INSERT INTO discovery_target_syncs (user_id, target_id, last_synced_at) VALUES ($1, $2, NOW())
         ON CONFLICT (user_id, target_id) DO UPDATE SET last_synced_at = NOW()",
    )
    .bind(user)
    .bind(target)
    .execute(pool)
    .await;
}

/// Record a sync attempt.
pub async fn record(pool: &PgPool, id: uuid::Uuid, outcome: Result<(usize, Option<&str>), &str>, blocked: bool) {
    let result = match outcome {
        Ok((jobs, company)) => {
            sqlx::query(
                "UPDATE discovery_targets SET last_attempt_at = NOW(), last_success_at = NOW(), last_error = NULL,
                        consecutive_failures = 0, jobs_last_seen = $2,
                        status = CASE WHEN $2 = 0 THEN 'empty' ELSE 'active' END,
                        company_name = COALESCE($3, company_name)
                 WHERE id = $1",
            )
            .bind(id)
            .bind(jobs as i32)
            .bind(company)
            .execute(pool)
            .await
        }
        Err(error) => {
            sqlx::query(
                "UPDATE discovery_targets SET last_attempt_at = NOW(), last_error = $2,
                        consecutive_failures = consecutive_failures + 1,
                        status = CASE WHEN $3 THEN 'blocked'
                                      WHEN consecutive_failures + 1 >= 5 THEN 'failing' ELSE status END
                 WHERE id = $1",
            )
            .bind(id)
            .bind(error.chars().take(500).collect::<String>())
            .bind(blocked)
            .execute(pool)
            .await
        }
    };
    if let Err(error) = result {
        tracing::warn!(%error, "Could not record a discovery target sync");
    }
}

#[derive(Debug, Serialize, FromRow)]
pub struct RegistrySummary {
    pub kind: String,
    pub source: String,
    pub total: i64,
    pub active: i64,
    pub empty: i64,
    pub failing: i64,
    pub blocked: i64,
    pub discovered_24h: i64,
    pub last_success_at: Option<DateTime<Utc>>,
}

pub async fn summary(pool: &PgPool) -> Result<Vec<RegistrySummary>, sqlx::Error> {
    sqlx::query_as::<_, RegistrySummary>(
        "SELECT kind, source, COUNT(*) AS total,
                COUNT(*) FILTER (WHERE status = 'active') AS active,
                COUNT(*) FILTER (WHERE status = 'empty') AS empty,
                COUNT(*) FILTER (WHERE status = 'failing') AS failing,
                COUNT(*) FILTER (WHERE status = 'blocked') AS blocked,
                COUNT(*) FILTER (WHERE discovered_at > NOW() - INTERVAL '24 hours') AS discovered_24h,
                MAX(last_success_at) AS last_success_at
         FROM discovery_targets GROUP BY kind, source ORDER BY kind, source",
    )
    .fetch_all(pool)
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_discovered_urls() {
        assert_eq!(
            classify("https://boards.greenhouse.io/acme/jobs/123"),
            UrlKind::AtsBoard { source: "greenhouse", board: "acme".into() }
        );
        assert!(matches!(classify("https://jobs.lever.co/acme/abc-123"), UrlKind::AtsBoard { source: "lever", .. }));
        assert!(matches!(classify("https://in.linkedin.com/jobs/view/123"), UrlKind::Restricted { .. }));
        assert!(matches!(classify("https://www.naukri.com/job-listings-rust-123"), UrlKind::Restricted { .. }));
        assert!(matches!(classify("https://in.indeed.com/viewjob?jk=1"), UrlKind::Restricted { .. }));
        assert!(matches!(classify("https://example.com/careers/jobs/rust-engineer-42"), UrlKind::JobPage { .. }));
        assert!(matches!(classify("https://example.com/careers"), UrlKind::CareerPage { .. }));
        assert!(matches!(classify("https://careers.example.com/"), UrlKind::CareerPage { .. }));
        assert_eq!(classify("https://example.com/blog/hiring-tips"), UrlKind::Other);
    }
}
