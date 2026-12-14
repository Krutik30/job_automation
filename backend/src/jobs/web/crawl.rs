//! Permitted crawling of employer career pages and job-detail pages.
//!
//! Every request goes through `netguard` (public addresses only, size caps,
//! honest user agent), is checked against robots.txt and paced per host.
//! Nothing behind a login, paywall, CAPTCHA or anti-bot challenge is
//! attempted: such pages answer 401/403/429 (or a challenge page with no job
//! data), and are recorded as failures, never retried around.

use chrono::{NaiveDate, Utc};
use regex::Regex;
use reqwest::Url;
use serde_json::{Value, json};
use std::sync::OnceLock;

use super::{
    Stats,
    registry::{self, UrlKind},
    robots,
};
use crate::jobs::{
    JobInput, extract, netguard,
    sources::{self, Draft, SourcePosting},
    text::html_to_text,
};

pub const SOURCE: &str = "web";
const PAGE_BYTES: usize = 3 * 1024 * 1024;
const XML_BYTES: usize = 8 * 1024 * 1024;

/// Origin (`scheme://host[:port]`) and path+query of a URL.
pub fn split(url: &str) -> Option<(String, String, String)> {
    let u = Url::parse(url).ok()?;
    let host = u.host_str()?.to_ascii_lowercase();
    let origin = u.origin().ascii_serialization();
    let mut path = u.path().to_string();
    if let Some(q) = u.query() {
        path.push('?');
        path.push_str(q);
    }
    Some((origin, host, path))
}

pub enum PageError {
    /// robots.txt disallows the page (or robots.txt is unreachable).
    Robots,
    /// Host asks for a longer crawl delay than we accept per run.
    TooSlow,
    /// Access refused (401/403/429/451) — never bypassed.
    Refused(u16),
    Fetch(String),
}

/// Robots-checked, paced fetch of one page.
pub async fn polite_fetch(url: &str, accept: &str, max: usize, stats: &mut Stats) -> Result<netguard::Fetched, PageError> {
    let (origin, host, path) = split(url).ok_or_else(|| PageError::Fetch("Invalid URL".into()))?;
    let rules = robots::for_origin(&origin).await;
    if !rules.allowed(&path) {
        stats.robots_blocked += 1;
        return Err(PageError::Robots);
    }
    if rules.delay() > robots::MAX_DELAY {
        return Err(PageError::TooSlow);
    }
    robots::pace(&host, rules.delay()).await;
    stats.pages_inspected += 1;
    let page = netguard::fetch(url, accept, max).await.map_err(PageError::Fetch)?;
    match page.status {
        200..=299 => Ok(page),
        401 | 403 | 429 | 451 => {
            if page.status == 429 {
                stats.rate_limited += 1;
            }
            Err(PageError::Refused(page.status))
        }
        other => Err(PageError::Fetch(format!("HTTP {other}"))),
    }
}

/// Stable posting id for a page URL (fragment and tracking removed).
fn page_id(url: &str) -> String {
    sources::fnv1a64(&[&crate::jobs::normalize_url(url)])
}

/// Extract one posting from a fetched page. JSON-LD `JobPosting` gives a
/// high-confidence result. Pages without structured data are accepted only
/// when they clearly look like a single job ad, and are marked
/// low-confidence. Expired postings (`validThrough` in the past) are
/// rejected and counted.
pub fn extract_posting(url: &str, html: &str, stats: &mut Stats) -> Option<SourcePosting> {
    let host = split(url).map(|(_, h, _)| h).unwrap_or_default();
    let (job, method, confidence, valid_through, mut warnings) = if let Some(p) = extract::find_job_posting(html) {
        let job = extract::job_posting_to_input(&p);
        let until = p.get("validThrough").and_then(Value::as_str).and_then(|v| NaiveDate::parse_from_str(v.get(..10).unwrap_or(v), "%Y-%m-%d").ok());
        (job, "json_ld", "high", until, Vec::new())
    } else {
        let title = extract::meta_content(html, "og:title").or_else(|| extract::page_title(html)).unwrap_or_default();
        let text = html_to_text(html);
        let lower = text.to_lowercase();
        let looks_like_job = text.chars().count() >= 400
            && ["responsibilit", "requirement", "qualification", "experience"].iter().filter(|w| lower.contains(*w)).count() >= 2
            && (lower.contains("apply") || lower.contains("application"));
        if title.trim().is_empty() || !looks_like_job {
            stats.extraction_failures += 1;
            return None;
        }
        let company = extract::meta_content(html, "og:site_name").unwrap_or_default();
        let job = JobInput { title, company, description: Some(text), ..Default::default() };
        (job, "html_text", "low", None, vec!["Extracted from page text without structured data; check title, company and location.".to_string()])
    };
    if let Some(until) = valid_through
        && until < Utc::now().date_naive()
    {
        stats.expired += 1;
        return None;
    }
    if confidence == "low" {
        stats.low_confidence += 1;
    }
    let mut job = job;
    job.job_url = Some(url.to_string());
    job.source_job_id = Some(page_id(url));
    let draft = Draft {
        external_id: job.source_job_id.clone(),
        job,
        apply_url: Some(url.to_string()),
        metadata: json!({
            "board": host,
            "discovered_url": url,
            "extraction_method": method,
            "extraction_confidence": confidence,
            "expires_at": valid_through.map(|d| d.to_string()),
        }),
        warnings: std::mem::take(&mut warnings),
        ..Default::default()
    };
    match sources::finalize(SOURCE, &host, draft) {
        Ok(posting) => Some(posting),
        Err(_) => {
            stats.extraction_failures += 1;
            None
        }
    }
}

/// Fetch one job page and extract it.
pub async fn job_page(url: &str, stats: &mut Stats) -> Option<SourcePosting> {
    match polite_fetch(url, "text/html,application/xhtml+xml", PAGE_BYTES, stats).await {
        Ok(page) => extract_posting(&page.final_url, &page.body, stats),
        Err(PageError::Fetch(_)) => {
            stats.extraction_failures += 1;
            None
        }
        Err(_) => None,
    }
}

fn href_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"(?i)<a\s[^>]*href\s*=\s*["']([^"'#]+)["']"#).expect("href regex"))
}
fn feed_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"(?i)<link\s[^>]*type\s*=\s*["']application/(?:rss|atom)\+xml["'][^>]*href\s*=\s*["']([^"']+)["']"#).expect("feed regex")
    })
}
fn loc_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?is)<(?:loc|link)>\s*(?:<!\[CDATA\[)?\s*(https?://[^<\s\]]+)").expect("loc regex"))
}
fn atom_link_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"(?i)<link\s[^>]*href\s*=\s*["'](https?://[^"']+)["']"#).expect("atom regex"))
}

/// What a career page links to.
#[derive(Debug, Default)]
pub struct PageLinks {
    pub boards: Vec<(&'static str, String)>,
    pub job_pages: Vec<String>,
    pub feeds: Vec<String>,
}

/// Links on a career page: ATS boards (any host), job pages on the same
/// site, RSS/Atom feeds.
pub fn links(base: &str, html: &str) -> PageLinks {
    let mut out = PageLinks::default();
    let Ok(base_url) = Url::parse(base) else { return out };
    let base_host = base_url.host_str().unwrap_or("").trim_start_matches("www.").to_string();
    for cap in href_re().captures_iter(html).take(2000) {
        let Ok(abs) = base_url.join(cap[1].trim()) else { continue };
        let abs = abs.to_string();
        match registry::classify(&abs) {
            UrlKind::AtsBoard { source, board } => {
                if !out.boards.contains(&(source, board.clone())) {
                    out.boards.push((source, board));
                }
            }
            UrlKind::JobPage { host } if host == base_host => {
                if !out.job_pages.contains(&abs) {
                    out.job_pages.push(abs);
                }
            }
            _ => {}
        }
    }
    for cap in feed_re().captures_iter(html).take(5) {
        if let Ok(abs) = base_url.join(cap[1].trim()) {
            out.feeds.push(abs.to_string());
        }
    }
    out
}

/// URLs listed in a sitemap, sitemap index (one level) or RSS/Atom feed,
/// keeping job-detail URLs of the same host.
pub async fn listed_job_urls(url: &str, host: &str, stats: &mut Stats, limit: usize) -> Vec<String> {
    let mut queue = vec![url.to_string()];
    let mut out = Vec::new();
    let mut fetched = 0;
    while let Some(next) = queue.pop() {
        if fetched >= 4 || out.len() >= limit {
            break;
        }
        fetched += 1;
        let Ok(doc) = polite_fetch(&next, "application/xml,text/xml,application/rss+xml,application/atom+xml", XML_BYTES, stats).await else {
            continue;
        };
        let is_index = doc.body.contains("<sitemapindex");
        let mut urls: Vec<String> = loc_re().captures_iter(&doc.body).map(|c| c[1].to_string()).collect();
        urls.extend(atom_link_re().captures_iter(&doc.body).map(|c| c[1].to_string()));
        for u in urls {
            if is_index {
                let l = u.to_ascii_lowercase();
                if (l.contains("job") || l.contains("career") || l.contains("position")) && queue.len() < 3 {
                    queue.push(u);
                }
            } else if let UrlKind::JobPage { host: h } = registry::classify(&u)
                && h == host
                && !out.contains(&u)
            {
                out.push(u);
                if out.len() >= limit {
                    break;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const JSON_LD: &str = r#"<html><head><script type="application/ld+json">
      {"@context":"https://schema.org","@type":"JobPosting","title":"Rust Engineer",
       "hiringOrganization":{"name":"Acme"},"description":"<p>Build services in Rust.</p>",
       "datePosted":"2026-12-01","validThrough":"2099-01-01",
       "jobLocation":{"address":{"addressLocality":"Bengaluru","addressCountry":"IN"}}}
    </script></head><body>x</body></html>"#;

    #[test]
    fn json_ld_postings_are_high_confidence() {
        let mut stats = Stats::default();
        let p = extract_posting("https://careers.acme.example/jobs/rust-engineer-1", JSON_LD, &mut stats).expect("posting");
        assert_eq!(p.source, "web");
        assert_eq!(p.job.title, "Rust Engineer");
        assert_eq!(p.job.company, "Acme");
        assert_eq!(p.metadata["extraction_confidence"], "high");
        assert_eq!(p.job.job_url.as_deref(), Some("https://careers.acme.example/jobs/rust-engineer-1"));
        // Same page, same id (deduplication across runs).
        let again = extract_posting("https://careers.acme.example/jobs/rust-engineer-1?utm_source=x", JSON_LD, &mut stats).unwrap();
        assert_eq!(p.external_id, again.external_id);
    }

    #[test]
    fn expired_and_non_job_pages_are_not_accepted() {
        let mut stats = Stats::default();
        let expired = JSON_LD.replace("2099-01-01", "2020-01-01");
        assert!(extract_posting("https://acme.example/jobs/1", &expired, &mut stats).is_none());
        assert_eq!(stats.expired, 1);
        assert!(extract_posting("https://acme.example/jobs/2", "<html><title>Blog</title><p>Hello</p></html>", &mut stats).is_none());
        assert_eq!(stats.extraction_failures, 1);
    }

    #[test]
    fn finds_ats_boards_job_links_and_feeds_on_career_pages() {
        let html = r#"<a href="https://boards.greenhouse.io/acme">Open roles</a>
            <a href="/careers/jobs/backend-engineer-42">Backend</a>
            <a href="https://other.example/jobs/x/y">elsewhere</a>
            <link rel="alternate" type="application/rss+xml" href="/jobs/feed.xml">"#;
        let l = links("https://www.acme.example/careers", html);
        assert_eq!(l.boards, vec![("greenhouse", "acme".to_string())]);
        assert_eq!(l.job_pages, vec!["https://www.acme.example/careers/jobs/backend-engineer-42".to_string()]);
        assert_eq!(l.feeds, vec!["https://www.acme.example/jobs/feed.xml".to_string()]);
    }
}
