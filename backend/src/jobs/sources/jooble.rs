//! Jooble REST API (free key; credentials required).
//!
//! Official docs: https://jooblehelpcenter.freshdesk.com/en/support/solutions/articles/60001448238-rest-api-documentation
//!
//! - `POST {JOOBLE_API_URL}/{JOOBLE_API_KEY}` with JSON
//!   `{ "keywords", "location", "page", "ResultOnPage" }`.
//! - Response: `{ "totalCount", "jobs": [{ id, title, location, snippet,
//!   salary, source, type, link, company, updated }] }`.
//! - Limits: 100 requests per day per key (resets 00:00 UTC); 429 when
//!   exceeded, 403 for an invalid key. Keys are issued per Jooble country
//!   site, so request the key from the India site (in.jooble.org/api/about).
//!
//! `updated` is when Jooble last updated the listing, not necessarily its
//! publication date, so it is kept in metadata and NOT used as `posted_at`.
//! `salary` is free text and is kept as text only.

use serde_json::{Value, json};

use super::{
    BoardFetch, Draft, FeedQuery, ParseOutcome, SourceContext, SourceError, finalize, rejected_not_object,
    str_field,
};
use crate::jobs::{JobInput, text::html_to_text};

pub const ID: &str = "jooble";
pub const NAME: &str = "Jooble";
/// `JOOBLE_API_URL` overrides this (e.g. if Jooble instructs a country host).
const DEFAULT_BASE_URL: &str = "https://jooble.org/api";
pub const CREDENTIALS: &[&str] = &["JOOBLE_API_KEY"];
/// Requests are spent from a 100/day quota: one page per search term.
const MAX_RESULTS: usize = 50;

fn api_key() -> Option<String> {
    std::env::var("JOOBLE_API_KEY").ok().map(|k| k.trim().to_string()).filter(|k| !k.is_empty())
}

pub fn configured() -> bool {
    api_key().is_some()
}

pub fn parse_job(job: &Value) -> ParseOutcome {
    if !job.is_object() {
        return ParseOutcome::Rejected(rejected_not_object());
    }
    let id = str_field(job, "id");
    let link = str_field(job, "link");
    let draft = Draft {
        external_id: id.clone(),
        job: JobInput {
            company: str_field(job, "company").unwrap_or_default(),
            title: str_field(job, "title").map(|t| html_to_text(&t)).unwrap_or_default(),
            location: str_field(job, "location"),
            employment_type: str_field(job, "type"),
            salary_text: str_field(job, "salary"),
            source_job_id: id,
            job_url: link.clone(),
            description: Some(str_field(job, "snippet").map(|s| html_to_text(&s)).unwrap_or_default()),
            ..Default::default()
        },
        apply_url: link,
        metadata: json!({
            "attribution": NAME,
            "original_source": str_field(job, "source"),
            "updated": str_field(job, "updated"),
            "snippet_only": true,
        }),
        ..Default::default()
    };
    finalize(ID, "", draft).into()
}

/// One page of results for the query (India-wide unless a location is set).
pub async fn fetch(ctx: &SourceContext, query: &FeedQuery) -> Result<BoardFetch, SourceError> {
    let key = api_key().ok_or_else(|| SourceError::unsupported("Jooble needs JOOBLE_API_KEY in backend/.env"))?;
    let base = std::env::var("JOOBLE_API_URL")
        .ok()
        .map(|u| u.trim().trim_end_matches('/').to_string())
        .filter(|u| u.starts_with("https://"))
        .unwrap_or_else(|| ctx.base_url(ID, DEFAULT_BASE_URL));
    let body = json!({
        "keywords": query.keywords.join(" "),
        "location": query.location.clone().unwrap_or_else(|| "India".into()),
        "page": 1,
        "ResultOnPage": query.limit.clamp(1, MAX_RESULTS),
    });
    let data = ctx.post_json(&format!("{base}/{}", super::encode_query(&key)), &body).await?;
    let jobs = data
        .get("jobs")
        .and_then(Value::as_array)
        .ok_or_else(|| SourceError::invalid_response("Jooble response did not contain a `jobs` list"))?;
    let mut fetch = BoardFetch::new(ID, "");
    fetch.pages = 1;
    fetch.raw_count = jobs.len();
    for job in jobs {
        fetch.push(parse_job(job));
    }
    if fetch.raw_count == 0 {
        fetch.warnings.push("Jooble returned no jobs for this search".into());
    }
    Ok(fetch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_documented_fields_without_inventing_dates() {
        let job = json!({
            "id": -4387154434286120000i64, "title": "<b>Rust</b> Developer", "location": "Bengaluru, Karnataka",
            "snippet": "Build&nbsp;services in Rust.", "salary": "₹12,00,000 - ₹18,00,000", "source": "example.in",
            "type": "Full-time", "link": "https://jooble.org/desc/-4387154434286120000", "company": "Acme",
            "updated": "2026-12-10T12:55:35.3870000"
        });
        let ParseOutcome::Accepted(p) = parse_job(&job) else { panic!("not accepted") };
        assert_eq!(p.job.title, "Rust Developer");
        assert_eq!(p.job.location.as_deref(), Some("Bengaluru, Karnataka"));
        assert_eq!(p.job.salary_text.as_deref(), Some("₹12,00,000 - ₹18,00,000"));
        assert_eq!(p.job.salary_min, None);
        assert_eq!(p.job.posted_at, None, "`updated` is not a publication date");
        assert_eq!(p.apply_url.as_deref(), Some("https://jooble.org/desc/-4387154434286120000"));
    }
}
