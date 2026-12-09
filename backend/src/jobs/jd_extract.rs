//! AI-assisted job description extraction (Ollama).
//!
//! Only the job posting is sent to the model, never career-profile data, so
//! the prompt is small enough for local CPU models and the request is bounded
//! (`num_ctx`, `num_predict`, per-request timeout).
//!
//! The model output is treated as an *interpretation*. Before anything is
//! merged into the effective [`JdAnalysis`]:
//! - skills must actually be mentioned in the posting text,
//! - a salary must appear verbatim in the posting,
//! - a years requirement must appear in the posting as "N years"/"N+ yrs",
//! - work mode and employment type must be backed by posting wording.
//! Rejected claims are listed in `ai.rejected`; everything the model said is
//! kept in `ai` so the UI can show facts and interpretations separately.

use regex::Regex;
use serde_json::{Value, json};

use super::{
    Job,
    analysis::{AiJdNotes, JdAnalysis, SkillSource, detect_domains, domain_phrases},
    matching::extract_json,
    ollama::{self, OllamaConfig, OllamaError},
    skills,
    text::{contains_term, truncate},
};

/// Bump when the prompt or schema changes; stored AI extractions with an
/// older version are not reused.
pub const PROMPT_VERSION: &str = "jd-extract-v1";

const MAX_LIST: usize = 15;
const MAX_TEXT: usize = 300;

const SENIORITIES: &[&str] = &[
    "intern", "junior", "mid", "senior", "lead", "staff", "principal", "manager", "director", "not_specified",
];

pub const SYSTEM_PROMPT: &str = "You extract facts from ONE job posting and return JSON only.\n\
Rules:\n\
1. Use only the posting text. Never invent requirements, skills, salary, benefits, locations or company facts.\n\
2. If something is not stated, use null or an empty list. Do not guess.\n\
3. required_skills: skills or technologies the posting requires (must-have). preferred_skills: nice-to-have, bonus or preferred. Use short names exactly as written (e.g. \"PostgreSQL\"). At most 15 each.\n\
4. responsibilities: at most 8 short phrases describing the work.\n\
5. required_years: the minimum years of experience explicitly stated, else null.\n\
6. salary: copy the exact salary or pay range text from the posting, else null.\n\
7. seniority: from the title and wording; not_specified when unclear.\n\
8. concerns: at most 6 risks a candidate should check. ambiguities: at most 6 unclear or contradictory points.\n\
Keep every string under 120 characters.";

/// JSON schema sent as Ollama's `format` constraint.
pub fn schema() -> Value {
    let strings = json!({ "type": "array", "items": { "type": "string" } });
    json!({
        "type": "object",
        "properties": {
            "summary": { "type": "string" },
            "seniority": { "type": "string", "enum": SENIORITIES },
            "domain": { "type": ["string", "null"] },
            "required_skills": strings,
            "preferred_skills": strings,
            "responsibilities": strings,
            "required_years": { "type": ["number", "null"] },
            "education": strings,
            "certifications": strings,
            "employment_type": { "type": ["string", "null"] },
            "work_mode": { "type": "string", "enum": ["remote", "hybrid", "onsite", "unknown"] },
            "salary": { "type": ["string", "null"] },
            "keywords": strings,
            "concerns": strings,
            "ambiguities": strings
        },
        "required": [
            "summary", "seniority", "required_skills", "preferred_skills",
            "responsibilities", "concerns", "ambiguities"
        ]
    })
}

/// Unvalidated model output.
#[derive(Debug, Clone, Default)]
pub struct RawJdExtraction {
    pub summary: String,
    pub seniority: String,
    pub domain: Option<String>,
    pub required_skills: Vec<String>,
    pub preferred_skills: Vec<String>,
    pub responsibilities: Vec<String>,
    pub required_years: Option<f32>,
    pub education: Vec<String>,
    pub certifications: Vec<String>,
    pub employment_type: Option<String>,
    pub work_mode: String,
    pub salary: Option<String>,
    pub keywords: Vec<String>,
    pub concerns: Vec<String>,
    pub ambiguities: Vec<String>,
}

fn text_field(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.trim().chars().take(MAX_TEXT).collect(),
        _ => String::new(),
    }
}

fn opt_text(v: &Value, key: &str) -> Option<String> {
    let s = text_field(v, key);
    let lower = s.to_lowercase();
    (!s.is_empty() && !["null", "none", "n/a", "not specified", "unknown"].contains(&lower.as_str())).then_some(s)
}

fn list_field(v: &Value, key: &str) -> Vec<String> {
    let raw: Vec<String> = match v.get(key) {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|i| match i {
                Value::String(s) => Some(s.clone()),
                Value::Object(_) => i.get("name").or_else(|| i.get("skill")).and_then(Value::as_str).map(str::to_string),
                _ => None,
            })
            .collect(),
        Some(Value::String(s)) => s.split(',').map(str::to_string).collect(),
        _ => Vec::new(),
    };
    let mut out: Vec<String> = Vec::new();
    for item in raw {
        let item: String = item.trim().trim_matches(|c| c == '-' || c == '•').trim().chars().take(MAX_TEXT).collect();
        if !item.is_empty() && !out.iter().any(|o| o.eq_ignore_ascii_case(&item)) {
            out.push(item);
        }
        if out.len() >= MAX_LIST {
            break;
        }
    }
    out
}

/// Parse model JSON leniently. Errors when the reply has no usable content.
pub fn parse(value: &Value) -> Result<RawJdExtraction, String> {
    if !value.is_object() {
        return Err("Model response JSON was not an object".into());
    }
    let years = match value.get("required_years") {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => s.trim().trim_end_matches('+').trim().parse::<f64>().ok(),
        _ => None,
    }
    .filter(|y| y.is_finite() && *y > 0.0 && *y <= 30.0)
    .map(|y| y as f32);

    let seniority = text_field(value, "seniority").to_lowercase();
    let raw = RawJdExtraction {
        summary: text_field(value, "summary"),
        seniority: if SENIORITIES.contains(&seniority.as_str()) { seniority } else { "not_specified".into() },
        domain: opt_text(value, "domain"),
        required_skills: list_field(value, "required_skills"),
        preferred_skills: list_field(value, "preferred_skills"),
        responsibilities: list_field(value, "responsibilities").into_iter().take(8).collect(),
        required_years: years,
        education: list_field(value, "education"),
        certifications: list_field(value, "certifications"),
        employment_type: opt_text(value, "employment_type"),
        work_mode: text_field(value, "work_mode").to_lowercase(),
        salary: opt_text(value, "salary"),
        keywords: list_field(value, "keywords"),
        concerns: list_field(value, "concerns").into_iter().take(6).collect(),
        ambiguities: list_field(value, "ambiguities").into_iter().take(6).collect(),
    };
    let has_content = !raw.summary.is_empty()
        || !raw.required_skills.is_empty()
        || !raw.preferred_skills.is_empty()
        || !raw.responsibilities.is_empty();
    if !has_content {
        return Err("Model response did not contain any job description fields".into());
    }
    Ok(raw)
}

/// Characters of description that fit the context window together with the
/// fixed prompt and the output budget. Uses a conservative 3 chars/token.
pub fn description_budget(num_ctx: u32, num_predict: u32) -> usize {
    let overhead_tokens = 700u32; // system prompt, schema, labels
    let available = num_ctx.saturating_sub(num_predict).saturating_sub(overhead_tokens);
    (available as usize * 3).clamp(1_500, 24_000)
}

pub fn build_user_message(job: &Job, max_description_chars: usize) -> String {
    let description = if job.description.trim().is_empty() {
        "(no description saved)".to_string()
    } else {
        truncate(job.description.trim(), max_description_chars)
    };
    format!(
        "<posting>\nTitle: {}\nCompany: {}\nLocation: {}\nWork arrangement (as saved): {}\nEmployment type (as saved): {}\nSalary (as saved): {}\n\nDescription:\n{}\n</posting>\n\nReturn the extraction as JSON matching the schema.",
        job.title,
        job.company,
        job.location.as_deref().unwrap_or("not stated"),
        job.work_arrangement,
        job.employment_type.as_deref().unwrap_or("not stated"),
        job.salary_text.as_deref().unwrap_or("not stated"),
        description,
    )
}

/// Ask Ollama for a structured extraction of one posting.
pub async fn extract(cfg: &OllamaConfig, job: &Job) -> Result<RawJdExtraction, OllamaError> {
    let user = build_user_message(job, description_budget(cfg.num_ctx, cfg.num_predict));
    let content = ollama::chat_json_bounded(cfg, SYSTEM_PROMPT, &user, &schema()).await?;
    let value = extract_json(&content).map_err(OllamaError::BadResponse)?;
    parse(&value).map_err(OllamaError::BadResponse)
}

// ---------------------------------------------------------------------------
// Validation and merge
// ---------------------------------------------------------------------------

fn normalize_spaces(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// The skill (or one of its aliases) is mentioned in the posting.
pub fn skill_in_text(skill: &str, text: &str, lower: &str) -> bool {
    skills::mentions(text, lower, skill) || contains_term(lower, &skill.trim().to_lowercase())
}

/// "N years" / "N+ yrs" (or a word number) appears in the posting.
pub fn years_in_text(years: f32, lower: &str) -> bool {
    let n = if years.fract() == 0.0 { format!("{}", years as i32) } else { format!("{years}") };
    let pattern = format!(r"\b{}\s*\+?\s*(?:-|–|to)?\s*\d*\s*\+?\s*(?:years?|yrs?)\b", regex::escape(&n));
    Regex::new(&pattern).map(|re| re.is_match(lower)).unwrap_or(false)
}

fn has_ci(list: &[String], value: &str) -> bool {
    let canon = skills::canonical(value);
    list.iter().any(|v| v.eq_ignore_ascii_case(value) || skills::canonical(v).eq_ignore_ascii_case(&canon))
}

/// Merge a validated AI extraction into the rules analysis.
pub fn merge(mut jd: JdAnalysis, raw: RawJdExtraction, job: &Job, model: &str) -> JdAnalysis {
    let text = format!("{}\n{}", job.title, job.description);
    let lower = text.to_lowercase();
    let mut accepted: Vec<String> = Vec::new();
    let mut rejected: Vec<String> = Vec::new();

    // --- Skills: must be mentioned in the posting --------------------------
    let mut ai_required: Vec<String> = Vec::new();
    let mut ai_preferred: Vec<String> = Vec::new();
    for (list, importance, target) in [
        (&raw.required_skills, "required", &mut ai_required),
        (&raw.preferred_skills, "preferred", &mut ai_preferred),
    ] {
        for skill in list {
            if !skill_in_text(skill, &text, &lower) {
                rejected.push(format!("{importance} skill \"{skill}\" (not found in the posting)"));
                continue;
            }
            let canonical = skills::canonical(skill);
            if !has_ci(target, &canonical) {
                target.push(canonical);
            }
        }
    }
    // Same skill in both AI lists: required wins.
    ai_preferred.retain(|s| !has_ci(&ai_required, s));

    let mut sources: Vec<SkillSource> = Vec::new();
    for s in &jd.required_skills {
        let both = has_ci(&ai_required, s) || has_ci(&ai_preferred, s);
        sources.push(SkillSource { skill: s.clone(), importance: "required".into(), source: if both { "both" } else { "rules" }.into() });
    }
    for s in &jd.preferred_skills {
        let both = has_ci(&ai_required, s) || has_ci(&ai_preferred, s);
        sources.push(SkillSource { skill: s.clone(), importance: "preferred".into(), source: if both { "both" } else { "rules" }.into() });
    }
    // Rules classification wins on conflicts; AI adds skills rules missed.
    for (ai_list, importance) in [(&ai_required, "required"), (&ai_preferred, "preferred")] {
        for s in ai_list {
            if has_ci(&jd.required_skills, s) || has_ci(&jd.preferred_skills, s) {
                continue;
            }
            if importance == "required" {
                jd.required_skills.push(s.clone());
            } else {
                jd.preferred_skills.push(s.clone());
            }
            accepted.push(format!("{importance} skill: {s}"));
            sources.push(SkillSource { skill: s.clone(), importance: importance.into(), source: "ai".into() });
        }
    }
    jd.skill_sources = sources;

    // --- Seniority ---------------------------------------------------------
    if jd.seniority == "not_specified" && raw.seniority != "not_specified" && !raw.seniority.is_empty() {
        jd.seniority = raw.seniority.clone();
        accepted.push("seniority".into());
    }

    // --- Years of experience -------------------------------------------------
    if let Some(years) = raw.required_years {
        if jd.experience.min_years.is_none() {
            if years_in_text(years, &lower) {
                jd.experience.min_years = Some(years);
                accepted.push("years of experience".into());
            } else {
                rejected.push(format!("{years}+ years (no matching statement in the posting)"));
            }
        }
    }

    // --- Salary: verbatim only ---------------------------------------------
    if let Some(salary) = &raw.salary {
        if !normalize_spaces(&job.description).contains(&normalize_spaces(salary)) {
            rejected.push(format!("salary \"{salary}\" (not found verbatim in the posting)"));
        } else if jd.salary.is_none() {
            jd.salary = Some(salary.clone());
            accepted.push("salary (verbatim)".into());
        }
    }

    // --- Work mode / employment type ---------------------------------------
    if jd.work_arrangement == "unknown" {
        let backed = match raw.work_mode.as_str() {
            "remote" => lower.contains("remote") || lower.contains("work from home"),
            "hybrid" => lower.contains("hybrid"),
            "onsite" => ["on-site", "onsite", "on site", "in-office", "in office", "work from office"].iter().any(|k| lower.contains(k)),
            _ => false,
        };
        if backed {
            jd.work_arrangement = raw.work_mode.clone();
            accepted.push("work mode".into());
        } else if ["remote", "hybrid", "onsite"].contains(&raw.work_mode.as_str()) {
            rejected.push(format!("work mode \"{}\" (no supporting wording)", raw.work_mode));
        }
    }
    if jd.employment_type.is_none() {
        if let Some(kind) = &raw.employment_type {
            if lower.contains(&kind.to_lowercase()) {
                jd.employment_type = Some(kind.clone());
                accepted.push("employment type".into());
            }
        }
    }

    // --- Responsibilities: rules keep verbatim lines; AI fills gaps ----------
    if jd.responsibilities.is_empty() && !raw.responsibilities.is_empty() {
        jd.responsibilities = raw.responsibilities.clone();
        accepted.push("responsibilities (AI summary; no responsibilities section found)".into());
    }

    // --- Domain: only when the posting uses identifying wording -------------
    if let Some(domain) = &raw.domain {
        let phrases = domain_phrases(domain);
        let known_in_text = detect_domains(&text);
        let supported = if phrases.is_empty() {
            contains_term(&lower, &domain.to_lowercase())
        } else {
            known_in_text.iter().any(|d| d.eq_ignore_ascii_case(domain))
        };
        if supported && !jd.domains.iter().any(|d| d.eq_ignore_ascii_case(domain)) {
            jd.domains.push(domain.clone());
            accepted.push(format!("domain: {domain}"));
        }
    }

    // --- Keywords found in the posting ----------------------------------------
    for keyword in &raw.keywords {
        if jd.keywords.len() >= 30 {
            break;
        }
        if contains_term(&lower, &keyword.to_lowercase()) && !jd.keywords.iter().any(|k| k.eq_ignore_ascii_case(keyword)) {
            jd.keywords.push(keyword.clone());
        }
    }

    jd.method = "ai_assisted".into();
    jd.ai = Some(AiJdNotes {
        provider: "ollama".into(),
        model: model.to_string(),
        prompt_version: PROMPT_VERSION.into(),
        summary: raw.summary,
        seniority: raw.seniority,
        domain: raw.domain,
        required_skills: ai_required,
        preferred_skills: ai_preferred,
        responsibilities: raw.responsibilities,
        education: raw.education,
        certifications: raw.certifications,
        required_years: raw.required_years,
        concerns: raw.concerns,
        ambiguities: raw.ambiguities,
        accepted,
        rejected,
        reused: false,
    });
    jd
}

/// Re-apply a stored AI extraction (same posting text, model and prompt
/// version) to a fresh rules analysis without calling Ollama again.
pub fn reapply(jd: JdAnalysis, stored: &AiJdNotes, job: &Job) -> JdAnalysis {
    let raw = RawJdExtraction {
        summary: stored.summary.clone(),
        seniority: stored.seniority.clone(),
        domain: stored.domain.clone(),
        required_skills: stored.required_skills.clone(),
        preferred_skills: stored.preferred_skills.clone(),
        responsibilities: stored.responsibilities.clone(),
        required_years: stored.required_years,
        education: stored.education.clone(),
        certifications: stored.certifications.clone(),
        employment_type: None,
        work_mode: "unknown".into(),
        salary: None,
        keywords: Vec::new(),
        concerns: stored.concerns.clone(),
        ambiguities: stored.ambiguities.clone(),
    };
    let mut merged = merge(jd, raw, job, &stored.model);
    if let Some(ai) = merged.ai.as_mut() {
        ai.reused = true;
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::analysis::analyze_jd;
    use chrono::Utc;
    use uuid::Uuid;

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

    const JD: &str = "We are a payments company.\nYou will build APIs in Rust and run them on Kubernetes.\nYou need 4+ years of backend experience and Kafka.\nPay: INR 30-40 LPA. Hybrid, 3 days in office.";

    #[test]
    fn parses_lenient_output() {
        let value = json!({
            "summary": "Backend role", "seniority": "Senior", "domain": "null",
            "required_skills": ["Rust", "Kafka", "Rust"], "preferred_skills": "Go, Kubernetes",
            "responsibilities": ["Build APIs"], "required_years": "4+",
            "concerns": [], "ambiguities": []
        });
        let raw = parse(&value).unwrap();
        assert_eq!(raw.seniority, "senior");
        assert_eq!(raw.domain, None);
        assert_eq!(raw.required_skills, vec!["Rust", "Kafka"]);
        assert_eq!(raw.preferred_skills, vec!["Go", "Kubernetes"]);
        assert_eq!(raw.required_years, Some(4.0));
        assert!(parse(&json!({})).is_err());
        assert!(parse(&json!([1])).is_err());
    }

    #[test]
    fn merge_drops_claims_not_in_the_posting() {
        let j = job("Backend Engineer", JD);
        let rules = analyze_jd(&j, &[]);
        let raw = RawJdExtraction {
            summary: "Backend payments role".into(),
            seniority: "senior".into(),
            domain: Some("Fintech / Financial services".into()),
            required_skills: vec!["Rust".into(), "Kafka".into(), "Scala".into()],
            preferred_skills: vec!["Kubernetes".into()],
            required_years: Some(6.0),
            salary: Some("USD 200,000".into()),
            work_mode: "hybrid".into(),
            ..Default::default()
        };
        let jd = merge(rules, raw, &j, "test-model");
        assert_eq!(jd.method, "ai_assisted");
        let ai = jd.ai.as_ref().unwrap();
        // Scala is not in the posting: rejected, never required.
        assert!(!jd.required_skills.iter().any(|s| s == "Scala"));
        assert!(ai.rejected.iter().any(|r| r.contains("Scala")));
        // Invented salary rejected; 6 years not stated (posting says 4+).
        assert!(ai.rejected.iter().any(|r| r.contains("salary")));
        assert_ne!(jd.experience.min_years, Some(6.0));
        // Hybrid is backed by the text.
        assert_eq!(jd.work_arrangement, "hybrid");
        assert!(jd.domains.iter().any(|d| d.starts_with("Fintech")));
        assert!(jd.skill_sources.iter().all(|s| ["rules", "ai", "both"].contains(&s.source.as_str())));
    }

    #[test]
    fn years_and_budget_helpers() {
        assert!(years_in_text(4.0, "you need 4+ years of backend experience"));
        assert!(years_in_text(3.0, "3-5 yrs experience"));
        assert!(!years_in_text(6.0, "you need 4+ years"));
        assert_eq!(description_budget(8192, 768), (8192 - 768 - 700) * 3);
        assert_eq!(description_budget(2048, 2048), 1_500);
    }

    #[test]
    fn prompt_contains_no_career_data_and_is_bounded() {
        let long = "x".repeat(50_000);
        let message = build_user_message(&job("Engineer", &long), 6_000);
        assert!(message.chars().count() < 6_600);
        assert!(!message.contains("candidate"));
    }
}
