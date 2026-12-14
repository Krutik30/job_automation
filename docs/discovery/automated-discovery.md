# Automated Discovery, Matching and the Career Workspace (Milestone 3)

## Pipeline

Search Profiles → scheduled discovery cycle → every live feed source →
normalization (adapters) → dedup / source links / freshness
(`search::upsert_posting`) → profile match + ranking → Discover.

All sources use the existing engine and the one `jobs` table. Nothing is
written per source.

## Schedule (`backend/src/jobs/discovery.rs`)

| Behaviour | Detail |
|---|---|
| When | `DISCOVERY_TIMES` in IST, default **08:00 and 20:00** (`DISCOVERY_ENABLED=false` turns it off) |
| Scheduler | The existing profile scheduler loop (60 s tick) calls `discovery::tick` — no second scheduler |
| Scope | Every **enabled** search profile (sequential runs, trigger `discovery`), every live feed source, locations default to India (remote/worldwide jobs always pass) |
| No overlap | One cycle at a time (`uq_discovery_cycles_running`), one search at a time (existing run lock); a cycle waits up to 20 min for a manual search |
| Missed slot | After a restart, the most recent missed slot runs once (`startup_catch_up`); older slots are not replayed |
| Interrupted | Cycles left `running` are marked failed at startup |
| History | `discovery_cycles`: trigger, slot, status, sources, profile runs, new/updated jobs, failed sources and errors; per-source detail stays in `job_search_runs` |
| Retry | `POST /api/v1/discovery/retry` re-runs only the sources that failed last time; dedup prevents duplicates |
| No profiles | The quick-search preferences are used India-wide |

Per-profile interval schedules still work and share the same lock.

## Providers

| Provider | Status | Notes |
|---|---|---|
| Remotive, Jobicy, Remote OK | Live (no key) | Remote-only feeds |
| **Adzuna** | Credentials required | `ADZUNA_APP_ID`, `ADZUNA_APP_KEY`; India via country `in`. Official docs refused automated reading, so fields are parsed leniently. Shown as live only after a successful sync. Predicted salaries are not stored. |
| **Jooble** | Credentials required | `JOOBLE_API_KEY` (India key from in.jooble.org); 100 requests/day. No publication date is provided, so freshness uses the discovery date. |
| Careerjet | Provider pending | Partner key plus per-request end-user IP and user agent; official page could not be verified |
| Youth4work | Provider pending | Public tools API found; response schema and terms could not be verified |
| Foundit, Naukri, TimesJobs, iimjobs, Hirist | Manual import | No permitted API or feed ([indian-sources.md](indian-sources.md)) |
| Instahyre, Cutshort | Manual import (partner/recruiter APIs only) | |
| Greenhouse, Lever, Ashby, Recruitee, Workable | Live (company boards) | Imported per company; not part of scheduled discovery |

`GET /api/v1/discovery/status` reports each feed as `live` (last sync OK),
`configured` (ready, never synced), `failing`, `credentials_required` or
`disabled`, with the **names** of required variables only. Keys are read
server-side, never sent to the browser and never logged (the source HTTP
client logs hosts only and strips URLs from errors).

## Internet discovery layers

Every run (scheduled cycle, profile run or quick search) also runs the
internet discovery layers in `backend/src/jobs/web/`:

- web search (Brave Search API / self-hosted SearXNG);
- auto-discovered company ATS boards;
- crawling of employer career pages (robots.txt respected).

Their postings go through the same filtering, deduplication, per-user
storage and analysis queue as the feeds above. Statuses, compliance rules
and gaps are in [SOURCE_COVERAGE.md](SOURCE_COVERAGE.md). Limits are in
Operations → Configuration (Discovery). Counters are shown in **Discover →
Discovery coverage** (`GET /api/v1/discovery/dashboard`).

## Matching and ranking (show all)

- Discovery runs use `ProfileCriteria.show_all`: a posting is kept when it is
  relevant to the profile (title, keyword or phrase). Employment type,
  experience and salary mismatches no longer hide it. They are stored in
  `job_search_profile_matches.matched_terms.mismatches` and lower its rank.
  Manual "Run now" keeps the stricter filtering.
- Every discovered job gets a Job Fit Score:
  - AI-assisted for up to `OLLAMA_MAX_ANALYSES_PER_RUN` jobs per pass.
  - Rules-only (deterministic, immediate) beyond that
    (`ANALYSIS_RULES_PRESCORE`).
  - "Analyze" in the workspace refines a score with AI.
- `GET /jobs?sort=match` orders by tier, then score, then freshness:
  1. Strong match.
  2. Good match.
  3. Partial match (stretch).
  4. Low match.
  5. Not scored.

  "Not enough information" is shown instead of a score when the career
  profile or the job lacks the data. Learning and interested skills never
  count as demonstrated (see [job-intelligence.md](../ai/job-intelligence.md)).
- Discover shows **all** jobs by default. Every filter is optional, and a
  job with missing data is hidden only by a filter you set.

## Freshness

| Field | Meaning |
|---|---|
| `posted_at` | Publication date from the source (never inferred) |
| `first_seen_at` | First discovery |
| `last_seen_at` | Last time any source returned it |
| `last_verified_at` | Last time its own source confirmed it |
| `expires_at` | Closing date, only when a source publishes one (adapter `metadata.expires_at`); a past date → expired |

`GET /jobs?posted_within_days=1|3|7|14|30` filters by `posted_at`. Jobs
whose source gives no date use `first_seen_at` instead, and the card shows
"Found …" rather than "Posted …". Jobs are never expired because of a single
failed or partial sync (missed checks only count on successful full company
board fetches).

## Frontend information architecture

Navigation:
- **Job search**: Home · Discover · Saved jobs · Applications.
- **Career**: Resume Studio · Interview Studio · Career profile · Career
  insights.

Hash routes (`#/discover`…); old anchors redirect.

| Page | Built on |
|---|---|
| Home | Discovery status, strongest/new matches, saved/applied counts |
| Discover | Filters + search profiles; ranked results with load-more; right panel (desktop ≥ 1280 px) or full-screen sheet with the Job Opportunity Workspace |
| Saved jobs | `status = shortlisted` |
| Applications | Pipeline on job statuses (to apply → applied → closed). Contacts and follow-ups are not modelled yet |
| Resume Studio | Existing component, unchanged |
| Interview Studio | Honest "not available yet" page (no interview code exists) |
| Career profile | Existing profile form + career records (moved unchanged) |
| Career insights | Computed from your jobs: skill demand, skill gaps, match quality, cities, funnel, sources |

Source Management is no longer in the UI. Its backend (catalog, settings,
sync health, `/sources/*` API) remains. Missing credentials appear in the
discovery status bar. Retired, unused components: `Jobs.tsx`,
`JobSearchPanel.tsx`, `SourceManagement.tsx` (kept on disk; safe to delete
after verification).

Mobile (≤ 960 px): top bar + bottom tab bar, filter bottom sheet, full-screen
job workspace, 44 px touch targets, no horizontal overflow by design. The PWA
manifest and service worker are unchanged. Dark theme is not provided: the
existing feature components use fixed light colors.
