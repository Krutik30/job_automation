//! Optional AI analysis via the Anthropic Messages API.
//!
//! Enabled only when ANTHROPIC_API_KEY is set. The AI receives the JD, the
//! saved career records (with ids) and the rules-based baseline, and must
//! return structured output through a forced tool call. Every claimed match
//! is validated against real record ids; unverifiable claims become gaps.

use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

use super::{
    Job, WORK_ARRANGEMENTS,
    analysis::{FitAnalysis, JdAnalysis, SkillGap, label_for_score, label_text},
    fit::CandidateData,
    http_client,
    text::truncate,
};

const API_URL: &str = "https://api.anthropic.com/v1/messages";
const DEFAULT_MODEL: &str = "claude-sonnet-5-5";
const TOOL_NAME: &str = "record_job_analysis";

#[derive(Debug, Clone)]
pub struct AiConfig {
    pub api_key: String,
    pub model: String,
}

pub fn config() -> Option<AiConfig> {
    let api_key = std::env::var("ANTHROPIC_API_KEY").ok()?.trim().to_string();
    if api_key.is_empty() {
        return None;
    }
    let model = std::env::var("ANTHROPIC_MODEL")
        .ok()
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| DEFAULT_MODEL.to_string());
    Some(AiConfig { api_key, model })
}

const SYSTEM_PROMPT: &str = "You are a meticulous career analyst helping one job seeker decide whether to pursue a job. \
You analyze job descriptions and compare them with the candidate's saved career records.\n\
Rules:\n\
1. Never invent experience, skills, employers, numbers, degrees or achievements. Only use what appears in the candidate records.\n\
2. Every strong or partial match MUST cite at least one evidence item using the exact `id` of a record from the candidate data. If you cannot cite a record, the skill is missing.\n\
3. A skill listed in the skills table without any experience or project using it is at most a partial match unless proficiency is advanced/expert.\n\
4. Related skills (e.g. MySQL for PostgreSQL) are NOT matches; list them in `transferable_from` of the missing skill.\n\
5. Be direct and honest about weaknesses. The candidate prefers an accurate picture over encouragement.\n\
6. Extract JD facts only from the job description; do not assume salary, location or arrangement.\n\
7. Score 0-100: 75+ strong fit, 55-74 good fit, 35-54 stretch, below 35 weak fit.\n\
Return your answer only by calling the record_job_analysis tool.";

fn string_array() -> Value {
    json!({ "type": "array", "items": { "type": "string" } })
}

fn evidence_schema() -> Value {
    json!({
        "type": "array",
        "items": {
            "type": "object",
            "properties": {
                "kind": { "type": "string", "enum": ["skill", "experience", "project", "education", "certification", "evidence", "profile"] },
                "id": { "type": "string", "description": "Exact id of the candidate record" },
                "label": { "type": "string" }
            },
            "required": ["kind", "id", "label"]
        }
    })
}

fn tool_schema() -> Value {
    let skill_match = json!({
        "type": "object",
        "properties": {
            "skill": { "type": "string" },
            "importance": { "type": "string", "enum": ["required", "preferred"] },
            "note": { "type": "string", "description": "How the evidence supports this skill" },
            "evidence": evidence_schema()
        },
        "required": ["skill", "importance", "note", "evidence"]
    });

    json!({
        "type": "object",
        "properties": {
            "jd": {
                "type": "object",
                "properties": {
                    "summary": { "type": "string", "description": "One or two sentence summary of the role" },
                    "required_skills": string_array(),
                    "preferred_skills": string_array(),
                    "technologies": string_array(),
                    "experience": {
                        "type": "object",
                        "properties": {
                            "min_years": { "type": ["number", "null"] },
                            "max_years": { "type": ["number", "null"] },
                            "statements": string_array()
                        }
                    },
                    "responsibilities": string_array(),
                    "qualifications": string_array(),
                    "keywords": string_array(),
                    "location": { "type": ["string", "null"] },
                    "work_arrangement": { "type": "string", "enum": ["remote", "hybrid", "onsite", "unknown"] },
                    "seniority": { "type": "string", "enum": ["intern", "junior", "mid", "senior", "lead", "staff", "principal", "manager", "director", "not_specified"] },
                    "employment_type": { "type": ["string", "null"] },
                    "salary": { "type": ["string", "null"] },
                    "concerns": { "type": "array", "items": { "type": "string" }, "description": "Red flags, ambiguities and missing information" }
                },
                "required": ["summary", "required_skills", "preferred_skills", "technologies", "experience", "responsibilities", "qualifications", "keywords", "work_arrangement", "seniority", "concerns"]
            },
            "fit": {
                "type": "object",
                "properties": {
                    "score": { "type": "integer", "minimum": 0, "maximum": 100 },
                    "summary": { "type": "string" },
                    "reasoning": string_array(),
                    "strong_matches": { "type": "array", "items": skill_match.clone() },
                    "partial_matches": { "type": "array", "items": skill_match },
                    "missing_skills": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "skill": { "type": "string" },
                                "importance": { "type": "string", "enum": ["required", "preferred"] },
                                "note": { "type": "string" },
                                "transferable_from": string_array()
                            },
                            "required": ["skill", "importance", "note"]
                        }
                    },
                    "relevant_experience": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "kind": { "type": "string", "enum": ["experience", "project", "certification", "education", "evidence"] },
                                "id": { "type": "string" },
                                "label": { "type": "string" },
                                "why": { "type": "string" },
                                "matched_terms": string_array()
                            },
                            "required": ["kind", "id", "label", "why"]
                        }
                    },
                    "weaknesses": string_array(),
                    "questions": { "type": "array", "items": { "type": "string" }, "description": "Questions the candidate should investigate before or during the process" }
                },
                "required": ["score", "summary", "reasoning", "strong_matches", "partial_matches", "missing_skills", "relevant_experience", "weaknesses", "questions"]
            }
        },
        "required": ["jd", "fit"]
    })
}

#[derive(Deserialize)]
struct AiOutput {
    jd: JdAnalysis,
    fit: FitAnalysis,
}

pub struct AiResult {
    pub jd: JdAnalysis,
    pub fit: FitAnalysis,
    pub model: String,
    pub warnings: Vec<String>,
}

pub async fn analyze(
    config: &AiConfig,
    job: &Job,
    candidate: &CandidateData,
    baseline_jd: &JdAnalysis,
    baseline_fit: &FitAnalysis,
) -> Result<AiResult, String> {
    let job_block = format!(
        "Company: {}\nTitle: {}\nLocation: {}\nWork arrangement (as saved): {}\nEmployment type: {}\nSalary (as saved): {}\nSource: {}\n\nDescription:\n{}",
        job.company,
        job.title,
        job.location.clone().unwrap_or_else(|| "not specified".into()),
        job.work_arrangement,
        job.employment_type.clone().unwrap_or_else(|| "not specified".into()),
        job.salary_text.clone().unwrap_or_else(|| "not specified".into()),
        job.source,
        truncate(&job.description, 24_000)
    );

    let candidate_json = serde_json::to_string_pretty(candidate).map_err(|e| e.to_string())?;
    let baseline = json!({ "jd": baseline_jd, "fit": baseline_fit });

    let user_message = format!(
        "<job>\n{job_block}\n</job>\n\n<candidate_records>\n{candidate_json}\n</candidate_records>\n\n\
<rules_baseline>\n{}\n</rules_baseline>\n\n\
The rules baseline was produced by a keyword engine. Use it as a starting point, correct its mistakes, \
add anything it missed, and produce the final analysis. Cite candidate record ids exactly as given.",
        serde_json::to_string(&baseline).map_err(|e| e.to_string())?
    );

    let body = json!({
        "model": config.model,
        "max_tokens": 8000,
        "system": SYSTEM_PROMPT,
        "tools": [{
            "name": TOOL_NAME,
            "description": "Record the structured job description analysis and candidate fit assessment.",
            "input_schema": tool_schema()
        }],
        "tool_choice": { "type": "tool", "name": TOOL_NAME },
        "messages": [{ "role": "user", "content": user_message }]
    });

    let response = http_client()
        .post(API_URL)
        .timeout(Duration::from_secs(180))
        .header("x-api-key", &config.api_key)
        .header("anthropic-version", "2023-06-01")
        .header("content-type", "application/json")
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("AI request failed: {e}"))?;

    let status = response.status();
    let payload: Value = response
        .json()
        .await
        .map_err(|e| format!("AI response could not be read: {e}"))?;

    if !status.is_success() {
        let message = payload
            .pointer("/error/message")
            .and_then(Value::as_str)
            .unwrap_or("unknown error");
        return Err(format!("AI service returned {status}: {message}"));
    }

    let input = payload
        .get("content")
        .and_then(Value::as_array)
        .and_then(|blocks| {
            blocks.iter().find(|b| {
                b.get("type").and_then(Value::as_str) == Some("tool_use")
                    && b.get("name").and_then(Value::as_str) == Some(TOOL_NAME)
            })
        })
        .and_then(|b| b.get("input"))
        .cloned()
        .ok_or_else(|| "AI response did not include structured analysis".to_string())?;

    let output: AiOutput = serde_json::from_value(input)
        .map_err(|e| format!("AI analysis had an unexpected shape: {e}"))?;

    let mut warnings = Vec::new();
    if payload.get("stop_reason").and_then(Value::as_str) == Some("max_tokens") {
        warnings.push("AI output hit the length limit; some lists may be incomplete.".into());
    }

    let (jd, fit, mut validation_warnings) =
        validate(output.jd, output.fit, candidate, baseline_jd, baseline_fit);
    warnings.append(&mut validation_warnings);

    Ok(AiResult {
        jd,
        fit,
        model: config.model.clone(),
        warnings,
    })
}

/// Enforce traceability and consistency on AI output.
fn validate(
    mut jd: JdAnalysis,
    mut fit: FitAnalysis,
    candidate: &CandidateData,
    baseline_jd: &JdAnalysis,
    baseline_fit: &FitAnalysis,
) -> (JdAnalysis, FitAnalysis, Vec<String>) {
    let mut warnings = Vec::new();
    let valid_ids = candidate.evidence_ids();

    if !WORK_ARRANGEMENTS.contains(&jd.work_arrangement.as_str()) {
        jd.work_arrangement = baseline_jd.work_arrangement.clone();
    }
    if jd.seniority.trim().is_empty() {
        jd.seniority = baseline_jd.seniority.clone();
    }

    let mut strong = std::mem::take(&mut fit.strong_matches);
    let mut partial = std::mem::take(&mut fit.partial_matches);
    let mut demoted = Vec::new();
    let mut process = |matches: &mut Vec<super::analysis::SkillMatch>| {
        let mut kept = Vec::new();
        for mut m in matches.drain(..) {
            m.evidence.retain(|e| e.id.as_ref().is_some_and(|id| valid_ids.contains(id)));
            if m.evidence.is_empty() {
                demoted.push(m.skill.clone());
                fit.missing_skills.push(SkillGap {
                    skill: m.skill,
                    importance: m.importance,
                    note: "AI suggested a match but could not cite a saved record; treated as a gap.".into(),
                    transferable_from: vec![],
                });
            } else {
                kept.push(m);
            }
        }
        *matches = kept;
    };

    process(&mut strong);
    process(&mut partial);
    fit.strong_matches = strong;
    fit.partial_matches = partial;

    if !demoted.is_empty() {
        warnings.push(format!(
            "Removed unverifiable matches (no saved evidence): {}.",
            demoted.join(", ")
        ));
    }

    let before = fit.relevant_experience.len();
    fit.relevant_experience
        .retain(|r| r.id.as_ref().is_some_and(|id| valid_ids.contains(id)));
    if fit.relevant_experience.len() < before {
        warnings.push("Dropped relevant-experience items that did not reference saved records.".into());
    }

    fit.candidate_years = baseline_fit.candidate_years;
    fit.candidate_seniority = baseline_fit.candidate_seniority.clone();

    if candidate.is_empty() {
        fit.score = None;
        fit.label = "insufficient_profile".into();
    } else {
        let score = fit.score.unwrap_or(0).min(100);
        fit.score = Some(score);
        fit.label = label_for_score(score).into();
        if fit.summary.trim().is_empty() {
            fit.summary = format!("{} ({score}/100).", label_text(&fit.label));
        }
    }

    (jd, fit, warnings)
}
