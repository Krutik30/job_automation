//! Lever Postings API (public, no authentication).
//!
//! - `GET {base}/{company}?mode=json&skip={n}&limit={n}`  published postings (paginated)
//! - `GET {base}/{company}/{id}?mode=json`                 one posting
//!
//! Lever provides both a posting page (`hostedUrl`) and an application form
//! (`applyUrl`). Only the global instance (api.lever.co) is supported.

use serde_json::{Value, json};

use super::{
    BoardFetch, BoxFuture, Draft, ParseOutcome, ParsedUrl, SourceAdapter, SourceCapabilities,
    SourceContext, SourceError, SourcePosting, arrangement_from_text, date_from_millis,
    ensure_slug, finalize, int_field, normalize_workplace, prettify_slug, rejected_not_object,
    str_field, valid_slug,
};
use crate::jobs::{JobInput, text::html_to_text};

pub const ID: &str = "lever";
const DEFAULT_BASE_URL: &str = "https://api.lever.co/v0/postings";

pub struct Lever;

fn build_description(job: &Value) -> String {
    let mut description = str_field(job, "descriptionPlain")
        .or_else(|| str_field(job, "description").map(|d| html_to_text(&d)))
        .unwrap_or_default();
    if let Some(lists) = job.get("lists").and_then(Value::as_array) {
        for list in lists {
            let heading = str_field(list, "text").unwrap_or_default();
            let content = str_field(list, "content")
                .map(|c| html_to_text(&c))
                .unwrap_or_default();
            if !heading.is_empty() || !content.is_empty() {
                description.push_str(&format!("\n\n{heading}\n{content}"));
            }
        }
    }
    if let Some(extra) =
        str_field(job, "additionalPlain").or_else(|| str_field(job, "additional").map(|a| html_to_text(&a)))
    {
        description.push_str(&format!("\n\n{extra}"));
    }
    description.trim().to_string()
}

/// Normalize one Lever posting.
pub fn parse_posting(job: &Value, company_slug: &str) -> ParseOutcome {
    if !job.is_object() {
        return ParseOutcome::Rejected(rejected_not_object());
    }
    let id = str_field(job, "id");
    let categories = job.get("categories").cloned().unwrap_or(Value::Null);
    let location = str_field(&categories, "location");
    let all_locations: Vec<String> = categories
        .get("allLocations")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();

    let workplace = str_field(job, "workplaceType");
    let work_arrangement =
        normalize_workplace(workplace.clone()).or_else(|| arrangement_from_text(location.as_deref()));

    // Salary: amounts are only stored as annual min/max when the interval is
    // yearly; otherwise they stay in the human-readable text.
    let salary = job.get("salaryRange").filter(|v| v.is_object());
    let interval = salary.and_then(|r| str_field(r, "interval"));
    let annual = interval
        .as_deref()
        .is_none_or(|i| i.to_ascii_lowercase().contains("year"));
    let min = salary.and_then(|r| int_field(r, "min"));
    let max = salary.and_then(|r| int_field(r, "max"));
    let currency = salary.and_then(|r| str_field(r, "currency"));
    let salary_text = str_field(job, "salaryDescriptionPlain").or_else(|| {
        let range = match (min, max) {
            (Some(a), Some(b)) => format!("{a} - {b}"),
            (Some(a), None) => format!("{a}+"),
            _ => return None,
        };
        let interval_text = interval
            .as_deref()
            .map(|i| format!(" ({i})"))
            .unwrap_or_default();
        Some(
            format!("{} {range}{interval_text}", currency.clone().unwrap_or_default())
                .trim()
                .to_string(),
        )
    });

    let draft = Draft {
        external_id: id.clone(),
        job: JobInput {
            company: prettify_slug(company_slug),
            title: str_field(job, "text").unwrap_or_default(),
            location,
            work_arrangement,
            employment_type: str_field(&categories, "commitment"),
            salary_text,
            salary_min: if annual { min } else { None },
            salary_max: if annual { max } else { None },
            salary_currency: currency,
            source_job_id: id,
            job_url: str_field(job, "hostedUrl"),
            description: Some(build_description(job)),
            posted_at: date_from_millis(job.get("createdAt")),
            ..Default::default()
        },
        apply_url: str_field(job, "applyUrl"),
        department: str_field(&categories, "department"),
        team: str_field(&categories, "team"),
        source_updated_at: None,
        metadata: json!({
            "company": company_slug,
            "commitment": str_field(&categories, "commitment"),
            "all_locations": all_locations,
            "country": str_field(job, "country"),
            "workplace_type": workplace,
            "salary_interval": interval,
            "created_at_ms": job.get("createdAt"),
        }),
        warnings: Vec::new(),
    };
    finalize(ID, company_slug, draft).into()
}

fn base(ctx: &SourceContext) -> String {
    ctx.base_url(ID, DEFAULT_BASE_URL)
}

async fn fetch_board(ctx: &SourceContext, company: &str) -> Result<BoardFetch, SourceError> {
    ensure_slug(company)?;
    let base = base(ctx);
    let page_size = ctx.page_size.max(1);
    let mut fetch = BoardFetch::new(ID, company);
    let mut skip = 0usize;

    loop {
        if fetch.pages >= ctx.max_pages {
            fetch.warnings.push(format!(
                "Stopped after {} pages; the board may have more postings.",
                ctx.max_pages
            ));
            break;
        }
        if fetch.pages > 0 && !ctx.page_delay.is_zero() {
            tokio::time::sleep(ctx.page_delay).await;
        }

        let url = format!("{base}/{company}?mode=json&skip={skip}&limit={page_size}");
        let data = ctx.get_json(&url).await?;
        let page = data
            .as_array()
            .ok_or_else(|| SourceError::invalid_response("Lever response was not a list of postings"))?;

        fetch.pages += 1;
        fetch.raw_count += page.len();
        let ids_before = fetch.distinct_ids();
        for job in page {
            fetch.push(parse_posting(job, company));
        }

        // Last page, or the source ignored `skip` and repeated a page.
        if page.len() < page_size || fetch.distinct_ids() == ids_before {
            break;
        }
        skip += page.len();
    }
    Ok(fetch)
}

async fn fetch_posting(ctx: &SourceContext, company: &str, id: &str) -> Result<SourcePosting, SourceError> {
    ensure_slug(company)?;
    if !valid_slug(id) {
        return Err(SourceError::invalid_board("Invalid Lever posting id"));
    }
    let data = ctx
        .get_json(&format!("{}/{company}/{id}?mode=json", base(ctx)))
        .await?;
    parse_posting(&data, company).into_posting()
}

impl SourceAdapter for Lever {
    fn id(&self) -> &'static str {
        ID
    }

    fn display_name(&self) -> &'static str {
        "Lever"
    }

    fn capabilities(&self) -> SourceCapabilities {
        SourceCapabilities {
            pagination: true,
            posting_detail: true,
            separate_apply_url: true,
            compensation: true,
            employment_type: true,
            workplace_type: true,
        }
    }

    fn board_hint(&self) -> &'static str {
        "acme or https://jobs.lever.co/acme"
    }

    fn board_from_url(&self, url: &ParsedUrl) -> Option<String> {
        let board = match url.host.as_str() {
            "jobs.lever.co" => url.segment(0).map(str::to_string),
            "api.lever.co" => match (url.segment(0), url.segment(1)) {
                (Some("v0"), Some("postings")) => url.segment(2).map(str::to_string),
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

    const FIXTURE: &str = include_str!("../../../tests/fixtures/lever_postings.json");

    fn parse_all() -> BoardFetch {
        let data: Value = serde_json::from_str(FIXTURE).unwrap();
        let mut fetch = BoardFetch::new(ID, "acme");
        for job in data.as_array().unwrap() {
            fetch.push(parse_posting(job, "acme"));
        }
        fetch
    }

    #[test]
    fn parses_fixture_postings() {
        let fetch = parse_all();
        assert_eq!(fetch.postings.len(), 3);
        assert!(fetch.rejected.is_empty());

        let first = &fetch.postings[0];
        assert_eq!(first.job.company, "Acme");
        assert_eq!(first.job.source_job_id.as_deref(), Some("a1b2c3d4-0001"));
        assert_eq!(first.job.work_arrangement.as_deref(), Some("hybrid"));
        assert_eq!(first.job.employment_type.as_deref(), Some("Full-time"));
        assert_eq!(first.job.salary_min, Some(2_000_000));
        assert_eq!(first.job.salary_currency.as_deref(), Some("INR"));
        assert_eq!(first.apply_url.as_deref(), Some("https://jobs.lever.co/acme/a1b2c3d4-0001/apply"));
        assert_eq!(first.job.job_url.as_deref(), Some("https://jobs.lever.co/acme/a1b2c3d4-0001"));
        assert_eq!(first.team.as_deref(), Some("Platform"));
        let description = first.job.description.as_deref().unwrap();
        assert!(description.contains("Requirements"));
        assert!(description.contains("• 3+ years of Rust"));
        assert!(description.contains("We offer great benefits."));
        assert!(first.job.posted_at.is_some());

        // Hourly pay is kept as text only.
        let hourly = &fetch.postings[1];
        assert_eq!(hourly.job.salary_min, None);
        assert_eq!(hourly.job.salary_text.as_deref(), Some("USD 40 - 60 (per-hour-wage)"));
        assert_eq!(hourly.job.work_arrangement.as_deref(), Some("remote"));

        // Invalid hosted URL is dropped; the apply URL becomes the job URL.
        let third = &fetch.postings[2];
        assert_eq!(third.job.job_url.as_deref(), Some("https://jobs.lever.co/acme/a1b2c3d4-0003/apply"));
        assert_eq!(third.job.work_arrangement.as_deref(), Some("onsite"));
        assert!(third.warnings.iter().any(|w| w.contains("invalid posting URL")));
        assert_eq!(third.job.description.as_deref(), Some("Analyze data with SQL."));
    }
}
