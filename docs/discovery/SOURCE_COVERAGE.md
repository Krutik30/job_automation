# Source Coverage

This lists every job source and discovery method with its **actual**
implementation status. A source counts as integrated only when working code
uses a permitted access method. Statuses also appear in the app's source
catalog (`GET /api/v1/sources/catalog`). Live sync health (last success,
last error) is shown in **Discover → Discovery coverage**.

| Status | Meaning |
|---|---|
| **Implemented** | Code exists and needs nothing more than the defaults. |
| **Credentials required** | Implemented. Works once a key or URL is configured. |
| **Partial** | Implemented with known gaps (listed). |
| **Authorization required** | Only partners/employers may use the API; not usable by an individual. |
| **Pending** | An interface may exist, but its documentation or terms could not be verified. |
| **Manual only** | No permitted automated access. Open the site, then use "Import from a job URL" (one user-initiated fetch) or add the job by hand. |
| **Unsupported** | Retired or closed, or access would violate terms. |

Nothing was run during implementation. "Implemented" means implemented in
code and covered by unit tests, not verified against the live service.

## Discovery architecture (layers)

Every layer feeds the same pipeline in `jobs::search::run_search`:

1. Profile criteria and exclusions.
2. Location scope and freshness.
3. Cross-source deduplication (`upsert_posting`: same posting, URL or
   fingerprint → one canonical job; every source is kept in
   `job_source_links`).
4. Per-user storage.
5. The AI analysis queue.
6. Ranking. Under the show-all profile policy, unrelated jobs are kept and
   ranked lower.

| Layer | Run-result id | Status | How it works |
|---|---|---|---|
| A. Official APIs and feeds | `remotive`, `jobicy`, `remoteok`, `adzuna`, `jooble` | Implemented (Adzuna and Jooble need credentials) | Keyword search per profile term (`jobs/sources/*`). |
| B. Company ATS boards (auto-discovered: Greenhouse, Lever, Ashby, Recruitee, Workable, SmartRecruiters) | `ats_boards` | Implemented | Shared registry `discovery_targets`, fed by web search, career pages, manual imports and a seed from boards you already imported. Each run syncs up to `ATS_BOARDS_PER_RUN` boards not synced for you in 6 h, through the official public APIs. Full listings drive expiry detection. Failing boards back off; 401/403/404 boards are marked blocked. |
| C. Web search discovery | `web_search` | Credentials required | Profile-driven queries: ATS `site:` queries per title, then title × India/remote, then skills. Results are classified: ATS → registry; restricted portal → skipped; career page → registry; job page → fetched if robots.txt allows, then parsed. Per-run and per-day request caps. |
| D. Career-page crawling | `career_pages` | Partial | Registered career sites: robots.txt (RFC 9309), polite pacing (≥ 2 s, `Crawl-delay` honoured), page links, RSS/Atom, sitemaps (one index level). JSON-LD `JobPosting` first; a cautious page-text fallback is marked **low confidence**. |
| E. Manual / assisted import | — | Implemented | "Import from a job URL" (`POST /jobs/extract`, SSRF-guarded) and manual entry, for sources without permitted automation. |

## Web search providers (evaluated December 2026)

| Provider | Status | Notes |
|---|---|---|
| Brave Search API | **Credentials required** (`BRAVE_SEARCH_API_KEY`) | Own web index; official API. Each plan includes about $5 of monthly credit (≈1,000 requests); after that it is paid per request, so there is no free standalone plan. Capped by `BRAVE_DAILY_QUERY_LIMIT` (default 30/day). Storing results requires an arrangement with Brave: the app does **not** store search results, it only follows result URLs to the employer's own page. Check the current terms before enabling. |
| SearXNG (self-hosted) | **Credentials required** (configuration: `SEARXNG_URL`) | Free metasearch you host yourself (`format=json`). You are responsible for which upstream engines it uses and for their terms. Prefer engines that permit API-style use. |
| Bing Web Search API | **Unsupported** | Retired 2025-08-11. "Grounding with Bing" does not return raw results. |
| Google Custom Search JSON API | **Unsupported** | Closed to new customers; ends 2027-01-01 for existing customers. The suggested replacement (Vertex AI / Agent Search) searches only sites you register. |
| SERP scraping APIs (results scraped from Google/Bing) | **Unsupported** | They depend on scraping engines whose terms prohibit it. |

## Company ATS platforms

| Platform | Status | Access |
|---|---|---|
| Greenhouse | Implemented | Job Board API (public) |
| Lever | Implemented | Postings API (public) |
| Ashby | Implemented | Public Job Posting API |
| Recruitee | Implemented | Careers Site API (offers) |
| Workable | Implemented | Public accounts endpoint |
| SmartRecruiters | Implemented | Public Posting API (list + detail, no authentication). The list has no descriptions, so the first 60 postings of a board are fetched in full and the rest are kept as summaries with a warning. Company identifiers keep their case. |
| Keka, Darwinbox, Zoho Recruit, Personio, others | Partial (via career-page crawl) | Their public job pages are parsed when they publish schema.org `JobPosting`. |

## Indian and international job portals

Evidence for the portal verdicts is in [indian-sources.md](indian-sources.md).
Search results that point to these hosts are **counted and skipped**, never
fetched (`jobs/web/registry.rs::RESTRICTED_HOSTS`).

| Portal | Status |
|---|---|
| Naukri, Foundit (Monster India), TimesJobs, iimjobs, Hirist, Wellfound, Freshersworld, Internshala, Shine, Apna, WorkIndia | Manual only |
| Instahyre, Cutshort, LinkedIn Jobs, Indeed India | Authorization required (partner programmes) |
| Glassdoor, ZipRecruiter, SimplyHired, CareerBuilder | Manual only (terms bar automated collection) |
| Careerjet | Pending (partner key; per-request end-user IP/user agent) |
| Youth4work | Pending (schema and terms not verifiable) |
| National Career Service (ncs.gov.in) | Pending (no documented public API or licensed feed found; check data.gov.in) |
| Adzuna India, Jooble India | Credentials required (implemented) |

## Compliance rules (enforced in code)

- **robots.txt:**
  - Unreachable, 401/403 or 5xx robots.txt means nothing is fetched from
    that host.
  - A 404 robots.txt means allowed.
  - Our agent token is `PersonalJobSearchOS`, and the user agent is honest.
- **Access controls:** 401/403/429/451 responses, login pages and CAPTCHA or
  anti-bot challenges are recorded as refused and never bypassed. There are
  no fake accounts, stolen sessions, headless browsers or proxy rotation.
- **Network safety:** every discovered URL goes through the SSRF-guarded
  client: public addresses only, ports 80/443, size caps.
- **Attribution:** the original job URL and source are kept. Postings found
  by several sources keep every source reference.
- **Quotas:** per-run and per-day caps per provider (`search_provider_usage`).
  When a provider is rate-limited or out of credit, it is dropped for the
  rest of the run.

## Known gaps

- JavaScript-only career sites (no server-rendered links, sitemap or
  JSON-LD) are not discovered. Rendering them would need a headless
  browser, which is deliberately not used.
- The page-text fallback can misread company or location, so those jobs are
  marked **Uncertain extraction**.
- Indian portals mostly prohibit automated collection, so India-specific
  coverage relies on Adzuna, Jooble, company ATS boards, employer career
  pages and web search.
- Search costs: Brave is paid beyond the monthly credit. Raise the caps
  deliberately.
