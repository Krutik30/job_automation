//! Tailored resume generation and per-section regeneration.
//!
//! Structure and facts are assembled deterministically from saved records
//! ([`base_content`]): employers, titles, dates, education, certifications
//! and skills are copied, never generated. Ollama rewrites only wording
//! (headline, summary, experience and project bullets) and must cite record
//! ids; every statement then goes through [`Validator`]. If Ollama is not
//! configured or fails, the verified record text is kept.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use uuid::Uuid;

use super::{
    CertificationEntry, Claim, Coverage, EducationEntry, EvidenceLink, ExperienceEntry, InfoRequest,
    ProjectEntry, ResumeContent, ResumeHeader, SkillGroup, SkillItem,
    jd::{self, JdProfile, string_field, strings_field},
    profile::{ExperienceRecord, MasterProfile, ProjectRecord},
    split_sentences,
    story::{self, CareerStory, jd_brief, relevance},
    validate::{self, ProposedClaim, Scope, Validator},
};
use crate::composition::Plan;
use crate::jobs::{
    Job,
    matching::extract_json,
    ollama::{self, OllamaConfig, OllamaError},
    skills,
    sources::fnv1a64,
    text::truncate,
};

/// Bump when prompts change.
pub const RESUME_PROMPT_VERSION: &str = "resume-studio-v1";
/// Experiences rewritten by the AI (most relevant first); the rest keep
/// their saved wording.
const MAX_AI_EXPERIENCES: usize = 5;
const MAX_PROJECTS: usize = 3;
const MAX_SKILLS: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Section {
    Headline,
    Summary,
    Skills,
    Experience,
    Projects,
    Education,
    Certifications,
}

#[derive(Debug, Clone)]
pub struct Generated {
    pub jd: JdProfile,
    pub story: CareerStory,
    pub content: ResumeContent,
    pub coverage: Coverage,
    pub questions: Vec<InfoRequest>,
    pub warnings: Vec<String>,
    /// Model used for AI steps, if any succeeded.
    pub model: Option<String>,
}

// ---------------------------------------------------------------------------
// Deterministic assembly
// ---------------------------------------------------------------------------

fn link(kind: &str, id: Uuid, label: String, excerpt: Option<String>) -> EvidenceLink {
    EvidenceLink { kind: kind.into(), id: id.to_string(), label, excerpt }
}

fn header(profile: &MasterProfile) -> ResumeHeader {
    let Some(p) = &profile.profile else { return ResumeHeader::default() };
    ResumeHeader {
        name: p.full_name.clone(),
        email: p.email.clone(),
        phone: p.phone.clone(),
        location: p.location.clone(),
        links: [&p.linkedin_url, &p.github_url, &p.portfolio_url]
            .into_iter()
            .filter_map(|l| l.clone())
            .filter(|l| !l.trim().is_empty())
            .collect(),
    }
}

fn base_headline(profile: &MasterProfile) -> Claim {
    let saved = profile.profile.as_ref().and_then(|p| {
        p.headline
            .as_deref()
            .filter(|h| !h.trim().is_empty())
            .map(|h| (p.id, h))
    });
    if let Some((id, h)) = saved {
        return Claim::verified(h, link("profile", id, "Profile headline".into(), Some(h.to_string())));
    }
    if let Some(e) = profile.experiences.first() {
        return Claim::verified(
            &e.job_title,
            link("experience", e.id, format!("{} @ {}", e.job_title, e.company_name), None),
        );
    }
    let mut empty = Claim::verified("", link("profile", Uuid::nil(), "Profile".into(), None));
    empty.evidence.clear();
    empty.included = false;
    empty
}

fn base_summary(profile: &MasterProfile) -> Vec<Claim> {
    let Some(p) = &profile.profile else { return Vec::new() };
    split_sentences(p.professional_summary.as_deref().unwrap_or(""))
        .iter()
        .map(|s| Claim::verified(s, link("profile", p.id, "Professional summary".into(), Some(s.clone()))))
        .collect()
}

fn matches_term(name: &str, term: &str) -> bool {
    let name_lower = name.trim().to_lowercase();
    skills::canonical(name).eq_ignore_ascii_case(&skills::canonical(term))
        || skills::aliases_for(term).contains(&name_lower)
}

/// Skills from the skills table and project technologies, JD matches first,
/// grouped by saved category.
pub fn skill_groups(profile: &MasterProfile, jd: &JdProfile) -> Vec<SkillGroup> {
    let rank = |name: &str| -> u8 {
        if jd.required_skills.iter().any(|t| matches_term(name, t)) {
            0
        } else if jd.preferred_skills.iter().chain(jd.technologies.iter()).any(|t| matches_term(name, t)) {
            1
        } else {
            2
        }
    };
    let mut items: Vec<(u8, String, SkillItem)> = Vec::new();
    for s in &profile.skills {
        let r = rank(&s.name);
        let category = s.category.clone().filter(|c| !c.trim().is_empty()).unwrap_or_else(|| "Skills".into());
        items.push((
            r,
            category,
            SkillItem { name: s.name.clone(), source_kind: "skill".into(), source_id: s.id.to_string(), matches_jd: r < 2, included: true },
        ));
    }
    for p in &profile.projects {
        for t in &p.technologies {
            if t.trim().is_empty() || items.iter().any(|(_, _, i)| matches_term(&i.name, t)) {
                continue;
            }
            let r = rank(t);
            items.push((
                r,
                "Technologies".into(),
                SkillItem { name: t.trim().to_string(), source_kind: "project".into(), source_id: p.id.to_string(), matches_jd: r < 2, included: true },
            ));
        }
    }
    items.sort_by_key(|(r, _, _)| *r);
    let mut groups: Vec<SkillGroup> = Vec::new();
    for (i, (_, category, mut item)) in items.into_iter().enumerate() {
        item.included = i < MAX_SKILLS;
        match groups.iter_mut().find(|g| g.category.eq_ignore_ascii_case(&category)) {
            Some(g) => g.skills.push(item),
            None => groups.push(SkillGroup { category, skills: vec![item] }),
        }
    }
    groups
}

fn experience_entry(profile: &MasterProfile, e: &ExperienceRecord, jd: &JdProfile) -> ExperienceEntry {
    let index_text = profile.index().get(&e.id.to_string()).map(|r| r.text.clone()).unwrap_or_default();
    let label = format!("{} @ {}", e.job_title, e.company_name);
    ExperienceEntry {
        record_id: e.id,
        title: e.job_title.clone(),
        company: e.company_name.clone(),
        location: e.location.clone(),
        employment_type: e.employment_type.clone(),
        start_date: e.start_date,
        end_date: e.end_date,
        is_current: e.is_current,
        included: true,
        relevance: relevance(&index_text, &e.job_title, jd),
        bullets: MasterProfile::experience_lines(e)
            .iter()
            .map(|l| Claim::verified(l, link("experience", e.id, label.clone(), Some(l.clone()))))
            .collect(),
    }
}

fn project_entry(p: &ProjectRecord, jd: &JdProfile, included: bool) -> ProjectEntry {
    let text = format!(
        "{} {} {} {}",
        p.name,
        p.technologies.join(" "),
        p.description.clone().unwrap_or_default(),
        p.outcomes.clone().unwrap_or_default()
    );
    let label = format!("Project: {}", p.name);
    ProjectEntry {
        record_id: p.id,
        name: p.name.clone(),
        role: p.role.clone(),
        technologies: p.technologies.clone(),
        url: p.project_url.clone().or_else(|| p.repository_url.clone()),
        included,
        relevance: relevance(&text, &p.name, jd),
        bullets: MasterProfile::project_lines(p)
            .iter()
            .map(|l| Claim::verified(l, link("project", p.id, label.clone(), Some(l.clone()))))
            .collect(),
    }
}

fn education_entries(profile: &MasterProfile) -> Vec<EducationEntry> {
    profile
        .education
        .iter()
        .map(|e| EducationEntry {
            record_id: e.id,
            institution: e.institution.clone(),
            degree: e.degree.clone(),
            field_of_study: e.field_of_study.clone(),
            start_date: e.start_date,
            end_date: e.end_date,
            grade: e.grade.clone(),
            included: true,
        })
        .collect()
}

fn certification_entries(profile: &MasterProfile) -> Vec<CertificationEntry> {
    profile
        .certifications
        .iter()
        .map(|c| CertificationEntry {
            record_id: c.id,
            name: c.name.clone(),
            issuer: c.issuing_organization.clone(),
            issue_date: c.issue_date,
            included: true,
        })
        .collect()
}

fn project_entries(profile: &MasterProfile, jd: &JdProfile, story: &CareerStory) -> Vec<ProjectEntry> {
    let mut ordered: Vec<&ProjectRecord> = Vec::new();
    for r in &story.relevant_projects {
        if let Some(p) = profile.projects.iter().find(|p| p.id.to_string() == r.id) {
            ordered.push(p);
        }
    }
    let mut rest: Vec<&ProjectRecord> = profile.projects.iter().filter(|p| !ordered.iter().any(|o| o.id == p.id)).collect();
    rest.sort_by_key(|p| std::cmp::Reverse(project_entry(p, jd, false).relevance));
    let story_count = ordered.len();
    ordered.extend(rest);
    ordered
        .into_iter()
        .enumerate()
        .map(|(i, p)| {
            let mut entry = project_entry(p, jd, false);
            entry.included =
                i < MAX_PROJECTS && (i < story_count || entry.relevance > 0 || (story_count == 0 && i < 2));
            entry
        })
        .collect()
}

/// Resume built only from saved records (all claims verified).
pub fn base_content(profile: &MasterProfile, jd: &JdProfile, story: &CareerStory) -> ResumeContent {
    ResumeContent {
        header: header(profile),
        headline: base_headline(profile),
        summary: base_summary(profile),
        skills: skill_groups(profile, jd),
        experience: profile.experiences.iter().map(|e| experience_entry(profile, e, jd)).collect(),
        projects: project_entries(profile, jd, story),
        education: education_entries(profile),
        certifications: certification_entries(profile),
        section_order: Vec::new(),
    }
}

// ---------------------------------------------------------------------------
// AI rewriting
// ---------------------------------------------------------------------------

const WRITING_RULES: &str = "Rules you must follow:\n\
1. Use ONLY facts stated in the provided records. Never invent employers, titles, dates, technologies, tools, projects, responsibilities, numbers, metrics, team sizes, user counts, revenue, certifications or achievements.\n\
2. Every bullet cites the record ids it is based on in evidence_ids, and the source line ids it rewrites (\"L1\", \"L2\", ...) in source_lines.\n\
3. Keep numbers exactly as written in the records. If a record has no metric, do not add one.\n\
4. Do not upgrade responsibility: never write led, owned, managed, architected, spearheaded, headed or mentored unless the record says so. Keep the candidate's real role.\n\
5. Start each bullet with a strong action verb (past tense; present tense only for the current role). One sentence, at most 30 words, no first person, no trailing period needed.\n\
6. Use the job's terminology only where the records truly support it. No keyword stuffing.\n\
7. If a bullet adds anything not stated in the records, set adds_new_information to true.";

fn bullet_items_schema() -> Value {
    json!({
        "type": "array",
        "items": {
            "type": "object",
            "properties": {
                "text": { "type": "string" },
                "source_lines": { "type": "array", "items": { "type": "string" } },
                "evidence_ids": { "type": "array", "items": { "type": "string" } },
                "adds_new_information": { "type": "boolean" }
            },
            "required": ["text", "source_lines", "evidence_ids", "adds_new_information"]
        }
    })
}

fn experience_schema() -> Value {
    json!({ "type": "object", "properties": { "bullets": bullet_items_schema() }, "required": ["bullets"] })
}

fn projects_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "projects": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": { "id": { "type": "string" }, "bullets": bullet_items_schema() },
                    "required": ["id", "bullets"]
                }
            }
        },
        "required": ["projects"]
    })
}

fn summary_schema() -> Value {
    let cited = json!({
        "type": "object",
        "properties": {
            "text": { "type": "string" },
            "evidence_ids": { "type": "array", "items": { "type": "string" } },
            "adds_new_information": { "type": "boolean" }
        },
        "required": ["text", "evidence_ids"]
    });
    json!({
        "type": "object",
        "properties": { "headline": cited.clone(), "summary": { "type": "array", "items": cited } },
        "required": ["headline", "summary"]
    })
}

fn numbered(lines: &[String]) -> String {
    lines
        .iter()
        .enumerate()
        .map(|(i, l)| format!("L{}: {}", i + 1, l))
        .collect::<Vec<_>>()
        .join("\n")
}

fn line_index(id: &str) -> Option<usize> {
    id.trim()
        .trim_start_matches(['L', 'l'])
        .parse::<usize>()
        .ok()
        .filter(|n| *n >= 1)
        .map(|n| n - 1)
}

fn other_records(profile: &MasterProfile) -> Value {
    json!({
        "skills": profile.skills.iter().map(|s| json!({ "id": s.id, "name": s.name })).collect::<Vec<_>>(),
        "evidence": profile.evidence.iter().take(15).map(|e| json!({
            "id": e.id, "title": e.title, "description": e.description.as_deref().map(|d| truncate(d, 250)),
        })).collect::<Vec<_>>(),
    })
}

/// Convert model bullets for one record into validated claims.
pub fn parse_bullets(
    items: Option<&Value>,
    validator: &Validator,
    record_id: &str,
    lines: &[String],
    max: usize,
) -> Vec<Claim> {
    let Some(items) = items.and_then(Value::as_array) else { return Vec::new() };
    items
        .iter()
        .filter_map(|b| {
            let text = string_field(b, "text");
            if text.is_empty() {
                return None;
            }
            let used: Vec<String> = strings_field(b, "source_lines", 10)
                .iter()
                .filter_map(|l| line_index(l).and_then(|i| lines.get(i)).cloned())
                .collect();
            let proposed = ProposedClaim {
                text: truncate(&text, 400),
                evidence_ids: strings_field(b, "evidence_ids", 10),
                flagged_new: b.get("adds_new_information").and_then(Value::as_bool).unwrap_or(false),
                original_text: (!used.is_empty()).then(|| used.join(" ")),
                origin: "ai".into(),
            };
            Some(validator.claim(proposed, &Scope::Bullet { record_id: record_id.to_string(), source_lines: used }))
        })
        .take(max)
        .collect()
}

fn system(task: &str) -> String {
    format!("You are an expert resume writer. {task} Return JSON only.\n{WRITING_RULES}")
}

async fn rewrite_experience(
    cfg: &OllamaConfig,
    jd: &JdProfile,
    profile: &MasterProfile,
    validator: &Validator<'_>,
    e: &ExperienceRecord,
    max: usize,
) -> Result<Vec<Claim>, OllamaError> {
    let lines = MasterProfile::experience_lines(e);
    if lines.is_empty() {
        return Ok(Vec::new());
    }
    let user = format!(
        "<target_job>\n{}\n</target_job>\n\n<experience id=\"{}\">\nTitle: {}\nCompany: {}\nDates: {}\nEmployment type: {}\nSource lines:\n{}\n</experience>\n\n<other_records>\n{}\n</other_records>\n\n\
Write at most {max} resume bullets for this experience, the most relevant to the target job first. \
Cite \"{}\" in evidence_ids for facts from this experience. Return JSON.",
        jd_brief(jd),
        e.id,
        e.job_title,
        e.company_name,
        super::date_range(e.start_date, e.end_date, e.is_current),
        e.employment_type.as_deref().unwrap_or("not specified"),
        numbered(&lines),
        other_records(profile),
        e.id
    );
    let task = "You rewrite the bullets of ONE work experience so they are relevant to a target job.";
    let content = ollama::chat_json(cfg, &system(task), &user, &experience_schema()).await?;
    let value = extract_json(&content).map_err(OllamaError::BadResponse)?;
    Ok(parse_bullets(value.get("bullets"), validator, &e.id.to_string(), &lines, max))
}

async fn rewrite_projects(
    cfg: &OllamaConfig,
    jd: &JdProfile,
    _profile: &MasterProfile,
    validator: &Validator<'_>,
    projects: &[&ProjectRecord],
) -> Result<Vec<(Uuid, Vec<Claim>)>, OllamaError> {
    let with_lines: Vec<(&ProjectRecord, Vec<String>)> = projects
        .iter()
        .map(|p| (*p, MasterProfile::project_lines(p)))
        .filter(|(_, l)| !l.is_empty())
        .collect();
    if with_lines.is_empty() {
        return Ok(Vec::new());
    }
    let blocks = with_lines
        .iter()
        .map(|(p, lines)| {
            format!(
                "<project id=\"{}\">\nName: {}\nRole: {}\nTechnologies: {}\nSource lines:\n{}\n</project>",
                p.id,
                p.name,
                p.role.as_deref().unwrap_or("not specified"),
                p.technologies.join(", "),
                numbered(lines)
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    let user = format!(
        "<target_job>\n{}\n</target_job>\n\n<projects>\n{blocks}\n</projects>\n\n\
Write 1-3 resume bullets per project (source line ids refer to that project's lines). Return JSON with one entry per project id.",
        jd_brief(jd)
    );
    let task = "You rewrite project descriptions as resume bullets relevant to a target job.";
    let content = ollama::chat_json(cfg, &system(task), &user, &projects_schema()).await?;
    let value = extract_json(&content).map_err(OllamaError::BadResponse)?;
    let mut out = Vec::new();
    if let Some(items) = value.get("projects").and_then(Value::as_array) {
        for item in items {
            let id = string_field(item, "id");
            let Some((p, lines)) = with_lines.iter().find(|(p, _)| p.id.to_string() == id) else {
                continue;
            };
            let claims = parse_bullets(item.get("bullets"), validator, &id, lines, 3);
            if !claims.is_empty() && !out.iter().any(|(pid, _): &(Uuid, Vec<Claim>)| *pid == p.id) {
                out.push((p.id, claims));
            }
        }
    }
    Ok(out)
}

/// Parse headline + summary output into validated claims.
pub fn parse_summary(value: &Value, validator: &Validator, original_summary: Option<&str>) -> (Option<Claim>, Vec<Claim>) {
    let proposed = |v: &Value, max: usize| ProposedClaim {
        text: truncate(&string_field(v, "text"), max),
        evidence_ids: strings_field(v, "evidence_ids", 10),
        flagged_new: v.get("adds_new_information").and_then(Value::as_bool).unwrap_or(false),
        original_text: None,
        origin: "ai".into(),
    };
    let headline = value
        .get("headline")
        .filter(|h| !string_field(h, "text").is_empty())
        .map(|h| validator.claim(proposed(h, 140), &Scope::Headline));
    let summary = value
        .get("summary")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter(|s| !string_field(s, "text").is_empty())
                .take(5)
                .map(|s| {
                    let mut c = validator.claim(proposed(s, 400), &Scope::Summary);
                    c.original_text = original_summary.map(str::to_string);
                    c
                })
                .collect()
        })
        .unwrap_or_default();
    (headline, summary)
}

async fn write_summary(
    cfg: &OllamaConfig,
    jd: &JdProfile,
    story: &CareerStory,
    profile: &MasterProfile,
    validator: &Validator<'_>,
) -> Result<(Option<Claim>, Vec<Claim>), OllamaError> {
    let records = json!({
        "profile": profile.profile.as_ref().map(|p| json!({
            "id": p.id, "headline": p.headline, "summary": p.professional_summary.as_deref().map(|s| truncate(s, 600)),
        })),
        "total_years_experience": profile.total_years(),
        "experiences": profile.experiences.iter().take(8).map(|e| json!({
            "id": e.id, "title": e.job_title, "company": e.company_name,
            "highlights": MasterProfile::experience_lines(e).into_iter().take(4).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "projects": profile.projects.iter().take(6).map(|p| json!({ "id": p.id, "name": p.name, "technologies": p.technologies })).collect::<Vec<_>>(),
        "skills": profile.skills.iter().take(40).map(|s| json!({ "id": s.id, "name": s.name })).collect::<Vec<_>>(),
        "certifications": profile.certifications.iter().map(|c| json!({ "id": c.id, "name": c.name })).collect::<Vec<_>>(),
    });
    let user = format!(
        "<target_job>\n{}\n</target_job>\n\n<career_story>\nPositioning: {}\nNarrative: {}\nSpecialization: {}\n</career_story>\n\n<candidate_records>\n{}\n</candidate_records>\n\n\
Write a professional headline (max 12 words, the positioning plus 2-4 core skills the records support) and a professional summary of 3-4 sentences (max 80 words total) that tells the candidate's career story for this role. \
Each item cites the record ids it relies on. Do not state more years of experience than total_years_experience. Return JSON.",
        jd_brief(jd),
        story.positioning,
        story.narrative,
        story.specialization,
        records
    );
    let task = "You write the headline and professional summary of a tailored resume.";
    let content = ollama::chat_json(cfg, &system(task), &user, &summary_schema()).await?;
    let value = extract_json(&content).map_err(OllamaError::BadResponse)?;
    let original = profile.profile.as_ref().and_then(|p| p.professional_summary.as_deref());
    Ok(parse_summary(&value, validator, original))
}

// ---------------------------------------------------------------------------
// Applying AI results
// ---------------------------------------------------------------------------

fn apply_bullets(entry_bullets: &mut Vec<Claim>, ai: Vec<Claim>, label: &str, warnings: &mut Vec<String>) {
    if ai.is_empty() {
        return;
    }
    let usable = ai.iter().any(|c| c.included);
    if usable {
        // Unusable suggestions stay visible (excluded) for review.
        *entry_bullets = ai;
    } else {
        warnings.push(format!(
            "AI bullets for {label} could not be verified against your records; your saved wording was kept."
        ));
        let originals = std::mem::take(entry_bullets);
        *entry_bullets = originals.into_iter().chain(ai).collect();
    }
}

fn apply_headline(content: &mut ResumeContent, headline: Option<Claim>, warnings: &mut Vec<String>) {
    match headline {
        Some(mut h) if h.is_exportable() || h.status == super::ClaimStatus::NeedsConfirmation => {
            h.original_text = Some(content.headline.text.clone()).filter(|t| !t.is_empty());
            content.headline = h;
        }
        Some(h) => warnings.push(format!(
            "Suggested headline \"{}\" was rejected: {}",
            h.text,
            h.issues.join(" ")
        )),
        None => {}
    }
}

fn apply_summary(content: &mut ResumeContent, summary: Vec<Claim>, warnings: &mut Vec<String>) {
    if summary.iter().any(|c| c.included) {
        content.summary = summary;
    } else if !summary.is_empty() {
        warnings.push("The suggested summary could not be verified against your records; your saved summary was kept.".into());
    }
}

struct AiState<'a> {
    cfg: &'a OllamaConfig,
    available: bool,
    used: bool,
}

impl AiState<'_> {
    /// Record a failure; stop calling Ollama when it is unreachable or too
    /// slow (a timeout would otherwise repeat for every remaining step and
    /// multiply the total generation time).
    fn failed(&mut self, step: &str, error: &OllamaError, warnings: &mut Vec<String>) {
        warnings.push(format!("{step}: AI step failed, saved wording kept ({error})."));
        if error.is_transient() || matches!(error, OllamaError::Timeout(_)) {
            self.available = false;
        }
    }
}

fn experience_targets(story: &CareerStory, content: &ResumeContent) -> Vec<(usize, Uuid)> {
    let mut order: Vec<Uuid> = story
        .strongest_experiences
        .iter()
        .filter_map(|r| Uuid::parse_str(&r.id).ok())
        .collect();
    let mut by_relevance: Vec<&ExperienceEntry> = content.experience.iter().collect();
    by_relevance.sort_by_key(|e| std::cmp::Reverse(e.relevance));
    for e in by_relevance {
        if !order.contains(&e.record_id) {
            order.push(e.record_id);
        }
    }
    order
        .into_iter()
        .filter(|id| content.experience.iter().any(|e| e.record_id == *id && e.included))
        .take(MAX_AI_EXPERIENCES)
        .enumerate()
        .collect()
}

/// Read-only inputs shared by the tailoring steps.
#[derive(Clone, Copy)]
struct Inputs<'a> {
    jd: &'a JdProfile,
    story: &'a CareerStory,
    /// The profile the resume is built from (the composed profile when a
    /// job-specific selection is used).
    profile: &'a MasterProfile,
    /// Job-specific selection, if any.
    plan: Option<&'a Plan>,
}

impl Inputs<'_> {
    /// AI rewording allowed by the selection settings.
    fn ai_tailoring(&self) -> bool {
        self.plan.is_none_or(|p| p.composition.settings.ai_tailoring)
    }

    /// Records whose bullets use approved wordings: never reworded by the AI.
    fn curated(&self) -> HashSet<Uuid> {
        self.plan.map(|p| p.variants.iter().map(|v| v.record_id).collect()).unwrap_or_default()
    }
}

/// With a selection, every selected line stays in the resume: lines the AI
/// did not use are kept with their saved wording.
fn keep_uncited(bullets: &mut Vec<Claim>, lines: &[String], kind: &str, id: Uuid, label: &str) {
    for l in lines {
        let cited = bullets.iter().any(|b| {
            b.included && (b.text.trim() == l.trim() || b.original_text.as_deref().is_some_and(|o| o.contains(l.as_str())))
        });
        if !cited {
            bullets.push(Claim::verified(l, link(kind, id, label.to_string(), Some(l.clone()))));
        }
    }
}

async fn tailor_experiences(
    ai: &mut AiState<'_>,
    inputs: Inputs<'_>,
    content: &mut ResumeContent,
    only: Option<Uuid>,
    warnings: &mut Vec<String>,
    progress: &(dyn Fn(&str) + Send + Sync),
) {
    let Inputs { jd, story, profile, plan } = inputs;
    if !inputs.ai_tailoring() {
        return;
    }
    let curated = inputs.curated();
    let validator = Validator::new(profile);
    let targets: Vec<(usize, Uuid)> = match only {
        Some(id) => vec![(0, id)],
        None => experience_targets(story, content),
    }
    .into_iter()
    .filter(|(_, id)| !curated.contains(id))
    .collect();
    let total = targets.len();
    for (n, (rank, id)) in targets.into_iter().enumerate() {
        if !ai.available {
            break;
        }
        let Some(record) = profile.experience(id) else {
            warnings.push("An experience in this resume no longer exists in your profile.".into());
            continue;
        };
        let label = format!("{} @ {}", record.job_title, record.company_name);
        progress(&format!("Tailoring experience {}/{}: {label}", n + 1, total));
        let lines = MasterProfile::experience_lines(record);
        // With a selection, the user chose the lines: one bullet per line at most.
        let max = match plan {
            Some(_) => lines.len().max(1),
            None if rank < 2 => 5,
            None => 3,
        };
        match rewrite_experience(ai.cfg, jd, profile, &validator, record, max).await {
            Ok(claims) => {
                ai.used = true;
                if let Some(entry) = content.experience.iter_mut().find(|e| e.record_id == id) {
                    apply_bullets(&mut entry.bullets, claims, &label, warnings);
                    if plan.is_some() {
                        keep_uncited(&mut entry.bullets, &lines, "experience", id, &label);
                    }
                }
            }
            Err(error) => ai.failed(&label, &error, warnings),
        }
    }
}

async fn tailor_projects(
    ai: &mut AiState<'_>,
    inputs: Inputs<'_>,
    content: &mut ResumeContent,
    only: Option<Uuid>,
    warnings: &mut Vec<String>,
) {
    if !ai.available || !inputs.ai_tailoring() {
        return;
    }
    let Inputs { jd, profile, plan, .. } = inputs;
    let curated = inputs.curated();
    let validator = Validator::new(profile);
    let selected: Vec<&ProjectRecord> = content
        .projects
        .iter()
        .filter(|p| only.map_or(p.included, |id| p.record_id == id))
        .filter(|p| !curated.contains(&p.record_id))
        .filter_map(|p| profile.project(p.record_id))
        .collect();
    if selected.is_empty() {
        return;
    }
    match rewrite_projects(ai.cfg, jd, profile, &validator, &selected).await {
        Ok(results) => {
            ai.used = true;
            for (id, claims) in results {
                if let Some(entry) = content.projects.iter_mut().find(|p| p.record_id == id) {
                    let label = format!("project {}", entry.name);
                    apply_bullets(&mut entry.bullets, claims, &label, warnings);
                    if plan.is_some()
                        && let Some(record) = profile.project(id)
                    {
                        let record_label = format!("Project: {}", record.name);
                        keep_uncited(&mut entry.bullets, &MasterProfile::project_lines(record), "project", id, &record_label);
                    }
                }
            }
        }
        Err(error) => ai.failed("Projects", &error, warnings),
    }
}

/// Questions for the user about requirements the profile cannot support.
pub fn build_questions(jd: &JdProfile, story: &CareerStory, profile: &MasterProfile) -> Vec<InfoRequest> {
    let mut out: Vec<InfoRequest> = story.missing_information.clone();
    let index = profile.index();
    for skill in &jd.required_skills {
        let supported = index.iter().any(|r| skills::mentions(&r.text, &r.lower, skill));
        let already = out
            .iter()
            .any(|q| q.requirement.as_deref().is_some_and(|r| r.eq_ignore_ascii_case(skill)));
        if !supported && !already {
            out.push(InfoRequest {
                id: format!("req-{}", fnv1a64(&[&skill.to_lowercase()])),
                question: format!("The job requires {skill}. Have you used {skill}? If so, where and what did you do with it?"),
                reason: "Required by the job but not found in your saved profile, so it was left out of the resume.".into(),
                requirement: Some(skill.clone()),
            });
        }
    }
    if let Some((min, have)) = jd.min_years.zip(profile.total_years()).filter(|(min, have)| have < min) {
        out.push(InfoRequest {
            id: "years".into(),
            question: format!(
                "The job asks for {min}+ years; your dated work history shows about {have}. Is any experience missing from your profile?"
            ),
            reason: "Only dated experience in your profile is counted.".into(),
            requirement: Some(format!("{min}+ years")),
        });
    }
    for e in &profile.experiences {
        if MasterProfile::experience_lines(e).is_empty() {
            out.push(InfoRequest {
                id: format!("details-{}", e.id),
                question: format!("What did you work on and achieve as {} at {}?", e.job_title, e.company_name),
                reason: "This experience has no description or achievements, so it has no bullets.".into(),
                requirement: None,
            });
        }
    }
    out.truncate(12);
    out
}

// ---------------------------------------------------------------------------
// Entry points
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Job-specific composition
// ---------------------------------------------------------------------------

/// Apply the selection to deterministic content: selection order, included
/// projects, skill limits, section order and approved wordings.
fn adjust_to_plan(content: &mut ResumeContent, plan: &Plan, validator: &Validator, warnings: &mut Vec<String>) {
    let settings = &plan.composition.settings;
    content.section_order = settings.section_order.clone();
    // Projects: exactly the selected ones, in the selected order.
    let order: Vec<Uuid> = plan.profile.projects.iter().map(|p| p.id).collect();
    content.projects.sort_by_key(|p| order.iter().position(|id| *id == p.record_id).unwrap_or(usize::MAX));
    for p in &mut content.projects {
        p.included = true;
    }
    // Skills: the selected skills; technologies of selected projects only
    // when the job asks for them; at most `max_skills` included.
    let mut included = 0usize;
    for item in content.skills.iter_mut().flat_map(|g| g.skills.iter_mut()) {
        let wanted = item.source_kind == "skill" || item.matches_jd;
        item.included = wanted && included < settings.max_skills as usize;
        if item.included {
            included += 1;
        }
    }
    apply_variants(content, plan, validator, warnings);
}

/// Replace the original line of each chosen contribution by its approved
/// wording. The wording is validated against the record like any bullet.
fn apply_variants(content: &mut ResumeContent, plan: &Plan, validator: &Validator, warnings: &mut Vec<String>) {
    for v in &plan.variants {
        let bullets = match content.experience.iter_mut().find(|e| e.record_id == v.record_id) {
            Some(e) => &mut e.bullets,
            None => match content.projects.iter_mut().find(|p| p.record_id == v.record_id) {
                Some(p) => &mut p.bullets,
                None => continue,
            },
        };
        let sentences = split_sentences(&v.original);
        let Some(first) = bullets.iter().position(|b| sentences.iter().any(|s| s.trim() == b.text.trim())) else {
            continue;
        };
        let mut claim = validator.claim(
            validate::ProposedClaim {
                text: v.text.clone(),
                evidence_ids: vec![v.record_id.to_string()],
                flagged_new: false,
                original_text: Some(v.original.clone()),
                origin: "variant".into(),
            },
            &Scope::Bullet { record_id: v.record_id.to_string(), source_lines: vec![v.original.clone()] },
        );
        claim.issues.insert(0, format!("Your approved \"{}\" wording from the Career Library.", v.angle));
        if !claim.is_exportable() {
            warnings.push(format!(
                "The approved \"{}\" wording \"{}\" did not pass the evidence check; review it in the editor.",
                v.angle,
                truncate(&v.text, 80)
            ));
        }
        bullets[first] = claim;
        // Other sentences of the same original line are covered by the wording.
        let mut i = 0;
        bullets.retain(|b| {
            let keep = i == first || !sentences.iter().any(|s| s.trim() == b.text.trim());
            i += 1;
            keep
        });
    }
}

// ---------------------------------------------------------------------------
// Entry points
// ---------------------------------------------------------------------------

/// Generate a tailored resume for `job` from the whole profile (no
/// job-specific selection). Kept for callers without a selection.
pub async fn generate(
    cfg: Option<&OllamaConfig>,
    job: &Job,
    profile: &MasterProfile,
    progress: &(dyn Fn(&str) + Send + Sync),
) -> Generated {
    generate_composed(cfg, job, profile, None, progress).await
}

/// Generate a tailored resume for `job`. With a `plan` (the job-specific
/// selection), only the selected records and lines are used, in the
/// selected order, with the chosen approved wordings; `master` (the whole
/// profile) is used only to tell what the records can support (questions,
/// coverage). Never fails: AI problems fall back to verified record text
/// and are reported in `warnings`.
pub async fn generate_composed(
    cfg: Option<&OllamaConfig>,
    job: &Job,
    master: &MasterProfile,
    plan: Option<&Plan>,
    progress: &(dyn Fn(&str) + Send + Sync),
) -> Generated {
    let mut warnings: Vec<String> = plan.map(|p| p.notes.clone()).unwrap_or_default();
    let profile = plan.map(|p| &p.profile).unwrap_or(master);
    let skill_names = master.skill_names();
    let mut ai = cfg.map(|cfg| AiState { cfg, available: true, used: false });

    progress("Analyzing the job description");
    let stored_jd = plan.and_then(|p| p.composition.jd_analysis.clone());
    let jd = match (stored_jd, ai.as_mut()) {
        // The selection already analysed this job: reuse it (no second AI call).
        (Some(jd), _) => jd,
        (None, Some(state)) => match jd::analyze(state.cfg, job, &skill_names).await {
            Ok(jd) => {
                state.used = true;
                jd
            }
            Err(error) => {
                state.failed("Job description analysis", &error, &mut warnings);
                jd::from_rules(job, &skill_names)
            }
        },
        (None, None) => jd::from_rules(job, &skill_names),
    };

    progress("Synthesizing your career story");
    // The career story is an interpretation only: the selection already
    // chose the evidence, so the rules story is used unless the server runs
    // in ai_enhanced mode (one model call fewer per resume).
    let enhanced = crate::ai::policy::mode() == crate::ai::policy::Mode::AiEnhanced;
    let story = match ai.as_mut().filter(|s| s.available && enhanced) {
        Some(state) => match story::synthesize(state.cfg, &jd, profile).await {
            Ok(s) => {
                state.used = true;
                s
            }
            Err(error) => {
                state.failed("Career story", &error, &mut warnings);
                story::rules_story(&jd, profile)
            }
        },
        None => story::rules_story(&jd, profile),
    };

    let mut content = base_content(profile, &jd, &story);
    if let Some(plan) = plan {
        adjust_to_plan(&mut content, plan, &Validator::new(profile), &mut warnings);
    }
    let inputs = Inputs { jd: &jd, story: &story, profile, plan };
    let with_summary = plan.is_none_or(|p| p.composition.settings.has_section("summary"));
    match ai.as_mut() {
        Some(state) => {
            if !inputs.ai_tailoring() {
                warnings.push("AI rewording is off for this selection: the selected lines and approved wordings are used as written.".into());
            }
            tailor_experiences(state, inputs, &mut content, None, &mut warnings, progress).await;
            progress("Tailoring projects");
            tailor_projects(state, inputs, &mut content, None, &mut warnings).await;
            if state.available && with_summary {
                progress("Writing headline and summary");
                let validator = Validator::new(profile);
                match write_summary(state.cfg, &jd, &story, profile, &validator).await {
                    Ok((headline, summary)) => {
                        state.used = true;
                        apply_headline(&mut content, headline, &mut warnings);
                        apply_summary(&mut content, summary, &mut warnings);
                    }
                    Err(error) => state.failed("Summary", &error, &mut warnings),
                }
            }
        }
        None => warnings.push(
            "Ollama is not configured (OLLAMA_MODEL), so the resume was assembled from your saved records without AI tailoring.".into(),
        ),
    }

    progress("Checking evidence and keyword coverage");
    let questions = build_questions(&jd, &story, master);
    let coverage = validate::coverage(&jd, &content, master);
    let model = ai.as_ref().filter(|s| s.used).map(|s| s.cfg.model.clone());
    Generated { jd, story, content, coverage, questions, warnings, model }
}

/// Regenerate one section in place from the whole profile.
pub async fn regenerate(
    cfg: Option<&OllamaConfig>,
    profile: &MasterProfile,
    jd: &JdProfile,
    story: &CareerStory,
    content: &mut ResumeContent,
    section: Section,
    record_id: Option<Uuid>,
) -> Result<Vec<String>, OllamaError> {
    regenerate_composed(cfg, profile, None, jd, story, content, section, record_id).await
}

/// Regenerate one section in place. `record_id` limits experience / project
/// regeneration to one entry. With a `plan`, only the selected records and
/// lines are used and entries with approved wordings are not reworded.
/// Returns warnings.
#[allow(clippy::too_many_arguments)]
pub async fn regenerate_composed(
    cfg: Option<&OllamaConfig>,
    master: &MasterProfile,
    plan: Option<&Plan>,
    jd: &JdProfile,
    story: &CareerStory,
    content: &mut ResumeContent,
    section: Section,
    record_id: Option<Uuid>,
) -> Result<Vec<String>, OllamaError> {
    let profile = plan.map(|p| &p.profile).unwrap_or(master);
    let mut warnings = Vec::new();
    let needs_ai = matches!(section, Section::Headline | Section::Summary | Section::Experience | Section::Projects);
    let cfg = match (cfg, needs_ai) {
        (Some(cfg), _) => Some(cfg),
        (None, false) => None,
        (None, true) => {
            return Err(OllamaError::Unavailable(
                "OLLAMA_MODEL is not set; AI regeneration is unavailable.".into(),
            ));
        }
    };
    let inputs = Inputs { jd, story, profile, plan };
    if matches!(section, Section::Experience | Section::Projects) {
        if !inputs.ai_tailoring() {
            return Err(OllamaError::Unavailable(
                "AI rewording is turned off for this job's career selection. Turn it on in the selection settings or edit the bullets yourself.".into(),
            ));
        }
        if record_id.is_some_and(|id| inputs.curated().contains(&id)) {
            return Err(OllamaError::Unavailable(
                "This entry uses your approved wordings from the Career Library, so it is not reworded. Change the wording in the career selection or edit it here.".into(),
            ));
        }
    }
    let no_progress = |_: &str| {};
    match section {
        Section::Skills => {
            let previous: Vec<(String, bool)> = content
                .skills
                .iter()
                .flat_map(|g| g.skills.iter().map(|s| (s.source_id.clone() + &s.name, s.included)))
                .collect();
            let mut groups = skill_groups(profile, jd);
            for item in groups.iter_mut().flat_map(|g| g.skills.iter_mut()) {
                if let Some((_, inc)) = previous.iter().find(|(k, _)| *k == item.source_id.clone() + &item.name) {
                    item.included = *inc;
                } else if plan.is_some() {
                    item.included = item.source_kind == "skill" || item.matches_jd;
                }
            }
            content.skills = groups;
        }
        Section::Education => content.education = education_entries(profile),
        Section::Certifications => content.certifications = certification_entries(profile),
        Section::Headline | Section::Summary => {
            let cfg = cfg.expect("checked above");
            let validator = Validator::new(profile);
            let (headline, summary) = write_summary(cfg, jd, story, profile, &validator).await?;
            if section == Section::Headline {
                apply_headline(content, headline, &mut warnings);
            } else {
                apply_summary(content, summary, &mut warnings);
            }
        }
        Section::Experience => {
            let cfg = cfg.expect("checked above");
            if record_id.is_none() {
                // Pick up experiences added to the profile (or the
                // selection) since generation.
                for e in &profile.experiences {
                    if !content.experience.iter().any(|x| x.record_id == e.id) {
                        content.experience.push(experience_entry(profile, e, jd));
                    }
                }
            }
            let mut state = AiState { cfg, available: true, used: false };
            tailor_experiences(&mut state, inputs, content, record_id, &mut warnings, &no_progress).await;
            if !state.available {
                return Err(OllamaError::Unavailable(warnings.join(" ")));
            }
        }
        Section::Projects => {
            let cfg = cfg.expect("checked above");
            let mut state = AiState { cfg, available: true, used: false };
            tailor_projects(&mut state, inputs, content, record_id, &mut warnings).await;
            if !state.available {
                return Err(OllamaError::Unavailable(warnings.join(" ")));
            }
        }
    }
    Ok(warnings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resume::{ClaimStatus, profile::fixtures::{sample_profile, uuid}};

    fn jd() -> JdProfile {
        JdProfile {
            target_role: "Backend Engineer".into(),
            required_skills: vec!["Rust".into(), "PostgreSQL".into(), "Kubernetes".into()],
            preferred_skills: vec!["Kafka".into()],
            min_years: Some(10.0),
            ..Default::default()
        }
    }

    #[test]
    fn base_content_uses_only_saved_records() {
        let p = sample_profile();
        let j = jd();
        let story = story::rules_story(&j, &p);
        let c = base_content(&p, &j, &story);
        assert_eq!(c.header.name, "Asha Rao");
        assert_eq!(c.headline.text, "Backend Engineer");
        assert_eq!(c.experience.len(), 2);
        assert_eq!(c.experience[0].company, "PayCo");
        assert!(c.claims().iter().all(|cl| cl.status == ClaimStatus::Verified));
        assert!(c.claims().iter().filter(|cl| cl.included).all(|cl| !cl.evidence.is_empty()));
        // JD-matching skills first.
        let first = &c.skills[0].skills[0];
        assert!(first.matches_jd, "{first:?}");
        assert!(c.skills.iter().flat_map(|g| &g.skills).any(|s| s.name == "SQLite" && s.source_kind == "project"));
        assert!(c.projects[0].included);
        assert_eq!(c.education[0].institution, "Pune University");
    }

    #[test]
    fn parse_bullets_validates_each_bullet() {
        let p = sample_profile();
        let v = Validator::new(&p);
        let exp = uuid(10).to_string();
        let lines = MasterProfile::experience_lines(&p.experiences[0]);
        let value = json!([
            { "text": "Cut ledger service p99 latency by 40%", "source_lines": ["L2"], "evidence_ids": [exp], "adds_new_information": false },
            { "text": "Scaled ledger to 10 million users", "source_lines": ["L2"], "evidence_ids": [exp], "adds_new_information": false },
            { "text": "", "source_lines": [], "evidence_ids": [], "adds_new_information": false }
        ]);
        let claims = parse_bullets(Some(&value), &v, &exp, &lines, 5);
        assert_eq!(claims.len(), 2);
        assert_eq!(claims[0].status, ClaimStatus::Rewritten);
        assert_eq!(claims[0].original_text.as_deref(), Some("Reduced p99 latency of the ledger service by 40%"));
        assert_eq!(claims[1].status, ClaimStatus::Unsupported);
        assert!(!claims[1].included);
    }

    #[test]
    fn unverifiable_ai_bullets_keep_saved_wording() {
        let p = sample_profile();
        let v = Validator::new(&p);
        let exp = uuid(10).to_string();
        let mut bullets = vec![Claim::verified("Original", link("experience", uuid(10), "x".into(), None))];
        let bad = parse_bullets(
            Some(&json!([{ "text": "Grew revenue by 300%", "source_lines": [], "evidence_ids": [exp], "adds_new_information": true }])),
            &v,
            &exp,
            &[],
            5,
        );
        let mut warnings = Vec::new();
        apply_bullets(&mut bullets, bad, "PayCo", &mut warnings);
        assert_eq!(bullets.len(), 2);
        assert!(bullets[0].is_exportable());
        assert!(!bullets[1].is_exportable());
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn questions_cover_unsupported_requirements() {
        let p = sample_profile();
        let j = jd();
        let q = build_questions(&j, &story::rules_story(&j, &p), &p);
        assert!(q.iter().any(|q| q.requirement.as_deref() == Some("Kubernetes")));
        assert!(!q.iter().any(|q| q.requirement.as_deref() == Some("Rust")));
        assert!(q.iter().any(|q| q.id == "years"));
    }

    #[test]
    fn summary_parse_rejects_unsupported_sentences() {
        let p = sample_profile();
        let v = Validator::new(&p);
        let value = json!({
            "headline": { "text": "Backend Engineer | Rust, PostgreSQL, Kafka", "evidence_ids": [] },
            "summary": [
                { "text": "Backend engineer building payment services in Rust and PostgreSQL.", "evidence_ids": [uuid(1).to_string()] },
                { "text": "Recognized as employee of the year twice.", "evidence_ids": [] }
            ]
        });
        let (headline, summary) = parse_summary(&value, &v, Some("orig"));
        let headline = headline.unwrap();
        assert!(headline.is_exportable(), "{:?}", headline.issues);
        assert!(!headline.evidence.is_empty());
        assert_eq!(summary[0].status, ClaimStatus::Verified);
        assert_eq!(summary[1].status, ClaimStatus::Unsupported);
        assert_eq!(summary[0].original_text.as_deref(), Some("orig"));
    }

    #[tokio::test]
    async fn composed_generation_uses_only_the_selection() {
        use crate::composition::{ComposedLine, ComposedRecord, Composition, Live, Settings};
        let master = sample_profile();
        let mut live = Live::default();
        live.contributions.insert(uuid(100), "Reduced p99 latency of the ledger service by 40%".into());
        live.contributions.insert(uuid(101), "Migrated batch jobs from cron to Kafka consumers".into());
        live.approved_variants.insert(uuid(200), (uuid(101), "Moved cron batch jobs to Kafka consumers".into(), "Data".into()));
        let composition = Composition {
            selection_id: Uuid::nil(),
            revision: 3,
            blueprint_id: None,
            track_id: None,
            settings: Settings {
                section_order: vec!["experience".into(), "skills".into()],
                ..Default::default()
            },
            experiences: vec![ComposedRecord {
                id: uuid(10),
                include_description: false,
                lines: vec![ComposedLine {
                    contribution_id: uuid(101),
                    text: "Migrated batch jobs from cron to Kafka consumers".into(),
                    variant_id: Some(uuid(200)),
                    variant_text: None,
                    variant_angle: None,
                }],
            }],
            projects: vec![],
            skills: vec![uuid(30), uuid(32)],
            education: vec![],
            certifications: vec![],
            requirements: vec![],
            jd_analysis: Some(jd()),
            resolved_at: chrono::Utc::now(),
            notes: vec![],
        };
        let plan = composition.plan(&master, &live);
        let now = chrono::Utc::now();
        let job = Job {
            id: Uuid::nil(),
            company: "Acme".into(),
            title: "Backend Engineer".into(),
            location: None,
            work_arrangement: "remote".into(),
            employment_type: None,
            salary_text: None,
            salary_min: None,
            salary_max: None,
            salary_currency: None,
            source: "manual".into(),
            source_job_id: None,
            job_url: None,
            description: "We need Rust, PostgreSQL and Kafka experience. ".repeat(4),
            status: "new".into(),
            decision_notes: None,
            notes: None,
            posted_at: None,
            reviewed_at: None,
            created_at: now,
            updated_at: now,
        };
        let g = generate_composed(None, &job, &master, Some(&plan), &|_| {}).await;
        let c = &g.content;
        assert_eq!(c.experience.len(), 1, "only the selected employment");
        assert!(c.projects.is_empty() && c.education.is_empty());
        let bullets: Vec<&str> = c.experience[0].bullets.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(bullets, vec!["Moved cron batch jobs to Kafka consumers"], "approved wording replaces the original; unselected lines absent");
        assert_eq!(c.experience[0].bullets[0].origin, "variant");
        assert_eq!(c.section_order, vec!["experience".to_string(), "skills".to_string()]);
        let skills: Vec<&str> = c.skills.iter().flat_map(|g| g.skills.iter()).filter(|s| s.included).map(|s| s.name.as_str()).collect();
        assert!(skills.contains(&"Rust") && skills.contains(&"Kafka") && !skills.contains(&"Docker"), "{skills:?}");
        // The whole profile still tells what is supported (Kubernetes is a gap).
        assert!(g.questions.iter().any(|q| q.requirement.as_deref() == Some("Kubernetes")));
    }

    #[tokio::test]
    async fn regenerate_without_ai_resyncs_deterministic_sections() {
        let mut p = sample_profile();
        let j = jd();
        let story = story::rules_story(&j, &p);
        let mut c = base_content(&p, &j, &story);
        c.skills[0].skills[0].included = false;
        let hidden = c.skills[0].skills[0].name.clone();
        p.certifications.clear();
        regenerate(None, &p, &j, &story, &mut c, Section::Skills, None).await.unwrap();
        let item = c.skills.iter().flat_map(|g| &g.skills).find(|s| s.name == hidden).unwrap();
        assert!(!item.included, "user exclusions survive regeneration");
        regenerate(None, &p, &j, &story, &mut c, Section::Certifications, None).await.unwrap();
        assert!(c.certifications.is_empty());
        let err = regenerate(None, &p, &j, &story, &mut c, Section::Summary, None).await;
        assert!(err.is_err());
    }
}
