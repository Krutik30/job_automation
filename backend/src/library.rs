//! Career Library (Phase 1): contributions, tracks, tags, evidence links and
//! presentation variants on top of the Master Career Profile.
//!
//! The profile tables stay the single source of truth. Tracks, tags and
//! evidence links are references to existing assets (`asset_type`,
//! `asset_id`), never copies. Every function takes the caller's user id and
//! scopes every query to it; references to assets are accepted only after
//! [`owns`] confirms the asset belongs to that user.
//!
//! Contributions are the independently selectable pieces of an employment or
//! project. For employment they are kept in step with the legacy
//! `work_experiences.achievements` array by database triggers (migration
//! `202612210001`), so Resume Studio and job fit read them unchanged.

use chrono::{DateTime, NaiveDate, Utc};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{FromRow, PgPool};
use std::sync::LazyLock;
use uuid::Uuid;

use crate::jobs::{
    matching::extract_json,
    ollama::{self, OllamaConfig, OllamaError},
};

pub const ASSET_TYPES: &[&str] = &["experience", "project", "skill", "education", "certification", "contribution", "evidence", "track"];
pub const TAG_CATEGORIES: &[&str] = &["technical_skill", "responsibility", "domain", "capability", "work_type", "relevance", "preference", "other"];
pub const CONTRIBUTION_KINDS: &[&str] = &["responsibility", "achievement", "contribution"];
/// Suggested (not required) track names.
pub const SUGGESTED_TRACKS: &[&str] = &["Backend Engineering", "Data Engineering", "Full Stack Engineering", "Healthcare Software Engineering"];

#[derive(Debug)]
pub enum LibraryError {
    NotFound(&'static str),
    Invalid(String),
    Conflict(String),
    Ai(OllamaError),
    Db(sqlx::Error),
}

impl From<sqlx::Error> for LibraryError {
    fn from(e: sqlx::Error) -> Self {
        // Unique violations are user errors (duplicate name or text).
        if let sqlx::Error::Database(db) = &e
            && db.code().as_deref() == Some("23505")
        {
            let what = match db.constraint() {
                Some(c) if c.contains("contribution") => "This contribution already exists for that record.",
                Some(c) if c.contains("blueprint") => "A blueprint with this name already exists.",
                Some(c) if c.contains("tag") => "A tag with this name already exists in that category.",
                _ => "A track with this name already exists.",
            };
            return LibraryError::Conflict(what.into());
        }
        LibraryError::Db(e)
    }
}

type Result<T> = std::result::Result<T, LibraryError>;

// ---------------------------------------------------------------------------
// Ownership
// ---------------------------------------------------------------------------

/// Does `user` own the asset? Unknown types are never owned.
pub async fn owns(pool: &PgPool, user: Uuid, asset_type: &str, id: Uuid) -> Result<bool> {
    let table = match asset_type {
        "experience" => "work_experiences",
        "project" => "projects",
        "skill" => "skills",
        "education" => "education",
        "certification" => "certifications",
        "evidence" => "career_evidence",
        "contribution" => {
            return Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM career_contributions WHERE id = $1 AND user_id = $2)")
                .bind(id)
                .bind(user)
                .fetch_one(pool)
                .await?);
        }
        "track" => {
            return Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM career_tracks WHERE id = $1 AND user_id = $2)")
                .bind(id)
                .bind(user)
                .fetch_one(pool)
                .await?);
        }
        _ => return Ok(false),
    };
    // `table` comes from the fixed list above.
    Ok(sqlx::query_scalar(&format!(
        "SELECT EXISTS(SELECT 1 FROM {table} x JOIN user_profiles p ON p.id = x.profile_id WHERE x.id = $1 AND p.user_id = $2)"
    ))
    .bind(id)
    .bind(user)
    .fetch_one(pool)
    .await?)
}

async fn require(pool: &PgPool, user: Uuid, asset_type: &str, id: Uuid) -> Result<()> {
    if !ASSET_TYPES.contains(&asset_type) {
        return Err(LibraryError::Invalid(format!("Unknown asset type '{asset_type}'")));
    }
    if owns(pool, user, asset_type, id).await? { Ok(()) } else { Err(LibraryError::NotFound("Career record not found")) }
}

// ---------------------------------------------------------------------------
// Read model
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize, FromRow)]
pub struct AssetSummary {
    pub asset_type: String,
    pub id: Uuid,
    pub title: String,
    pub subtitle: Option<String>,
    pub start_date: Option<NaiveDate>,
    pub end_date: Option<NaiveDate>,
    pub is_current: Option<bool>,
    pub detail: Option<String>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct Contribution {
    pub id: Uuid,
    pub experience_id: Option<Uuid>,
    pub project_id: Option<Uuid>,
    pub kind: String,
    pub text: String,
    pub source: String,
    pub source_import_id: Option<Uuid>,
    pub display_order: i32,
    pub archived_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct Track {
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub is_default: bool,
    pub display_order: i32,
    pub archived_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct Tag {
    pub id: Uuid,
    pub category: String,
    pub name: String,
    pub usage: i64,
}

#[derive(Debug, Serialize, FromRow)]
pub struct Link {
    /// tag_id, track_id or evidence_id
    pub target_id: Uuid,
    pub asset_type: String,
    pub asset_id: Uuid,
    pub relevance: Option<String>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct Variant {
    pub id: Uuid,
    pub contribution_id: Uuid,
    pub angle: String,
    pub text: String,
    pub origin: String,
    pub status: String,
    pub track_id: Option<Uuid>,
    pub model: Option<String>,
    pub review_notes: Vec<String>,
    pub approved_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
pub struct Library {
    pub assets: Vec<AssetSummary>,
    pub contributions: Vec<Contribution>,
    pub tracks: Vec<Track>,
    pub tags: Vec<Tag>,
    pub tag_links: Vec<Link>,
    pub track_items: Vec<Link>,
    pub evidence_links: Vec<Link>,
    pub variants: Vec<Variant>,
    pub suggested_tracks: &'static [&'static str],
    pub tag_categories: &'static [&'static str],
}

const CONTRIBUTION_COLUMNS: &str =
    "id, experience_id, project_id, kind, text, source, source_import_id, display_order, archived_at, created_at, updated_at";
const VARIANT_COLUMNS: &str =
    "id, contribution_id, angle, text, origin, status, track_id, model, review_notes, approved_at, created_at, updated_at";
const TRACK_COLUMNS: &str = "id, name, description, is_default, display_order, archived_at, created_at";

/// Everything the Career Library screen needs, in one round of queries.
pub async fn load(pool: &PgPool, user: Uuid) -> Result<Library> {
    let assets = sqlx::query_as::<_, AssetSummary>(
        "SELECT 'experience' AS asset_type, x.id, x.job_title::text AS title, x.company_name::text AS subtitle,
                x.start_date, x.end_date, x.is_current, x.description::text AS detail
         FROM work_experiences x JOIN user_profiles p ON p.id = x.profile_id WHERE p.user_id = $1
         UNION ALL
         SELECT 'project', x.id, x.name::text, x.role::text, x.start_date, x.end_date, NULL::boolean, x.description::text
         FROM projects x JOIN user_profiles p ON p.id = x.profile_id WHERE p.user_id = $1
         UNION ALL
         SELECT 'skill', x.id, x.name::text, x.category::text, NULL::date, NULL::date, NULL::boolean, x.proficiency::text
         FROM skills x JOIN user_profiles p ON p.id = x.profile_id WHERE p.user_id = $1
         UNION ALL
         SELECT 'education', x.id, COALESCE(x.degree, x.institution)::text, x.institution::text, x.start_date, x.end_date, NULL::boolean, x.field_of_study::text
         FROM education x JOIN user_profiles p ON p.id = x.profile_id WHERE p.user_id = $1
         UNION ALL
         SELECT 'certification', x.id, x.name::text, x.issuing_organization::text, x.issue_date, x.expiry_date, NULL::boolean, NULL::text
         FROM certifications x JOIN user_profiles p ON p.id = x.profile_id WHERE p.user_id = $1
         UNION ALL
         SELECT 'evidence', x.id, x.title::text, x.evidence_type::text, NULL::date, NULL::date, NULL::boolean, x.description::text
         FROM career_evidence x JOIN user_profiles p ON p.id = x.profile_id WHERE p.user_id = $1
         ORDER BY 1, 7 DESC NULLS LAST, 5 DESC NULLS LAST, 3",
    )
    .bind(user)
    .fetch_all(pool)
    .await?;
    let contributions = sqlx::query_as::<_, Contribution>(&format!(
        "SELECT {CONTRIBUTION_COLUMNS} FROM career_contributions WHERE user_id = $1 ORDER BY display_order, created_at"
    ))
    .bind(user)
    .fetch_all(pool)
    .await?;
    let tracks = sqlx::query_as::<_, Track>(&format!(
        "SELECT {TRACK_COLUMNS} FROM career_tracks WHERE user_id = $1 ORDER BY archived_at NULLS FIRST, display_order, lower(name)"
    ))
    .bind(user)
    .fetch_all(pool)
    .await?;
    let tags = sqlx::query_as::<_, Tag>(
        "SELECT t.id, t.category, t.name, (SELECT COUNT(*) FROM career_tag_links l WHERE l.tag_id = t.id) AS usage
         FROM career_tags t WHERE t.user_id = $1 ORDER BY t.category, lower(t.name)",
    )
    .bind(user)
    .fetch_all(pool)
    .await?;
    let tag_links = sqlx::query_as::<_, Link>(
        "SELECT tag_id AS target_id, asset_type, asset_id, NULL::text AS relevance FROM career_tag_links WHERE user_id = $1",
    )
    .bind(user)
    .fetch_all(pool)
    .await?;
    let track_items = sqlx::query_as::<_, Link>(
        "SELECT track_id AS target_id, asset_type, asset_id, relevance::text AS relevance FROM career_track_items WHERE user_id = $1",
    )
    .bind(user)
    .fetch_all(pool)
    .await?;
    let evidence_links = sqlx::query_as::<_, Link>(
        "SELECT evidence_id AS target_id, asset_type, asset_id, NULL::text AS relevance FROM career_evidence_links WHERE user_id = $1",
    )
    .bind(user)
    .fetch_all(pool)
    .await?;
    let variants = sqlx::query_as::<_, Variant>(&format!(
        "SELECT {VARIANT_COLUMNS} FROM contribution_variants WHERE user_id = $1 ORDER BY created_at"
    ))
    .bind(user)
    .fetch_all(pool)
    .await?;
    Ok(Library {
        assets,
        contributions,
        tracks,
        tags,
        tag_links,
        track_items,
        evidence_links,
        variants,
        suggested_tracks: SUGGESTED_TRACKS,
        tag_categories: TAG_CATEGORIES,
    })
}

fn clean_text(text: &str, max: usize, what: &str) -> Result<String> {
    let t = text.trim();
    if t.is_empty() {
        return Err(LibraryError::Invalid(format!("{what} cannot be empty")));
    }
    if t.chars().count() > max {
        return Err(LibraryError::Invalid(format!("{what} is longer than {max} characters")));
    }
    Ok(t.to_string())
}

// ---------------------------------------------------------------------------
// Contributions
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct NewContribution {
    pub experience_id: Option<Uuid>,
    pub project_id: Option<Uuid>,
    pub kind: Option<String>,
    pub text: String,
}

pub async fn create_contribution(pool: &PgPool, user: Uuid, input: NewContribution) -> Result<Contribution> {
    let text = clean_text(&input.text, 2000, "The contribution")?;
    let kind = input.kind.unwrap_or_else(|| "contribution".into());
    if !CONTRIBUTION_KINDS.contains(&kind.as_str()) {
        return Err(LibraryError::Invalid("kind must be responsibility, achievement or contribution".into()));
    }
    let (asset_type, parent) = match (input.experience_id, input.project_id) {
        (Some(e), None) => ("experience", e),
        (None, Some(p)) => ("project", p),
        _ => return Err(LibraryError::Invalid("Give exactly one of experience_id or project_id".into())),
    };
    require(pool, user, asset_type, parent).await?;
    // Same text under the same parent = the same contribution (no duplicate).
    if let Some(archived) = sibling_with_text(pool, user, input.experience_id, input.project_id, &text, None).await? {
        return Err(LibraryError::Conflict(if archived {
            "This contribution already exists for that record but is archived. Show archived items and restore it.".into()
        } else {
            "This contribution already exists for that record.".into()
        }));
    }
    Ok(sqlx::query_as::<_, Contribution>(&format!(
        "INSERT INTO career_contributions (user_id, profile_id, experience_id, project_id, kind, text, source, display_order)
         SELECT $1, p.id, $2, $3, $4, $5, 'manual',
                COALESCE((SELECT MAX(display_order) + 1 FROM career_contributions
                          WHERE experience_id = $2 OR project_id = $3), 0)
         FROM user_profiles p WHERE p.user_id = $1
         RETURNING {CONTRIBUTION_COLUMNS}"
    ))
    .bind(user)
    .bind(input.experience_id)
    .bind(input.project_id)
    .bind(&kind)
    .bind(&text)
    .fetch_one(pool)
    .await?)
}

#[derive(Debug, Deserialize)]
pub struct ContributionUpdate {
    pub kind: Option<String>,
    pub text: Option<String>,
    pub display_order: Option<i32>,
    pub archived: Option<bool>,
}

/// Is there another contribution with `text` under the same parent?
/// `Some(archived)` when there is.
async fn sibling_with_text(
    pool: &PgPool,
    user: Uuid,
    experience_id: Option<Uuid>,
    project_id: Option<Uuid>,
    text: &str,
    except: Option<Uuid>,
) -> Result<Option<bool>> {
    Ok(sqlx::query_scalar::<_, bool>(
        "SELECT archived_at IS NOT NULL FROM career_contributions
         WHERE user_id = $1 AND text = $2 AND (experience_id = $3 OR project_id = $4)
           AND ($5::uuid IS NULL OR id <> $5)
         ORDER BY archived_at NULLS FIRST LIMIT 1",
    )
    .bind(user)
    .bind(text)
    .bind(experience_id)
    .bind(project_id)
    .bind(except)
    .fetch_optional(pool)
    .await?)
}

/// Edit the user's own fact. The contribution keeps its id, tags, tracks,
/// evidence links and variants; approved variants of a changed text go back
/// to draft (database trigger `trg_contribution_text_changed`, migration
/// 202612220001), because they must be re-checked against the new original.
pub async fn update_contribution(pool: &PgPool, user: Uuid, id: Uuid, u: ContributionUpdate) -> Result<Contribution> {
    if let Some(kind) = &u.kind
        && !CONTRIBUTION_KINDS.contains(&kind.as_str())
    {
        return Err(LibraryError::Invalid("kind must be responsibility, achievement or contribution".into()));
    }
    let text = u.text.as_deref().map(|t| clean_text(t, 2000, "The contribution")).transpose()?;
    let (experience_id, project_id, current_text) = sqlx::query_as::<_, (Option<Uuid>, Option<Uuid>, String)>(
        "SELECT experience_id, project_id, text FROM career_contributions WHERE id = $1 AND user_id = $2",
    )
    .bind(id)
    .bind(user)
    .fetch_optional(pool)
    .await?
    .ok_or(LibraryError::NotFound("Contribution not found"))?;
    // A rewording or a restore must not create a second active copy of a line.
    let check_text = text.as_deref().unwrap_or(&current_text);
    if (text.is_some() || u.archived == Some(false))
        && sibling_with_text(pool, user, experience_id, project_id, check_text, Some(id)).await? == Some(false)
    {
        return Err(LibraryError::Conflict("Another contribution of that record already has this text.".into()));
    }
    let row = sqlx::query_as::<_, Contribution>(&format!(
        "UPDATE career_contributions SET
             kind = COALESCE($3, kind),
             text = COALESCE($4, text),
             display_order = COALESCE($5, display_order),
             archived_at = CASE WHEN $6::boolean IS NULL THEN archived_at
                                WHEN $6 THEN COALESCE(archived_at, NOW()) ELSE NULL END,
             updated_at = NOW()
         WHERE id = $1 AND user_id = $2
         RETURNING {CONTRIBUTION_COLUMNS}"
    ))
    .bind(id)
    .bind(user)
    .bind(&u.kind)
    .bind(&text)
    .bind(u.display_order)
    .bind(u.archived)
    .fetch_optional(pool)
    .await?
    .ok_or(LibraryError::NotFound("Contribution not found"))?;
    Ok(row)
}

/// Delete a contribution (its variants, tags, track and evidence links go
/// with it; the employment/project stays).
pub async fn delete_contribution(pool: &PgPool, user: Uuid, id: Uuid) -> Result<()> {
    let n = sqlx::query("DELETE FROM career_contributions WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(user)
        .execute(pool)
        .await?
        .rows_affected();
    if n == 0 { Err(LibraryError::NotFound("Contribution not found")) } else { Ok(()) }
}

// ---------------------------------------------------------------------------
// Tracks
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct TrackInput {
    pub name: Option<String>,
    pub description: Option<String>,
    pub is_default: Option<bool>,
    pub archived: Option<bool>,
    pub display_order: Option<i32>,
}

pub async fn create_track(pool: &PgPool, user: Uuid, input: TrackInput) -> Result<Track> {
    let name = clean_text(input.name.as_deref().unwrap_or(""), 80, "The track name")?;
    let mut tx = pool.begin().await?;
    if input.is_default == Some(true) {
        sqlx::query("UPDATE career_tracks SET is_default = FALSE WHERE user_id = $1 AND is_default").bind(user).execute(&mut *tx).await?;
    }
    let track = sqlx::query_as::<_, Track>(&format!(
        "INSERT INTO career_tracks (user_id, name, description, is_default, display_order)
         VALUES ($1, $2, NULLIF(btrim($3), ''), $4, COALESCE($5, (SELECT COUNT(*)::int FROM career_tracks WHERE user_id = $1)))
         RETURNING {TRACK_COLUMNS}"
    ))
    .bind(user)
    .bind(&name)
    .bind(&input.description)
    .bind(input.is_default.unwrap_or(false))
    .bind(input.display_order)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(track)
}

/// Rename, describe, set as default (one per user) or archive/unarchive.
/// Archiving keeps the track and its memberships; it cannot stay default.
pub async fn update_track(pool: &PgPool, user: Uuid, id: Uuid, input: TrackInput) -> Result<Track> {
    let name = input.name.as_deref().map(|n| clean_text(n, 80, "The track name")).transpose()?;
    let mut tx = pool.begin().await?;
    if input.is_default == Some(true) {
        if input.archived == Some(true) {
            return Err(LibraryError::Invalid("An archived track cannot be the default".into()));
        }
        sqlx::query("UPDATE career_tracks SET is_default = FALSE WHERE user_id = $1 AND is_default AND id <> $2")
            .bind(user)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    let track = sqlx::query_as::<_, Track>(&format!(
        "UPDATE career_tracks SET
             name = COALESCE($3, name),
             description = CASE WHEN $4::text IS NULL THEN description ELSE NULLIF(btrim($4), '') END,
             archived_at = CASE WHEN $6::boolean IS NULL THEN archived_at
                                WHEN $6 THEN COALESCE(archived_at, NOW()) ELSE NULL END,
             is_default = CASE WHEN $6::boolean IS TRUE THEN FALSE ELSE COALESCE($5, is_default) END,
             display_order = COALESCE($7, display_order),
             updated_at = NOW()
         WHERE id = $1 AND user_id = $2
         RETURNING {TRACK_COLUMNS}"
    ))
    .bind(id)
    .bind(user)
    .bind(&name)
    .bind(&input.description)
    .bind(input.is_default)
    .bind(input.archived)
    .bind(input.display_order)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(LibraryError::NotFound("Track not found"))?;
    tx.commit().await?;
    Ok(track)
}

/// Delete a track: only its memberships are removed, never the assets.
pub async fn delete_track(pool: &PgPool, user: Uuid, id: Uuid) -> Result<()> {
    let n = sqlx::query("DELETE FROM career_tracks WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(user)
        .execute(pool)
        .await?
        .rows_affected();
    if n == 0 { Err(LibraryError::NotFound("Track not found")) } else { Ok(()) }
}

/// Add (or change the relevance of) an asset in a track.
pub async fn set_track_item(pool: &PgPool, user: Uuid, track: Uuid, asset_type: &str, asset: Uuid, relevance: Option<&str>) -> Result<()> {
    let relevance = relevance.unwrap_or("primary");
    if !["primary", "secondary"].contains(&relevance) {
        return Err(LibraryError::Invalid("relevance must be primary or secondary".into()));
    }
    if asset_type == "track" {
        return Err(LibraryError::Invalid("A track cannot contain another track".into()));
    }
    require(pool, user, "track", track).await?;
    require(pool, user, asset_type, asset).await?;
    sqlx::query(
        "INSERT INTO career_track_items (track_id, user_id, asset_type, asset_id, relevance) VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (track_id, asset_type, asset_id) DO UPDATE SET relevance = EXCLUDED.relevance",
    )
    .bind(track)
    .bind(user)
    .bind(asset_type)
    .bind(asset)
    .bind(relevance)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn remove_track_item(pool: &PgPool, user: Uuid, track: Uuid, asset_type: &str, asset: Uuid) -> Result<()> {
    sqlx::query("DELETE FROM career_track_items WHERE track_id = $1 AND user_id = $2 AND asset_type = $3 AND asset_id = $4")
        .bind(track)
        .bind(user)
        .bind(asset_type)
        .bind(asset)
        .execute(pool)
        .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Tags
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct TagInput {
    pub category: Option<String>,
    pub name: Option<String>,
}

fn category(c: Option<&str>) -> Result<String> {
    let c = c.unwrap_or("other").trim().to_ascii_lowercase();
    if TAG_CATEGORIES.contains(&c.as_str()) { Ok(c) } else { Err(LibraryError::Invalid(format!("Unknown tag category '{c}'"))) }
}

/// Create a tag, or return the existing one with the same category and name
/// (case-insensitive) — tags are never duplicated.
pub async fn create_tag(pool: &PgPool, user: Uuid, input: TagInput) -> Result<Tag> {
    let category = category(input.category.as_deref())?;
    let name = clean_text(input.name.as_deref().unwrap_or(""), 80, "The tag name")?;
    Ok(sqlx::query_as::<_, Tag>(
        "WITH ins AS (
             INSERT INTO career_tags (user_id, category, name) VALUES ($1, $2, $3)
             ON CONFLICT (user_id, category, lower(name)) DO NOTHING
             RETURNING id, category, name)
         SELECT id, category, name, 0::bigint AS usage FROM ins
         UNION ALL
         SELECT t.id, t.category, t.name, (SELECT COUNT(*) FROM career_tag_links l WHERE l.tag_id = t.id)
         FROM career_tags t WHERE t.user_id = $1 AND t.category = $2 AND lower(t.name) = lower($3)
         LIMIT 1",
    )
    .bind(user)
    .bind(&category)
    .bind(&name)
    .fetch_one(pool)
    .await?)
}

pub async fn update_tag(pool: &PgPool, user: Uuid, id: Uuid, input: TagInput) -> Result<Tag> {
    let category = input.category.as_deref().map(|c| category(Some(c))).transpose()?;
    let name = input.name.as_deref().map(|n| clean_text(n, 80, "The tag name")).transpose()?;
    sqlx::query_as::<_, Tag>(
        "UPDATE career_tags t SET category = COALESCE($3, t.category), name = COALESCE($4, t.name)
         WHERE t.id = $1 AND t.user_id = $2
         RETURNING t.id, t.category, t.name, (SELECT COUNT(*) FROM career_tag_links l WHERE l.tag_id = t.id) AS usage",
    )
    .bind(id)
    .bind(user)
    .bind(&category)
    .bind(&name)
    .fetch_optional(pool)
    .await?
    .ok_or(LibraryError::NotFound("Tag not found"))
}

pub async fn delete_tag(pool: &PgPool, user: Uuid, id: Uuid) -> Result<()> {
    let n = sqlx::query("DELETE FROM career_tags WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(user)
        .execute(pool)
        .await?
        .rows_affected();
    if n == 0 { Err(LibraryError::NotFound("Tag not found")) } else { Ok(()) }
}

pub async fn link_tag(pool: &PgPool, user: Uuid, tag: Uuid, asset_type: &str, asset: Uuid) -> Result<()> {
    let tag_owned = sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM career_tags WHERE id = $1 AND user_id = $2)")
        .bind(tag)
        .bind(user)
        .fetch_one(pool)
        .await?;
    if !tag_owned {
        return Err(LibraryError::NotFound("Tag not found"));
    }
    require(pool, user, asset_type, asset).await?;
    sqlx::query(
        "INSERT INTO career_tag_links (tag_id, user_id, asset_type, asset_id) VALUES ($1, $2, $3, $4)
         ON CONFLICT DO NOTHING",
    )
    .bind(tag)
    .bind(user)
    .bind(asset_type)
    .bind(asset)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn unlink_tag(pool: &PgPool, user: Uuid, tag: Uuid, asset_type: &str, asset: Uuid) -> Result<()> {
    sqlx::query("DELETE FROM career_tag_links WHERE tag_id = $1 AND user_id = $2 AND asset_type = $3 AND asset_id = $4")
        .bind(tag)
        .bind(user)
        .bind(asset_type)
        .bind(asset)
        .execute(pool)
        .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Evidence links (existing career_evidence rows → assets)
// ---------------------------------------------------------------------------

pub async fn link_evidence(pool: &PgPool, user: Uuid, evidence: Uuid, asset_type: &str, asset: Uuid) -> Result<()> {
    if matches!(asset_type, "evidence" | "track") {
        return Err(LibraryError::Invalid("Evidence supports career records and contributions only".into()));
    }
    require(pool, user, "evidence", evidence).await?;
    require(pool, user, asset_type, asset).await?;
    sqlx::query(
        "INSERT INTO career_evidence_links (evidence_id, user_id, asset_type, asset_id) VALUES ($1, $2, $3, $4)
         ON CONFLICT DO NOTHING",
    )
    .bind(evidence)
    .bind(user)
    .bind(asset_type)
    .bind(asset)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn unlink_evidence(pool: &PgPool, user: Uuid, evidence: Uuid, asset_type: &str, asset: Uuid) -> Result<()> {
    sqlx::query("DELETE FROM career_evidence_links WHERE evidence_id = $1 AND user_id = $2 AND asset_type = $3 AND asset_id = $4")
        .bind(evidence)
        .bind(user)
        .bind(asset_type)
        .bind(asset)
        .execute(pool)
        .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Presentation variants
// ---------------------------------------------------------------------------

static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+(?:[.,]\d+)*").expect("valid regex"));
static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z][A-Za-z0-9+#./-]*").expect("valid regex"));

/// Deterministic check of a wording against the original contribution and
/// its record (`context`). Returns (notes, blocking): numbers that are not
/// in the original block approval; technical-looking terms that appear
/// nowhere in the original or its record are reported for review.
pub fn check_variant(original: &str, context: &str, variant: &str) -> (Vec<String>, bool) {
    let mut notes = Vec::new();
    let numbers: Vec<&str> = NUMBER.find_iter(variant).map(|m| m.as_str()).filter(|n| !original.contains(n)).collect();
    let blocking = !numbers.is_empty();
    if blocking {
        notes.push(format!("Numbers not in the original: {}. Remove them or add them to the original fact first.", numbers.join(", ")));
    }
    let known = format!("{original} {context}").to_lowercase();
    let mut terms: Vec<String> = Vec::new();
    for sentence in variant.split(['.', ';', '\n']) {
        for (i, m) in WORD.find_iter(sentence).enumerate() {
            let w = m.as_str().trim_end_matches(['.', '/', '-']);
            let technical = w.chars().skip(1).any(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || "+#.".contains(c))
                || (i > 0 && w.chars().next().is_some_and(|c| c.is_ascii_uppercase()));
            if technical && w.len() > 1 && !known.contains(&w.to_lowercase()) && !terms.iter().any(|t| t.eq_ignore_ascii_case(w)) {
                terms.push(w.to_string());
            }
        }
    }
    if !terms.is_empty() {
        notes.push(format!("Terms not found in the original or its record: {}. Keep them only if they are true.", terms.join(", ")));
    }
    (notes, blocking)
}

/// Original text plus its record's descriptive fields (for checks/prompts).
async fn contribution_context(pool: &PgPool, user: Uuid, id: Uuid) -> Result<(String, String)> {
    sqlx::query_as::<_, (String, Option<String>)>(
        "SELECT c.text,
                concat_ws(' ', w.company_name, w.job_title, w.description, p.name, p.role, p.description,
                          array_to_string(p.technologies, ' '), p.outcomes)
         FROM career_contributions c
         LEFT JOIN work_experiences w ON w.id = c.experience_id
         LEFT JOIN projects p ON p.id = c.project_id
         WHERE c.id = $1 AND c.user_id = $2",
    )
    .bind(id)
    .bind(user)
    .fetch_optional(pool)
    .await?
    .map(|(t, c)| (t, c.unwrap_or_default()))
    .ok_or(LibraryError::NotFound("Contribution not found"))
}

#[derive(Debug, Deserialize)]
pub struct VariantInput {
    pub angle: Option<String>,
    pub text: Option<String>,
    pub track_id: Option<Uuid>,
    /// User-written variants may be approved on save (the user is the author).
    #[serde(default)]
    pub approve: bool,
}

#[allow(clippy::too_many_arguments)]
async fn insert_variant(
    pool: &PgPool,
    user: Uuid,
    contribution: Uuid,
    angle: &str,
    text: &str,
    origin: &str,
    track: Option<Uuid>,
    model: Option<&str>,
    notes: &[String],
    approve: bool,
) -> Result<Variant> {
    if let Some(t) = track {
        require(pool, user, "track", t).await?;
    }
    Ok(sqlx::query_as::<_, Variant>(&format!(
        "INSERT INTO contribution_variants (user_id, contribution_id, angle, text, origin, status, track_id, model, review_notes, approved_at)
         VALUES ($1, $2, $3, $4, $5, CASE WHEN $9 THEN 'approved' ELSE 'draft' END, $6, $7, $8, CASE WHEN $9 THEN NOW() END)
         RETURNING {VARIANT_COLUMNS}"
    ))
    .bind(user)
    .bind(contribution)
    .bind(angle)
    .bind(text)
    .bind(origin)
    .bind(track)
    .bind(model)
    .bind(notes)
    .bind(approve)
    .fetch_one(pool)
    .await?)
}

/// A wording written by the user.
pub async fn create_variant(pool: &PgPool, user: Uuid, contribution: Uuid, input: VariantInput) -> Result<Variant> {
    let angle = clean_text(input.angle.as_deref().unwrap_or(""), 80, "The angle")?;
    let text = clean_text(input.text.as_deref().unwrap_or(""), 2000, "The wording")?;
    let (original, context) = contribution_context(pool, user, contribution).await?;
    let (notes, blocking) = check_variant(&original, &context, &text);
    if input.approve && blocking {
        return Err(LibraryError::Invalid(notes.join(" ")));
    }
    insert_variant(pool, user, contribution, &angle, &text, "user", input.track_id, None, &notes, input.approve).await
}

const VARIANT_PROMPT: &str = "You rephrase ONE verified career contribution for a given angle (for example backend, data engineering, automation). Return JSON only.\n\
Rules:\n\
1. Describe the same work. Do not add achievements, metrics, numbers, technologies, tools, team sizes, dates or outcomes that are not in the original or its context.\n\
2. Keep every number exactly as in the original, or leave it out.\n\
3. One resume bullet, at most 35 words, starting with a past-tense verb.";

/// An AI draft for an angle. Always saved as a draft; never approved here.
pub async fn draft_variant(pool: &PgPool, cfg: &OllamaConfig, user: Uuid, contribution: Uuid, input: VariantInput) -> Result<Variant> {
    let angle = clean_text(input.angle.as_deref().unwrap_or(""), 80, "The angle")?;
    let (original, context) = contribution_context(pool, user, contribution).await?;
    let prompt = format!(
        "<angle>{angle}</angle>\n<original>{original}</original>\n<context>{}</context>\n\nRewrite the original for the angle.",
        crate::jobs::text::truncate(&context, 2000)
    );
    let schema = json!({ "type": "object", "properties": { "text": { "type": "string" } }, "required": ["text"] });
    let content = ollama::chat_json(cfg, VARIANT_PROMPT, &prompt, &schema).await.map_err(LibraryError::Ai)?;
    let value = extract_json(&content).map_err(|e| LibraryError::Ai(OllamaError::BadResponse(e)))?;
    let text = value.get("text").and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty())
        .ok_or_else(|| LibraryError::Ai(OllamaError::BadResponse("The AI returned no wording".into())))?;
    let text: String = text.chars().take(2000).collect();
    let (mut notes, _) = check_variant(&original, &context, &text);
    notes.insert(0, "AI draft — compare it with the original before approving.".into());
    let model = if cfg.model.is_empty() { None } else { Some(cfg.model.as_str()) };
    insert_variant(pool, user, contribution, &angle, &text, "ai", input.track_id, model, &notes, false).await
}

/// Edit a variant's wording/angle/track. Any edit returns it to draft and
/// re-runs the checks.
pub async fn update_variant(pool: &PgPool, user: Uuid, id: Uuid, input: VariantInput) -> Result<Variant> {
    let contribution = sqlx::query_scalar::<_, Uuid>("SELECT contribution_id FROM contribution_variants WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(user)
        .fetch_optional(pool)
        .await?
        .ok_or(LibraryError::NotFound("Variant not found"))?;
    let angle = input.angle.as_deref().map(|a| clean_text(a, 80, "The angle")).transpose()?;
    let text = input.text.as_deref().map(|t| clean_text(t, 2000, "The wording")).transpose()?;
    if let Some(t) = input.track_id {
        require(pool, user, "track", t).await?;
    }
    let (original, context) = contribution_context(pool, user, contribution).await?;
    let current = sqlx::query_scalar::<_, String>("SELECT text FROM contribution_variants WHERE id = $1").bind(id).fetch_one(pool).await?;
    let (notes, _) = check_variant(&original, &context, text.as_deref().unwrap_or(&current));
    Ok(sqlx::query_as::<_, Variant>(&format!(
        "UPDATE contribution_variants SET angle = COALESCE($3, angle), text = COALESCE($4, text),
                track_id = COALESCE($5, track_id), review_notes = $6, status = 'draft', approved_at = NULL, updated_at = NOW()
         WHERE id = $1 AND user_id = $2 RETURNING {VARIANT_COLUMNS}"
    ))
    .bind(id)
    .bind(user)
    .bind(&angle)
    .bind(&text)
    .bind(input.track_id)
    .bind(&notes)
    .fetch_one(pool)
    .await?)
}

/// Approve (after the blocking checks pass) or reject a variant.
pub async fn decide_variant(pool: &PgPool, user: Uuid, id: Uuid, approve: bool) -> Result<Variant> {
    let (contribution, text) = sqlx::query_as::<_, (Uuid, String)>(
        "SELECT contribution_id, text FROM contribution_variants WHERE id = $1 AND user_id = $2",
    )
    .bind(id)
    .bind(user)
    .fetch_optional(pool)
    .await?
    .ok_or(LibraryError::NotFound("Variant not found"))?;
    if approve {
        let (original, context) = contribution_context(pool, user, contribution).await?;
        let (notes, blocking) = check_variant(&original, &context, &text);
        if blocking {
            return Err(LibraryError::Invalid(notes.join(" ")));
        }
    }
    Ok(sqlx::query_as::<_, Variant>(&format!(
        "UPDATE contribution_variants SET status = $3, approved_at = CASE WHEN $3 = 'approved' THEN NOW() END, updated_at = NOW()
         WHERE id = $1 AND user_id = $2 RETURNING {VARIANT_COLUMNS}"
    ))
    .bind(id)
    .bind(user)
    .bind(if approve { "approved" } else { "rejected" })
    .fetch_one(pool)
    .await?)
}

pub async fn delete_variant(pool: &PgPool, user: Uuid, id: Uuid) -> Result<()> {
    let n = sqlx::query("DELETE FROM contribution_variants WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(user)
        .execute(pool)
        .await?
        .rows_affected();
    if n == 0 { Err(LibraryError::NotFound("Variant not found")) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::check_variant;

    #[test]
    fn variants_cannot_add_numbers_and_new_terms_are_flagged() {
        let original = "Automated nightly ETL jobs moving claims data into PostgreSQL, cutting manual work by 60%";
        let (notes, blocking) = check_variant(original, "Data engineer at MedCo", "Built automated PostgreSQL ETL pipelines that cut manual work by 60%");
        assert!(!blocking, "{notes:?}");
        assert!(notes.is_empty(), "{notes:?}");
        let (notes, blocking) = check_variant(original, "", "Automated ETL for 40 hospitals using Kafka, cutting manual work by 60%");
        assert!(blocking);
        assert!(notes[0].contains("40"));
        assert!(notes.iter().any(|n| n.contains("Kafka")), "{notes:?}");
    }
}
