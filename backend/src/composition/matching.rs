//! JD-to-Career matching engine.
//!
//! Deterministic and explainable: every point a candidate receives comes
//! with a [`Reason`]. Scores are relevance points (0–100) for ordering and
//! default selection, never a probability of being hired.
//!
//! Rules that keep it honest:
//! - A requirement is **strong** only when an employment, contribution,
//!   project, certification, education record or saved evidence note states
//!   it. A skill that is only listed in the skills table makes it
//!   **partial**. Anything else — including a match on a tag only — is
//!   **missing** and must not be claimed.
//! - Relevance points come from the original contribution text; approved
//!   wordings are a presentation choice, not additional evidence.
//! - Skills marked `learning`/`interested` in a search profile never count
//!   as support and are never recommended.
//! - Tags and track membership are relevance hints; they add points and
//!   explanations but never establish proficiency.
//! - Job description keywords are compared with the user's records; a JD
//!   keyword alone is never treated as something the user has.

use chrono::{Datelike, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

use super::Settings;
use crate::jobs::{skills, sources::fnv1a64, text::contains_term};
use crate::resume::{jd::JdProfile, profile::MasterProfile};

// ---------------------------------------------------------------------------
// Requirements
// ---------------------------------------------------------------------------

/// Where a requirement is supported.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SupportRef {
    pub asset_type: String,
    pub asset_id: Uuid,
    pub label: String,
    /// record (stated in a record) | evidence (saved evidence note) |
    /// skill (listed skill only) | tag (tag only)
    pub via: String,
}

/// One thing the job asks for, and how well the Career Library supports it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Requirement {
    pub key: String,
    /// skill | tool | responsibility | domain | qualification | experience
    pub kind: String,
    /// required | preferred
    pub importance: String,
    pub text: String,
    /// strong | partial | missing
    pub support: String,
    /// Only matched by a skill marked learning / interested.
    #[serde(default)]
    pub learning: bool,
    #[serde(default)]
    pub supported_by: Vec<SupportRef>,
    pub explanation: String,
}

fn requirement(kind: &str, importance: &str, text: &str) -> Requirement {
    let text = text.trim().to_string();
    Requirement {
        key: format!("{kind}:{}", fnv1a64(&[text.to_lowercase().as_str()])),
        kind: kind.into(),
        importance: importance.into(),
        text,
        support: "missing".into(),
        learning: false,
        supported_by: Vec::new(),
        explanation: String::new(),
    }
}

/// Requirements of a job description, de-duplicated, required first.
pub fn requirements(jd: &JdProfile) -> Vec<Requirement> {
    let mut out: Vec<Requirement> = Vec::new();
    let push = |kind: &str, importance: &str, text: &str, out: &mut Vec<Requirement>| {
        let t = text.trim();
        if t.chars().count() < 2 || t.chars().count() > 300 {
            return;
        }
        if out.iter().any(|r| r.text.eq_ignore_ascii_case(t)) {
            return;
        }
        out.push(requirement(kind, importance, t));
    };
    for s in &jd.required_skills {
        push("skill", "required", s, &mut out);
    }
    for s in &jd.preferred_skills {
        push("skill", "preferred", s, &mut out);
    }
    for s in jd.technologies.iter().take(20) {
        push("tool", "preferred", s, &mut out);
    }
    for s in jd.responsibilities.iter().take(10) {
        push("responsibility", "required", s, &mut out);
    }
    for s in jd.domain_knowledge.iter().take(6) {
        push("domain", "preferred", s, &mut out);
    }
    for s in jd.mandatory_qualifications.iter().take(6) {
        push("qualification", "required", s, &mut out);
    }
    for s in jd.desirable_qualifications.iter().take(4) {
        push("qualification", "preferred", s, &mut out);
    }
    if let Some(min) = jd.min_years.filter(|m| *m > 0.0) {
        push("experience", "required", &format!("{min}+ years of experience"), &mut out);
    }
    out
}

// ---------------------------------------------------------------------------
// Text matching
// ---------------------------------------------------------------------------

const STOP: &[&str] = &[
    "with", "and", "the", "for", "from", "that", "this", "your", "will", "have", "has", "our", "their", "into", "using",
    "used", "use", "able", "ability", "strong", "good", "excellent", "solid", "knowledge", "understanding", "experience",
    "experienced", "years", "year", "work", "working", "team", "teams", "skills", "skill", "including", "such", "other",
    "across", "within", "must", "should", "plus", "preferred", "required", "requirements", "candidate", "role", "about",
    "also", "well", "both", "more", "least", "highly", "familiarity", "familiar", "proficiency", "proficient", "hands",
    "level", "environment", "environments", "related", "relevant", "similar", "like", "etc",
];

fn stem(word: &str) -> String {
    let w = word.to_lowercase();
    if w.chars().count() > 6 { w.chars().take(6).collect() } else { w }
}

fn significant(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in text.split(|c: char| !c.is_alphanumeric()) {
        if w.chars().count() < 4 || STOP.contains(&w.to_lowercase().as_str()) || w.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let s = stem(w);
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

/// A text prepared for matching.
#[derive(Debug, Clone)]
pub struct Doc {
    text: String,
    lower: String,
    stems: HashSet<String>,
}

impl Doc {
    pub fn new(text: &str) -> Self {
        Doc { text: text.to_string(), lower: text.to_lowercase(), stems: significant(text).into_iter().collect() }
    }
}

/// A requirement prepared for matching (skills named in it, key words).
struct Prepared {
    kind: String,
    term: String,
    named: Vec<String>,
    words: Vec<String>,
    needed: usize,
}

fn prepare(r: &Requirement) -> Prepared {
    let named = if matches!(r.kind.as_str(), "skill" | "tool") { Vec::new() } else { skills::detect(&r.text, &[]) };
    let words = significant(&r.text);
    let needed = match words.len() {
        0 => usize::MAX,
        // Short phrases need every word ("write documentation" must not
        // match any text that merely contains "write").
        1 => 1,
        2 => 2,
        3..=5 => 2,
        _ => 3,
    };
    Prepared { kind: r.kind.clone(), term: r.text.clone(), named, words, needed }
}

fn matches(p: &Prepared, doc: &Doc) -> bool {
    match p.kind.as_str() {
        "skill" | "tool" => {
            skills::mentions(&doc.text, &doc.lower, &p.term)
                // Terms outside the skill dictionary: whole-term match, at
                // least 3 characters. Dictionary terms keep their own
                // aliases and case rules (e.g. "Go" never matches "go").
                || (skills::find_def(&p.term).is_none()
                    && p.term.trim().chars().count() >= 3
                    && contains_term(&doc.lower, &p.term.trim().to_lowercase()))
        }
        "experience" => false,
        _ => {
            if p.named.iter().any(|s| skills::mentions(&doc.text, &doc.lower, s)) {
                return true;
            }
            p.words.iter().filter(|w| doc.stems.contains(*w)).count() >= p.needed
        }
    }
}

/// Does `doc` support requirement `r`? (Used by readiness as well.)
pub fn requirement_matches(r: &Requirement, doc: &Doc) -> bool {
    matches(&prepare(r), doc)
}

// ---------------------------------------------------------------------------
// Inventory (the user's Career Library)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct LibContribution {
    pub id: Uuid,
    pub experience_id: Option<Uuid>,
    pub project_id: Option<Uuid>,
    pub kind: String,
    pub text: String,
    pub display_order: i32,
}

/// An approved presentation variant.
#[derive(Debug, Clone)]
pub struct LibVariant {
    pub id: Uuid,
    pub contribution_id: Uuid,
    pub angle: String,
    pub text: String,
    pub track_id: Option<Uuid>,
}

#[derive(Debug, Clone)]
pub struct LibTag {
    pub id: Uuid,
    pub category: String,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct LibTrackItem {
    pub track_id: Uuid,
    pub asset_type: String,
    pub asset_id: Uuid,
    pub relevance: String,
}

/// Everything the engine may consider — one user's data only.
#[derive(Debug, Clone, Default)]
pub struct Inventory {
    pub master: MasterProfile,
    /// Active (not archived) contributions.
    pub contributions: Vec<LibContribution>,
    /// Approved variants only.
    pub variants: Vec<LibVariant>,
    /// (asset_type, asset_id) → tags.
    pub tags: HashMap<(String, Uuid), Vec<LibTag>>,
    pub track_items: Vec<LibTrackItem>,
    /// Track id → name (non-archived and archived).
    pub tracks: HashMap<Uuid, String>,
    /// (asset_type, asset_id) → linked evidence ids.
    pub evidence_links: HashMap<(String, Uuid), Vec<Uuid>>,
    /// Lower-case skill names marked learning / interested.
    pub learning: HashSet<String>,
}

impl Inventory {
    fn tags_of(&self, asset_type: &str, id: Uuid) -> &[LibTag] {
        self.tags.get(&(asset_type.to_string(), id)).map(Vec::as_slice).unwrap_or(&[])
    }

    fn track_relevance(&self, track: Option<Uuid>, asset_type: &str, id: Uuid) -> Option<&str> {
        let track = track?;
        self.track_items
            .iter()
            .find(|t| t.track_id == track && t.asset_type == asset_type && t.asset_id == id)
            .map(|t| t.relevance.as_str())
    }

    fn evidence_count(&self, asset_type: &str, id: Uuid) -> usize {
        self.evidence_links.get(&(asset_type.to_string(), id)).map(Vec::len).unwrap_or(0)
    }

    fn is_learning(&self, name: &str) -> bool {
        let lower = name.trim().to_lowercase();
        self.learning.contains(&lower) || self.learning.contains(&skills::canonical(name).to_lowercase())
    }

    fn contributions_of(&self, experience: Option<Uuid>, project: Option<Uuid>) -> Vec<&LibContribution> {
        let mut out: Vec<&LibContribution> = self
            .contributions
            .iter()
            .filter(|c| (experience.is_some() && c.experience_id == experience) || (project.is_some() && c.project_id == project))
            .collect();
        out.sort_by_key(|c| c.display_order);
        out
    }
}

// ---------------------------------------------------------------------------
// Preferences (blueprint + job settings)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct Preferences {
    pub track_id: Option<Uuid>,
    /// (asset_type, id) preferred by the blueprint; asset_type may be `tag`.
    pub prefer: HashSet<(String, Uuid)>,
    pub exclude: HashSet<(String, Uuid)>,
    pub settings: Settings,
}

impl Preferences {
    fn has(&self, set: &HashSet<(String, Uuid)>, inv: &Inventory, asset_type: &str, id: Uuid) -> Option<String> {
        if set.contains(&(asset_type.to_string(), id)) {
            return Some(String::new());
        }
        inv.tags_of(asset_type, id)
            .iter()
            .find(|t| set.contains(&("tag".to_string(), t.id)))
            .map(|t| t.name.clone())
    }
}

// ---------------------------------------------------------------------------
// Candidates
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reason {
    /// requirement | title | track | blueprint | recency | evidence | tag |
    /// outcome | variant | limit | learning | excluded | default | parent
    pub kind: String,
    pub text: String,
    #[serde(default)]
    pub points: i16,
}

fn reason(kind: &str, text: impl Into<String>, points: i16) -> Reason {
    Reason { kind: kind.into(), text: text.into(), points }
}

#[derive(Debug, Clone)]
pub struct Candidate {
    pub asset_type: &'static str,
    pub asset_id: Uuid,
    pub recommended: bool,
    pub score: u8,
    pub position: i32,
    pub reasons: Vec<Reason>,
    pub requirement_keys: Vec<String>,
    pub variant_id: Option<Uuid>,
    pub options: serde_json::Value,
    /// Recommended because the blueprint prefers it.
    pub from_blueprint: bool,
}

#[derive(Debug, Clone)]
pub struct MatchResult {
    pub requirements: Vec<Requirement>,
    pub candidates: Vec<Candidate>,
}

fn clamp(points: i32) -> u8 {
    points.clamp(0, 100) as u8
}

fn req_points(r: &Requirement) -> i32 {
    match (r.kind.as_str(), r.importance.as_str()) {
        ("skill" | "tool", "required") => 20,
        ("skill" | "tool", _) => 10,
        ("responsibility", _) => 12,
        ("domain", _) => 8,
        ("qualification", _) => 6,
        _ => 0,
    }
}

/// Points and reasons for the requirements a text supports.
fn requirement_hits(reqs: &[(Requirement, Prepared)], doc: &Doc, cap: i32) -> (i32, Vec<Reason>, Vec<String>) {
    let mut points = 0;
    let mut reasons = Vec::new();
    let mut keys = Vec::new();
    for (r, p) in reqs {
        if r.support == "missing" || !matches(p, doc) {
            continue;
        }
        let pts = req_points(r);
        points += pts;
        keys.push(r.key.clone());
        if reasons.len() < 4 {
            let what = match r.kind.as_str() {
                "skill" | "tool" => format!("Shows {} ({} by the job)", r.text, r.importance),
                "responsibility" => format!("Matches the responsibility \"{}\"", short(&r.text, 80)),
                "domain" => format!("Matches the domain \"{}\"", r.text),
                _ => format!("Supports \"{}\"", short(&r.text, 80)),
            };
            reasons.push(reason("requirement", what, pts as i16));
        }
    }
    if keys.len() > 4 {
        reasons.push(reason("requirement", format!("…and {} more job requirements", keys.len() - 4), 0));
    }
    (points.min(cap), reasons, keys)
}

fn short(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        format!("{}…", text.chars().take(max).collect::<String>())
    }
}

fn tag_hints(reqs: &[(Requirement, Prepared)], tags: &[LibTag]) -> (i32, Vec<Reason>) {
    let mut points = 0;
    let mut reasons = Vec::new();
    for t in tags {
        if t.category == "preference" {
            continue;
        }
        let doc = Doc::new(&t.name);
        if reqs.iter().any(|(r, p)| r.support != "missing" && matches(p, &doc)) && points < 8 {
            points += 4;
            reasons.push(reason("tag", format!("Tagged \"{}\" (a relevance hint, not proof)", t.name), 4));
        }
    }
    (points, reasons)
}

fn years_since(end: Option<NaiveDate>, current: bool) -> Option<i32> {
    if current {
        return Some(0);
    }
    end.map(|d| Utc::now().date_naive().year() - d.year())
}

fn recency(end: Option<NaiveDate>, current: bool) -> (i32, Option<Reason>) {
    match years_since(end, current) {
        Some(0) if current => (8, Some(reason("recency", "Current role", 8))),
        Some(y) if y <= 2 => (6, Some(reason("recency", "Recent (within 2 years)", 6))),
        Some(y) if y <= 5 => (3, Some(reason("recency", "Within the last 5 years", 3))),
        _ => (0, None),
    }
}

fn track_points(inv: &Inventory, prefs: &Preferences, asset_type: &str, id: Uuid, primary: i32, secondary: i32) -> (i32, Option<Reason>) {
    let Some(rel) = inv.track_relevance(prefs.track_id, asset_type, id) else { return (0, None) };
    let name = prefs.track_id.and_then(|t| inv.tracks.get(&t)).cloned().unwrap_or_default();
    let pts = if rel == "primary" { primary } else { secondary };
    (pts, Some(reason("track", format!("In your \"{name}\" track ({rel})"), pts as i16)))
}

/// Run the engine. `job_title` is used for title similarity.
pub fn run(jd: &JdProfile, job_title: &str, inv: &Inventory, prefs: &Preferences) -> MatchResult {
    let mut reqs = requirements(jd);
    assess_support(&mut reqs, inv);
    let prepared: Vec<(Requirement, Prepared)> = reqs.iter().map(|r| (r.clone(), prepare(r))).collect();
    let settings = &prefs.settings;
    let mut candidates: Vec<Candidate> = Vec::new();

    // ---- Employment and its contributions ------------------------------
    let title_words = significant(job_title);
    let mut exp_rows: Vec<(usize, Candidate, Vec<Candidate>)> = Vec::new();
    for (rank, e) in inv.master.experiences.iter().enumerate() {
        let mut reasons = Vec::new();
        let mut points = 0;
        let shared = significant(&e.job_title).iter().filter(|w| title_words.contains(*w)).count();
        if shared > 0 {
            let pts = (shared as i32 * 8).min(16);
            points += pts;
            reasons.push(reason("title", format!("Title \"{}\" is similar to \"{job_title}\"", e.job_title), pts as i16));
        }
        let (rp, rr) = recency(e.end_date, e.is_current);
        points += rp;
        reasons.extend(rr);
        let (tp, tr) = track_points(inv, prefs, "experience", e.id, 10, 5);
        points += tp;
        reasons.extend(tr);
        let excluded = prefs.has(&prefs.exclude, inv, "experience", e.id);
        let preferred = prefs.has(&prefs.prefer, inv, "experience", e.id);
        if preferred.is_some() {
            points += 15;
            reasons.push(reason("blueprint", "Preferred by the blueprint", 15));
        }
        let desc_doc = Doc::new(&format!("{} {}", e.job_title, e.description.as_deref().unwrap_or("")));
        let (dp, dr, dkeys) = requirement_hits(&prepared, &desc_doc, 15);
        points += dp;

        // Contributions of this employment.
        let mut lines: Vec<Candidate> = Vec::new();
        for c in inv.contributions_of(Some(e.id), None) {
            lines.push(score_contribution(c, &prepared, inv, prefs, (e.end_date, e.is_current), "experience", e.id));
        }
        let best = lines.iter().map(|l| l.score as i32).max().unwrap_or(0);
        if best > 0 {
            points += best / 2;
            reasons.push(reason("requirement", "Its contributions match the job (see below)", (best / 2) as i16));
        }
        reasons.extend(dr);
        let mut keys = dkeys;
        for l in &lines {
            for k in &l.requirement_keys {
                if !keys.contains(k) {
                    keys.push(k.clone());
                }
            }
        }
        let score = clamp(points);
        let within_recent = rank < settings.max_experiences as usize;
        let recommended = excluded.is_none() && (within_recent || score >= 30 || preferred.is_some());
        if excluded.is_some() {
            reasons.push(reason("excluded", "Excluded by the blueprint", 0));
        } else if within_recent {
            reasons.push(reason("default", format!("One of your {} most recent roles (employment history)", settings.max_experiences), 0));
        } else if recommended {
            reasons.push(reason("default", "Older role kept because it is relevant to this job", 0));
        } else {
            reasons.push(reason("limit", format!("Older than your {} most recent roles and not relevant to this job", settings.max_experiences), 0));
        }
        let include_description = lines.is_empty() || (!dr_empty(&desc_doc, &prepared) && lines.iter().filter(|l| l.score >= 12).count() < 2);
        let exp = Candidate {
            asset_type: "experience",
            asset_id: e.id,
            recommended,
            score,
            position: rank as i32,
            reasons,
            requirement_keys: keys,
            variant_id: None,
            options: json!({ "include_description": include_description }),
            from_blueprint: preferred.is_some(),
        };
        exp_rows.push((rank, exp, lines));
    }
    let mut included_rank = 0usize;
    for (_, exp, mut lines) in exp_rows {
        let allowed = bullets_allowed(settings.max_bullets_per_experience as usize, included_rank);
        if exp.recommended {
            included_rank += 1;
        }
        choose_lines(&mut lines, exp.recommended, allowed, "Its employment is not selected");
        candidates.push(exp);
        candidates.extend(lines);
    }

    // ---- Projects ----------------------------------------------------------
    let mut projects: Vec<(Candidate, Vec<Candidate>)> = Vec::new();
    for (i, p) in inv.master.projects.iter().enumerate() {
        let doc = Doc::new(&format!(
            "{} {} {} {} {}",
            p.name,
            p.role.as_deref().unwrap_or(""),
            p.description.as_deref().unwrap_or(""),
            p.outcomes.as_deref().unwrap_or(""),
            p.technologies.join(", ")
        ));
        let (mut points, mut reasons, keys) = requirement_hits(&prepared, &doc, 60);
        let (hp, hr) = tag_hints(&prepared, inv.tags_of("project", p.id));
        points += hp;
        reasons.extend(hr);
        let (tp, tr) = track_points(inv, prefs, "project", p.id, 12, 6);
        points += tp;
        reasons.extend(tr);
        let (rp, rr) = recency(p.end_date, p.end_date.is_none() && p.start_date.is_some());
        points += rp / 2;
        reasons.extend(rr.map(|mut r| {
            r.points /= 2;
            if r.text == "Current role" {
                r.text = "Ongoing project".into();
            }
            r
        }));
        let preferred = prefs.has(&prefs.prefer, inv, "project", p.id);
        if preferred.is_some() {
            points += 20;
            reasons.push(reason("blueprint", "Preferred project in the blueprint", 20));
        }
        let excluded = prefs.has(&prefs.exclude, inv, "project", p.id);
        let lines: Vec<Candidate> = inv
            .contributions_of(None, Some(p.id))
            .into_iter()
            .map(|c| score_contribution(c, &prepared, inv, prefs, (p.end_date, false), "project", p.id))
            .collect();
        let include_description = lines.is_empty() || !keys.is_empty();
        let mut cand = Candidate {
            asset_type: "project",
            asset_id: p.id,
            recommended: false,
            score: clamp(points),
            position: i as i32,
            reasons,
            requirement_keys: keys,
            variant_id: None,
            options: json!({ "include_description": include_description }),
            from_blueprint: preferred.is_some(),
        };
        if excluded.is_some() {
            cand.reasons.push(reason("excluded", "Excluded by the blueprint", 0));
            cand.score = 0;
        }
        projects.push((cand, lines));
    }
    projects.sort_by(|a, b| {
        b.0.from_blueprint.cmp(&a.0.from_blueprint).then(b.0.score.cmp(&a.0.score)).then(a.0.position.cmp(&b.0.position))
    });
    let mut chosen = 0usize;
    let max_projects = if settings.has_section("projects") { settings.max_projects as usize } else { 0 };
    for (pos, (mut cand, mut lines)) in projects.into_iter().enumerate() {
        let excluded = cand.reasons.iter().any(|r| r.kind == "excluded");
        let relevant = cand.from_blueprint || (cand.score >= 15 && !cand.requirement_keys.is_empty());
        if !excluded && relevant && chosen < max_projects {
            cand.recommended = true;
            chosen += 1;
        } else if !excluded && relevant {
            cand.reasons.push(reason("limit", format!("Over the limit of {max_projects} projects"), 0));
        } else if !excluded {
            cand.reasons.push(reason("limit", "Not related to this job's requirements", 0));
        }
        cand.position = pos as i32;
        choose_lines(&mut lines, cand.recommended, 3, "Its project is not selected");
        candidates.push(cand);
        candidates.extend(lines);
    }

    // ---- Skills ------------------------------------------------------------
    let mut skill_cands: Vec<Candidate> = Vec::new();
    for (i, s) in inv.master.skills.iter().enumerate() {
        let mut reasons = Vec::new();
        let mut points = 5;
        let mut keys = Vec::new();
        let learning = inv.is_learning(&s.name);
        for (r, _) in &prepared {
            if !matches!(r.kind.as_str(), "skill" | "tool") {
                continue;
            }
            let lower = r.text.to_lowercase();
            if skills::mentions(&r.text, &lower, &s.name) || skills::mentions(&s.name, &s.name.to_lowercase(), &r.text) {
                let pts = if r.importance == "required" { 40 } else { 25 };
                points += pts;
                keys.push(r.key.clone());
                reasons.push(reason("requirement", format!("{} by the job", if r.importance == "required" { "Required" } else { "Preferred" }), pts as i16));
                break;
            }
        }
        let (tp, tr) = track_points(inv, prefs, "skill", s.id, 10, 5);
        points += tp;
        reasons.extend(tr);
        let preferred = prefs.has(&prefs.prefer, inv, "skill", s.id);
        if preferred.is_some() {
            points += 20;
            reasons.push(reason("blueprint", "Preferred skill in the blueprint", 20));
        }
        let excluded = prefs.has(&prefs.exclude, inv, "skill", s.id).is_some();
        if learning {
            reasons.push(reason("learning", "Marked learning or interested in a search profile — not presented as a demonstrated skill", 0));
        }
        if excluded {
            reasons.push(reason("excluded", "Excluded by the blueprint", 0));
        }
        skill_cands.push(Candidate {
            asset_type: "skill",
            asset_id: s.id,
            recommended: !learning && !excluded,
            score: clamp(points),
            position: i as i32,
            reasons,
            requirement_keys: keys,
            variant_id: None,
            options: json!({}),
            from_blueprint: preferred.is_some(),
        });
    }
    skill_cands.sort_by(|a, b| b.score.cmp(&a.score).then(a.position.cmp(&b.position)));
    let max_skills = if settings.has_section("skills") { settings.max_skills as usize } else { 0 };
    let mut taken = 0usize;
    for (pos, mut c) in skill_cands.into_iter().enumerate() {
        if c.recommended {
            if taken < max_skills {
                taken += 1;
                if c.requirement_keys.is_empty() && !c.from_blueprint {
                    c.reasons.push(reason("default", "Listed skill (fills the skills section)", 0));
                }
            } else {
                c.recommended = false;
                c.reasons.push(reason("limit", format!("Over the limit of {max_skills} skills"), 0));
            }
        }
        c.position = pos as i32;
        candidates.push(c);
    }

    // ---- Education and certifications --------------------------------------
    for (i, ed) in inv.master.education.iter().enumerate() {
        let doc = Doc::new(&format!(
            "{} {} {}",
            ed.degree.as_deref().unwrap_or(""),
            ed.field_of_study.as_deref().unwrap_or(""),
            ed.institution
        ));
        let (points, mut reasons, keys) = requirement_hits(&prepared, &doc, 40);
        reasons.push(reason("default", "Education is listed by default", 10));
        let excluded = prefs.has(&prefs.exclude, inv, "education", ed.id).is_some();
        candidates.push(Candidate {
            asset_type: "education",
            asset_id: ed.id,
            recommended: !excluded && settings.has_section("education"),
            score: clamp(points + 10),
            position: i as i32,
            reasons,
            requirement_keys: keys,
            variant_id: None,
            options: json!({}),
            from_blueprint: false,
        });
    }
    for (i, c) in inv.master.certifications.iter().enumerate() {
        let doc = Doc::new(&format!("{} {}", c.name, c.issuing_organization.as_deref().unwrap_or("")));
        let (points, mut reasons, keys) = requirement_hits(&prepared, &doc, 40);
        let expired = c.expiry_date.is_some_and(|d| d < Utc::now().date_naive());
        if expired {
            reasons.push(reason("limit", "Expired certification", 0));
        } else {
            reasons.push(reason("default", "Certifications are listed by default", 10));
        }
        let excluded = prefs.has(&prefs.exclude, inv, "certification", c.id).is_some();
        candidates.push(Candidate {
            asset_type: "certification",
            asset_id: c.id,
            recommended: !excluded && !expired && settings.has_section("certifications"),
            score: clamp(points + if expired { 0 } else { 10 }),
            position: i as i32,
            reasons,
            requirement_keys: keys,
            variant_id: None,
            options: json!({}),
            from_blueprint: false,
        });
    }

    MatchResult { requirements: reqs, candidates }
}

fn dr_empty(doc: &Doc, prepared: &[(Requirement, Prepared)]) -> bool {
    !prepared.iter().any(|(r, p)| r.support != "missing" && matches(p, doc))
}

/// Bullets per employment: full for the two most relevant recent roles,
/// fewer for older ones (resume length control).
fn bullets_allowed(max: usize, included_rank: usize) -> usize {
    match included_rank {
        0 | 1 => max,
        2 | 3 => max.saturating_sub(1).max(2),
        _ => (max / 2).max(2),
    }
}

/// Recommend the best lines of a selected record: matching lines by score,
/// or the first two in the user's order when none matches.
fn choose_lines(lines: &mut [Candidate], parent_selected: bool, allowed: usize, parent_reason: &str) {
    let mut order: Vec<usize> = (0..lines.len()).collect();
    order.sort_by(|a, b| lines[*b].score.cmp(&lines[*a].score).then(lines[*a].position.cmp(&lines[*b].position)));
    let matching: Vec<usize> = order.iter().copied().filter(|i| !lines[*i].requirement_keys.is_empty()).collect();
    let fallback = matching.is_empty();
    let mut picked = 0usize;
    for (pos, i) in order.iter().enumerate() {
        let line = &mut lines[*i];
        line.position = pos as i32;
        let excluded = line.reasons.iter().any(|r| r.kind == "excluded");
        if !parent_selected {
            line.recommended = false;
            line.reasons.push(reason("parent", parent_reason, 0));
            continue;
        }
        if excluded {
            continue;
        }
        let eligible = if fallback { true } else { !line.requirement_keys.is_empty() || line.from_blueprint };
        if eligible && picked < allowed.min(if fallback { 2 } else { allowed }) {
            line.recommended = true;
            picked += 1;
            if fallback {
                line.reasons.push(reason("default", "No line of this record matches the job; your first lines are kept", 0));
            }
        } else if eligible {
            line.reasons.push(reason("limit", format!("Over the limit of {allowed} bullets for this record"), 0));
        } else {
            line.reasons.push(reason("limit", "Not related to this job's requirements", 0));
        }
    }
}

fn score_contribution(
    c: &LibContribution,
    prepared: &[(Requirement, Prepared)],
    inv: &Inventory,
    prefs: &Preferences,
    dates: (Option<NaiveDate>, bool),
    parent_type: &str,
    parent: Uuid,
) -> Candidate {
    let variants: Vec<&LibVariant> = inv.variants.iter().filter(|v| v.contribution_id == c.id).collect();
    // Evidence is the original fact: terms that appear only in a wording do
    // not earn points or requirement links.
    let doc = Doc::new(&c.text);
    let (mut points, mut reasons, keys) = requirement_hits(prepared, &doc, 60);
    let mut tags: Vec<LibTag> = inv.tags_of("contribution", c.id).to_vec();
    tags.extend(inv.tags_of(parent_type, parent).iter().cloned());
    let (hp, hr) = tag_hints(prepared, &tags);
    points += hp;
    reasons.extend(hr);
    let (mut tp, mut tr) = track_points(inv, prefs, "contribution", c.id, 10, 5);
    if tr.is_none() {
        (tp, tr) = track_points(inv, prefs, parent_type, parent, 6, 3);
    }
    points += tp;
    reasons.extend(tr);
    let (rp, rr) = recency(dates.0, dates.1);
    points += rp;
    reasons.extend(rr);
    let evidence = inv.evidence_count("contribution", c.id);
    if evidence > 0 {
        points += 4;
        reasons.push(reason("evidence", format!("Backed by {evidence} evidence item(s)"), 4));
    }
    if c.kind == "achievement" && c.text.chars().any(|ch| ch.is_ascii_digit()) {
        points += 2;
        reasons.push(reason("outcome", "States a measurable outcome", 2));
    }
    let preferred = prefs.has(&prefs.prefer, inv, "contribution", c.id);
    if let Some(tag) = &preferred {
        points += 10;
        let why = if tag.is_empty() { "Preferred by the blueprint".to_string() } else { format!("Has the blueprint's preferred tag \"{tag}\"") };
        reasons.push(reason("blueprint", why, 10));
    }
    if let Some(tag) = prefs.has(&prefs.exclude, inv, "contribution", c.id) {
        let why = if tag.is_empty() { "Excluded by the blueprint".to_string() } else { format!("Has the blueprint's excluded tag \"{tag}\"") };
        reasons.push(reason("excluded", why, 0));
    }

    // Choose an approved wording.
    let mut variant_id = None;
    if prefs.settings.use_approved_variants && !variants.is_empty() {
        let original_hits = prepared.iter().filter(|(r, p)| r.support != "missing" && matches(p, &Doc::new(&c.text))).count();
        let angle = prefs.settings.preferred_angle.as_deref().map(str::to_lowercase).filter(|a| !a.trim().is_empty());
        let best = variants
            .iter()
            .map(|v| {
                let mut why = Vec::new();
                let mut rank = 0;
                if angle.as_deref().is_some_and(|a| v.angle.to_lowercase().contains(a.trim())) {
                    rank += 3;
                    why.push(format!("matches the preferred angle \"{}\"", v.angle));
                }
                if v.track_id.is_some() && v.track_id == prefs.track_id {
                    rank += 2;
                    why.push("written for the selected track".to_string());
                }
                let hits = prepared.iter().filter(|(r, p)| r.support != "missing" && matches(p, &Doc::new(&v.text))).count();
                if hits > original_hits {
                    rank += 1;
                    why.push("covers more of the job's requirements than the original".to_string());
                }
                (rank, v, why)
            })
            .filter(|(rank, _, _)| *rank > 0)
            .max_by_key(|(rank, _, _)| *rank);
        if let Some((_, v, why)) = best {
            variant_id = Some(v.id);
            reasons.push(reason("variant", format!("Uses your approved \"{}\" wording: {}", v.angle, why.join(", ")), 0));
        }
    }

    Candidate {
        asset_type: "contribution",
        asset_id: c.id,
        recommended: false,
        score: clamp(points),
        position: c.display_order,
        reasons,
        requirement_keys: keys,
        variant_id,
        options: json!({}),
        from_blueprint: preferred.is_some(),
    }
}

// ---------------------------------------------------------------------------
// Support assessment
// ---------------------------------------------------------------------------

/// Classify every requirement as strong / partial / missing against the
/// user's own records (see the module documentation).
pub fn assess_support(reqs: &mut [Requirement], inv: &Inventory) {
    let m = &inv.master;
    // (asset_type, id, label, doc, via)
    let mut docs: Vec<(&str, Uuid, String, Doc, &str)> = Vec::new();
    for c in &inv.contributions {
        let label = m
            .experiences
            .iter()
            .find(|e| Some(e.id) == c.experience_id)
            .map(|e| format!("{} @ {}", e.job_title, e.company_name))
            .or_else(|| m.projects.iter().find(|p| Some(p.id) == c.project_id).map(|p| format!("Project: {}", p.name)))
            .unwrap_or_default();
        docs.push(("contribution", c.id, label, Doc::new(&c.text), "record"));
    }
    for e in &m.experiences {
        let text = format!("{} {}", e.job_title, e.description.as_deref().unwrap_or(""));
        docs.push(("experience", e.id, format!("{} @ {}", e.job_title, e.company_name), Doc::new(&text), "record"));
    }
    for p in &m.projects {
        let text = format!(
            "{} {} {} {}",
            p.name,
            p.description.as_deref().unwrap_or(""),
            p.outcomes.as_deref().unwrap_or(""),
            p.technologies.join(", ")
        );
        docs.push(("project", p.id, format!("Project: {}", p.name), Doc::new(&text), "record"));
    }
    for c in &m.certifications {
        docs.push(("certification", c.id, c.name.clone(), Doc::new(&format!("{} {}", c.name, c.issuing_organization.as_deref().unwrap_or(""))), "record"));
    }
    for ed in &m.education {
        let text = format!("{} {} {}", ed.degree.as_deref().unwrap_or(""), ed.field_of_study.as_deref().unwrap_or(""), ed.institution);
        docs.push(("education", ed.id, ed.institution.clone(), Doc::new(&text), "record"));
    }
    for ev in &m.evidence {
        let text = format!("{} {}", ev.title, ev.description.as_deref().unwrap_or(""));
        docs.push(("evidence", ev.id, ev.title.clone(), Doc::new(&text), "evidence"));
    }

    for r in reqs.iter_mut() {
        if r.kind == "experience" {
            let min = r.text.split('+').next().and_then(|n| n.trim().parse::<f32>().ok()).unwrap_or(0.0);
            match m.total_years() {
                Some(have) if have >= min => {
                    r.support = "strong".into();
                    r.explanation = format!("Your dated work history shows about {have} years.");
                }
                Some(have) if have >= min * 0.75 => {
                    r.support = "partial".into();
                    r.explanation = format!("Your dated work history shows about {have} years, a little under {min}.");
                }
                Some(have) => {
                    r.support = "missing".into();
                    r.explanation = format!("Your dated work history shows about {have} years. Do not state more.");
                }
                None => {
                    r.support = "missing".into();
                    r.explanation = "Your employment records have no dates, so years of experience cannot be shown.".into();
                }
            }
            continue;
        }
        let p = prepare(r);
        let mut refs: Vec<SupportRef> = Vec::new();
        for (t, id, label, doc, via) in &docs {
            if matches(&p, doc) && refs.len() < 6 && !refs.iter().any(|x| x.asset_id == *id) {
                refs.push(SupportRef { asset_type: (*t).into(), asset_id: *id, label: label.clone(), via: (*via).into() });
            }
        }
        let is_skill = matches!(r.kind.as_str(), "skill" | "tool");
        let learning = is_skill && inv.is_learning(&r.text);
        if refs.is_empty() {
            // Listed skills (not learning) → partial.
            for s in &m.skills {
                let lower = s.name.to_lowercase();
                let listed = if is_skill {
                    skills::mentions(&r.text, &r.text.to_lowercase(), &s.name) || skills::mentions(&s.name, &lower, &r.text)
                } else {
                    matches(&p, &Doc::new(&s.name))
                };
                if listed && !inv.is_learning(&s.name) && refs.len() < 6 {
                    refs.push(SupportRef { asset_type: "skill".into(), asset_id: s.id, label: s.name.clone(), via: "skill".into() });
                }
            }
        }
        if refs.is_empty() {
            for ((t, id), tags) in &inv.tags {
                if tags.iter().any(|tag| tag.category != "preference" && matches(&p, &Doc::new(&tag.name))) && refs.len() < 3 {
                    let label = tags.iter().map(|t| t.name.as_str()).collect::<Vec<_>>().join(", ");
                    refs.push(SupportRef { asset_type: t.clone(), asset_id: *id, label, via: "tag".into() });
                }
            }
        }
        let records = refs.iter().filter(|x| x.via == "record" || x.via == "evidence").count();
        r.learning = learning && records == 0;
        if r.learning {
            // A learning/interested skill is never support, not even weak.
            refs.retain(|x| x.via == "record" || x.via == "evidence");
        }
        if records > 0 {
            r.support = "strong".into();
            let first = refs.iter().find(|x| x.via != "skill" && x.via != "tag").map(|x| x.label.clone()).unwrap_or_default();
            r.explanation = if records > 1 {
                format!("Stated in {records} of your records, e.g. {first}.")
            } else {
                format!("Stated in {first}.")
            };
        } else if refs.iter().any(|x| x.via == "skill") {
            r.support = "partial".into();
            r.explanation = "Listed in your skills, but no employment or project record describes using it. Add a contribution or evidence to strengthen it.".into();
        } else if r.learning {
            r.support = "missing".into();
            r.explanation = "You marked this as learning or interested. It will not be claimed as professional experience.".into();
        } else if refs.iter().any(|x| x.via == "tag") {
            r.support = "missing".into();
            r.explanation = "Only one of your tags matches. Tags are hints, not proof, so it will not be claimed: describe the work in a record or link evidence if it is true.".into();
        } else {
            r.support = "missing".into();
            r.explanation = "Not found in your career records. It will not be claimed; add it to your profile only if it is true.".into();
        }
        r.supported_by = refs;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resume::profile::fixtures::{sample_profile, uuid};

    fn jd() -> JdProfile {
        JdProfile {
            target_role: "Backend Engineer".into(),
            required_skills: vec!["Rust".into(), "Kafka".into(), "Kubernetes".into()],
            preferred_skills: vec!["Docker".into(), "Terraform".into()],
            responsibilities: vec!["Reduce latency of payment services".into()],
            domain_knowledge: vec!["Payments".into()],
            min_years: Some(5.0),
            ..Default::default()
        }
    }

    fn inventory() -> Inventory {
        let master = sample_profile();
        let contributions = vec![
            LibContribution { id: uuid(100), experience_id: Some(uuid(10)), project_id: None, kind: "achievement".into(), text: "Reduced p99 latency of the ledger service by 40%".into(), display_order: 1 },
            LibContribution { id: uuid(101), experience_id: Some(uuid(10)), project_id: None, kind: "achievement".into(), text: "Migrated batch jobs from cron to Kafka consumers".into(), display_order: 2 },
            LibContribution { id: uuid(102), experience_id: Some(uuid(10)), project_id: None, kind: "contribution".into(), text: "Organised the office book club".into(), display_order: 3 },
        ];
        let mut learning = HashSet::new();
        learning.insert("terraform".to_string());
        Inventory { master, contributions, learning, ..Default::default() }
    }

    fn req<'a>(m: &'a MatchResult, text: &str) -> &'a Requirement {
        m.requirements.iter().find(|r| r.text == text).unwrap()
    }

    fn cand(m: &MatchResult, id: Uuid) -> &Candidate {
        m.candidates.iter().find(|c| c.asset_id == id).unwrap()
    }

    #[test]
    fn support_levels_are_evidence_based() {
        let m = run(&jd(), "Senior Backend Engineer", &inventory(), &Preferences::default());
        assert_eq!(req(&m, "Rust").support, "strong", "described in an employment record");
        assert_eq!(req(&m, "Kafka").support, "strong", "described in a contribution");
        assert_eq!(req(&m, "Docker").support, "partial", "only listed as a skill");
        assert_eq!(req(&m, "Kubernetes").support, "missing");
        let tf = req(&m, "Terraform");
        assert_eq!(tf.support, "missing");
        assert!(tf.learning, "learning skills are never support");
        assert_eq!(req(&m, "5+ years of experience").support, "strong");
    }

    #[test]
    fn contributions_are_ranked_and_explained() {
        let m = run(&jd(), "Senior Backend Engineer", &inventory(), &Preferences::default());
        let kafka = cand(&m, uuid(101));
        assert!(kafka.recommended);
        assert!(kafka.reasons.iter().any(|r| r.kind == "requirement" && r.text.contains("Kafka")), "{:?}", kafka.reasons);
        let latency = cand(&m, uuid(100));
        assert!(latency.recommended, "{:?}", latency.reasons);
        let club = cand(&m, uuid(102));
        assert!(!club.recommended, "unrelated lines are not recommended");
        assert!(club.reasons.iter().any(|r| r.kind == "limit"));
        assert!(kafka.score > club.score);
    }

    #[test]
    fn learning_and_excluded_skills_are_not_recommended() {
        let mut inv = inventory();
        inv.master.skills.push(crate::resume::profile::SkillRecord { id: uuid(39), name: "Terraform".into(), category: None, proficiency: None, years: None });
        let mut prefs = Preferences::default();
        prefs.exclude.insert(("skill".into(), uuid(33)));
        let m = run(&jd(), "Backend Engineer", &inv, &prefs);
        assert!(!cand(&m, uuid(39)).recommended, "learning skill");
        assert!(!cand(&m, uuid(33)).recommended, "excluded by the blueprint");
        let rust = cand(&m, uuid(30));
        assert!(rust.recommended);
        assert!(rust.score >= 40);
    }

    #[test]
    fn approved_variant_for_the_preferred_angle_is_chosen() {
        let mut inv = inventory();
        inv.variants.push(LibVariant { id: uuid(300), contribution_id: uuid(101), angle: "Data engineering".into(), text: "Moved scheduled batch processing to Kafka consumers".into(), track_id: None });
        let mut prefs = Preferences::default();
        prefs.settings.preferred_angle = Some("data".into());
        let m = run(&jd(), "Data Engineer", &inv, &prefs);
        assert_eq!(cand(&m, uuid(101)).variant_id, Some(uuid(300)));
        prefs.settings.use_approved_variants = false;
        let m = run(&jd(), "Data Engineer", &inv, &prefs);
        assert_eq!(cand(&m, uuid(101)).variant_id, None);
    }

    #[test]
    fn tags_and_learning_skills_are_never_support() {
        let mut inv = inventory();
        let tag = |name: &str| LibTag { id: Uuid::new_v4(), category: "technical_skill".into(), name: name.into() };
        inv.tags.insert(("contribution".into(), uuid(102)), vec![tag("Kubernetes"), tag("Terraform")]);
        let m = run(&jd(), "Backend Engineer", &inv, &Preferences::default());
        let kube = req(&m, "Kubernetes");
        assert_eq!(kube.support, "missing", "a tag alone is not evidence");
        assert!(m.candidates.iter().all(|c| !c.requirement_keys.contains(&kube.key)));
        let tf = req(&m, "Terraform");
        assert_eq!(tf.support, "missing");
        assert!(tf.learning);
        assert!(tf.supported_by.is_empty(), "learning skills get no weak support either");
    }

    #[test]
    fn approved_wording_terms_are_not_evidence() {
        let mut inv = inventory();
        // The user approved a wording that mentions Kubernetes; the original does not.
        inv.variants.push(LibVariant { id: uuid(301), contribution_id: uuid(100), angle: "Platform".into(), text: "Reduced p99 latency of the ledger service on Kubernetes by 40%".into(), track_id: None });
        let m = run(&jd(), "Backend Engineer", &inv, &Preferences::default());
        let kube = req(&m, "Kubernetes");
        assert_eq!(kube.support, "missing");
        assert!(!cand(&m, uuid(100)).requirement_keys.contains(&kube.key));
    }

    #[test]
    fn short_terms_and_phrases_do_not_match_loosely() {
        let go = requirement("skill", "required", "Go");
        assert!(!requirement_matches(&go, &Doc::new("We go live every week with the payments team")));
        let docs = requirement("responsibility", "required", "Write documentation");
        assert!(!requirement_matches(&docs, &Doc::new("Write integration tests for the ledger")));
        assert!(requirement_matches(&docs, &Doc::new("Wrote documentation for the public API")) || requirement_matches(&docs, &Doc::new("Write documentation for the public API")));
    }

    #[test]
    fn requirement_text_matching() {
        let r = requirement("responsibility", "required", "Design and operate data pipelines for analytics");
        assert!(requirement_matches(&r, &Doc::new("Built data pipelines that feed analytics dashboards")));
        assert!(!requirement_matches(&r, &Doc::new("Organised the office book club")));
        let s = requirement("skill", "required", "PostgreSQL");
        assert!(requirement_matches(&s, &Doc::new("Tuned Postgres queries")) || requirement_matches(&s, &Doc::new("Tuned PostgreSQL queries")));
    }
}
