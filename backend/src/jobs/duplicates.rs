//! Possible duplicates (level 4, docs/discovery/DEDUPLICATION.md): listed
//! for the user's decision, never merged automatically.
//!
//! - confirm: the job you do not keep gets `duplicate_of` = the kept job.
//!   Both rows, their source links and history stay; the duplicate is only
//!   hidden from the default list. Reversible (`reopen`).
//! - dismiss: they are separate vacancies; the suggestion is closed.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

#[derive(Debug, Serialize, FromRow)]
pub struct JobBrief {
    pub id: Uuid,
    pub title: String,
    pub company: String,
    pub location: Option<String>,
    pub source: String,
    pub job_url: Option<String>,
    pub region: Option<String>,
    pub first_seen_at: Option<DateTime<Utc>>,
    pub description_preview: String,
    pub duplicate_of: Option<Uuid>,
    pub source_count: i64,
}

#[derive(Debug, Serialize)]
pub struct CandidateView {
    pub id: Uuid,
    pub score: f32,
    pub reasons: Vec<String>,
    pub status: String,
    pub rules_version: i16,
    pub created_at: DateTime<Utc>,
    pub decided_at: Option<DateTime<Utc>>,
    pub job: JobBrief,
    pub other: JobBrief,
}

#[derive(Debug, FromRow)]
struct CandidateRow {
    id: Uuid,
    job_id: Uuid,
    candidate_job_id: Uuid,
    score: f32,
    reasons: Vec<String>,
    status: String,
    rules_version: i16,
    created_at: DateTime<Utc>,
    decided_at: Option<DateTime<Utc>>,
}

const BRIEF: &str = "SELECT j.id, j.title, j.company, j.location, j.source, j.job_url, j.region, j.first_seen_at,
        LEFT(j.description, 280) AS description_preview, j.duplicate_of,
        (SELECT COUNT(*) FROM job_source_links l WHERE l.job_id = j.id) AS source_count
     FROM jobs j WHERE j.id = $1 AND j.user_id = $2";

async fn brief(pool: &PgPool, user: Uuid, id: Uuid) -> Result<Option<JobBrief>, sqlx::Error> {
    sqlx::query_as::<_, JobBrief>(BRIEF).bind(id).bind(user).fetch_optional(pool).await
}

pub async fn list(pool: &PgPool, user: Uuid, status: &str, limit: i64) -> Result<Vec<CandidateView>, String> {
    if !["pending", "confirmed", "dismissed", "all"].contains(&status) {
        return Err("status must be pending, confirmed, dismissed or all".into());
    }
    let rows = sqlx::query_as::<_, CandidateRow>(
        "SELECT id, job_id, candidate_job_id, score, reasons, status, rules_version, created_at, decided_at
         FROM job_duplicate_candidates WHERE user_id = $1 AND ($2 = 'all' OR status = $2)
         ORDER BY created_at DESC LIMIT $3",
    )
    .bind(user)
    .bind(status)
    .bind(limit.clamp(1, 200))
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        let (Some(job), Some(other)) = (
            brief(pool, user, r.job_id).await.map_err(|e| e.to_string())?,
            brief(pool, user, r.candidate_job_id).await.map_err(|e| e.to_string())?,
        ) else {
            continue;
        };
        out.push(CandidateView {
            id: r.id,
            score: r.score,
            reasons: r.reasons,
            status: r.status,
            rules_version: r.rules_version,
            created_at: r.created_at,
            decided_at: r.decided_at,
            job,
            other,
        });
    }
    Ok(out)
}

#[derive(Debug, Deserialize)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum Decision {
    /// Same vacancy: keep `keep` (one of the pair), hide the other.
    Confirm { keep: Uuid },
    /// Separate vacancies.
    Dismiss,
    /// Undo a decision.
    Reopen,
}

#[derive(Debug)]
pub enum DecideError {
    NotFound,
    Invalid(String),
    Db(sqlx::Error),
}

impl From<sqlx::Error> for DecideError {
    fn from(e: sqlx::Error) -> Self {
        DecideError::Db(e)
    }
}

async fn event(tx: &mut sqlx::PgConnection, job: Uuid, note: &str) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO job_events (job_id, event_type, note) VALUES ($1, 'duplicate_review', $2)")
        .bind(job)
        .bind(note)
        .execute(tx)
        .await?;
    Ok(())
}

pub async fn decide(pool: &PgPool, user: Uuid, id: Uuid, decision: Decision) -> Result<(), DecideError> {
    let mut tx = pool.begin().await?;
    let row = sqlx::query_as::<_, CandidateRow>(
        "SELECT id, job_id, candidate_job_id, score, reasons, status, rules_version, created_at, decided_at
         FROM job_duplicate_candidates WHERE id = $1 AND user_id = $2 FOR UPDATE",
    )
    .bind(id)
    .bind(user)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(DecideError::NotFound)?;
    let (a, b) = (row.job_id, row.candidate_job_id);
    match decision {
        Decision::Confirm { keep } => {
            if keep != a && keep != b {
                return Err(DecideError::Invalid("keep must be one of the two jobs".into()));
            }
            let hide = if keep == a { b } else { a };
            // Never chain or cycle: the kept job must not itself be hidden.
            let keep_hidden = sqlx::query_scalar::<_, Option<Uuid>>("SELECT duplicate_of FROM jobs WHERE id = $1 AND user_id = $2 FOR UPDATE")
                .bind(keep)
                .bind(user)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or(DecideError::NotFound)?;
            if keep_hidden.is_some() {
                return Err(DecideError::Invalid("The job to keep is already marked as a duplicate; keep the other one or reopen it first".into()));
            }
            sqlx::query("UPDATE jobs SET duplicate_of = $3, updated_at = NOW() WHERE id = $1 AND user_id = $2")
                .bind(hide)
                .bind(user)
                .bind(keep)
                .execute(&mut *tx)
                .await?;
            sqlx::query("UPDATE job_duplicate_candidates SET status = 'confirmed', decided_at = NOW() WHERE id = $1")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            event(&mut tx, hide, "You confirmed this is a duplicate; it is hidden from the list and its sources are kept").await?;
            event(&mut tx, keep, "Another listing was confirmed as a duplicate of this job").await?;
        }
        Decision::Dismiss => {
            sqlx::query("UPDATE job_duplicate_candidates SET status = 'dismissed', decided_at = NOW() WHERE id = $1")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            event(&mut tx, a, "You marked a possible duplicate as a separate vacancy").await?;
        }
        Decision::Reopen => {
            if row.status == "confirmed" {
                sqlx::query(
                    "UPDATE jobs SET duplicate_of = NULL, updated_at = NOW()
                     WHERE user_id = $1 AND ((id = $2 AND duplicate_of = $3) OR (id = $3 AND duplicate_of = $2))",
                )
                .bind(user)
                .bind(a)
                .bind(b)
                .execute(&mut *tx)
                .await?;
            }
            sqlx::query("UPDATE job_duplicate_candidates SET status = 'pending', decided_at = NULL WHERE id = $1")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            event(&mut tx, a, "A duplicate decision was undone").await?;
        }
    }
    tx.commit().await?;
    Ok(())
}
