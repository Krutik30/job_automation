//! Job-specific career selections (`job_resume_selections` + items).
//!
//! One selection per (user, job). [`analyze`] runs the matching engine and
//! stores every candidate asset with its recommendation and explanation;
//! the user then includes/excludes, reorders and picks wordings ([`save`]);
//! [`restore`] brings the recommendations back. Choices the user made
//! (`user_override`) survive a re-analysis. [`resolve`] turns the saved
//! selection into a [`Composition`] for Resume Studio.
//!
//! Every query is scoped to the caller; the database additionally checks
//! that every referenced asset, variant, track and blueprint is the same
//! user's (migration 202612220001).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use sqlx::{FromRow, PgPool};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

use super::{
    ComposedLine, ComposedRecord, Composition, Live, Settings,
    blueprints::{self, Blueprint},
    matching::{self, Inventory, LibContribution, LibTag, LibTrackItem, LibVariant, Preferences, Reason, Requirement},
};
use crate::{
    ai::{self, CallContext},
    jobs::{Job, fit, ollama::OllamaConfig},
    library::{self, LibraryError},
    resume::{
        date_range,
        jd::{self, JdProfile},
        profile,
        store::{self, StoreError},
    },
};

type Result<T> = std::result::Result<T, LibraryError>;

pub const MAX_CHOICES: usize = 2000;

/// `null` → Some(None), absent → None, value → Some(Some(v)).
fn double<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> std::result::Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

fn store_err(e: StoreError) -> LibraryError {
    match e {
        StoreError::NotFound(what) => LibraryError::NotFound(what),
        StoreError::Db(e) => LibraryError::Db(e),
        other => LibraryError::Invalid(other.to_string()),
    }
}

// ---------------------------------------------------------------------------
// Inventory
// ---------------------------------------------------------------------------

/// The caller's Career Library for matching: profile records, active
/// contributions, approved variants, tags, tracks, evidence links and
/// learning/interested skills. A fixed number of queries (no N+1).
pub async fn load_inventory(pool: &PgPool, user: Uuid) -> Result<Inventory> {
    let master = profile::load(pool, user).await?;
    let contributions = sqlx::query_as::<_, (Uuid, Option<Uuid>, Option<Uuid>, String, String, i32)>(
        "SELECT id, experience_id, project_id, kind, text, display_order FROM career_contributions
         WHERE user_id = $1 AND archived_at IS NULL ORDER BY display_order, created_at",
    )
    .bind(user)
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|(id, experience_id, project_id, kind, text, display_order)| LibContribution { id, experience_id, project_id, kind, text, display_order })
    .collect();
    let variants = sqlx::query_as::<_, (Uuid, Uuid, String, String, Option<Uuid>)>(
        "SELECT id, contribution_id, angle, text, track_id FROM contribution_variants
         WHERE user_id = $1 AND status = 'approved' ORDER BY approved_at",
    )
    .bind(user)
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|(id, contribution_id, angle, text, track_id)| LibVariant { id, contribution_id, angle, text, track_id })
    .collect();
    let mut tags: HashMap<(String, Uuid), Vec<LibTag>> = HashMap::new();
    for (asset_type, asset_id, id, category, name) in sqlx::query_as::<_, (String, Uuid, Uuid, String, String)>(
        "SELECT l.asset_type, l.asset_id, t.id, t.category, t.name
         FROM career_tag_links l JOIN career_tags t ON t.id = l.tag_id
         WHERE l.user_id = $1 AND t.user_id = $1",
    )
    .bind(user)
    .fetch_all(pool)
    .await?
    {
        tags.entry((asset_type, asset_id)).or_default().push(LibTag { id, category, name });
    }
    let track_items = sqlx::query_as::<_, (Uuid, String, Uuid, String)>(
        "SELECT track_id, asset_type, asset_id, relevance FROM career_track_items WHERE user_id = $1",
    )
    .bind(user)
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|(track_id, asset_type, asset_id, relevance)| LibTrackItem { track_id, asset_type, asset_id, relevance })
    .collect();
    let tracks = sqlx::query_as::<_, (Uuid, String)>("SELECT id, name FROM career_tracks WHERE user_id = $1")
        .bind(user)
        .fetch_all(pool)
        .await?
        .into_iter()
        .collect();
    let mut evidence_links: HashMap<(String, Uuid), Vec<Uuid>> = HashMap::new();
    for (asset_type, asset_id, evidence_id) in sqlx::query_as::<_, (String, Uuid, Uuid)>(
        "SELECT asset_type, asset_id, evidence_id FROM career_evidence_links WHERE user_id = $1",
    )
    .bind(user)
    .fetch_all(pool)
    .await?
    {
        evidence_links.entry((asset_type, asset_id)).or_default().push(evidence_id);
    }
    let learning: HashSet<String> = fit::load_learning_skills(pool, user).await?.into_iter().map(|s| s.to_lowercase()).collect();
    Ok(Inventory { master, contributions, variants, tags, track_items, tracks, evidence_links, learning })
}

/// Current contribution texts and approved wordings (for [`Composition::plan`]).
pub async fn load_live(pool: &PgPool, user: Uuid) -> Result<Live> {
    let contributions = sqlx::query_as::<_, (Uuid, String)>(
        "SELECT id, text FROM career_contributions WHERE user_id = $1 AND archived_at IS NULL",
    )
    .bind(user)
    .fetch_all(pool)
    .await?
    .into_iter()
    .collect();
    let approved_variants = sqlx::query_as::<_, (Uuid, Uuid, String, String)>(
        "SELECT id, contribution_id, text, angle FROM contribution_variants WHERE user_id = $1 AND status = 'approved'",
    )
    .bind(user)
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|(id, cid, text, angle)| (id, (cid, text, angle)))
    .collect();
    let mut evidence_links: HashMap<(String, Uuid), Vec<Uuid>> = HashMap::new();
    for (asset_type, asset_id, evidence_id) in sqlx::query_as::<_, (String, Uuid, Uuid)>(
        "SELECT asset_type, asset_id, evidence_id FROM career_evidence_links WHERE user_id = $1",
    )
    .bind(user)
    .fetch_all(pool)
    .await?
    {
        evidence_links.entry((asset_type, asset_id)).or_default().push(evidence_id);
    }
    let learning = fit::load_learning_skills(pool, user).await?.into_iter().map(|s| s.to_lowercase()).collect();
    Ok(Live { contributions, approved_variants, evidence_links, learning })
}

// ---------------------------------------------------------------------------
// Rows and views
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, FromRow)]
struct SelectionRow {
    id: Uuid,
    job_id: Uuid,
    blueprint_id: Option<Uuid>,
    track_id: Option<Uuid>,
    revision: i32,
    settings: Value,
    jd_analysis: Option<Value>,
    requirements: Value,
    profile_hash: Option<String>,
    analyzed_at: Option<DateTime<Utc>>,
    updated_at: DateTime<Utc>,
}

const SELECTION_COLUMNS: &str =
    "id, job_id, blueprint_id, track_id, revision, settings, jd_analysis, requirements, profile_hash, analyzed_at, updated_at";

#[derive(Debug, Clone, FromRow)]
struct ItemRow {
    asset_type: String,
    asset_id: Uuid,
    included: bool,
    recommended: bool,
    origin: String,
    user_override: bool,
    variant_id: Option<Uuid>,
    position: i32,
    score: i16,
    reasons: Value,
    requirement_keys: Vec<String>,
    options: Value,
}

const ITEM_COLUMNS: &str = "asset_type, asset_id, included, recommended, origin, user_override, variant_id, position, score, \
    reasons, requirement_keys, options";

#[derive(Debug, Clone, Serialize)]
pub struct VariantOption {
    pub id: Uuid,
    pub angle: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct EvidenceRef {
    pub id: Uuid,
    pub title: String,
}

/// One candidate asset in the workspace.
#[derive(Debug, Clone, Serialize)]
pub struct ItemView {
    pub asset_type: String,
    pub asset_id: Uuid,
    /// experience | project (for contributions)
    pub parent_type: Option<String>,
    pub parent_id: Option<Uuid>,
    pub label: String,
    pub detail: Option<String>,
    /// The original contribution text (contributions only).
    pub text: Option<String>,
    pub included: bool,
    pub recommended: bool,
    pub origin: String,
    pub user_override: bool,
    pub variant_id: Option<Uuid>,
    /// original | approved_variant
    pub wording: String,
    pub variants: Vec<VariantOption>,
    pub position: i32,
    pub score: i16,
    pub reasons: Vec<Reason>,
    pub requirement_keys: Vec<String>,
    pub options: Value,
    pub evidence: Vec<EvidenceRef>,
    pub tags: Vec<String>,
    /// False when the asset was archived or deleted since the analysis.
    pub available: bool,
    pub learning: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct MatchSummary {
    pub required_total: usize,
    pub required_strong: usize,
    pub required_partial: usize,
    pub required_missing: usize,
    pub preferred_total: usize,
    pub preferred_supported: usize,
    /// Supported requirements (strong or partial) shown by at least one
    /// included item — how much of your evidence this selection uses.
    pub supported_total: usize,
    pub covered_by_selection: usize,
    /// Requirements the resume must not claim (missing evidence).
    pub do_not_claim: Vec<String>,
}

/// The existing Job Fit score of the job (from job analysis), shown next to
/// the evidence summary but computed separately.
#[derive(Debug, Clone, Serialize, FromRow)]
pub struct JobFitRef {
    pub fit_score: Option<i16>,
    pub fit_label: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct BlueprintHint {
    pub id: Uuid,
    pub name: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SelectionView {
    pub id: Uuid,
    pub job_id: Uuid,
    pub job_title: String,
    pub job_company: String,
    pub blueprint_id: Option<Uuid>,
    pub blueprint_name: Option<String>,
    pub track_id: Option<Uuid>,
    pub revision: i32,
    pub settings: Settings,
    pub jd_analysis: Option<JdProfile>,
    pub requirements: Vec<Requirement>,
    pub items: Vec<ItemView>,
    pub summary: MatchSummary,
    pub job_fit: Option<JobFitRef>,
    pub blueprint_hint: Option<BlueprintHint>,
    /// The career profile changed since the last analysis.
    pub profile_changed: bool,
    pub analyzed_at: Option<DateTime<Utc>>,
    pub updated_at: DateTime<Utc>,
    pub warnings: Vec<String>,
    /// Career records whose wording is semantically close to a requirement
    /// that lacks strong support (empty when embeddings are unavailable).
    /// Retrieval hints only: they never change support levels, exclusions,
    /// wording or the saved selection.
    pub semantic_evidence: Vec<crate::vectors::EvidenceSuggestion>,
}

async fn selection_row(pool: &PgPool, user: Uuid, job_id: Uuid) -> Result<Option<SelectionRow>> {
    Ok(sqlx::query_as::<_, SelectionRow>(&format!(
        "SELECT {SELECTION_COLUMNS} FROM job_resume_selections WHERE user_id = $1 AND job_id = $2"
    ))
    .bind(user)
    .bind(job_id)
    .fetch_optional(pool)
    .await?)
}

async fn item_rows(pool: &PgPool, user: Uuid, selection: Uuid) -> Result<Vec<ItemRow>> {
    Ok(sqlx::query_as::<_, ItemRow>(&format!(
        "SELECT {ITEM_COLUMNS} FROM job_resume_selection_items WHERE selection_id = $1 AND user_id = $2
         ORDER BY asset_type, position"
    ))
    .bind(selection)
    .bind(user)
    .fetch_all(pool)
    .await?)
}

fn summary(requirements: &[Requirement], items: &[ItemView]) -> MatchSummary {
    let required: Vec<&Requirement> = requirements.iter().filter(|r| r.importance == "required").collect();
    let preferred: Vec<&Requirement> = requirements.iter().filter(|r| r.importance != "required").collect();
    let covered: HashSet<&str> = items
        .iter()
        .filter(|i| i.included && i.available)
        .flat_map(|i| i.requirement_keys.iter().map(String::as_str))
        .collect();
    let supported: Vec<&Requirement> = requirements.iter().filter(|r| r.support != "missing").collect();
    MatchSummary {
        required_total: required.len(),
        required_strong: required.iter().filter(|r| r.support == "strong").count(),
        required_partial: required.iter().filter(|r| r.support == "partial").count(),
        required_missing: required.iter().filter(|r| r.support == "missing").count(),
        preferred_total: preferred.len(),
        preferred_supported: preferred.iter().filter(|r| r.support != "missing").count(),
        supported_total: supported.len(),
        covered_by_selection: supported.iter().filter(|r| covered.contains(r.key.as_str())).count(),
        do_not_claim: requirements
            .iter()
            .filter(|r| r.support == "missing" && r.kind != "responsibility")
            .map(|r| r.text.clone())
            .collect(),
    }
}

fn significant_words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 4 && !["resume", "engineering", "engineer"].contains(w))
        .map(str::to_string)
        .collect()
}

/// The blueprint that best fits the job: name/track words shared with the
/// job title or role family, else the default blueprint.
fn hint_for(blueprints: &[Blueprint], tracks: &HashMap<Uuid, String>, job_title: &str, role_family: &str) -> Option<BlueprintHint> {
    let job_words: Vec<String> = significant_words(&format!("{job_title} {}", role_family.replace('_', " ")));
    let mut best: Option<(usize, &Blueprint)> = None;
    for b in blueprints.iter().filter(|b| b.archived_at.is_none()) {
        let track = b.track_id.and_then(|t| tracks.get(&t)).cloned().unwrap_or_default();
        let words = significant_words(&format!("{} {track}", b.name));
        let shared = words.iter().filter(|w| job_words.iter().any(|j| j.starts_with(w.as_str()) || w.starts_with(j.as_str()))).count();
        if shared > 0 && best.is_none_or(|(s, _)| shared > s) {
            best = Some((shared, b));
        }
    }
    if let Some((_, b)) = best {
        return Some(BlueprintHint { id: b.id, name: b.name.clone(), reason: format!("\"{}\" matches the job title \"{job_title}\"", b.name) });
    }
    blueprints
        .iter()
        .find(|b| b.is_default && b.archived_at.is_none())
        .map(|b| BlueprintHint { id: b.id, name: b.name.clone(), reason: "Your default blueprint".into() })
}

fn build_items(rows: &[ItemRow], inv: &Inventory) -> Vec<ItemView> {
    let m = &inv.master;
    let evidence_titles: HashMap<Uuid, &str> = m.evidence.iter().map(|e| (e.id, e.title.as_str())).collect();
    rows.iter()
        .map(|r| {
            let id = r.asset_id;
            let mut parent_type = None;
            let mut parent_id = None;
            let mut text = None;
            let mut variants = Vec::new();
            let mut learning = false;
            let (label, detail, available) = match r.asset_type.as_str() {
                "experience" => match m.experience(id) {
                    Some(e) => (
                        format!("{} @ {}", e.job_title, e.company_name),
                        Some(date_range(e.start_date, e.end_date, e.is_current)).filter(|d| !d.is_empty()),
                        true,
                    ),
                    None => ("Deleted employment".into(), None, false),
                },
                "contribution" => match inv.contributions.iter().find(|c| c.id == id) {
                    Some(c) => {
                        parent_type = Some(if c.experience_id.is_some() { "experience" } else { "project" }.to_string());
                        parent_id = c.experience_id.or(c.project_id);
                        text = Some(c.text.clone());
                        variants = inv
                            .variants
                            .iter()
                            .filter(|v| v.contribution_id == id)
                            .map(|v| VariantOption { id: v.id, angle: v.angle.clone(), text: v.text.clone() })
                            .collect();
                        (c.text.clone(), Some(c.kind.clone()), true)
                    }
                    None => ("Archived or deleted contribution".into(), None, false),
                },
                "project" => match m.project(id) {
                    Some(p) => (
                        p.name.clone(),
                        Some([p.role.clone().unwrap_or_default(), p.technologies.join(", ")].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" · "))
                            .filter(|d| !d.is_empty()),
                        true,
                    ),
                    None => ("Deleted project".into(), None, false),
                },
                "skill" => match m.skills.iter().find(|s| s.id == id) {
                    Some(s) => {
                        learning = inv.learning.contains(&s.name.to_lowercase());
                        (s.name.clone(), s.category.clone(), true)
                    }
                    None => ("Deleted skill".into(), None, false),
                },
                "education" => match m.education.iter().find(|e| e.id == id) {
                    Some(e) => (
                        [e.degree.clone(), e.field_of_study.clone()].into_iter().flatten().collect::<Vec<_>>().join(" in "),
                        Some(e.institution.clone()),
                        true,
                    ),
                    None => ("Deleted education".into(), None, false),
                },
                "certification" => match m.certifications.iter().find(|c| c.id == id) {
                    Some(c) => (c.name.clone(), c.issuing_organization.clone(), true),
                    None => ("Deleted certification".into(), None, false),
                },
                _ => ("Unknown".into(), None, false),
            };
            let variant_ok = r.variant_id.is_some_and(|v| variants.iter().any(|o| o.id == v));
            let evidence = inv
                .evidence_links
                .get(&(r.asset_type.clone(), id))
                .map(|ids| ids.iter().filter_map(|e| evidence_titles.get(e).map(|t| EvidenceRef { id: *e, title: t.to_string() })).collect())
                .unwrap_or_default();
            let tags = inv.tags.get(&(r.asset_type.clone(), id)).map(|t| t.iter().map(|t| t.name.clone()).collect()).unwrap_or_default();
            ItemView {
                asset_type: r.asset_type.clone(),
                asset_id: id,
                parent_type,
                parent_id,
                label,
                detail,
                text,
                included: r.included && available,
                recommended: r.recommended,
                origin: r.origin.clone(),
                user_override: r.user_override,
                variant_id: r.variant_id.filter(|_| variant_ok),
                wording: if variant_ok { "approved_variant" } else { "original" }.into(),
                variants,
                position: r.position,
                score: r.score,
                reasons: serde_json::from_value(r.reasons.clone()).unwrap_or_default(),
                requirement_keys: r.requirement_keys.clone(),
                options: r.options.clone(),
                evidence,
                tags,
                available,
                learning,
            }
        })
        .collect()
}

async fn view(pool: &PgPool, user: Uuid, job: &Job, row: SelectionRow, inv: &Inventory, mut warnings: Vec<String>) -> Result<SelectionView> {
    let rows = item_rows(pool, user, row.id).await?;
    let items = build_items(&rows, inv);
    let requirements: Vec<Requirement> = serde_json::from_value(row.requirements.clone()).unwrap_or_default();
    let jd_analysis: Option<JdProfile> = row.jd_analysis.clone().and_then(|v| serde_json::from_value(v).ok());
    let job_fit = sqlx::query_as::<_, JobFitRef>(
        "SELECT a.fit_score, a.fit_label::text AS fit_label FROM job_analyses a JOIN jobs j ON j.id = a.job_id
         WHERE a.job_id = $1 AND j.user_id = $2",
    )
    .bind(job.id)
    .bind(user)
    .fetch_optional(pool)
    .await?;
    let blueprints = blueprints::list(pool, user).await?;
    let blueprint_name = row.blueprint_id.and_then(|id| blueprints.iter().find(|b| b.id == id)).map(|b| b.name.clone());
    let role_family = jd_analysis.as_ref().map(|j| j.role_family.clone()).unwrap_or_default();
    let blueprint_hint = hint_for(&blueprints, &inv.tracks, &job.title, &role_family).filter(|h| Some(h.id) != row.blueprint_id);
    let profile_changed = row.profile_hash.as_deref().is_some_and(|h| h != inv.master.content_hash());
    if profile_changed {
        warnings.push("Your career profile changed since this selection was analysed. Re-analyse to consider new or changed records; your own choices are kept.".into());
    }
    if items.iter().any(|i| i.included && !i.available) {
        warnings.push("Some selected records were archived or deleted; they are left out.".into());
    }
    let open: Vec<(String, String)> = requirements
        .iter()
        .filter(|r| r.support != "strong" && !r.learning)
        .map(|r| (r.key.clone(), r.text.clone()))
        .collect();
    let semantic_evidence = crate::vectors::suggest_evidence(pool, user, &open).await;
    Ok(SelectionView {
        semantic_evidence,
        id: row.id,
        job_id: row.job_id,
        job_title: job.title.clone(),
        job_company: job.company.clone(),
        blueprint_id: row.blueprint_id,
        blueprint_name,
        track_id: row.track_id,
        revision: row.revision,
        settings: serde_json::from_value(row.settings).unwrap_or_default(),
        summary: summary(&requirements, &items),
        jd_analysis,
        requirements,
        items,
        job_fit,
        blueprint_hint,
        profile_changed,
        analyzed_at: row.analyzed_at,
        updated_at: row.updated_at,
        warnings,
    })
}

/// The saved selection of a job (404 when it was never analysed).
pub async fn get(pool: &PgPool, user: Uuid, job_id: Uuid) -> Result<SelectionView> {
    let job = store::load_job(pool, user, job_id).await.map_err(store_err)?;
    let row = selection_row(pool, user, job_id).await?.ok_or(LibraryError::NotFound("No career selection for this job yet"))?;
    let inv = load_inventory(pool, user).await?;
    view(pool, user, &job, row, &inv, Vec::new()).await
}

// ---------------------------------------------------------------------------
// Analyse
// ---------------------------------------------------------------------------

#[derive(Debug, Default, Deserialize)]
pub struct AnalyzeInput {
    /// Absent: keep the current (or recommended) blueprint; `null`: none.
    #[serde(default, deserialize_with = "double")]
    pub blueprint_id: Option<Option<Uuid>>,
    /// Absent: keep the current track (or the blueprint's); `null`: none.
    #[serde(default, deserialize_with = "double")]
    pub track_id: Option<Option<Uuid>>,
    /// Job-specific settings; absent keeps the current ones (or the
    /// blueprint's when the blueprint changes).
    #[serde(default)]
    pub settings: Option<Settings>,
    /// Analyse the job description again (AI when configured).
    #[serde(default)]
    pub reanalyze_jd: bool,
    /// Drop the user's own choices and take the recommendations.
    #[serde(default)]
    pub reset_choices: bool,
}

async fn analyze_jd(cfg: Option<&OllamaConfig>, user: Uuid, job: &Job, skill_names: &[String], warnings: &mut Vec<String>) -> JdProfile {
    if job.description.trim().chars().count() < 50 {
        warnings.push("This job has little or no description, so the requirements are based mostly on the title.".into());
    }
    match cfg {
        Some(cfg) => {
            let call = CallContext { purpose: "resume", priority: 5, job_id: Some(job.id), user_id: Some(user) };
            match ai::with_context(call, jd::analyze(cfg, job, skill_names)).await {
                Ok(analysis) => analysis,
                Err(error) => {
                    warnings.push(format!("AI job analysis was not available, the rules-based analysis is used ({error})."));
                    jd::from_rules(job, skill_names)
                }
            }
        }
        None => jd::from_rules(job, skill_names),
    }
}

/// Analyse the job and (re)build its selection. The user's own choices are
/// kept unless `reset_choices`.
pub async fn analyze(pool: &PgPool, cfg: Option<&OllamaConfig>, user: Uuid, job_id: Uuid, input: AnalyzeInput) -> Result<SelectionView> {
    let job = store::load_job(pool, user, job_id).await.map_err(store_err)?;
    let existing = selection_row(pool, user, job_id).await?;
    let inv = load_inventory(pool, user).await?;
    if inv.master.is_empty() {
        return Err(LibraryError::Invalid(
            "Your career profile is empty. Add work experience, projects or skills (or import a resume) first.".into(),
        ));
    }
    let mut warnings = Vec::new();

    // Job description analysis (reused unless asked for again).
    let stored_jd: Option<JdProfile> = existing.as_ref().and_then(|r| r.jd_analysis.clone()).and_then(|v| serde_json::from_value(v).ok());
    let jd = match stored_jd.filter(|_| !input.reanalyze_jd) {
        Some(jd) => jd,
        None => analyze_jd(cfg, user, &job, &inv.master.skill_names(), &mut warnings).await,
    };

    // Blueprint: explicit choice, else the current one, else the hint.
    let all = blueprints::list(pool, user).await?;
    let current_bp = existing.as_ref().and_then(|r| r.blueprint_id);
    let blueprint_id = match input.blueprint_id {
        Some(choice) => choice,
        None if existing.is_some() => current_bp,
        None => hint_for(&all, &inv.tracks, &job.title, &jd.role_family).map(|h| h.id),
    };
    let blueprint = match blueprint_id {
        Some(id) => {
            let b = all.iter().find(|b| b.id == id).cloned().ok_or(LibraryError::NotFound("Blueprint not found"))?;
            if b.archived_at.is_some() && Some(id) != current_bp {
                return Err(LibraryError::Invalid("This blueprint is archived. Unarchive it first.".into()));
            }
            Some(b)
        }
        None => None,
    };
    let blueprint_changed = existing.is_none() || blueprint_id != current_bp;

    let track_id = match input.track_id {
        Some(Some(t)) => {
            if !library::owns(pool, user, "track", t).await? {
                return Err(LibraryError::NotFound("Track not found"));
            }
            Some(t)
        }
        Some(None) => None,
        None if !blueprint_changed => existing.as_ref().and_then(|r| r.track_id),
        None => match blueprint.as_ref().and_then(|b| b.track_id) {
            Some(t) => Some(t),
            None => sqlx::query_scalar::<_, Uuid>(
                "SELECT id FROM career_tracks WHERE user_id = $1 AND is_default AND archived_at IS NULL",
            )
            .bind(user)
            .fetch_optional(pool)
            .await?,
        },
    };

    let settings = match input.settings {
        Some(s) => {
            s.validate().map_err(LibraryError::Invalid)?;
            s
        }
        None if !blueprint_changed => existing
            .as_ref()
            .and_then(|r| serde_json::from_value(r.settings.clone()).ok())
            .unwrap_or_default(),
        None => blueprint.as_ref().map(Blueprint::settings).unwrap_or_default(),
    };

    let mut prefs = Preferences { track_id, settings: settings.clone(), ..Default::default() };
    if let Some(b) = &blueprint {
        for item in &b.items {
            let key = (item.asset_type.clone(), item.asset_id);
            if item.preference == "exclude" {
                prefs.exclude.insert(key);
            } else {
                prefs.prefer.insert(key);
            }
        }
    }
    let result = matching::run(&jd, &job.title, &inv, &prefs);

    // Keep the user's own choices.
    let previous: HashMap<(String, Uuid), ItemRow> = match (&existing, input.reset_choices) {
        (Some(row), false) => item_rows(pool, user, row.id)
            .await?
            .into_iter()
            .filter(|r| r.user_override)
            .map(|r| ((r.asset_type.clone(), r.asset_id), r))
            .collect(),
        _ => HashMap::new(),
    };
    let approved: HashSet<Uuid> = inv.variants.iter().map(|v| v.id).collect();
    let items: Vec<Value> = result
        .candidates
        .iter()
        .map(|c| {
            let key = (c.asset_type.to_string(), c.asset_id);
            let (included, variant_id, position, options, user_override, origin) = match previous.get(&key) {
                Some(p) => (
                    p.included,
                    p.variant_id.filter(|v| approved.contains(v)),
                    p.position,
                    p.options.clone(),
                    true,
                    "user",
                ),
                None => (
                    c.recommended,
                    c.variant_id,
                    c.position,
                    c.options.clone(),
                    false,
                    if c.from_blueprint { "blueprint" } else { "recommended" },
                ),
            };
            json!({
                "asset_type": c.asset_type, "asset_id": c.asset_id, "included": included, "recommended": c.recommended,
                "origin": origin, "user_override": user_override, "variant_id": variant_id, "position": position,
                "score": c.score, "reasons": c.reasons, "requirement_keys": c.requirement_keys, "options": options,
            })
        })
        .collect();

    let mut tx = pool.begin().await?;
    let id = sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO job_resume_selections (user_id, job_id, blueprint_id, track_id, settings, jd_analysis, requirements, profile_hash, analyzed_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, NOW())
         ON CONFLICT (user_id, job_id) DO UPDATE SET
             blueprint_id = EXCLUDED.blueprint_id, track_id = EXCLUDED.track_id, settings = EXCLUDED.settings,
             jd_analysis = EXCLUDED.jd_analysis, requirements = EXCLUDED.requirements, profile_hash = EXCLUDED.profile_hash,
             analyzed_at = NOW(), revision = job_resume_selections.revision + 1, updated_at = NOW()
         WHERE $9::int IS NULL OR job_resume_selections.revision = $9
         RETURNING id",
    )
    .bind(user)
    .bind(job_id)
    .bind(blueprint_id)
    .bind(track_id)
    .bind(json!(settings))
    .bind(json!(jd))
    .bind(json!(result.requirements))
    .bind(inv.master.content_hash())
    // The user's choices were read at this revision: a save made meanwhile
    // must not be overwritten by this analysis.
    .bind(existing.as_ref().map(|r| r.revision))
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| LibraryError::Conflict("This selection was saved while it was being analysed. Reload it and analyse again.".into()))?;
    sqlx::query("DELETE FROM job_resume_selection_items WHERE selection_id = $1 AND user_id = $2")
        .bind(id)
        .bind(user)
        .execute(&mut *tx)
        .await?;
    insert_items(&mut tx, id, user, &Value::Array(items)).await?;
    tx.commit().await?;

    let row = selection_row(pool, user, job_id).await?.ok_or(LibraryError::NotFound("Selection not found"))?;
    view(pool, user, &job, row, &inv, warnings).await
}

async fn insert_items(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, selection: Uuid, user: Uuid, items: &Value) -> Result<()> {
    sqlx::query(
        "INSERT INTO job_resume_selection_items
             (selection_id, user_id, asset_type, asset_id, included, recommended, origin, user_override, variant_id,
              position, score, reasons, requirement_keys, options)
         SELECT $1, $2, x.asset_type, x.asset_id, x.included, x.recommended, x.origin, x.user_override, x.variant_id,
                x.position, x.score::smallint, COALESCE(x.reasons, '[]'::jsonb),
                ARRAY(SELECT jsonb_array_elements_text(COALESCE(x.requirement_keys, '[]'::jsonb))),
                COALESCE(x.options, '{}'::jsonb)
         FROM jsonb_to_recordset($3) AS x(asset_type text, asset_id uuid, included boolean, recommended boolean,
              origin text, user_override boolean, variant_id uuid, position integer, score integer, reasons jsonb,
              requirement_keys jsonb, options jsonb)
         ON CONFLICT (selection_id, asset_type, asset_id) DO NOTHING",
    )
    .bind(selection)
    .bind(user)
    .bind(items)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Bring back the recommendations (drops the user's own choices; keeps the
/// blueprint, track, settings and job analysis).
pub async fn restore(pool: &PgPool, cfg: Option<&OllamaConfig>, user: Uuid, job_id: Uuid) -> Result<SelectionView> {
    analyze(pool, cfg, user, job_id, AnalyzeInput { reset_choices: true, ..Default::default() }).await
}

// ---------------------------------------------------------------------------
// Save the user's choices
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct ItemChoice {
    pub asset_type: String,
    pub asset_id: Uuid,
    pub included: bool,
    #[serde(default)]
    pub variant_id: Option<Uuid>,
    pub position: i32,
    #[serde(default)]
    pub options: Option<Value>,
}

#[derive(Debug, Deserialize)]
pub struct SaveInput {
    /// The revision the client edited (optimistic concurrency).
    pub revision: Option<i32>,
    #[serde(default)]
    pub settings: Option<Settings>,
    #[serde(default)]
    pub items: Vec<ItemChoice>,
}

const SELECTABLE: &[&str] = &["experience", "contribution", "project", "skill", "education", "certification"];

fn clean_options(options: Option<&Value>, current: &Value) -> Value {
    match options.and_then(|o| o.get("include_description")).and_then(Value::as_bool) {
        Some(v) => json!({ "include_description": v }),
        None => current.clone(),
    }
}

/// Save include/exclude, order, wording and option choices. Items not sent
/// are unchanged; assets that were not candidates (e.g. created after the
/// analysis) can be added explicitly.
pub async fn save(pool: &PgPool, user: Uuid, job_id: Uuid, input: SaveInput) -> Result<SelectionView> {
    let job = store::load_job(pool, user, job_id).await.map_err(store_err)?;
    let row = selection_row(pool, user, job_id).await?.ok_or(LibraryError::NotFound("No career selection for this job yet"))?;
    if input.revision.is_some_and(|r| r != row.revision) {
        return Err(LibraryError::Conflict("This selection changed in another window. Reload it and apply your changes again.".into()));
    }
    if input.items.len() > MAX_CHOICES {
        return Err(LibraryError::Invalid(format!("At most {MAX_CHOICES} items can be saved at once")));
    }
    if let Some(s) = &input.settings {
        s.validate().map_err(LibraryError::Invalid)?;
    }
    let inv = load_inventory(pool, user).await?;
    let current: HashMap<(String, Uuid), ItemRow> =
        item_rows(pool, user, row.id).await?.into_iter().map(|r| ((r.asset_type.clone(), r.asset_id), r)).collect();
    let approved: HashMap<Uuid, Uuid> = inv.variants.iter().map(|v| (v.id, v.contribution_id)).collect();

    let mut updates = Vec::new();
    let mut additions = Vec::new();
    for choice in &input.items {
        if !SELECTABLE.contains(&choice.asset_type.as_str()) {
            return Err(LibraryError::Invalid(format!("Unknown asset type '{}'", choice.asset_type)));
        }
        if let Some(v) = choice.variant_id
            && (choice.asset_type != "contribution" || approved.get(&v) != Some(&choice.asset_id))
        {
            return Err(LibraryError::Invalid("Only an approved wording of the same contribution can be used.".into()));
        }
        // Skills marked learning/interested are never presented as
        // demonstrated skills (change the classification first).
        if choice.asset_type == "skill"
            && choice.included
            && let Some(skill) = inv.master.skills.iter().find(|s| s.id == choice.asset_id)
            && inv.learning.contains(&skill.name.trim().to_lowercase())
        {
            return Err(LibraryError::Invalid(format!(
                "\"{}\" is marked learning or interested in a search profile, so it cannot be presented as a demonstrated skill. Change its classification there first.",
                skill.name
            )));
        }
        let key = (choice.asset_type.clone(), choice.asset_id);
        match current.get(&key) {
            Some(cur) => {
                let options = clean_options(choice.options.as_ref(), &cur.options);
                let changed = cur.included != choice.included
                    || cur.variant_id != choice.variant_id
                    || cur.position != choice.position
                    || cur.options != options;
                if !changed {
                    continue;
                }
                updates.push(json!({
                    "asset_type": choice.asset_type, "asset_id": choice.asset_id, "included": choice.included,
                    "variant_id": choice.variant_id, "position": choice.position, "options": options,
                }));
            }
            None => {
                if !library::owns(pool, user, &choice.asset_type, choice.asset_id).await? {
                    return Err(LibraryError::NotFound("Career record not found"));
                }
                additions.push(json!({
                    "asset_type": choice.asset_type, "asset_id": choice.asset_id, "included": choice.included,
                    "recommended": false, "origin": "user", "user_override": true, "variant_id": choice.variant_id,
                    "position": choice.position, "score": 0,
                    "reasons": [{ "kind": "default", "text": "Added by you", "points": 0 }],
                    "requirement_keys": [], "options": clean_options(choice.options.as_ref(), &json!({})),
                }));
            }
        }
    }

    let mut tx = pool.begin().await?;
    let bumped = sqlx::query(
        "UPDATE job_resume_selections SET revision = revision + 1, settings = COALESCE($3, settings), updated_at = NOW()
         WHERE id = $1 AND user_id = $2 AND revision = $4",
    )
    .bind(row.id)
    .bind(user)
    .bind(input.settings.as_ref().map(|s| json!(s)))
    .bind(row.revision)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if bumped == 0 {
        return Err(LibraryError::Conflict("This selection changed in another window. Reload it and apply your changes again.".into()));
    }
    if !updates.is_empty() {
        sqlx::query(
            "UPDATE job_resume_selection_items i SET included = x.included, variant_id = x.variant_id,
                    position = x.position, options = x.options, user_override = TRUE, origin = 'user'
             FROM jsonb_to_recordset($3) AS x(asset_type text, asset_id uuid, included boolean, variant_id uuid,
                  position integer, options jsonb)
             WHERE i.selection_id = $1 AND i.user_id = $2 AND i.asset_type = x.asset_type AND i.asset_id = x.asset_id",
        )
        .bind(row.id)
        .bind(user)
        .bind(Value::Array(updates))
        .execute(&mut *tx)
        .await?;
    }
    if !additions.is_empty() {
        insert_items(&mut tx, row.id, user, &Value::Array(additions)).await?;
    }
    tx.commit().await?;
    let row = selection_row(pool, user, job_id).await?.ok_or(LibraryError::NotFound("Selection not found"))?;
    view(pool, user, &job, row, &inv, Vec::new()).await
}

// ---------------------------------------------------------------------------
// Resolve for Resume Studio
// ---------------------------------------------------------------------------

/// The job's selection as a [`Composition`]. Creates the recommended
/// selection first when the job has none (the user can review it and
/// generate again). Returns the composition and notes for the user.
pub async fn resolve(pool: &PgPool, cfg: Option<&OllamaConfig>, user: Uuid, job_id: Uuid) -> Result<(Composition, Vec<String>)> {
    let mut notes = Vec::new();
    let view = match get(pool, user, job_id).await {
        Ok(v) => v,
        Err(LibraryError::NotFound(_)) => {
            notes.push("No career selection was saved for this job, so the recommended selection was created and used. Review it under Career selection and generate again to change it.".into());
            analyze(pool, cfg, user, job_id, AnalyzeInput::default()).await?
        }
        Err(e) => return Err(e),
    };
    if view.profile_changed {
        notes.push("Your career profile changed after this selection was analysed; records added since are not included until you re-analyse the selection.".into());
    }
    Ok((compose(&view), notes))
}

/// Build the composition from a selection view (included, available items
/// in the user's order; contribution lines under their selected parent).
pub fn compose(view: &SelectionView) -> Composition {
    let mut notes = Vec::new();
    let mut included: Vec<&ItemView> = view.items.iter().filter(|i| i.included && i.available).collect();
    included.sort_by_key(|i| i.position);
    let of_type = |t: &str| -> Vec<&ItemView> { included.iter().copied().filter(|i| i.asset_type == t).collect() };
    let lines_of = |parent: Uuid| -> Vec<ComposedLine> {
        included
            .iter()
            .filter(|i| i.asset_type == "contribution" && i.parent_id == Some(parent))
            .map(|i| {
                let variant = i.variant_id.and_then(|v| i.variants.iter().find(|o| o.id == v));
                ComposedLine {
                    contribution_id: i.asset_id,
                    text: i.text.clone().unwrap_or_default(),
                    variant_id: variant.map(|v| v.id),
                    variant_text: variant.map(|v| v.text.clone()),
                    variant_angle: variant.map(|v| v.angle.clone()),
                }
            })
            .collect()
    };
    let record = |i: &ItemView| ComposedRecord {
        id: i.asset_id,
        include_description: i.options.get("include_description").and_then(Value::as_bool).unwrap_or(true),
        lines: lines_of(i.asset_id),
    };
    let experiences: Vec<ComposedRecord> = of_type("experience").into_iter().map(record).collect();
    let projects: Vec<ComposedRecord> = of_type("project").into_iter().map(record).collect();
    let orphans = included
        .iter()
        .filter(|i| i.asset_type == "contribution")
        .filter(|i| !i.parent_id.is_some_and(|p| experiences.iter().chain(projects.iter()).any(|r| r.id == p)))
        .count();
    if orphans > 0 {
        notes.push(format!("{orphans} selected contribution(s) belong to an employment or project that is not selected and were left out."));
    }
    let ids = |t: &str| of_type(t).into_iter().map(|i| i.asset_id).collect::<Vec<_>>();
    Composition {
        selection_id: view.id,
        revision: view.revision,
        blueprint_id: view.blueprint_id,
        track_id: view.track_id,
        settings: view.settings.clone(),
        experiences,
        projects,
        skills: ids("skill"),
        education: ids("education"),
        certifications: ids("certification"),
        requirements: view.requirements.clone(),
        jd_analysis: view.jd_analysis.clone(),
        resolved_at: Utc::now(),
        notes,
    }
}
