//! LEGACY (Discovery MVP): validation and scoring of the former combined
//! Ollama job-match output. New analyses no longer use this flow (see
//! `jobs::intelligence`): the model only extracts JD facts and the Job Fit
//! Score is computed deterministically in `jobs::fit`. The types remain so
//! analyses stored before Milestone 2 (`job_analyses.match_details`) can
//! still be read, and `extract_json` is shared by all Ollama callers.
//!
//! Validation and scoring of AI job-match output.
//!
//! The model (Ollama) returns structured judgments: which skills the job
//! requires, which of them the candidate's saved records support (citing
//! record ids), role relevance and location compatibility. This module:
//!
//! 1. parses that JSON leniently (strings vs numbers, missing fields),
//! 2. drops any claimed match that does not cite a real saved record id,
//! 3. computes component scores and a weighted overall score
//!    deterministically, so the same structured input always yields the
//!    same score.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

use super::{
    analysis::{EvidenceRef, FitAnalysis, JdAnalysis, RelevantItem, SkillGap, SkillMatch, label_for_score},
    fit::{CandidateData, jd_questions},
};

/// Weights (percent) of the overall score.
pub const WEIGHT_SKILLS: u32 = 45;
pub const WEIGHT_EXPERIENCE: u32 = 25;
pub const WEIGHT_ROLE: u32 = 20;
pub const WEIGHT_LOCATION: u32 = 10;

const MAX_LIST: usize = 25;
const MAX_TEXT: usize = 600;

pub const LOCATION_FITS: &[&str] = &["compatible", "partial", "incompatible", "unknown"];

/// JSON schema sent to Ollama as the `format` constraint.
pub fn output_schema() -> Value {
    let strings = json!({ "type": "array", "items": { "type": "string" } });
    json!({
        "type": "object",
        "properties": {
            "summary": { "type": "string" },
            "seniority": { "type": "string" },
            "required_skills": strings,
            "preferred_skills": strings,
            "required_years": { "type": ["number", "null"] },
            "matching_skills": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "skill": { "type": "string" },
                        "importance": { "type": "string", "enum": ["required", "preferred"] },
                        "evidence_ids": strings,
                        "note": { "type": "string" }
                    },
                    "required": ["skill", "importance", "evidence_ids", "note"]
                }
            },
            "missing_required_skills": strings,
            "missing_preferred_skills": strings,
            "relevant_evidence": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": { "id": { "type": "string" }, "why": { "type": "string" } },
                    "required": ["id", "why"]
                }
            },
            "role_relevance_score": { "type": "integer", "minimum": 0, "maximum": 100 },
            "location_fit": { "type": "string", "enum": LOCATION_FITS },
            "location_note": { "type": "string" },
            "concerns": strings,
            "explanation": { "type": "string" }
        },
        "required": [
            "summary", "required_skills", "preferred_skills", "matching_skills",
            "missing_required_skills", "missing_preferred_skills", "relevant_evidence",
            "role_relevance_score", "location_fit", "concerns", "explanation"
        ]
    })
}

// ---------------------------------------------------------------------------
// Raw (unvalidated) model output
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct RawSkillMatch {
    pub skill: String,
    pub importance: String,
    pub evidence_ids: Vec<String>,
    pub note: String,
}

#[derive(Debug, Clone, Default)]
pub struct RawMatch {
    pub summary: String,
    pub seniority: String,
    pub required_skills: Vec<String>,
    pub preferred_skills: Vec<String>,
    pub required_years: Option<f32>,
    pub matching_skills: Vec<RawSkillMatch>,
    pub missing_required_skills: Vec<String>,
    pub missing_preferred_skills: Vec<String>,
    pub relevant_evidence: Vec<(String, String)>,
    pub role_relevance_score: Option<f64>,
    pub location_fit: String,
    pub location_note: String,
    pub concerns: Vec<String>,
    pub explanation: String,
}

fn text(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => truncate(s.trim(), MAX_TEXT),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn number(v: &Value, key: &str) -> Option<f64> {
    match v.get(key)? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().trim_end_matches('%').trim().parse().ok(),
        _ => None,
    }
}

/// Array of strings, a single string, or comma-separated string.
fn list(v: &Value, key: &str) -> Vec<String> {
    let items: Vec<String> = match v.get(key) {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|i| match i {
                Value::String(s) => Some(s.clone()),
                Value::Object(_) => i.get("skill").or_else(|| i.get("name")).and_then(Value::as_str).map(str::to_string),
                _ => None,
            })
            .collect(),
        Some(Value::String(s)) => s.split(',').map(str::to_string).collect(),
        _ => Vec::new(),
    };
    dedupe(items)
}

fn dedupe(items: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in items {
        let item = truncate(item.trim(), 120);
        if !item.is_empty() && !out.iter().any(|o| o.eq_ignore_ascii_case(&item)) {
            out.push(item);
        }
        if out.len() >= MAX_LIST {
            break;
        }
    }
    out
}

fn truncate(value: &str, max: usize) -> String {
    value.chars().take(max).collect()
}

/// Extract the JSON object from model text (tolerates code fences or prose
/// around it).
pub fn extract_json(content: &str) -> Result<Value, String> {
    let trimmed = content.trim();
    if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
        return Ok(value);
    }
    let start = trimmed.find('{').ok_or("Model response contained no JSON object")?;
    let end = trimmed.rfind('}').ok_or("Model response contained no JSON object")?;
    if end <= start {
        return Err("Model response contained no JSON object".into());
    }
    serde_json::from_str::<Value>(&trimmed[start..=end])
        .map_err(|e| format!("Model response was not valid JSON: {e}"))
}

pub fn parse_raw(value: &Value) -> Result<RawMatch, String> {
    if !value.is_object() {
        return Err("Model response JSON was not an object".into());
    }
    let matching_skills = value
        .get("matching_skills")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|m| {
                    let skill = text(m, "skill");
                    (!skill.is_empty()).then(|| RawSkillMatch {
                        importance: text(m, "importance").to_lowercase(),
                        evidence_ids: list(m, "evidence_ids"),
                        note: text(m, "note"),
                        skill,
                    })
                })
                .take(MAX_LIST)
                .collect()
        })
        .unwrap_or_default();
    let relevant_evidence = value
        .get("relevant_evidence")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|e| {
                    let id = text(e, "id");
                    (!id.is_empty()).then(|| (id, text(e, "why")))
                })
                .take(MAX_LIST)
                .collect()
        })
        .unwrap_or_default();

    let raw = RawMatch {
        summary: text(value, "summary"),
        seniority: text(value, "seniority"),
        required_skills: list(value, "required_skills"),
        preferred_skills: list(value, "preferred_skills"),
        required_years: number(value, "required_years")
            .filter(|y| y.is_finite() && *y > 0.0 && *y <= 30.0)
            .map(|y| y as f32),
        matching_skills,
        missing_required_skills: list(value, "missing_required_skills"),
        missing_preferred_skills: list(value, "missing_preferred_skills"),
        relevant_evidence,
        role_relevance_score: number(value, "role_relevance_score").filter(|s| s.is_finite()),
        location_fit: text(value, "location_fit").to_lowercase(),
        location_note: text(value, "location_note"),
        concerns: list(value, "concerns"),
        explanation: text(value, "explanation"),
    };

    let has_content = !raw.required_skills.is_empty()
        || !raw.matching_skills.is_empty()
        || !raw.missing_required_skills.is_empty()
        || raw.role_relevance_score.is_some()
        || !raw.explanation.is_empty();
    if !has_content {
        return Err("Model response did not contain any analysis fields".into());
    }
    Ok(raw)
}

// ---------------------------------------------------------------------------
// Validated result
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillEvidence {
    pub skill: String,
    pub importance: String,
    pub note: String,
    pub evidence: Vec<EvidenceRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvidenceItem {
    pub kind: String,
    pub id: String,
    pub label: String,
    pub why: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchResult {
    pub provider: String,
    pub model: String,
    pub overall_score: u8,
    pub skill_score: u8,
    pub experience_score: u8,
    pub role_score: u8,
    pub location_score: u8,
    pub location_fit: String,
    pub location_note: String,
    pub matching_skills: Vec<String>,
    pub matching_evidence: Vec<SkillEvidence>,
    pub missing_required_skills: Vec<String>,
    pub missing_preferred_skills: Vec<String>,
    pub relevant_evidence: Vec<EvidenceItem>,
    pub concerns: Vec<String>,
    pub explanation: String,
    pub summary: String,
    pub seniority: String,
    pub required_skills: Vec<String>,
    pub preferred_skills: Vec<String>,
    pub required_years: Option<f32>,
    pub candidate_years: Option<f32>,
    pub score_breakdown: Vec<String>,
    pub warnings: Vec<String>,
}

/// Map of saved record id → (kind, label).
fn record_labels(c: &CandidateData) -> HashMap<String, (&'static str, String)> {
    let mut map = HashMap::new();
    for s in &c.skills {
        map.insert(s.id.to_string(), ("skill", format!("Skill: {}", s.name)));
    }
    for e in &c.experiences {
        map.insert(e.id.to_string(), ("experience", format!("{} @ {}", e.job_title, e.company_name)));
    }
    for p in &c.projects {
        map.insert(p.id.to_string(), ("project", format!("Project: {}", p.name)));
    }
    for ed in &c.education {
        let label = match (&ed.degree, &ed.field_of_study) {
            (Some(d), Some(f)) => format!("{d} in {f}, {}", ed.institution),
            (Some(d), None) => format!("{d}, {}", ed.institution),
            _ => ed.institution.clone(),
        };
        map.insert(ed.id.to_string(), ("education", label));
    }
    for cert in &c.certifications {
        map.insert(cert.id.to_string(), ("certification", format!("Certification: {}", cert.name)));
    }
    for ev in &c.evidence {
        map.insert(ev.id.to_string(), ("evidence", format!("Evidence: {}", ev.title)));
    }
    if let Some(p) = &c.profile {
        map.insert(p.id.to_string(), ("profile", "Profile headline / summary".to_string()));
    }
    map
}

fn contains_ci(list: &[String], value: &str) -> bool {
    list.iter().any(|v| v.eq_ignore_ascii_case(value))
}

pub fn location_score(fit: &str) -> u8 {
    match fit {
        "compatible" => 100,
        "partial" => 60,
        "incompatible" => 0,
        _ => 50,
    }
}

pub fn experience_score(required: Option<f32>, have: Option<f32>) -> u8 {
    match (required, have) {
        (_, None) => 40,
        (None, Some(_)) => 85,
        (Some(min), Some(have)) if have >= min => 100,
        (Some(min), Some(have)) if have >= min - 1.0 => 70,
        (Some(min), Some(have)) if have >= min * 0.5 => 40,
        _ => 10,
    }
}

/// Weighted overall score from component scores.
pub fn overall_score(skill: u8, experience: u8, role: u8, location: u8) -> u8 {
    let total = u32::from(skill) * WEIGHT_SKILLS
        + u32::from(experience) * WEIGHT_EXPERIENCE
        + u32::from(role) * WEIGHT_ROLE
        + u32::from(location) * WEIGHT_LOCATION;
    let weights = WEIGHT_SKILLS + WEIGHT_EXPERIENCE + WEIGHT_ROLE + WEIGHT_LOCATION;
    ((total + weights / 2) / weights).min(100) as u8
}

/// Validate raw model output against saved records and compute scores.
/// `baseline_years` is the rules-engine years requirement, used when the
/// model did not report one.
pub fn validate_and_score(
    raw: RawMatch,
    candidate: &CandidateData,
    model: &str,
    baseline_years: Option<f32>,
) -> MatchResult {
    let labels = record_labels(candidate);
    let mut warnings = Vec::new();

    // --- Matches must cite real records --------------------------------------
    let mut matching_evidence: Vec<SkillEvidence> = Vec::new();
    let mut demoted: Vec<(String, String)> = Vec::new();
    for m in raw.matching_skills {
        let importance = if m.importance == "preferred" { "preferred" } else { "required" };
        let evidence: Vec<EvidenceRef> = m
            .evidence_ids
            .iter()
            .filter_map(|id| {
                labels.get(id.trim()).map(|(kind, label)| EvidenceRef {
                    kind: (*kind).to_string(),
                    id: Some(id.trim().to_string()),
                    label: label.clone(),
                })
            })
            .collect();
        if evidence.is_empty() {
            demoted.push((m.skill, importance.to_string()));
        } else if !matching_evidence.iter().any(|e| e.skill.eq_ignore_ascii_case(&m.skill)) {
            matching_evidence.push(SkillEvidence {
                skill: m.skill,
                importance: importance.to_string(),
                note: m.note,
                evidence,
            });
        }
    }
    if !demoted.is_empty() {
        warnings.push(format!(
            "Treated as missing because no saved record was cited: {}.",
            demoted.iter().map(|(s, _)| s.as_str()).collect::<Vec<_>>().join(", ")
        ));
    }

    let matching_skills: Vec<String> = matching_evidence.iter().map(|m| m.skill.clone()).collect();
    let mut missing_required = raw.missing_required_skills;
    let mut missing_preferred = raw.missing_preferred_skills;
    for (skill, importance) in demoted {
        let target = if importance == "preferred" { &mut missing_preferred } else { &mut missing_required };
        if !contains_ci(target, &skill) {
            target.push(skill);
        }
    }
    // A skill cannot be both matched and missing.
    missing_required.retain(|s| !contains_ci(&matching_skills, s));
    missing_preferred.retain(|s| !contains_ci(&matching_skills, s) && !contains_ci(&missing_required, s));

    // Requirement lists include everything referenced.
    let mut required_skills = raw.required_skills;
    let mut preferred_skills = raw.preferred_skills;
    for m in &matching_evidence {
        let list = if m.importance == "preferred" { &mut preferred_skills } else { &mut required_skills };
        if !contains_ci(list, &m.skill) {
            list.push(m.skill.clone());
        }
    }
    for s in &missing_required {
        if !contains_ci(&required_skills, s) {
            required_skills.push(s.clone());
        }
    }
    for s in &missing_preferred {
        if !contains_ci(&preferred_skills, s) {
            preferred_skills.push(s.clone());
        }
    }

    // --- Relevant evidence must exist -----------------------------------------
    let before = raw.relevant_evidence.len();
    let relevant_evidence: Vec<EvidenceItem> = raw
        .relevant_evidence
        .into_iter()
        .filter_map(|(id, why)| {
            labels.get(id.trim()).map(|(kind, label)| EvidenceItem {
                kind: (*kind).to_string(),
                id: id.trim().to_string(),
                label: label.clone(),
                why,
            })
        })
        .collect();
    if relevant_evidence.len() < before {
        warnings.push("Dropped evidence items that did not reference saved records.".into());
    }

    // --- Component scores -------------------------------------------------------
    let req_matched = matching_evidence.iter().filter(|m| m.importance == "required").count() as u32;
    let pref_matched = matching_evidence.iter().filter(|m| m.importance == "preferred").count() as u32;
    let req_total = req_matched + missing_required.len() as u32;
    let pref_total = pref_matched + missing_preferred.len() as u32;
    let denominator = 2 * req_total + pref_total;
    let skill_score = if denominator == 0 {
        warnings.push("No skill requirements were identified; skill score set to neutral 50.".into());
        50
    } else {
        ((100 * (2 * req_matched + pref_matched) + denominator / 2) / denominator).min(100) as u8
    };

    let required_years = raw.required_years.or(baseline_years);
    let candidate_years = candidate.total_years();
    let experience_score = experience_score(required_years, candidate_years);

    let role_score = match raw.role_relevance_score {
        Some(s) => s.round().clamp(0.0, 100.0) as u8,
        None => {
            warnings.push("Model gave no role relevance score; set to neutral 50.".into());
            50
        }
    };

    let location_fit = if LOCATION_FITS.contains(&raw.location_fit.as_str()) {
        raw.location_fit
    } else {
        "unknown".to_string()
    };
    let location_score = location_score(&location_fit);
    let overall = overall_score(skill_score, experience_score, role_score, location_score);

    let score_breakdown = vec![
        format!(
            "Skills {skill_score}/100 × {WEIGHT_SKILLS}% — {req_matched} of {req_total} required and {pref_matched} of {pref_total} preferred skills evidenced (required count double)."
        ),
        format!(
            "Experience {experience_score}/100 × {WEIGHT_EXPERIENCE}% — {} required vs {} in saved work history.",
            required_years.map(|y| format!("{y}+ years")).unwrap_or_else(|| "no explicit years".into()),
            candidate_years.map(|y| format!("about {y} years")).unwrap_or_else(|| "no dated experience".into())
        ),
        format!("Role relevance {role_score}/100 × {WEIGHT_ROLE}% — model judgment of title and responsibilities vs your history."),
        format!("Location {location_score}/100 × {WEIGHT_LOCATION}% — {location_fit}."),
        format!("Overall {overall}/100."),
    ];

    MatchResult {
        provider: "ollama".into(),
        model: model.to_string(),
        overall_score: overall,
        skill_score,
        experience_score,
        role_score,
        location_score,
        location_fit,
        location_note: raw.location_note,
        matching_skills,
        matching_evidence,
        missing_required_skills: missing_required,
        missing_preferred_skills: missing_preferred,
        relevant_evidence,
        concerns: raw.concerns,
        explanation: raw.explanation,
        summary: raw.summary,
        seniority: raw.seniority,
        required_skills: dedupe(required_skills),
        preferred_skills: dedupe(preferred_skills),
        required_years,
        candidate_years,
        score_breakdown,
        warnings,
    }
}

/// Merge the AI result into the existing JD analysis shape.
pub fn to_jd_analysis(result: &MatchResult, mut baseline: JdAnalysis) -> JdAnalysis {
    if !result.summary.is_empty() {
        baseline.summary = result.summary.clone();
    }
    baseline.required_skills = result.required_skills.clone();
    baseline.preferred_skills = result.preferred_skills.clone();
    if result.required_years.is_some() {
        baseline.experience.min_years = result.required_years;
    }
    for concern in &result.concerns {
        if !contains_ci(&baseline.concerns, concern) {
            baseline.concerns.push(concern.clone());
        }
    }
    baseline
}

/// Express the AI result in the existing fit analysis shape.
pub fn to_fit_analysis(result: &MatchResult, jd: &JdAnalysis) -> FitAnalysis {
    let missing_required: Vec<&str> = result.missing_required_skills.iter().map(String::as_str).collect();
    let mut missing_skills: Vec<SkillGap> = result
        .missing_required_skills
        .iter()
        .map(|s| SkillGap {
            skill: s.clone(),
            importance: "required".into(),
            note: "No evidence in your saved profile.".into(),
            transferable_from: vec![],
        })
        .collect();
    missing_skills.extend(result.missing_preferred_skills.iter().map(|s| SkillGap {
        skill: s.clone(),
        importance: "preferred".into(),
        note: "No evidence in your saved profile.".into(),
        transferable_from: vec![],
    }));
    FitAnalysis {
        score: Some(result.overall_score),
        label: label_for_score(result.overall_score).into(),
        summary: if result.explanation.is_empty() { result.summary.clone() } else { result.explanation.clone() },
        reasoning: result.score_breakdown.clone(),
        strong_matches: result
            .matching_evidence
            .iter()
            .map(|m| SkillMatch {
                skill: m.skill.clone(),
                importance: m.importance.clone(),
                note: m.note.clone(),
                evidence: m.evidence.clone(),
            })
            .collect(),
        partial_matches: vec![],
        missing_skills,
        relevant_experience: result
            .relevant_evidence
            .iter()
            .map(|e| RelevantItem {
                kind: e.kind.clone(),
                id: Some(e.id.clone()),
                label: e.label.clone(),
                why: e.why.clone(),
                matched_terms: vec![],
            })
            .collect(),
        weaknesses: result.concerns.clone(),
        questions: jd_questions(jd, &missing_required),
        candidate_years: result.candidate_years,
        candidate_seniority: None,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::fit::{ExperienceRow, ProfileLite, SkillRow};
    use chrono::NaiveDate;
    use uuid::Uuid;

    fn candidate() -> (CandidateData, Uuid, Uuid) {
        let skill_id = Uuid::from_u128(1);
        let exp_id = Uuid::from_u128(2);
        let c = CandidateData {
            profile: Some(ProfileLite {
                id: Uuid::from_u128(9),
                full_name: "Test".into(),
                headline: None,
                professional_summary: None,
                location: Some("Pune".into()),
            }),
            skills: vec![SkillRow {
                id: skill_id,
                name: "Rust".into(),
                category: None,
                proficiency: Some("advanced".into()),
                years: Some(3.0),
            }],
            experiences: vec![ExperienceRow {
                id: exp_id,
                company_name: "Acme".into(),
                job_title: "Backend Engineer".into(),
                start_date: NaiveDate::from_ymd_opt(2019, 1, 1),
                end_date: NaiveDate::from_ymd_opt(2024, 1, 1),
                is_current: false,
                description: Some("Rust and PostgreSQL services".into()),
                achievements: vec![],
            }],
            ..Default::default()
        };
        (c, skill_id, exp_id)
    }

    fn model_json(skill_id: Uuid, exp_id: Uuid) -> String {
        format!(
            r#"Here is the analysis:
```json
{{
  "summary": "Backend role",
  "seniority": "senior",
  "required_skills": ["Rust", "PostgreSQL", "Kubernetes"],
  "preferred_skills": ["Go"],
  "required_years": "5",
  "matching_skills": [
    {{"skill": "Rust", "importance": "required", "evidence_ids": ["{skill_id}", "{exp_id}"], "note": "Used daily"}},
    {{"skill": "PostgreSQL", "importance": "required", "evidence_ids": ["{exp_id}"], "note": "Services"}},
    {{"skill": "Kafka", "importance": "required", "evidence_ids": ["made-up-id"], "note": "invented"}}
  ],
  "missing_required_skills": ["Kubernetes"],
  "missing_preferred_skills": ["Go"],
  "relevant_evidence": [{{"id": "{exp_id}", "why": "Same stack"}}, {{"id": "nope", "why": "x"}}],
  "role_relevance_score": 82,
  "location_fit": "Compatible",
  "location_note": "Remote worldwide",
  "concerns": ["On-call rotation"],
  "explanation": "Strong Rust overlap."
}}
```"#
        )
    }

    #[test]
    fn parses_validates_and_scores_deterministically() {
        let (c, skill_id, exp_id) = candidate();
        let raw_text = model_json(skill_id, exp_id);
        let value = extract_json(&raw_text).expect("json");
        let raw = parse_raw(&value).expect("raw");
        assert_eq!(raw.required_years, Some(5.0));

        let result = validate_and_score(raw.clone(), &c, "test-model", None);
        // Kafka had no real evidence → missing, not matched.
        assert_eq!(result.matching_skills, vec!["Rust", "PostgreSQL"]);
        assert!(result.missing_required_skills.contains(&"Kafka".to_string()));
        assert!(result.missing_required_skills.contains(&"Kubernetes".to_string()));
        assert_eq!(result.relevant_evidence.len(), 1);
        assert_eq!(result.relevant_evidence[0].kind, "experience");
        assert_eq!(result.location_fit, "compatible");

        // Skills: 2 of 4 required, 0 of 1 preferred → 100*4/9 = 44.4 → 44.
        assert_eq!(result.skill_score, 44);
        // 5 years of dated experience vs 5 required.
        assert_eq!(result.candidate_years, Some(5.0));
        assert_eq!(result.experience_score, 100);
        assert_eq!(result.role_score, 82);
        assert_eq!(result.location_score, 100);
        assert_eq!(result.overall_score, overall_score(44, 100, 82, 100));
        // (44×45 + 100×25 + 82×20 + 100×10) / 100 = 71.2 → 71.
        assert_eq!(result.overall_score, 71);

        let again = validate_and_score(raw, &c, "test-model", None);
        assert_eq!(again.overall_score, result.overall_score);
        assert!(!result.warnings.is_empty());
    }

    #[test]
    fn rejects_non_json_and_empty_output() {
        assert!(extract_json("I cannot help with that").is_err());
        assert!(parse_raw(&json!({})).is_err());
        assert!(parse_raw(&json!([1, 2])).is_err());
    }

    #[test]
    fn neutral_scores_when_missing() {
        let (c, _, _) = candidate();
        let raw = parse_raw(&json!({ "explanation": "Not much to go on", "location_fit": "on mars" })).unwrap();
        let result = validate_and_score(raw, &c, "m", Some(3.0));
        assert_eq!(result.skill_score, 50);
        assert_eq!(result.role_score, 50);
        assert_eq!(result.location_fit, "unknown");
        assert_eq!(result.experience_score, 100);
    }

    #[test]
    fn weights_sum_to_100() {
        assert_eq!(WEIGHT_SKILLS + WEIGHT_EXPERIENCE + WEIGHT_ROLE + WEIGHT_LOCATION, 100);
        assert_eq!(overall_score(100, 100, 100, 100), 100);
        assert_eq!(overall_score(0, 0, 0, 0), 0);
    }
}
