//! Web search providers for job discovery and profile-driven query
//! generation.
//!
//! Provider evaluation (December 2026; details in docs/discovery/SOURCE_COVERAGE.md):
//! - **Brave Search API**: implemented, **off by default**. Used only when
//!   `BRAVE_SEARCH_ENABLED=true` and `BRAVE_SEARCH_API_KEY` is set. Billing
//!   is per request (any free monthly credit is Brave's offer and may
//!   change), so every request is reserved against three caps first: per
//!   day (`BRAVE_DAILY_QUERY_LIMIT`), per calendar month
//!   (`BRAVE_MONTHLY_QUERY_LIMIT`) and per discovery run
//!   (`BRAVE_MAX_REQUESTS_PER_RUN`). SearXNG is always tried first; Brave
//!   is the fallback. The app never buys credit or changes a Brave plan.
//!   Only result URLs are used, to fetch the employer's own page; the
//!   search results themselves are not stored.
//! - **SearXNG (self-hosted)**: implemented, off unless `SEARXNG_URL` is set.
//!   A metasearch engine you run yourself. You are responsible for which
//!   upstream engines it queries and for their terms.
//! - **Bing Web Search API**: retired by Microsoft on 2025-08-11. Not usable.
//! - **Google Custom Search JSON API**: closed to new customers; ends
//!   2027-01-01. Not implemented.
//! - **SERP-scraping resellers** (results scraped from Google/Bing): not
//!   implemented; they depend on scraping engines whose terms forbid it.

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use sqlx::{FromRow, PgPool};
use std::{sync::OnceLock, time::Duration};

use crate::{config::settings, jobs::search::SearchPreferences};

pub const BRAVE: &str = "brave";
pub const SEARXNG: &str = "searxng";

#[derive(Debug, Clone)]
pub struct Hit {
    pub url: String,
    pub title: String,
}

#[derive(Debug)]
pub enum SearchError {
    /// Provider says "too many requests" or the daily cap is reached.
    RateLimited(String),
    Failed(String),
}

/// Providers usable now (credentials/configuration present).
/// Order matters: the free self-hosted provider first, the metered one as
/// fallback.
pub fn configured() -> Vec<&'static str> {
    let mut out = Vec::new();
    if searxng_url().is_some() {
        out.push(SEARXNG);
    }
    if brave_enabled() {
        out.push(BRAVE);
    }
    out
}

/// Brave is used only when explicitly enabled AND a key is configured.
pub fn brave_enabled() -> bool {
    settings::get_bool("BRAVE_SEARCH_ENABLED", false) && settings::get("BRAVE_SEARCH_API_KEY").is_some()
}

/// Calendar-month request cap for Brave (all users). 0 = no Brave requests.
pub fn brave_monthly_limit() -> i64 {
    int_setting("BRAVE_MONTHLY_QUERY_LIMIT", 300, 0, 1_000_000)
}

/// Brave requests one discovery run may make.
pub fn brave_per_run_limit() -> u32 {
    int_setting("BRAVE_MAX_REQUESTS_PER_RUN", 5, 0, 50) as u32
}

fn searxng_url() -> Option<String> {
    settings::get("SEARXNG_URL")
        .map(|u| u.trim_end_matches('/').to_string())
        .filter(|u| u.starts_with("http://") || u.starts_with("https://"))
}

fn int_setting(key: &str, default: i64, min: i64, max: i64) -> i64 {
    settings::get(key).and_then(|v| v.parse::<i64>().ok()).unwrap_or(default).clamp(min, max)
}

pub fn max_queries_per_run() -> usize {
    int_setting("WEB_SEARCH_MAX_QUERIES_PER_RUN", 8, 0, 50) as usize
}
pub fn pages_per_query() -> u32 {
    int_setting("WEB_SEARCH_PAGES_PER_QUERY", 2, 1, 5) as u32
}
fn daily_limit(provider: &str) -> i64 {
    match provider {
        BRAVE => int_setting("BRAVE_DAILY_QUERY_LIMIT", 30, 0, 10_000),
        _ => int_setting("SEARXNG_DAILY_QUERY_LIMIT", 500, 0, 100_000),
    }
}

/// Client for configured provider APIs (trusted, admin-configured hosts; a
/// self-hosted SearXNG may be on the private network, so this is not the
/// guarded client used for discovered URLs).
fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(8))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("PersonalJobSearchOS/", env!("CARGO_PKG_VERSION"), " (job discovery)"))
            .build()
            .expect("Failed to build search provider client")
    })
}

// ---------------------------------------------------------------------------
// Queries
// ---------------------------------------------------------------------------

/// ATS hosts searched with `site:` (their boards are then synced through
/// the official board APIs, which return every posting of the company).
const ATS_SITES: &[&str] = &["boards.greenhouse.io", "job-boards.greenhouse.io", "jobs.lever.co", "jobs.ashbyhq.com", "apply.workable.com", "recruitee.com", "jobs.smartrecruiters.com"];

/// Location phrases for the run's discovery scope:
/// - `india` (and runs before scopes): the profile's locations or "India",
///   then "remote India";
/// - `global`: the profile's non-Indian locations, else "remote";
/// - `all`: India phrases first, then "remote".
fn scopes(prefs: &SearchPreferences) -> Vec<String> {
    let scope = crate::jobs::scope::of(&prefs.scope);
    if scope == "global" {
        let mut out: Vec<String> = prefs
            .locations
            .iter()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty() && !crate::jobs::locations::location_matches("india", l))
            .take(2)
            .collect();
        if out.is_empty() {
            out.push("remote".into());
        }
        return out;
    }
    let mut out = india_scopes(prefs);
    if scope == "all" && !prefs.scope.is_empty() && !out.iter().any(|l| l.eq_ignore_ascii_case("remote")) {
        out.push("remote".into());
    }
    out
}

fn india_scopes(prefs: &SearchPreferences) -> Vec<String> {
    let mut out: Vec<String> = prefs
        .locations
        .iter()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .take(2)
        .collect();
    if out.is_empty() {
        out.push("India".into());
    }
    let remote_wanted = prefs.work_modes.is_empty() || prefs.work_modes.iter().any(|m| m.eq_ignore_ascii_case("remote"));
    if remote_wanted && !out.iter().any(|l| l.eq_ignore_ascii_case("remote")) {
        out.push("remote India".into());
    }
    out
}

/// Profile-driven queries, most valuable first (the run budget cuts the
/// tail): ATS-site queries per title, then open-web queries per
/// title × location, then skill-based queries.
pub fn queries(prefs: &SearchPreferences, skills: &[String]) -> Vec<String> {
    let titles: Vec<String> = prefs
        .keywords
        .iter()
        .map(|k| k.trim().replace('"', ""))
        .filter(|k| !k.is_empty())
        .take(4)
        .collect();
    let mut out: Vec<String> = Vec::new();
    let mut push = |q: String| {
        if !out.contains(&q) {
            out.push(q);
        }
    };
    let scopes = scopes(prefs);
    for title in &titles {
        let ats = ATS_SITES.iter().map(|s| format!("site:{s}")).collect::<Vec<_>>().join(" OR ");
        push(format!("\"{title}\" {} ({ats})", scopes[0]));
    }
    for title in &titles {
        for scope in &scopes {
            push(format!("\"{title}\" job {scope} apply"));
        }
    }
    for title in titles.iter().take(2) {
        push(format!("\"{title}\" careers {} -site:linkedin.com -site:naukri.com -site:indeed.com", scopes[0]));
    }
    for skill in skills.iter().take(3) {
        push(format!("{skill} developer jobs {} careers", scopes[0]));
    }
    out
}

/// Search freshness window from the preferences' maximum posting age.
fn freshness(prefs: &SearchPreferences) -> (&'static str, &'static str) {
    // (brave freshness, searxng time_range)
    match prefs.max_age_days {
        d if d <= 1 => ("pd", "day"),
        d if d <= 7 => ("pw", "week"),
        d if d <= 31 => ("pm", "month"),
        _ => ("py", "year"),
    }
}

// ---------------------------------------------------------------------------
// Execution with quota accounting
// ---------------------------------------------------------------------------

/// Requests recorded for `provider` this calendar month.
pub async fn month_requests(pool: &PgPool, provider: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar::<_, i64>(
        "SELECT COALESCE(SUM(requests), 0)::bigint FROM search_provider_usage
         WHERE provider = $1 AND day >= date_trunc('month', CURRENT_DATE)::date",
    )
    .bind(provider)
    .fetch_one(pool)
    .await
}

/// Take one unit of today's quota (atomic). False when the cap is reached.
/// Brave is also checked against its monthly cap (the daily reservation
/// below is the atomic step; the monthly check can overshoot by at most the
/// number of runs reserving at the same instant, and only one discovery
/// cycle runs at a time).
async fn reserve(pool: &PgPool, provider: &str) -> Result<bool, sqlx::Error> {
    if provider == BRAVE {
        if !brave_enabled() {
            return Ok(false);
        }
        if month_requests(pool, BRAVE).await? >= brave_monthly_limit() {
            return Ok(false);
        }
    }
    let limit = daily_limit(provider);
    let row = sqlx::query_scalar::<_, i32>(
        "INSERT INTO search_provider_usage (provider, day, requests) VALUES ($1, CURRENT_DATE, 1)
         ON CONFLICT (provider, day) DO UPDATE SET requests = search_provider_usage.requests + 1
         WHERE search_provider_usage.requests < $2
         RETURNING requests",
    )
    .bind(provider)
    .bind(limit as i32)
    .fetch_optional(pool)
    .await?;
    Ok(row.is_some() && limit > 0)
}

async fn account(pool: &PgPool, provider: &str, outcome: &Result<Vec<Hit>, SearchError>) {
    let (results, limited, error, ok) = match outcome {
        Ok(hits) => (hits.len() as i32, 0, None, true),
        Err(SearchError::RateLimited(e)) => (0, 1, Some(e.clone()), false),
        Err(SearchError::Failed(e)) => (0, 0, Some(e.clone()), false),
    };
    let _ = sqlx::query(
        "UPDATE search_provider_usage SET results = results + $2, rate_limited = rate_limited + $3,
                errors = errors + $4, last_error = COALESCE($5, last_error),
                last_success_at = CASE WHEN $6 THEN NOW() ELSE last_success_at END
         WHERE provider = $1 AND day = CURRENT_DATE",
    )
    .bind(provider)
    .bind(results)
    .bind(limited)
    .bind(i32::from(!ok && limited == 0))
    .bind(error)
    .bind(ok)
    .execute(pool)
    .await;
}

/// Run one query page on one provider (quota reserved first).
pub async fn search(pool: &PgPool, provider: &str, query: &str, page: u32, prefs: &SearchPreferences) -> Result<Vec<Hit>, SearchError> {
    match reserve(pool, provider).await {
        Ok(true) => {}
        Ok(false) => {
            return Err(SearchError::RateLimited(if provider == BRAVE {
                "Brave Search budget reached (daily or monthly cap) or Brave is disabled".to_string()
            } else {
                format!("Daily query limit for {provider} reached")
            }))
        }
        Err(e) => return Err(SearchError::Failed(format!("Quota check failed: {e}"))),
    }
    let outcome = match provider {
        BRAVE => brave(query, page, prefs).await,
        SEARXNG => searxng(query, page, prefs).await,
        other => Err(SearchError::Failed(format!("Unknown provider {other}"))),
    };
    account(pool, provider, &outcome).await;
    outcome
}

fn status_error(provider: &str, status: reqwest::StatusCode) -> SearchError {
    if status.as_u16() == 429 {
        SearchError::RateLimited(format!("{provider} rate limit (HTTP 429)"))
    } else if status.as_u16() == 401 || status.as_u16() == 403 {
        SearchError::Failed(format!("{provider} rejected the credentials (HTTP {status})"))
    } else if status.as_u16() == 402 {
        SearchError::RateLimited(format!("{provider} credit exhausted (HTTP 402)"))
    } else {
        SearchError::Failed(format!("{provider} answered HTTP {status}"))
    }
}

fn hits_from(items: Option<&Value>, url_key: &str) -> Vec<Hit> {
    items
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|r| {
                    let url = r.get(url_key)?.as_str()?.to_string();
                    let title = r.get("title").and_then(Value::as_str).unwrap_or("").to_string();
                    crate::jobs::safe_http_url(Some(&url)).map(|url| Hit { url, title })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Brave Search API web search: `GET /res/v1/web/search` with
/// `X-Subscription-Token`. `offset` pages through results (max 9 pages of 20).
async fn brave(query: &str, page: u32, prefs: &SearchPreferences) -> Result<Vec<Hit>, SearchError> {
    let key = settings::get("BRAVE_SEARCH_API_KEY").ok_or_else(|| SearchError::Failed("BRAVE_SEARCH_API_KEY is not set".into()))?;
    let (fresh, _) = freshness(prefs);
    let offset = page.min(9).to_string();
    let response = client()
        .get("https://api.search.brave.com/res/v1/web/search")
        .header("X-Subscription-Token", key)
        .header("Accept", "application/json")
        .query(&[
            ("q", query),
            ("count", "20"),
            ("offset", offset.as_str()),
            ("country", "IN"),
            ("search_lang", "en"),
            ("freshness", fresh),
            ("safesearch", "moderate"),
        ])
        .send()
        .await
        .map_err(|_| SearchError::Failed("Brave Search did not respond".into()))?;
    if !response.status().is_success() {
        return Err(status_error("Brave Search", response.status()));
    }
    let body: Value = response.json().await.map_err(|_| SearchError::Failed("Brave Search returned invalid JSON".into()))?;
    Ok(hits_from(body.pointer("/web/results"), "url"))
}

/// Self-hosted SearXNG JSON API (`format=json` must be enabled in its
/// settings.yml).
async fn searxng(query: &str, page: u32, prefs: &SearchPreferences) -> Result<Vec<Hit>, SearchError> {
    let base = searxng_url().ok_or_else(|| SearchError::Failed("SEARXNG_URL is not set".into()))?;
    let (_, range) = freshness(prefs);
    let pageno = (page + 1).to_string();
    let response = client()
        .get(format!("{base}/search"))
        .query(&[("q", query), ("format", "json"), ("pageno", pageno.as_str()), ("time_range", range), ("language", "en-IN")])
        .send()
        .await
        .map_err(|_| SearchError::Failed("SearXNG did not respond".into()))?;
    if !response.status().is_success() {
        return Err(status_error("SearXNG", response.status()));
    }
    let body: Value = response.json().await.map_err(|_| SearchError::Failed("SearXNG returned invalid JSON (is format=json enabled?)".into()))?;
    Ok(hits_from(body.get("results"), "url"))
}

/// SearXNG health: one search for a fixed, harmless query (counted
/// against SearXNG's own daily cap like any other request). Used by the
/// Discovery Intelligence page on demand, never on a timer.
pub async fn searxng_health(pool: &PgPool) -> Result<usize, String> {
    let prefs = SearchPreferences::default();
    match search(pool, SEARXNG, "software engineer jobs", 0, &prefs).await {
        Ok(hits) => Ok(hits.len()),
        Err(SearchError::RateLimited(e)) | Err(SearchError::Failed(e)) => Err(e),
    }
}

#[derive(Debug, Serialize, FromRow)]
pub struct Usage {
    pub provider: String,
    pub requests: i32,
    pub results: i32,
    pub rate_limited: i32,
    pub errors: i32,
    pub last_error: Option<String>,
    pub last_success_at: Option<DateTime<Utc>>,
}

/// Today's usage per provider (for the dashboard).
pub async fn usage_today(pool: &PgPool) -> Result<Vec<Usage>, sqlx::Error> {
    sqlx::query_as::<_, Usage>(
        "SELECT provider, requests, results, rate_limited, errors, last_error, last_success_at
         FROM search_provider_usage WHERE day = CURRENT_DATE ORDER BY provider",
    )
    .fetch_all(pool)
    .await
}

/// Daily cap per provider (for the dashboard).
pub fn limit_for(provider: &str) -> i64 {
    daily_limit(provider)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn global_scope_does_not_phrase_india() {
        let prefs = SearchPreferences { keywords: vec!["Rust Developer".into()], scope: "global".into(), ..Default::default() };
        let q = queries(&prefs, &[]);
        assert!(!q.iter().any(|x| x.contains("India")), "{q:?}");
        assert!(q.iter().any(|x| x.contains("remote")));
        let all = SearchPreferences { keywords: vec!["Rust Developer".into()], scope: "all".into(), ..Default::default() };
        let q = queries(&all, &[]);
        assert!(q.iter().any(|x| x.contains("India")) && q.iter().any(|x| x.contains(" remote ")));
    }

    #[test]
    fn brave_is_off_unless_enabled_and_searxng_comes_first() {
        // No configuration in unit tests: Brave never appears.
        assert!(!configured().contains(&BRAVE) || brave_enabled());
        if let Some(pos) = configured().iter().position(|p| *p == BRAVE) {
            assert!(configured()[..pos].iter().all(|p| *p == SEARXNG));
        }
        assert!(brave_per_run_limit() <= 50);
    }

    #[test]
    fn queries_are_profile_driven_and_india_first() {
        let prefs = SearchPreferences { keywords: vec!["Rust Developer".into()], locations: vec![], ..Default::default() };
        let q = queries(&prefs, &["Tokio".into()]);
        assert!(q[0].contains("\"Rust Developer\" India") && q[0].contains("site:jobs.lever.co"), "{q:?}");
        assert!(q.iter().any(|x| x.contains("remote India")));
        assert!(q.iter().any(|x| x.contains("-site:linkedin.com")));
        assert!(q.iter().any(|x| x.starts_with("Tokio")));
        let unique: std::collections::HashSet<_> = q.iter().collect();
        assert_eq!(unique.len(), q.len());
        assert!(queries(&SearchPreferences::default(), &[]).is_empty(), "no titles, no queries");
    }
}
