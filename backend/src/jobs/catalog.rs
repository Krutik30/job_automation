//! Source catalog: every job source the app knows about, integrated or not.
//!
//! Integrated sources have an adapter (`sources::fetch_feed` for feeds,
//! `sources::registry()` for company boards). Evaluated sources without a
//! permitted access method are listed as `manual_link` / `partner_only` so the
//! UI can link to them honestly instead of pretending to integrate them.
//! Evidence for each verdict: docs/discovery/indian-sources.md.
//!
//! User settings (enable/disable) and sync health live in
//! `job_source_settings` (migration 202612110001).

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{FromRow, PgPool};
use std::collections::{HashMap, HashSet};

use super::sources::{self, adzuna, ashby, greenhouse, jobicy, jooble, lever, recruitee, remoteok, remotive, smartrecruiters, workable};

/// How the app can get listings from a source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Integration {
    /// Working adapter using a public, permitted API.
    Integrated,
    /// API exists only for approved partners/employers; not usable here.
    PartnerOnly,
    /// No permitted access method: open the site yourself, then add jobs
    /// manually or via "Import from a job URL".
    ManualLink,
    /// A documented interface may exist but could not be verified or needs
    /// a partner agreement; not integrated yet.
    Pending,
    /// Implemented; works only after credentials/configuration are added
    /// (see `access_note`).
    CredentialsRequired,
    /// Implemented with known gaps (see `limitations`).
    Partial,
    /// Evaluated and not usable (retired, closed to new customers, or the
    /// only access would violate terms).
    Unsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    /// Keyword-searchable aggregator feed, used by searches.
    Feed,
    /// One company's careers board, imported per company slug.
    CompanyBoard,
    /// Job site / marketplace (not integrated).
    JobSite,
    /// Internet discovery layer or web search provider (feeds the same
    /// pipeline; see `jobs/web`).
    Discovery,
}

/// Filters the source applies itself. Everything else (city, experience,
/// salary, company, freshness…) is applied locally after fetching — see
/// `local_filters`.
pub mod filter {
    pub const KEYWORDS: &str = "keywords";
    pub const COUNT: &str = "result_count";
}

#[derive(Debug, Clone, Serialize)]
pub struct CatalogEntry {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: SourceKind,
    pub integration: Integration,
    /// global_remote | global | india
    pub region: &'static str,
    pub homepage: &'static str,
    /// Filters the source itself supports (server-side).
    pub source_filters: &'static [&'static str],
    /// Fields the source provides that local filters can use.
    pub fields: &'static [&'static str],
    pub limitations: &'static [&'static str],
    /// How access was evaluated (API docs / terms).
    pub access_note: &'static str,
    pub reference_url: Option<&'static str>,
}

/// Filters the engine applies locally to every integrated source (where the
/// field exists in the posting).
pub const LOCAL_FILTERS: &[&str] = &[
    "keywords", "title", "exclude_keywords", "location_city", "india_wide", "work_mode",
    "employment_type", "experience_years", "salary_min", "company", "posting_age",
];

const BOARD_FIELDS: &[&str] = &["title", "company", "location", "description", "url", "apply_url", "employment_type", "work_mode", "posted_date"];

static CATALOG: &[CatalogEntry] = &[
    // --- Integrated: free remote-job feeds (used by searches) -------------
    CatalogEntry {
        id: remotive::ID, name: remotive::NAME, kind: SourceKind::Feed, integration: Integration::Integrated,
        region: "global_remote", homepage: "https://remotive.com",
        source_filters: &[filter::KEYWORDS, filter::COUNT],
        fields: &["title", "company", "candidate_location", "description", "url", "employment_type", "salary_text", "posted_date"],
        limitations: &["Remote jobs only; few India-specific postings", "Location is the candidate region, not an office city"],
        access_note: "Public JSON API documented by Remotive; attribution and link back required.",
        reference_url: Some("https://remotive.com/api/remote-jobs"),
    },
    CatalogEntry {
        id: jobicy::ID, name: jobicy::NAME, kind: SourceKind::Feed, integration: Integration::Integrated,
        region: "global_remote", homepage: "https://jobicy.com",
        source_filters: &[filter::KEYWORDS, filter::COUNT],
        fields: &["title", "company", "candidate_location", "description", "url", "employment_type", "salary", "posted_date"],
        limitations: &["Remote jobs only", "At most 100 results per request"],
        access_note: "Public JSON API documented by Jobicy.",
        reference_url: Some("https://jobicy.com/jobs-rss-feed"),
    },
    CatalogEntry {
        id: remoteok::ID, name: remoteok::NAME, kind: SourceKind::Feed, integration: Integration::Integrated,
        region: "global_remote", homepage: "https://remoteok.com",
        source_filters: &[],
        fields: &["title", "company", "location", "description", "url", "salary", "posted_date"],
        limitations: &["Remote jobs only", "No server-side search: the whole feed is fetched and filtered locally"],
        access_note: "Public JSON API; Remote OK asks for attribution and a link back.",
        reference_url: Some("https://remoteok.com/api"),
    },
    // --- Integrated: India-wide aggregator APIs (credentials required) -----
    CatalogEntry {
        id: adzuna::ID, name: adzuna::NAME, kind: SourceKind::Feed, integration: Integration::Integrated,
        region: "india", homepage: "https://www.adzuna.in",
        source_filters: &[filter::KEYWORDS, filter::COUNT],
        fields: &["title", "company", "location", "location_area", "description_snippet", "url", "employment_type", "salary", "posted_date"],
        limitations: &[
            "Needs a free developer key (ADZUNA_APP_ID, ADZUNA_APP_KEY)",
            "Descriptions are snippets; open the posting for the full text",
            "Predicted (estimated) salaries are not stored",
            "Field mapping follows Adzuna's API reference; live only after a successful sync",
        ],
        access_note: "Official Adzuna Search API (app_id/app_key), India via country code `in`. Free developer tier; check Adzuna's terms for usage limits.",
        reference_url: Some("https://developer.adzuna.com/docs/search"),
    },
    CatalogEntry {
        id: jooble::ID, name: jooble::NAME, kind: SourceKind::Feed, integration: Integration::Integrated,
        region: "india", homepage: "https://in.jooble.org",
        source_filters: &[filter::KEYWORDS, "location", filter::COUNT],
        fields: &["title", "company", "location", "description_snippet", "url", "employment_type", "salary_text"],
        limitations: &[
            "Needs a free API key (JOOBLE_API_KEY) requested from the India site",
            "100 requests per day per key",
            "No publication date: freshness uses the discovery date",
            "Descriptions are snippets",
        ],
        access_note: "Official Jooble REST API (POST with key). Keys are per country site.",
        reference_url: Some("https://jooblehelpcenter.freshdesk.com/en/support/solutions/articles/60001448238-rest-api-documentation"),
    },
    // --- Integrated: company careers boards (import per company) ----------
    CatalogEntry {
        id: greenhouse::ID, name: "Greenhouse", kind: SourceKind::CompanyBoard, integration: Integration::Integrated,
        region: "global", homepage: "https://boards.greenhouse.io",
        source_filters: &[], fields: BOARD_FIELDS,
        limitations: &["One company per import (board slug)", "No salary unless the company publishes it in the description"],
        access_note: "Greenhouse Job Board API: public, no authentication.",
        reference_url: Some("https://developers.greenhouse.io/job-board.html"),
    },
    CatalogEntry {
        id: lever::ID, name: "Lever", kind: SourceKind::CompanyBoard, integration: Integration::Integrated,
        region: "global", homepage: "https://jobs.lever.co",
        source_filters: &[], fields: BOARD_FIELDS,
        limitations: &["One company per import", "Very large boards are capped at 50 pages"],
        access_note: "Lever Postings API: public, no authentication.",
        reference_url: Some("https://github.com/lever/postings-api"),
    },
    CatalogEntry {
        id: ashby::ID, name: "Ashby", kind: SourceKind::CompanyBoard, integration: Integration::Integrated,
        region: "global", homepage: "https://jobs.ashbyhq.com",
        source_filters: &[], fields: BOARD_FIELDS,
        limitations: &["One company per import"],
        access_note: "Ashby public Job Posting API, no authentication.",
        reference_url: Some("https://developers.ashbyhq.com/docs/public-job-posting-api"),
    },
    CatalogEntry {
        id: recruitee::ID, name: "Recruitee", kind: SourceKind::CompanyBoard, integration: Integration::Integrated,
        region: "global", homepage: "https://recruitee.com",
        source_filters: &[], fields: BOARD_FIELDS,
        limitations: &["One company per import (careers subdomain)", "Rate limits are not documented: imports use one request per board"],
        access_note: "Recruitee public Careers Site API (offers), no authentication. Provides structured salary when the company publishes it.",
        reference_url: Some("https://docs.recruitee.com/reference/offers"),
    },
    CatalogEntry {
        id: workable::ID, name: "Workable", kind: SourceKind::CompanyBoard, integration: Integration::Integrated,
        region: "global", homepage: "https://apply.workable.com",
        source_filters: &[], fields: BOARD_FIELDS,
        limitations: &["One company per import (account subdomain)", "No salary field", "Rate limits are not documented"],
        access_note: "Workable public jobs API (accounts endpoint), no authentication.",
        reference_url: Some("https://workable.readme.io/reference/jobs-1"),
    },
    CatalogEntry {
        id: smartrecruiters::ID, name: "SmartRecruiters", kind: SourceKind::CompanyBoard, integration: Integration::Integrated,
        region: "global", homepage: "https://jobs.smartrecruiters.com",
        source_filters: &[], fields: BOARD_FIELDS,
        limitations: &[
            "One company per import (company identifier, case as in the public URL)",
            "Descriptions need one request per posting: the first 60 postings of a board are fetched in full, the rest as summaries",
            "No salary field; rate limits of the public endpoint are not documented",
        ],
        access_note: "SmartRecruiters public Posting API (list + detail), no authentication. Used by many large employers hiring in India.",
        reference_url: Some("https://developers.smartrecruiters.com/docs/posting-api"),
    },
    // --- Internet discovery layers (jobs/web) ------------------------------
    CatalogEntry {
        id: "web_search", name: "Web search discovery", kind: SourceKind::Discovery, integration: Integration::CredentialsRequired,
        region: "india", homepage: "https://api.search.brave.com",
        source_filters: &[filter::KEYWORDS], fields: &["title", "company", "location", "description", "url", "employment_type", "salary", "posted_date"],
        limitations: &[
            "Needs a search provider: BRAVE_SEARCH_API_KEY (paid per request after the monthly credit) or a self-hosted SEARXNG_URL",
            "Queries per run and per day are capped (WEB_SEARCH_MAX_QUERIES_PER_RUN, BRAVE_DAILY_QUERY_LIMIT)",
            "Results on restricted portals (LinkedIn, Naukri, Indeed…) are never fetched",
            "Pages without schema.org JobPosting data are accepted only when they clearly look like one job, marked low confidence",
        ],
        access_note: "Profile-driven queries (titles × India/remote, ATS site: queries, skills). Result URLs lead to the employer's own page, fetched once robots.txt permits; ATS results register the company board.",
        reference_url: Some("https://api-dashboard.search.brave.com/app/documentation/web-search/get-started"),
    },
    CatalogEntry {
        id: "ats_boards", name: "Company ATS boards (auto-discovered)", kind: SourceKind::Discovery, integration: Integration::Integrated,
        region: "global", homepage: "https://boards.greenhouse.io",
        source_filters: &[], fields: BOARD_FIELDS,
        limitations: &["Boards are found by web search, career pages and manual imports; ATS_BOARDS_PER_RUN boards per run", "Greenhouse, Lever, Ashby, Recruitee, Workable, SmartRecruiters (official public board APIs)"],
        access_note: "Shared registry of public company boards, synced through each ATS's documented public API; full listings also detect expired postings.",
        reference_url: None,
    },
    CatalogEntry {
        id: "career_pages", name: "Employer career pages (crawl)", kind: SourceKind::Discovery, integration: Integration::Partial,
        region: "global", homepage: "https://schema.org/JobPosting",
        source_filters: &[], fields: &["title", "company", "location", "description", "url", "employment_type", "salary", "posted_date"],
        limitations: &[
            "robots.txt is always respected; hosts with unreachable/forbidden robots.txt are not crawled",
            "Finds jobs via page links, sitemaps and RSS/Atom; JavaScript-only career sites are not rendered",
            "Login, CAPTCHA or anti-bot pages are recorded as refused and never bypassed",
        ],
        access_note: "Generic extractor: schema.org JobPosting JSON-LD first, cautious page-text fallback (low confidence). Covers employer sites and ATS platforms without an adapter (e.g. Keka, Darwinbox, Zoho Recruit, Personio) when their pages publish JobPosting data.",
        reference_url: Some("https://www.rfc-editor.org/rfc/rfc9309"),
    },
    CatalogEntry {
        id: "searxng", name: "SearXNG (self-hosted)", kind: SourceKind::Discovery, integration: Integration::CredentialsRequired,
        region: "global", homepage: "https://docs.searxng.org",
        source_filters: &[filter::KEYWORDS], fields: &[],
        limitations: &["Off unless SEARXNG_URL points to your own instance with format=json enabled", "You are responsible for which upstream engines it queries and their terms"],
        access_note: "Optional no-cost web search provider for discovery.",
        reference_url: Some("https://docs.searxng.org/dev/search_api.html"),
    },
    CatalogEntry {
        id: "bing_search", name: "Bing Web Search API", kind: SourceKind::Discovery, integration: Integration::Unsupported,
        region: "global", homepage: "https://learn.microsoft.com/en-us/lifecycle/announcements/bing-search-api-retirement",
        source_filters: &[], fields: &[],
        limitations: &["Retired by Microsoft on 2025-08-11; its successor (Grounding with Bing) does not return raw results"],
        access_note: "Not usable.",
        reference_url: Some("https://learn.microsoft.com/en-us/lifecycle/announcements/bing-search-api-retirement"),
    },
    CatalogEntry {
        id: "google_cse", name: "Google Custom Search JSON API", kind: SourceKind::Discovery, integration: Integration::Unsupported,
        region: "global", homepage: "https://developers.google.com/custom-search/v1/overview",
        source_filters: &[], fields: &[],
        limitations: &["Closed to new customers; discontinued for existing customers on 2027-01-01", "Its suggested replacement only searches sites you register"],
        access_note: "Not implemented.",
        reference_url: Some("https://developers.google.com/custom-search/v1/overview"),
    },
    CatalogEntry {
        id: "ncs", name: "National Career Service (Govt. of India)", kind: SourceKind::JobSite, integration: Integration::Pending,
        region: "india", homepage: "https://www.ncs.gov.in",
        source_filters: &[], fields: &[],
        limitations: &["No documented public API or permitted feed was found in this evaluation"],
        access_note: "Government employment portal. Pending: verify whether an official data feed exists (e.g. on data.gov.in) and its licence before integrating. Use manual links until then.",
        reference_url: None,
    },
    // --- Evaluated, not integrated yet (provider pending) -----------------
    CatalogEntry {
        id: "careerjet", name: "Careerjet", kind: SourceKind::JobSite, integration: Integration::Pending,
        region: "india", homepage: "https://www.careerjet.co.in",
        source_filters: &[], fields: &[],
        limitations: &["Search API v4 needs a partner key and the end user's IP / user agent per request", "Official API page could not be verified"],
        access_note: "Partner API exists (locale en_IN). Pending: needs a partner account and verified documentation before integrating.",
        reference_url: Some("https://www.careerjet.im/partners/api"),
    },
    CatalogEntry {
        id: "youth4work", name: "Youth4work", kind: SourceKind::JobSite, integration: Integration::Pending,
        region: "india", homepage: "https://www.youth4work.com",
        source_filters: &[], fields: &[],
        limitations: &["Public tools API found, but its response schema and terms could not be verified"],
        access_note: "Keyless public 'search_jobs' tool API published by Youth4work. Pending verification of the schema and terms.",
        reference_url: Some("https://gitea.com/youth4work/youth4work-public-api-examples"),
    },
    // --- Evaluated Indian / major job sites: no permitted access ----------
    CatalogEntry {
        id: "naukri", name: "Naukri", kind: SourceKind::JobSite, integration: Integration::ManualLink,
        region: "india", homepage: "https://www.naukri.com",
        source_filters: &[], fields: &[],
        limitations: &["No public API or permitted feed"],
        access_note: "Terms prohibit automated crawling/scraping. Search on the site and use “Import from a job URL” or add jobs manually.",
        reference_url: Some("https://www.naukri.com/termsconditions"),
    },
    CatalogEntry {
        id: "foundit", name: "Foundit (Monster India)", kind: SourceKind::JobSite, integration: Integration::ManualLink,
        region: "india", homepage: "https://www.foundit.in",
        source_filters: &[], fields: &[],
        limitations: &["No public API or permitted feed found"],
        access_note: "No documented API, feed or partner route for job seekers.",
        reference_url: Some("https://www.foundit.in/info/terms-and-conditions"),
    },
    CatalogEntry {
        id: "timesjobs", name: "TimesJobs", kind: SourceKind::JobSite, integration: Integration::ManualLink,
        region: "india", homepage: "https://www.timesjobs.com",
        source_filters: &[], fields: &[],
        limitations: &["No public API or permitted feed found"],
        access_note: "No documented API or permitted feed.",
        reference_url: Some("https://www.timesjobs.com/termsandconditions.html"),
    },
    CatalogEntry {
        id: "iimjobs", name: "iimjobs", kind: SourceKind::JobSite, integration: Integration::ManualLink,
        region: "india", homepage: "https://www.iimjobs.com",
        source_filters: &[], fields: &[],
        limitations: &["No public API or permitted feed"],
        access_note: "Terms say robots are technically excluded and must not be circumvented.",
        reference_url: Some("https://www.iimjobs.com/terms/"),
    },
    CatalogEntry {
        id: "hirist", name: "Hirist", kind: SourceKind::JobSite, integration: Integration::ManualLink,
        region: "india", homepage: "https://www.hirist.tech",
        source_filters: &[], fields: &[],
        limitations: &["No public API or permitted feed found"],
        access_note: "No documented API or feed (same group as iimjobs).",
        reference_url: Some("https://www.hirist.tech/terms/"),
    },
    CatalogEntry {
        id: "instahyre", name: "Instahyre", kind: SourceKind::JobSite, integration: Integration::PartnerOnly,
        region: "india", homepage: "https://www.instahyre.com",
        source_filters: &[], fields: &[],
        limitations: &["Integrations are for subscribed employers via ATS partners"],
        access_note: "No job-seeker API. Many Instahyre employers also publish on Greenhouse/Lever boards — import those instead.",
        reference_url: Some("https://help.instahyre.com/en/category/integrations-fvfb3u/"),
    },
    CatalogEntry {
        id: "cutshort", name: "Cutshort", kind: SourceKind::JobSite, integration: Integration::PartnerOnly,
        region: "india", homepage: "https://cutshort.io",
        source_filters: &[], fields: &[],
        limitations: &["API is a paid recruiter product for sourcing candidates"],
        access_note: "Terms forbid automated access to the service; the API requires a paid recruiter key.",
        reference_url: Some("https://cutshort.io/terms"),
    },
    CatalogEntry {
        id: "wellfound", name: "Wellfound", kind: SourceKind::JobSite, integration: Integration::ManualLink,
        region: "global", homepage: "https://wellfound.com/jobs",
        source_filters: &[], fields: &[],
        limitations: &["Former AngelList API is no longer available"],
        access_note: "No public API. Many startups listed there also use Ashby/Lever/Greenhouse boards.",
        reference_url: Some("https://wellfound.com/terms"),
    },
    CatalogEntry {
        id: "freshersworld", name: "Freshersworld", kind: SourceKind::JobSite, integration: Integration::ManualLink,
        region: "india", homepage: "https://www.freshersworld.com",
        source_filters: &[], fields: &[],
        limitations: &["No public API or permitted feed found"],
        access_note: "Terms limit content to personal use; no API.",
        reference_url: Some("https://www.freshersworld.com/terms-of-use"),
    },
    CatalogEntry {
        id: "internshala", name: "Internshala", kind: SourceKind::JobSite, integration: Integration::ManualLink,
        region: "india", homepage: "https://internshala.com",
        source_filters: &[], fields: &[],
        limitations: &["No public API or permitted feed"],
        access_note: "Terms prohibit bots, spiders and scraping.",
        reference_url: Some("https://internshala.com/terms"),
    },
    CatalogEntry {
        id: "linkedin", name: "LinkedIn Jobs", kind: SourceKind::JobSite, integration: Integration::PartnerOnly,
        region: "global", homepage: "https://www.linkedin.com/jobs",
        source_filters: &[], fields: &[],
        limitations: &["Job Posting API is for approved Talent Solutions partners and posts jobs; it does not list them"],
        access_note: "User Agreement prohibits automated access. Use “Import from a job URL” only for pages you can open yourself.",
        reference_url: Some("https://learn.microsoft.com/en-us/linkedin/talent/job-postings/api/overview"),
    },
    CatalogEntry {
        id: "indeed", name: "Indeed India", kind: SourceKind::JobSite, integration: Integration::PartnerOnly,
        region: "india", homepage: "https://in.indeed.com",
        source_filters: &[], fields: &[],
        limitations: &["Publisher (search) API retired; remaining APIs are for ATS partners and employers"],
        access_note: "Site use is limited to personal job seeking; no job-seeker API.",
        reference_url: Some("https://in.indeed.com/legal"),
    },
];

pub fn catalog() -> &'static [CatalogEntry] {
    CATALOG
}

pub fn entry(id: &str) -> Option<&'static CatalogEntry> {
    CATALOG.iter().find(|e| e.id == id)
}

/// Settings and sync health stored for a source.
#[derive(Debug, Clone, Serialize, FromRow)]
pub struct SourceSettings {
    pub source: String,
    pub enabled: bool,
    pub last_attempt_at: Option<DateTime<Utc>>,
    pub last_success_at: Option<DateTime<Utc>>,
    pub last_fetched: Option<i32>,
    pub last_error: Option<String>,
    pub last_error_at: Option<DateTime<Utc>>,
    pub consecutive_failures: i32,
}

pub async fn all_settings(pool: &PgPool) -> Result<HashMap<String, SourceSettings>, sqlx::Error> {
    let rows = sqlx::query_as::<_, SourceSettings>(
        "SELECT source, enabled, last_attempt_at, last_success_at, last_fetched, last_error,
                last_error_at, consecutive_failures
         FROM job_source_settings",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|r| (r.source.clone(), r)).collect())
}

/// Integrated sources the user disabled.
pub async fn disabled(pool: &PgPool) -> Result<HashSet<String>, sqlx::Error> {
    let rows = sqlx::query_scalar::<_, String>("SELECT source FROM job_source_settings WHERE NOT enabled")
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().collect())
}

pub async fn is_enabled(pool: &PgPool, source: &str) -> Result<bool, sqlx::Error> {
    Ok(!disabled(pool).await?.contains(source))
}

pub async fn set_enabled(pool: &PgPool, source: &str, enabled: bool) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO job_source_settings (source, enabled) VALUES ($1, $2)
         ON CONFLICT (source) DO UPDATE SET enabled = EXCLUDED.enabled, updated_at = NOW()",
    )
    .bind(source)
    .bind(enabled)
    .execute(pool)
    .await?;
    Ok(())
}

/// Record a fetch outcome. Failures to record are logged, never fatal.
pub async fn record_sync(pool: &PgPool, source: &str, outcome: Result<usize, &str>) {
    let result = match outcome {
        Ok(fetched) => {
            sqlx::query(
                "INSERT INTO job_source_settings (source, last_attempt_at, last_success_at, last_fetched, consecutive_failures)
                 VALUES ($1, NOW(), NOW(), $2, 0)
                 ON CONFLICT (source) DO UPDATE SET last_attempt_at = NOW(), last_success_at = NOW(),
                     last_fetched = EXCLUDED.last_fetched, consecutive_failures = 0, updated_at = NOW()",
            )
            .bind(source)
            .bind(i32::try_from(fetched).unwrap_or(i32::MAX))
            .execute(pool)
            .await
        }
        Err(message) => {
            let message: String = message.chars().take(500).collect();
            sqlx::query(
                "INSERT INTO job_source_settings (source, last_attempt_at, last_error, last_error_at, consecutive_failures)
                 VALUES ($1, NOW(), $2, NOW(), 1)
                 ON CONFLICT (source) DO UPDATE SET last_attempt_at = NOW(), last_error = EXCLUDED.last_error,
                     last_error_at = NOW(), consecutive_failures = job_source_settings.consecutive_failures + 1,
                     updated_at = NOW()",
            )
            .bind(source)
            .bind(message)
            .execute(pool)
            .await
        }
    };
    if let Err(error) = result {
        tracing::warn!(%source, %error, "Could not record source sync status");
    }
}

/// True for ids that have a working adapter (feeds or company boards).
pub fn has_adapter(id: &str) -> bool {
    sources::FEED_SOURCES.contains(&id) || sources::SUPPORTED_SOURCES.contains(&id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_integrations_are_real() {
        let mut seen = HashSet::new();
        for e in catalog() {
            assert!(seen.insert(e.id), "duplicate catalog id {}", e.id);
            // Never mark a source integrated without an adapter, and never
            // list an adapter as unavailable.
            assert_eq!(e.integration == Integration::Integrated, has_adapter(e.id), "{}", e.id);
            assert!(e.homepage.starts_with("https://"), "{}", e.id);
        }
        for id in sources::FEED_SOURCES.iter().chain(sources::SUPPORTED_SOURCES) {
            assert!(entry(id).is_some(), "adapter {id} missing from the catalog");
        }
    }
}
