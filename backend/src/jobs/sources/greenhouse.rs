//! Greenhouse Job Board API (public, no authentication).
//!
//! - `GET {base}/{board}`                     board name
//! - `GET {base}/{board}/jobs?content=true`   all published jobs (not paginated)
//! - `GET {base}/{board}/jobs/{id}`           one job, including content
//!
//! Greenhouse hosts the application form on the posting page, so the posting
//! URL (`absolute_url`) is also the application URL.

use serde_json::{Value, json};

use super::{
    BoardFetch, BoxFuture, Draft, ParseOutcome, ParsedUrl, SourceAdapter, SourceCapabilities,
    SourceContext, SourceError, SourcePosting, arrangement_from_text, date_from_iso,
    datetime_from_iso, ensure_slug, finalize, prettify_slug, rejected_not_object, str_field,
    valid_slug,
};
use crate::jobs::{JobInput, text::html_to_text};

pub const ID: &str = "greenhouse";
const DEFAULT_BASE_URL: &str = "https://boards-api.greenhouse.io/v1/boards";
const EMPLOYMENT_KEYS: &[&str] = &["employment type", "job type", "commitment", "employment"];

pub struct Greenhouse;

fn names(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(|i| str_field(i, "name")).collect())
        .unwrap_or_default()
}

/// Employment type is not a standard Greenhouse field; boards often expose it
/// as a custom metadata entry.
fn metadata_employment(metadata: Option<&Value>) -> Option<String> {
    metadata?.as_array()?.iter().find_map(|entry| {
        let name = str_field(entry, "name")?.to_lowercase();
        if !EMPLOYMENT_KEYS.iter().any(|k| name.contains(k)) {
            return None;
        }
        match entry.get("value")? {
            Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
            Value::Array(items) => {
                let values: Vec<&str> = items.iter().filter_map(Value::as_str).collect();
                (!values.is_empty()).then(|| values.join(", "))
            }
            _ => None,
        }
    })
}

/// Normalize one Greenhouse job object. `company` is the board name used when
/// the job itself has no `company_name`.
pub fn parse_posting(job: &Value, board: &str, company: &str) -> ParseOutcome {
    if !job.is_object() {
        return ParseOutcome::Rejected(rejected_not_object());
    }
    let id = str_field(job, "id");
    let location = job.get("location").and_then(|l| str_field(l, "name"));
    let description = str_field(job, "content")
        .map(|c| html_to_text(&c))
        .unwrap_or_default();
    let departments = names(job.get("departments"));
    let offices = names(job.get("offices"));
    let job_url = str_field(job, "absolute_url");

    let draft = Draft {
        external_id: id.clone(),
        job: JobInput {
            company: str_field(job, "company_name").unwrap_or_else(|| company.to_string()),
            title: str_field(job, "title").unwrap_or_default(),
            work_arrangement: arrangement_from_text(location.as_deref()),
            location,
            employment_type: metadata_employment(job.get("metadata")),
            // Existing stored format: "{board}:{id}".
            source_job_id: id.as_ref().map(|id| format!("{board}:{id}")),
            job_url: job_url.clone(),
            description: Some(description),
            posted_at: date_from_iso(str_field(job, "first_published")),
            ..Default::default()
        },
        apply_url: job_url,
        department: departments.first().cloned(),
        team: None,
        source_updated_at: datetime_from_iso(str_field(job, "updated_at")),
        metadata: json!({
            "board": board,
            "internal_job_id": job.get("internal_job_id"),
            "requisition_id": str_field(job, "requisition_id"),
            "departments": departments,
            "offices": offices,
            "first_published": str_field(job, "first_published"),
            "updated_at": str_field(job, "updated_at"),
        }),
        warnings: Vec::new(),
    };
    finalize(ID, board, draft).into()
}

fn base(ctx: &SourceContext) -> String {
    ctx.base_url(ID, DEFAULT_BASE_URL)
}

/// Board display name. Optional: failures fall back to the slug.
async fn board_name(ctx: &SourceContext, board: &str) -> Option<String> {
    let url = format!("{}/{board}", base(ctx));
    match ctx.get_json(&url).await {
        Ok(value) => str_field(&value, "name"),
        Err(error) => {
            tracing::debug!(board, error = %error, "Greenhouse board name unavailable");
            None
        }
    }
}

async fn fetch_board(ctx: &SourceContext, board: &str) -> Result<BoardFetch, SourceError> {
    ensure_slug(board)?;
    let data = ctx
        .get_json(&format!("{}/{board}/jobs?content=true", base(ctx)))
        .await?;
    let jobs = data
        .get("jobs")
        .and_then(Value::as_array)
        .ok_or_else(|| SourceError::invalid_response("Greenhouse response did not contain a `jobs` list"))?;

    let company_name = board_name(ctx, board).await;
    let company = company_name.clone().unwrap_or_else(|| prettify_slug(board));

    let mut fetch = BoardFetch::new(ID, board);
    fetch.company_name = company_name;
    fetch.pages = 1;
    fetch.raw_count = jobs.len();
    for job in jobs {
        fetch.push(parse_posting(job, board, &company));
    }
    Ok(fetch)
}

async fn fetch_posting(ctx: &SourceContext, board: &str, id: &str) -> Result<SourcePosting, SourceError> {
    ensure_slug(board)?;
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
        return Err(SourceError::invalid_board("Greenhouse posting ids are numeric"));
    }
    let data = ctx.get_json(&format!("{}/{board}/jobs/{id}", base(ctx))).await?;
    let company = board_name(ctx, board)
        .await
        .unwrap_or_else(|| prettify_slug(board));
    parse_posting(&data, board, &company).into_posting()
}

impl SourceAdapter for Greenhouse {
    fn id(&self) -> &'static str {
        ID
    }

    fn display_name(&self) -> &'static str {
        "Greenhouse"
    }

    fn capabilities(&self) -> SourceCapabilities {
        SourceCapabilities {
            pagination: false,
            posting_detail: true,
            separate_apply_url: false,
            compensation: false,
            employment_type: false,
            workplace_type: false,
        }
    }

    fn board_hint(&self) -> &'static str {
        "acme or https://boards.greenhouse.io/acme"
    }

    fn board_from_url(&self, url: &ParsedUrl) -> Option<String> {
        if url.host != "greenhouse.io" && !url.host.ends_with(".greenhouse.io") {
            return None;
        }
        let board = if url.host.starts_with("boards-api.") {
            // /v1/boards/{board}/...
            match (url.segment(0), url.segment(1)) {
                (Some("v1"), Some("boards")) => url.segment(2).map(str::to_string),
                _ => None,
            }
        } else {
            match url.segment(0) {
                Some("embed") | None => url.query_param("for"),
                Some(board) => Some(board.to_string()),
            }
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

    const FIXTURE: &str = include_str!("../../../tests/fixtures/greenhouse_jobs.json");

    #[test]
    fn parses_fixture_board() {
        let data: Value = serde_json::from_str(FIXTURE).unwrap();
        let mut fetch = BoardFetch::new(ID, "acme");
        for job in data["jobs"].as_array().unwrap() {
            fetch.push(parse_posting(job, "acme", "Acme Board Name"));
        }
        assert_eq!(fetch.postings.len(), 2);
        assert_eq!(fetch.rejected.len(), 3);

        let first = &fetch.postings[0];
        assert_eq!(first.external_id, "4012345");
        assert_eq!(first.job.source_job_id.as_deref(), Some("acme:4012345"));
        assert_eq!(first.job.company, "Acme Corp");
        assert_eq!(first.job.title, "Senior Backend Engineer (Rust)");
        assert_eq!(first.job.work_arrangement.as_deref(), Some("remote"));
        assert_eq!(first.job.employment_type.as_deref(), Some("Full-time"));
        assert_eq!(first.job.posted_at.map(|d| d.to_string()).as_deref(), Some("2026-11-20"));
        assert_eq!(first.apply_url, first.job.job_url);
        assert_eq!(first.department.as_deref(), Some("Engineering"));
        assert!(first.job.description.as_deref().unwrap().contains("• Build APIs in Rust"));
        assert!(first.source_updated_at.is_some());

        let second = &fetch.postings[1];
        assert_eq!(second.job.company, "Acme Board Name");
        assert_eq!(second.job.posted_at, None);
        assert_eq!(second.job.work_arrangement, None);

        let reasons: Vec<&str> = fetch.rejected.iter().map(|r| r.reason.as_str()).collect();
        assert!(reasons.contains(&"Posting has no title"));
        assert!(reasons.contains(&"Record is not a JSON object"));
        assert!(reasons.contains(&"Posting has no source id"));
    }

    #[test]
    fn content_hash_changes_with_content() {
        let data: Value = serde_json::from_str(FIXTURE).unwrap();
        let job = &data["jobs"][0];
        let mut changed = job.clone();
        changed["title"] = json!("Principal Backend Engineer (Rust)");
        let hash = |v: &Value| match parse_posting(v, "acme", "Acme") {
            ParseOutcome::Accepted(p) => p.content_hash,
            _ => panic!("expected posting"),
        };
        assert_eq!(hash(job), hash(job));
        assert_ne!(hash(job), hash(&changed));
    }
}
