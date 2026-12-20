//! Part 1 — Job collection & intelligence.

// The former `ai` module (optional Anthropic API fallback) was removed in
// Milestone 2: job descriptions and career data are only processed by the
// local Ollama instance.
pub mod analysis;
pub mod catalog;
pub mod dedup;
pub mod discovery;
pub mod discovery_metrics;
pub mod duplicates;
pub mod extract;
pub mod fit;
pub mod freshness;
pub mod intelligence;
pub mod jd_extract;
pub mod locations;
pub mod matching;
pub mod netguard;
pub mod ollama;
pub mod profiles;
pub mod region;
pub mod scope;
pub mod search;
pub mod skills;
pub mod sources;
pub mod synonyms;
pub mod text;
pub mod web;
pub mod worker;

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::FromRow;
use uuid::Uuid;

pub const JOB_STATUSES: &[&str] = &[
    "new",
    "awaiting_review",
    "reviewed",
    "shortlisted",
    "rejected",
    "applied",
];

pub const WORK_ARRANGEMENTS: &[&str] = &["remote", "hybrid", "onsite", "unknown"];

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Job {
    pub id: Uuid,
    pub company: String,
    pub title: String,
    pub location: Option<String>,
    pub work_arrangement: String,
    pub employment_type: Option<String>,
    pub salary_text: Option<String>,
    pub salary_min: Option<i64>,
    pub salary_max: Option<i64>,
    pub salary_currency: Option<String>,
    pub source: String,
    pub source_job_id: Option<String>,
    pub job_url: Option<String>,
    pub description: String,
    pub status: String,
    pub decision_notes: Option<String>,
    pub notes: Option<String>,
    pub posted_at: Option<NaiveDate>,
    pub reviewed_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Row used by the inbox list (no full description).
#[derive(Debug, Serialize, FromRow)]
pub struct JobListItem {
    pub id: Uuid,
    pub company: String,
    pub title: String,
    pub location: Option<String>,
    pub work_arrangement: String,
    pub employment_type: Option<String>,
    pub salary_text: Option<String>,
    pub source: String,
    pub job_url: Option<String>,
    pub status: String,
    pub posted_at: Option<NaiveDate>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub description_preview: String,
    pub fit_score: Option<i16>,
    pub fit_label: Option<String>,
    pub analysis_method: Option<String>,
    pub analyzed_at: Option<DateTime<Utc>>,
    /// Employer / source application URL (falls back to `job_url` in the UI).
    pub apply_url: Option<String>,
    /// not_requested | pending | running | completed | failed
    pub analysis_status: String,
    pub analysis_error: Option<String>,
    pub analysis_model: Option<String>,
    /// Demonstrated skills (JSON array of strings).
    pub matching_skills: Option<Value>,
    /// Required skills without saved evidence (JSON array of strings).
    pub missing_skills: Option<Value>,
    pub match_explanation: Option<String>,
    // --- Milestone 2 -----------------------------------------------------
    pub analysis_requested_at: Option<DateTime<Utc>>,
    pub analysis_started_at: Option<DateTime<Utc>>,
    pub analysis_finished_at: Option<DateTime<Utc>>,
    /// new | active | possibly_expired | expired | reposted | closed
    pub freshness: String,
    pub freshness_reason: String,
    pub first_seen_at: DateTime<Utc>,
    pub last_seen_at: Option<DateTime<Utc>>,
    pub last_verified_at: Option<DateTime<Utc>>,
    pub reposted_at: Option<DateTime<Utc>>,
    pub lifecycle_override: Option<String>,
    /// Number of source postings linked to this canonical job.
    pub source_count: i64,
    /// json_ld | html_text (web discovery); None for API sources.
    pub extraction_method: Option<String>,
    /// high | low (low = no structured data; check the details).
    pub extraction_confidence: Option<String>,
    /// Job Fit confidence (high | medium | low) of the stored analysis.
    pub fit_confidence: Option<String>,
    // --- Milestone 3 -----------------------------------------------------
    pub salary_min: Option<i64>,
    pub salary_max: Option<i64>,
    pub salary_currency: Option<String>,
    /// Closing date published by the source (never inferred).
    pub expires_at: Option<DateTime<Utc>>,
    /// Years required by the job, from the JD analysis (null = not stated / not analyzed).
    pub experience_min: Option<f64>,
    pub experience_max: Option<f64>,
    /// JSON array of required skills from the JD analysis.
    pub required_skills: Option<Value>,
    /// Search profiles that found this job.
    pub profile_names: Option<Vec<String>>,
    /// 1 strong · 2 good · 3 partial (stretch) · 4 low · 5 not scored.
    pub match_tier: i32,
    // --- India / Global and duplicates -----------------------------------
    /// india | remote_india | hybrid_india | global_remote | country |
    /// unknown; `null` = not classified yet.
    pub region: Option<String>,
    pub country_code: Option<String>,
    /// Geographic eligibility as stated or inferred ("Remote — US only").
    pub eligibility: Option<String>,
    /// Set when you confirmed this job duplicates another one.
    pub duplicate_of: Option<Uuid>,
    /// Pending "possible duplicate" suggestions involving this job.
    pub possible_duplicates: i64,
}

/// Input for creating/updating a job. Also used as the "draft" returned by
/// URL extraction and board import previews.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct JobInput {
    #[serde(default)]
    pub company: String,
    #[serde(default)]
    pub title: String,
    pub location: Option<String>,
    pub work_arrangement: Option<String>,
    pub employment_type: Option<String>,
    pub salary_text: Option<String>,
    pub salary_min: Option<i64>,
    pub salary_max: Option<i64>,
    pub salary_currency: Option<String>,
    pub source: Option<String>,
    pub source_job_id: Option<String>,
    pub job_url: Option<String>,
    pub description: Option<String>,
    pub notes: Option<String>,
    pub posted_at: Option<NaiveDate>,
}

/// Validated, cleaned job input ready for persistence.
#[derive(Debug, Clone)]
pub struct CleanJob {
    pub company: String,
    pub title: String,
    pub location: Option<String>,
    pub work_arrangement: String,
    pub employment_type: Option<String>,
    pub salary_text: Option<String>,
    pub salary_min: Option<i64>,
    pub salary_max: Option<i64>,
    pub salary_currency: Option<String>,
    pub source: String,
    pub source_job_id: Option<String>,
    pub job_url: Option<String>,
    pub url_normalized: Option<String>,
    pub fingerprint: String,
    pub description: String,
    pub notes: Option<String>,
    pub posted_at: Option<NaiveDate>,
}

pub fn clean_opt(value: Option<String>) -> Option<String> {
    value.and_then(|v| {
        let trimmed = v.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

fn truncate_chars(value: &str, max: usize) -> String {
    value.chars().take(max).collect()
}

impl JobInput {
    pub fn clean(self) -> Result<CleanJob, String> {
        let company = self.company.trim().to_string();
        let title = self.title.trim().to_string();

        if company.is_empty() {
            return Err("Company is required".into());
        }
        if title.is_empty() {
            return Err("Job title is required".into());
        }
        if company.chars().count() > 200 {
            return Err("Company must not exceed 200 characters".into());
        }
        if title.chars().count() > 250 {
            return Err("Job title must not exceed 250 characters".into());
        }

        let job_url = clean_opt(self.job_url);
        if let Some(url) = &job_url {
            let lower = url.to_ascii_lowercase();
            if !lower.starts_with("http://") && !lower.starts_with("https://") {
                return Err("Job URL must start with http:// or https://".into());
            }
        }

        let work_arrangement = clean_opt(self.work_arrangement)
            .map(|v| v.to_ascii_lowercase().replace(['-', ' '], ""))
            .map(|v| if v == "onsite" || v == "inoffice" || v == "office" { "onsite".to_string() } else { v })
            .filter(|v| WORK_ARRANGEMENTS.contains(&v.as_str()))
            .unwrap_or_else(|| "unknown".to_string());

        if let (Some(min), Some(max)) = (self.salary_min, self.salary_max) {
            if max < min {
                return Err("Maximum salary must be greater than or equal to minimum salary".into());
            }
        }
        if self.salary_min.is_some_and(|v| v < 0) || self.salary_max.is_some_and(|v| v < 0) {
            return Err("Salary values must be positive".into());
        }

        let source = clean_opt(self.source)
            .map(|s| truncate_chars(&s.to_ascii_lowercase(), 50))
            .unwrap_or_else(|| "manual".to_string());

        let location = clean_opt(self.location).map(|v| truncate_chars(&v, 250));
        let url_normalized = job_url.as_deref().map(normalize_url);
        let fingerprint = fingerprint(&company, &title);

        Ok(CleanJob {
            company,
            title,
            location,
            work_arrangement,
            employment_type: clean_opt(self.employment_type).map(|v| truncate_chars(&v, 60)),
            salary_text: clean_opt(self.salary_text).map(|v| truncate_chars(&v, 200)),
            salary_min: self.salary_min,
            salary_max: self.salary_max,
            salary_currency: clean_opt(self.salary_currency)
                .map(|v| truncate_chars(&v.to_ascii_uppercase(), 10)),
            source,
            source_job_id: clean_opt(self.source_job_id).map(|v| truncate_chars(&v, 200)),
            job_url,
            url_normalized,
            fingerprint,
            description: self.description.unwrap_or_default().trim().to_string(),
            notes: clean_opt(self.notes),
            posted_at: self.posted_at,
        })
    }
}

const COMPANY_SUFFIXES: &[&str] = &[
    "inc", "llc", "ltd", "limited", "pvt", "private", "corp", "corporation", "co", "gmbh",
    "plc", "sa", "ag", "bv", "llp", "company",
];

fn normalize_words(value: &str) -> Vec<String> {
    value
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// Stable fingerprint used for duplicate detection: normalized company + title.
pub fn fingerprint(company: &str, title: &str) -> String {
    let company_words: Vec<String> = normalize_words(company)
        .into_iter()
        .filter(|w| !COMPANY_SUFFIXES.contains(&w.as_str()))
        .collect();
    let title_words = normalize_words(title);
    format!("{}|{}", company_words.join(" "), title_words.join(" "))
}

/// Query parameters that identify a posting and must be preserved.
const IDENTIFYING_PARAMS: &[&str] = &[
    "gh_jid", "currentjobid", "jk", "jobid", "job_id", "id", "vjk", "jobpostingid", "req", "reqid",
];

/// Normalize a URL for duplicate detection: lowercase scheme/host, drop
/// fragment, drop tracking parameters, drop trailing slash.
pub fn normalize_url(url: &str) -> String {
    let url = url.trim();
    let without_fragment = url.split('#').next().unwrap_or(url);
    let (base, query) = match without_fragment.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (without_fragment, None),
    };

    let base = match base.split_once("://") {
        Some((scheme, rest)) => {
            let (host, path) = match rest.find('/') {
                Some(i) => (&rest[..i], &rest[i..]),
                None => (rest, ""),
            };
            let host = host.to_ascii_lowercase();
            let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
            format!("{}://{}{}", scheme.to_ascii_lowercase(), host, path.trim_end_matches('/'))
        }
        None => base.trim_end_matches('/').to_string(),
    };

    let mut kept: Vec<String> = query
        .unwrap_or("")
        .split('&')
        .filter(|pair| {
            let key = pair.split('=').next().unwrap_or("").to_ascii_lowercase();
            IDENTIFYING_PARAMS.contains(&key.as_str())
        })
        .map(|pair| pair.to_string())
        .collect();
    kept.sort();

    if kept.is_empty() {
        base
    } else {
        format!("{}?{}", base, kept.join("&"))
    }
}

/// Keep a URL from an external feed only when it is an absolute http(s)
/// URL (audit A-03: `javascript:` / `data:` links must never reach the UI).
pub fn safe_http_url(url: Option<&str>) -> Option<String> {
    let u = url?.trim();
    let lower = u.to_ascii_lowercase();
    let ok = (lower.starts_with("https://") || lower.starts_with("http://"))
        && u.len() <= 2048
        && !u.chars().any(|c| c.is_control() || c.is_whitespace());
    ok.then(|| u.to_string())
}

// User-supplied URLs are fetched only through `netguard::guarded_client`
// (private/loopback/metadata addresses refused; audit A-01).

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_ignores_company_suffix_and_punctuation() {
        assert_eq!(
            fingerprint("Acme, Inc.", "Senior Software Engineer (Backend)"),
            fingerprint("ACME", "senior software engineer - backend")
        );
    }

    #[test]
    fn feed_urls_must_be_http() {
        assert_eq!(safe_http_url(Some(" https://x.example/apply ")).as_deref(), Some("https://x.example/apply"));
        assert_eq!(safe_http_url(Some("javascript:alert(1)")), None);
        assert_eq!(safe_http_url(Some("JaVaScRiPt:alert(1)")), None);
        assert_eq!(safe_http_url(Some("data:text/html,<script>")), None);
        assert_eq!(safe_http_url(Some("https://x.example/a b")), None);
        assert_eq!(safe_http_url(None), None);
    }

    #[test]
    fn normalize_url_drops_tracking() {
        assert_eq!(
            normalize_url("https://WWW.Example.com/jobs/123/?utm_source=x&gh_jid=55#apply"),
            "https://example.com/jobs/123?gh_jid=55"
        );
    }
}
