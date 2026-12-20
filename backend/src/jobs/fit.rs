//! Job Fit Score: how well the saved career evidence matches a role.
//!
//! Deterministic and transparent. The score is a weighted average of
//! components (required skills, preferred skills, experience, title,
//! responsibilities, domain, seniority). A component that cannot be assessed
//! (the posting does not state it, or the profile has no data for it) is
//! excluded and the remaining weights are renormalized; the response says
//! which weight was assessed. No LLM produces or adjusts the score.
//!
//! Every positive skill match cites the saved career records it relies on.
//! Missing evidence is reported as `not_evidenced`, which is different from
//! `does_not_match` (the profile has data that contradicts the requirement,
//! e.g. fewer dated years than requested).
//!
//! This is not a Resume Readiness Score (how well a resume communicates the
//! evidence) and it does not reproduce any employer's ATS.

use chrono::{NaiveDate, Utc};
use serde::Serialize;
use sqlx::{FromRow, PgPool};
use std::collections::HashSet;
use uuid::Uuid;

use super::{
    Job,
    analysis::{
        EvidenceRef, FitAnalysis, FitComponent, FitItem, JdAnalysis, RelevantItem, SkillAssessment, SkillGap,
        SkillMatch, capitalize, detect_seniority, domain_phrases, label_for_score, label_text, seniority_rank,
        significant_terms,
    },
    skills,
    text::{contains_term, truncate},
};

// ---------------------------------------------------------------------------
// Candidate data
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct ProfileLite {
    pub id: Uuid,
    pub full_name: String,
    pub headline: Option<String>,
    pub professional_summary: Option<String>,
    pub location: Option<String>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct SkillRow {
    pub id: Uuid,
    pub name: String,
    pub category: Option<String>,
    pub proficiency: Option<String>,
    pub years: Option<f64>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct ExperienceRow {
    pub id: Uuid,
    pub company_name: String,
    pub job_title: String,
    pub start_date: Option<NaiveDate>,
    pub end_date: Option<NaiveDate>,
    pub is_current: bool,
    pub description: Option<String>,
    pub achievements: Vec<String>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct ProjectRow {
    pub id: Uuid,
    pub name: String,
    pub role: Option<String>,
    pub description: Option<String>,
    pub technologies: Vec<String>,
    pub outcomes: Option<String>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct EducationRow {
    pub id: Uuid,
    pub institution: String,
    pub degree: Option<String>,
    pub field_of_study: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct CertificationRow {
    pub id: Uuid,
    pub name: String,
    pub issuing_organization: Option<String>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct EvidenceRow {
    pub id: Uuid,
    pub title: String,
    pub evidence_type: String,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct CandidateData {
    pub profile: Option<ProfileLite>,
    pub skills: Vec<SkillRow>,
    pub experiences: Vec<ExperienceRow>,
    pub projects: Vec<ProjectRow>,
    pub education: Vec<EducationRow>,
    pub certifications: Vec<CertificationRow>,
    pub evidence: Vec<EvidenceRow>,
}

impl CandidateData {
    pub fn is_empty(&self) -> bool {
        self.skills.is_empty() && self.experiences.is_empty() && self.projects.is_empty()
    }

    /// Skill names and project technologies, used to extend JD skill detection.
    pub fn skill_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.skills.iter().map(|s| s.name.clone()).collect();
        for project in &self.projects {
            names.extend(project.technologies.iter().cloned());
        }
        names.sort_by_key(|n| n.to_lowercase());
        names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        names
    }

    /// All record ids that may be cited as evidence.
    pub fn evidence_ids(&self) -> HashSet<String> {
        let mut ids = HashSet::new();
        ids.extend(self.skills.iter().map(|r| r.id.to_string()));
        ids.extend(self.experiences.iter().map(|r| r.id.to_string()));
        ids.extend(self.projects.iter().map(|r| r.id.to_string()));
        ids.extend(self.education.iter().map(|r| r.id.to_string()));
        ids.extend(self.certifications.iter().map(|r| r.id.to_string()));
        ids.extend(self.evidence.iter().map(|r| r.id.to_string()));
        if let Some(p) = &self.profile {
            ids.insert(p.id.to_string());
        }
        ids
    }

    pub fn total_years(&self) -> Option<f32> {
        let today = Utc::now().date_naive();
        let mut ranges: Vec<(NaiveDate, NaiveDate)> = self
            .experiences
            .iter()
            .filter_map(|e| {
                let start = e.start_date?;
                let end = if e.is_current { today } else { e.end_date? };
                (end >= start).then_some((start, end))
            })
            .collect();
        if ranges.is_empty() {
            return None;
        }
        ranges.sort();

        let mut total_days = 0i64;
        let (mut cur_start, mut cur_end) = ranges[0];
        for &(start, end) in &ranges[1..] {
            if start <= cur_end {
                cur_end = cur_end.max(end);
            } else {
                total_days += (cur_end - cur_start).num_days();
                cur_start = start;
                cur_end = end;
            }
        }
        total_days += (cur_end - cur_start).num_days();

        let years = total_days as f32 / 365.25;
        Some((years * 2.0).round() / 2.0)
    }

    pub fn latest_title(&self) -> Option<&str> {
        self.experiences
            .iter()
            .max_by_key(|e| (e.is_current, e.end_date.or(e.start_date)))
            .map(|e| e.job_title.as_str())
    }
}

/// One user's career data (never another user's: Milestone 5.1).
pub async fn load_candidate(pool: &PgPool, user_id: Uuid) -> Result<CandidateData, sqlx::Error> {
    let profile = sqlx::query_as::<_, ProfileLite>(
        "SELECT id, full_name, headline, professional_summary, location
         FROM user_profiles WHERE user_id = $1",
    )
    .bind(user_id)
    .fetch_optional(pool)
    .await?;

    let Some(profile) = profile else {
        return Ok(CandidateData::default());
    };
    let pid = profile.id;

    let skills = sqlx::query_as::<_, SkillRow>(
        "SELECT id, name, category, proficiency, years_experience::float8 AS years
         FROM skills WHERE profile_id = $1 ORDER BY display_order, name",
    )
    .bind(pid)
    .fetch_all(pool)
    .await?;

    let experiences = sqlx::query_as::<_, ExperienceRow>(
        "SELECT id, company_name, job_title, start_date, end_date, is_current, description, achievements
         FROM work_experiences WHERE profile_id = $1
         ORDER BY is_current DESC, start_date DESC NULLS LAST",
    )
    .bind(pid)
    .fetch_all(pool)
    .await?;

    let projects = sqlx::query_as::<_, ProjectRow>(
        "SELECT id, name, role, description, technologies, outcomes
         FROM projects WHERE profile_id = $1 ORDER BY display_order, name",
    )
    .bind(pid)
    .fetch_all(pool)
    .await?;

    let education = sqlx::query_as::<_, EducationRow>(
        "SELECT id, institution, degree, field_of_study, description
         FROM education WHERE profile_id = $1 ORDER BY start_date DESC NULLS LAST",
    )
    .bind(pid)
    .fetch_all(pool)
    .await?;

    let certifications = sqlx::query_as::<_, CertificationRow>(
        "SELECT id, name, issuing_organization
         FROM certifications WHERE profile_id = $1 ORDER BY issue_date DESC NULLS LAST",
    )
    .bind(pid)
    .fetch_all(pool)
    .await?;

    let evidence = sqlx::query_as::<_, EvidenceRow>(
        "SELECT id, title, evidence_type, description
         FROM career_evidence WHERE profile_id = $1 ORDER BY created_at DESC",
    )
    .bind(pid)
    .fetch_all(pool)
    .await?;

    Ok(CandidateData {
        profile: Some(profile),
        skills,
        experiences,
        projects,
        education,
        certifications,
        evidence,
    })
}

/// Skill names marked `learning` or `interested` in any search profile.
/// These never count as demonstrated skills on their own.
pub async fn load_learning_skills(pool: &PgPool, user_id: Uuid) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar::<_, String>(
        "SELECT DISTINCT LOWER(TRIM(s->>'name'))
         FROM job_search_profiles p, jsonb_array_elements(p.skills) s
         WHERE p.user_id = $1
           AND s->>'classification' IN ('learning', 'interested')
           AND COALESCE(TRIM(s->>'name'), '') <> ''",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await
}

// ---------------------------------------------------------------------------
// Indexed candidate records
// ---------------------------------------------------------------------------

struct Item {
    kind: &'static str,
    id: Option<String>,
    label: String,
    /// Experience job title / project name (for title alignment).
    title: String,
    text: String,
    lower: String,
    tech: Vec<String>,
}

impl Item {
    fn evidence(&self) -> EvidenceRef {
        EvidenceRef { kind: self.kind.into(), id: self.id.clone(), label: self.label.clone() }
    }

    fn is_work(&self) -> bool {
        self.kind == "experience" || self.kind == "project"
    }
}

fn index_candidate(c: &CandidateData) -> Vec<Item> {
    let mut items = Vec::new();
    let mut push = |kind: &'static str, id: Option<String>, label: String, title: String, text: String, tech: Vec<String>| {
        let lower = text.to_lowercase();
        items.push(Item { kind, id, label, title, text, lower, tech });
    };

    for e in &c.experiences {
        let text = format!(
            "{}\n{}\n{}",
            e.job_title,
            e.description.clone().unwrap_or_default(),
            e.achievements.join("\n")
        );
        push("experience", Some(e.id.to_string()), format!("{} @ {}", e.job_title, e.company_name), e.job_title.clone(), text, vec![]);
    }
    for p in &c.projects {
        let text = format!(
            "{}\n{}\n{}\n{}\n{}",
            p.name,
            p.role.clone().unwrap_or_default(),
            p.description.clone().unwrap_or_default(),
            p.technologies.join(", "),
            p.outcomes.clone().unwrap_or_default()
        );
        let tech = p.technologies.iter().map(|t| t.to_lowercase()).collect();
        push("project", Some(p.id.to_string()), format!("Project: {}", p.name), p.role.clone().unwrap_or_default(), text, tech);
    }
    for cert in &c.certifications {
        let text = format!("{} {}", cert.name, cert.issuing_organization.clone().unwrap_or_default());
        push("certification", Some(cert.id.to_string()), format!("Certification: {}", cert.name), String::new(), text, vec![]);
    }
    for ed in &c.education {
        let label = match (&ed.degree, &ed.field_of_study) {
            (Some(d), Some(f)) => format!("{d} in {f}, {}", ed.institution),
            (Some(d), None) => format!("{d}, {}", ed.institution),
            _ => ed.institution.clone(),
        };
        let text = format!(
            "{} {} {} {}",
            ed.institution,
            ed.degree.clone().unwrap_or_default(),
            ed.field_of_study.clone().unwrap_or_default(),
            ed.description.clone().unwrap_or_default()
        );
        push("education", Some(ed.id.to_string()), label, String::new(), text, vec![]);
    }
    for ev in &c.evidence {
        let text = format!("{}\n{}", ev.title, ev.description.clone().unwrap_or_default());
        push("evidence", Some(ev.id.to_string()), format!("Evidence: {}", ev.title), String::new(), text, vec![]);
    }
    if let Some(p) = &c.profile {
        let text = format!(
            "{}\n{}",
            p.headline.clone().unwrap_or_default(),
            p.professional_summary.clone().unwrap_or_default()
        );
        if !text.trim().is_empty() {
            push("profile", Some(p.id.to_string()), "Profile headline / summary".into(), p.headline.clone().unwrap_or_default(), text, vec![]);
        }
    }
    items
}

fn skill_row_label(row: &SkillRow) -> String {
    let mut details = Vec::new();
    if let Some(p) = &row.proficiency {
        details.push(p.clone());
    }
    if let Some(y) = row.years {
        details.push(format!("{y} yrs"));
    }
    if details.is_empty() {
        format!("Skill: {}", row.name)
    } else {
        format!("Skill: {} ({})", row.name, details.join(", "))
    }
}

fn push_evidence(list: &mut Vec<EvidenceRef>, item: EvidenceRef) {
    if !list.iter().any(|e| e.id == item.id && e.kind == item.kind) {
        list.push(item);
    }
}

// ---------------------------------------------------------------------------
// Skills
// ---------------------------------------------------------------------------

/// Classify one JD skill against the saved records.
fn assess_skill(
    skill: &str,
    importance: &str,
    candidate: &CandidateData,
    items: &[Item],
    learning: &[String],
    candidate_skills: &[String],
) -> SkillAssessment {
    let canonical = skills::canonical(skill);
    let aliases = skills::aliases_for(skill);
    let same = |name: &str| {
        let n = name.trim().to_lowercase();
        skills::canonical(name).eq_ignore_ascii_case(&canonical) || aliases.contains(&n)
    };

    let rows: Vec<&SkillRow> = candidate.skills.iter().filter(|row| same(&row.name)).collect();
    let mut usage: Vec<&Item> = Vec::new();
    let mut other: Vec<&Item> = Vec::new();
    for item in items {
        let tech_hit = item.tech.iter().any(|t| same(t));
        if tech_hit || skills::mentions(&item.text, &item.lower, skill) {
            if item.is_work() {
                usage.push(item);
            } else {
                other.push(item);
            }
        }
    }
    let marked_learning = learning.iter().any(|l| same(l));
    let beginner_only = !rows.is_empty() && rows.iter().all(|r| r.proficiency.as_deref() == Some("beginner"));

    let mut evidence: Vec<EvidenceRef> = Vec::new();
    let row_refs: Vec<EvidenceRef> = rows
        .iter()
        .map(|r| EvidenceRef { kind: "skill".into(), id: Some(r.id.to_string()), label: skill_row_label(r) })
        .collect();

    let mut out = SkillAssessment {
        skill: skill.to_string(),
        importance: importance.to_string(),
        ..Default::default()
    };

    if !usage.is_empty() {
        for item in &usage {
            push_evidence(&mut evidence, item.evidence());
        }
        for r in row_refs {
            push_evidence(&mut evidence, r);
        }
        out.status = "demonstrated".into();
        out.credit = 1.0;
        out.note = format!(
            "Used in {}.",
            usage.iter().take(3).map(|i| i.label.as_str()).collect::<Vec<_>>().join("; ")
        );
        if marked_learning {
            out.note.push_str(" You marked it as learning in a search profile; counted because a work or project record shows it in use.");
        }
    } else if !rows.is_empty() && (marked_learning || beginner_only) {
        evidence = row_refs;
        out.status = "learning".into();
        out.credit = 0.0;
        out.note = if beginner_only {
            "Listed as a beginner skill with no work or project record using it; not counted as demonstrated.".into()
        } else {
            "Marked as learning/interested in a search profile; not counted as demonstrated.".into()
        };
    } else if !rows.is_empty() || !other.is_empty() {
        for r in row_refs {
            push_evidence(&mut evidence, r);
        }
        for item in &other {
            push_evidence(&mut evidence, item.evidence());
        }
        out.status = "partial".into();
        out.credit = 0.5;
        out.note = if rows.is_empty() {
            format!(
                "Mentioned only in {}; no work experience or project shows it in use.",
                other.iter().take(2).map(|i| i.label.as_str()).collect::<Vec<_>>().join("; ")
            )
        } else {
            "Listed in your skills, but no saved work experience or project shows it in use.".into()
        };
    } else if marked_learning {
        out.status = "learning".into();
        out.credit = 0.0;
        out.note = "Marked as learning/interested in a search profile; no saved record shows it.".into();
    } else {
        out.status = "not_evidenced".into();
        out.credit = 0.0;
        out.related = skills::family_of(skill)
            .map(|family| {
                candidate_skills
                    .iter()
                    .filter(|c| skills::family_of(c) == Some(family) && !c.eq_ignore_ascii_case(skill))
                    .take(3)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        out.note = if out.related.is_empty() {
            "No saved record mentions it. This is missing evidence, not proof you lack the skill.".into()
        } else {
            format!(
                "No saved record mentions it; related experience with {} may transfer (not counted).",
                out.related.join(", ")
            )
        };
    }
    out.evidence = evidence;
    out
}

// ---------------------------------------------------------------------------
// Components
// ---------------------------------------------------------------------------

pub const FIT_METHOD: &str = "job-fit-v2";
pub const DISCLAIMER: &str = "Job Fit is a transparent, rules-based estimate of how your saved career evidence matches this posting. \
It is not an ATS score, does not predict how an employer's screening software will rank you, and is separate from how well a resume presents that evidence.";

pub const W_REQUIRED: u32 = 35;
pub const W_PREFERRED: u32 = 10;
pub const W_EXPERIENCE: u32 = 15;
pub const W_TITLE: u32 = 10;
pub const W_RESPONSIBILITIES: u32 = 15;
pub const W_DOMAIN: u32 = 10;
pub const W_SENIORITY: u32 = 5;

fn not_assessed(key: &str, label: &str, weight: u32, detail: impl Into<String>) -> FitComponent {
    FitComponent {
        key: key.into(),
        label: label.into(),
        weight,
        score: None,
        status: "not_assessed".into(),
        detail: detail.into(),
        ..Default::default()
    }
}

fn pct(credits: f32, total: usize) -> u8 {
    if total == 0 {
        return 0;
    }
    ((credits / total as f32) * 100.0).round().clamp(0.0, 100.0) as u8
}

fn coverage_status(score: u8) -> &'static str {
    match score {
        80..=100 => "match",
        1..=79 => "partial",
        _ => "not_evidenced",
    }
}

fn skills_component(key: &str, label: &str, weight: u32, list: &[&SkillAssessment]) -> FitComponent {
    if list.is_empty() {
        return not_assessed(key, label, weight, format!("The posting lists no {} skills.", if key == "required_skills" { "required" } else { "preferred" }));
    }
    let credits: f32 = list.iter().map(|s| s.credit).sum();
    let score = pct(credits, list.len());
    let count = |status: &str| list.iter().filter(|s| s.status == status).count();
    let mut evidence = Vec::new();
    for s in list.iter().filter(|s| s.status == "demonstrated") {
        for e in s.evidence.iter().filter(|e| e.kind == "experience" || e.kind == "project") {
            push_evidence(&mut evidence, e.clone());
        }
    }
    evidence.truncate(8);
    FitComponent {
        key: key.into(),
        label: label.into(),
        weight,
        score: Some(score),
        status: coverage_status(score).into(),
        detail: format!(
            "{} of {}: {} demonstrated, {} listed only (half credit), {} learning, {} not evidenced.",
            list.len(),
            label.to_lowercase(),
            count("demonstrated"),
            count("partial"),
            count("learning"),
            count("not_evidenced")
        ),
        evidence,
        items: Vec::new(),
    }
}

fn experience_component(jd: &JdAnalysis, candidate: &CandidateData) -> FitComponent {
    let (key, label, weight) = ("experience", "Experience", W_EXPERIENCE);
    let Some(min) = jd.experience.min_years else {
        return not_assessed(key, label, weight, "The posting states no years-of-experience requirement.");
    };
    let Some(have) = candidate.total_years() else {
        let mut c = not_assessed(
            key,
            label,
            weight,
            format!("The posting asks for {min}+ years; your saved work history has no dates, so this was not scored."),
        );
        c.status = "not_evidenced".into();
        return c;
    };
    let (score, status) = if have >= min {
        (100, "match")
    } else if have >= min - 1.0 {
        (75, "partial")
    } else if have >= min * 0.5 {
        (40, "does_not_match")
    } else {
        (10, "does_not_match")
    };
    let evidence = candidate
        .experiences
        .iter()
        .filter(|e| e.start_date.is_some())
        .take(5)
        .map(|e| EvidenceRef {
            kind: "experience".into(),
            id: Some(e.id.to_string()),
            label: format!("{} @ {}", e.job_title, e.company_name),
        })
        .collect();
    FitComponent {
        key: key.into(),
        label: label.into(),
        weight,
        score: Some(score),
        status: status.into(),
        detail: format!("About {have} years of dated work history vs {min}+ requested."),
        evidence,
        items: Vec::new(),
    }
}

const TITLE_STOPWORDS: &[&str] = &[
    "senior", "junior", "lead", "staff", "principal", "the", "and", "for", "with", "intern",
    "remote", "hybrid", "full", "time", "level", "mid", "india", "global",
];

fn title_terms(title: &str) -> Vec<String> {
    significant_terms(title)
        .into_iter()
        .chain(
            title
                .to_lowercase()
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| w.len() == 3)
                .map(str::to_string),
        )
        .filter(|w| !TITLE_STOPWORDS.contains(&w.as_str()))
        .fold(Vec::new(), |mut acc, w| {
            if !acc.contains(&w) {
                acc.push(w);
            }
            acc
        })
}

fn title_component(job: &Job, items: &[Item]) -> FitComponent {
    let (key, label, weight) = ("title", "Title alignment", W_TITLE);
    let wanted = title_terms(&job.title);
    if wanted.is_empty() {
        return not_assessed(key, label, weight, "The job title has no distinctive words to compare.");
    }
    let titled: Vec<&Item> = items
        .iter()
        .filter(|i| (i.kind == "experience" || i.kind == "profile") && !i.title.trim().is_empty())
        .collect();
    if titled.is_empty() {
        let mut c = not_assessed(key, label, weight, "No saved job titles or headline to compare with.");
        c.status = "not_evidenced".into();
        return c;
    }
    let mut best: Option<(&Item, Vec<String>)> = None;
    for item in titled {
        let have = title_terms(&item.title);
        let shared: Vec<String> = wanted.iter().filter(|w| have.contains(w)).cloned().collect();
        if best.as_ref().is_none_or(|(_, s)| shared.len() > s.len()) {
            best = Some((item, shared));
        }
    }
    let (item, shared) = best.expect("at least one titled record");
    let score = pct(shared.len() as f32, wanted.len());
    let status = match score {
        70..=100 => "match",
        30..=69 => "partial",
        _ => "does_not_match",
    };
    FitComponent {
        key: key.into(),
        label: label.into(),
        weight,
        score: Some(score),
        status: status.into(),
        detail: if shared.is_empty() {
            format!("None of your saved titles share words with \"{}\".", job.title)
        } else {
            format!(
                "Closest saved title: \"{}\" ({} of {} title words: {}).",
                item.title,
                shared.len(),
                wanted.len(),
                shared.join(", ")
            )
        },
        evidence: if shared.is_empty() { Vec::new() } else { vec![item.evidence()] },
        items: Vec::new(),
    }
}

fn responsibilities_component(jd: &JdAnalysis, items: &[Item]) -> FitComponent {
    let (key, label, weight) = ("responsibilities", "Responsibilities", W_RESPONSIBILITIES);
    let list: Vec<&String> = jd.responsibilities.iter().take(12).collect();
    if list.is_empty() {
        return not_assessed(key, label, weight, "No responsibilities could be extracted from the posting.");
    }
    let work: Vec<(&Item, Vec<String>)> = items
        .iter()
        .filter(|i| i.is_work())
        .map(|i| (i, significant_terms(&i.text)))
        .collect();
    if work.is_empty() {
        let mut c = not_assessed(key, label, weight, "No saved work experience or projects to compare with.");
        c.status = "not_evidenced".into();
        return c;
    }

    let mut credits = 0.0f32;
    let mut out_items = Vec::new();
    let mut evidence = Vec::new();
    for resp in list {
        let terms = significant_terms(resp);
        let resp_skills = skills::detect(resp, &[]);
        let mut best: Option<(&Item, Vec<String>, usize)> = None;
        for (item, item_terms) in &work {
            let mut shared: Vec<String> = terms.iter().filter(|t| item_terms.contains(t)).cloned().collect();
            let mut points = shared.len();
            for s in &resp_skills {
                if skills::mentions(&item.text, &item.lower, s) {
                    points += 2;
                    if !shared.iter().any(|x| x.eq_ignore_ascii_case(s)) {
                        shared.push(s.clone());
                    }
                }
            }
            if best.as_ref().is_none_or(|(_, _, p)| points > *p) {
                best = Some((*item, shared, points));
            }
        }
        let (item, shared, points) = best.expect("work is not empty");
        let (status, credit) = match points {
            p if p >= 3 => ("match", 1.0),
            p if p >= 1 => ("partial", 0.5),
            _ => ("not_evidenced", 0.0),
        };
        credits += credit;
        let item_evidence = if points > 0 { vec![item.evidence()] } else { Vec::new() };
        for e in &item_evidence {
            push_evidence(&mut evidence, e.clone());
        }
        out_items.push(FitItem {
            text: truncate(resp, 200),
            status: status.into(),
            matched_terms: shared.into_iter().take(6).collect(),
            evidence: item_evidence,
        });
    }
    let total = out_items.len();
    let score = pct(credits, total);
    let matched = out_items.iter().filter(|i| i.status == "match").count();
    let partial = out_items.iter().filter(|i| i.status == "partial").count();
    evidence.truncate(8);
    FitComponent {
        key: key.into(),
        label: label.into(),
        weight,
        score: Some(score),
        status: coverage_status(score).into(),
        detail: format!(
            "{matched} of {total} responsibilities closely resemble your saved work, {partial} partially (word overlap with your experience and project records)."
        ),
        evidence,
        items: out_items,
    }
}

fn domain_component(jd: &JdAnalysis, items: &[Item]) -> FitComponent {
    let (key, label, weight) = ("domain", "Domain / industry", W_DOMAIN);
    if jd.domains.is_empty() {
        return not_assessed(key, label, weight, "The posting does not identify an industry or domain.");
    }
    let mut credits = 0.0f32;
    let mut out_items = Vec::new();
    let mut evidence = Vec::new();
    for domain in &jd.domains {
        let phrases: Vec<String> = match domain_phrases(domain) {
            [] => vec![domain.to_lowercase()],
            list => list.iter().map(|p| p.to_string()).collect(),
        };
        let hits: Vec<&Item> = items
            .iter()
            .filter(|i| i.kind != "skill" && phrases.iter().any(|p| contains_term(&i.lower, p)))
            .collect();
        let work_hit = hits.iter().any(|i| i.is_work());
        let (status, credit) = if work_hit {
            ("match", 1.0)
        } else if !hits.is_empty() {
            ("partial", 0.5)
        } else {
            ("not_evidenced", 0.0)
        };
        credits += credit;
        let refs: Vec<EvidenceRef> = hits.iter().take(3).map(|i| i.evidence()).collect();
        for e in &refs {
            push_evidence(&mut evidence, e.clone());
        }
        out_items.push(FitItem { text: domain.clone(), status: status.into(), matched_terms: Vec::new(), evidence: refs });
    }
    let score = pct(credits, out_items.len());
    FitComponent {
        key: key.into(),
        label: label.into(),
        weight,
        score: Some(score),
        status: coverage_status(score).into(),
        detail: format!(
            "Domain(s) in the posting: {}. Evidence is a saved record mentioning the same industry wording.",
            jd.domains.join(", ")
        ),
        evidence,
        items: out_items,
    }
}

fn seniority_component(jd: &JdAnalysis, candidate_level: Option<&str>) -> FitComponent {
    let (key, label, weight) = ("seniority", "Seniority", W_SENIORITY);
    let role = seniority_rank(&jd.seniority);
    let have = candidate_level.and_then(seniority_rank);
    let (Some(role), Some(have)) = (role, have) else {
        return not_assessed(
            key,
            label,
            weight,
            if jd.seniority == "not_specified" {
                "The posting's seniority is not specified.".to_string()
            } else {
                "Your most recent title does not indicate a seniority level.".to_string()
            },
        );
    };
    let gap = role - have;
    let (score, status, detail) = match gap {
        g if g <= -2 => (70, "partial", "The role may be below your current level; check scope and pay."),
        g if g <= 0 => (100, "match", "The role's level matches or is just below your most recent level."),
        1 => (60, "partial", "The role is one level above your most recent title."),
        _ => (20, "does_not_match", "The role is well above your most recent level."),
    };
    FitComponent {
        key: key.into(),
        label: label.into(),
        weight,
        score: Some(score),
        status: status.into(),
        detail: format!(
            "{detail} (role: {}, your latest title reads as {}).",
            jd.seniority,
            candidate_level.unwrap_or("unknown")
        ),
        evidence: Vec::new(),
        items: Vec::new(),
    }
}

/// Weighted average of assessed components: (score, assessed weight).
pub fn combine(components: &[FitComponent]) -> (Option<u8>, u32) {
    let assessed: Vec<&FitComponent> = components.iter().filter(|c| c.score.is_some()).collect();
    let weight: u32 = assessed.iter().map(|c| c.weight).sum();
    if weight == 0 {
        return (None, 0);
    }
    let total: u32 = assessed.iter().map(|c| c.weight * u32::from(c.score.unwrap_or(0))).sum();
    (Some(((total as f32 / weight as f32).round() as u32).min(100) as u8), weight)
}

pub fn confidence(assessed_weight: u32) -> &'static str {
    match assessed_weight {
        70..=100 => "high",
        40..=69 => "medium",
        _ => "low",
    }
}

// ---------------------------------------------------------------------------
// Fit analysis
// ---------------------------------------------------------------------------

/// Deterministic Job Fit analysis. `learning` = skill names marked
/// learning/interested in search profiles.
pub fn analyze_fit(job: &Job, jd: &JdAnalysis, candidate: &CandidateData, learning: &[String]) -> FitAnalysis {
    let mut fit = FitAnalysis {
        candidate_years: candidate.total_years(),
        method: FIT_METHOD.into(),
        disclaimer: DISCLAIMER.into(),
        ..Default::default()
    };

    if candidate.profile.is_none() || candidate.is_empty() {
        fit.label = "insufficient_profile".into();
        fit.confidence = "low".into();
        fit.summary = "Add your skills, work experience and projects under My Profile to get a Job Fit Score.".into();
        fit.questions = jd_questions(jd, &[]);
        return fit;
    }

    let items = index_candidate(candidate);

    // Candidate skill universe (for transferable/related skills only).
    let mut candidate_skills: Vec<String> = candidate.skills.iter().map(|s| skills::canonical(&s.name)).collect();
    let all_text = items.iter().map(|i| i.text.as_str()).collect::<Vec<_>>().join("\n");
    for s in skills::detect(&all_text, &[]) {
        if !candidate_skills.iter().any(|c| c.eq_ignore_ascii_case(&s)) {
            candidate_skills.push(s);
        }
    }

    // Requirements. Fall back to technologies when the posting has no
    // separated requirement list.
    let mut required = jd.required_skills.clone();
    if required.is_empty() && jd.preferred_skills.is_empty() {
        required = jd.technologies.clone();
    }
    let preferred = jd.preferred_skills.clone();

    for skill in &required {
        fit.skills.push(assess_skill(skill, "required", candidate, &items, learning, &candidate_skills));
    }
    for skill in &preferred {
        fit.skills.push(assess_skill(skill, "preferred", candidate, &items, learning, &candidate_skills));
    }

    let req: Vec<&SkillAssessment> = fit.skills.iter().filter(|s| s.importance == "required").collect();
    let pref: Vec<&SkillAssessment> = fit.skills.iter().filter(|s| s.importance == "preferred").collect();

    let candidate_level = candidate.latest_title().map(|t| detect_seniority(t, fit.candidate_years));
    fit.candidate_seniority = candidate_level.clone();

    let components = vec![
        skills_component("required_skills", "Required skills", W_REQUIRED, &req),
        skills_component("preferred_skills", "Preferred skills", W_PREFERRED, &pref),
        experience_component(jd, candidate),
        title_component(job, &items),
        responsibilities_component(jd, &items),
        domain_component(jd, &items),
        seniority_component(jd, candidate_level.as_deref()),
    ];
    let (score, assessed_weight) = combine(&components);
    fit.components = components;
    fit.assessed_weight = assessed_weight;
    fit.confidence = confidence(assessed_weight).into();

    // --- Backward-compatible lists ------------------------------------------
    for s in &fit.skills {
        let as_match = SkillMatch {
            skill: s.skill.clone(),
            importance: s.importance.clone(),
            note: s.note.clone(),
            evidence: s.evidence.clone(),
        };
        match s.status.as_str() {
            "demonstrated" => fit.strong_matches.push(as_match),
            "partial" => fit.partial_matches.push(as_match),
            _ => fit.missing_skills.push(SkillGap {
                skill: s.skill.clone(),
                importance: s.importance.clone(),
                note: s.note.clone(),
                transferable_from: s.related.clone(),
            }),
        }
    }
    fit.relevant_experience = relevant_records(job, jd, &items, &required, &preferred);

    // --- Reasoning -------------------------------------------------------------
    for c in &fit.components {
        fit.reasoning.push(match c.score {
            Some(s) => format!("{} — {s}/100 (weight {}%): {}", c.label, c.weight, c.detail),
            None => format!("{} — not assessed (weight {}% excluded): {}", c.label, c.weight, c.detail),
        });
    }

    // --- Weaknesses / gaps ------------------------------------------------------
    for s in fit.skills.iter().filter(|s| s.importance == "required").take(8) {
        match s.status.as_str() {
            "not_evidenced" => fit.weaknesses.push(format!("No saved evidence of {} (required).", s.skill)),
            "learning" => fit.weaknesses.push(format!("{} (required) is only listed as learning.", s.skill)),
            _ => {}
        }
    }
    for c in fit.components.iter().filter(|c| c.status == "does_not_match") {
        fit.weaknesses.push(format!("{}: {}", c.label, c.detail));
    }
    let needs_degree = jd.qualifications.iter().any(|q| {
        let l = q.to_lowercase();
        (l.contains("degree") || l.contains("bachelor") || l.contains("master"))
            && !l.contains("or equivalent")
            && !l.contains("preferred")
    });
    if needs_degree && candidate.education.is_empty() {
        fit.weaknesses.push("The posting lists a degree requirement and no education is saved in your profile (not evidenced).".into());
    }

    let missing_required: Vec<&str> = fit
        .skills
        .iter()
        .filter(|s| s.importance == "required" && (s.status == "not_evidenced" || s.status == "learning"))
        .map(|s| s.skill.as_str())
        .collect();
    fit.questions = jd_questions(jd, &missing_required);

    // --- Score and summary --------------------------------------------------------
    match score {
        Some(score) => {
            fit.score = Some(score);
            fit.label = label_for_score(score).into();
            let strengths: Vec<&str> = fit
                .skills
                .iter()
                .filter(|s| s.importance == "required" && s.status == "demonstrated")
                .take(4)
                .map(|s| s.skill.as_str())
                .collect();
            fit.summary = format!(
                "{} ({score}/100, {} confidence — {assessed_weight}% of the scoring weight could be assessed). {}{}",
                label_text(&fit.label),
                fit.confidence,
                if strengths.is_empty() {
                    "Few required skills are demonstrated in your saved work.".to_string()
                } else {
                    format!("Demonstrated: {}.", strengths.join(", "))
                },
                if missing_required.is_empty() {
                    String::new()
                } else {
                    format!(
                        " Not evidenced: {}.",
                        missing_required.iter().take(4).cloned().collect::<Vec<_>>().join(", ")
                    )
                }
            );
        }
        None => {
            fit.label = "insufficient_profile".into();
            fit.summary = "Not enough information in the posting or your profile to compute a Job Fit Score.".into();
        }
    }
    explain(&mut fit, job, jd);
    fit
}

/// Matching v3 explanations, computed from the finished assessment:
/// evidence classes, required-skill evidence coverage and the posting's
/// unresolved dimensions. Separate from the score on purpose.
fn explain(fit: &mut FitAnalysis, job: &Job, jd: &JdAnalysis) {
    for s in &mut fit.skills {
        s.evidence_class = super::analysis::evidence_class(&s.status, &s.related).to_string();
    }
    let required: Vec<_> = fit.skills.iter().filter(|s| s.importance == "required").collect();
    fit.evidence_coverage = (!required.is_empty())
        .then(|| required.iter().filter(|s| s.evidence_class == "strong").count() as f32 / required.len() as f32);
    fit.uncertainty = crate::ai::policy::jd_uncertainty(&crate::ai::policy::JdFacts {
        description: &job.description,
        required: jd.required_skills.len(),
        preferred: jd.preferred_skills.len(),
        responsibilities: jd.responsibilities.len(),
        seniority_known: jd.seniority != "not_specified",
        min_years: jd.experience.min_years,
        ambiguities: jd.ambiguities.len(),
    })
    .into_iter()
    .map(|d| format!("{}: {}", d.key, d.reason))
    .collect();
}

/// Saved experience/projects most related to the role.
fn relevant_records(job: &Job, jd: &JdAnalysis, items: &[Item], required: &[String], preferred: &[String]) -> Vec<RelevantItem> {
    let mut jd_terms = required.to_vec();
    for s in preferred.iter().chain(jd.technologies.iter()) {
        if !jd_terms.iter().any(|x| x.eq_ignore_ascii_case(s)) {
            jd_terms.push(s.clone());
        }
    }
    let job_title_terms = title_terms(&job.title);
    let mut relevant: Vec<(usize, RelevantItem)> = Vec::new();
    for item in items.iter().filter(|i| i.is_work()) {
        let matched: Vec<String> = jd_terms
            .iter()
            .filter(|s| {
                skills::mentions(&item.text, &item.lower, s)
                    || item.tech.iter().any(|t| skills::canonical(t).eq_ignore_ascii_case(s))
            })
            .cloned()
            .collect();
        let overlap = title_terms(&item.title).into_iter().filter(|t| job_title_terms.contains(t)).count();
        let score = matched.len() * 2 + overlap * 3;
        if score == 0 {
            continue;
        }
        let mut why = Vec::new();
        if overlap > 0 && item.kind == "experience" {
            why.push("similar role title".to_string());
        }
        if !matched.is_empty() {
            why.push(format!(
                "uses {} of the role's skills ({})",
                matched.len(),
                matched.iter().take(5).cloned().collect::<Vec<_>>().join(", ")
            ));
        }
        relevant.push((
            score,
            RelevantItem {
                kind: item.kind.into(),
                id: item.id.clone(),
                label: item.label.clone(),
                why: capitalize(&why.join("; ")),
                matched_terms: matched,
            },
        ));
    }
    relevant.sort_by_key(|a| std::cmp::Reverse(a.0));
    relevant.into_iter().take(5).map(|(_, r)| r).collect()
}

/// Questions to investigate with the recruiter / hiring manager.
pub fn jd_questions(jd: &JdAnalysis, missing_required: &[&str]) -> Vec<String> {
    let mut q = Vec::new();
    for skill in missing_required.iter().take(3) {
        q.push(format!(
            "How central is {skill} to the day-to-day work, and is ramp-up time acceptable?"
        ));
    }
    if jd.salary.is_none() {
        q.push("What is the compensation range for this role?".into());
    }
    if jd.work_arrangement == "unknown" {
        q.push("Is the role remote, hybrid or on-site, and which locations are eligible?".into());
    }
    if let Some(min) = jd.experience.min_years {
        q.push(format!(
            "Is the {min}+ years requirement firm, or can strong evidence in the core stack compensate?"
        ));
    }
    let concerns = jd.concerns.join(" ").to_lowercase();
    if concerns.contains("on-call") {
        q.push("What does the on-call rotation look like (frequency, compensation, incident volume)?".into());
    }
    if concerns.contains("sponsorship") {
        q.push("Confirm visa / work authorization requirements before investing time.".into());
    }
    if concerns.contains("relocation") {
        q.push("Is relocation required, and is relocation support provided?".into());
    }
    if concerns.contains("travel") {
        q.push("How much travel is expected and where?".into());
    }
    if jd.required_skills.len() > 15 {
        q.push("Which of the listed skills are truly must-haves for the first six months?".into());
    }
    q.push("What would success look like in the first 90 days?".into());
    q.push("How large is the team, and who would this role report to?".into());
    q.truncate(9);
    q
}

pub fn short(text: &str) -> String {
    truncate(text, 160)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::analysis::analyze_jd;

    fn job(title: &str, description: &str) -> Job {
        Job {
            id: Uuid::new_v4(),
            company: "Acme".into(),
            title: title.into(),
            location: None,
            work_arrangement: "unknown".into(),
            employment_type: None,
            salary_text: None,
            salary_min: None,
            salary_max: None,
            salary_currency: None,
            source: "manual".into(),
            source_job_id: None,
            job_url: None,
            description: description.into(),
            status: "new".into(),
            decision_notes: None,
            notes: None,
            posted_at: None,
            reviewed_at: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }

    fn candidate() -> CandidateData {
        CandidateData {
            profile: Some(ProfileLite {
                id: Uuid::from_u128(9),
                full_name: "Test".into(),
                headline: Some("Backend Engineer".into()),
                professional_summary: None,
                location: None,
            }),
            skills: vec![
                SkillRow { id: Uuid::from_u128(1), name: "Rust".into(), category: None, proficiency: Some("advanced".into()), years: Some(3.0) },
                SkillRow { id: Uuid::from_u128(2), name: "Docker".into(), category: None, proficiency: Some("intermediate".into()), years: None },
                SkillRow { id: Uuid::from_u128(3), name: "Kubernetes".into(), category: None, proficiency: Some("beginner".into()), years: None },
                SkillRow { id: Uuid::from_u128(4), name: "Go".into(), category: None, proficiency: None, years: None },
            ],
            experiences: vec![ExperienceRow {
                id: Uuid::from_u128(5),
                company_name: "PayCo".into(),
                job_title: "Senior Backend Engineer".into(),
                start_date: NaiveDate::from_ymd_opt(2018, 1, 1),
                end_date: NaiveDate::from_ymd_opt(2024, 1, 1),
                is_current: false,
                description: Some("Designed payment APIs in Rust on PostgreSQL for a fintech platform.".into()),
                achievements: vec!["Built a payment reconciliation service".into()],
            }],
            ..Default::default()
        }
    }

    const JD: &str = "About us\nWe are a fintech company building payments infrastructure.\n\nWhat you'll do:\n- Design payment APIs and services\n- Operate services on Kubernetes\n\nRequirements:\n- 5+ years of professional experience\n- Strong experience with Rust and PostgreSQL\n- Experience with Docker and Kubernetes\n- Experience with Kafka\n\nNice to have:\n- Go";

    #[test]
    fn evidence_classes_coverage_and_learning_never_strong() {
        let fit = analyzed(&["Kubernetes".to_string()]);
        assert!(!fit.skills.is_empty());
        for s in &fit.skills {
            assert!(["strong", "partial", "transferable", "learning", "missing", "unverified"].contains(&s.evidence_class.as_str()), "{}", s.skill);
            if s.status == "learning" {
                assert_eq!(s.evidence_class, "learning");
                assert_eq!(s.credit, 0.0, "learning is never credited");
            }
            if s.evidence_class == "strong" {
                assert!(!s.evidence.is_empty(), "strong evidence is traceable to a record");
            }
            if s.evidence_class == "transferable" {
                assert_eq!(s.credit, 0.0, "transferable never counts as a match");
            }
        }
        if let Some(c) = fit.evidence_coverage {
            assert!((0.0..=1.0).contains(&c));
        }
    }

    fn analyzed(learning: &[String]) -> FitAnalysis {
        let j = job("Senior Backend Engineer", JD);
        let jd = analyze_jd(&j, &[]);
        analyze_fit(&j, &jd, &candidate(), learning)
    }

    fn skill<'a>(fit: &'a FitAnalysis, name: &str) -> &'a SkillAssessment {
        fit.skills.iter().find(|s| s.skill == name).unwrap_or_else(|| panic!("{name} assessed"))
    }

    #[test]
    fn skill_statuses_follow_evidence() {
        let fit = analyzed(&[]);
        assert_eq!(skill(&fit, "Rust").status, "demonstrated");
        assert!(skill(&fit, "Rust").evidence.iter().any(|e| e.kind == "experience"));
        assert_eq!(skill(&fit, "PostgreSQL").status, "demonstrated");
        assert_eq!(skill(&fit, "Docker").status, "partial");
        assert_eq!(skill(&fit, "Kubernetes").status, "learning");
        assert_eq!(skill(&fit, "Kafka").status, "not_evidenced");
        assert!(skill(&fit, "Kafka").evidence.is_empty());
        // Every positive match cites a saved record id.
        for s in fit.skills.iter().filter(|s| s.credit > 0.0) {
            assert!(!s.evidence.is_empty() && s.evidence.iter().all(|e| e.id.is_some()), "{}", s.skill);
        }
    }

    #[test]
    fn learning_marks_do_not_count_as_demonstrated() {
        let fit = analyzed(&["go".to_string()]);
        let go = skill(&fit, "Go");
        assert_eq!(go.status, "learning");
        assert_eq!(go.credit, 0.0);
    }

    #[test]
    fn score_is_deterministic_and_transparent() {
        let a = analyzed(&[]);
        let b = analyzed(&[]);
        assert_eq!(a.score, b.score);
        assert_eq!(a.method, FIT_METHOD);
        assert!(a.disclaimer.contains("not an ATS"));
        assert_eq!(a.components.len(), 7);
        let total: u32 = a.components.iter().map(|c| c.weight).sum();
        assert_eq!(total, 100);
        let (score, weight) = combine(&a.components);
        assert_eq!(score, a.score);
        assert_eq!(weight, a.assessed_weight);
        // Experience: about 6 years of dated history vs 5+ requested.
        let exp = a.components.iter().find(|c| c.key == "experience").unwrap();
        assert_eq!(exp.score, Some(100));
        // Domain: fintech wording in the posting and in the experience record.
        let domain = a.components.iter().find(|c| c.key == "domain").unwrap();
        assert_eq!(domain.status, "match");
    }

    #[test]
    fn missing_dates_are_not_evidenced_not_a_mismatch() {
        let mut c = candidate();
        c.experiences[0].start_date = None;
        let j = job("Backend Engineer", JD);
        let jd = analyze_jd(&j, &[]);
        let fit = analyze_fit(&j, &jd, &c, &[]);
        let exp = fit.components.iter().find(|c| c.key == "experience").unwrap();
        assert_eq!(exp.score, None);
        assert_eq!(exp.status, "not_evidenced");
    }

    #[test]
    fn combine_renormalizes_assessed_weights() {
        let comps = vec![
            FitComponent { weight: 30, score: Some(100), ..Default::default() },
            FitComponent { weight: 10, score: Some(0), ..Default::default() },
            FitComponent { weight: 60, score: None, ..Default::default() },
        ];
        assert_eq!(combine(&comps), (Some(75), 40));
        assert_eq!(confidence(40), "medium");
        assert_eq!(combine(&[]), (None, 0));
    }

    #[test]
    fn empty_profile_gets_no_score() {
        let j = job("Engineer", JD);
        let jd = analyze_jd(&j, &[]);
        let fit = analyze_fit(&j, &jd, &CandidateData::default(), &[]);
        assert_eq!(fit.score, None);
        assert_eq!(fit.label, "insufficient_profile");
    }
}
