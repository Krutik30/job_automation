# India and Global discovery

Code: `backend/src/jobs/scope.rs`, `backend/src/jobs/region.rs`,
`backend/src/jobs/web/provider.rs` (query phrasing), `search::run_search`.
Migration `202612240002_discovery_scope_provenance.sql`.

## 1. Scopes

| Scope | Feeds | Layers | Web-search phrasing | Postings kept |
|---|---|---|---|---|
| `india` (default for new profiles) | Adzuna (when `ADZUNA_COUNTRY=in`), Jooble | web search, ATS boards, career pages | profile's Indian locations or "India", plus "remote India" | all except clearly *Global* regions |
| `global` | Remotive, Jobicy, Remote OK, Adzuna (other country) , Jooble | same | non-Indian locations, else "remote" | all except clearly *India* regions |
| `all` | every enabled source | same | India phrases, then "remote" | everything |

- Each **search profile** has `discovery_scope`. Existing profiles: `india`
  if every location was Indian, else `all` (same behaviour as before). Their
  `enabled_sources`, filters and exclusions are unchanged and still apply.
- Each **user** may narrow sources per scope (`discovery_scope_settings`,
  Discover → Manage → *Sources for India and Global*). Effective sources =
  profile sources ∩ sources serving the scope ∩ the user's choice.
- Quick searches and runs from before scopes behave as `all`.
- Every run records its `scope`.

## 2. Regions (`region.rs`, rules version 1)

`india` · `remote_india` · `hybrid_india` · `global_remote` · `country` ·
`unknown`, plus `country_code` and an `eligibility` text.

- India (country or Indian city alias) → `india` / `remote_india` / `hybrid_india`.
- Remote without India → `country` when limited to a country or area
  ("Remote — US only", "Remote — Europe only"), else `global_remote`
  (eligibility "open worldwide" when stated, otherwise "not stated by the
  source"). **Remote is never assumed to include India.**
- Missing or unrecognised location → `unknown`; never India. Unknown jobs are
  kept and listed under *All jobs* only.
- The source's own eligibility (Remotive's candidate location, Adzuna's
  country) is part of the input.
- Existing jobs are classified in the background (leader watchdog, 200 per
  30 s), not in SQL.

`GET /jobs?scope=india|global|all&region=…&include_duplicates=` filters the
list; the Discover page has India / Global / All tabs (remembered per
browser) and a region filter. Hard exclusions, freshness and show-all are
unchanged.

### India eligibility (rules version 2)

`jobs.india_eligible` is stored separately from the region: `true` for India
regions and for remote jobs stated as open worldwide, `false` for jobs limited
to another country or area, `NULL` when unknown (remote with countries not
stated, unknown location). India runs drop only `false`; the India list shows
India regions plus `india_eligible = true`; unknowns appear under All jobs.
Jobs classified by rules version 1 are re-classified in the background.

## 3. Scheduling

The existing twice-daily cycle (default 08:00 and 20:00 IST,
`DISCOVERY_TIMES`) runs every enabled profile, one at a time — so India and
Global profiles run as separate runs with their own query phrasing and
budgets per run (`WEB_SEARCH_MAX_QUERIES_PER_RUN`, Brave per-run cap). Runs
never overlap (one search per user at a time, one cycle at a time).
Separate *times* per scope are not configurable yet (planned); use profile
schedules for extra runs.

## 4. Indian job portals — integration status

The evaluation in [indian-sources.md](indian-sources.md) (December 2026)
stands; nothing found since changes it. It was not re-verified online for
this milestone (no network access was used) — re-check terms, robots.txt and
partner programmes before changing a status.

| Portal | Public API for job seekers | Permitted feed | Status | Notes |
|---|---|---|---|---|
| Naukri | No | No | Manual link only | Terms bar automated collection |
| Foundit (Monster India) | No | No | Manual link only | Terms page not verifiable |
| TimesJobs | No | No | Manual link only | Terms not verifiable |
| IIMJobs | No | No | Manual link only | Terms bar automated collection |
| Hirist | No | No | Manual link only | Terms not verifiable |
| Instahyre | No | No | Partner-only | ATS integrations for subscribed employers only |
| Cutshort | Recruiter (sourcing) API only | No | Partner-only | Not a job-search API |

All of them are on the web registry's restricted list
(`web/registry.rs`): search results pointing at them are skipped, never
fetched. "Manual link only" = open the site yourself and save a job with
*Import from a job URL* or add it manually.

The app never logs in, bypasses CAPTCHAs, paywalls or anti-bot systems, or
scrapes sites that forbid it. India coverage instead comes from:

1. **Employer career pages** of Indian companies (registry, robots.txt,
   JSON-LD `JobPosting`, sitemaps, RSS/Atom) — implemented.
2. **ATS boards** of Indian companies on Greenhouse, Lever, Ashby,
   Recruitee, Workable, SmartRecruiters — implemented. Indian ATS products
   (e.g. Keka, Darwinbox, Zoho Recruit) — planned only if they publish
   public job endpoints with permitting terms.
3. **Adzuna India** and **Jooble** official APIs — implemented, need keys.
4. **India-phrased web search** via SearXNG (and Brave when enabled).
5. Manual add by URL for a job you found elsewhere (existing *Add job*).
