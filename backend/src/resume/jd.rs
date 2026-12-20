//! Job description analysis for resume tailoring.
//!
//! The rules analyzer (`jobs::analysis`) always runs and is the fallback.
//! Ollama refines it into a richer profile (role, seniority, mandatory vs
//! desirable requirements, domain, expected achievements).

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::jobs::{
    Job, analysis,
    matching::extract_json,
    ollama::{self, OllamaConfig, OllamaError},
    text::truncate,
};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct JdProfile {
    pub target_role: String,
    /// intern | junior | mid | senior | lead | staff | principal | manager | director | not_specified
    pub seniority: String,
    /// backend | full_stack | frontend | data | devops | mobile | ml | qa | lead | software
    pub role_family: String,
    pub summary: String,
    pub required_skills: Vec<String>,
    pub preferred_skills: Vec<String>,
    pub responsibilities: Vec<String>,
    pub required_experience: Option<String>,
    pub min_years: Option<f32>,
    pub technologies: Vec<String>,
    pub domain_knowledge: Vec<String>,
    pub keywords: Vec<String>,
    pub expected_achievements: Vec<String>,
    pub mandatory_qualifications: Vec<String>,
    pub desirable_qualifications: Vec<String>,
    /// ai | rules
    pub source: String,
    pub model: Option<String>,
}

/// Role family from a title, used to choose the resume positioning.
pub fn role_family(title: &str) -> String {
    let t = format!(" {} ", title.to_lowercase().replace(['-', '/', ',', '(', ')'], " "));
    let has = |k: &str| t.contains(k);
    let family = if has(" full stack ") || has(" fullstack ") {
        "full_stack"
    } else if has(" data engineer") || has(" data platform") || has(" etl ") || has(" analytics engineer") {
        "data"
    } else if has(" machine learning ") || has(" ml ") || has(" ai engineer") || has(" data scientist") {
        "ml"
    } else if has(" devops ") || has(" sre ") || has(" site reliability ") || has(" platform engineer") || has(" infrastructure ") {
        "devops"
    } else if has(" frontend ") || has(" front end ") || has(" ui engineer") || has(" react ") {
        "frontend"
    } else if has(" backend ") || has(" back end ") || has(" api ") {
        "backend"
    } else if has(" ios ") || has(" android ") || has(" mobile ") {
        "mobile"
    } else if has(" qa ") || has(" test ") || has(" quality ") || has(" sdet ") {
        "qa"
    } else if has(" tech lead ") || has(" technical lead ") || has(" engineering manager ") || has(" team lead ") {
        "lead"
    } else {
        "software"
    };
    family.to_string()
}

/// Deterministic JD profile from the rules analyzer.
pub fn from_rules(job: &Job, extra_skills: &[String]) -> JdProfile {
    let a = analysis::analyze_jd(job, extra_skills);
    let (mandatory, desirable): (Vec<String>, Vec<String>) = a.qualifications.iter().cloned().partition(|q| {
        let l = q.to_lowercase();
        !(l.contains("preferred") || l.contains("plus") || l.contains("nice to have") || l.contains("bonus"))
    });
    JdProfile {
        target_role: job.title.clone(),
        seniority: a.seniority.clone(),
        role_family: role_family(&job.title),
        summary: a.summary.clone(),
        required_skills: a.required_skills.clone(),
        preferred_skills: a.preferred_skills.clone(),
        responsibilities: a.responsibilities.clone(),
        required_experience: a.experience.statements.first().cloned(),
        min_years: a.experience.min_years,
        technologies: a.technologies.clone(),
        domain_knowledge: Vec::new(),
        keywords: a.keywords.clone(),
        expected_achievements: Vec::new(),
        mandatory_qualifications: mandatory,
        desirable_qualifications: desirable,
        source: "rules".into(),
        model: None,
    }
}

pub fn schema() -> Value {
    let strings = json!({ "type": "array", "items": { "type": "string" } });
    json!({
        "type": "object",
        "properties": {
            "target_role": { "type": "string" },
            "seniority": { "type": "string", "enum": ["intern", "junior", "mid", "senior", "lead", "staff", "principal", "manager", "director", "not_specified"] },
            "role_family": { "type": "string", "enum": ["backend", "full_stack", "frontend", "data", "devops", "mobile", "ml", "qa", "lead", "software"] },
            "summary": { "type": "string" },
            "required_skills": strings,
            "preferred_skills": strings,
            "responsibilities": strings,
            "required_experience": { "type": "string" },
            "min_years": { "type": ["number", "null"] },
            "technologies": strings,
            "domain_knowledge": strings,
            "keywords": strings,
            "expected_achievements": strings,
            "mandatory_qualifications": strings,
            "desirable_qualifications": strings
        },
        "required": [
            "target_role", "seniority", "role_family", "summary", "required_skills",
            "preferred_skills", "responsibilities", "technologies", "keywords",
            "mandatory_qualifications", "desirable_qualifications"
        ]
    })
}

const SYSTEM_PROMPT: &str = "You analyze ONE job description for resume tailoring and return JSON only.\n\
Rules:\n\
1. Use only what the job description says. Do not invent requirements, pay, location or company facts.\n\
2. required_skills = must-haves (\"required\", \"must\", \"you have\", requirement lists). preferred_skills = nice-to-haves (\"preferred\", \"bonus\", \"plus\").\n\
3. Skills are short names (\"PostgreSQL\", \"REST APIs\", \"Kubernetes\", \"stakeholder communication\").\n\
4. responsibilities: what the person will do, short phrases. expected_achievements: outcomes the role is expected to deliver.\n\
5. keywords: up to 20 terms an applicant tracking system would look for, taken from the text.\n\
6. min_years: minimum years of experience requested, or null.";

pub(crate) fn strings_field(v: &Value, key: &str, max: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if let Some(items) = v.get(key).and_then(Value::as_array) {
        for item in items {
            if let Some(s) = item.as_str() {
                let s = truncate(s.trim(), 200);
                if !s.is_empty() && !out.iter().any(|o| o.eq_ignore_ascii_case(&s)) {
                    out.push(s);
                }
            }
            if out.len() >= max {
                break;
            }
        }
    }
    out
}

pub(crate) fn string_field(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .map(|s| truncate(s.trim(), 600))
        .unwrap_or_default()
}

/// Merge model output into the rules baseline; empty fields keep the
/// baseline so a weak answer never loses information.
pub fn parse(value: &Value, baseline: JdProfile, model: &str) -> Result<JdProfile, String> {
    if !value.is_object() {
        return Err("JD analysis was not a JSON object".into());
    }
    let pick_list = |key: &str, max: usize, fallback: &[String]| {
        let list = strings_field(value, key, max);
        if list.is_empty() { fallback.to_vec() } else { list }
    };
    let pick_str = |key: &str, fallback: &str| {
        let s = string_field(value, key);
        if s.is_empty() { fallback.to_string() } else { s }
    };
    let required = pick_list("required_skills", 30, &baseline.required_skills);
    let preferred: Vec<String> = pick_list("preferred_skills", 30, &baseline.preferred_skills)
        .into_iter()
        .filter(|p| !required.iter().any(|r| r.eq_ignore_ascii_case(p)))
        .collect();
    if required.is_empty() && preferred.is_empty() && string_field(value, "summary").is_empty() {
        return Err("JD analysis contained no requirements".into());
    }
    let min_years = value
        .get("min_years")
        .and_then(Value::as_f64)
        .filter(|y| *y > 0.0 && *y <= 30.0)
        .map(|y| y as f32)
        .or(baseline.min_years);
    let role_family = {
        let f = string_field(value, "role_family");
        if f.is_empty() { baseline.role_family.clone() } else { f }
    };
    Ok(JdProfile {
        target_role: pick_str("target_role", &baseline.target_role),
        seniority: pick_str("seniority", &baseline.seniority),
        role_family,
        summary: pick_str("summary", &baseline.summary),
        required_skills: required,
        preferred_skills: preferred,
        responsibilities: pick_list("responsibilities", 15, &baseline.responsibilities),
        required_experience: Some(pick_str("required_experience", baseline.required_experience.as_deref().unwrap_or("")))
            .filter(|s| !s.is_empty()),
        min_years,
        technologies: pick_list("technologies", 30, &baseline.technologies),
        domain_knowledge: pick_list("domain_knowledge", 10, &baseline.domain_knowledge),
        keywords: pick_list("keywords", 25, &baseline.keywords),
        expected_achievements: pick_list("expected_achievements", 10, &baseline.expected_achievements),
        mandatory_qualifications: pick_list("mandatory_qualifications", 10, &baseline.mandatory_qualifications),
        desirable_qualifications: pick_list("desirable_qualifications", 10, &baseline.desirable_qualifications),
        source: "ai".into(),
        model: Some(model.to_string()),
    })
}

/// Analyze with Ollama, falling back to the rules baseline on bad output.
pub async fn analyze(cfg: &OllamaConfig, job: &Job, extra_skills: &[String]) -> Result<JdProfile, OllamaError> {
    let baseline = from_rules(job, extra_skills);
    // Hybrid: the rules result is used as is when it resolved every
    // dimension (no second model call for a clear posting).
    let decision = crate::ai::policy::decide(
        crate::ai::policy::mode(),
        false,
        crate::ai::policy::jd_uncertainty(&crate::ai::policy::JdFacts {
            description: &job.description,
            required: baseline.required_skills.len(),
            preferred: baseline.preferred_skills.len(),
            responsibilities: baseline.responsibilities.len(),
            seniority_known: baseline.seniority != "not_specified",
            min_years: baseline.min_years,
            ambiguities: 0,
        }),
    );
    if !decision.calls() {
        return Ok(baseline);
    }
    let user = format!(
        "<job>\nTitle: {}\nCompany: {}\nLocation: {}\nEmployment type: {}\n\nDescription:\n{}\n</job>\n\nReturn the analysis as JSON.",
        job.title,
        job.company,
        job.location.as_deref().unwrap_or("not specified"),
        job.employment_type.as_deref().unwrap_or("not specified"),
        truncate(&job.description, 12_000)
    );
    let content = ollama::chat_json(cfg, SYSTEM_PROMPT, &user, &schema()).await?;
    let value = extract_json(&content).map_err(OllamaError::BadResponse)?;
    parse(&value, baseline, &cfg.model).map_err(OllamaError::BadResponse)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use uuid::Uuid;

    pub fn job(title: &str, description: &str) -> Job {
        Job {
            id: Uuid::nil(),
            company: "Acme".into(),
            title: title.into(),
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

    const JD: &str = "What you'll do:\n- Design and build payment APIs\n\nRequirements:\n- 5+ years of professional experience\n- Strong experience with Rust and PostgreSQL\n\nNice to have:\n- Kafka";

    #[test]
    fn rules_baseline_separates_required_and_preferred() {
        let p = from_rules(&job("Senior Backend Engineer", JD), &[]);
        assert_eq!(p.source, "rules");
        assert_eq!(p.role_family, "backend");
        assert_eq!(p.seniority, "senior");
        assert!(p.required_skills.iter().any(|s| s == "Rust"));
        assert!(p.preferred_skills.iter().any(|s| s == "Kafka"));
        assert_eq!(p.min_years, Some(5.0));
    }

    #[test]
    fn parses_model_output_and_keeps_baseline_for_missing_fields() {
        let baseline = from_rules(&job("Senior Backend Engineer", JD), &[]);
        let value = json!({
            "target_role": "Senior Backend Engineer",
            "seniority": "senior",
            "role_family": "backend",
            "summary": "Build payment APIs.",
            "required_skills": ["Rust", "PostgreSQL", "rust"],
            "preferred_skills": ["Kafka", "Rust"],
            "responsibilities": [],
            "min_years": 5,
            "technologies": ["Rust"],
            "keywords": ["payments"],
            "domain_knowledge": ["Payments"],
            "mandatory_qualifications": [],
            "desirable_qualifications": []
        });
        let p = parse(&value, baseline.clone(), "m").unwrap();
        assert_eq!(p.source, "ai");
        assert_eq!(p.required_skills, vec!["Rust", "PostgreSQL"]);
        assert_eq!(p.preferred_skills, vec!["Kafka"], "required skills are not repeated as preferred");
        assert_eq!(p.responsibilities, baseline.responsibilities, "empty list keeps baseline");
        assert_eq!(p.domain_knowledge, vec!["Payments"]);
        assert_eq!(p.model.as_deref(), Some("m"));
    }

    #[test]
    fn rejects_empty_model_output() {
        let baseline = JdProfile::default();
        assert!(parse(&json!({}), baseline.clone(), "m").is_err());
        assert!(parse(&json!([1]), baseline, "m").is_err());
    }

    #[test]
    fn role_families() {
        assert_eq!(role_family("Full-Stack Developer"), "full_stack");
        assert_eq!(role_family("Data Engineer II"), "data");
        assert_eq!(role_family("Site Reliability Engineer"), "devops");
        assert_eq!(role_family("Software Engineer"), "software");
        assert_eq!(role_family("Tech Lead"), "lead");
    }
}
