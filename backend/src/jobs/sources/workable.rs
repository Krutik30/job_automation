//! Workable public jobs API (no authentication).
//!
//! - `GET https://www.workable.com/api/accounts/{subdomain}?details=true`
//!   all published jobs with descriptions (not paginated).
//!   Docs: https://workable.readme.io/reference/jobs-1 and
//!   https://help.workable.com/hc/en-us/articles/115012771647
//!
//! The board is the account subdomain (`acme` for apply.workable.com/acme).
//! No salary field is published. Rate limits are not documented.

use serde_json::{Value, json};

use super::{
    BoardFetch, BoxFuture, Draft, ParseOutcome, ParsedUrl, SourceAdapter, SourceCapabilities,
    SourceContext, SourceError, SourcePosting, arrangement_from_text, date_from_iso, ensure_slug,
    finalize, join_locations, normalize_workplace, prettify_slug, rejected_not_object, str_field,
    valid_slug,
};
use crate::jobs::{JobInput, text::html_to_text};

pub const ID: &str = "workable";
const DEFAULT_BASE_URL: &str = "https://www.workable.com/api/accounts";

pub struct Workable;

fn location_label(loc: &Value) -> Option<String> {
    if loc.get("hidden").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let parts: Vec<String> = ["city", "region", "country"].iter().filter_map(|k| str_field(loc, k)).collect();
    (!parts.is_empty()).then(|| parts.join(", "))
}

/// Normalize one Workable job. `company` is the account name when present.
pub fn parse_posting(job: &Value, board: &str, company: Option<&str>) -> ParseOutcome {
    if !job.is_object() {
        return ParseOutcome::Rejected(rejected_not_object());
    }
    let id = str_field(job, "shortcode").or_else(|| str_field(job, "code"));
    let primary = {
        let parts: Vec<String> = ["city", "state", "country"].iter().filter_map(|k| str_field(job, k)).collect();
        (!parts.is_empty()).then(|| parts.join(", "))
    };
    let others: Vec<String> = job
        .get("locations")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(location_label).collect())
        .unwrap_or_default();
    let location = join_locations(primary, others.clone());
    let telecommuting = job.get("telecommuting").and_then(Value::as_bool).unwrap_or(false);
    let work_arrangement = normalize_workplace(str_field(job, "workplace_type"))
        .or_else(|| telecommuting.then(|| "remote".to_string()))
        .or_else(|| arrangement_from_text(location.as_deref()));
    let description = str_field(job, "description").map(|d| html_to_text(&d)).unwrap_or_default();

    let draft = Draft {
        external_id: id.clone(),
        job: JobInput {
            company: company.map(str::to_string).unwrap_or_else(|| prettify_slug(board)),
            title: str_field(job, "title").unwrap_or_default(),
            location,
            work_arrangement,
            employment_type: str_field(job, "employment_type"),
            source_job_id: id,
            job_url: str_field(job, "url").or_else(|| str_field(job, "shortlink")),
            description: Some(description),
            posted_at: date_from_iso(str_field(job, "published_on").or_else(|| str_field(job, "created_at"))),
            ..Default::default()
        },
        apply_url: str_field(job, "application_url"),
        department: str_field(job, "department"),
        team: str_field(job, "function"),
        source_updated_at: None,
        metadata: json!({
            "board": board,
            "experience": str_field(job, "experience"),
            "industry": str_field(job, "industry"),
            "telecommuting": telecommuting,
            "locations": others,
            "published_on": str_field(job, "published_on"),
        }),
        warnings: Vec::new(),
    };
    finalize(ID, board, draft).into()
}

async fn fetch_board(ctx: &SourceContext, board: &str) -> Result<BoardFetch, SourceError> {
    ensure_slug(board)?;
    let data = ctx
        .get_json(&format!("{}/{board}?details=true", ctx.base_url(ID, DEFAULT_BASE_URL)))
        .await?;
    let jobs = data
        .get("jobs")
        .and_then(Value::as_array)
        .ok_or_else(|| SourceError::invalid_response("Workable response did not contain a `jobs` list"))?;
    let company = str_field(&data, "name");
    let mut fetch = BoardFetch::new(ID, board);
    fetch.company_name = company.clone();
    fetch.pages = 1;
    fetch.raw_count = jobs.len();
    for job in jobs {
        fetch.push(parse_posting(job, board, company.as_deref()));
    }
    Ok(fetch)
}

async fn fetch_posting(ctx: &SourceContext, board: &str, id: &str) -> Result<SourcePosting, SourceError> {
    if !valid_slug(id) {
        return Err(SourceError::invalid_board("Invalid Workable job shortcode"));
    }
    let fetch = fetch_board(ctx, board).await?;
    fetch
        .postings
        .into_iter()
        .find(|p| p.external_id == id)
        .ok_or_else(|| SourceError::not_found("Job not found on the Workable careers page (it may have closed)."))
}

impl SourceAdapter for Workable {
    fn id(&self) -> &'static str {
        ID
    }

    fn display_name(&self) -> &'static str {
        "Workable"
    }

    fn capabilities(&self) -> SourceCapabilities {
        SourceCapabilities {
            pagination: false,
            posting_detail: false,
            separate_apply_url: true,
            compensation: false,
            employment_type: true,
            workplace_type: true,
        }
    }

    fn board_hint(&self) -> &'static str {
        "acme or https://apply.workable.com/acme"
    }

    fn board_from_url(&self, url: &ParsedUrl) -> Option<String> {
        let board = match url.host.as_str() {
            "apply.workable.com" => url.segment(0).filter(|s| *s != "api").map(str::to_string),
            "workable.com" => match (url.segment(0), url.segment(1)) {
                (Some("api"), Some("accounts")) => url.segment(2).map(str::to_string),
                _ => None,
            },
            _ => None,
        };
        board.filter(|b| valid_slug(b))
    }

    fn fetch_board<'a>(&'a self, ctx: &'a SourceContext, board: &'a str) -> BoxFuture<'a, Result<BoardFetch, SourceError>> {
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

    #[test]
    fn parses_job_and_keeps_unknown_salary_empty() {
        let job = json!({
            "title": "Data Engineer", "shortcode": "AB12CD34", "employment_type": "Full-time",
            "telecommuting": false, "city": "Pune", "state": "Maharashtra", "country": "India",
            "locations": [{"city": "Hyderabad", "region": "Telangana", "country": "India", "hidden": false}],
            "url": "https://apply.workable.com/j/AB12CD34", "application_url": "https://apply.workable.com/j/AB12CD34/apply",
            "published_on": "2026-11-30", "description": "<p>Spark and Airflow.</p>", "experience": "Mid-Senior level"
        });
        let ParseOutcome::Accepted(p) = parse_posting(&job, "acme", Some("Acme Analytics")) else { panic!("not accepted") };
        assert_eq!(p.external_id, "AB12CD34");
        assert_eq!(p.job.company, "Acme Analytics");
        assert!(p.job.location.as_deref().unwrap().starts_with("Pune, Maharashtra, India"));
        assert_eq!(p.job.salary_text, None);
        assert_eq!(p.job.work_arrangement, None);
        assert_eq!(p.job.posted_at.map(|d| d.to_string()).as_deref(), Some("2026-11-30"));
    }

    #[test]
    fn telecommuting_means_remote() {
        let job = json!({"title": "SRE", "shortcode": "X1", "telecommuting": true});
        let ParseOutcome::Accepted(p) = parse_posting(&job, "acme", None) else { panic!() };
        assert_eq!(p.job.work_arrangement.as_deref(), Some("remote"));
        assert_eq!(p.job.company, "Acme");
    }
}
