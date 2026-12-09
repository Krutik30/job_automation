//! Ashby public Job Posting API (no authentication).
//!
//! - `GET {base}/{org}?includeCompensation=true`  all published postings (not paginated)
//!
//! There is no public single-posting endpoint, so posting detail is served by
//! scanning the board. Postings with `isListed: false` are skipped.

use serde_json::{Value, json};

use super::{
    BoardFetch, BoxFuture, Draft, ParseOutcome, ParsedUrl, SkippedRecord, SourceAdapter,
    SourceCapabilities, SourceContext, SourceError, SourcePosting, arrangement_from_text,
    date_from_iso, datetime_from_iso, ensure_slug, finalize, int_field, join_locations,
    normalize_workplace, prettify_slug, rejected_not_object, str_field, valid_slug,
};
use crate::jobs::{JobInput, text::html_to_text};

pub const ID: &str = "ashby";
const DEFAULT_BASE_URL: &str = "https://api.ashbyhq.com/posting-api/job-board";

pub struct Ashby;

fn employment_label(raw: &str) -> String {
    match raw {
        "FullTime" => "Full-time".into(),
        "PartTime" => "Part-time".into(),
        "Contract" => "Contract".into(),
        "Intern" => "Internship".into(),
        "Temporary" => "Temporary".into(),
        other => other.to_string(),
    }
}

/// Normalize one Ashby posting.
pub fn parse_posting(job: &Value, org: &str) -> ParseOutcome {
    if !job.is_object() {
        return ParseOutcome::Rejected(rejected_not_object());
    }
    let id = str_field(job, "id");
    if job.get("isListed").and_then(Value::as_bool) == Some(false) {
        return ParseOutcome::Skipped(SkippedRecord {
            external_id: id,
            title: str_field(job, "title"),
            reason: "Posting is not publicly listed".into(),
        });
    }

    let secondary: Vec<String> = job
        .get("secondaryLocations")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(|l| str_field(l, "location")).collect())
        .unwrap_or_default();
    let location = join_locations(str_field(job, "location"), secondary.clone());

    let workplace = str_field(job, "workplaceType");
    let is_remote = job.get("isRemote").and_then(Value::as_bool).unwrap_or(false);
    let work_arrangement = normalize_workplace(workplace.clone())
        .or_else(|| is_remote.then(|| "remote".to_string()))
        .or_else(|| arrangement_from_text(location.as_deref()));

    let description = str_field(job, "descriptionPlain")
        .or_else(|| str_field(job, "descriptionHtml").map(|d| html_to_text(&d)))
        .unwrap_or_default();

    let compensation = job.get("compensation").filter(|c| c.is_object());
    let salary_text = compensation.and_then(|c| {
        str_field(c, "compensationTierSummary")
            .or_else(|| str_field(c, "scrapeableCompensationSalarySummary"))
    });
    let annual_salary = compensation
        .and_then(|c| c.get("summaryComponents"))
        .and_then(Value::as_array)
        .and_then(|items| {
            items.iter().find(|item| {
                str_field(item, "compensationType").is_some_and(|t| t.eq_ignore_ascii_case("salary"))
                    && str_field(item, "interval").is_some_and(|i| i.to_ascii_uppercase().contains("YEAR"))
            })
        });

    let raw_employment = str_field(job, "employmentType");
    let draft = Draft {
        external_id: id.clone(),
        job: JobInput {
            company: prettify_slug(org),
            title: str_field(job, "title").unwrap_or_default(),
            location,
            work_arrangement,
            employment_type: raw_employment.as_deref().map(employment_label),
            salary_text,
            salary_min: annual_salary.and_then(|c| int_field(c, "minValue")),
            salary_max: annual_salary.and_then(|c| int_field(c, "maxValue")),
            salary_currency: annual_salary.and_then(|c| str_field(c, "currencyCode")),
            source_job_id: id,
            job_url: str_field(job, "jobUrl"),
            description: Some(description),
            posted_at: date_from_iso(str_field(job, "publishedAt")),
            ..Default::default()
        },
        apply_url: str_field(job, "applyUrl"),
        department: str_field(job, "department"),
        team: str_field(job, "team"),
        source_updated_at: datetime_from_iso(str_field(job, "updatedAt")),
        metadata: json!({
            "org": org,
            "employment_type": raw_employment,
            "workplace_type": workplace,
            "is_remote": is_remote,
            "secondary_locations": secondary,
            "published_at": str_field(job, "publishedAt"),
        }),
        warnings: Vec::new(),
    };
    finalize(ID, org, draft).into()
}

fn base(ctx: &SourceContext) -> String {
    ctx.base_url(ID, DEFAULT_BASE_URL)
}

async fn fetch_board(ctx: &SourceContext, org: &str) -> Result<BoardFetch, SourceError> {
    ensure_slug(org)?;
    let data = ctx
        .get_json(&format!("{}/{org}?includeCompensation=true", base(ctx)))
        .await?;
    let jobs = data
        .get("jobs")
        .and_then(Value::as_array)
        .ok_or_else(|| SourceError::invalid_response("Ashby response did not contain a `jobs` list"))?;

    let mut fetch = BoardFetch::new(ID, org);
    fetch.pages = 1;
    fetch.raw_count = jobs.len();
    for job in jobs {
        fetch.push(parse_posting(job, org));
    }
    Ok(fetch)
}

async fn fetch_posting(ctx: &SourceContext, org: &str, id: &str) -> Result<SourcePosting, SourceError> {
    if !valid_slug(id) {
        return Err(SourceError::invalid_board("Invalid Ashby posting id"));
    }
    let fetch = fetch_board(ctx, org).await?;
    if let Some(posting) = fetch.postings.into_iter().find(|p| p.external_id == id) {
        return Ok(posting);
    }
    if let Some(skipped) = fetch.skipped.iter().find(|s| s.external_id.as_deref() == Some(id)) {
        return Err(SourceError::not_found(skipped.reason.clone()));
    }
    if let Some(rejected) = fetch.rejected.iter().find(|r| r.external_id.as_deref() == Some(id)) {
        return Err(SourceError::invalid_response(format!(
            "The posting could not be used: {}",
            rejected.reason
        )));
    }
    Err(SourceError::not_found(
        "Posting not found on the Ashby job board (it may have closed).",
    ))
}

impl SourceAdapter for Ashby {
    fn id(&self) -> &'static str {
        ID
    }

    fn display_name(&self) -> &'static str {
        "Ashby"
    }

    fn capabilities(&self) -> SourceCapabilities {
        SourceCapabilities {
            pagination: false,
            posting_detail: false,
            separate_apply_url: true,
            compensation: true,
            employment_type: true,
            workplace_type: true,
        }
    }

    fn board_hint(&self) -> &'static str {
        "acme or https://jobs.ashbyhq.com/acme"
    }

    fn board_from_url(&self, url: &ParsedUrl) -> Option<String> {
        let board = match url.host.as_str() {
            "jobs.ashbyhq.com" => url.segment(0).map(str::to_string),
            "api.ashbyhq.com" => match (url.segment(0), url.segment(1)) {
                (Some("posting-api"), Some("job-board")) => url.segment(2).map(str::to_string),
                _ => None,
            },
            _ => None,
        };
        board.filter(|b| valid_slug(b))
    }

    fn fetch_board<'a>(
        &'a self,
        ctx: &'a SourceContext,
        board: &'a str,
    ) -> BoxFuture<'a, Result<BoardFetch, SourceError>> {
        Box::pin(fetch_board(ctx, board))
    }

    fn fetch_posting<'a>(
        &'a self,
        ctx: &'a SourceContext,
        board: &'a str,
        posting_id: &'a str,
    ) -> BoxFuture<'a, Result<SourcePosting, SourceError>> {
        Box::pin(fetch_posting(ctx, board, posting_id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!("../../../tests/fixtures/ashby_board.json");

    #[test]
    fn parses_fixture_board() {
        let data: Value = serde_json::from_str(FIXTURE).unwrap();
        let mut fetch = BoardFetch::new(ID, "acme");
        for job in data["jobs"].as_array().unwrap() {
            fetch.push(parse_posting(job, "acme"));
        }
        assert_eq!(fetch.postings.len(), 2);
        assert_eq!(fetch.skipped.len(), 1);
        assert_eq!(fetch.rejected.len(), 1);
        assert_eq!(fetch.rejected[0].reason, "Posting has no title");

        let staff = &fetch.postings[0];
        assert_eq!(staff.job.location.as_deref(), Some("Bengaluru | Remote - India"));
        assert_eq!(staff.job.work_arrangement.as_deref(), Some("hybrid"));
        assert_eq!(staff.job.employment_type.as_deref(), Some("Full-time"));
        assert_eq!(staff.job.salary_min, Some(4_500_000));
        assert_eq!(staff.job.salary_max, Some(6_000_000));
        assert_eq!(staff.job.salary_currency.as_deref(), Some("INR"));
        assert_eq!(staff.job.salary_text.as_deref(), Some("INR 45L - 60L"));
        assert_eq!(staff.job.posted_at.map(|d| d.to_string()).as_deref(), Some("2026-11-25"));
        assert!(staff.apply_url.as_deref().unwrap().ends_with("/application"));
        assert_eq!(staff.team.as_deref(), Some("Infrastructure"));

        let qa = &fetch.postings[1];
        assert_eq!(qa.job.work_arrangement.as_deref(), Some("remote"));
        assert_eq!(qa.job.employment_type.as_deref(), Some("Contract"));
        assert_eq!(qa.job.salary_min, None);
    }
}
