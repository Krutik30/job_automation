//! Internet job discovery: extra layers of the existing search engine.
//!
//! This is not a second pipeline. Every layer returns ordinary
//! [`FetchedSource`] results to `search::run_search`. That function filters
//! them with the same profile criteria and exclusions, deduplicates across
//! sources (`upsert_posting`: same posting / URL / fingerprint → one
//! canonical job, with every source kept in `job_source_links`), saves them
//! for the run's owner and queues them for analysis, exactly like
//! Remotive, Adzuna or a Greenhouse board.
//!
//! Layers (each can be turned off in Operations → Configuration):
//! 1. `web_search`: profile-driven queries on configured search providers
//!    (Brave Search API, self-hosted SearXNG). Result URLs are classified:
//!    ATS boards are registered (layer 2), restricted portals are skipped,
//!    career pages are registered (layer 3), and job pages are fetched
//!    (robots permitting) and parsed (JSON-LD first).
//! 2. `ats_boards`: syncs registered company boards (Greenhouse, Lever,
//!    Ashby, Recruitee, Workable, SmartRecruiters) through each ATS's
//!    official public API (the existing adapters). Boards come from search,
//!    career pages and manual imports. Full listings also feed expiry
//!    detection.
//! 3. `career_pages`: crawls registered employer career pages (robots.txt,
//!    sitemaps, RSS/Atom, links) for job pages and ATS boards.

pub mod crawl;
pub mod provider;
pub mod registry;
pub mod robots;

use serde::Serialize;
use serde_json::Value;
use sqlx::PgPool;
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};
use tokio::task::JoinSet;
use uuid::Uuid;

use super::{
    search::{FetchedSource, SearchPreferences, SourceFetch},
    sources::{self, BoardFetch, SourceContext, SourceError, SourceErrorKind},
};
use crate::config::settings;

pub const WEB_SEARCH: &str = "web_search";
pub const ATS_BOARDS: &str = "ats_boards";
pub const CAREER_PAGES: &str = "career_pages";
/// Run-result ids of the discovery layers (job rows keep the real source:
/// `web`, `greenhouse`, …).
pub const LAYERS: &[&str] = &[WEB_SEARCH, ATS_BOARDS, CAREER_PAGES];

/// Each layer stops itself after this long (the run continues).
const LAYER_BUDGET: Duration = Duration::from_secs(150);
// (3 layers × 150 s stays well inside the 15-minute stale-run window.)
/// Concurrent job-page fetches (different hosts; per-host pacing applies).
const PAGE_CONCURRENCY: usize = 4;

/// Counters shown in the discovery dashboard (stored in the run's
/// `source_results[].discovery`).
#[derive(Debug, Default, Clone, Serialize)]
pub struct Stats {
    pub queries: u32,
    pub search_results: u32,
    pub providers: Vec<String>,
    pub boards_discovered: u32,
    pub sites_discovered: u32,
    pub boards_synced: u32,
    pub sites_crawled: u32,
    pub pages_inspected: u32,
    pub restricted_skipped: u32,
    pub robots_blocked: u32,
    pub extraction_failures: u32,
    pub low_confidence: u32,
    pub expired: u32,
    pub rate_limited: u32,
    pub quota_exhausted: bool,
    pub errors: Vec<String>,
}

fn enabled(key: &str) -> bool {
    settings::get_bool(key, true)
}
fn budget(key: &str, default: i64, max: i64) -> i64 {
    settings::get(key).and_then(|v| v.parse::<i64>().ok()).unwrap_or(default).clamp(0, max)
}

/// Which layers are active now and why not (for the dashboard).
pub fn layer_status() -> Vec<(&'static str, bool, String)> {
    let master = enabled("WEB_DISCOVERY_ENABLED");
    let providers = provider::configured();
    vec![
        (
            WEB_SEARCH,
            master && !providers.is_empty() && provider::max_queries_per_run() > 0,
            if !master {
                "Web discovery is off (WEB_DISCOVERY_ENABLED)".into()
            } else if providers.is_empty() {
                "No search provider configured (SEARXNG_URL, or BRAVE_SEARCH_ENABLED with BRAVE_SEARCH_API_KEY)".into()
            } else {
                format!("Providers: {}", providers.join(", "))
            },
        ),
        (ATS_BOARDS, master && enabled("ATS_DISCOVERY_ENABLED"), "Official public board APIs of registered companies".into()),
        (CAREER_PAGES, master && enabled("CAREER_CRAWL_ENABLED"), "robots.txt-respecting crawl of registered career pages".into()),
    ]
}

fn done(source: &str, fetch: BoardFetch, requests: u32, stats: Stats, started: Instant) -> FetchedSource {
    FetchedSource {
        source: source.to_string(),
        result: Ok(SourceFetch {
            fetch,
            requests,
            server_filtered: false,
            discovery: Some(serde_json::to_value(&stats).unwrap_or(Value::Null)),
        }),
        elapsed: started.elapsed(),
    }
}

/// Run the active discovery layers for one search run of `user`.
pub async fn discover(pool: &PgPool, ctx: &SourceContext, user: Uuid, prefs: &SearchPreferences, skills: &[String]) -> Vec<FetchedSource> {
    let mut out = Vec::new();
    let status = layer_status();
    // A layer runs when it is on AND the run's scope / the user's source
    // choices for that scope allow it.
    let scope = crate::jobs::scope::of(&prefs.scope);
    let active = |id: &str| {
        status.iter().any(|(l, on, _)| *l == id && *on) && crate::jobs::scope::allowed(scope, id, &prefs.scope_sources)
    };
    let mut boards_first: Vec<(String, String)> = Vec::new();

    if active(WEB_SEARCH) && !prefs.keywords.is_empty() {
        let started = Instant::now();
        let (fetch, requests, stats, boards) =
            match tokio::time::timeout(LAYER_BUDGET, web_search(pool, prefs, skills)).await {
                Ok(r) => r,
                Err(_) => {
                    let mut s = Stats::default();
                    s.errors.push("Web search layer stopped at its time budget".into());
                    (BoardFetch::new(crawl::SOURCE, WEB_SEARCH), 0, s, Vec::new())
                }
            };
        boards_first = boards;
        out.push(done(WEB_SEARCH, fetch, requests, stats, started));
    }
    if active(ATS_BOARDS) {
        let started = Instant::now();
        let mut stats = Stats::default();
        let mut fetch = BoardFetch::new("ats", ATS_BOARDS);
        let limit = budget("ATS_BOARDS_PER_RUN", 12, 100);
        let outcome = tokio::time::timeout(LAYER_BUDGET, ats_boards(pool, ctx, user, &boards_first, limit, &mut fetch, &mut stats)).await;
        let requests = match outcome {
            Ok(n) => n,
            Err(_) => {
                stats.errors.push("ATS layer stopped at its time budget".into());
                0
            }
        };
        out.push(done(ATS_BOARDS, fetch, requests, stats, started));
    }
    if active(CAREER_PAGES) {
        let started = Instant::now();
        let mut stats = Stats::default();
        let mut fetch = BoardFetch::new(crawl::SOURCE, CAREER_PAGES);
        let limit = budget("CAREER_SITES_PER_RUN", 5, 50);
        let outcome = tokio::time::timeout(LAYER_BUDGET, career_pages(pool, user, limit, &mut fetch, &mut stats)).await;
        if outcome.is_err() {
            stats.errors.push("Career page layer stopped at its time budget".into());
        }
        out.push(done(CAREER_PAGES, fetch, stats.pages_inspected, stats, started));
    }
    out
}

/// Layer 1: search providers → classified URLs → job pages / registry.
async fn web_search(pool: &PgPool, prefs: &SearchPreferences, skills: &[String]) -> (BoardFetch, u32, Stats, Vec<(String, String)>) {
    let mut stats = Stats::default();
    let mut fetch = BoardFetch::new(crawl::SOURCE, WEB_SEARCH);
    let mut boards: Vec<(String, String)> = Vec::new();
    let mut candidates: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut providers = provider::configured();
    stats.providers = providers.iter().map(|p| p.to_string()).collect();
    let max_queries = provider::max_queries_per_run();
    let pages = provider::pages_per_query();
    // Cost protection: Brave requests of this run, and consecutive
    // failures per provider (2 in a row → fall back to the next provider).
    let mut brave_used: u32 = 0;
    let brave_cap = provider::brave_per_run_limit();
    let mut failures: u32 = 0;

    'queries: for query in provider::queries(prefs, skills).into_iter().take(max_queries) {
        for page in 0..pages {
            // First provider with quota left; a rate-limited provider is
            // dropped for the rest of this run.
            let Some(&p) = providers.first() else {
                stats.quota_exhausted = true;
                break 'queries;
            };
            if p == provider::BRAVE && brave_used >= brave_cap {
                stats.errors.push(format!("Brave Search per-run limit ({brave_cap}) reached"));
                providers.remove(0);
                continue;
            }
            if p == provider::BRAVE {
                brave_used += 1;
            }
            stats.queries += 1;
            match provider::search(pool, p, &query, page, prefs).await {
                Ok(hits) => {
                    failures = 0;
                    stats.search_results += hits.len() as u32;
                    let last_page = hits.len() < 10;
                    for hit in hits {
                        let key = crate::jobs::normalize_url(&hit.url);
                        if !seen.insert(key) {
                            continue;
                        }
                        match registry::classify(&hit.url) {
                            registry::UrlKind::AtsBoard { source, board } => {
                                if registry::register(pool, "ats_board", source, &board, None, WEB_SEARCH).await.unwrap_or(false) {
                                    stats.boards_discovered += 1;
                                }
                                let pair = (source.to_string(), board);
                                if !boards.contains(&pair) {
                                    boards.push(pair);
                                }
                            }
                            registry::UrlKind::Restricted { .. } => stats.restricted_skipped += 1,
                            registry::UrlKind::CareerPage { host } => {
                                if registry::register(pool, "career_site", crawl::SOURCE, &host, Some(&hit.url), WEB_SEARCH).await.unwrap_or(false) {
                                    stats.sites_discovered += 1;
                                }
                            }
                            registry::UrlKind::JobPage { host } => {
                                // The site itself is worth crawling later.
                                let root = crawl::split(&hit.url).map(|(o, _, _)| format!("{o}/careers"));
                                if registry::register(pool, "career_site", crawl::SOURCE, &host, root.as_deref(), WEB_SEARCH).await.unwrap_or(false) {
                                    stats.sites_discovered += 1;
                                }
                                candidates.push(hit.url);
                            }
                            registry::UrlKind::Other => {}
                        }
                    }
                    if last_page {
                        break;
                    }
                }
                Err(provider::SearchError::RateLimited(e)) => {
                    stats.rate_limited += 1;
                    stats.errors.push(e);
                    providers.remove(0);
                }
                Err(provider::SearchError::Failed(e)) => {
                    stats.errors.push(e);
                    failures += 1;
                    if failures >= 2 {
                        // Fall back to the next configured provider (if any)
                        // for the remaining queries.
                        providers.remove(0);
                        failures = 0;
                    }
                    break;
                }
            }
        }
    }

    let page_budget = budget("WEB_PAGES_PER_RUN", 40, 200) as usize;
    let candidates: Vec<String> = candidates.into_iter().take(page_budget).collect();
    fetch_pages(candidates, &mut fetch, &mut stats).await;
    (fetch, stats.queries, stats, boards)
}

/// Fetch job pages with bounded concurrency; results go into `fetch`.
async fn fetch_pages(urls: Vec<String>, fetch: &mut BoardFetch, stats: &mut Stats) {
    let mut queue = urls.into_iter();
    let mut set: JoinSet<(Option<sources::SourcePosting>, Stats)> = JoinSet::new();
    loop {
        while set.len() < PAGE_CONCURRENCY {
            let Some(url) = queue.next() else { break };
            set.spawn(async move {
                let mut s = Stats::default();
                let p = crawl::job_page(&url, &mut s).await;
                (p, s)
            });
        }
        let Some(joined) = set.join_next().await else { break };
        if let Ok((posting, s)) = joined {
            merge_stats(stats, &s);
            fetch.raw_count += 1;
            if let Some(p) = posting {
                fetch.push(sources::ParseOutcome::Accepted(Box::new(p)));
            }
        }
    }
}

fn merge_stats(into: &mut Stats, s: &Stats) {
    into.pages_inspected += s.pages_inspected;
    into.robots_blocked += s.robots_blocked;
    into.extraction_failures += s.extraction_failures;
    into.low_confidence += s.low_confidence;
    into.expired += s.expired;
    into.rate_limited += s.rate_limited;
}

/// Layer 2: registered ATS boards through the official board APIs.
async fn ats_boards(
    pool: &PgPool,
    ctx: &SourceContext,
    user: Uuid,
    first: &[(String, String)],
    limit: i64,
    fetch: &mut BoardFetch,
    stats: &mut Stats,
) -> u32 {
    let targets = match registry::due(pool, user, "ats_board", first, limit).await {
        Ok(t) => t,
        Err(e) => {
            stats.errors.push(format!("Registry unavailable: {e}"));
            return 0;
        }
    };
    let mut requests = 0;
    for t in targets {
        let Some(adapter) = sources::adapter(&t.source) else { continue };
        requests += 1;
        let result = tokio::time::timeout(Duration::from_secs(60), adapter.fetch_board(ctx, &t.identifier)).await;
        registry::mark_synced(pool, user, t.id).await;
        match result {
            Ok(Ok(board)) => {
                stats.boards_synced += 1;
                registry::record(pool, t.id, Ok((board.postings.len(), board.company_name.as_deref())), false).await;
                // A full listing: postings of this board that disappeared
                // get a missed check (expiry detection, per user).
                // Every id the board listed, including intentionally skipped
                // ones (same rule as the manual board import).
                let mut present: Vec<String> = board.postings.iter().filter_map(|p| p.job.source_job_id.clone()).collect();
                for skipped in &board.skipped {
                    if let Some(id) = &skipped.external_id {
                        present.push(id.clone());
                        present.push(format!("{}:{id}", t.identifier));
                    }
                }
                if let Ok(missing) = super::search::record_board_check(pool, user, &t.source, &t.identifier, &present).await {
                    stats.expired += missing as u32;
                }
                fetch.raw_count += board.raw_count;
                fetch.pages += board.pages;
                fetch.rejected.extend(board.rejected);
                // Ids are only unique within one board: append directly
                // (the adapter already removed in-board duplicates).
                fetch.postings.extend(board.postings);
            }
            Ok(Err(e)) => {
                if e.kind == SourceErrorKind::RateLimited {
                    stats.rate_limited += 1;
                }
                let blocked = matches!(e.kind, SourceErrorKind::AccessDenied | SourceErrorKind::NotFound | SourceErrorKind::InvalidBoard);
                registry::record(pool, t.id, Err(&e.message), blocked).await;
                stats.errors.push(format!("{} {}: {}", sources::source_name(&t.source), t.identifier, e.message));
            }
            Err(_) => {
                registry::record(pool, t.id, Err("Timed out"), false).await;
                stats.errors.push(format!("{} {}: timed out", sources::source_name(&t.source), t.identifier));
            }
        }
    }
    stats.errors.truncate(10);
    requests
}

/// Layer 3: registered career pages (robots, sitemaps, feeds, links).
async fn career_pages(pool: &PgPool, user: Uuid, limit: i64, fetch: &mut BoardFetch, stats: &mut Stats) {
    let Ok(targets) = registry::due(pool, user, "career_site", &[], limit).await else {
        stats.errors.push("Registry unavailable".into());
        return;
    };
    let per_site = budget("CAREER_PAGES_PER_SITE", 10, 50) as usize;
    for t in targets {
        registry::mark_synced(pool, user, t.id).await;
        let start_url = t.url.clone().unwrap_or_else(|| format!("https://{}/careers", t.identifier));
        let Some((origin, host, _)) = crawl::split(&start_url) else { continue };
        let robots = robots::for_origin(&origin).await;
        if let robots::Access::DisallowAll(reason) = &robots.access {
            stats.robots_blocked += 1;
            registry::record(pool, t.id, Err(&format!("Not crawled: {reason}")), true).await;
            continue;
        }
        stats.sites_crawled += 1;
        let mut job_urls: Vec<String> = Vec::new();
        match crawl::polite_fetch(&start_url, "text/html", 3 * 1024 * 1024, stats).await {
            Ok(page) => {
                let links = crawl::links(&page.final_url, &page.body);
                for (source, board) in &links.boards {
                    if registry::register(pool, "ats_board", source, board, None, CAREER_PAGES).await.unwrap_or(false) {
                        stats.boards_discovered += 1;
                    }
                }
                job_urls.extend(links.job_pages);
                for feed in links.feeds.iter().take(2) {
                    job_urls.extend(crawl::listed_job_urls(feed, &host.trim_start_matches("www.").to_string(), stats, per_site).await);
                }
                // The career page itself may be a single posting.
                if let Some(p) = crawl::extract_posting(&page.final_url, &page.body, &mut Stats::default()) {
                    fetch.push(sources::ParseOutcome::Accepted(Box::new(p)));
                }
            }
            Err(crawl::PageError::Refused(code)) => {
                registry::record(pool, t.id, Err(&format!("Access refused (HTTP {code}); not retried around")), true).await;
                continue;
            }
            Err(_) => {}
        }
        if job_urls.len() < per_site {
            for sitemap in robots.sitemaps.iter().take(2) {
                let more = crawl::listed_job_urls(sitemap, host.trim_start_matches("www."), stats, per_site).await;
                job_urls.extend(more);
            }
        }
        job_urls.sort();
        job_urls.dedup();
        job_urls.truncate(per_site);
        let before = fetch.postings.len();
        fetch_pages(job_urls, fetch, stats).await;
        let found = fetch.postings.len() - before;
        registry::record(pool, t.id, Ok((found, None)), false).await;
    }
    stats.errors.truncate(10);
}

/// Error used when the whole discovery step could not start.
pub fn unavailable(source: &str, message: &str) -> FetchedSource {
    FetchedSource {
        source: source.to_string(),
        result: Err(SourceError::new(SourceErrorKind::Network, message)),
        elapsed: Duration::ZERO,
    }
}
