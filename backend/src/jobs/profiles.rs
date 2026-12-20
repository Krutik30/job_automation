//! Job search profiles (Milestone 1).
//!
//! A search profile is a named, independent search configuration
//! ("Backend Engineer", "Data Engineer"...). Running a profile goes through
//! the existing search engine ([`super::search`]):
//!
//! - [`build`] turns the profile into the engine's [`SearchPreferences`]
//!   (feeds, locations, work modes, exclusions, limits, search terms) plus a
//!   [`ProfileCriteria`] filter for what the legacy preferences cannot
//!   express (title matching, phrases, employment type, experience, salary);
//! - every saved job the profile matched is linked in
//!   `job_search_profile_matches` with the terms that matched;
//! - the run row records the profile id, name and criteria snapshot.
//!
//! The single-row `job_search_preferences` and its API are untouched and keep
//! driving the quick "Search Now" panel.
//!
//! Skills in a profile are search terms with a classification. They are not
//! career records: the career `skills` table stays the source of truth for
//! professional (resume) skills, and `in_career_profile` only reports whether
//! a profile skill is also backed there.
//!
//! Scheduling ([`spawn_scheduler`]) is an in-process Tokio loop; schedules
//! only run while the backend process is running.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{FromRow, PgPool};
use std::{fmt, time::Duration};
use uuid::Uuid;

use super::{
    analysis, fit,
    search::{self, RunProfile, SearchPreferences, StartError},
    skills,
    sources::{self, SourcePosting},
    text::contains_term,
};

pub const SKILL_CLASSIFICATIONS: &[&str] = &["demonstrated", "needs_strengthening", "learning", "interested"];
pub const EMPLOYMENT_TYPES: &[&str] = &["full_time", "part_time", "contract", "internship"];
pub const EXPERIENCE_MODES: &[&str] = &["any", "profile", "manual"];
pub const WORK_MODES: &[&str] = &["remote", "hybrid", "onsite"];

const MAX_LIST_ITEMS: usize = 25;
const MAX_ITEM_CHARS: usize = 100;
const MAX_SKILLS: usize = 60;
const MAX_SEARCH_TERMS: usize = 40;
const MAX_DESCRIPTION_CHARS: usize = 1_000;
/// With `experience_mode = profile`, jobs asking up to this many years more
/// than your dated work history are still shown (stretch roles).
const PROFILE_EXPERIENCE_STRETCH: f32 = 1.0;
const SCHEDULER_TICK: Duration = Duration::from_secs(60);
const SCHEDULER_START_DELAY: Duration = Duration::from_secs(30);

// ---------------------------------------------------------------------------
// Model
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileSkill {
    pub name: String,
    #[serde(default)]
    pub category: Option<String>,
    /// demonstrated | needs_strengthening | learning | interested
    pub classification: String,
}

/// Create / full-replace request body. Omitted fields take the defaults.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ProfileInput {
    pub name: String,
    pub description: Option<String>,
    pub enabled: bool,
    pub job_titles: Vec<String>,
    pub title_synonyms: Vec<String>,
    pub include_keywords: Vec<String>,
    pub exact_phrases: Vec<String>,
    pub exclude_keywords: Vec<String>,
    pub skills: Vec<ProfileSkill>,
    pub domain_tags: Vec<String>,
    pub locations: Vec<String>,
    pub work_modes: Vec<String>,
    pub employment_types: Vec<String>,
    pub experience_mode: String,
    pub min_experience_years: Option<f32>,
    pub max_experience_years: Option<f32>,
    pub salary_min: Option<i64>,
    pub salary_currency: Option<String>,
    pub preferred_companies: Vec<String>,
    pub excluded_companies: Vec<String>,
    pub enabled_sources: Vec<String>,
    pub max_results_per_source: i32,
    pub max_age_days: i32,
    pub auto_analyze: bool,
    pub schedule_enabled: bool,
    pub schedule_interval_hours: i32,
    /// india | global | all. `None` keeps the current scope (new profiles:
    /// `india`).
    pub discovery_scope: Option<String>,
}

impl Default for ProfileInput {
    /// Mirrors the column defaults in the migration.
    fn default() -> Self {
        Self {
            name: String::new(),
            description: None,
            enabled: true,
            job_titles: Vec::new(),
            title_synonyms: Vec::new(),
            include_keywords: Vec::new(),
            exact_phrases: Vec::new(),
            exclude_keywords: Vec::new(),
            skills: Vec::new(),
            domain_tags: Vec::new(),
            locations: Vec::new(),
            work_modes: Vec::new(),
            employment_types: Vec::new(),
            experience_mode: "any".into(),
            min_experience_years: None,
            max_experience_years: None,
            salary_min: None,
            salary_currency: None,
            preferred_companies: Vec::new(),
            excluded_companies: Vec::new(),
            enabled_sources: sources::FEED_SOURCES.iter().map(|s| s.to_string()).collect(),
            max_results_per_source: 50,
            max_age_days: 30,
            auto_analyze: true,
            schedule_enabled: false,
            schedule_interval_hours: 12,
            discovery_scope: None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SkillView {
    pub name: String,
    pub category: Option<String>,
    pub classification: String,
    /// A career skill or project technology with this name exists.
    pub in_career_profile: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SearchProfile {
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub enabled: bool,
    pub job_titles: Vec<String>,
    pub title_synonyms: Vec<String>,
    pub include_keywords: Vec<String>,
    pub exact_phrases: Vec<String>,
    pub exclude_keywords: Vec<String>,
    pub skills: Vec<SkillView>,
    pub domain_tags: Vec<String>,
    pub locations: Vec<String>,
    pub work_modes: Vec<String>,
    pub employment_types: Vec<String>,
    pub experience_mode: String,
    pub min_experience_years: Option<f32>,
    pub max_experience_years: Option<f32>,
    pub salary_min: Option<i64>,
    pub salary_currency: Option<String>,
    pub preferred_companies: Vec<String>,
    pub excluded_companies: Vec<String>,
    pub enabled_sources: Vec<String>,
    pub max_results_per_source: i32,
    pub max_age_days: i32,
    pub auto_analyze: bool,
    pub schedule_enabled: bool,
    pub schedule_interval_hours: i32,
    /// india | global | all
    pub discovery_scope: String,
    pub next_run_at: Option<DateTime<Utc>>,
    pub last_run_at: Option<DateTime<Utc>>,
    pub last_run_id: Option<Uuid>,
    /// running | completed | partial | failed (of the last run).
    pub last_run_status: Option<String>,
    /// Saved jobs this profile has matched.
    pub matched_jobs: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow)]
struct ProfileRow {
    id: Uuid,
    name: String,
    description: Option<String>,
    enabled: bool,
    job_titles: Vec<String>,
    title_synonyms: Vec<String>,
    include_keywords: Vec<String>,
    exact_phrases: Vec<String>,
    exclude_keywords: Vec<String>,
    skills: Value,
    domain_tags: Vec<String>,
    locations: Vec<String>,
    work_modes: Vec<String>,
    employment_types: Vec<String>,
    experience_mode: String,
    min_experience_years: Option<f32>,
    max_experience_years: Option<f32>,
    salary_min: Option<i64>,
    salary_currency: Option<String>,
    preferred_companies: Vec<String>,
    excluded_companies: Vec<String>,
    enabled_sources: Vec<String>,
    max_results_per_source: i32,
    max_age_days: i32,
    auto_analyze: bool,
    schedule_enabled: bool,
    schedule_interval_hours: i32,
    discovery_scope: String,
    next_run_at: Option<DateTime<Utc>>,
    last_run_at: Option<DateTime<Utc>>,
    last_run_id: Option<Uuid>,
    last_run_status: Option<String>,
    matched_jobs: i64,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

const SELECT_PROFILES: &str = "SELECT p.id, p.name, p.description, p.enabled, p.job_titles, p.title_synonyms, \
     p.include_keywords, p.exact_phrases, p.exclude_keywords, p.skills, p.domain_tags, p.locations, \
     p.work_modes, p.employment_types, p.experience_mode, p.min_experience_years, p.max_experience_years, \
     p.salary_min, p.salary_currency, p.preferred_companies, p.excluded_companies, p.enabled_sources, \
     p.max_results_per_source, p.max_age_days, p.auto_analyze, p.schedule_enabled, \
     p.schedule_interval_hours, p.discovery_scope, p.next_run_at, p.last_run_at, p.last_run_id, \
     r.status AS last_run_status, \
     (SELECT COUNT(*) FROM job_search_profile_matches m WHERE m.profile_id = p.id) AS matched_jobs, \
     p.created_at, p.updated_at \
     FROM job_search_profiles p LEFT JOIN job_search_runs r ON r.id = p.last_run_id";

fn same_skill(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim()) || skills::canonical(a).eq_ignore_ascii_case(&skills::canonical(b))
}

fn to_view(row: ProfileRow, career_skills: &[String]) -> SearchProfile {
    let stored: Vec<ProfileSkill> = serde_json::from_value(row.skills).unwrap_or_default();
    SearchProfile {
        id: row.id,
        name: row.name,
        description: row.description,
        enabled: row.enabled,
        job_titles: row.job_titles,
        title_synonyms: row.title_synonyms,
        include_keywords: row.include_keywords,
        exact_phrases: row.exact_phrases,
        exclude_keywords: row.exclude_keywords,
        skills: stored
            .into_iter()
            .map(|s| SkillView {
                in_career_profile: career_skills.iter().any(|c| same_skill(c, &s.name)),
                name: s.name,
                category: s.category,
                classification: s.classification,
            })
            .collect(),
        domain_tags: row.domain_tags,
        locations: row.locations,
        work_modes: row.work_modes,
        employment_types: row.employment_types,
        experience_mode: row.experience_mode,
        min_experience_years: row.min_experience_years,
        max_experience_years: row.max_experience_years,
        salary_min: row.salary_min,
        salary_currency: row.salary_currency,
        preferred_companies: row.preferred_companies,
        excluded_companies: row.excluded_companies,
        enabled_sources: row.enabled_sources,
        max_results_per_source: row.max_results_per_source,
        max_age_days: row.max_age_days,
        auto_analyze: row.auto_analyze,
        schedule_enabled: row.schedule_enabled,
        schedule_interval_hours: row.schedule_interval_hours,
        discovery_scope: row.discovery_scope,
        next_run_at: row.next_run_at,
        last_run_at: row.last_run_at,
        last_run_id: row.last_run_id,
        last_run_status: row.last_run_status,
        matched_jobs: row.matched_jobs,
        created_at: row.created_at,
        updated_at: row.updated_at,
    }
}

impl SearchProfile {
    /// Editable fields as an input (used to duplicate a profile).
    pub fn to_input(&self) -> ProfileInput {
        ProfileInput {
            name: self.name.clone(),
            description: self.description.clone(),
            enabled: self.enabled,
            job_titles: self.job_titles.clone(),
            title_synonyms: self.title_synonyms.clone(),
            include_keywords: self.include_keywords.clone(),
            exact_phrases: self.exact_phrases.clone(),
            exclude_keywords: self.exclude_keywords.clone(),
            skills: self
                .skills
                .iter()
                .map(|s| ProfileSkill {
                    name: s.name.clone(),
                    category: s.category.clone(),
                    classification: s.classification.clone(),
                })
                .collect(),
            domain_tags: self.domain_tags.clone(),
            locations: self.locations.clone(),
            work_modes: self.work_modes.clone(),
            employment_types: self.employment_types.clone(),
            experience_mode: self.experience_mode.clone(),
            min_experience_years: self.min_experience_years,
            max_experience_years: self.max_experience_years,
            salary_min: self.salary_min,
            salary_currency: self.salary_currency.clone(),
            preferred_companies: self.preferred_companies.clone(),
            excluded_companies: self.excluded_companies.clone(),
            enabled_sources: self.enabled_sources.clone(),
            max_results_per_source: self.max_results_per_source,
            max_age_days: self.max_age_days,
            auto_analyze: self.auto_analyze,
            schedule_enabled: self.schedule_enabled,
            schedule_interval_hours: self.schedule_interval_hours,
            discovery_scope: Some(self.discovery_scope.clone()),
        }
    }
}

// ---------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------

fn clean_text_list(label: &str, items: Vec<String>, lowercase: bool) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for item in items {
        let item = item.split_whitespace().collect::<Vec<_>>().join(" ");
        let item = if lowercase { item.to_lowercase() } else { item };
        if item.is_empty() {
            continue;
        }
        if item.chars().count() > MAX_ITEM_CHARS {
            return Err(format!("{label}: each entry may have at most {MAX_ITEM_CHARS} characters."));
        }
        if !out.iter().any(|o| o.eq_ignore_ascii_case(&item)) {
            out.push(item);
        }
    }
    if out.len() > MAX_LIST_ITEMS {
        return Err(format!("{label}: at most {MAX_LIST_ITEMS} entries."));
    }
    Ok(out)
}

fn check_allowed(label: &str, items: &[String], allowed: &[&str]) -> Result<(), String> {
    match items.iter().find(|i| !allowed.contains(&i.as_str())) {
        Some(bad) => Err(format!("{label}: unsupported value '{bad}'. Use: {}.", allowed.join(", "))),
        None => Ok(()),
    }
}

impl ProfileInput {
    /// Trim, de-duplicate and validate. Returns the cleaned input.
    pub fn clean(self) -> Result<ProfileInput, String> {
        let name = self.name.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.is_empty() {
            return Err("Profile name is required.".into());
        }
        if name.chars().count() > 100 {
            return Err("Profile name may have at most 100 characters.".into());
        }
        let description = self.description.map(|d| d.trim().to_string()).filter(|d| !d.is_empty());
        if description.as_ref().is_some_and(|d| d.chars().count() > MAX_DESCRIPTION_CHARS) {
            return Err(format!("Description may have at most {MAX_DESCRIPTION_CHARS} characters."));
        }

        let job_titles = clean_text_list("Job titles", self.job_titles, false)?;
        let title_synonyms = clean_text_list("Alternative titles", self.title_synonyms, false)?;
        let include_keywords = clean_text_list("Include keywords", self.include_keywords, false)?;
        let exact_phrases = clean_text_list("Exact phrases", self.exact_phrases, false)?;
        let exclude_keywords = clean_text_list("Exclude keywords", self.exclude_keywords, false)?;
        let terms = job_titles.len() + title_synonyms.len() + include_keywords.len() + exact_phrases.len();
        if terms == 0 {
            return Err("Add at least one job title, include keyword or exact phrase.".into());
        }
        if terms > MAX_SEARCH_TERMS {
            return Err(format!("A profile may have at most {MAX_SEARCH_TERMS} titles, keywords and phrases in total."));
        }

        let mut skills: Vec<ProfileSkill> = Vec::new();
        for s in self.skills {
            let skill_name = s.name.split_whitespace().collect::<Vec<_>>().join(" ");
            if skill_name.is_empty() {
                continue;
            }
            if skill_name.chars().count() > MAX_ITEM_CHARS {
                return Err(format!("Skill names may have at most {MAX_ITEM_CHARS} characters."));
            }
            let classification = s.classification.trim().to_ascii_lowercase();
            if !SKILL_CLASSIFICATIONS.contains(&classification.as_str()) {
                return Err(format!(
                    "Skill '{skill_name}': classification must be one of {}.",
                    SKILL_CLASSIFICATIONS.join(", ")
                ));
            }
            let category = s.category.map(|c| c.trim().to_string()).filter(|c| !c.is_empty());
            if category.as_ref().is_some_and(|c| c.chars().count() > MAX_ITEM_CHARS) {
                return Err(format!("Skill categories may have at most {MAX_ITEM_CHARS} characters."));
            }
            if !skills.iter().any(|x| x.name.eq_ignore_ascii_case(&skill_name)) {
                skills.push(ProfileSkill { name: skill_name, category, classification });
            }
        }
        if skills.len() > MAX_SKILLS {
            return Err(format!("A profile may have at most {MAX_SKILLS} skills."));
        }

        let work_modes = clean_text_list("Work modes", self.work_modes, true)?;
        check_allowed("Work modes", &work_modes, WORK_MODES)?;
        let employment_types = clean_text_list("Employment types", self.employment_types, true)?;
        check_allowed("Employment types", &employment_types, EMPLOYMENT_TYPES)?;
        let enabled_sources = clean_text_list("Sources", self.enabled_sources, true)?;
        check_allowed("Sources", &enabled_sources, sources::FEED_SOURCES)?;
        if enabled_sources.is_empty() {
            return Err("Enable at least one job source.".into());
        }

        let experience_mode = self.experience_mode.trim().to_ascii_lowercase();
        if !EXPERIENCE_MODES.contains(&experience_mode.as_str()) {
            return Err(format!("experience_mode must be one of {}.", EXPERIENCE_MODES.join(", ")));
        }
        let (min_experience_years, max_experience_years) = if experience_mode == "manual" {
            let valid = |v: Option<f32>| v.is_none_or(|y| y.is_finite() && (0.0..=50.0).contains(&y));
            if !valid(self.min_experience_years) || !valid(self.max_experience_years) {
                return Err("Experience years must be between 0 and 50.".into());
            }
            if self.min_experience_years.is_none() && self.max_experience_years.is_none() {
                return Err("Manual experience filter needs a minimum or maximum.".into());
            }
            if let (Some(min), Some(max)) = (self.min_experience_years, self.max_experience_years) {
                if max < min {
                    return Err("Maximum experience must be greater than or equal to the minimum.".into());
                }
            }
            (self.min_experience_years, self.max_experience_years)
        } else {
            (None, None)
        };

        let salary_currency = self
            .salary_currency
            .map(|c| c.trim().to_ascii_uppercase())
            .filter(|c| !c.is_empty());
        if salary_currency.as_ref().is_some_and(|c| c.len() > 10 || !c.chars().all(|ch| ch.is_ascii_alphabetic())) {
            return Err("Salary currency must be a currency code such as INR or USD.".into());
        }
        if self.salary_min.is_some_and(|v| v < 0) {
            return Err("Minimum salary must be positive.".into());
        }
        if self.salary_min.is_some() && salary_currency.is_none() {
            return Err("Set a currency (e.g. INR) with the minimum salary.".into());
        }

        if !(1..=500).contains(&self.max_results_per_source) {
            return Err("max_results_per_source must be between 1 and 500.".into());
        }
        if !(1..=365).contains(&self.max_age_days) {
            return Err("max_age_days must be between 1 and 365.".into());
        }
        if !(1..=168).contains(&self.schedule_interval_hours) {
            return Err("schedule_interval_hours must be between 1 and 168.".into());
        }
        let discovery_scope = match self.discovery_scope.as_deref().map(|s| s.trim().to_ascii_lowercase()) {
            None => None,
            Some(s) if super::scope::valid(&s) => Some(s),
            Some(_) => return Err("discovery_scope must be india, global or all.".into()),
        };

        Ok(ProfileInput {
            name,
            description,
            enabled: self.enabled,
            job_titles,
            title_synonyms,
            include_keywords,
            exact_phrases,
            exclude_keywords,
            skills,
            domain_tags: clean_text_list("Domain tags", self.domain_tags, false)?,
            locations: clean_text_list("Locations", self.locations, false)?,
            work_modes,
            employment_types,
            experience_mode,
            min_experience_years,
            max_experience_years,
            salary_min: self.salary_min,
            salary_currency: salary_currency.filter(|_| self.salary_min.is_some()),
            preferred_companies: clean_text_list("Preferred companies", self.preferred_companies, false)?,
            excluded_companies: clean_text_list("Excluded companies", self.excluded_companies, false)?,
            enabled_sources,
            max_results_per_source: self.max_results_per_source,
            max_age_days: self.max_age_days,
            auto_analyze: self.auto_analyze,
            schedule_enabled: self.schedule_enabled,
            schedule_interval_hours: self.schedule_interval_hours,
            discovery_scope,
        })
    }
}

// ---------------------------------------------------------------------------
// Persistence
// ---------------------------------------------------------------------------

#[derive(Debug)]
pub enum ProfileError {
    NotFound,
    Invalid(String),
    Conflict(String),
    Start(StartError),
    Db(sqlx::Error),
}

impl From<sqlx::Error> for ProfileError {
    fn from(error: sqlx::Error) -> Self {
        match &error {
            sqlx::Error::Database(db) if db.code().as_deref() == Some("23505") => {
                ProfileError::Conflict("A search profile with this name already exists.".into())
            }
            _ => ProfileError::Db(error),
        }
    }
}

impl fmt::Display for ProfileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProfileError::NotFound => f.write_str("Search profile not found"),
            ProfileError::Invalid(m) | ProfileError::Conflict(m) => f.write_str(m),
            ProfileError::Start(StartError::AlreadyRunning(_)) => f.write_str("A search is already running"),
            ProfileError::Start(StartError::NoSources) => f.write_str("No enabled job sources for this profile (check its sources and Source Management)"),
            ProfileError::Start(StartError::Db(e)) | ProfileError::Db(e) => write!(f, "Database error: {e}"),
        }
    }
}

/// Career skill names and project technologies (for `in_career_profile`).
pub(crate) async fn career_skill_names(pool: &PgPool, user_id: Uuid) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar::<_, String>(
        "SELECT s.name::text FROM skills s JOIN user_profiles u ON u.id = s.profile_id WHERE u.user_id = $1
         UNION
         SELECT t FROM projects p JOIN user_profiles u ON u.id = p.profile_id, unnest(p.technologies) AS t
         WHERE u.user_id = $1 AND t IS NOT NULL",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await
}

/// The user's own search profiles.
pub async fn list(pool: &PgPool, user_id: Uuid) -> Result<Vec<SearchProfile>, sqlx::Error> {
    let rows = sqlx::query_as::<_, ProfileRow>(&format!("{SELECT_PROFILES} WHERE p.user_id = $1 ORDER BY LOWER(p.name)"))
        .bind(user_id)
        .fetch_all(pool)
        .await?;
    let career = career_skill_names(pool, user_id).await?;
    Ok(rows.into_iter().map(|r| to_view(r, &career)).collect())
}

/// One profile of `user_id` (another user's id → NotFound, no IDOR).
pub async fn get(pool: &PgPool, user_id: Uuid, id: Uuid) -> Result<SearchProfile, ProfileError> {
    let row = sqlx::query_as::<_, ProfileRow>(&format!("{SELECT_PROFILES} WHERE p.id = $1 AND p.user_id = $2"))
        .bind(id)
        .bind(user_id)
        .fetch_optional(pool)
        .await?
        .ok_or(ProfileError::NotFound)?;
    let career = career_skill_names(pool, user_id).await?;
    Ok(to_view(row, &career))
}

/// Bind the 26 editable columns in INSERT / UPDATE order.
macro_rules! bind_profile {
    ($query:expr, $p:expr) => {
        $query
            .bind(&$p.name)
            .bind(&$p.description)
            .bind($p.enabled)
            .bind(&$p.job_titles)
            .bind(&$p.title_synonyms)
            .bind(&$p.include_keywords)
            .bind(&$p.exact_phrases)
            .bind(&$p.exclude_keywords)
            .bind(json!($p.skills))
            .bind(&$p.domain_tags)
            .bind(&$p.locations)
            .bind(&$p.work_modes)
            .bind(&$p.employment_types)
            .bind(&$p.experience_mode)
            .bind($p.min_experience_years)
            .bind($p.max_experience_years)
            .bind($p.salary_min)
            .bind(&$p.salary_currency)
            .bind(&$p.preferred_companies)
            .bind(&$p.excluded_companies)
            .bind(&$p.enabled_sources)
            .bind($p.max_results_per_source)
            .bind($p.max_age_days)
            .bind($p.auto_analyze)
            .bind($p.schedule_enabled)
            .bind($p.schedule_interval_hours)
    };
}

pub async fn create(pool: &PgPool, user_id: Uuid, input: ProfileInput) -> Result<SearchProfile, ProfileError> {
    let p = input.clean().map_err(ProfileError::Invalid)?;
    let id = bind_profile!(
        sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO job_search_profiles (
                name, description, enabled, job_titles, title_synonyms, include_keywords,
                exact_phrases, exclude_keywords, skills, domain_tags, locations, work_modes,
                employment_types, experience_mode, min_experience_years, max_experience_years,
                salary_min, salary_currency, preferred_companies, excluded_companies, enabled_sources,
                max_results_per_source, max_age_days, auto_analyze, schedule_enabled,
                schedule_interval_hours, next_run_at, user_id
             ) VALUES (
                $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18,
                $19, $20, $21, $22, $23, $24, $25, $26,
                CASE WHEN $25 THEN NOW() + make_interval(hours => $26) ELSE NULL END, $27
             ) RETURNING id",
        ),
        p
    )
    .bind(user_id)
    .fetch_one(pool)
    .await?;
    set_scope(pool, user_id, id, p.discovery_scope.as_deref()).await?;
    get(pool, user_id, id).await
}

/// Store the scope when one was given (separate statement so the long
/// INSERT/UPDATE above keep their parameter numbering).
async fn set_scope(pool: &PgPool, user_id: Uuid, id: Uuid, scope: Option<&str>) -> Result<(), sqlx::Error> {
    if let Some(scope) = scope {
        sqlx::query("UPDATE job_search_profiles SET discovery_scope = $3 WHERE id = $1 AND user_id = $2")
            .bind(id)
            .bind(user_id)
            .bind(scope)
            .execute(pool)
            .await?;
    }
    Ok(())
}

/// Full replacement of the editable fields. The next scheduled run is kept
/// when the schedule did not change, recomputed when it did, cleared when the
/// schedule is turned off.
pub async fn update(pool: &PgPool, user_id: Uuid, id: Uuid, input: ProfileInput) -> Result<SearchProfile, ProfileError> {
    let p = input.clean().map_err(ProfileError::Invalid)?;
    let updated = bind_profile!(
        sqlx::query(
            "UPDATE job_search_profiles SET
                name = $1, description = $2, enabled = $3, job_titles = $4, title_synonyms = $5,
                include_keywords = $6, exact_phrases = $7, exclude_keywords = $8, skills = $9,
                domain_tags = $10, locations = $11, work_modes = $12, employment_types = $13,
                experience_mode = $14, min_experience_years = $15, max_experience_years = $16,
                salary_min = $17, salary_currency = $18, preferred_companies = $19,
                excluded_companies = $20, enabled_sources = $21, max_results_per_source = $22,
                max_age_days = $23, auto_analyze = $24,
                next_run_at = CASE
                    WHEN NOT $25 THEN NULL
                    WHEN schedule_enabled AND schedule_interval_hours = $26 AND next_run_at IS NOT NULL
                        THEN next_run_at
                    ELSE NOW() + make_interval(hours => $26)
                END,
                schedule_enabled = $25, schedule_interval_hours = $26, updated_at = NOW()
             WHERE id = $27 AND user_id = $28",
        ),
        p
    )
    .bind(id)
    .bind(user_id)
    .execute(pool)
    .await?;
    if updated.rows_affected() == 0 {
        return Err(ProfileError::NotFound);
    }
    set_scope(pool, user_id, id, p.discovery_scope.as_deref()).await?;
    get(pool, user_id, id).await
}

/// Copy with a unique "(copy)" name. The copy's schedule is off so the two
/// profiles do not both run on a timer by accident.
pub async fn duplicate(pool: &PgPool, user_id: Uuid, id: Uuid) -> Result<SearchProfile, ProfileError> {
    let original = get(pool, user_id, id).await?;
    let names: Vec<String> = sqlx::query_scalar::<_, String>("SELECT LOWER(name) FROM job_search_profiles WHERE user_id = $1")
        .bind(user_id)
        .fetch_all(pool)
        .await?;
    let base: String = original.name.chars().take(85).collect();
    let mut name = format!("{base} (copy)");
    let mut n = 2;
    while names.contains(&name.to_lowercase()) {
        name = format!("{base} (copy {n})");
        n += 1;
    }
    let mut input = original.to_input();
    input.name = name;
    input.schedule_enabled = false;
    create(pool, user_id, input).await
}

/// Delete a profile. Its run history is kept (with the profile name
/// snapshot); its job links are removed. Jobs are never deleted.
pub async fn delete(pool: &PgPool, user_id: Uuid, id: Uuid) -> Result<(), ProfileError> {
    let deleted = sqlx::query("DELETE FROM job_search_profiles WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(user_id)
        .execute(pool)
        .await?;
    if deleted.rows_affected() == 0 {
        return Err(ProfileError::NotFound);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Career defaults ("infer from my career profile")
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct CareerSkill {
    pub name: String,
    pub category: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CareerDefaults {
    pub has_profile: bool,
    /// Years of dated work experience (overlaps merged).
    pub total_years: Option<f32>,
    /// Most recent job titles first.
    pub recent_titles: Vec<String>,
    /// Career skills (these are demonstrated skills from your records).
    pub skills: Vec<CareerSkill>,
    pub location: Option<String>,
}

pub async fn career_defaults(pool: &PgPool, user_id: Uuid) -> Result<CareerDefaults, sqlx::Error> {
    let candidate = fit::load_candidate(pool, user_id).await?;
    let mut recent_titles: Vec<String> = Vec::new();
    for e in &candidate.experiences {
        let title = e.job_title.trim().to_string();
        if !title.is_empty() && !recent_titles.iter().any(|t| t.eq_ignore_ascii_case(&title)) {
            recent_titles.push(title);
        }
        if recent_titles.len() >= 5 {
            break;
        }
    }
    Ok(CareerDefaults {
        has_profile: candidate.profile.is_some(),
        total_years: candidate.total_years(),
        recent_titles,
        skills: candidate
            .skills
            .iter()
            .map(|s| CareerSkill { name: s.name.clone(), category: s.category.clone() })
            .collect(),
        location: candidate.profile.as_ref().and_then(|p| p.location.clone()),
    })
}

// ---------------------------------------------------------------------------
// Matching criteria
// ---------------------------------------------------------------------------

/// What a profile adds on top of [`SearchPreferences`] filtering. Stored as
/// the run's `criteria` snapshot.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProfileCriteria {
    pub profile_id: Uuid,
    pub profile_name: String,
    /// Job titles and alternative titles (all words must be in the job title).
    pub titles: Vec<String>,
    /// Whole-term match in title, tags or description.
    pub include_keywords: Vec<String>,
    /// Verbatim (case-insensitive) match in title or description.
    pub exact_phrases: Vec<String>,
    /// full_time | part_time | contract | internship (unknown types pass).
    pub employment_types: Vec<String>,
    /// Bounds for the years a job asks for (jobs that state none pass).
    pub min_years: Option<f32>,
    pub max_years: Option<f32>,
    /// Only compared when the job states a salary in the same currency.
    pub salary_min: Option<i64>,
    pub salary_currency: Option<String>,
    pub preferred_companies: Vec<String>,
    pub skills: Vec<ProfileSkill>,
    pub domain_tags: Vec<String>,
    /// Discovery "show all" mode (Milestone 3): only the title/keyword
    /// relevance check rejects. Employment type, experience and salary
    /// mismatches are recorded in `matched_terms.mismatches` and lower the
    /// ranking instead of hiding the job. Absent in older snapshots = false.
    #[serde(default)]
    pub show_all: bool,
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '+' || c == '#'))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// Every word of `term` appears as a word of the job title:
/// "backend engineer" matches "Software Engineer (Backend)". The versioned
/// synonym rules (`synonyms.rs`) also accept "SDE" / "Software Developer"
/// for "Software Engineer", "Server-side" for "Backend", and so on.
pub fn title_matches(job_title: &str, term: &str) -> bool {
    let title_words = words(job_title);
    let wanted = words(term);
    (!wanted.is_empty() && wanted.iter().all(|w| title_words.contains(w))) || super::synonyms::title_matches(job_title, term)
}

/// Canonical employment type of a free-text value, if recognizable.
pub fn employment_kind(raw: &str) -> Option<&'static str> {
    let l = raw.to_lowercase();
    if l.contains("intern") {
        Some("internship")
    } else if l.contains("part-time") || l.contains("part time") || l.contains("parttime") {
        Some("part_time")
    } else if l.contains("contract") || l.contains("freelance") || l.contains("temporary") {
        Some("contract")
    } else if l.contains("full") || l.contains("permanent") {
        Some("full_time")
    } else {
        None
    }
}

struct PostingText {
    title: String,
    description: String,
    tags: Vec<String>,
}

impl PostingText {
    fn of(posting: &SourcePosting) -> Self {
        Self {
            title: posting.job.title.to_lowercase(),
            description: posting.job.description.as_deref().unwrap_or("").to_lowercase(),
            tags: sources::strings_of(posting.metadata.get("tags"))
                .into_iter()
                .map(|t| t.to_lowercase())
                .collect(),
        }
    }

    fn keyword(&self, k: &str) -> bool {
        let k = k.to_lowercase();
        contains_term(&self.title, &k) || self.tags.iter().any(|t| *t == k) || contains_term(&self.description, &k)
    }

    fn phrase(&self, p: &str) -> bool {
        let p = p.to_lowercase();
        self.title.contains(&p) || self.description.contains(&p)
    }
}

impl ProfileCriteria {
    fn has_terms(&self) -> bool {
        !(self.titles.is_empty() && self.include_keywords.is_empty() && self.exact_phrases.is_empty())
    }

    /// Why the posting does not fit the profile, if it does not.
    pub fn reject_reason(&self, posting: &SourcePosting) -> Option<&'static str> {
        let job = &posting.job;
        // Show-all: relevance and soft criteria are recorded in
        // `matched_terms` (`relevant`, `mismatches`) for ranking only.
        if self.show_all {
            return None;
        }
        if self.has_terms() {
            let text = PostingText::of(posting);
            let hit = self.titles.iter().any(|t| title_matches(&job.title, t))
                || self.include_keywords.iter().any(|k| text.keyword(k))
                || self.exact_phrases.iter().any(|p| text.phrase(p));
            if !hit {
                return Some("profile titles / keywords");
            }
        }
        if self.show_all {
            return None;
        }
        self.soft_mismatches(posting).into_iter().next()
    }

    /// Profile preferences the posting does not meet (employment type,
    /// experience, salary). Unknown values never count as a mismatch.
    pub fn soft_mismatches(&self, posting: &SourcePosting) -> Vec<&'static str> {
        let job = &posting.job;
        let mut out = Vec::new();
        if !self.employment_types.is_empty() {
            if let Some(kind) = job.employment_type.as_deref().and_then(employment_kind) {
                if !self.employment_types.iter().any(|t| t == kind) {
                    out.push("employment type");
                }
            }
        }
        if self.min_years.is_some() || self.max_years.is_some() {
            if let Some(required) = job.description.as_deref().and_then(analysis::required_years) {
                if self.max_years.is_some_and(|max| required > max) {
                    out.push("requires more experience");
                }
                if self.min_years.is_some_and(|min| required < min) {
                    out.push("requires less experience");
                }
            }
        }
        if let (Some(min), Some(currency)) = (self.salary_min, self.salary_currency.as_deref()) {
            let top = job.salary_max.or(job.salary_min);
            let same_currency = job.salary_currency.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(currency));
            if top.is_some_and(|t| same_currency && t < min) {
                out.push("salary below minimum");
            }
        }
        out
    }

    /// Terms of this profile found in the posting (stored per job match).
    pub fn matched_terms(&self, posting: &SourcePosting) -> Value {
        let job = &posting.job;
        let text = PostingText::of(posting);
        let all_text = format!("{} {}", job.title, job.description.as_deref().unwrap_or(""));
        let all_lower = all_text.to_lowercase();
        let company = job.company.to_lowercase();
        json!({
            "titles": self.titles.iter().filter(|t| title_matches(&job.title, t)).collect::<Vec<_>>(),
            "keywords": self.include_keywords.iter().filter(|k| text.keyword(k)).collect::<Vec<_>>(),
            "phrases": self.exact_phrases.iter().filter(|p| text.phrase(p)).collect::<Vec<_>>(),
            "skills": self.skills.iter()
                .filter(|s| skills::mentions(&all_text, &all_lower, &s.name))
                .map(|s| json!({ "name": s.name, "classification": s.classification }))
                .collect::<Vec<_>>(),
            "domains": self.domain_tags.iter()
                .filter(|d| contains_term(&all_lower, &d.to_lowercase()))
                .collect::<Vec<_>>(),
            "preferred_company": self.preferred_companies.iter().any(|c| {
                let c = c.trim().to_lowercase();
                !c.is_empty() && company.contains(&c)
            }),
            "required_years": job.description.as_deref().and_then(analysis::required_years),
            "mismatches": self.soft_mismatches(posting),
            "relevant": self.is_relevant(posting),
        })
    }

    /// The posting mentions at least one profile title, keyword or phrase
    /// (always true for profiles without terms).
    pub fn is_relevant(&self, posting: &SourcePosting) -> bool {
        if !self.has_terms() {
            return true;
        }
        let text = PostingText::of(posting);
        self.titles.iter().any(|t| title_matches(&posting.job.title, t))
            || self.include_keywords.iter().any(|k| text.keyword(k))
            || self.exact_phrases.iter().any(|p| text.phrase(p))
    }
}

/// Engine preferences + profile criteria for one run.
pub fn build(profile: &SearchProfile, career_years: Option<f32>) -> (SearchPreferences, ProfileCriteria) {
    let mut titles: Vec<String> = Vec::new();
    for t in profile.job_titles.iter().chain(profile.title_synonyms.iter()) {
        if !titles.iter().any(|x| x.eq_ignore_ascii_case(t)) {
            titles.push(t.clone());
        }
    }
    // Feed search terms: titles first (most specific), then keywords and
    // phrases. More than 3 terms → one unfiltered request per feed, filtered
    // locally (existing engine behaviour).
    let mut terms: Vec<String> = titles.clone();
    for t in profile.include_keywords.iter().chain(profile.exact_phrases.iter()) {
        if !terms.iter().any(|x| x.eq_ignore_ascii_case(t)) {
            terms.push(t.clone());
        }
    }
    let prefs = SearchPreferences {
        keywords: terms,
        locations: profile.locations.clone(),
        work_modes: profile.work_modes.clone(),
        excluded_keywords: profile.exclude_keywords.clone(),
        excluded_companies: profile.excluded_companies.clone(),
        enabled_sources: profile.enabled_sources.clone(),
        max_results_per_source: profile.max_results_per_source,
        max_age_days: profile.max_age_days,
        auto_analyze: profile.auto_analyze,
        updated_at: profile.updated_at,
        scope: profile.discovery_scope.clone(),
        scope_sources: Vec::new(),
    };
    let (min_years, max_years) = match profile.experience_mode.as_str() {
        "manual" => (profile.min_experience_years, profile.max_experience_years),
        "profile" => (None, career_years.map(|y| y + PROFILE_EXPERIENCE_STRETCH)),
        _ => (None, None),
    };
    let criteria = ProfileCriteria {
        profile_id: profile.id,
        profile_name: profile.name.clone(),
        titles,
        include_keywords: profile.include_keywords.clone(),
        exact_phrases: profile.exact_phrases.clone(),
        employment_types: profile.employment_types.clone(),
        min_years,
        max_years,
        salary_min: profile.salary_min,
        salary_currency: profile.salary_currency.clone(),
        preferred_companies: profile.preferred_companies.clone(),
        skills: profile
            .skills
            .iter()
            .map(|s| ProfileSkill { name: s.name.clone(), category: s.category.clone(), classification: s.classification.clone() })
            .collect(),
        domain_tags: profile.domain_tags.clone(),
        show_all: false,
    };
    (prefs, criteria)
}

// ---------------------------------------------------------------------------
// Running
// ---------------------------------------------------------------------------

/// Create the run row for a profile. The caller executes it with
/// [`search::execute_profile_search`].
pub async fn start_run(
    pool: &PgPool,
    user_id: Uuid,
    id: Uuid,
    trigger: &str,
) -> Result<(Uuid, SearchPreferences, ProfileCriteria), ProfileError> {
    start_run_with(pool, user_id, id, trigger, |_, _| {}).await
}

/// Like [`start_run`], letting the caller adjust the preferences/criteria
/// before the run row is created (used by discovery cycles).
pub async fn start_run_with(
    pool: &PgPool,
    user_id: Uuid,
    id: Uuid,
    trigger: &str,
    adjust: impl FnOnce(&mut SearchPreferences, &mut ProfileCriteria),
) -> Result<(Uuid, SearchPreferences, ProfileCriteria), ProfileError> {
    let profile = get(pool, user_id, id).await?;
    let career_years = if profile.experience_mode == "profile" {
        fit::load_candidate(pool, user_id).await?.total_years()
    } else {
        None
    };
    let (mut prefs, mut criteria) = build(&profile, career_years);
    adjust(&mut prefs, &mut criteria);
    // The user's own source choices for this scope (India / Global).
    prefs.scope_sources = super::scope::user_sources(pool, user_id, &prefs.scope).await?;
    let run_profile = RunProfile { id: profile.id, name: profile.name.clone(), criteria: json!(criteria) };
    let run_id = search::begin_run(pool, user_id, trigger, &prefs, Some(&run_profile))
        .await
        .map_err(ProfileError::Start)?;
    sqlx::query("UPDATE job_search_profiles SET last_run_id = $2, last_run_at = NOW() WHERE id = $1")
        .bind(id)
        .bind(run_id)
        .execute(pool)
        .await?;
    Ok((run_id, prefs, criteria))
}

/// Run due scheduled profiles, one at a time, every minute while the backend
/// is running. A schedule missed while the backend was stopped runs once on
/// the next tick (no catch-up of every missed slot).
pub fn spawn_scheduler(pool: PgPool) {
    tokio::spawn(async move {
        tokio::time::sleep(SCHEDULER_START_DELAY).await;
        let mut tick = tokio::time::interval(SCHEDULER_TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            // Only the leader instance schedules (multi-instance safety).
            if !crate::infrastructure::leader::is_leader() {
                continue;
            }
            // Twice-daily discovery cycles share this loop (no second scheduler).
            if let Err(error) = super::discovery::tick(&pool).await {
                tracing::warn!(%error, "Discovery scheduler tick failed");
            }
            if let Err(error) = run_due_profile(&pool).await {
                tracing::warn!(%error, "Search profile scheduler tick failed");
            }
        }
    });
}

async fn run_due_profile(pool: &PgPool) -> Result<(), sqlx::Error> {
    let due = sqlx::query_as::<_, (Uuid, Uuid)>(
        "SELECT id, user_id FROM job_search_profiles
         WHERE enabled AND schedule_enabled AND next_run_at IS NOT NULL AND next_run_at <= NOW()
           AND user_id IS NOT NULL
         ORDER BY next_run_at LIMIT 1",
    )
    .fetch_optional(pool)
    .await?;
    let Some((id, owner)) = due else { return Ok(()) };

    let reschedule = || {
        sqlx::query(
            "UPDATE job_search_profiles
             SET next_run_at = NOW() + make_interval(hours => schedule_interval_hours)
             WHERE id = $1",
        )
        .bind(id)
        .execute(pool)
    };

    match start_run(pool, owner, id, "scheduled").await {
        Ok((run_id, prefs, criteria)) => {
            reschedule().await?;
            tracing::info!(profile = %criteria.profile_name, %run_id, "Scheduled profile search started");
            // Sequential: the scheduler waits for this search before the next.
            search::execute_profile_search(pool.clone(), run_id, prefs, criteria).await;
        }
        // Another search is running: try again on the next tick.
        Err(ProfileError::Start(StartError::AlreadyRunning(_))) => {}
        Err(error) => {
            tracing::warn!(%id, %error, "Scheduled profile search could not start; trying again next interval");
            reschedule().await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::JobInput;

    fn input() -> ProfileInput {
        ProfileInput {
            name: "  Backend   Engineer ".into(),
            job_titles: vec!["Backend Engineer".into(), "backend engineer".into(), " ".into()],
            skills: vec![ProfileSkill { name: "Rust".into(), category: None, classification: "Demonstrated".into() }],
            ..Default::default()
        }
    }

    fn posting(title: &str, description: &str) -> SourcePosting {
        SourcePosting {
            source: "remotive".into(),
            board: String::new(),
            external_id: "1".into(),
            job: JobInput {
                company: "Acme Health".into(),
                title: title.into(),
                description: Some(description.into()),
                ..Default::default()
            },
            apply_url: None,
            department: None,
            team: None,
            source_updated_at: None,
            metadata: json!({}),
            content_hash: String::new(),
            warnings: Vec::new(),
        }
    }

    fn criteria() -> ProfileCriteria {
        ProfileCriteria {
            titles: vec!["Backend Engineer".into()],
            include_keywords: vec!["rust".into()],
            exact_phrases: vec!["healthcare it".into()],
            skills: vec![ProfileSkill { name: "PostgreSQL".into(), category: None, classification: "learning".into() }],
            domain_tags: vec!["Healthcare".into()],
            preferred_companies: vec!["acme".into()],
            ..Default::default()
        }
    }

    #[test]
    fn cleaning_normalizes_and_validates() {
        let p = input().clean().unwrap();
        assert_eq!(p.name, "Backend Engineer");
        assert_eq!(p.job_titles, vec!["Backend Engineer"]);
        assert_eq!(p.skills[0].classification, "demonstrated");
        assert_eq!(p.enabled_sources.len(), sources::FEED_SOURCES.len());

        let mut no_terms = input();
        no_terms.job_titles.clear();
        assert!(no_terms.clean().is_err());

        let mut bad_skill = input();
        bad_skill.skills[0].classification = "expert".into();
        assert!(bad_skill.clean().is_err());

        let mut bad_mode = input();
        bad_mode.employment_types = vec!["gig".into()];
        assert!(bad_mode.clean().is_err());

        let mut salary = input();
        salary.salary_min = Some(1_500_000);
        assert!(salary.clone().clean().is_err(), "currency required");
        salary.salary_currency = Some("inr".into());
        assert_eq!(salary.clean().unwrap().salary_currency.as_deref(), Some("INR"));

        let mut manual = input();
        manual.experience_mode = "manual".into();
        assert!(manual.clone().clean().is_err(), "manual needs a bound");
        manual.min_experience_years = Some(5.0);
        manual.max_experience_years = Some(3.0);
        assert!(manual.clone().clean().is_err());
        manual.max_experience_years = Some(8.0);
        assert!(manual.clean().is_ok());

        let mut any = input();
        any.min_experience_years = Some(3.0);
        assert_eq!(any.clean().unwrap().min_experience_years, None, "bounds ignored unless manual");
    }

    #[test]
    fn title_matching_uses_all_words() {
        assert!(title_matches("Software Engineer (Backend)", "backend engineer"));
        assert!(title_matches("Senior Backend Engineer - Rust", "Backend Engineer"));
        assert!(!title_matches("Frontend Engineer", "backend engineer"));
        assert!(title_matches("C++ Developer", "c++ developer"));
        assert!(!title_matches("Engineer", ""));
    }

    #[test]
    fn employment_types_are_canonicalized() {
        assert_eq!(employment_kind("Full-time"), Some("full_time"));
        assert_eq!(employment_kind("full_time"), Some("full_time"));
        assert_eq!(employment_kind("Contract-to-hire"), Some("contract"));
        assert_eq!(employment_kind("Internship"), Some("internship"));
        assert_eq!(employment_kind("Part time"), Some("part_time"));
        assert_eq!(employment_kind("Other"), None);
    }

    #[test]
    fn criteria_filter_terms_type_experience_and_salary() {
        let c = criteria();
        assert_eq!(c.reject_reason(&posting("Software Engineer, Backend", "Build APIs")), None);
        assert_eq!(c.reject_reason(&posting("Platform Engineer", "We use Rust daily")), None, "keyword in description");
        assert_eq!(c.reject_reason(&posting("Analyst", "Healthcare IT reporting")), None, "exact phrase");
        assert_eq!(c.reject_reason(&posting("Designer", "Figma")), Some("profile titles / keywords"));

        let mut typed = c.clone();
        typed.employment_types = vec!["full_time".into()];
        let mut contract = posting("Backend Engineer", "x");
        contract.job.employment_type = Some("Contract".into());
        assert_eq!(typed.reject_reason(&contract), Some("employment type"));
        let unknown = posting("Backend Engineer", "x");
        assert_eq!(typed.reject_reason(&unknown), None, "unknown type passes");

        let mut exp = c.clone();
        exp.max_years = Some(4.0);
        let senior = posting("Backend Engineer", "Requirements:\n- 8+ years of professional experience");
        assert_eq!(exp.reject_reason(&senior), Some("requires more experience"));
        assert_eq!(exp.reject_reason(&posting("Backend Engineer", "No years stated")), None);

        let mut pay = c.clone();
        pay.salary_min = Some(2_000_000);
        pay.salary_currency = Some("INR".into());
        let mut low = posting("Backend Engineer", "x");
        low.job.salary_max = Some(1_200_000);
        low.job.salary_currency = Some("INR".into());
        assert_eq!(pay.reject_reason(&low), Some("salary below minimum"));
        low.job.salary_currency = Some("USD".into());
        assert_eq!(pay.reject_reason(&low), None, "different currency is not compared");
    }

    #[test]
    fn show_all_keeps_soft_mismatches_but_records_them() {
        let mut c = criteria();
        c.max_years = Some(4.0);
        c.employment_types = vec!["full_time".into()];
        c.show_all = true;
        let mut senior = posting("Backend Engineer", "Requirements:\n- 8+ years of professional experience");
        senior.job.employment_type = Some("Contract".into());
        assert_eq!(c.reject_reason(&senior), None, "soft criteria never hide a job in show-all mode");
        let terms = c.matched_terms(&senior);
        let mismatches: Vec<&str> = terms["mismatches"].as_array().unwrap().iter().filter_map(|v| v.as_str()).collect();
        assert_eq!(mismatches, vec!["employment type", "requires more experience"]);
        // Milestone 4: unrelated postings are kept too, flagged as not relevant.
        let unrelated = posting("Designer", "Figma");
        assert_eq!(c.reject_reason(&unrelated), None);
        assert_eq!(c.matched_terms(&unrelated)["relevant"], serde_json::json!(false));
    }

    #[test]
    fn matched_terms_report_skills_domains_and_company() {
        let c = criteria();
        let terms = c.matched_terms(&posting("Backend Engineer", "Rust and PostgreSQL for Healthcare IT"));
        assert_eq!(terms["titles"][0], "Backend Engineer");
        assert_eq!(terms["keywords"][0], "rust");
        assert_eq!(terms["phrases"][0], "healthcare it");
        assert_eq!(terms["skills"][0]["name"], "PostgreSQL");
        assert_eq!(terms["skills"][0]["classification"], "learning");
        assert_eq!(terms["domains"][0], "Healthcare");
        assert_eq!(terms["preferred_company"], true);
    }

    #[test]
    fn build_maps_profile_to_engine_preferences() {
        let now = Utc::now();
        let profile = SearchProfile {
            id: Uuid::nil(),
            name: "Backend".into(),
            description: None,
            enabled: true,
            job_titles: vec!["Backend Engineer".into()],
            title_synonyms: vec!["Server Engineer".into(), "backend engineer".into()],
            include_keywords: vec!["rust".into()],
            exact_phrases: vec![],
            exclude_keywords: vec!["senior".into()],
            skills: vec![],
            domain_tags: vec![],
            locations: vec!["India".into()],
            work_modes: vec!["remote".into()],
            employment_types: vec![],
            experience_mode: "profile".into(),
            min_experience_years: None,
            max_experience_years: None,
            salary_min: None,
            salary_currency: None,
            preferred_companies: vec![],
            excluded_companies: vec![],
            enabled_sources: vec!["remotive".into()],
            max_results_per_source: 20,
            max_age_days: 14,
            auto_analyze: false,
            schedule_enabled: false,
            schedule_interval_hours: 12,
            next_run_at: None,
            last_run_at: None,
            last_run_id: None,
            last_run_status: None,
            matched_jobs: 0,
            created_at: now,
            updated_at: now,
        };
        let (prefs, criteria) = build(&profile, Some(3.5));
        assert_eq!(prefs.keywords, vec!["Backend Engineer", "Server Engineer", "rust"]);
        assert_eq!(prefs.excluded_keywords, vec!["senior"]);
        assert_eq!(prefs.enabled_sources, vec!["remotive"]);
        assert!(!prefs.auto_analyze);
        assert_eq!(criteria.titles.len(), 2);
        assert_eq!(criteria.max_years, Some(4.5));
        assert_eq!(criteria.min_years, None);
        let (_, no_history) = build(&profile, None);
        assert_eq!(no_history.max_years, None, "no dated history → no experience filter");
    }
}
