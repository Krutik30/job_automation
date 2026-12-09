//! Career story synthesis: how the candidate's real history should be
//! positioned for the target role.
//!
//! The model ranks records and explains connections; every reference must be
//! a real record id (others are dropped). A deterministic story built from
//! keyword relevance is the fallback when Ollama is unavailable.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    InfoRequest,
    jd::{JdProfile, string_field, strings_field},
    profile::{MasterProfile, RecordIndex},
};
use crate::jobs::{
    matching::extract_json,
    ollama::{self, OllamaConfig, OllamaError},
    skills,
    text::truncate,
};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RankedRecord {
    pub id: String,
    pub label: String,
    pub why: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StoryLink {
    pub text: String,
    pub evidence_ids: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CareerStory {
    /// e.g. "Backend Engineer" — must match the candidate's real history.
    pub positioning: String,
    pub narrative: String,
    pub progression: String,
    pub specialization: String,
    pub strongest_experiences: Vec<RankedRecord>,
    pub relevant_projects: Vec<RankedRecord>,
    pub connections: Vec<StoryLink>,
    pub missing_information: Vec<InfoRequest>,
    /// ai | rules
    pub source: String,
}

// ---------------------------------------------------------------------------
// Deterministic relevance
// ---------------------------------------------------------------------------

/// 0-100 relevance of a record text to the JD (required skills weigh most).
pub fn relevance(text: &str, title: &str, jd: &JdProfile) -> u8 {
    let lower = text.to_lowercase();
    let mut score = 0u32;
    let mut max = 0u32;
    for (list, weight) in [
        (&jd.required_skills, 3u32),
        (&jd.preferred_skills, 2),
        (&jd.technologies, 1),
        (&jd.keywords, 1),
    ] {
        for term in list.iter().take(25) {
            max += weight;
            if skills::mentions(text, &lower, term) {
                score += weight;
            }
        }
    }
    let title_words = |t: &str| -> Vec<String> {
        t.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.len() > 3 && !["senior", "junior", "lead", "staff", "principal"].contains(w))
            .map(str::to_string)
            .collect()
    };
    let target = title_words(&jd.target_role);
    let overlap = title_words(title).iter().filter(|w| target.contains(w)).count() as u32;
    score += overlap * 4;
    max += 8;
    if max == 0 {
        return 0;
    }
    ((score * 100) / max).min(100) as u8
}

/// Rules-only story: ranks records by keyword relevance, positions with the
/// most recent real job title.
pub fn rules_story(jd: &JdProfile, profile: &MasterProfile) -> CareerStory {
    let index = profile.index();
    let mut experiences: Vec<(u8, RankedRecord)> = profile
        .experiences
        .iter()
        .map(|e| {
            let r = index.get(&e.id.to_string());
            let text = r.map(|r| r.text.as_str()).unwrap_or("");
            (
                relevance(text, &e.job_title, jd),
                RankedRecord {
                    id: e.id.to_string(),
                    label: format!("{} @ {}", e.job_title, e.company_name),
                    why: "Ranked by overlap with the job's required skills and title.".into(),
                },
            )
        })
        .collect();
    experiences.sort_by(|a, b| b.0.cmp(&a.0));
    let mut projects: Vec<(u8, RankedRecord)> = profile
        .projects
        .iter()
        .map(|p| {
            let text = index.get(&p.id.to_string()).map(|r| r.text.as_str()).unwrap_or("");
            (
                relevance(text, &p.name, jd),
                RankedRecord {
                    id: p.id.to_string(),
                    label: format!("Project: {}", p.name),
                    why: "Ranked by overlap with the job's skills.".into(),
                },
            )
        })
        .collect();
    projects.sort_by_key(|a| std::cmp::Reverse(a.0));

    let positioning = profile.latest_title().unwrap_or(&jd.target_role).to_string();
    let progression = profile
        .experiences
        .iter()
        .rev()
        .map(|e| e.job_title.clone())
        .collect::<Vec<_>>()
        .join(" → ");
    CareerStory {
        positioning,
        narrative: String::new(),
        progression,
        specialization: String::new(),
        strongest_experiences: experiences.into_iter().map(|(_, r)| r).collect(),
        relevant_projects: projects.into_iter().filter(|(s, _)| *s > 0).map(|(_, r)| r).take(4).collect(),
        connections: Vec::new(),
        missing_information: Vec::new(),
        source: "rules".into(),
    }
}

// ---------------------------------------------------------------------------
// Ollama
// ---------------------------------------------------------------------------

pub fn schema() -> Value {
    let ranked = json!({
        "type": "array",
        "items": {
            "type": "object",
            "properties": { "id": { "type": "string" }, "why": { "type": "string" } },
            "required": ["id", "why"]
        }
    });
    json!({
        "type": "object",
        "properties": {
            "positioning": { "type": "string" },
            "narrative": { "type": "string" },
            "progression": { "type": "string" },
            "specialization": { "type": "string" },
            "strongest_experiences": ranked,
            "relevant_projects": ranked,
            "connections": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "text": { "type": "string" },
                        "evidence_ids": { "type": "array", "items": { "type": "string" } }
                    },
                    "required": ["text", "evidence_ids"]
                }
            },
            "missing_information": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "question": { "type": "string" },
                        "reason": { "type": "string" },
                        "requirement": { "type": "string" }
                    },
                    "required": ["question", "reason"]
                }
            }
        },
        "required": ["positioning", "narrative", "progression", "specialization", "strongest_experiences", "relevant_projects", "connections", "missing_information"]
    })
}

const SYSTEM_PROMPT: &str = "You are a career strategist. You read ONE candidate's saved career records and ONE target job analysis, and explain how the candidate's REAL history should be positioned for this role. Return JSON only.\n\
Rules:\n\
1. Never invent employers, titles, dates, technologies, projects, responsibilities, metrics, certifications or achievements. Use only the records given.\n\
2. positioning: a role label the candidate can honestly claim from their titles and work (e.g. \"Backend Engineer\", \"Full Stack Engineer\", \"Data Engineer\", \"Software Engineer\", \"Technical Lead\"). Prefer the label closest to the target role that their records support. Never claim a seniority above their real titles.\n\
3. narrative: 3-5 sentences describing their career path for this role: progression, specialization and the strongest relevant work.\n\
4. strongest_experiences and relevant_projects: record ids from the candidate records, most relevant first, each with a short reason.\n\
5. connections: how different experiences / projects build on each other for this role; every connection cites record ids.\n\
6. missing_information: questions to ask the candidate when the job needs something their records do not show (a required skill, a metric for an important achievement, scope of a role). Ask; never assume.";

fn compact_profile(profile: &MasterProfile) -> Value {
    let cut = |s: &Option<String>, n: usize| s.as_deref().map(|v| truncate(v, n));
    json!({
        "headline": profile.profile.as_ref().and_then(|p| p.headline.clone()),
        "summary": profile.profile.as_ref().and_then(|p| cut(&p.professional_summary, 600)),
        "total_years_experience": profile.total_years(),
        "experiences": profile.experiences.iter().take(12).map(|e| json!({
            "id": e.id, "title": e.job_title, "company": e.company_name,
            "start": e.start_date, "end": e.end_date, "current": e.is_current,
            "description": cut(&e.description, 600),
            "achievements": e.achievements.iter().take(8).map(|a| truncate(a, 220)).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "projects": profile.projects.iter().take(12).map(|p| json!({
            "id": p.id, "name": p.name, "role": p.role, "technologies": p.technologies,
            "description": cut(&p.description, 400), "outcomes": cut(&p.outcomes, 250),
        })).collect::<Vec<_>>(),
        "skills": profile.skills.iter().take(60).map(|s| json!({ "id": s.id, "name": s.name, "years": s.years })).collect::<Vec<_>>(),
        "education": profile.education.iter().map(|e| json!({ "id": e.id, "institution": e.institution, "degree": e.degree, "field": e.field_of_study })).collect::<Vec<_>>(),
        "certifications": profile.certifications.iter().map(|c| json!({ "id": c.id, "name": c.name })).collect::<Vec<_>>(),
        "evidence": profile.evidence.iter().take(20).map(|e| json!({ "id": e.id, "title": e.title, "description": cut(&e.description, 250) })).collect::<Vec<_>>(),
    })
}

pub fn jd_brief(jd: &JdProfile) -> Value {
    json!({
        "target_role": jd.target_role,
        "seniority": jd.seniority,
        "role_family": jd.role_family,
        "required_skills": jd.required_skills,
        "preferred_skills": jd.preferred_skills,
        "responsibilities": jd.responsibilities.iter().take(10).collect::<Vec<_>>(),
        "min_years": jd.min_years,
        "domain_knowledge": jd.domain_knowledge,
        "expected_achievements": jd.expected_achievements,
        "keywords": jd.keywords.iter().take(20).collect::<Vec<_>>(),
    })
}

fn ranked(value: &Value, key: &str, index: &RecordIndex, kinds: &[&str], fallback: &[RankedRecord]) -> Vec<RankedRecord> {
    let mut out: Vec<RankedRecord> = Vec::new();
    if let Some(items) = value.get(key).and_then(Value::as_array) {
        for item in items {
            let id = string_field(item, "id");
            let Some(record) = index.get(&id).filter(|r| kinds.contains(&r.kind)) else {
                continue;
            };
            if out.iter().any(|r| r.id == record.id) {
                continue;
            }
            out.push(RankedRecord { id: record.id.clone(), label: record.label.clone(), why: string_field(item, "why") });
        }
    }
    // Keep every real record in the ranking, model order first.
    for f in fallback {
        if !out.iter().any(|r| r.id == f.id) {
            out.push(f.clone());
        }
    }
    out
}

/// Parse model output; drop references to records that do not exist.
pub fn parse(value: &Value, index: &RecordIndex, fallback: CareerStory) -> Result<CareerStory, String> {
    if !value.is_object() {
        return Err("Career story was not a JSON object".into());
    }
    let positioning = string_field(value, "positioning");
    let narrative = string_field(value, "narrative");
    if positioning.is_empty() && narrative.is_empty() {
        return Err("Career story was empty".into());
    }
    let connections = value
        .get("connections")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|c| {
                    let text = string_field(c, "text");
                    let ids: Vec<String> = strings_field(c, "evidence_ids", 10)
                        .into_iter()
                        .filter(|id| index.get(id).is_some())
                        .collect();
                    (!text.is_empty() && !ids.is_empty()).then_some(StoryLink { text, evidence_ids: ids })
                })
                .take(8)
                .collect()
        })
        .unwrap_or_default();
    let missing_information = value
        .get("missing_information")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|q| {
                    let question = string_field(q, "question");
                    (!question.is_empty()).then(|| InfoRequest {
                        id: format!("ai-{}", crate::jobs::sources::fnv1a64(&[&question])),
                        question,
                        reason: string_field(q, "reason"),
                        requirement: Some(string_field(q, "requirement")).filter(|s| !s.is_empty()),
                    })
                })
                .take(8)
                .collect()
        })
        .unwrap_or_default();
    Ok(CareerStory {
        positioning: if positioning.is_empty() { fallback.positioning.clone() } else { positioning },
        narrative,
        progression: {
            let p = string_field(value, "progression");
            if p.is_empty() { fallback.progression.clone() } else { p }
        },
        specialization: string_field(value, "specialization"),
        strongest_experiences: ranked(value, "strongest_experiences", index, &["experience"], &fallback.strongest_experiences),
        relevant_projects: ranked(value, "relevant_projects", index, &["project"], &[])
            .into_iter()
            .take(4)
            .collect(),
        connections,
        missing_information,
        source: "ai".into(),
    })
}

pub async fn synthesize(cfg: &OllamaConfig, jd: &JdProfile, profile: &MasterProfile) -> Result<CareerStory, OllamaError> {
    let fallback = rules_story(jd, profile);
    let user = format!(
        "<target_job>\n{}\n</target_job>\n\n<candidate_records>\n{}\n</candidate_records>\n\nReturn the career story as JSON. Cite record ids exactly as given.",
        jd_brief(jd),
        compact_profile(profile)
    );
    let content = ollama::chat_json(cfg, SYSTEM_PROMPT, &user, &schema()).await?;
    let value = extract_json(&content).map_err(OllamaError::BadResponse)?;
    let mut story = parse(&value, &profile.index(), fallback.clone()).map_err(OllamaError::BadResponse)?;
    if story.relevant_projects.is_empty() {
        story.relevant_projects = fallback.relevant_projects;
    }
    Ok(story)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resume::profile::fixtures::{sample_profile, uuid};

    fn jd() -> JdProfile {
        JdProfile {
            target_role: "Backend Engineer".into(),
            required_skills: vec!["Rust".into(), "PostgreSQL".into()],
            preferred_skills: vec!["Kafka".into()],
            ..Default::default()
        }
    }

    #[test]
    fn rules_story_ranks_relevant_experience_first() {
        let p = sample_profile();
        let s = rules_story(&jd(), &p);
        assert_eq!(s.source, "rules");
        assert_eq!(s.strongest_experiences[0].id, uuid(10).to_string());
        assert_eq!(s.positioning, "Senior Software Engineer");
        assert_eq!(s.progression, "Software Engineer → Senior Software Engineer");
        assert_eq!(s.relevant_projects[0].id, uuid(20).to_string());
    }

    #[test]
    fn parse_drops_unknown_references() {
        let p = sample_profile();
        let fallback = rules_story(&jd(), &p);
        let value = json!({
            "positioning": "Backend Engineer",
            "narrative": "Backend engineer focused on payments.",
            "progression": "",
            "specialization": "Payments backends",
            "strongest_experiences": [
                { "id": uuid(11).to_string(), "why": "Python services" },
                { "id": "invented-employer", "why": "x" },
                { "id": uuid(20).to_string(), "why": "a project is not an experience" }
            ],
            "relevant_projects": [{ "id": uuid(20).to_string(), "why": "Rust" }],
            "connections": [
                { "text": "Ledger CLI mirrors ledger work at PayCo", "evidence_ids": [uuid(20).to_string(), uuid(10).to_string()] },
                { "text": "Made-up link", "evidence_ids": ["nope"] }
            ],
            "missing_information": [{ "question": "Have you used Kubernetes?", "reason": "Required", "requirement": "Kubernetes" }]
        });
        let s = parse(&value, &p.index(), fallback).unwrap();
        assert_eq!(s.source, "ai");
        // Model order first, then the remaining real experience.
        let ids: Vec<&str> = s.strongest_experiences.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, vec![uuid(11).to_string(), uuid(10).to_string()]);
        assert_eq!(s.connections.len(), 1);
        assert_eq!(s.missing_information[0].requirement.as_deref(), Some("Kubernetes"));
        assert_eq!(s.progression, "Software Engineer → Senior Software Engineer", "empty field keeps fallback");
    }

    #[test]
    fn relevance_scores_matching_text_higher() {
        let j = jd();
        assert!(relevance("Rust and PostgreSQL services", "Backend Engineer", &j) > relevance("Django tools", "Designer", &j));
        assert_eq!(relevance("", "", &JdProfile::default()), 0);
    }
}
