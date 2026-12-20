# Discovery engine: stages, providers, extraction, browser decision

How the existing discovery code maps onto a staged pipeline, and what this
milestone added. Nothing was rewritten: stages are the existing functions,
each testable on its own.

## 1. Stages

| # | Stage | Code | Notes |
|---|---|---|---|
| 1 | Query and source generation | `scope::allowed`, `search::enabled_feed_sources`, `web::provider::queries` | scope-aware phrasing (India / Global / All) |
| 2 | URL discovery | `web::web_search`, `web::registry`, `web::crawl` (sitemaps, RSS/Atom, links) | registry of ATS boards and career sites |
| 3 | URL normalisation | `jobs::normalize_url`, `web::registry::classify` | restricted portals skipped |
| 4 | Fetch and extraction | source adapters, `web::crawl::job_page`, `jobs::extract` | order below; SSRF guard (`netguard`), robots.txt, per-host pacing |
| 5 | Job normalisation | `JobInput::clean`, `region::classify` | region and eligibility |
| 6 | Duplicate detection | `search::upsert_posting`, `dedup` | [DEDUPLICATION](DEDUPLICATION.md) |
| 7 | Relevance scoring | profile criteria, `synonyms`, `jobs::fit` | [RANKING](RANKING.md) |
| 8 | Persistence and history | `jobs`, `job_source_links` (+ provenance), `job_events` | nothing deleted |
| 9 | Metrics | `job_search_runs` (+ `metrics_version`), `search_provider_usage` | [DISCOVERY_INTELLIGENCE](DISCOVERY_INTELLIGENCE.md) |

A provider or source failure is recorded in its own `source_results` entry
and never stops the others (each feed is its own task; each web layer has its
own time budget).

## 2. Providers

| Provider | Status | Configuration |
|---|---|---|
| ATS public APIs (Greenhouse, Lever, Ashby, Recruitee, Workable, SmartRecruiters) | implemented | registry; `ATS_DISCOVERY_ENABLED`, `ATS_BOARDS_PER_RUN` |
| Employer career pages (JSON-LD JobPosting, sitemaps, RSS/Atom) | implemented | `CAREER_CRAWL_ENABLED`, `CAREER_SITES_PER_RUN`, `CAREER_PAGES_PER_SITE` |
| Remotive, Jobicy, Remote OK | implemented | profile sources |
| Adzuna, Jooble | implemented | server-side keys |
| SearXNG (self-hosted) | implemented, tried first | `SEARXNG_URL`, `SEARXNG_DAILY_QUERY_LIMIT` |
| Brave Search API | implemented, **off by default**, fallback only | `BRAVE_SEARCH_ENABLED`, key, caps below |
| Browser rendering (Playwright) | **planned**, not implemented | see §5 |

### Brave cost controls

- `BRAVE_SEARCH_ENABLED=false` by default; requires `BRAVE_SEARCH_API_KEY`.
  (Behaviour change: a key alone no longer enables Brave.)
- Caps checked before every request: `BRAVE_DAILY_QUERY_LIMIT` (30),
  `BRAVE_MONTHLY_QUERY_LIMIT` (300, calendar month), `BRAVE_MAX_REQUESTS_PER_RUN` (5).
- Accounting: `search_provider_usage` per day (requests, results, rate
  limits, errors); monthly view `search_provider_usage_monthly`.
- Exhaustion: the run continues with the other providers and records
  `quota_exhausted`; nothing is retried against Brave.
- The app never buys credit, upgrades a plan or tops up. Brave's prices and
  any free monthly credit are set by Brave and can change — check its pricing
  page. `BRAVE_PRICE_PER_1000_USD` (optional) only multiplies recorded
  requests for an on-screen estimate.

### SearXNG

- Tried first; after two consecutive failures in a run, the next provider
  (Brave, if enabled) is used for the remaining queries.
- Health check on demand (Operations → Discovery intelligence, admin): one
  test query, counted against the SearXNG daily cap.
- Result URLs are normalised and de-duplicated within a run before any page
  is fetched.
- Limitations: SearXNG is a metasearch front-end. Its upstream engines may
  rate-limit, block or change; results are not a complete index of the web,
  and you are responsible for the engines it queries and their terms.

## 3. Extraction order

1. ATS-specific structured APIs (adapters).
2. schema.org `JobPosting` (JSON-LD).
3. Other structured page data.
4. Lightweight HTML extraction (low confidence, flagged in the UI).
5. Browser rendering — not implemented (§5).

Per job and source link the app keeps: original and normalised URL, source
name and id, extracted and normalised fields, content hash, extraction method
(`source_api`, `json_ld`, `html`, …), parser version
(`search::PARSER_VERSION`), first and last seen, last fetched, listing status
(`active` / `not_seen`). Full raw pages are **not** retained: only the
extracted description and structured metadata, which keeps storage small and
respects sites that do not permit copying pages. Re-processing therefore
means re-fetching the posting where the source still permits it.

## 4. Resource protection (2 GB VM)

| Control | Where |
|---|---|
| Feed concurrency | `DISCOVERY_MAX_CONCURRENT_SOURCES` (3 on cloud profiles) |
| Page fetch concurrency | 4 per run (`web::PAGE_CONCURRENCY`), per-host pacing, robots.txt |
| Per-layer time budget | 150 s each |
| Per-run budgets | queries, pages, boards, sites (settings) |
| One run at a time | per user (run lock) and per cycle |
| Timeouts | per source (feeds), per request (HTTP clients) |
| Region backfill | 200 jobs per 30 s, leader only |
| No AI required | discovery, regions, dedup and metrics run with `AI_EXECUTION_ENABLED=false` |
| No browser | nothing in the API process starts a browser |

## 5. Browser automation decision

**Decision:** HTTP extraction stays primary. A headless browser is not part of
this release. If added later it will be **Playwright** (not Selenium):

| | Playwright | Selenium |
|---|---|---|
| Driver model | bundled browsers, one protocol | separate WebDriver per browser |
| Waiting / network idle | built in | manual waits |
| Isolation | browser contexts (cheap) | new sessions (heavier) |
| Footprint | still ~300–500 MB RAM per Chromium instance | similar or more |

Requirements for a future integration (none are implemented):

- runs only in an **isolated worker** (a compute node or separate container),
  never inside the Axum API process or on the Cloud Lightweight VM;
- disabled by default, explicitly enabled per deployment;
- strictly bounded: one browser, a few contexts, per-host pacing, short
  timeouts, robots.txt respected;
- used only for pages that need JavaScript and permit automated access;
- never used to log in, solve CAPTCHAs or evade anti-bot measures;
- browser binaries installed by the operator on that worker (this project
  downloads nothing).
