//! Resume Store (docs/architecture/RESUME_STORE.md).
//!
//! Every successfully generated `resume_versions` row is a library entry.
//! Exported files are saved once as `resume_artifacts` and served from
//! storage afterwards — byte for byte, checksum verified — so a download
//! never silently re-renders a document.
//!
//! Rules:
//! - An artifact is identified by (version, format, SHA-256 of the rendered
//!   structured content, renderer version, template). A download returns the
//!   newest saved artifact for the version's *current* content; only if none
//!   exists is one rendered and saved.
//! - Approved versions cannot change content (trigger), so their artifacts
//!   are final. Editing a draft changes its content hash: the next export
//!   is a new artifact and the earlier files stay as history.
//! - Re-rendering with a newer renderer is explicit (`rerender`) and creates
//!   a new artifact; nothing is overwritten.
//! - Approving a version and marking an application submitted snapshot
//!   PDF, DOCX and HTML.

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use super::{ResumeContent, export};
use crate::storage;

pub const AREA: &str = "resume-artifacts";
/// Formats saved automatically on approval and submission.
pub const SNAPSHOT_FORMATS: &[&str] = &["pdf", "docx", "html"];
pub const FORMATS: &[&str] = &["pdf", "docx", "html", "txt"];

#[derive(Debug)]
pub enum LibraryError {
    NotFound(&'static str),
    Invalid(String),
    /// The version has no finished content (generating or failed).
    NoContent,
    Storage(String),
    /// The storage backend has no bytes for this artifact.
    Missing(String),
    /// Stored bytes do not match their checksum.
    Integrity(String),
    Db(sqlx::Error),
}

impl From<sqlx::Error> for LibraryError {
    fn from(e: sqlx::Error) -> Self {
        LibraryError::Db(e)
    }
}

pub fn content_sha256(content: &ResumeContent) -> String {
    storage::sha256_hex(&serde_json::to_vec(content).unwrap_or_default())
}

pub struct Rendered {
    pub bytes: Vec<u8>,
    pub content_type: &'static str,
    pub ext: &'static str,
}

/// Render one format with the current renderer.
pub fn render(format: &str, content: &ResumeContent) -> Result<Rendered, LibraryError> {
    Ok(match format {
        "pdf" => Rendered { bytes: export::to_pdf(content), content_type: "application/pdf", ext: "pdf" },
        "docx" => Rendered {
            bytes: export::to_docx(content),
            content_type: "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            ext: "docx",
        },
        "html" => Rendered { bytes: export::to_html(content).into_bytes(), content_type: "text/html; charset=utf-8", ext: "html" },
        "txt" | "text" => Rendered { bytes: export::to_text(content).into_bytes(), content_type: "text/plain; charset=utf-8", ext: "txt" },
        _ => return Err(LibraryError::Invalid("format must be pdf, docx, html or txt".into())),
    })
}

pub fn normalize_format(raw: &str) -> Result<&'static str, LibraryError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "pdf" => Ok("pdf"),
        "docx" => Ok("docx"),
        "html" => Ok("html"),
        "txt" | "text" => Ok("txt"),
        _ => Err(LibraryError::Invalid("format must be pdf, docx, html or txt".into())),
    }
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Artifact {
    pub id: Uuid,
    pub resume_version_id: Uuid,
    pub format: String,
    pub content_sha256: String,
    pub template_id: String,
    pub template_version: i32,
    pub renderer_version: i32,
    pub file_name: String,
    pub content_type: String,
    pub byte_size: i32,
    pub sha256: String,
    pub storage_backend: String,
    pub provenance: Value,
    pub created_at: DateTime<Utc>,
}

const ARTIFACT_COLUMNS: &str = "id, resume_version_id, format, content_sha256, template_id, template_version, \
     renderer_version, file_name, content_type, byte_size, sha256, storage_backend, provenance, created_at";

#[derive(Debug, FromRow)]
struct VersionForRender {
    status: String,
    content: Option<Value>,
    job_title: String,
    version_number: i32,
    blueprint_id: Option<Uuid>,
    selection_id: Option<Uuid>,
    selection_revision: Option<i32>,
}

async fn version_for_render(pool: &PgPool, user: Uuid, version: Uuid) -> Result<(VersionForRender, ResumeContent), LibraryError> {
    let v = sqlx::query_as::<_, VersionForRender>(
        "SELECT status, content, job_title, version_number, blueprint_id, selection_id, selection_revision
         FROM resume_versions WHERE id = $1 AND user_id = $2",
    )
    .bind(version)
    .bind(user)
    .fetch_optional(pool)
    .await?
    .ok_or(LibraryError::NotFound("Resume version"))?;
    if matches!(v.status.as_str(), "generating" | "failed") {
        return Err(LibraryError::NoContent);
    }
    let content: ResumeContent = v
        .content
        .clone()
        .and_then(|c| serde_json::from_value(c).ok())
        .ok_or(LibraryError::NoContent)?;
    Ok((v, content))
}

/// Read an artifact's bytes (owner only) and verify the checksum. Never
/// re-renders: a missing or altered file is reported as such.
pub async fn read(pool: &PgPool, user: Uuid, id: Uuid) -> Result<(Artifact, Vec<u8>), LibraryError> {
    let artifact = sqlx::query_as::<_, Artifact>(&format!("SELECT {ARTIFACT_COLUMNS} FROM resume_artifacts WHERE id = $1 AND user_id = $2"))
        .bind(id)
        .bind(user)
        .fetch_optional(pool)
        .await?
        .ok_or(LibraryError::NotFound("Resume file"))?;
    let bytes = load_bytes(pool, &artifact).await?;
    Ok((artifact, bytes))
}

async fn load_bytes(pool: &PgPool, artifact: &Artifact) -> Result<Vec<u8>, LibraryError> {
    let (key, inline) = sqlx::query_as::<_, (Option<String>, Option<Vec<u8>>)>("SELECT storage_key, data FROM resume_artifacts WHERE id = $1")
        .bind(artifact.id)
        .fetch_one(pool)
        .await?;
    let bytes = match storage::load(&artifact.storage_backend, key.as_deref(), inline).await {
        Ok(b) => b,
        Err(storage::StorageError::NotFound) => {
            return Err(LibraryError::Missing("The saved file is missing from storage. It was not re-created; contact the administrator.".into()));
        }
        Err(e) => return Err(LibraryError::Storage(e.to_string())),
    };
    if storage::sha256_hex(&bytes) != artifact.sha256 {
        tracing::error!(artifact = %artifact.id, "Resume artifact checksum mismatch");
        return Err(LibraryError::Integrity("The saved file does not match its checksum. It was not served or re-created.".into()));
    }
    Ok(bytes)
}

/// The saved artifact for the version's current content in `format`,
/// creating it on first use. Returns `(artifact, bytes, created)`.
pub async fn ensure(pool: &PgPool, user: Uuid, version: Uuid, format: &str) -> Result<(Artifact, Vec<u8>, bool), LibraryError> {
    let format = normalize_format(format)?;
    let (v, content) = version_for_render(pool, user, version).await?;
    let hash = content_sha256(&content);
    let existing = sqlx::query_as::<_, Artifact>(&format!(
        "SELECT {ARTIFACT_COLUMNS} FROM resume_artifacts
         WHERE resume_version_id = $1 AND user_id = $2 AND format = $3 AND content_sha256 = $4
         ORDER BY created_at DESC LIMIT 1"
    ))
    .bind(version)
    .bind(user)
    .bind(format)
    .bind(&hash)
    .fetch_optional(pool)
    .await?;
    if let Some(a) = existing {
        let bytes = load_bytes(pool, &a).await?;
        return Ok((a, bytes, false));
    }
    create(pool, user, version, &v, &content, &hash, format).await
}

/// Explicitly render again with the current renderer and template. The
/// result is a new artifact (or the existing one when it was already
/// rendered with this renderer); earlier artifacts are kept unchanged.
pub async fn rerender(pool: &PgPool, user: Uuid, version: Uuid, format: &str) -> Result<(Artifact, Vec<u8>, bool), LibraryError> {
    let format = normalize_format(format)?;
    let (v, content) = version_for_render(pool, user, version).await?;
    let hash = content_sha256(&content);
    create(pool, user, version, &v, &content, &hash, format).await
}

async fn create(
    pool: &PgPool,
    user: Uuid,
    version: Uuid,
    v: &VersionForRender,
    content: &ResumeContent,
    hash: &str,
    format: &'static str,
) -> Result<(Artifact, Vec<u8>, bool), LibraryError> {
    let same_sql = format!(
        "SELECT {ARTIFACT_COLUMNS} FROM resume_artifacts
         WHERE resume_version_id = $1 AND format = $2 AND content_sha256 = $3
           AND renderer_version = $4 AND template_id = $5 AND template_version = $6"
    );
    let existing_same_renderer = || {
        sqlx::query_as::<_, Artifact>(&same_sql)
        .bind(version)
        .bind(format)
        .bind(hash)
        .bind(export::RENDERER_VERSION)
        .bind(export::TEMPLATE_ID)
        .bind(export::TEMPLATE_VERSION)
        .fetch_optional(pool)
    };
    if let Some(a) = existing_same_renderer().await? {
        let bytes = load_bytes(pool, &a).await?;
        return Ok((a, bytes, false));
    }
    let rendered = render(format, content)?;
    let sha = storage::sha256_hex(&rendered.bytes);
    let file_name = export::file_name(content, &v.job_title, rendered.ext);
    let size = rendered.bytes.len() as i32;
    let stored = storage::put(user, AREA, &file_name, rendered.bytes.clone()).await.map_err(|e| LibraryError::Storage(e.to_string()))?;
    let provenance = json!({
        "version_status": v.status,
        "version_number": v.version_number,
        "blueprint_id": v.blueprint_id,
        "selection_id": v.selection_id,
        "selection_revision": v.selection_revision,
    });
    let inserted = sqlx::query_as::<_, Artifact>(&format!(
        "INSERT INTO resume_artifacts (user_id, resume_version_id, format, content_sha256, template_id, template_version,
             renderer_version, file_name, content_type, byte_size, sha256, storage_backend, storage_key, data, provenance)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)
         ON CONFLICT (resume_version_id, format, content_sha256, renderer_version, template_id, template_version) DO NOTHING
         RETURNING {ARTIFACT_COLUMNS}"
    ))
    .bind(user)
    .bind(version)
    .bind(format)
    .bind(hash)
    .bind(export::TEMPLATE_ID)
    .bind(export::TEMPLATE_VERSION)
    .bind(export::RENDERER_VERSION)
    .bind(&file_name)
    .bind(rendered.content_type)
    .bind(size)
    .bind(&sha)
    .bind(stored.backend)
    .bind(&stored.key)
    .bind(&stored.inline)
    .bind(&provenance)
    .fetch_optional(pool)
    .await;
    match inserted {
        Ok(Some(a)) => Ok((a, rendered.bytes, true)),
        Ok(None) => {
            // Saved concurrently by another request: keep theirs, drop ours.
            storage::discard(stored.backend, stored.key.as_deref()).await;
            let a = existing_same_renderer().await?.ok_or(LibraryError::NotFound("Resume file"))?;
            let bytes = load_bytes(pool, &a).await?;
            Ok((a, bytes, false))
        }
        Err(e) => {
            // No row references the bytes: remove them so nothing is orphaned.
            storage::discard(stored.backend, stored.key.as_deref()).await;
            Err(e.into())
        }
    }
}

/// Save PDF, DOCX and HTML for a version (approval, submission). Returns
/// the artifact ids. Each format is independent; the first error is
/// returned after trying all of them.
pub async fn snapshot(pool: &PgPool, user: Uuid, version: Uuid) -> Result<Vec<Uuid>, LibraryError> {
    let mut ids = Vec::new();
    let mut first_error = None;
    for format in SNAPSHOT_FORMATS {
        match ensure(pool, user, version, format).await {
            Ok((a, _, _)) => ids.push(a.id),
            Err(e) => {
                if first_error.is_none() {
                    first_error = Some(e);
                }
            }
        }
    }
    match first_error {
        Some(e) if ids.is_empty() => Err(e),
        Some(e) => {
            tracing::warn!(?e, %version, "Some resume files could not be saved");
            Ok(ids)
        }
        None => Ok(ids),
    }
}

// ---------------------------------------------------------------------------
// Library listing
// ---------------------------------------------------------------------------

#[derive(Debug, Default, Deserialize)]
pub struct LibraryQuery {
    /// Company, job title or resume name.
    pub q: Option<String>,
    pub company: Option<String>,
    pub title: Option<String>,
    /// Created on or after / on or before (dates, inclusive).
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    /// An application status, or `none` (no application).
    pub application_status: Option<String>,
    /// Only versions with a saved artifact in this format.
    pub format: Option<String>,
    /// Only versions an application was submitted with.
    pub submitted: Option<bool>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct LibraryEntry {
    pub id: Uuid,
    pub label: Option<String>,
    pub job_id: Option<Uuid>,
    /// The job still exists (jobs can be deleted; the resume stays).
    pub job_exists: bool,
    pub job_title: String,
    pub job_company: String,
    pub version_number: i32,
    pub status: String,
    pub created_at: DateTime<Utc>,
    pub approved_at: Option<DateTime<Utc>>,
    pub parent_version_id: Option<Uuid>,
    pub blueprint_id: Option<Uuid>,
    pub blueprint_name: Option<String>,
    pub selection_id: Option<Uuid>,
    pub selection_revision: Option<i32>,
    pub application_id: Option<Uuid>,
    pub application_status: Option<String>,
    /// An application was submitted with exactly this version.
    pub submitted_with_this: bool,
    pub formats: Vec<String>,
    pub artifact_count: i64,
}

const ENTRY_SQL: &str = "SELECT v.id, v.label, v.job_id, (j.id IS NOT NULL) AS job_exists, v.job_title, v.job_company,
        v.version_number, v.status, v.created_at, v.approved_at, v.parent_version_id,
        v.blueprint_id, b.name AS blueprint_name, v.selection_id, v.selection_revision,
        app.id AS application_id, app.status AS application_status,
        EXISTS (SELECT 1 FROM applications s WHERE s.user_id = v.user_id AND s.submitted_resume_version_id = v.id) AS submitted_with_this,
        COALESCE((SELECT array_agg(DISTINCT r.format::text) FROM resume_artifacts r WHERE r.resume_version_id = v.id), '{}'::text[]) AS formats,
        (SELECT COUNT(*) FROM resume_artifacts r WHERE r.resume_version_id = v.id) AS artifact_count
     FROM resume_versions v
     LEFT JOIN jobs j ON j.id = v.job_id AND j.user_id = v.user_id
     LEFT JOIN resume_blueprints b ON b.id = v.blueprint_id AND b.user_id = v.user_id
     LEFT JOIN LATERAL (
         SELECT a.id, a.status FROM applications a
         WHERE a.user_id = v.user_id AND (a.submitted_resume_version_id = v.id OR a.resume_version_id = v.id)
         ORDER BY (a.submitted_resume_version_id = v.id) DESC NULLS LAST, a.updated_at DESC LIMIT 1
     ) app ON TRUE";

fn like(s: Option<&str>) -> String {
    // Escape LIKE wildcards so a search for "50%" is literal.
    s.unwrap_or("").trim().replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

pub async fn list(pool: &PgPool, user: Uuid, q: &LibraryQuery) -> Result<Vec<LibraryEntry>, LibraryError> {
    let format = match q.format.as_deref().filter(|f| !f.trim().is_empty()) {
        Some(f) => normalize_format(f)?.to_string(),
        None => String::new(),
    };
    let app_status = q.application_status.as_deref().unwrap_or("").trim().to_string();
    if !app_status.is_empty() && app_status != "none" && !crate::applications::STATUSES.contains(&app_status.as_str()) {
        return Err(LibraryError::Invalid("Unknown application status".into()));
    }
    let rows = sqlx::query_as::<_, LibraryEntry>(&format!(
        "{ENTRY_SQL}
         WHERE v.user_id = $1 AND v.status NOT IN ('generating', 'failed')
           AND ($2 = '' OR v.job_company ILIKE '%' || $2 || '%' OR v.job_title ILIKE '%' || $2 || '%'
                OR COALESCE(v.label, '') ILIKE '%' || $2 || '%')
           AND ($3 = '' OR v.job_company ILIKE '%' || $3 || '%')
           AND ($4 = '' OR v.job_title ILIKE '%' || $4 || '%')
           AND ($5::date IS NULL OR v.created_at >= $5::date)
           AND ($6::date IS NULL OR v.created_at < $6::date + 1)
           AND ($7 = '' OR ($7 = 'none' AND app.id IS NULL) OR app.status = $7)
           AND ($8 = '' OR EXISTS (SELECT 1 FROM resume_artifacts r WHERE r.resume_version_id = v.id AND r.format = $8))
           AND ($9::bool IS NULL OR EXISTS (SELECT 1 FROM applications s WHERE s.user_id = v.user_id AND s.submitted_resume_version_id = v.id) = $9)
         ORDER BY v.created_at DESC
         LIMIT $10 OFFSET $11"
    ))
    .bind(user)
    .bind(like(q.q.as_deref()))
    .bind(like(q.company.as_deref()))
    .bind(like(q.title.as_deref()))
    .bind(q.from)
    .bind(q.to)
    .bind(app_status)
    .bind(format)
    .bind(q.submitted)
    .bind(q.limit.unwrap_or(50).clamp(1, 200))
    .bind(q.offset.unwrap_or(0).max(0))
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

#[derive(Debug, Serialize)]
pub struct LibraryDetail {
    pub entry: LibraryEntry,
    /// Saved files, newest first (all formats and renderings).
    pub artifacts: Vec<Artifact>,
    /// Other versions for the same job (or the same lineage when the job is
    /// gone), newest first.
    pub history: Vec<LibraryEntry>,
}

pub async fn detail(pool: &PgPool, user: Uuid, id: Uuid) -> Result<LibraryDetail, LibraryError> {
    let entry = sqlx::query_as::<_, LibraryEntry>(&format!("{ENTRY_SQL} WHERE v.id = $1 AND v.user_id = $2"))
        .bind(id)
        .bind(user)
        .fetch_optional(pool)
        .await?
        .ok_or(LibraryError::NotFound("Resume"))?;
    let artifacts = sqlx::query_as::<_, Artifact>(&format!(
        "SELECT {ARTIFACT_COLUMNS} FROM resume_artifacts WHERE resume_version_id = $1 AND user_id = $2 ORDER BY created_at DESC"
    ))
    .bind(id)
    .bind(user)
    .fetch_all(pool)
    .await?;
    let history = sqlx::query_as::<_, LibraryEntry>(&format!(
        "{ENTRY_SQL}
         WHERE v.user_id = $1 AND v.id <> $2 AND v.status NOT IN ('generating', 'failed')
           AND (($3::uuid IS NOT NULL AND v.job_id = $3)
                OR ($3::uuid IS NULL AND (v.parent_version_id = $2 OR v.id = $4)))
         ORDER BY v.version_number DESC, v.created_at DESC LIMIT 50"
    ))
    .bind(user)
    .bind(id)
    .bind(entry.job_id)
    .bind(entry.parent_version_id)
    .fetch_all(pool)
    .await?;
    Ok(LibraryDetail { entry, artifacts, history })
}

/// Name a version (metadata only; allowed on approved versions too).
pub async fn set_label(pool: &PgPool, user: Uuid, id: Uuid, label: Option<&str>) -> Result<(), LibraryError> {
    let label = label.map(str::trim).filter(|l| !l.is_empty());
    if label.is_some_and(|l| l.chars().count() > 120 || l.chars().any(char::is_control)) {
        return Err(LibraryError::Invalid("A resume name is at most 120 characters".into()));
    }
    let done = sqlx::query("UPDATE resume_versions SET label = $3 WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(user)
        .bind(label)
        .execute(pool)
        .await?;
    if done.rows_affected() == 0 { Err(LibraryError::NotFound("Resume")) } else { Ok(()) }
}

// ---------------------------------------------------------------------------
// Integrity (administrators; ids and counts only, never content)
// ---------------------------------------------------------------------------

#[derive(Debug, Default, Serialize)]
pub struct IntegrityReport {
    pub checked: usize,
    pub ok: usize,
    pub missing: Vec<Uuid>,
    pub checksum_mismatch: Vec<Uuid>,
    pub unreadable: Vec<Uuid>,
    /// Filesystem storage only: files under resume-artifacts/ that no row
    /// references (listed, never deleted automatically).
    pub orphan_files: Vec<String>,
    pub orphan_scan: &'static str,
}

/// Verify the newest `limit` artifacts. Read-only: nothing is deleted,
/// repaired or re-rendered.
pub async fn integrity(pool: &PgPool, limit: i64) -> Result<IntegrityReport, LibraryError> {
    let rows = sqlx::query_as::<_, Artifact>(&format!(
        "SELECT {ARTIFACT_COLUMNS} FROM resume_artifacts ORDER BY created_at DESC LIMIT $1"
    ))
    .bind(limit.clamp(1, 1000))
    .fetch_all(pool)
    .await?;
    let mut report = IntegrityReport { checked: rows.len(), ..Default::default() };
    for a in &rows {
        match load_bytes(pool, a).await {
            Ok(_) => report.ok += 1,
            Err(LibraryError::Missing(_)) => report.missing.push(a.id),
            Err(LibraryError::Integrity(_)) => report.checksum_mismatch.push(a.id),
            Err(_) => report.unreadable.push(a.id),
        }
    }
    report.orphan_scan = match storage::backend() {
        Ok(storage::Backend::Filesystem(dir)) => {
            report.orphan_files = orphan_files(pool, &dir).await?;
            "filesystem (first 2000 files)"
        }
        Ok(storage::Backend::Object(_)) => "not available for object storage (use the bucket's own listing)",
        _ => "not needed (database storage)",
    };
    Ok(report)
}

async fn orphan_files(pool: &PgPool, dir: &std::path::Path) -> Result<Vec<String>, LibraryError> {
    let mut keys: Vec<String> = Vec::new();
    let users = dir.join("users");
    let Ok(mut user_dirs) = tokio::fs::read_dir(&users).await else { return Ok(Vec::new()) };
    'outer: while let Ok(Some(u)) = user_dirs.next_entry().await {
        let area = u.path().join(AREA);
        let Ok(mut files) = tokio::fs::read_dir(&area).await else { continue };
        while let Ok(Some(f)) = files.next_entry().await {
            if let (Some(user), Some(name)) = (u.file_name().to_str().map(str::to_string), f.file_name().to_str().map(str::to_string)) {
                keys.push(format!("users/{user}/{AREA}/{name}"));
            }
            if keys.len() >= 2000 {
                break 'outer;
            }
        }
    }
    let known: Vec<String> = sqlx::query_scalar("SELECT storage_key FROM resume_artifacts WHERE storage_key = ANY($1)")
        .bind(&keys)
        .fetch_all(pool)
        .await?;
    Ok(keys.into_iter().filter(|k| !known.contains(k) && !k.contains(".partial-")).collect())
}

// ---------------------------------------------------------------------------
// Generation manifest (derived from immutable rows; nothing new is stored)
// ---------------------------------------------------------------------------

/// Everything needed to explain and reproduce one saved file. Built from the
/// artifact row (immutable), its version, and the applications that
/// reference it — the row itself stays the single source of truth.
#[derive(Debug, Serialize)]
pub struct Manifest {
    pub artifact_id: Uuid,
    pub resume_version_id: Uuid,
    pub version_number: Option<i32>,
    pub version_status_at_render: Option<String>,
    pub blueprint_id: Option<Uuid>,
    pub selection_id: Option<Uuid>,
    pub selection_revision: Option<i32>,
    /// Applications submitted with this exact file.
    pub submitted_in_applications: Vec<Uuid>,
    pub format: String,
    pub content_sha256: String,
    pub artifact_sha256: String,
    pub byte_size: i32,
    pub template_id: String,
    pub template_version: i32,
    pub renderer_version: i32,
    pub generated_at: DateTime<Utc>,
    pub storage_backend: String,
    /// Object key or file path inside the storage area (never a URL or
    /// credential); `null` for database storage.
    pub storage_key: Option<String>,
}

pub async fn manifest(pool: &PgPool, user: Uuid, id: Uuid) -> Result<Manifest, LibraryError> {
    let a = sqlx::query_as::<_, Artifact>(&format!("SELECT {ARTIFACT_COLUMNS} FROM resume_artifacts WHERE id = $1 AND user_id = $2"))
        .bind(id)
        .bind(user)
        .fetch_optional(pool)
        .await?
        .ok_or(LibraryError::NotFound("Resume file"))?;
    let key = sqlx::query_scalar::<_, Option<String>>("SELECT storage_key FROM resume_artifacts WHERE id = $1").bind(id).fetch_one(pool).await?;
    let apps = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM applications WHERE user_id = $1 AND $2 = ANY(submitted_artifact_ids) ORDER BY submitted_at",
    )
    .bind(user)
    .bind(id)
    .fetch_all(pool)
    .await?;
    let p = &a.provenance;
    let uuid = |k: &str| p.get(k).and_then(|v| v.as_str()).and_then(|s| s.parse::<Uuid>().ok());
    Ok(Manifest {
        artifact_id: a.id,
        resume_version_id: a.resume_version_id,
        version_number: p.get("version_number").and_then(Value::as_i64).map(|n| n as i32),
        version_status_at_render: p.get("version_status").and_then(Value::as_str).map(str::to_string),
        blueprint_id: uuid("blueprint_id"),
        selection_id: uuid("selection_id"),
        selection_revision: p.get("selection_revision").and_then(Value::as_i64).map(|n| n as i32),
        submitted_in_applications: apps,
        format: a.format,
        content_sha256: a.content_sha256,
        artifact_sha256: a.sha256,
        byte_size: a.byte_size,
        template_id: a.template_id,
        template_version: a.template_version,
        renderer_version: a.renderer_version,
        generated_at: a.created_at,
        storage_backend: a.storage_backend,
        storage_key: key,
    })
}

// ---------------------------------------------------------------------------
// Storage migration (administrators; resumable, integrity-checked)
// ---------------------------------------------------------------------------

#[derive(Debug, Default, Serialize)]
pub struct MigrationReport {
    pub target: String,
    pub moved: usize,
    pub failed: Vec<(Uuid, String)>,
    /// Artifacts still stored elsewhere after this batch.
    pub remaining: i64,
}

/// Copy up to `batch` artifacts that are not yet in the configured backend
/// into it. For each: read old bytes and verify the checksum, write them to
/// the target, read them back and verify again, then switch the row's
/// location (the only update the artifact guard allows) and only then
/// remove the old copy. Safe to stop and re-run at any point: an artifact
/// is either fully moved or still readable where it was. Nothing runs
/// automatically.
pub async fn migrate_storage(pool: &PgPool, batch: i64) -> Result<MigrationReport, LibraryError> {
    let target = storage::backend().map_err(|e| LibraryError::Storage(e.to_string()))?;
    let target_name = target.name();
    let rows = sqlx::query_as::<_, Artifact>(&format!(
        "SELECT {ARTIFACT_COLUMNS} FROM resume_artifacts WHERE storage_backend <> $1 ORDER BY created_at LIMIT $2"
    ))
    .bind(target_name)
    .bind(batch.clamp(1, 200))
    .fetch_all(pool)
    .await?;
    let mut report = MigrationReport { target: target_name.to_string(), ..Default::default() };
    for a in rows {
        let old_key = sqlx::query_scalar::<_, Option<String>>("SELECT storage_key FROM resume_artifacts WHERE id = $1").bind(a.id).fetch_one(pool).await?;
        let outcome: Result<(), String> = async {
            let bytes = load_bytes(pool, &a).await.map_err(|e| format!("{e:?}"))?;
            let user = sqlx::query_scalar::<_, Uuid>("SELECT user_id FROM resume_artifacts WHERE id = $1").bind(a.id).fetch_one(pool).await.map_err(|e| e.to_string())?;
            let stored = storage::put(user, AREA, &a.file_name, bytes.clone()).await.map_err(|e| e.to_string())?;
            let check = storage::load(stored.backend, stored.key.as_deref(), stored.inline.clone()).await.map_err(|e| e.to_string());
            if check.as_ref().map(|b| storage::sha256_hex(b)) != Ok(a.sha256.clone()) {
                storage::discard(stored.backend, stored.key.as_deref()).await;
                return Err("verification after copy failed".into());
            }
            let updated = sqlx::query(
                "UPDATE resume_artifacts SET storage_backend = $2, storage_key = $3, data = $4
                 WHERE id = $1 AND storage_backend = $5",
            )
            .bind(a.id)
            .bind(stored.backend)
            .bind(&stored.key)
            .bind(&stored.inline)
            .bind(&a.storage_backend)
            .execute(pool)
            .await;
            match updated {
                Ok(r) if r.rows_affected() == 1 => {
                    storage::discard(&a.storage_backend, old_key.as_deref()).await;
                    Ok(())
                }
                Ok(_) => {
                    storage::discard(stored.backend, stored.key.as_deref()).await;
                    Err("moved concurrently".into())
                }
                Err(e) => {
                    storage::discard(stored.backend, stored.key.as_deref()).await;
                    Err(e.to_string())
                }
            }
        }
        .await;
        match outcome {
            Ok(()) => report.moved += 1,
            Err(e) => report.failed.push((a.id, e)),
        }
    }
    report.remaining = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM resume_artifacts WHERE storage_backend <> $1")
        .bind(target_name)
        .fetch_one(pool)
        .await?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_are_normalised_and_limited() {
        assert_eq!(normalize_format("PDF").unwrap(), "pdf");
        assert_eq!(normalize_format("text").unwrap(), "txt");
        assert!(normalize_format("exe").is_err());
    }

    #[test]
    fn like_patterns_are_escaped() {
        assert_eq!(like(Some(" 50%_off ")), "50\\%\\_off");
        assert_eq!(like(None), "");
    }

    fn sample() -> ResumeContent {
        use crate::resume::{generate::base_content, jd::JdProfile, profile::fixtures::sample_profile, story::rules_story};
        let p = sample_profile();
        let jd = JdProfile { required_skills: vec!["Rust".into()], ..Default::default() };
        base_content(&p, &jd, &rules_story(&jd, &p))
    }

    #[test]
    fn content_hash_is_stable_and_content_sensitive() {
        let a = sample();
        assert_eq!(content_sha256(&a), content_sha256(&a.clone()));
        let mut b = a.clone();
        b.header.name = "Someone Else".into();
        assert_ne!(content_sha256(&a), content_sha256(&b));
    }

    #[test]
    fn renderers_are_deterministic_for_saved_artifacts() {
        // Same content + same renderer version = same bytes, so a saved
        // artifact and a fresh render can be compared by checksum.
        let c = sample();
        for f in FORMATS {
            assert_eq!(render(f, &c).unwrap().bytes, render(f, &c).unwrap().bytes, "{f}");
        }
    }

    #[test]
    fn html_rendering_escapes_markup() {
        let mut c = sample();
        c.header.name = "<script>alert(1)</script>".into();
        let html = String::from_utf8(render("html", &c).unwrap().bytes).unwrap();
        assert!(!html.contains("<script>"));
        assert!(html.contains("&lt;script&gt;"));
    }
}
