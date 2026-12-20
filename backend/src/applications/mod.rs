//! Milestone 4: job-to-application pipeline.
//!
//! Interested / "Prepare application" → one `applications` row per job →
//! JD analysis queued if missing (existing worker) → tailored resume draft
//! started if missing (existing Resume Studio generation) → cover letter
//! draft built only from verified records → **your review** → approve
//! (existing resume approval, which blocks unsupported claims) → open the
//! original application page → you confirm submission.
//!
//! Nothing is ever submitted by the app. "Submitted" is self-reported and
//! labelled as such. Every step is idempotent: re-running `prepare` reuses
//! the application, the analysis and any existing resume version, so a
//! failure can be retried without duplicating completed work.

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::{
    errors::app_error::AppError,
    jobs::{intelligence, worker},
    resume::store::{self as resume_store, StoreError},
};

pub const STATUSES: &[&str] = &["preparing", "ready_for_review", "approved", "applying", "submitted", "withdrawn"];
const MAX_COVER_LETTER_CHARS: usize = 10_000;

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Application {
    pub id: Uuid,
    pub job_id: Option<Uuid>,
    pub job_title: String,
    pub job_company: String,
    pub status: String,
    pub origin: String,
    pub resume_version_id: Option<Uuid>,
    pub cover_letter: Option<String>,
    pub prepare_error: Option<String>,
    pub notes: Option<String>,
    pub approved_at: Option<DateTime<Utc>>,
    pub opened_apply_at: Option<DateTime<Utc>>,
    pub submitted_at: Option<DateTime<Utc>>,
    pub withdrawn_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// The exact resume version this application was submitted with
    /// (Resume Store); kept even if the application's resume changes.
    pub submitted_resume_version_id: Option<Uuid>,
}

const COLUMNS: &str = "id, job_id, job_title, job_company, status, origin, resume_version_id, cover_letter,
    prepare_error, notes, approved_at, opened_apply_at, submitted_at, withdrawn_at, created_at, updated_at,
    submitted_resume_version_id";

fn db(e: sqlx::Error) -> AppError {
    AppError::internal(e)
}

fn store(e: StoreError) -> AppError {
    match e {
        StoreError::NotFound(_) => AppError::not_found(e.to_string()),
        StoreError::Db(err) => AppError::internal(err),
        StoreError::Blocked(items) => AppError::conflict(format!(
            "The resume cannot be approved yet: {}",
            items.join("; ")
        )),
        other => AppError::conflict(other.to_string()),
    }
}

async fn event(pool: &PgPool, job_id: Option<Uuid>, kind: &str, note: &str) {
    let Some(job_id) = job_id else { return };
    if let Err(error) = sqlx::query("INSERT INTO job_events (job_id, event_type, note) VALUES ($1, $2, $3)")
        .bind(job_id)
        .bind(kind)
        .bind(note)
        .execute(pool)
        .await
    {
        tracing::warn!(%job_id, %error, "Could not record application activity");
    }
}

/// One application of `user` (another user's id → 404: no IDOR).
pub async fn get(pool: &PgPool, user: Uuid, id: Uuid) -> Result<Application, AppError> {
    sqlx::query_as::<_, Application>(&format!("SELECT {COLUMNS} FROM applications WHERE id = $1 AND user_id = $2"))
        .bind(id)
        .bind(user)
        .fetch_optional(pool)
        .await
        .map_err(db)?
        .ok_or_else(|| AppError::not_found("Application not found"))
}

pub async fn list(pool: &PgPool, user: Uuid) -> Result<Vec<Application>, AppError> {
    let ids = sqlx::query_scalar::<_, Uuid>("SELECT id FROM applications WHERE user_id = $1 ORDER BY updated_at DESC LIMIT 500")
        .bind(user)
        .fetch_all(pool)
        .await
        .map_err(db)?;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        out.push(refresh(pool, user, id).await?);
    }
    Ok(out)
}

/// Start (or resume) preparation for a job. Idempotent.
pub async fn prepare(pool: &PgPool, user: Uuid, job_id: Uuid, origin: &str) -> Result<Application, AppError> {
    let job = sqlx::query_as::<_, (String, String, String)>("SELECT title, company, analysis_status FROM jobs WHERE id = $1 AND user_id = $2")
        .bind(job_id)
        .bind(user)
        .fetch_optional(pool)
        .await
        .map_err(db)?
        .ok_or_else(|| AppError::not_found("Job not found"))?;
    let (title, company, analysis_status) = job;

    // One application per job; a withdrawn one is reopened by an explicit prepare.
    let app = sqlx::query_as::<_, Application>(&format!(
        "INSERT INTO applications (job_id, job_title, job_company, origin, user_id)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (job_id) WHERE job_id IS NOT NULL DO UPDATE
            SET status = CASE WHEN applications.status = 'withdrawn' AND $4 = 'prepare' THEN 'preparing' ELSE applications.status END,
                withdrawn_at = CASE WHEN applications.status = 'withdrawn' AND $4 = 'prepare' THEN NULL ELSE applications.withdrawn_at END,
                updated_at = NOW()
         RETURNING {COLUMNS}"
    ))
    .bind(job_id)
    .bind(&title)
    .bind(&company)
    .bind(origin)
    .bind(user)
    .fetch_one(pool)
    .await
    .map_err(db)?;
    if app.created_at == app.updated_at {
        event(pool, Some(job_id), "application_started", if origin == "interest" { "Marked interested: preparing an application" } else { "Preparing an application" }).await;
    }
    if app.status == "withdrawn" {
        return Ok(app);
    }

    // 1. JD analysis + career comparison (existing queue; unchanged JDs reuse
    //    stored AI extractions).
    if !matches!(analysis_status.as_str(), "completed" | "pending" | "running")
        && intelligence::request_analysis(pool, job_id).await.map_err(db)?.is_some()
    {
        worker::spawn_analysis(pool.clone(), None).await;
    }

    // 2. Tailored resume: reuse the newest usable version, else generate one.
    let mut error: Option<String> = None;
    let version = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM resume_versions WHERE job_id = $1 AND status IN ('approved', 'draft', 'generating')
         ORDER BY (status = 'approved') DESC, created_at DESC LIMIT 1",
    )
    .bind(job_id)
    .fetch_optional(pool)
    .await
    .map_err(db)?;
    let version = match version {
        Some(v) => Some(v),
        None => match resume_store::start_generation(pool, user, job_id).await {
            Ok(id) => {
                event(pool, Some(job_id), "application_resume_started", "Tailored resume generation started").await;
                Some(id)
            }
            Err(e) => {
                error = Some(e.to_string());
                None
            }
        },
    };
    sqlx::query("UPDATE applications SET resume_version_id = COALESCE($2, resume_version_id), prepare_error = $3, updated_at = NOW() WHERE id = $1")
        .bind(app.id)
        .bind(version)
        .bind(&error)
        .execute(pool)
        .await
        .map_err(db)?;
    refresh(pool, user, app.id).await
}

/// Re-derive readiness from the analysis and resume state, follow a
/// superseded/regenerated resume to the job's current version, and add the
/// cover letter draft once data is available. Cheap and idempotent.
pub async fn refresh(pool: &PgPool, user: Uuid, id: Uuid) -> Result<Application, AppError> {
    let app = get(pool, user, id).await?;
    let Some(job_id) = app.job_id else { return Ok(app) };
    if matches!(app.status.as_str(), "submitted" | "withdrawn") {
        return Ok(app);
    }
    let current = sqlx::query_as::<_, (Uuid, String)>(
        "SELECT id, status FROM resume_versions WHERE job_id = $1 AND status IN ('approved', 'draft', 'generating', 'failed')
         ORDER BY (status = 'approved') DESC, created_at DESC LIMIT 1",
    )
    .bind(job_id)
    .fetch_optional(pool)
    .await
    .map_err(db)?;
    let analysis_status = sqlx::query_scalar::<_, String>("SELECT analysis_status FROM jobs WHERE id = $1")
        .bind(job_id)
        .fetch_optional(pool)
        .await
        .map_err(db)?
        .unwrap_or_default();
    let analysis_done = !matches!(analysis_status.as_str(), "pending" | "running");

    let (version_id, version_status) = match &current {
        Some((v, s)) => (Some(*v), s.as_str()),
        None => (None, ""),
    };
    let mut status = app.status.clone();
    let mut error = app.prepare_error.clone();
    if version_status == "failed" {
        error = Some("Resume generation failed. Open Resume Studio or click Prepare again to retry.".into());
    }
    if status == "preparing" && analysis_done && matches!(version_status, "draft" | "approved") {
        status = "ready_for_review".into();
        error = None;
    }
    // A new draft after approval (e.g. regenerated) needs review again.
    if matches!(status.as_str(), "approved" | "applying") && version_status != "approved" && version_status != "" {
        status = "ready_for_review".into();
    }
    let cover = match &app.cover_letter {
        Some(c) => Some(c.clone()),
        None if matches!(version_status, "draft" | "approved") && analysis_done => Some(cover_letter(pool, user, job_id).await?),
        None => None,
    };
    if status != app.status || version_id != app.resume_version_id || cover != app.cover_letter || error != app.prepare_error {
        if status != app.status {
            event(pool, Some(job_id), "application_status", &format!("Application: {}", status.replace('_', " "))).await;
        }
        sqlx::query(
            "UPDATE applications SET status = $2, resume_version_id = COALESCE($3, resume_version_id),
                    cover_letter = $4, prepare_error = $5, updated_at = NOW() WHERE id = $1",
        )
        .bind(id)
        .bind(&status)
        .bind(version_id)
        .bind(&cover)
        .bind(&error)
        .execute(pool)
        .await
        .map_err(db)?;
        return get(pool, user, id).await;
    }
    Ok(app)
}

/// Cover letter draft from verified data only: the profile's name, contact
/// details and headline, the job's required skills you have demonstrated
/// (with the saved records that show them). No AI, nothing invented; you
/// edit it during review.
pub async fn cover_letter(pool: &PgPool, user: Uuid, job_id: Uuid) -> Result<String, AppError> {
    let (title, company) = sqlx::query_as::<_, (String, String)>("SELECT title, company FROM jobs WHERE id = $1 AND user_id = $2")
        .bind(job_id)
        .bind(user)
        .fetch_one(pool)
        .await
        .map_err(db)?;
    let profile = sqlx::query_as::<_, (String, Option<String>, Option<String>, Option<String>)>(
        "SELECT full_name, email, phone, headline FROM user_profiles WHERE user_id = $1",
    )
    .bind(user)
    .fetch_optional(pool)
    .await
    .map_err(db)?;
    let fit = sqlx::query_scalar::<_, Value>("SELECT fit_analysis FROM job_analyses WHERE job_id = $1")
        .bind(job_id)
        .fetch_optional(pool)
        .await
        .map_err(db)?
        .unwrap_or(Value::Null);
    Ok(build_cover_letter(&title, &company, profile.as_ref(), &fit))
}

pub fn build_cover_letter(
    title: &str,
    company: &str,
    profile: Option<&(String, Option<String>, Option<String>, Option<String>)>,
    fit: &Value,
) -> String {
    let skills = fit.get("skills").and_then(Value::as_array).cloned().unwrap_or_default();
    // Only demonstrated skills (used in a saved experience/project).
    let shown: Vec<(String, Vec<String>)> = skills
        .iter()
        .filter(|s| s.get("status").and_then(Value::as_str) == Some("demonstrated"))
        .filter_map(|s| {
            let name = s.get("skill")?.as_str()?.to_string();
            let evidence = s
                .get("evidence")
                .and_then(Value::as_array)
                .map(|e| e.iter().filter_map(|x| x.get("label").and_then(Value::as_str).map(str::to_string)).collect())
                .unwrap_or_default();
            Some((name, evidence))
        })
        .take(5)
        .collect();
    let mut evidence: Vec<String> = Vec::new();
    for (_, labels) in &shown {
        for l in labels {
            if evidence.len() < 3 && !evidence.contains(l) {
                evidence.push(l.clone());
            }
        }
    }

    let mut out = format!("Dear Hiring Team at {company},\n\nI am writing to apply for the {title} position.");
    if let Some((_, _, _, Some(headline))) = profile {
        out.push_str(&format!(" I am a {headline}."));
    }
    out.push_str("\n\n");
    if !shown.is_empty() {
        let names: Vec<&str> = shown.iter().map(|(n, _)| n.as_str()).collect();
        out.push_str(&format!("The role calls for {}, which I have used in my work", names.join(", ")));
        if evidence.is_empty() {
            out.push('.');
        } else {
            out.push_str(&format!(", including {}.", evidence.join("; ")));
        }
        out.push_str(" My attached resume gives the details.\n\n");
    } else {
        out.push_str("My attached resume describes my relevant experience.\n\n");
    }
    out.push_str("I would welcome the opportunity to discuss how I can contribute to your team.\n\nKind regards,\n");
    match profile {
        Some((name, email, phone, _)) => {
            out.push_str(name);
            let contact: Vec<&str> = [email.as_deref(), phone.as_deref()].into_iter().flatten().collect();
            if !contact.is_empty() {
                out.push('\n');
                out.push_str(&contact.join(" · "));
            }
        }
        None => out.push_str("[Your name]"),
    }
    out
}

/// Everything needed for the single review step, read from the canonical
/// tables (nothing copied).
#[derive(Debug, Serialize)]
pub struct Package {
    pub application: Application,
    pub job: Value,
    pub analysis: Option<Value>,
    pub resume: Option<Value>,
    pub apply_url: Option<String>,
    /// Details an application form usually asks for (from your profile and
    /// the job); empty values are omitted, never guessed.
    pub required_info: Value,
    /// What still blocks approval (empty = ready to approve).
    pub blockers: Vec<String>,
}

pub async fn package(pool: &PgPool, user: Uuid, id: Uuid) -> Result<Package, AppError> {
    let application = refresh(pool, user, id).await?;
    let job_id = application.job_id.ok_or_else(|| AppError::not_found("The job for this application was deleted"))?;
    let job = sqlx::query_scalar::<_, Value>(
        "SELECT jsonb_build_object('id', id, 'title', title, 'company', company, 'location', location,
                'work_arrangement', work_arrangement, 'employment_type', employment_type, 'salary_text', salary_text,
                'source', source, 'job_url', job_url, 'apply_url', apply_url, 'posted_at', posted_at,
                'description', description, 'status', status, 'analysis_status', analysis_status)
         FROM jobs WHERE id = $1 AND user_id = $2",
    )
    .bind(job_id)
    .bind(user)
    .fetch_one(pool)
    .await
    .map_err(db)?;
    let analysis = sqlx::query_scalar::<_, Value>(
        "SELECT jsonb_build_object('method', method, 'fit_score', fit_score, 'fit_label', fit_label,
                'jd_analysis', jd_analysis, 'fit_analysis', fit_analysis, 'updated_at', updated_at)
         FROM job_analyses WHERE job_id = $1",
    )
    .bind(job_id)
    .fetch_optional(pool)
    .await
    .map_err(db)?;
    let mut blockers: Vec<String> = Vec::new();
    let resume = match application.resume_version_id {
        Some(v) => match resume_store::get(pool, user, v).await {
            Ok(version) => {
                if version.status == "generating" {
                    blockers.push("The tailored resume is still being generated.".into());
                }
                blockers.extend(version.approval_blockers.iter().cloned());
                Some(json!({
                    "id": version.id, "status": version.status, "version_number": version.version_number,
                    "approval_blockers": version.approval_blockers, "warnings": version.warnings,
                    "coverage": version.coverage, "updated_at": version.updated_at,
                }))
            }
            Err(e) => {
                blockers.push(format!("Resume unavailable: {e}"));
                None
            }
        },
        None => {
            blockers.push(application.prepare_error.clone().unwrap_or_else(|| "No tailored resume yet.".into()));
            None
        }
    };
    if matches!(job.get("analysis_status").and_then(Value::as_str), Some("pending" | "running")) {
        blockers.push("The job analysis is still running.".into());
    }
    // Only http(s) links ever reach the browser (audit A-03).
    let apply_url = crate::jobs::safe_http_url(job.get("apply_url").and_then(Value::as_str))
        .or_else(|| crate::jobs::safe_http_url(job.get("job_url").and_then(Value::as_str)));
    if apply_url.is_none() {
        blockers.push("This job has no application or posting URL; apply through the employer directly.".into());
    }
    let profile = sqlx::query_scalar::<_, Value>(
        "SELECT jsonb_strip_nulls(jsonb_build_object('full_name', full_name, 'email', email, 'phone', phone,
                'location', location, 'linkedin_url', linkedin_url, 'github_url', github_url, 'portfolio_url', portfolio_url))
         FROM user_profiles WHERE user_id = $1",
    )
    .bind(user)
    .fetch_optional(pool)
    .await
    .map_err(db)?
    .unwrap_or(Value::Null);
    let jd = analysis.as_ref().and_then(|a| a.get("jd_analysis")).cloned().unwrap_or(Value::Null);
    let required_info = json!({
        "contact": profile,
        "eligibility": {
            "experience": jd.get("experience"),
            "education": jd.get("education"),
            "certifications": jd.get("certifications"),
            "location": jd.get("location"),
            "work_arrangement": jd.get("work_arrangement"),
        },
        "questions_to_prepare": analysis.as_ref().and_then(|a| a.get("fit_analysis")).and_then(|f| f.get("questions")),
    });
    Ok(Package { application, job, analysis, resume, apply_url, required_info, blockers })
}

/// Approve the package: approves the resume version through Resume Studio
/// (which refuses unsupported claims) and marks the application approved.
pub async fn approve(pool: &PgPool, user: Uuid, id: Uuid) -> Result<Application, AppError> {
    let app = refresh(pool, user, id).await?;
    if !matches!(app.status.as_str(), "ready_for_review" | "approved") {
        return Err(AppError::conflict(format!("An application that is '{}' cannot be approved", app.status.replace('_', " "))));
    }
    let version = app.resume_version_id.ok_or_else(|| AppError::conflict("There is no tailored resume to approve"))?;
    let v = resume_store::get(pool, user, version).await.map_err(store)?;
    if v.status == "draft" {
        resume_store::approve(pool, user, version).await.map_err(store)?;
    } else if v.status != "approved" {
        return Err(AppError::conflict(format!("The resume is '{}' and cannot be approved", v.status)));
    }
    sqlx::query("UPDATE applications SET status = 'approved', approved_at = NOW(), updated_at = NOW() WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await
        .map_err(db)?;
    event(pool, app.job_id, "application_approved", "You approved the resume and application package").await;
    get(pool, user, id).await
}

/// Record that you opened the original application page; returns its URL.
pub async fn open_apply(pool: &PgPool, user: Uuid, id: Uuid) -> Result<(Application, String), AppError> {
    let pkg = package(pool, user, id).await?;
    if !matches!(pkg.application.status.as_str(), "approved" | "applying" | "submitted") {
        return Err(AppError::conflict("Approve the application package first"));
    }
    let url = pkg.apply_url.ok_or_else(|| AppError::bad_request("This job has no application URL"))?;
    if pkg.application.status == "approved" {
        sqlx::query("UPDATE applications SET status = 'applying', opened_apply_at = NOW(), updated_at = NOW() WHERE id = $1")
            .bind(id)
            .execute(pool)
            .await
            .map_err(db)?;
        event(pool, pkg.application.job_id, "application_opened", "Opened the original application page").await;
    }
    Ok((get(pool, user, id).await?, url))
}

/// You confirm you submitted the application on the employer's site. The
/// app cannot verify this; it is recorded as self-reported. The job's
/// status becomes `applied`.
pub async fn mark_submitted(pool: &PgPool, user: Uuid, id: Uuid) -> Result<Application, AppError> {
    let app = get(pool, user, id).await?;
    if !matches!(app.status.as_str(), "approved" | "applying") {
        return Err(AppError::conflict("Approve the package and open the application page before marking it submitted"));
    }
    // Resume Store: save the exact files of the resume this application is
    // submitted with (PDF, DOCX, HTML) before recording the submission.
    // A storage failure does not block recording what you did; the version
    // itself is approved and read-only, so its files can be saved later.
    let artifacts = match app.resume_version_id {
        Some(version) => match crate::resume::library::snapshot(pool, user, version).await {
            Ok(ids) => ids,
            Err(error) => {
                tracing::warn!(?error, %version, "Could not save the submitted resume files");
                Vec::new()
            }
        },
        None => Vec::new(),
    };
    let mut tx = pool.begin().await.map_err(db)?;
    sqlx::query(
        "UPDATE applications SET status = 'submitted', submitted_at = NOW(), updated_at = NOW(),
                submitted_resume_version_id = COALESCE(resume_version_id, submitted_resume_version_id),
                submitted_artifact_ids = $2
         WHERE id = $1",
    )
    .bind(id)
    .bind(&artifacts)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    if let Some(job_id) = app.job_id {
        let previous = sqlx::query_scalar::<_, String>("SELECT status FROM jobs WHERE id = $1 AND user_id = $2 FOR UPDATE")
            .bind(job_id)
            .bind(user)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db)?;
        if let Some(previous) = previous.filter(|p| p != "applied") {
            sqlx::query("UPDATE jobs SET status = 'applied', updated_at = NOW() WHERE id = $1")
                .bind(job_id)
                .execute(&mut *tx)
                .await
                .map_err(db)?;
            sqlx::query(
                "INSERT INTO job_events (job_id, event_type, from_status, to_status, note)
                 VALUES ($1, 'status_changed', $2, 'applied', 'Marked submitted by you (not verified by the app)')",
            )
            .bind(job_id)
            .bind(previous)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        }
    }
    tx.commit().await.map_err(db)?;
    event(pool, app.job_id, "application_submitted", "You confirmed the application was submitted (self-reported)").await;
    get(pool, user, id).await
}

pub async fn withdraw(pool: &PgPool, user: Uuid, id: Uuid) -> Result<Application, AppError> {
    let app = get(pool, user, id).await?;
    if app.status == "withdrawn" {
        return Ok(app);
    }
    sqlx::query("UPDATE applications SET status = 'withdrawn', withdrawn_at = NOW(), updated_at = NOW() WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await
        .map_err(db)?;
    event(pool, app.job_id, "application_withdrawn", "Application withdrawn").await;
    get(pool, user, id).await
}

pub async fn save_cover_letter(pool: &PgPool, user: Uuid, id: Uuid, text: &str, notes: Option<&str>) -> Result<Application, AppError> {
    let app = get(pool, user, id).await?;
    if matches!(app.status.as_str(), "submitted" | "withdrawn") {
        return Err(AppError::conflict("This application is closed"));
    }
    if text.chars().count() > MAX_COVER_LETTER_CHARS || notes.is_some_and(|n| n.chars().count() > MAX_COVER_LETTER_CHARS) {
        return Err(AppError::bad_request(format!("Text must not exceed {MAX_COVER_LETTER_CHARS} characters")));
    }
    sqlx::query(
        "UPDATE applications SET cover_letter = NULLIF(BTRIM($2), ''), notes = COALESCE(NULLIF(BTRIM($3), ''), notes),
                updated_at = NOW() WHERE id = $1",
    )
    .bind(id)
    .bind(text)
    .bind(notes)
    .execute(pool)
    .await
    .map_err(db)?;
    get(pool, user, id).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_letter_uses_only_demonstrated_skills_and_saved_evidence() {
        let fit = json!({"skills": [
            {"skill": "Rust", "status": "demonstrated", "evidence": [{"kind": "experience", "label": "Backend Engineer at Acme"}]},
            {"skill": "Kubernetes", "status": "learning", "evidence": []},
            {"skill": "Kafka", "status": "not_evidenced", "evidence": []},
            {"skill": "PostgreSQL", "status": "partial", "evidence": [{"kind": "skill", "label": "PostgreSQL"}]}
        ]});
        let profile = ("Asha Rao".to_string(), Some("asha@example.com".to_string()), None, Some("Backend engineer".to_string()));
        let letter = build_cover_letter("Senior Rust Engineer", "Globex", Some(&profile), &fit);
        assert!(letter.contains("Rust"));
        assert!(letter.contains("Backend Engineer at Acme"));
        assert!(!letter.contains("Kubernetes"), "learning skills are never claimed");
        assert!(!letter.contains("Kafka"));
        assert!(!letter.contains("PostgreSQL"), "partial (listed only) skills are not claimed as used");
        assert!(letter.contains("Asha Rao\nasha@example.com"));
    }

    #[test]
    fn cover_letter_without_evidence_makes_no_skill_claims() {
        let letter = build_cover_letter("Analyst", "Initech", None, &Value::Null);
        assert!(letter.contains("My attached resume describes my relevant experience."));
        assert!(letter.ends_with("[Your name]"));
    }
}
