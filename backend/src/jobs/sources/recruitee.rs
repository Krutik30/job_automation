//! Recruitee public Careers Site API (no authentication).
//!
//! - `GET https://{company}.recruitee.com/api/offers/`  all published offers
//!   (not paginated). Docs: https://docs.recruitee.com/reference/offers
//!
//! Used by many Indian and European companies; the board is the careers
//! subdomain (`acme` for `acme.recruitee.com`). Rate limits are not
//! documented, so imports stay one request per board.

use serde_json::{Value, json};

use super::{
    BoardFetch, BoxFuture, Draft, ParseOutcome, ParsedUrl, SourceAdapter, SourceCapabilities,
    SourceContext, SourceError, SourcePosting, arrangement_from_text, date_from_iso, ensure_slug,
    finalize, int_field, join_locations, prettify_slug, rejected_not_object,
    str_field, valid_slug,
};
use crate::jobs::{JobInput, text::html_to_text};

pub const ID: &str = "recruitee";
/// `{board}` is replaced by the company subdomain.
const DEFAULT_BASE_URL: &str = "https://{board}.recruitee.com/api/offers";

pub struct Recruitee;

/// "City, State, Country" for one entry of `locations[]`.
fn location_label(loc: &Value) -> Option<String> {
    let parts: Vec<String> = ["city", "state", "country"].iter().filter_map(|k| str_field(loc, k)).collect();
    (!parts.is_empty()).then(|| parts.join(", "))
}

/// `employment_type_code` values → display label.
fn employment_label(code: &str) -> String {
    match code {
        "fulltime" | "fulltime_permanent" | "fulltime_fixed_term" => "Full-time".into(),
        "parttime" | "parttime_permanent" | "parttime_fixed_term" => "Part-time".into(),
        "contract" | "freelance" => "Contract".into(),
        "internship" | "traineeship" => "Internship".into(),
        "temporary" => "Temporary".into(),
        other => other.replace('_', " "),
    }
}

/// Recruitee flags are explicit booleans; only trust a single true flag.
fn arrangement(offer: &Value) -> Option<String> {
    let flag = |k: &str| offer.get(k).and_then(Value::as_bool).unwrap_or(false);
    match (flag("remote"), flag("hybrid"), flag("on_site")) {
        (true, false, false) => Some("remote".into()),
        (false, true, false) => Some("hybrid".into()),
        (false, false, true) => Some("onsite".into()),
        _ => None,
    }
}

/// Salary text only from structured data; numbers kept only when annual.
fn salary(offer: &Value) -> (Option<String>, Option<i64>, Option<i64>, Option<String>) {
    let Some(s) = offer.get("salary").filter(|s| s.is_object()) else { return (None, None, None, None) };
    let (min, max) = (int_field(s, "min"), int_field(s, "max"));
    let currency = str_field(s, "currency");
    let period = str_field(s, "period").map(|p| p.to_ascii_lowercase());
    if min.is_none() && max.is_none() {
        return (None, None, None, None);
    }
    let range = match (min, max) {
        (Some(a), Some(b)) if a != b => format!("{a}–{b}"),
        (Some(a), _) | (None, Some(a)) => a.to_string(),
        (None, None) => String::new(),
    };
    let text = format!(
        "{range}{}{}",
        currency.as_deref().map(|c| format!(" {c}")).unwrap_or_default(),
        period.as_deref().map(|p| format!(" per {p}")).unwrap_or_default()
    );
    let annual = matches!(period.as_deref(), Some("year" | "yearly" | "annual" | "annually"));
    if annual { (Some(text), min, max, currency) } else { (Some(text), None, None, None) }
}

/// Normalize one Recruitee offer.
pub fn parse_posting(offer: &Value, board: &str) -> ParseOutcome {
    if !offer.is_object() {
        return ParseOutcome::Rejected(rejected_not_object());
    }
    let locations: Vec<String> = offer
        .get("locations")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(location_label).collect())
        .unwrap_or_default();
    let location = join_locations(str_field(offer, "location"), locations.clone());
    let work_arrangement = arrangement(offer).or_else(|| arrangement_from_text(location.as_deref()));

    let mut description = str_field(offer, "description").map(|d| html_to_text(&d)).unwrap_or_default();
    if let Some(req) = str_field(offer, "requirements").map(|r| html_to_text(&r)).filter(|r| !r.is_empty()) {
        description = format!("{description}\n\nRequirements\n{req}").trim().to_string();
    }
    let (salary_text, salary_min, salary_max, salary_currency) = salary(offer);
    let employment = str_field(offer, "employment_type_code");

    let draft = Draft {
        external_id: str_field(offer, "id"),
        job: JobInput {
            company: str_field(offer, "company_name").unwrap_or_else(|| prettify_slug(board)),
            title: str_field(offer, "title").unwrap_or_default(),
            location,
            work_arrangement,
            employment_type: employment.as_deref().map(employment_label),
            salary_text,
            salary_min,
            salary_max,
            salary_currency,
            source_job_id: str_field(offer, "id"),
            job_url: str_field(offer, "careers_url"),
            description: Some(description),
            posted_at: date_from_iso(str_field(offer, "published_at")),
            ..Default::default()
        },
        apply_url: str_field(offer, "careers_apply_url"),
        department: str_field(offer, "department"),
        team: None,
        source_updated_at: None,
        metadata: json!({
            "board": board,
            "slug": str_field(offer, "slug"),
            "employment_type_code": employment,
            "experience_code": str_field(offer, "experience_code"),
            "locations": locations,
            "country_code": str_field(offer, "country_code"),
            "published_at": str_field(offer, "published_at"),
        }),
        warnings: Vec::new(),
    };
    finalize(ID, board, draft).into()
}

fn offers_url(ctx: &SourceContext, board: &str) -> String {
    format!("{}/", ctx.base_url(ID, DEFAULT_BASE_URL).replace("{board}", board).trim_end_matches('/'))
}

async fn fetch_board(ctx: &SourceContext, board: &str) -> Result<BoardFetch, SourceError> {
    ensure_slug(board)?;
    let data = ctx.get_json(&offers_url(ctx, board)).await?;
    let offers = data
        .get("offers")
        .and_then(Value::as_array)
        .ok_or_else(|| SourceError::invalid_response("Recruitee response did not contain an `offers` list"))?;
    let mut fetch = BoardFetch::new(ID, board);
    fetch.pages = 1;
    fetch.raw_count = offers.len();
    for offer in offers {
        fetch.push(parse_posting(offer, board));
    }
    Ok(fetch)
}

async fn fetch_posting(ctx: &SourceContext, board: &str, id: &str) -> Result<SourcePosting, SourceError> {
    if !valid_slug(id) {
        return Err(SourceError::invalid_board("Invalid Recruitee offer id"));
    }
    let fetch = fetch_board(ctx, board).await?;
    fetch
        .postings
        .into_iter()
        .find(|p| p.external_id == id)
        .ok_or_else(|| SourceError::not_found("Offer not found on the Recruitee careers site (it may have closed)."))
}

impl SourceAdapter for Recruitee {
    fn id(&self) -> &'static str {
        ID
    }

    fn display_name(&self) -> &'static str {
        "Recruitee"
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
        "acme or https://acme.recruitee.com"
    }

    fn board_from_url(&self, url: &ParsedUrl) -> Option<String> {
        url.host
            .strip_suffix(".recruitee.com")
            .filter(|sub| !sub.contains('.') && valid_slug(sub))
            .map(str::to_string)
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
    use serde_json::json;

    #[test]
    fn parses_offer_with_india_location_and_annual_salary() {
        let offer = json!({
            "id": 42, "title": "Backend Engineer", "company_name": "Acme India",
            "locations": [{"city": "Bengaluru", "state": "Karnataka", "country": "India"}],
            "remote": false, "hybrid": true, "on_site": false,
            "description": "<p>Build APIs in Rust.</p>", "requirements": "<ul><li>3+ years</li></ul>",
            "published_at": "2026-12-01 10:00:00 UTC", "employment_type_code": "fulltime",
            "careers_url": "https://acme.recruitee.com/o/backend-engineer",
            "careers_apply_url": "https://acme.recruitee.com/o/backend-engineer/c/new",
            "salary": {"min": "1800000", "max": "2400000", "currency": "INR", "period": "year"}
        });
        let ParseOutcome::Accepted(p) = parse_posting(&offer, "acme") else { panic!("not accepted") };
        assert_eq!(p.external_id, "42");
        assert_eq!(p.job.company, "Acme India");
        assert_eq!(p.job.location.as_deref(), Some("Bengaluru, Karnataka, India"));
        assert_eq!(p.job.work_arrangement.as_deref(), Some("hybrid"));
        assert_eq!(p.job.salary_min, Some(1_800_000));
        assert_eq!(p.job.salary_currency.as_deref(), Some("INR"));
        assert!(p.job.description.as_deref().unwrap().contains("3+ years"));
        assert_eq!(p.job.posted_at.map(|d| d.to_string()).as_deref(), Some("2026-12-01"));
    }

    #[test]
    fn monthly_salary_is_text_only_and_missing_salary_is_none() {
        let monthly = json!({"id": 1, "title": "Intern", "salary": {"min": 20000, "max": 20000, "currency": "INR", "period": "month"}});
        let ParseOutcome::Accepted(p) = parse_posting(&monthly, "acme") else { panic!() };
        assert_eq!(p.job.salary_text.as_deref(), Some("20000 INR per month"));
        assert_eq!(p.job.salary_min, None);
        let none = json!({"id": 2, "title": "Engineer"});
        let ParseOutcome::Accepted(p) = parse_posting(&none, "acme") else { panic!() };
        assert_eq!(p.job.salary_text, None);
        assert_eq!(p.job.work_arrangement, None);
    }
}
