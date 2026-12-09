//! Remote OK public JSON feed (free, no key).
//!
//! `GET https://remoteok.com/api` returns an array whose first element is a
//! legal notice, followed by job objects.
//!
//! Terms: Remote OK requires linking back to the job on Remote OK and
//! mentioning Remote OK as the source. The Remote OK job page (`url`) is kept
//! as the posting URL; `apply_url` as the application URL.

use chrono::DateTime;
use serde_json::{Value, json};

use super::{
    BoardFetch, Draft, FeedQuery, ParseOutcome, SkippedRecord, SourceContext, SourceError,
    date_from_iso, finalize, int_field, rejected_not_object, str_field, strings_of,
};
use crate::jobs::{JobInput, text::{decode_entities, html_to_text}};

pub const ID: &str = "remoteok";
pub const NAME: &str = "Remote OK";
const DEFAULT_BASE_URL: &str = "https://remoteok.com/api";

fn is_legal_notice(job: &Value) -> bool {
    job.get("legal").is_some() && job.get("position").is_none()
}

pub fn parse_job(job: &Value) -> ParseOutcome {
    if !job.is_object() {
        return ParseOutcome::Rejected(rejected_not_object());
    }
    if is_legal_notice(job) {
        return ParseOutcome::Skipped(SkippedRecord {
            external_id: None,
            title: None,
            reason: "Feed legal notice".into(),
        });
    }
    let id = str_field(job, "id");
    let min = int_field(job, "salary_min").filter(|v| *v > 0);
    let max = int_field(job, "salary_max").filter(|v| *v > 0);
    let salary_text = match (min, max) {
        (Some(a), Some(b)) => Some(format!("USD {a} - {b} / year")),
        (Some(a), None) => Some(format!("USD {a}+ / year")),
        _ => None,
    };
    let posted_at = date_from_iso(str_field(job, "date")).or_else(|| {
        job.get("epoch")
            .and_then(Value::as_i64)
            .and_then(|s| DateTime::from_timestamp(s, 0))
            .map(|d| d.date_naive())
    });
    let tags = strings_of(job.get("tags"));
    let location = str_field(job, "location").map(|l| decode_entities(&l));

    let draft = Draft {
        external_id: id.clone(),
        job: JobInput {
            company: str_field(job, "company").map(|c| decode_entities(&c)).unwrap_or_default(),
            title: str_field(job, "position").map(|t| decode_entities(&t)).unwrap_or_default(),
            location,
            work_arrangement: Some("remote".into()),
            salary_text,
            salary_min: min,
            salary_max: max,
            salary_currency: (min.is_some() || max.is_some()).then(|| "USD".to_string()),
            source_job_id: id,
            job_url: str_field(job, "url"),
            description: Some(
                str_field(job, "description")
                    .map(|d| html_to_text(&d))
                    .unwrap_or_default(),
            ),
            posted_at,
            ..Default::default()
        },
        apply_url: str_field(job, "apply_url"),
        metadata: json!({
            "attribution": NAME,
            "tags": tags,
            "slug": str_field(job, "slug"),
            "date": str_field(job, "date"),
        }),
        ..Default::default()
    };
    finalize(ID, "", draft).into()
}

pub async fn fetch(ctx: &SourceContext, _query: &FeedQuery) -> Result<BoardFetch, SourceError> {
    // The full feed is a single request; keyword filtering happens locally.
    let url = ctx.base_url(ID, DEFAULT_BASE_URL);
    let data = ctx.get_json(&url).await?;
    let items = data
        .as_array()
        .ok_or_else(|| SourceError::invalid_response("Remote OK response was not a list"))?;

    let mut fetch = BoardFetch::new(ID, "");
    fetch.pages = 1;
    for item in items {
        if item.is_object() && is_legal_notice(item) {
            continue;
        }
        fetch.raw_count += 1;
        fetch.push(parse_job(item));
    }
    Ok(fetch)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!("../../../tests/fixtures/remoteok.json");

    #[test]
    fn parses_fixture() {
        let data: Value = serde_json::from_str(FIXTURE).unwrap();
        let mut fetch = BoardFetch::new(ID, "");
        for job in data.as_array().unwrap() {
            fetch.push(parse_job(job));
        }
        // Legal notice skipped, 2 valid, 1 without company rejected.
        assert_eq!(fetch.skipped.len(), 1);
        assert_eq!(fetch.postings.len(), 2);
        assert_eq!(fetch.rejected.len(), 1);

        let p = &fetch.postings[0];
        assert_eq!(p.job.title, "Backend Engineer (Rust)");
        assert_eq!(p.job.job_url.as_deref(), Some("https://remoteok.com/remote-jobs/fixture-remoteok-1"));
        assert_eq!(p.apply_url.as_deref(), Some("https://fixture-gamma.example.com/careers/apply/1"));
        assert_eq!(p.job.salary_min, Some(90000));
        assert_eq!(p.metadata["tags"][0], "rust");

        // salary 0 means "not given"; posted date falls back to epoch.
        let second = &fetch.postings[1];
        assert_eq!(second.job.salary_min, None);
        assert!(second.job.posted_at.is_some());
    }
}
