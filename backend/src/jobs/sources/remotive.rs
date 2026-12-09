//! Remotive public remote-jobs API (free, no key).
//!
//! `GET https://remotive.com/api/remote-jobs?search=<term>&limit=<n>`
//!
//! Terms: Remotive asks API users to link back to the job on Remotive,
//! credit Remotive as the source, and keep request volume low (a few calls
//! per day). Postings are delayed by Remotive. The job `url` (Remotive page)
//! is kept as both posting and application URL.

use serde_json::{Value, json};

use super::{
    BoardFetch, Draft, FeedQuery, ParseOutcome, SourceContext, SourceError, date_from_iso,
    finalize, pretty_job_type, rejected_not_object, str_field, strings_of,
};
use crate::jobs::{JobInput, text::html_to_text};

pub const ID: &str = "remotive";
pub const NAME: &str = "Remotive";
const DEFAULT_BASE_URL: &str = "https://remotive.com/api/remote-jobs";

pub fn parse_job(job: &Value) -> ParseOutcome {
    if !job.is_object() {
        return ParseOutcome::Rejected(rejected_not_object());
    }
    let id = str_field(job, "id");
    let url = str_field(job, "url");
    let tags = strings_of(job.get("tags"));
    let draft = Draft {
        external_id: id.clone(),
        job: JobInput {
            company: str_field(job, "company_name").unwrap_or_default(),
            title: str_field(job, "title").unwrap_or_default(),
            location: str_field(job, "candidate_required_location"),
            work_arrangement: Some("remote".into()),
            employment_type: str_field(job, "job_type").map(|t| pretty_job_type(&t)),
            salary_text: str_field(job, "salary"),
            source_job_id: id,
            job_url: url.clone(),
            description: Some(
                str_field(job, "description")
                    .map(|d| html_to_text(&d))
                    .unwrap_or_default(),
            ),
            posted_at: date_from_iso(str_field(job, "publication_date")),
            ..Default::default()
        },
        apply_url: url,
        department: str_field(job, "category"),
        metadata: json!({
            "attribution": NAME,
            "category": str_field(job, "category"),
            "tags": tags,
            "publication_date": str_field(job, "publication_date"),
        }),
        ..Default::default()
    };
    finalize(ID, "", draft).into()
}

pub async fn fetch(ctx: &SourceContext, query: &FeedQuery) -> Result<BoardFetch, SourceError> {
    let base = ctx.base_url(ID, DEFAULT_BASE_URL);
    let mut url = format!("{base}?limit={}", query.limit.clamp(1, 500));
    // Remotive's search takes one term; with several keywords, fetch the
    // feed once and filter locally.
    if let Some(term) = query.single_keyword() {
        url.push_str(&format!("&search={}", super::encode_query(&term)));
    }
    let data = ctx.get_json(&url).await?;
    let jobs = data
        .get("jobs")
        .and_then(Value::as_array)
        .ok_or_else(|| SourceError::invalid_response("Remotive response did not contain a `jobs` list"))?;

    let mut fetch = BoardFetch::new(ID, "");
    fetch.pages = 1;
    fetch.raw_count = jobs.len();
    for job in jobs {
        fetch.push(parse_job(job));
    }
    Ok(fetch)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!("../../../tests/fixtures/remotive.json");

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
        assert_eq!(p.external_id, "fixture-remotive-1");
        assert_eq!(p.job.company, "Fixture Co Alpha");
        assert_eq!(p.job.employment_type.as_deref(), Some("Full-time"));
        assert_eq!(p.job.work_arrangement.as_deref(), Some("remote"));
        assert_eq!(p.job.location.as_deref(), Some("Worldwide"));
        assert_eq!(p.job.posted_at.map(|d| d.to_string()).as_deref(), Some("2026-12-01"));
        assert_eq!(p.apply_url, p.job.job_url);
        assert!(p.job.description.as_deref().unwrap().contains("• Rust"));
        assert_eq!(p.metadata["attribution"], "Remotive");
    }
}
