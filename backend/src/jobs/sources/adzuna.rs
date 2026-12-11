//! Adzuna Search API (free developer key; credentials required).
//!
//! Docs: https://developer.adzuna.com/docs/search (auth: `app_id` + `app_key`
//! query parameters).
//!
//! - `GET https://api.adzuna.com/v1/api/jobs/{country}/search/{page}`
//!   `?app_id&app_key&results_per_page&what&content-type=application/json`
//!   with `country` = `ADZUNA_COUNTRY` (default `in`, India-wide).
//! - Response fields used: `results[]` with `id`, `title`, `description`,
//!   `company.display_name`, `location.display_name`, `location.area[]`,
//!   `created`, `redirect_url`, `salary_min`, `salary_max`,
//!   `salary_is_predicted`, `contract_time`, `contract_type`.
//!
//! The docs pages refused automated access during implementation, so field
//! names follow Adzuna's published API reference and are parsed leniently
//! (every field optional). The source only counts as live after a real
//! successful sync. Predicted salaries (`salary_is_predicted` = 1) are
//! Adzuna estimates and are NOT stored as the job's salary.

use serde_json::{Value, json};

use super::{
    BoardFetch, Draft, FeedQuery, ParseOutcome, SourceContext, SourceError, date_from_iso, finalize,
    int_field, pretty_job_type, rejected_not_object, str_field, strings_of,
};
use crate::jobs::{JobInput, text::html_to_text};

pub const ID: &str = "adzuna";
pub const NAME: &str = "Adzuna";
const DEFAULT_BASE_URL: &str = "https://api.adzuna.com/v1/api/jobs";
pub const CREDENTIALS: &[&str] = &["ADZUNA_APP_ID", "ADZUNA_APP_KEY"];
/// Conservative page size (quota-friendly).
const MAX_RESULTS: usize = 50;

fn env(key: &str) -> Option<String> {
    std::env::var(key).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

pub fn configured() -> bool {
    env("ADZUNA_APP_ID").is_some() && env("ADZUNA_APP_KEY").is_some()
}

/// `1`, `"1"` or `true` → predicted.
fn predicted(job: &Value) -> bool {
    match job.get("salary_is_predicted") {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64() == Some(1),
        Some(Value::String(s)) => s.trim() == "1" || s.eq_ignore_ascii_case("true"),
        _ => false,
    }
}

pub fn parse_job(job: &Value, country: &str) -> ParseOutcome {
    if !job.is_object() {
        return ParseOutcome::Rejected(rejected_not_object());
    }
    let id = str_field(job, "id");
    let company = job.get("company").and_then(|c| str_field(c, "display_name")).unwrap_or_default();
    let location = job.get("location");
    let area = strings_of(location.and_then(|l| l.get("area")));
    let display = location.and_then(|l| str_field(l, "display_name"));
    let is_predicted = predicted(job);
    let (salary_min, salary_max) = if is_predicted {
        (None, None)
    } else {
        (int_field(job, "salary_min"), int_field(job, "salary_max"))
    };
    let salary_currency = (salary_min.is_some() || salary_max.is_some()).then(|| if country == "in" { "INR" } else { "" }.to_string()).filter(|c| !c.is_empty());
    let salary_text = match (salary_min, salary_max) {
        (Some(a), Some(b)) if a != b => Some(format!("{a}–{b}{} per year", salary_currency.as_deref().map(|c| format!(" {c}")).unwrap_or_default())),
        (Some(a), _) | (None, Some(a)) => Some(format!("{a}{} per year", salary_currency.as_deref().map(|c| format!(" {c}")).unwrap_or_default())),
        _ => None,
    };
    let employment = match (str_field(job, "contract_time"), str_field(job, "contract_type")) {
        (Some(t), Some(c)) => Some(format!("{}, {}", pretty_job_type(&t), pretty_job_type(&c))),
        (Some(t), None) => Some(pretty_job_type(&t)),
        (None, Some(c)) => Some(pretty_job_type(&c)),
        _ => None,
    };
    let url = str_field(job, "redirect_url");
    let draft = Draft {
        external_id: id.clone(),
        job: JobInput {
            company,
            title: str_field(job, "title").map(|t| html_to_text(&t)).unwrap_or_default(),
            // Keep the original location text; the area path (country → state
            // → city) is appended when the display name lacks it.
            location: match (display, area.is_empty()) {
                (Some(d), true) => Some(d),
                (Some(d), false) if area.iter().any(|a| d.contains(a.as_str())) => Some(d),
                (Some(d), false) => Some(format!("{d} ({})", area.join(", "))),
                (None, false) => Some(area.iter().rev().cloned().collect::<Vec<_>>().join(", ")),
                (None, true) => None,
            },
            employment_type: employment,
            salary_text,
            salary_min,
            salary_max,
            salary_currency,
            source_job_id: id,
            job_url: url.clone(),
            description: Some(str_field(job, "description").map(|d| html_to_text(&d)).unwrap_or_default()),
            posted_at: date_from_iso(str_field(job, "created")),
            ..Default::default()
        },
        apply_url: url,
        metadata: json!({
            "attribution": NAME,
            "country": country,
            "area": area,
            "created": str_field(job, "created"),
            "salary_is_predicted": is_predicted,
            "category": job.get("category").and_then(|c| str_field(c, "label")),
            "snippet_only": true,
        }),
        ..Default::default()
    };
    finalize(ID, "", draft).into()
}

pub async fn fetch(ctx: &SourceContext, query: &FeedQuery) -> Result<BoardFetch, SourceError> {
    let (Some(app_id), Some(app_key)) = (env("ADZUNA_APP_ID"), env("ADZUNA_APP_KEY")) else {
        return Err(SourceError::unsupported("Adzuna needs ADZUNA_APP_ID and ADZUNA_APP_KEY in backend/.env"));
    };
    let country = env("ADZUNA_COUNTRY").map(|c| c.to_ascii_lowercase()).unwrap_or_else(|| "in".into());
    if !country.chars().all(|c| c.is_ascii_lowercase()) || country.len() != 2 {
        return Err(SourceError::invalid_board("ADZUNA_COUNTRY must be a two-letter country code such as `in`"));
    }
    let mut url = format!(
        "{}/{country}/search/1?app_id={}&app_key={}&results_per_page={}&content-type=application/json",
        ctx.base_url(ID, DEFAULT_BASE_URL),
        super::encode_query(&app_id),
        super::encode_query(&app_key),
        query.limit.clamp(1, MAX_RESULTS),
    );
    let what = query.keywords.join(" ");
    if !what.trim().is_empty() {
        url.push_str(&format!("&what={}", super::encode_query(what.trim())));
    }
    let data = ctx.get_json(&url).await?;
    let results = data
        .get("results")
        .and_then(Value::as_array)
        .ok_or_else(|| SourceError::invalid_response("Adzuna response did not contain a `results` list"))?;
    let mut fetch = BoardFetch::new(ID, "");
    fetch.pages = 1;
    fetch.raw_count = results.len();
    for job in results {
        fetch.push(parse_job(job, &country));
    }
    Ok(fetch)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(predicted: Value) -> Value {
        json!({
            "id": "4567891234", "title": "Senior <strong>Rust</strong> Engineer",
            "description": "Work on distributed systems…",
            "company": {"display_name": "Acme Tech"},
            "location": {"display_name": "Bangalore, Karnataka", "area": ["India", "Karnataka", "Bangalore"]},
            "created": "2026-12-09T08:15:00Z", "redirect_url": "https://www.adzuna.in/land/ad/4567891234",
            "salary_min": 2400000, "salary_max": 3600000, "salary_is_predicted": predicted,
            "contract_time": "full_time", "contract_type": "permanent"
        })
    }

    #[test]
    fn parses_job_and_keeps_publication_date() {
        let ParseOutcome::Accepted(p) = parse_job(&sample(json!("0")), "in") else { panic!("not accepted") };
        assert_eq!(p.job.title, "Senior Rust Engineer");
        assert_eq!(p.job.company, "Acme Tech");
        assert_eq!(p.job.location.as_deref(), Some("Bangalore, Karnataka"));
        assert_eq!(p.job.posted_at.map(|d| d.to_string()).as_deref(), Some("2026-12-09"));
        assert_eq!(p.job.salary_min, Some(2_400_000));
        assert_eq!(p.job.salary_currency.as_deref(), Some("INR"));
        assert_eq!(p.job.employment_type.as_deref(), Some("Full-time, Permanent"));
    }

    #[test]
    fn predicted_salary_is_not_stored() {
        for flag in [json!(1), json!("1"), json!(true)] {
            let ParseOutcome::Accepted(p) = parse_job(&sample(flag), "in") else { panic!() };
            assert_eq!(p.job.salary_min, None);
            assert_eq!(p.job.salary_text, None);
        }
    }
}
