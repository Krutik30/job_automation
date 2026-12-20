//! Resume Blueprints: reusable defaults for a kind of resume (track,
//! section order, limits, preferred/excluded assets and tags, preferred
//! variant angle). Blueprints are preferences, never mandatory filters: a
//! job's selection can override every one of them. They reference career
//! assets; they never copy them.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use super::Settings;
use crate::library::{self, LibraryError};

type Result<T> = std::result::Result<T, LibraryError>;

pub const ITEM_TYPES: &[&str] = &["experience", "project", "skill", "education", "certification", "contribution", "tag"];
pub const MAX_ITEMS: usize = 300;

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct BlueprintItem {
    pub asset_type: String,
    pub asset_id: Uuid,
    /// prefer | exclude
    pub preference: String,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Blueprint {
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub track_id: Option<Uuid>,
    pub section_order: Vec<String>,
    pub max_experiences: i16,
    pub max_bullets_per_experience: i16,
    pub max_projects: i16,
    pub max_skills: i16,
    pub target_pages: i16,
    pub preferred_angle: Option<String>,
    pub use_approved_variants: bool,
    pub ai_tailoring: bool,
    pub is_default: bool,
    pub archived_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[sqlx(skip)]
    pub items: Vec<BlueprintItem>,
}

impl Blueprint {
    pub fn settings(&self) -> Settings {
        let u = |v: i16| v.clamp(0, 255) as u8;
        Settings {
            section_order: self.section_order.clone(),
            max_experiences: u(self.max_experiences),
            max_bullets_per_experience: u(self.max_bullets_per_experience),
            max_projects: u(self.max_projects),
            max_skills: u(self.max_skills),
            target_pages: u(self.target_pages),
            preferred_angle: self.preferred_angle.clone(),
            use_approved_variants: self.use_approved_variants,
            ai_tailoring: self.ai_tailoring,
        }
    }
}

const COLUMNS: &str = "id, name, description, track_id, section_order, max_experiences, max_bullets_per_experience, \
    max_projects, max_skills, target_pages, preferred_angle, use_approved_variants, ai_tailoring, is_default, \
    archived_at, created_at, updated_at";

/// Full blueprint as sent by the client (create, and `PUT` which replaces
/// the settings). Omitted settings take the defaults.
#[derive(Debug, Deserialize)]
pub struct BlueprintInput {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub track_id: Option<Uuid>,
    /// Missing settings take their defaults (`Settings` is `serde(default)`).
    #[serde(flatten)]
    pub settings: Settings,
    #[serde(default)]
    pub is_default: bool,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub items: Vec<BlueprintItem>,
}

async fn attach_items(pool: &PgPool, user: Uuid, mut list: Vec<Blueprint>) -> Result<Vec<Blueprint>> {
    let ids: Vec<Uuid> = list.iter().map(|b| b.id).collect();
    let rows = sqlx::query_as::<_, (Uuid, String, Uuid, String)>(
        "SELECT blueprint_id, asset_type, asset_id, preference FROM resume_blueprint_items
         WHERE user_id = $1 AND blueprint_id = ANY($2) ORDER BY created_at",
    )
    .bind(user)
    .bind(&ids)
    .fetch_all(pool)
    .await?;
    for (bid, asset_type, asset_id, preference) in rows {
        if let Some(b) = list.iter_mut().find(|b| b.id == bid) {
            b.items.push(BlueprintItem { asset_type, asset_id, preference });
        }
    }
    Ok(list)
}

pub async fn list(pool: &PgPool, user: Uuid) -> Result<Vec<Blueprint>> {
    let list = sqlx::query_as::<_, Blueprint>(&format!(
        "SELECT {COLUMNS} FROM resume_blueprints WHERE user_id = $1
         ORDER BY archived_at NULLS FIRST, is_default DESC, lower(name) LIMIT 200"
    ))
    .bind(user)
    .fetch_all(pool)
    .await?;
    attach_items(pool, user, list).await
}

pub async fn get(pool: &PgPool, user: Uuid, id: Uuid) -> Result<Blueprint> {
    let b = sqlx::query_as::<_, Blueprint>(&format!("SELECT {COLUMNS} FROM resume_blueprints WHERE id = $1 AND user_id = $2"))
        .bind(id)
        .bind(user)
        .fetch_optional(pool)
        .await?
        .ok_or(LibraryError::NotFound("Blueprint not found"))?;
    Ok(attach_items(pool, user, vec![b]).await?.remove(0))
}

/// The user's default blueprint, if any (not archived).
pub async fn default_for(pool: &PgPool, user: Uuid) -> Result<Option<Blueprint>> {
    let id = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM resume_blueprints WHERE user_id = $1 AND is_default AND archived_at IS NULL",
    )
    .bind(user)
    .fetch_optional(pool)
    .await?;
    match id {
        Some(id) => Ok(Some(get(pool, user, id).await?)),
        None => Ok(None),
    }
}

async fn validate(pool: &PgPool, user: Uuid, input: &BlueprintInput) -> Result<(String, Option<String>)> {
    let name = input.name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(LibraryError::Invalid("The blueprint name must be 1-80 characters".into()));
    }
    let description = input.description.as_deref().map(str::trim).filter(|d| !d.is_empty()).map(str::to_string);
    if description.as_deref().is_some_and(|d| d.chars().count() > 2000) {
        return Err(LibraryError::Invalid("The description is longer than 2000 characters".into()));
    }
    input.settings.validate().map_err(LibraryError::Invalid)?;
    if input.is_default && input.archived {
        return Err(LibraryError::Invalid("An archived blueprint cannot be the default".into()));
    }
    if let Some(t) = input.track_id
        && !library::owns(pool, user, "track", t).await?
    {
        return Err(LibraryError::NotFound("Track not found"));
    }
    if input.items.len() > MAX_ITEMS {
        return Err(LibraryError::Invalid(format!("A blueprint can have at most {MAX_ITEMS} preferences")));
    }
    for item in &input.items {
        if !ITEM_TYPES.contains(&item.asset_type.as_str()) {
            return Err(LibraryError::Invalid(format!("Unknown asset type '{}'", item.asset_type)));
        }
        if !["prefer", "exclude"].contains(&item.preference.as_str()) {
            return Err(LibraryError::Invalid("preference must be prefer or exclude".into()));
        }
        let owned = if item.asset_type == "tag" {
            sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM career_tags WHERE id = $1 AND user_id = $2)")
                .bind(item.asset_id)
                .bind(user)
                .fetch_one(pool)
                .await?
        } else {
            library::owns(pool, user, &item.asset_type, item.asset_id).await?
        };
        if !owned {
            return Err(LibraryError::NotFound("Career record not found"));
        }
    }
    Ok((name.to_string(), description))
}

async fn write_items(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, user: Uuid, id: Uuid, items: &[BlueprintItem]) -> Result<()> {
    sqlx::query("DELETE FROM resume_blueprint_items WHERE blueprint_id = $1 AND user_id = $2")
        .bind(id)
        .bind(user)
        .execute(&mut **tx)
        .await?;
    for item in items {
        sqlx::query(
            "INSERT INTO resume_blueprint_items (blueprint_id, user_id, asset_type, asset_id, preference)
             VALUES ($1, $2, $3, $4, $5)
             ON CONFLICT (blueprint_id, asset_type, asset_id) DO UPDATE SET preference = EXCLUDED.preference",
        )
        .bind(id)
        .bind(user)
        .bind(&item.asset_type)
        .bind(item.asset_id)
        .bind(&item.preference)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

async fn clear_default(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, user: Uuid, except: Option<Uuid>) -> Result<()> {
    sqlx::query("UPDATE resume_blueprints SET is_default = FALSE WHERE user_id = $1 AND is_default AND ($2::uuid IS NULL OR id <> $2)")
        .bind(user)
        .bind(except)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

pub async fn create(pool: &PgPool, user: Uuid, input: BlueprintInput) -> Result<Blueprint> {
    let (name, description) = validate(pool, user, &input).await?;
    let s = &input.settings;
    let mut tx = pool.begin().await?;
    if input.is_default {
        clear_default(&mut tx, user, None).await?;
    }
    let id = sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO resume_blueprints (user_id, name, description, track_id, section_order, max_experiences,
                max_bullets_per_experience, max_projects, max_skills, target_pages, preferred_angle,
                use_approved_variants, ai_tailoring, is_default, archived_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, NULLIF(btrim($11), ''), $12, $13, $14,
                 CASE WHEN $15 THEN NOW() END)
         RETURNING id",
    )
    .bind(user)
    .bind(&name)
    .bind(&description)
    .bind(input.track_id)
    .bind(&s.section_order)
    .bind(s.max_experiences as i16)
    .bind(s.max_bullets_per_experience as i16)
    .bind(s.max_projects as i16)
    .bind(s.max_skills as i16)
    .bind(s.target_pages as i16)
    .bind(&s.preferred_angle)
    .bind(s.use_approved_variants)
    .bind(s.ai_tailoring)
    .bind(input.is_default)
    .bind(input.archived)
    .fetch_one(&mut *tx)
    .await?;
    write_items(&mut tx, user, id, &input.items).await?;
    tx.commit().await?;
    get(pool, user, id).await
}

/// Replace a blueprint's settings and preferences (archive / unarchive and
/// default included). Selections already saved for jobs are not changed.
pub async fn update(pool: &PgPool, user: Uuid, id: Uuid, input: BlueprintInput) -> Result<Blueprint> {
    let (name, description) = validate(pool, user, &input).await?;
    let s = &input.settings;
    let mut tx = pool.begin().await?;
    if input.is_default {
        clear_default(&mut tx, user, Some(id)).await?;
    }
    let n = sqlx::query(
        "UPDATE resume_blueprints SET name = $3, description = $4, track_id = $5, section_order = $6,
                max_experiences = $7, max_bullets_per_experience = $8, max_projects = $9, max_skills = $10,
                target_pages = $11, preferred_angle = NULLIF(btrim($12), ''), use_approved_variants = $13,
                ai_tailoring = $14, is_default = $15,
                archived_at = CASE WHEN $16 THEN COALESCE(archived_at, NOW()) ELSE NULL END,
                updated_at = NOW()
         WHERE id = $1 AND user_id = $2",
    )
    .bind(id)
    .bind(user)
    .bind(&name)
    .bind(&description)
    .bind(input.track_id)
    .bind(&s.section_order)
    .bind(s.max_experiences as i16)
    .bind(s.max_bullets_per_experience as i16)
    .bind(s.max_projects as i16)
    .bind(s.max_skills as i16)
    .bind(s.target_pages as i16)
    .bind(&s.preferred_angle)
    .bind(s.use_approved_variants)
    .bind(s.ai_tailoring)
    .bind(input.is_default)
    .bind(input.archived)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if n == 0 {
        return Err(LibraryError::NotFound("Blueprint not found"));
    }
    write_items(&mut tx, user, id, &input.items).await?;
    tx.commit().await?;
    get(pool, user, id).await
}

/// Copy a blueprint (settings and preferences) under a new unique name.
pub async fn duplicate(pool: &PgPool, user: Uuid, id: Uuid) -> Result<Blueprint> {
    let source = get(pool, user, id).await?;
    let mut name = String::new();
    for n in 1..=50 {
        let base: String = source.name.chars().take(64).collect();
        let candidate = if n == 1 { format!("{base} (copy)") } else { format!("{base} (copy {n})") };
        let taken = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM resume_blueprints WHERE user_id = $1 AND lower(name) = lower($2))",
        )
        .bind(user)
        .bind(&candidate)
        .fetch_one(pool)
        .await?;
        if !taken {
            name = candidate;
            break;
        }
    }
    if name.is_empty() {
        return Err(LibraryError::Conflict("Too many copies of this blueprint; rename one first.".into()));
    }
    let input = BlueprintInput {
        name,
        description: source.description.clone(),
        track_id: source.track_id,
        settings: source.settings(),
        is_default: false,
        archived: false,
        items: source.items.clone(),
    };
    create(pool, user, input).await
}

/// Delete a blueprint. Job selections and resume versions that used it keep
/// their own settings and snapshots (`blueprint_id` becomes NULL).
pub async fn delete(pool: &PgPool, user: Uuid, id: Uuid) -> Result<()> {
    let n = sqlx::query("DELETE FROM resume_blueprints WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(user)
        .execute(pool)
        .await?
        .rows_affected();
    if n == 0 { Err(LibraryError::NotFound("Blueprint not found")) } else { Ok(()) }
}
