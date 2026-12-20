//! Resume version persistence (`resume_versions`).
//!
//! - Every generation creates a new row (version numbers are per job), so a
//!   resume for one job never overwrites another job's resume.
//! - Drafts are editable; edits are re-validated here — the client cannot
//!   change facts (titles, employers, dates…) or claim statuses.
//! - Approved versions are read-only. Approving a version supersedes the
//!   previously approved version for the same job (explicit user action).

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::{FromRow, PgPool};
use std::fmt;
use uuid::Uuid;

use super::{
    Claim, ClaimStatus, Coverage, Decision, EvidenceLink, InfoRequest, ResumeContent,
    generate::{self, Section},
    jd::JdProfile,
    profile::{self, MasterProfile},
    story::CareerStory,
    validate::{self, Scope, Validator},
};
use crate::composition::{self, Composition, readiness::{self, Readiness}};
use crate::jobs::{Job, ollama, text::truncate};

/// Input limits for client-edited resume content.
pub const MAX_CLAIM_CHARS: usize = 600;
pub const MAX_BULLETS_PER_ENTRY: usize = 30;
pub const MAX_SUMMARY_SENTENCES: usize = 12;
pub const MAX_NOTE_CHARS: usize = 2_000;

#[derive(Debug)]
pub enum StoreError {
    NotFound(&'static str),
    NoProfile,
    ReadOnly,
    Busy,
    Blocked(Vec<String>),
    Ollama(String),
    Invalid(String),
    /// The request conflicts with the current state (e.g. a generation for
    /// this job is already running).
    Conflict(String),
    Db(sqlx::Error),
}

impl From<sqlx::Error> for StoreError {
    fn from(e: sqlx::Error) -> Self {
        StoreError::Db(e)
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::NotFound(what) => write!(f, "{what} not found"),
            StoreError::NoProfile => f.write_str(
                "Your career profile is empty. Add work experience, projects or skills under My Profile first.",
            ),
            StoreError::ReadOnly => f.write_str(
                "This version is approved and read-only. Create an editable copy to make changes.",
            ),
            StoreError::Busy => f.write_str("This version is still being generated."),
            StoreError::Blocked(reasons) => write!(f, "Resolve these before approving: {}", reasons.join("; ")),
            StoreError::Ollama(m) | StoreError::Invalid(m) | StoreError::Conflict(m) => f.write_str(m),
            StoreError::Db(e) => write!(f, "Database error: {e}"),
        }
    }
}

#[derive(Debug, Clone, FromRow)]
struct VersionRow {
    id: Uuid,
    job_id: Option<Uuid>,
    job_title: String,
    job_company: String,
    version_number: i32,
    parent_version_id: Option<Uuid>,
    source_import_id: Option<Uuid>,
    profile_hash: Option<String>,
    jd_analysis: Option<Value>,
    story: Option<Value>,
    content: Option<Value>,
    coverage: Option<Value>,
    questions: Value,
    warnings: Vec<String>,
    model: Option<String>,
    status: String,
    progress: Option<String>,
    error: Option<String>,
    approved_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    selection_id: Option<Uuid>,
    selection_revision: Option<i32>,
    blueprint_id: Option<Uuid>,
    selection_snapshot: Option<Value>,
}

const VERSION_COLUMNS: &str = "id, job_id, job_title, job_company, version_number, parent_version_id, \
     source_import_id, profile_hash, jd_analysis, story, content, coverage, questions, warnings, model, \
     status, progress, error, approved_at, created_at, updated_at, selection_id, selection_revision, \
     blueprint_id, selection_snapshot";

#[derive(Debug, Clone, Serialize)]
pub struct ResumeVersion {
    pub id: Uuid,
    pub job_id: Option<Uuid>,
    pub job_title: String,
    pub job_company: String,
    pub version_number: i32,
    pub parent_version_id: Option<Uuid>,
    /// Imported original resume available at generation time.
    pub source_import_id: Option<Uuid>,
    /// Career profile version used (content hash).
    pub profile_hash: Option<String>,
    /// The profile changed after this version was generated.
    pub profile_changed: bool,
    pub jd_analysis: Option<JdProfile>,
    pub story: Option<CareerStory>,
    pub content: Option<ResumeContent>,
    pub coverage: Option<Coverage>,
    pub questions: Vec<InfoRequest>,
    pub warnings: Vec<String>,
    pub model: Option<String>,
    /// generating | draft | approved | superseded | failed
    pub status: String,
    pub progress: Option<String>,
    pub error: Option<String>,
    pub approval_blockers: Vec<String>,
    pub approved_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// Job-specific career selection this version was composed from.
    pub selection_id: Option<Uuid>,
    pub selection_revision: Option<i32>,
    pub blueprint_id: Option<Uuid>,
    /// The resolved selection as used at generation (immutable).
    pub selection: Option<Composition>,
    /// The job's selection was saved again after this version was generated.
    pub selection_changed: bool,
    /// How well this version communicates the selected evidence (separate
    /// from Job Fit; not a hiring probability).
    pub readiness: Option<Readiness>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct VersionSummary {
    pub id: Uuid,
    pub job_id: Option<Uuid>,
    pub job_title: String,
    pub job_company: String,
    pub version_number: i32,
    pub status: String,
    pub model: Option<String>,
    pub coverage_score: Option<i32>,
    pub approved_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

fn to_version(row: VersionRow, current_hash: Option<&str>, current_selection: Option<i32>) -> ResumeVersion {
    let content: Option<ResumeContent> = row.content.and_then(|v| serde_json::from_value(v).ok());
    let approval_blockers = content.as_ref().map(validate::approval_blockers).unwrap_or_default();
    let selection: Option<Composition> = row.selection_snapshot.and_then(|v| serde_json::from_value(v).ok());
    let readiness = match (&content, &selection) {
        (Some(c), Some(s)) => Some(readiness::compute(c, &s.requirements, &s.settings)),
        _ => None,
    };
    ResumeVersion {
        id: row.id,
        job_id: row.job_id,
        job_title: row.job_title,
        job_company: row.job_company,
        version_number: row.version_number,
        parent_version_id: row.parent_version_id,
        source_import_id: row.source_import_id,
        profile_changed: matches!((row.profile_hash.as_deref(), current_hash), (Some(a), Some(b)) if a != b),
        profile_hash: row.profile_hash,
        jd_analysis: row.jd_analysis.and_then(|v| serde_json::from_value(v).ok()),
        story: row.story.and_then(|v| serde_json::from_value(v).ok()),
        content,
        coverage: row.coverage.and_then(|v| serde_json::from_value(v).ok()),
        questions: serde_json::from_value(row.questions).unwrap_or_default(),
        warnings: row.warnings,
        model: row.model,
        status: row.status,
        progress: row.progress,
        error: row.error,
        approval_blockers,
        approved_at: row.approved_at,
        created_at: row.created_at,
        updated_at: row.updated_at,
        selection_id: row.selection_id,
        selection_revision: row.selection_revision,
        blueprint_id: row.blueprint_id,
        selection_changed: matches!((row.selection_revision, current_selection), (Some(a), Some(b)) if b > a),
        selection,
        readiness,
    }
}

/// A version of `user` (another user's id → NotFound: no IDOR).
async fn row(pool: &PgPool, user: Uuid, id: Uuid) -> Result<VersionRow, StoreError> {
    sqlx::query_as::<_, VersionRow>(&format!("SELECT {VERSION_COLUMNS} FROM resume_versions WHERE id = $1 AND user_id = $2"))
        .bind(id)
        .bind(user)
        .fetch_optional(pool)
        .await?
        .ok_or(StoreError::NotFound("Resume version"))
}

pub async fn get(pool: &PgPool, user: Uuid, id: Uuid) -> Result<ResumeVersion, StoreError> {
    let r = row(pool, user, id).await?;
    let current = if r.status == "generating" { None } else { Some(profile::load(pool, user).await?.content_hash()) };
    let selection_revision = match r.selection_id {
        Some(sid) => sqlx::query_scalar::<_, i32>("SELECT revision FROM job_resume_selections WHERE id = $1 AND user_id = $2")
            .bind(sid)
            .bind(user)
            .fetch_optional(pool)
            .await?,
        None => None,
    };
    Ok(to_version(r, current.as_deref(), selection_revision))
}

pub async fn list(pool: &PgPool, user: Uuid, job_id: Option<Uuid>) -> Result<Vec<VersionSummary>, StoreError> {
    Ok(sqlx::query_as::<_, VersionSummary>(
        "SELECT id, job_id, job_title, job_company, version_number, status, model,
                (coverage ->> 'score')::int AS coverage_score, approved_at, created_at, updated_at
         FROM resume_versions
         WHERE user_id = $2 AND ($1::uuid IS NULL OR job_id = $1)
         ORDER BY created_at DESC LIMIT 200",
    )
    .bind(job_id)
    .bind(user)
    .fetch_all(pool)
    .await?)
}

pub async fn load_job(pool: &PgPool, user: Uuid, id: Uuid) -> Result<Job, StoreError> {
    sqlx::query_as::<_, Job>(
        "SELECT id, company, title, location, work_arrangement, employment_type, salary_text,
                salary_min, salary_max, salary_currency, source, source_job_id, job_url, description,
                status, decision_notes, notes, posted_at, reviewed_at, created_at, updated_at
         FROM jobs WHERE id = $1 AND user_id = $2",
    )
    .bind(id)
    .bind(user)
    .fetch_optional(pool)
    .await?
    .ok_or(StoreError::NotFound("Job"))
}

/// Serialize version numbering per job for the rest of the transaction
/// (the unique index would otherwise reject concurrent inserts with a 500).
async fn lock_job_versions(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    job_id: Option<Uuid>,
) -> Result<(), sqlx::Error> {
    let key = job_id.map(|j| j.to_string()).unwrap_or_else(|| "no-job".into());
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('resume_versions:' || $1, 0))")
        .bind(key)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn next_version_number(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    job_id: Option<Uuid>,
) -> Result<i32, sqlx::Error> {
    sqlx::query_scalar::<_, i32>(
        "SELECT COALESCE(MAX(version_number), 0) + 1 FROM resume_versions WHERE job_id IS NOT DISTINCT FROM $1",
    )
    .bind(job_id)
    .fetch_one(&mut **tx)
    .await
}

/// Create a `generating` version and start generation in the background.
pub async fn start_generation(pool: &PgPool, user: Uuid, job_id: Uuid) -> Result<Uuid, StoreError> {
    let job = load_job(pool, user, job_id).await?;
    if job.description.trim().chars().count() < 50 {
        return Err(StoreError::Invalid(
            "This job has no meaningful description. Add the full job description to the job first.".into(),
        ));
    }
    let master = profile::load(pool, user).await?;
    if master.is_empty() {
        return Err(StoreError::NoProfile);
    }
    let import_id = sqlx::query_scalar::<_, Uuid>("SELECT id FROM resume_imports WHERE user_id = $1 ORDER BY created_at DESC LIMIT 1")
        .bind(user)
        .fetch_optional(pool)
        .await?;

    let mut tx = pool.begin().await?;
    lock_job_versions(&mut tx, Some(job_id)).await?;
    let running = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM resume_versions WHERE job_id = $1 AND status = 'generating' LIMIT 1",
    )
    .bind(job_id)
    .fetch_optional(&mut *tx)
    .await?;
    if running.is_some() {
        return Err(StoreError::Conflict(
            "A resume for this job is already being generated. Wait for it to finish.".into(),
        ));
    }
    let number = next_version_number(&mut tx, Some(job_id)).await?;
    let id = sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO resume_versions (job_id, job_title, job_company, version_number, source_import_id,
                                      profile_id, profile_snapshot, profile_hash, status, progress, user_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'generating', 'Queued', $9)
         RETURNING id",
    )
    .bind(job_id)
    .bind(&job.title)
    .bind(&job.company)
    .bind(number)
    .bind(import_id)
    .bind(master.profile.as_ref().map(|p| p.id))
    .bind(json!(master))
    .bind(master.content_hash())
    .bind(user)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    tokio::spawn(run_generation(pool.clone(), user, id, job, master));
    Ok(id)
}

async fn mark_failed(pool: &PgPool, id: Uuid, message: &str) {
    let result = sqlx::query(
        "UPDATE resume_versions SET status = 'failed', error = $2, progress = NULL, updated_at = NOW()
         WHERE id = $1 AND status = 'generating'",
    )
    .bind(id)
    .bind(message)
    .execute(pool)
    .await;
    if let Err(error) = result {
        tracing::error!(%id, %error, "Could not mark resume generation as failed");
    }
}

/// Resolve the job's career selection (creating the recommended one when
/// there is none), store it on the version as an immutable snapshot and
/// return the generation plan.
async fn prepare_plan(pool: &PgPool, cfg: Option<&ollama::OllamaConfig>, user: Uuid, id: Uuid, job: &Job, master: &MasterProfile) -> Result<composition::Plan, String> {
    let call = crate::ai::CallContext { purpose: "resume", priority: 5, job_id: Some(job.id), user_id: Some(user) };
    let (composition, mut notes) = crate::ai::with_context(call, composition::selection::resolve(pool, cfg, user, job.id))
        .await
        .map_err(|e| format!("Could not prepare the career selection for this job: {}", library_message(&e)))?;
    if composition.experiences.is_empty() && composition.projects.is_empty() {
        return Err("The career selection for this job includes no employment and no project. Include at least one under Career selection, then generate again.".into());
    }
    let live = composition::selection::load_live(pool, user).await.map_err(|e| library_message(&e))?;
    let mut plan = composition.plan(master, &live);
    notes.append(&mut plan.notes);
    plan.notes = notes;
    sqlx::query(
        "UPDATE resume_versions SET selection_id = $2, selection_revision = $3, blueprint_id = $4, selection_snapshot = $5,
                progress = 'Selection resolved', updated_at = NOW()
         WHERE id = $1 AND status = 'generating'",
    )
    .bind(id)
    .bind(plan.composition.selection_id)
    .bind(plan.composition.revision)
    .bind(plan.composition.blueprint_id)
    .bind(json!(plan.composition))
    .execute(pool)
    .await
    .map_err(|e| format!("Could not save the selection snapshot: {e}"))?;
    Ok(plan)
}

fn library_message(e: &crate::library::LibraryError) -> String {
    use crate::library::LibraryError as E;
    match e {
        E::NotFound(m) => m.to_string(),
        E::Invalid(m) | E::Conflict(m) => m.clone(),
        E::Ai(e) => e.message().to_string(),
        E::Db(e) => {
            tracing::error!(error = %e, "Career selection database error");
            "A database error occurred.".into()
        }
    }
}

async fn run_generation(pool: PgPool, user: Uuid, id: Uuid, job: Job, master: MasterProfile) {
    let cfg = ollama::config();
    let plan = match prepare_plan(&pool, cfg.as_ref(), user, id, &job, &master).await {
        Ok(plan) => plan,
        Err(message) => {
            mark_failed(&pool, id, &message).await;
            return;
        }
    };
    let progress_pool = pool.clone();
    // Run the pipeline in its own task so a panic marks the version failed
    // instead of leaving it `generating` until the next restart.
    let task = tokio::spawn(async move {
        let progress = move |message: &str| {
            let pool = progress_pool.clone();
            let message = message.to_string();
            tokio::spawn(async move {
                let _ = sqlx::query(
                    "UPDATE resume_versions SET progress = $2, updated_at = NOW() WHERE id = $1 AND status = 'generating'",
                )
                .bind(id)
                .bind(message)
                .execute(&pool)
                .await;
            });
        };
        // Tenant context for AI tasks: prompts contain only this user's data.
        let call = crate::ai::CallContext { purpose: "resume", priority: 5, job_id: Some(job.id), user_id: Some(user) };
        crate::ai::with_context(call, generate::generate_composed(cfg.as_ref(), &job, &master, Some(&plan), &progress)).await
    });
    let generated = match task.await {
        Ok(generated) => generated,
        Err(error) => {
            tracing::error!(%id, %error, "Resume generation task failed");
            mark_failed(&pool, id, "Generation stopped unexpectedly. Generate again.").await;
            return;
        }
    };
    let result = sqlx::query(
        "UPDATE resume_versions SET jd_analysis = $2, story = $3, content = $4, coverage = $5,
                questions = $6, warnings = $7, model = $8, status = 'draft', progress = NULL, updated_at = NOW()
         WHERE id = $1 AND status = 'generating'",
    )
    .bind(id)
    .bind(json!(generated.jd))
    .bind(json!(generated.story))
    .bind(json!(generated.content))
    .bind(json!(generated.coverage))
    .bind(json!(generated.questions))
    .bind(&generated.warnings)
    .bind(&generated.model)
    .execute(&pool)
    .await;
    if let Err(error) = result {
        tracing::error!(%id, %error, "Could not save generated resume");
        mark_failed(&pool, id, &format!("Could not save the generated resume: {error}")).await;
    } else {
        tracing::info!(%id, model = ?generated.model, "Tailored resume generated");
    }
}

/// Generations interrupted by a backend restart cannot resume.
pub async fn recover_interrupted(pool: &PgPool) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE resume_versions SET status = 'failed', progress = NULL,
                error = 'Interrupted: the backend restarted during generation. Generate again.'
         WHERE status = 'generating'",
    )
    .execute(pool)
    .await?;
    Ok(())
}

fn editable(row: &VersionRow) -> Result<(), StoreError> {
    match row.status.as_str() {
        "draft" => Ok(()),
        "generating" => Err(StoreError::Busy),
        "failed" => Err(StoreError::Invalid("This generation failed. Generate a new version.".into())),
        _ => Err(StoreError::ReadOnly),
    }
}

fn parse<T: serde::de::DeserializeOwned>(value: Option<Value>, what: &str) -> Result<T, StoreError> {
    value
        .and_then(|v| serde_json::from_value(v).ok())
        .ok_or_else(|| StoreError::Invalid(format!("This version has no {what}.")))
}

/// Persist edited content. Only drafts are written: if the version was
/// approved (or otherwise changed state) concurrently, nothing is modified.
async fn save<'e, E>(
    executor: E,
    id: Uuid,
    content: &ResumeContent,
    coverage: &Coverage,
    extra_warnings: &[String],
) -> Result<(), StoreError>
where
    E: sqlx::Executor<'e, Database = sqlx::Postgres>,
{
    let result = sqlx::query(
        "UPDATE resume_versions SET content = $2, coverage = $3,
                warnings = CASE WHEN cardinality($4::text[]) > 0 THEN $4::text[] ELSE warnings END,
                updated_at = NOW()
         WHERE id = $1 AND status = 'draft'",
    )
    .bind(id)
    .bind(json!(content))
    .bind(json!(coverage))
    .bind(extra_warnings.to_vec())
    .execute(executor)
    .await?;
    if result.rows_affected() == 0 {
        return Err(StoreError::ReadOnly);
    }
    Ok(())
}

/// Reject oversized client content before validation.
pub fn check_limits(content: &ResumeContent) -> Result<(), StoreError> {
    if content.summary.len() > MAX_SUMMARY_SENTENCES {
        return Err(StoreError::Invalid(format!(
            "The summary may have at most {MAX_SUMMARY_SENTENCES} sentences."
        )));
    }
    let too_many = content.experience.iter().map(|e| e.bullets.len())
        .chain(content.projects.iter().map(|p| p.bullets.len()))
        .any(|n| n > MAX_BULLETS_PER_ENTRY);
    if too_many {
        return Err(StoreError::Invalid(format!(
            "Each experience or project may have at most {MAX_BULLETS_PER_ENTRY} bullets."
        )));
    }
    if let Some(long) = content.claims().into_iter().find(|c| c.text.chars().count() > MAX_CLAIM_CHARS) {
        return Err(StoreError::Invalid(format!(
            "Statements may be at most {MAX_CLAIM_CHARS} characters: \"{}\"",
            truncate(&long.text, 60)
        )));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Editing
// ---------------------------------------------------------------------------

fn merge_claim(validator: &Validator, old_claims: &[&Claim], claim: &mut Claim, scope: &Scope) {
    match old_claims.iter().find(|o| o.id == claim.id) {
        Some(old) if old.text.trim() == claim.text.trim() => {
            // Unchanged text: keep the server's status and evidence; accept
            // only the user's include / decision choices.
            let included = claim.included;
            let decision = claim.decision;
            *claim = (*old).clone();
            claim.decision = decision;
            claim.included = included && old.status != ClaimStatus::Unsupported;
        }
        _ => {
            if claim.id.trim().is_empty() || old_claims.iter().all(|o| o.id != claim.id) {
                claim.id = Claim::new_id();
            }
            // Never trust a client-supplied status.
            claim.status = ClaimStatus::NeedsConfirmation;
            validator.revalidate(claim, scope);
        }
    }
}

/// Apply user edits onto the stored content: facts come from the stored
/// version, text changes are re-validated.
pub fn merge_content(validator: &Validator, old: &ResumeContent, mut new: ResumeContent) -> ResumeContent {
    let old_claims: Vec<&Claim> = old.claims();
    new.header = old.header.clone();
    merge_claim(validator, &old_claims, &mut new.headline, &Scope::Headline);
    new.summary.retain(|c| !c.text.trim().is_empty());
    for c in &mut new.summary {
        merge_claim(validator, &old_claims, c, &Scope::Summary);
    }

    new.experience.retain(|e| old.experience.iter().any(|o| o.record_id == e.record_id));
    for e in &mut new.experience {
        if let Some(o) = old.experience.iter().find(|o| o.record_id == e.record_id) {
            e.title = o.title.clone();
            e.company = o.company.clone();
            e.location = o.location.clone();
            e.employment_type = o.employment_type.clone();
            e.start_date = o.start_date;
            e.end_date = o.end_date;
            e.is_current = o.is_current;
            e.relevance = o.relevance;
        }
        e.bullets.retain(|c| !c.text.trim().is_empty());
        let scope = Scope::Bullet { record_id: e.record_id.to_string(), source_lines: vec![] };
        for b in &mut e.bullets {
            merge_claim(validator, &old_claims, b, &scope);
        }
    }

    new.projects.retain(|p| old.projects.iter().any(|o| o.record_id == p.record_id));
    for p in &mut new.projects {
        if let Some(o) = old.projects.iter().find(|o| o.record_id == p.record_id) {
            p.name = o.name.clone();
            p.role = o.role.clone();
            p.technologies = o.technologies.clone();
            p.url = o.url.clone();
            p.relevance = o.relevance;
        }
        p.bullets.retain(|c| !c.text.trim().is_empty());
        let scope = Scope::Bullet { record_id: p.record_id.to_string(), source_lines: vec![] };
        for b in &mut p.bullets {
            merge_claim(validator, &old_claims, b, &scope);
        }
    }

    let included_education: Vec<(Uuid, bool)> = new.education.iter().map(|e| (e.record_id, e.included)).collect();
    new.education = old
        .education
        .iter()
        .map(|o| {
            let mut e = o.clone();
            if let Some((_, inc)) = included_education.iter().find(|(id, _)| *id == o.record_id) {
                e.included = *inc;
            }
            e
        })
        .collect();
    let included_certs: Vec<(Uuid, bool)> = new.certifications.iter().map(|c| (c.record_id, c.included)).collect();
    new.certifications = old
        .certifications
        .iter()
        .map(|o| {
            let mut c = o.clone();
            if let Some((_, inc)) = included_certs.iter().find(|(id, _)| *id == o.record_id) {
                c.included = *inc;
            }
            c
        })
        .collect();
    let skill_flags: Vec<(String, String, bool)> = new
        .skills
        .iter()
        .flat_map(|g| g.skills.iter().map(|s| (s.source_id.clone(), s.name.clone(), s.included)))
        .collect();
    let mut skills = old.skills.clone();
    for item in skills.iter_mut().flat_map(|g| g.skills.iter_mut()) {
        if let Some((_, _, inc)) = skill_flags.iter().find(|(id, name, _)| *id == item.source_id && *name == item.name) {
            item.included = *inc;
        }
    }
    new.skills = skills;
    // Section order: the client may reorder or drop sections, but only to a
    // valid order (known sections, no duplicates, experience or projects).
    let order_ok = {
        let settings = composition::Settings { section_order: new.section_order.clone(), ..Default::default() };
        !new.section_order.is_empty() && settings.validate().is_ok()
    };
    if !order_ok {
        new.section_order = old.section_order.clone();
    }
    new
}

pub async fn save_content(pool: &PgPool, user: Uuid, id: Uuid, content: ResumeContent) -> Result<ResumeVersion, StoreError> {
    let r = row(pool, user, id).await?;
    editable(&r)?;
    check_limits(&content)?;
    let old: ResumeContent = parse(r.content.clone(), "content")?;
    let jd: JdProfile = parse(r.jd_analysis.clone(), "job analysis")?;
    let master = profile::load(pool, user).await?;
    let validator = Validator::new(&master);
    let merged = merge_content(&validator, &old, content);
    let coverage = validate::coverage(&jd, &merged, &master);
    save(pool, id, &merged, &coverage, &[]).await?;
    get(pool, user, id).await
}

/// User confirms a statement: saved to the profile as a career_evidence note
/// (single source of truth) and linked as the claim's evidence.
pub async fn confirm_claim(
    pool: &PgPool,
    user: Uuid,
    id: Uuid,
    claim_id: &str,
    note: Option<&str>,
) -> Result<ResumeVersion, StoreError> {
    let r = row(pool, user, id).await?;
    editable(&r)?;
    let mut content: ResumeContent = parse(r.content.clone(), "content")?;
    let jd: JdProfile = parse(r.jd_analysis.clone(), "job analysis")?;
    let master = profile::load(pool, user).await?;
    let profile_id = master.profile.as_ref().map(|p| p.id).ok_or(StoreError::NoProfile)?;
    let claim = content.find_claim_mut(claim_id).ok_or(StoreError::NotFound("Statement"))?;
    if claim.text.trim().is_empty() {
        return Err(StoreError::Invalid("Cannot confirm an empty statement.".into()));
    }
    // Only statements that need confirmation can be confirmed. An AI
    // statement flagged as unsupported must be reworded by the user first, so
    // a fabricated claim is never endorsed with a single click.
    match claim.status {
        ClaimStatus::NeedsConfirmation => {}
        ClaimStatus::Unsupported if claim.origin == "user" => {}
        ClaimStatus::Unsupported => {
            return Err(StoreError::Invalid(
                "This AI statement is not supported by your records. Edit it into your own words (and save) before confirming it.".into(),
            ));
        }
        _ => return Err(StoreError::Invalid("This statement does not need confirmation.".into())),
    }
    if note.is_some_and(|n| n.chars().count() > MAX_NOTE_CHARS) {
        return Err(StoreError::Invalid(format!("The note may be at most {MAX_NOTE_CHARS} characters.")));
    }
    let note = note.map(str::trim).filter(|n| !n.is_empty());
    let title = format!("Confirmed: {}", truncate(claim.text.trim(), 170));
    let description = format!(
        "{}\n\n{}Confirmed by me in Resume Studio for \"{}\" at {} on {}.",
        claim.text.trim(),
        note.map(|n| format!("Context: {n}\n\n")).unwrap_or_default(),
        r.job_title,
        r.job_company,
        Utc::now().format("%Y-%m-%d")
    );
    // Evidence note and resume update succeed or fail together.
    let mut tx = pool.begin().await?;
    let evidence_id = sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO career_evidence (profile_id, title, evidence_type, description, recorded_at)
         VALUES ($1, $2, 'note', $3, NOW()) RETURNING id",
    )
    .bind(profile_id)
    .bind(&title)
    .bind(&description)
    .fetch_one(&mut *tx)
    .await?;
    claim.evidence.push(EvidenceLink {
        kind: "evidence".into(),
        id: evidence_id.to_string(),
        label: format!("Evidence: {title}"),
        excerpt: Some(claim.text.trim().to_string()),
    });
    claim.status = ClaimStatus::UserConfirmed;
    claim.included = true;
    claim.decision = Decision::Accepted;
    claim.suggested_text = Some(claim.text.clone());
    claim.issues.retain(|i| !i.starts_with("Confirmed by you"));
    claim.issues.push("Confirmed by you and saved to your profile as career evidence.".into());
    // Coverage sees the new evidence note (not yet committed, so add it here).
    let mut master = master;
    master.evidence.insert(
        0,
        profile::EvidenceRecord {
            id: evidence_id,
            title: title.clone(),
            evidence_type: "note".into(),
            description: Some(description.clone()),
            source_url: None,
        },
    );
    let coverage = validate::coverage(&jd, &content, &master);
    save(&mut *tx, id, &content, &coverage, &[]).await?;
    tx.commit().await?;
    get(pool, user, id).await
}

pub async fn approve(pool: &PgPool, user: Uuid, id: Uuid) -> Result<ResumeVersion, StoreError> {
    let r = row(pool, user, id).await?;
    editable(&r)?;
    let content: ResumeContent = parse(r.content.clone(), "content")?;
    let blockers = validate::approval_blockers(&content);
    if !blockers.is_empty() {
        return Err(StoreError::Blocked(blockers));
    }
    let mut tx = pool.begin().await?;
    lock_job_versions(&mut tx, r.job_id).await?;
    // Supersede first: at most one approved version per job (unique index).
    if let Some(job_id) = r.job_id {
        sqlx::query(
            "UPDATE resume_versions SET status = 'superseded', updated_at = NOW()
             WHERE job_id = $1 AND status = 'approved' AND id <> $2",
        )
        .bind(job_id)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    }
    // Approve only if it is still the same draft that was checked above (no
    // concurrent edit or approval in between); otherwise roll back.
    let approved = sqlx::query(
        "UPDATE resume_versions SET status = 'approved', approved_at = NOW(), updated_at = NOW()
         WHERE id = $1 AND status = 'draft' AND updated_at = $2",
    )
    .bind(id)
    .bind(r.updated_at)
    .execute(&mut *tx)
    .await?;
    if approved.rows_affected() == 0 {
        return Err(StoreError::Conflict(
            "This version changed while approving. Reload it and approve again.".into(),
        ));
    }
    tx.commit().await?;
    // Resume Store: keep the approved files exactly as approved. The content
    // is now read-only, so a failure here only delays saving (the next
    // download saves them).
    if let Err(error) = super::library::snapshot(pool, user, id).await {
        tracing::warn!(?error, %id, "Approved resume files could not be saved yet");
    }
    get(pool, user, id).await
}

/// Editable copy of any finished version (same job, next version number).
pub async fn duplicate(pool: &PgPool, user: Uuid, id: Uuid) -> Result<ResumeVersion, StoreError> {
    let r = row(pool, user, id).await?;
    if r.status == "generating" {
        return Err(StoreError::Busy);
    }
    if r.content.is_none() {
        return Err(StoreError::Invalid("This version has no content to copy.".into()));
    }
    let mut tx = pool.begin().await?;
    lock_job_versions(&mut tx, r.job_id).await?;
    let number = next_version_number(&mut tx, r.job_id).await?;
    let new_id = sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO resume_versions (job_id, job_title, job_company, version_number, parent_version_id,
                source_import_id, profile_id, profile_snapshot, profile_hash, jd_analysis, story, content,
                coverage, questions, warnings, model, status, user_id, selection_id, selection_revision, blueprint_id,
                selection_snapshot)
         SELECT job_id, job_title, job_company, $2, id, source_import_id, profile_id, profile_snapshot,
                profile_hash, jd_analysis, story, content, coverage, questions, warnings, model, 'draft', user_id,
                selection_id, selection_revision, blueprint_id, selection_snapshot
         FROM resume_versions WHERE id = $1 AND user_id = $3
         RETURNING id",
    )
    .bind(id)
    .bind(number)
    .bind(user)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    get(pool, user, new_id).await
}

pub async fn regenerate_section(
    pool: &PgPool,
    user: Uuid,
    id: Uuid,
    section: Section,
    record_id: Option<Uuid>,
) -> Result<ResumeVersion, StoreError> {
    let r = row(pool, user, id).await?;
    editable(&r)?;
    let mut content: ResumeContent = parse(r.content.clone(), "content")?;
    let jd: JdProfile = parse(r.jd_analysis.clone(), "job analysis")?;
    let story: CareerStory = parse(r.story.clone(), "career story")?;
    let master = profile::load(pool, user).await?;
    if master.is_empty() {
        return Err(StoreError::NoProfile);
    }
    let cfg = ollama::config();
    if let Some(rid) = record_id {
        let known = match section {
            Section::Experience => content.experience.iter().any(|e| e.record_id == rid),
            Section::Projects => content.projects.iter().any(|p| p.record_id == rid),
            _ => false,
        };
        if !known {
            return Err(StoreError::Invalid("record_id must be an experience or project in this resume.".into()));
        }
    }
    // A version composed from a career selection keeps using that selection
    // (its snapshot), with the current wording of the selected records.
    let snapshot: Option<Composition> = r.selection_snapshot.clone().and_then(|v| serde_json::from_value(v).ok());
    let plan = match snapshot {
        Some(c) => {
            let live = composition::selection::load_live(pool, user).await.map_err(|e| StoreError::Invalid(library_message(&e)))?;
            Some(c.plan(&master, &live))
        }
        None => None,
    };
    let call = crate::ai::CallContext { purpose: "resume", priority: 5, job_id: r.job_id, user_id: Some(user) };
    let mut warnings = crate::ai::with_context(
        call,
        generate::regenerate_composed(cfg.as_ref(), &master, plan.as_ref(), &jd, &story, &mut content, section, record_id),
    )
    .await
    .map_err(|e| StoreError::Ollama(e.message().to_string()))?;
    if let Some(p) = &plan {
        warnings.extend(p.notes.iter().cloned());
    }
    let coverage = validate::coverage(&jd, &content, &master);
    save(pool, id, &content, &coverage, &warnings).await?;
    get(pool, user, id).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resume::{generate::base_content, profile::fixtures::sample_profile, story::rules_story};

    fn content(p: &MasterProfile) -> ResumeContent {
        let jd = JdProfile { required_skills: vec!["Rust".into()], ..Default::default() };
        base_content(p, &jd, &rules_story(&jd, p))
    }

    #[test]
    fn edits_cannot_change_facts_or_statuses() {
        let p = sample_profile();
        let v = Validator::new(&p);
        let old = content(&p);
        let mut new = old.clone();
        new.experience[0].company = "Google".into();
        new.experience[0].title = "CTO".into();
        new.header.name = "Someone Else".into();
        new.experience[0].bullets[1].text = "Reduced p99 latency of the ledger service by 95%".into();
        new.experience[0].bullets[1].status = ClaimStatus::Verified; // forged
        new.experience[0].bullets[2].included = false;
        let merged = merge_content(&v, &old, new);
        assert_eq!(merged.experience[0].company, "PayCo");
        assert_eq!(merged.experience[0].title, "Senior Software Engineer");
        assert_eq!(merged.header.name, "Asha Rao");
        let edited = &merged.experience[0].bullets[1];
        assert_eq!(edited.status, ClaimStatus::Unsupported);
        assert!(!edited.included);
        assert_eq!(edited.origin, "user");
        assert!(!merged.experience[0].bullets[2].included, "user exclusion kept");
        assert_eq!(merged.experience[0].bullets[0].status, ClaimStatus::Verified, "untouched claim kept");
    }

    #[test]
    fn new_user_bullets_are_validated_and_unknown_entries_dropped() {
        let p = sample_profile();
        let v = Validator::new(&p);
        let old = content(&p);
        let mut new = old.clone();
        let mut added = new.experience[0].bullets[0].clone();
        added.id = String::new();
        added.text = "Migrated batch jobs from cron to Kafka consumers in Rust".into();
        added.evidence.clear();
        new.experience[0].bullets.push(added);
        let mut fake = new.experience[1].clone();
        fake.record_id = Uuid::from_u128(999);
        fake.company = "Invented Inc".into();
        new.experience.push(fake);
        let merged = merge_content(&v, &old, new);
        assert_eq!(merged.experience.len(), 2, "entries that are not profile records are dropped");
        let added = merged.experience[0].bullets.last().unwrap();
        assert!(!added.id.is_empty());
        assert_eq!(added.status, ClaimStatus::Rewritten, "{:?}", added.issues);
        assert_eq!(added.evidence[0].kind, "experience");
    }

    #[test]
    fn unsupported_claims_cannot_be_reincluded_without_changes() {
        let p = sample_profile();
        let v = Validator::new(&p);
        let mut old = content(&p);
        old.experience[0].bullets[0].status = ClaimStatus::Unsupported;
        old.experience[0].bullets[0].included = false;
        let mut new = old.clone();
        new.experience[0].bullets[0].included = true;
        let merged = merge_content(&v, &old, new);
        assert!(!merged.experience[0].bullets[0].included);
    }

    #[test]
    fn oversized_edits_are_rejected() {
        let p = sample_profile();
        let mut c = content(&p);
        assert!(check_limits(&c).is_ok());
        c.experience[0].bullets[0].text = "x".repeat(MAX_CLAIM_CHARS + 1);
        assert!(matches!(check_limits(&c), Err(StoreError::Invalid(_))));
        let mut c = content(&p);
        let extra = c.experience[0].bullets[0].clone();
        c.experience[0].bullets = vec![extra; MAX_BULLETS_PER_ENTRY + 1];
        assert!(matches!(check_limits(&c), Err(StoreError::Invalid(_))));
    }

    #[test]
    fn approval_is_blocked_by_unconfirmed_claims() {
        let p = sample_profile();
        let mut c = content(&p);
        assert!(validate::approval_blockers(&c).is_empty());
        c.experience[0].bullets[0].status = ClaimStatus::NeedsConfirmation;
        assert_eq!(validate::approval_blockers(&c).len(), 1);
        c.experience[0].bullets[0].included = false;
        assert!(validate::approval_blockers(&c).is_empty(), "excluded statements do not block");
    }
}
