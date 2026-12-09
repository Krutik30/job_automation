//! Jobicy public remote-jobs API (free, no key).
//!
//! `GET https://jobicy.com/api/v2/remote-jobs?count=<1-100>&tag=<term>`
//!
//! Terms: Jobicy asks API users to credit Jobicy and link to the original
//! listing, and not to poll aggressively. The listing `url` (Jobicy page) is
//! kept as both posting and application URL.

use serde_json::{Value, json};

use super::{
    BoardFetch, Draft, FeedQuery, ParseOutcome, SourceContext, SourceError, date_from_iso,
    finalize, int_field, pretty_job_type, rejected_not_object, str_field, strings_of,
};
use crate::jobs::{JobInput, text::html_to_text};

pub const ID: &str = "jobicy";
pub const NAME: &str = "Jobicy";
const DEFAULT_BASE_URL: &str = "https://jobicy.com/api/v2/remote-jobs";

pub fn parse_job(job: &Value) -> ParseOutcome {
    if !job.is_object() {
        return ParseOutcome::Rejected(rejected_not_object());
    }
    let id = str_field(job, "id");
    let url = str_field(job, "url");
    let job_types = strings_of(job.get("jobType"));
    let industries = strings_of(job.get("jobIndustry"));

    let min = int_field(job, "annualSalaryMin").filter(|v| *v > 0);
    let max = int_field(job, "annualSalaryMax").filter(|v| *v > 0);
    let currency = str_field(job, "salaryCurrency");
    let salary_text = match (min, max) {
        (Some(a), Some(b)) => Some(format!("{} {a} - {b} / year", currency.clone().unwrap_or_default())),
        (Some(a), None) => Some(format!("{} {a}+ / year", currency.clone().unwrap_or_default())),
        _ => None,
    }
    .map(|s| s.trim().to_string());

    let description = str_field(job, "jobDescription")
        .or_else(|| str_field(job, "jobExcerpt"))
        .map(|d| html_to_text(&d))
        .unwrap_or_default();

    let draft = Draft {
        external_id: id.clone(),
        job: JobInput {
            company: str_field(job, "companyName").unwrap_or_default(),
            title: str_field(job, "jobTitle")
                .map(|t| crate::jobs::text::decode_entities(&t))
                .unwrap_or_default(),
            location: str_field(job, "jobGeo"),
            work_arrangement: Some("remote".into()),
            employment_type: (!job_types.is_empty())
                .then(|| job_types.iter().map(|t| pretty_job_type(t)).collect::<Vec<_>>().join(", ")),
            salary_text,
            salary_min: min,
            salary_max: max,
            salary_currency: currency,
            source_job_id: id,
            job_url: url.clone(),
            description: Some(description),
            posted_at: date_from_iso(str_field(job, "pubDate")),
            ..Default::default()
        },
        apply_url: url,
        department: industries.first().map(|i| crate::jobs::text::decode_entities(i)),
        metadata: json!({
            "attribution": NAME,
            "industries": industries,
            "job_level": str_field(job, "jobLevel"),
            "slug": str_field(job, "jobSlug"),
            "pub_date": str_field(job, "pubDate"),
        }),
        ..Default::default()
    };
    finalize(ID, "", draft).into()
}

pub async fn fetch(ctx: &SourceContext, query: &FeedQuery) -> Result<BoardFetch, SourceError> {
    let base = ctx.base_url(ID, DEFAULT_BASE_URL);
    let mut url = format!("{base}?count={}", query.limit.clamp(1, 100));
    if let Some(term) = query.single_keyword() {
        url.push_str(&format!("&tag={}", super::encode_query(&term)));
    }
    let data = ctx.get_json(&url).await?;

    let mut fetch = BoardFetch::new(ID, "");
    fetch.pages = 1;
    match data.get("jobs").and_then(Value::as_array) {
        Some(jobs) => {
            fetch.raw_count = jobs.len();
            for job in jobs {
                fetch.push(parse_job(job));
            }
        }
        None => {
            // Jobicy answers a search with no matches without a `jobs` list.
            let message = str_field(&data, "message")
                .or_else(|| str_field(&data, "friendlyNotice"))
                .unwrap_or_else(|| "no jobs list in response".into());
            if data.is_object() {
                fetch.warnings.push(format!("Jobicy returned no jobs: {message}"));
            } else {
                return Err(SourceError::invalid_response("Jobicy response was not a JSON object"));
            }
        }
    }
    Ok(fetch)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!("../../../tests/fixtures/jobicy.json");

    #[test]
    fn parses_fixture() {
        let data: Value = serde_json::from_str(FIXTURE).unwrap();
        let mut fetch = BoardFetch::new(ID, "");
        for job in data["jobs"].as_array().unwrap() {
            fetch.push(parse_job(job));
        }
        assert_eq!(fetch.postings.len(), 2);
        assert_eq!(fetch.rejected.len(), 1);

        let p = &fetch.postings[0];
        assert_eq!(p.job.title, "Senior Rust & Go Engineer");
        assert_eq!(p.job.company, "Fixture Co Beta");
        assert_eq!(p.job.salary_min, Some(120000));
        assert_eq!(p.job.salary_text.as_deref(), Some("USD 120000 - 150000 / year"));
        assert_eq!(p.job.employment_type.as_deref(), Some("Full-time"));
        assert_eq!(p.department.as_deref(), Some("Software Engineering"));

        // jobType / jobIndustry given as plain strings.
        let second = &fetch.postings[1];
        assert_eq!(second.job.employment_type.as_deref(), Some("Contract"));
        assert_eq!(second.job.salary_min, None);
        assert_eq!(second.job.salary_text, None);
    }
}
