//! SmartRecruiters public Posting API (no authentication).
//!
//! - `GET https://api.smartrecruiters.com/v1/companies/{company}/postings?limit=100&offset=N`
//!   lists published postings (summaries: title, location, department,
//!   employment type, release date; **no description**).
//! - `GET https://api.smartrecruiters.com/v1/companies/{company}/postings/{id}`
//!   returns one posting with its job ad (company description, job
//!   description, qualifications, additional information) and `applyUrl`.
//!
//! Docs: https://developers.smartrecruiters.com/docs/posting-api
//!
//! The board is the company identifier as it appears in
//! `jobs.smartrecruiters.com/{company}/…`. Descriptions need one request per
//! posting, so only the first `MAX_DETAILS` postings of a board are fetched
//! in full (paced by the context's page delay). The rest are kept with a
//! warning and their public posting link. Rate limits for the public
//! endpoint are not documented, so requests stay modest.

use serde_json::{Value, json};

use super::{
    BoardFetch, BoxFuture, Draft, ParseOutcome, ParsedUrl, SourceAdapter, SourceCapabilities, SourceContext,
    SourceError, SourcePosting, arrangement_from_text, date_from_iso, datetime_from_iso, ensure_slug, finalize,
    prettify_slug, rejected_not_object, str_field, valid_slug,
};
use crate::jobs::{JobInput, text::html_to_text};

pub const ID: &str = "smartrecruiters";
const DEFAULT_BASE_URL: &str = "https://api.smartrecruiters.com/v1/companies";
/// Postings per board fetched with full details (one request each).
pub const MAX_DETAILS: usize = 60;
const PAGE_SIZE: usize = 100;

pub struct SmartRecruiters;

fn label(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(|o| str_field(o, "label"))
}

/// "City, Region, Country" (or `fullLocation`), plus "Remote" when flagged.
fn location(posting: &Value) -> (Option<String>, Option<String>) {
    let Some(loc) = posting.get("location").filter(|l| l.is_object()) else { return (None, None) };
    let text = str_field(loc, "fullLocation").or_else(|| {
        let parts: Vec<String> = ["city", "region"]
            .iter()
            .filter_map(|k| str_field(loc, k))
            .chain(str_field(loc, "country").map(|c| country_name(&c)))
            .collect();
        (!parts.is_empty()).then(|| parts.join(", "))
    });
    let flag = |k: &str| loc.get(k).and_then(Value::as_bool).unwrap_or(false);
    let arrangement = if flag("remote") {
        Some("remote".to_string())
    } else if flag("hybrid") {
        Some("hybrid".to_string())
    } else {
        arrangement_from_text(text.as_deref())
    };
    let text = match (&arrangement, text) {
        (Some(a), Some(t)) if a == "remote" && !t.to_lowercase().contains("remote") => Some(format!("Remote ({t})")),
        (_, t) => t,
    };
    (text, arrangement)
}

/// SmartRecruiters uses ISO country codes ("in").
fn country_name(code: &str) -> String {
    match code.to_ascii_lowercase().as_str() {
        "in" => "India".into(),
        "us" => "United States".into(),
        "gb" | "uk" => "United Kingdom".into(),
        "sg" => "Singapore".into(),
        "ae" => "United Arab Emirates".into(),
        other => other.to_ascii_uppercase(),
    }
}

/// Job ad sections → plain text, in the order SmartRecruiters shows them.
fn description(posting: &Value) -> Option<String> {
    let sections = posting.pointer("/jobAd/sections")?;
    let mut parts = Vec::new();
    for key in ["jobDescription", "qualifications", "additionalInformation", "companyDescription"] {
        if let Some(section) = sections.get(key) {
            let text = str_field(section, "text").map(|t| html_to_text(&t)).unwrap_or_default();
            if !text.trim().is_empty() {
                match str_field(section, "title") {
                    Some(title) if key != "jobDescription" => parts.push(format!("{title}\n{text}")),
                    _ => parts.push(text),
                }
            }
        }
    }
    (!parts.is_empty()).then(|| parts.join("\n\n"))
}

fn posting_url(board: &str, id: &str, posting: &Value) -> String {
    str_field(posting, "postingUrl").unwrap_or_else(|| format!("https://jobs.smartrecruiters.com/{board}/{id}"))
}

/// Normalize one posting (list summary or full detail).
pub fn parse_posting(posting: &Value, board: &str) -> ParseOutcome {
    if !posting.is_object() {
        return ParseOutcome::Rejected(rejected_not_object());
    }
    let id = str_field(posting, "id");
    let (location, work_arrangement) = location(posting);
    let description = description(posting);
    let mut warnings = Vec::new();
    if description.is_none() {
        warnings.push("Summary only: open the posting for the full description.".to_string());
    }
    let company = posting
        .get("company")
        .and_then(|c| str_field(c, "name"))
        .unwrap_or_else(|| prettify_slug(board));
    let job_url = id.as_deref().map(|i| posting_url(board, i, posting));
    let draft = Draft {
        external_id: id.clone(),
        job: JobInput {
            company,
            title: str_field(posting, "name").unwrap_or_default(),
            location,
            work_arrangement,
            employment_type: label(posting, "typeOfEmployment"),
            source_job_id: id.clone(),
            job_url,
            description,
            posted_at: date_from_iso(str_field(posting, "releasedDate")),
            ..Default::default()
        },
        apply_url: str_field(posting, "applyUrl"),
        department: label(posting, "department"),
        team: label(posting, "function"),
        source_updated_at: datetime_from_iso(str_field(posting, "releasedDate")),
        metadata: json!({
            "board": board,
            "ref_number": str_field(posting, "refNumber"),
            "experience_level": label(posting, "experienceLevel"),
            "industry": label(posting, "industry"),
            "country_code": posting.pointer("/location/country").and_then(Value::as_str),
            "released_at": str_field(posting, "releasedDate"),
        }),
        warnings,
    };
    finalize(ID, board, draft).into()
}

fn base(ctx: &SourceContext) -> String {
    ctx.base_url(ID, DEFAULT_BASE_URL).trim_end_matches('/').to_string()
}

async fn fetch_board(ctx: &SourceContext, board: &str) -> Result<BoardFetch, SourceError> {
    ensure_slug(board)?;
    let base = base(ctx);
    let mut fetch = BoardFetch::new(ID, board);
    let mut summaries: Vec<Value> = Vec::new();
    let mut offset = 0usize;
    loop {
        if fetch.pages >= ctx.max_pages {
            fetch.warnings.push(format!("Stopped after {} pages; the board may have more postings.", ctx.max_pages));
            break;
        }
        if fetch.pages > 0 && !ctx.page_delay.is_zero() {
            tokio::time::sleep(ctx.page_delay).await;
        }
        let data = ctx.get_json(&format!("{base}/{board}/postings?limit={PAGE_SIZE}&offset={offset}")).await?;
        let page = data
            .get("content")
            .and_then(Value::as_array)
            .ok_or_else(|| SourceError::invalid_response("SmartRecruiters response did not contain a `content` list"))?;
        fetch.pages += 1;
        fetch.raw_count += page.len();
        let total = data.get("totalFound").and_then(Value::as_u64).unwrap_or(0) as usize;
        let before = summaries.len();
        summaries.extend(page.iter().cloned());
        offset += page.len();
        if page.len() < PAGE_SIZE || offset >= total || summaries.len() == before {
            break;
        }
    }

    // Full details for the first postings; summaries for the rest.
    let mut detailed = 0usize;
    for summary in &summaries {
        let id = str_field(summary, "id").filter(|i| valid_slug(i));
        let detail = match id {
            Some(id) if detailed < MAX_DETAILS => {
                detailed += 1;
                if !ctx.page_delay.is_zero() {
                    tokio::time::sleep(ctx.page_delay).await;
                }
                match ctx.get_json(&format!("{base}/{board}/postings/{id}")).await {
                    Ok(d) if d.is_object() => Some(d),
                    _ => None,
                }
            }
            _ => None,
        };
        fetch.push(parse_posting(detail.as_ref().unwrap_or(summary), board));
    }
    if summaries.len() > MAX_DETAILS {
        fetch.warnings.push(format!(
            "{} postings are listed without descriptions (details are fetched for the first {MAX_DETAILS}).",
            summaries.len() - MAX_DETAILS
        ));
    }
    Ok(fetch)
}

async fn fetch_posting(ctx: &SourceContext, board: &str, id: &str) -> Result<SourcePosting, SourceError> {
    ensure_slug(board)?;
    if !valid_slug(id) {
        return Err(SourceError::invalid_board("Invalid SmartRecruiters posting id"));
    }
    let data = ctx.get_json(&format!("{}/{board}/postings/{id}", base(ctx))).await?;
    parse_posting(&data, board).into_posting()
}

impl SourceAdapter for SmartRecruiters {
    fn id(&self) -> &'static str {
        ID
    }

    fn display_name(&self) -> &'static str {
        "SmartRecruiters"
    }

    fn capabilities(&self) -> SourceCapabilities {
        SourceCapabilities {
            pagination: true,
            posting_detail: true,
            separate_apply_url: true,
            compensation: false,
            employment_type: true,
            workplace_type: true,
        }
    }

    fn board_hint(&self) -> &'static str {
        "AcmeCorp or https://jobs.smartrecruiters.com/AcmeCorp"
    }

    /// `jobs.smartrecruiters.com/{company}/…`, `careers.smartrecruiters.com/{company}`,
    /// `api.smartrecruiters.com/v1/companies/{company}/…`.
    fn board_from_url(&self, url: &ParsedUrl) -> Option<String> {
        let board = match url.host.as_str() {
            "jobs.smartrecruiters.com" | "careers.smartrecruiters.com" => url.segment(0),
            "api.smartrecruiters.com" => match (url.segment(0), url.segment(1)) {
                (Some("v1"), Some("companies")) => url.segment(2),
                _ => None,
            },
            _ => None,
        }?;
        // Company identifiers are case-sensitive in public URLs: keep as is.
        let board = board.trim();
        (valid_slug(board) && !matches!(board.to_ascii_lowercase().as_str(), "oneclick-ui" | "sr-jobs")).then(|| board.to_string())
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
    use crate::jobs::sources::parse_http_url;
    use serde_json::json;

    fn detail() -> Value {
        json!({
            "id": "744000012345678", "name": "Senior Rust Engineer", "refNumber": "REF123",
            "company": {"identifier": "AcmeCorp", "name": "Acme Corp"},
            "releasedDate": "2026-12-05T09:30:00.000Z",
            "location": {"city": "Bengaluru", "region": "Karnataka", "country": "in", "remote": false, "hybrid": true},
            "department": {"label": "Engineering"}, "function": {"label": "Software Development"},
            "typeOfEmployment": {"label": "Full-time"}, "experienceLevel": {"label": "Mid-Senior Level"},
            "applyUrl": "https://jobs.smartrecruiters.com/oneclick-ui/company/AcmeCorp/publication/abc",
            "jobAd": {"sections": {
                "companyDescription": {"title": "Company Description", "text": "<p>We build things.</p>"},
                "jobDescription": {"title": "Job Description", "text": "<p>Design services in <b>Rust</b>.</p>"},
                "qualifications": {"title": "Qualifications", "text": "<ul><li>5+ years</li></ul>"},
                "additionalInformation": {"title": "Additional Information", "text": ""}
            }}
        })
    }

    #[test]
    fn parses_a_full_posting() {
        let ParseOutcome::Accepted(p) = parse_posting(&detail(), "AcmeCorp") else { panic!("not accepted") };
        assert_eq!(p.external_id, "744000012345678");
        assert_eq!(p.job.title, "Senior Rust Engineer");
        assert_eq!(p.job.company, "Acme Corp");
        assert_eq!(p.job.location.as_deref(), Some("Bengaluru, Karnataka, India"));
        assert_eq!(p.job.work_arrangement.as_deref(), Some("hybrid"));
        assert_eq!(p.job.employment_type.as_deref(), Some("Full-time"));
        assert_eq!(p.job.job_url.as_deref(), Some("https://jobs.smartrecruiters.com/AcmeCorp/744000012345678"));
        assert!(p.apply_url.as_deref().unwrap().contains("oneclick-ui"));
        let d = p.job.description.as_deref().unwrap();
        assert!(d.starts_with("Design services in Rust"), "{d}");
        assert!(d.contains("Qualifications") && d.contains("5+ years"));
        assert!(!d.contains("Additional Information"), "empty sections are skipped");
        assert_eq!(p.job.posted_at.map(|d| d.to_string()).as_deref(), Some("2026-12-05"));
        assert!(p.warnings.is_empty());
    }

    #[test]
    fn summaries_are_kept_with_a_warning_and_remote_is_detected() {
        let summary = json!({
            "id": "744000099", "name": "Data Engineer", "company": {"name": "Acme Corp"},
            "location": {"city": "Pune", "country": "in", "remote": true}
        });
        let ParseOutcome::Accepted(p) = parse_posting(&summary, "AcmeCorp") else { panic!() };
        assert_eq!(p.job.work_arrangement.as_deref(), Some("remote"));
        assert_eq!(p.job.location.as_deref(), Some("Remote (Pune, India)"));
        assert!(p.warnings.iter().any(|w| w.contains("Summary only")));
    }

    #[test]
    fn recognises_board_urls() {
        let a = SmartRecruiters;
        let board = |u: &str| a.board_from_url(&parse_http_url(u).unwrap());
        assert_eq!(board("https://jobs.smartrecruiters.com/AcmeCorp/744000012345678-senior-rust-engineer").as_deref(), Some("AcmeCorp"));
        assert_eq!(board("https://careers.smartrecruiters.com/AcmeCorp").as_deref(), Some("AcmeCorp"));
        assert_eq!(board("https://api.smartrecruiters.com/v1/companies/AcmeCorp/postings").as_deref(), Some("AcmeCorp"));
        assert_eq!(board("https://jobs.smartrecruiters.com/oneclick-ui/company/x"), None);
        assert_eq!(board("https://example.com/AcmeCorp"), None);
    }
}
