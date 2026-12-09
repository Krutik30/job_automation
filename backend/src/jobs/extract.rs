//! Extract a job draft from a posting URL.
//!
//! Order: known ATS APIs (Greenhouse, Lever, Ashby) → schema.org JobPosting
//! JSON-LD embedded in the page → page metadata + visible text.
//! The result is a draft for the user to review before saving.

use chrono::NaiveDate;
use serde::Serialize;
use serde_json::Value;

use super::{
    JobInput, http_client, sources,
    text::{decode_entities, html_to_text, truncate},
};

#[derive(Debug, Serialize)]
pub struct ExtractResult {
    pub draft: JobInput,
    pub method: String,
    pub warnings: Vec<String>,
}

struct ParsedUrl {
    host: String,
    segments: Vec<String>,
    query: String,
}

fn parse_url(url: &str) -> Option<ParsedUrl> {
    let (_, rest) = url.split_once("://")?;
    let rest = rest.split('#').next().unwrap_or(rest);
    let (host_path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (host, path) = match host_path.find('/') {
        Some(i) => (&host_path[..i], &host_path[i..]),
        None => (host_path, ""),
    };
    Some(ParsedUrl {
        host: host.to_ascii_lowercase(),
        segments: path.split('/').filter(|s| !s.is_empty()).map(str::to_string).collect(),
        query: query.to_string(),
    })
}

fn query_param(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        k.eq_ignore_ascii_case(key).then(|| v.to_string())
    })
}

pub fn source_from_host(host: &str) -> &'static str {
    let h = host.trim_start_matches("www.");
    let table: &[(&str, &str)] = &[
        ("linkedin.com", "linkedin"),
        ("indeed.", "indeed"),
        ("naukri.com", "naukri"),
        ("glassdoor.", "glassdoor"),
        ("wellfound.com", "wellfound"),
        ("angel.co", "wellfound"),
        ("greenhouse.io", "greenhouse"),
        ("lever.co", "lever"),
        ("ashbyhq.com", "ashby"),
        ("myworkdayjobs.com", "workday"),
        ("smartrecruiters.com", "smartrecruiters"),
        ("instahyre.com", "instahyre"),
        ("foundit.", "foundit"),
        ("monster.", "monster"),
        ("dice.com", "dice"),
        ("ycombinator.com", "ycombinator"),
        ("workable.com", "workable"),
        ("bamboohr.com", "bamboohr"),
        ("jobvite.com", "jobvite"),
        ("icims.com", "icims"),
    ];
    table
        .iter()
        .find(|(needle, _)| h.contains(needle))
        .map(|(_, name)| *name)
        .unwrap_or("company_site")
}

pub async fn extract_from_url(url: &str) -> Result<ExtractResult, String> {
    let url = url.trim();
    let lower = url.to_ascii_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        return Err("URL must start with http:// or https://".into());
    }
    let parsed = parse_url(url).ok_or("Invalid URL")?;

    // --- Known ATS APIs ----------------------------------------------------
    if parsed.host.ends_with("greenhouse.io") {
        let seg = &parsed.segments;
        let from_path = seg.iter().position(|s| s == "jobs").and_then(|pos| {
            match (pos.checked_sub(1).and_then(|i| seg.get(i)), seg.get(pos + 1)) {
                (Some(board), Some(id)) if board.as_str() != "embed" => Some((board.clone(), id.clone())),
                _ => None,
            }
        });
        let target = from_path.or_else(|| {
            let board = query_param(&parsed.query, "for")?;
            let id = query_param(&parsed.query, "token")?;
            Some((board, id))
        });

        if let Some((board, id)) = target {
            let id: String = id.chars().take_while(|c| c.is_ascii_digit()).collect();
            if sources::valid_slug(&board) && !id.is_empty() {
                let mut draft = sources::greenhouse_job(&board, &id).await?;
                draft.job_url = draft.job_url.or_else(|| Some(url.to_string()));
                return Ok(ExtractResult { draft, method: "greenhouse_api".into(), warnings: vec![] });
            }
        }
    }

    if parsed.host == "jobs.lever.co" && parsed.segments.len() >= 2 {
        let (company, id) = (&parsed.segments[0], &parsed.segments[1]);
        if sources::valid_slug(company) && sources::valid_slug(id) {
            let mut draft = sources::lever_job(company, id).await?;
            draft.job_url = draft.job_url.or_else(|| Some(url.to_string()));
            return Ok(ExtractResult { draft, method: "lever_api".into(), warnings: vec![] });
        }
    }

    if parsed.host == "jobs.ashbyhq.com" && parsed.segments.len() >= 2 {
        let (org, id) = (&parsed.segments[0], &parsed.segments[1]);
        if sources::valid_slug(org) && sources::valid_slug(id) {
            if let Ok(mut draft) = sources::ashby_job(org, id).await {
                draft.job_url = draft.job_url.or_else(|| Some(url.to_string()));
                return Ok(ExtractResult { draft, method: "ashby_api".into(), warnings: vec![] });
            }
        }
    }

    // --- Generic page ------------------------------------------------------
    let source = source_from_host(&parsed.host).to_string();
    let response = http_client()
        .get(url)
        .header("accept", "text/html,application/xhtml+xml")
        .header("accept-language", "en-US,en;q=0.9")
        .send()
        .await
        .map_err(|e| format!("Could not fetch the page: {e}"))?;

    let status = response.status();
    if !status.is_success() {
        return Err(format!(
            "The page responded with HTTP {status}. The site may block automated access — paste the job description manually."
        ));
    }
    let html = response
        .text()
        .await
        .map_err(|e| format!("Could not read the page: {e}"))?;
    let html = if html.len() > 4_000_000 {
        html.chars().take(4_000_000).collect()
    } else {
        html
    };

    let mut warnings = Vec::new();

    if let Some(posting) = find_job_posting(&html) {
        let mut draft = job_posting_to_input(&posting);
        draft.source = Some(source.clone());
        draft.job_url = Some(url.to_string());
        if draft.company.is_empty() {
            draft.company = meta_content(&html, "og:site_name").unwrap_or_default();
        }
        if draft.title.is_empty() {
            draft.title = page_title(&html).unwrap_or_default();
        }
        if draft.description.as_deref().unwrap_or("").chars().count() < 200 {
            warnings.push("The posting's description looks short; compare it with the original page.".into());
        }
        if draft.company.is_empty() {
            warnings.push("Company name not found; please fill it in.".into());
        }
        return Ok(ExtractResult { draft, method: "json_ld".into(), warnings });
    }

    // Fallback: metadata + visible text.
    let title = meta_content(&html, "og:title").or_else(|| page_title(&html)).unwrap_or_default();
    let company = meta_content(&html, "og:site_name").unwrap_or_default();
    let body_text = html_to_text(&html);
    let description = truncate(&body_text, 20_000);

    let lower_text = body_text.to_lowercase();
    let walled = body_text.chars().count() < 400
        || lower_text.contains("sign in to view")
        || lower_text.contains("enable javascript")
        || lower_text.contains("join now to see")
        || (source == "linkedin" && lower_text.contains("sign in"));

    warnings.push("No structured job data found on the page; fields were guessed from page text. Review them carefully.".into());
    if walled {
        warnings.push("The page appears to require sign-in or JavaScript. Paste the job description manually.".into());
    }
    if company.is_empty() {
        warnings.push("Company name not found; please fill it in.".into());
    }

    Ok(ExtractResult {
        draft: JobInput {
            company,
            title: truncate(&title, 240),
            source: Some(source),
            job_url: Some(url.to_string()),
            description: Some(if walled { String::new() } else { description }),
            ..Default::default()
        },
        method: "page_text".into(),
        warnings,
    })
}

// ---------------------------------------------------------------------------
// HTML helpers
// ---------------------------------------------------------------------------

fn page_title(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let start = lower.find("<title")?;
    let open_end = start + lower[start..].find('>')? + 1;
    let end = open_end + lower[open_end..].find("</title>")?;
    let title = decode_entities(html[open_end..end].trim());
    (!title.is_empty()).then_some(title)
}

fn attr_value(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut search_from = 0;
    while let Some(rel) = lower[search_from..].find(name) {
        let pos = search_from + rel;
        let before_ok = pos == 0 || lower.as_bytes()[pos - 1].is_ascii_whitespace();
        let after = lower[pos + name.len()..].trim_start();
        if before_ok && after.starts_with('=') {
            let value_part = tag[tag.len() - after.len() + 1..].trim_start();
            let quote = value_part.chars().next()?;
            if quote == '"' || quote == '\'' {
                let inner = &value_part[1..];
                let end = inner.find(quote)?;
                return Some(decode_entities(&inner[..end]));
            }
            let end = value_part.find(|c: char| c.is_whitespace() || c == '>').unwrap_or(value_part.len());
            return Some(decode_entities(&value_part[..end]));
        }
        search_from = pos + name.len();
    }
    None
}

fn meta_content(html: &str, key: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let mut cursor = 0;
    while let Some(rel) = lower[cursor..].find("<meta") {
        let start = cursor + rel;
        let end = start + lower[start..].find('>').unwrap_or(lower.len() - start);
        let tag = &html[start..end];
        let matches_key = attr_value(tag, "property").as_deref() == Some(key)
            || attr_value(tag, "name").as_deref() == Some(key);
        if matches_key {
            if let Some(content) = attr_value(tag, "content").filter(|c| !c.trim().is_empty()) {
                return Some(content.trim().to_string());
            }
        }
        cursor = end.max(start + 5);
    }
    None
}

fn json_ld_blocks(html: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let mut blocks = Vec::new();
    let mut cursor = 0;
    while let Some(rel) = lower[cursor..].find("<script") {
        let start = cursor + rel;
        let Some(tag_end_rel) = lower[start..].find('>') else { break };
        let tag_end = start + tag_end_rel;
        let tag = &lower[start..tag_end];
        let Some(close_rel) = lower[tag_end..].find("</script>") else { break };
        let close = tag_end + close_rel;
        if tag.contains("ld+json") {
            blocks.push(html[tag_end + 1..close].trim().to_string());
        }
        cursor = close + 9;
    }
    blocks
}

fn is_job_posting(value: &Value) -> bool {
    match value.get("@type") {
        Some(Value::String(t)) => t.eq_ignore_ascii_case("JobPosting"),
        Some(Value::Array(types)) => types
            .iter()
            .any(|t| t.as_str().is_some_and(|t| t.eq_ignore_ascii_case("JobPosting"))),
        _ => false,
    }
}

fn search_posting(value: &Value) -> Option<Value> {
    match value {
        Value::Object(map) => {
            if is_job_posting(value) {
                return Some(value.clone());
            }
            if let Some(graph) = map.get("@graph") {
                if let Some(found) = search_posting(graph) {
                    return Some(found);
                }
            }
            map.values().find_map(search_posting)
        }
        Value::Array(items) => items.iter().find_map(search_posting),
        _ => None,
    }
}

fn find_job_posting(html: &str) -> Option<Value> {
    for block in json_ld_blocks(html) {
        let parsed = serde_json::from_str::<Value>(&block)
            .or_else(|_| serde_json::from_str::<Value>(&decode_entities(&block)))
            .or_else(|_| {
                // Strip control characters that sometimes break JSON-LD.
                let cleaned: String = block.chars().filter(|c| !c.is_control() || *c == ' ').collect();
                serde_json::from_str::<Value>(&cleaned)
            });
        if let Ok(value) = parsed {
            if let Some(posting) = search_posting(&value) {
                return Some(posting);
            }
        }
    }
    None
}

fn str_or_name(value: Option<&Value>) -> Option<String> {
    let result = match value? {
        Value::String(s) => Some(s.trim().to_string()),
        Value::Object(map) => map.get("name").and_then(Value::as_str).map(|s| s.trim().to_string()),
        Value::Array(items) => str_or_name(items.first()),
        _ => None,
    };
    result.filter(|s| !s.is_empty())
}

fn format_address(location: &Value) -> Option<String> {
    let address = location.get("address").unwrap_or(location);
    if let Some(s) = address.as_str() {
        return Some(s.trim().to_string()).filter(|s| !s.is_empty());
    }
    let parts: Vec<String> = ["addressLocality", "addressRegion", "addressCountry"]
        .iter()
        .filter_map(|key| str_or_name(address.get(*key)))
        .collect();
    let mut deduped: Vec<String> = Vec::new();
    for p in parts {
        if !deduped.iter().any(|d| d.eq_ignore_ascii_case(&p)) {
            deduped.push(p);
        }
    }
    (!deduped.is_empty()).then(|| deduped.join(", "))
}

fn pretty_employment(value: &str) -> String {
    match value.to_ascii_uppercase().replace(['-', ' '], "_").as_str() {
        "FULL_TIME" => "Full-time".into(),
        "PART_TIME" => "Part-time".into(),
        "CONTRACTOR" | "CONTRACT" => "Contract".into(),
        "TEMPORARY" => "Temporary".into(),
        "INTERN" | "INTERNSHIP" => "Internship".into(),
        "PER_DIEM" => "Per diem".into(),
        "VOLUNTEER" => "Volunteer".into(),
        _ => value.to_string(),
    }
}

fn number(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.replace(',', "").trim().parse().ok(),
        _ => None,
    }
}

fn job_posting_to_input(p: &Value) -> JobInput {
    let title = p.get("title").and_then(Value::as_str).map(|t| decode_entities(t.trim())).unwrap_or_default();
    let company = str_or_name(p.get("hiringOrganization")).map(|c| decode_entities(&c)).unwrap_or_default();
    let description = p
        .get("description")
        .and_then(Value::as_str)
        .map(html_to_text)
        .unwrap_or_default();

    // Locations
    let mut locations: Vec<String> = match p.get("jobLocation") {
        Some(Value::Array(items)) => items.iter().filter_map(format_address).collect(),
        Some(loc @ Value::Object(_)) => format_address(loc).into_iter().collect(),
        _ => vec![],
    };
    let remote = p
        .get("jobLocationType")
        .and_then(Value::as_str)
        .is_some_and(|t| t.eq_ignore_ascii_case("TELECOMMUTE"));
    if remote {
        let region = match p.get("applicantLocationRequirements") {
            Some(Value::Array(items)) => items.iter().filter_map(|i| str_or_name(Some(i))).collect::<Vec<_>>().join(", "),
            other => str_or_name(other).unwrap_or_default(),
        };
        locations.insert(0, if region.is_empty() { "Remote".into() } else { format!("Remote ({region})") });
    }
    let total_locations = locations.len();
    locations.truncate(3);
    let mut location = locations.join(" | ");
    if total_locations > 3 {
        location.push_str(&format!(" (+{} more)", total_locations - 3));
    }

    let employment_type = match p.get("employmentType") {
        Some(Value::String(s)) => Some(pretty_employment(s)),
        Some(Value::Array(items)) => {
            let v: Vec<String> = items.iter().filter_map(Value::as_str).map(pretty_employment).collect();
            (!v.is_empty()).then(|| v.join(", "))
        }
        _ => None,
    };

    // Salary
    let mut salary_min = None;
    let mut salary_max = None;
    let mut salary_currency = None;
    let mut salary_text = None;
    if let Some(base) = p.get("baseSalary") {
        salary_currency = base.get("currency").and_then(Value::as_str).map(str::to_string);
        let value = base.get("value").unwrap_or(&Value::Null);
        let unit = value
            .get("unitText")
            .and_then(Value::as_str)
            .map(|u| u.to_ascii_uppercase())
            .unwrap_or_else(|| "YEAR".into());
        let min = number(value.get("minValue")).or_else(|| number(value.get("value"))).or_else(|| number(Some(value)));
        let max = number(value.get("maxValue"));
        if unit == "YEAR" {
            salary_min = min.map(|v| v.round() as i64);
            salary_max = max.map(|v| v.round() as i64).filter(|m| salary_min.is_none_or(|mn| *m >= mn));
        }
        let fmt = |v: f64| {
            let n = v.round() as i64;
            let s = n.to_string();
            let mut out = String::new();
            for (i, c) in s.chars().enumerate() {
                if i > 0 && (s.len() - i).is_multiple_of(3) {
                    out.push(',');
                }
                out.push(c);
            }
            out
        };
        salary_text = match (min, max) {
            (Some(a), Some(b)) => Some(format!("{} {} - {} / {}", salary_currency.clone().unwrap_or_default(), fmt(a), fmt(b), unit.to_lowercase())),
            (Some(a), None) => Some(format!("{} {} / {}", salary_currency.clone().unwrap_or_default(), fmt(a), unit.to_lowercase())),
            _ => None,
        }
        .map(|s| s.trim().to_string());
    }

    let posted_at = p
        .get("datePosted")
        .and_then(Value::as_str)
        .and_then(|d| d.get(..10))
        .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok());

    JobInput {
        company,
        title,
        location: (!location.is_empty()).then_some(location),
        work_arrangement: remote.then(|| "remote".to_string()),
        employment_type,
        salary_text,
        salary_min,
        salary_max,
        salary_currency,
        description: Some(description),
        posted_at,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_json_ld_job_posting() {
        let html = r#"<html><head><title>Job</title>
        <script type="application/ld+json">{"@context":"https://schema.org","@type":"JobPosting",
        "title":"Backend Engineer","hiringOrganization":{"@type":"Organization","name":"Acme"},
        "description":"<p>Build APIs</p><ul><li>Rust</li></ul>",
        "jobLocation":{"@type":"Place","address":{"addressLocality":"Pune","addressCountry":"IN"}},
        "employmentType":"FULL_TIME","datePosted":"2026-11-30",
        "baseSalary":{"currency":"INR","value":{"minValue":2000000,"maxValue":3000000,"unitText":"YEAR"}}}
        </script></head><body></body></html>"#;
        let posting = find_job_posting(html).expect("posting");
        let draft = job_posting_to_input(&posting);
        assert_eq!(draft.title, "Backend Engineer");
        assert_eq!(draft.company, "Acme");
        assert_eq!(draft.location.as_deref(), Some("Pune, IN"));
        assert_eq!(draft.employment_type.as_deref(), Some("Full-time"));
        assert_eq!(draft.salary_min, Some(2_000_000));
        assert!(draft.description.unwrap().contains("• Rust"));
    }

    #[test]
    fn reads_meta_tags() {
        let html = r#"<meta property="og:title" content="Engineer &amp; Co"><meta name="description" content="x">"#;
        assert_eq!(meta_content(html, "og:title").as_deref(), Some("Engineer & Co"));
    }
}
