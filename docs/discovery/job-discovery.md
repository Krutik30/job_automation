# Job Discovery

How jobs get into the Job Inbox: search profiles, the quick search, job
sources, filtering, normalization, deduplication, scheduling, run history and
the related API.

Status labels: **Implemented** (code exists and has unit/integration tests
written), **Needs local verification** (not yet compiled or run by the
developer after the latest change), **Planned** (not implemented).

| Capability | Status |
|---|---|
| Free feed search (Remotive, Jobicy, Remote OK) | Implemented |
| Quick search with saved preferences (`job_search_preferences`) | Implemented |
| Search profiles: CRUD, duplicate, enable/disable | Implemented — needs local verification (Milestone 1) |
| Profile-aware filtering (titles, phrases, employment type, experience, salary) | Implemented — needs local verification |
| Skill classification on profiles | Implemented — needs local verification |
| Scheduled profile searches (in-process) | Implemented — needs local verification |
| Search history per profile, inbox filter by profile | Implemented — needs local verification |
| Greenhouse / Lever / Ashby / Recruitee / Workable board adapters | Implemented for preview and board import (Source Management UI), **not** used by searches |
| Job freshness states, cross-source dedup, repost detection | Implemented — see [job-intelligence.md](../ai/job-intelligence.md) |
| Inbox views (new, high fit, possibly expired…) | Implemented (`GET /jobs?view=`, inbox "view" filter) |
| Source catalog, enable/disable, sync health | Implemented — see [source-adapters.md](source-adapters.md) |
| Indian location aliases (Bangalore = Bengaluru, Delhi NCR…) | Implemented (`jobs/locations.rs`) |
| Indian job sites (Naukri, Foundit, LinkedIn…) | Evaluated: no permitted access — manual link only. See [indian-sources.md](indian-sources.md) |

---

## 1. Concepts

```mermaid
flowchart LR
    SP[Search profile] -->|build| PREF[SearchPreferences + ProfileCriteria]
    QS[Quick search<br/>job_search_preferences] --> PREF2[SearchPreferences]
    PREF --> ENG[Search engine<br/>jobs/search.rs]
    PREF2 --> ENG
    ENG -->|concurrent fetch| SRC[Remotive · Jobicy · Remote OK]
    ENG -->|filter, dedupe, upsert| JOBS[(jobs)]
    ENG -->|profile runs| M[(job_search_profile_matches)]
    ENG --> RUNS[(job_search_runs)]
    JOBS -->|pending| AI[Ollama analysis worker]
```

- **Quick search** — the original "Search Now" panel. Uses the single-row
  `job_search_preferences` table. Unchanged by Milestone 1.
- **Search profile** — a named, independent configuration
  (`job_search_profiles`). Each profile has its own titles, keywords, skills,
  locations, filters, sources, limits and schedule. Running a profile uses the
  same engine and writes to the same canonical `jobs` table.
- Only **one search runs at a time** (quick or profile). Starting another while
  one is running returns the running search with a notice.

## 2. Search profiles

Code: `backend/src/jobs/profiles.rs`, API in `backend/src/api/search.rs`,
UI in `frontend/src/components/SearchProfiles.tsx` (shown in the Job Inbox,
sidebar link **Search Profiles**). Migration:
`backend/migrations/202612090001_job_search_profiles.sql`.

### Fields

| Group | Field | Behaviour |
|---|---|---|
| Profile | `name` (unique, case-insensitive, ≤ 100 chars), `description`, `enabled` | Disabled profiles are never run by the scheduler. "Run now" still works. |
| Roles | `job_titles`, `title_synonyms` | A job matches a title when **every word** of the title appears in the job title ("Backend Engineer" matches "Software Engineer, Backend"). |
| Keywords | `include_keywords` | Whole-word match in title, source tags or description. |
| | `exact_phrases` | Verbatim (case-insensitive) substring of title or description. |
| | `exclude_keywords` | Rejects jobs whose **title** contains the term (same as quick search). |
| Skills | `skills[]` = `{ name, category?, classification }` | Classification: `demonstrated`, `needs_strengthening`, `learning`, `interested`. Skills are **not filters**; matched skills are recorded per job. |
| Domain | `domain_tags` | Recorded when a job mentions them; not a filter. |
| Location | `locations`, `work_modes` (`remote`, `hybrid`, `onsite`) | Same rules as quick search (see §4). |
| Experience | `experience_mode` = `any` \| `profile` \| `manual`, `min_experience_years`, `max_experience_years` | See §4. |
| Employment | `employment_types` (`full_time`, `part_time`, `contract`, `internship`) | Jobs with an unknown type pass. |
| Salary | `salary_min`, `salary_currency` (required with a minimum) | Compared only when the job states a salary in the same currency. |
| Companies | `preferred_companies` | Flagged on matches; not a filter. |
| | `excluded_companies` | Rejects jobs whose company contains the name. |
| Sources & limits | `enabled_sources`, `max_results_per_source` (1–500), `max_age_days` (1–365), `auto_analyze` | Same meaning as quick search. |
| Schedule | `schedule_enabled`, `schedule_interval_hours` (1–168; UI offers 6, 12, 24, 48, 168) | See §7. |

A profile needs at least one job title, alternative title, include keyword or
exact phrase. Lists are trimmed, de-duplicated, ≤ 25 entries of ≤ 100
characters; at most 40 search terms and 60 skills in total.

### Skill classification and the career profile

Profile skills are **search terms**, not career records. The career `skills`
table (My Profile) stays the single source of truth for professional skills
used in resumes. The API reports `in_career_profile` for each profile skill
(a career skill or project technology with the same name exists). The UI
warns when a skill is marked `demonstrated` but is not in the career profile,
and offers "Add my career skills as demonstrated". Resume Studio never reads
profile skills.

### Inferring from the career profile

`GET /api/v1/jobs/search/profiles/career-defaults` returns the dated work
experience (`total_years`, overlaps merged), recent job titles, career skills
and profile location. The form uses it for one-click title and skill entry and
for `experience_mode = profile`.

## 3. Running a search

1. A run row is created in `job_search_runs` (`status = running`,
   `trigger = manual | scheduled`). Profile runs also store `profile_id`, a
   `profile_name` snapshot and the `criteria` snapshot (JSON).
2. Enabled feeds are fetched concurrently (one task per source, 120 s timeout,
   retries per the source context). A failing source is reported; the others
   continue.
3. **Search terms sent to the feeds** — quick search: the saved keywords;
   profile: titles, alternative titles, include keywords, exact phrases (in that
   order). Remotive and Jobicy search server-side, one request per term, when
   there are at most 3 terms (0.5 s apart). With more terms, or for Remote OK,
   each feed is fetched once and filtered locally.
4. Postings are validated by the source adapters, filtered (§4), de-duplicated
   (§5) and upserted into `jobs`.
5. Profile runs link every saved/matched job in `job_search_profile_matches`
   with the matched terms.
6. New or changed jobs get `analysis_status = pending` when `auto_analyze` is
   on, and the Ollama analysis worker starts (see §8).

## 4. Filtering

Applied in this order; the first failing rule rejects the posting (counted as
`skipped` in the run).

| Rule | Quick search | Profile |
|---|---|---|
| Excluded company (substring of company) | ✓ | ✓ |
| Excluded keyword (whole word in title) | ✓ | ✓ |
| Older than `max_age_days` (when the posting date is known) | ✓ | ✓ |
| Work mode (unknown passes) | ✓ | ✓ |
| Location: passes when no locations are set, the job has no location, the job location is "Remote" or mentions worldwide/anywhere/global, or it matches a preferred location (Indian city aliases; "India" matches India or any known Indian city — `jobs/locations.rs`) | ✓ | ✓ |
| Keywords (title, tags, or description when the source has no tags), skipped when the feed already searched server-side | ✓ | — |
| Titles / keywords / exact phrases (at least one must match) | — | ✓ |
| Employment type (unknown passes) | — | ✓ |
| Experience: years required by the job (read from the description with the JD analyzer's rules; jobs stating none pass) must be within `[min, max]`. `profile` mode: max = dated career years + 1, no min; no dated history → no filter. | — | ✓ |
| Salary: job maximum (or minimum) below `salary_min`, same currency only | — | ✓ |
| `max_results_per_source` reached | ✓ | ✓ |

Location note: the free feeds are remote-job feeds. "Remote"/"Worldwide" jobs
always pass the location filter, so a location of "India" does not exclude
worldwide-remote jobs. Coverage of India-based on-site jobs from these sources
is limited. For India-based jobs, import the careers boards of companies you
target (Source Management → "Import a company careers board").

## 5. Normalization and deduplication

Adapters normalize each posting into the canonical job fields (`JobInput`):
company, title, location, work arrangement, employment type, salary text and
min/max/currency when provided, description (HTML converted to text), job URL,
posted date, plus `apply_url`, `source_metadata` (external id, source name,
tags, department, warnings) and a `content_hash` (FNV-1a of normalized
fields). Values a source does not provide stay empty; nothing is inferred
except the work arrangement from location text where documented per source.

Deduplication, in order:

1. Same `(source, source_job_id)` → existing job. Unchanged `content_hash` →
   `unchanged` (only `last_seen_at` is updated). Changed → `updated` (source
   fields refreshed, user status/notes kept, `source_updated` event, analysis
   re-queued).
2. Same company + title (`fingerprint`) already taken from another feed in this
   run → `duplicate`.
3. Same normalized URL, or same fingerprint saved from another source →
   `duplicate` (the existing job is kept; for profile runs it is linked to the
   profile).

User status, notes and decision notes are never overwritten by a search.
Cross-source linking (`job_source_links`), reposts and freshness are described
in [job-intelligence.md](../ai/job-intelligence.md).

## 6. Run history

`job_search_runs` keeps per-run counts (`discovered`, `matched`, `inserted`,
`updated`, `unchanged`, `duplicates`, `skipped`, `rejected`, `failed`,
`queued_for_analysis`, `analyzed`, `analysis_failed`) and per-source results
(status, error, error kind, requests, counts, warnings, duration). Profile runs
add `profile_id`, `profile_name`, `criteria`. Deleting a profile keeps its runs
(`profile_id` becomes `NULL`, the name snapshot remains) and removes its job
links; jobs are never deleted.

The profile card shows the last run status and time and the number of matched
jobs; **History** lists that profile's runs; **Show jobs** filters the inbox to
jobs the profile found.

## 7. Scheduling

`profiles::spawn_scheduler` starts with the backend (`main.rs`). It waits 30 s
after startup, then checks every 60 s for one profile with `enabled`,
`schedule_enabled` and `next_run_at <= now`, runs it (`trigger = scheduled`)
and sets `next_run_at = now + interval`. Profiles run one at a time; if another
search is running, the due profile is retried on the next tick.

- Schedules run **only while the backend process is running**. Nothing runs
  while the computer is off or the backend is stopped.
- A run missed while the backend was stopped runs **once** after it starts
  (missed slots are not replayed).
- Turning a schedule on sets the first run one interval later. Changing the
  interval reschedules; saving with an unchanged schedule keeps `next_run_at`.
- Duplicated profiles are created with the schedule off.
- If a scheduled run cannot start (e.g. no enabled sources), it is retried one
  interval later and a warning is logged.

## 8. AI analysis after a search

Unchanged from the discovery MVP. New/changed jobs are queued (`pending`). The
analysis worker (one at a time) checks Ollama, loads the career profile and
analyzes pending jobs newest first, up to `OLLAMA_MAX_ANALYSES_PER_RUN`
(default 40). Unchanged inputs (job text, profile, prompt version, model —
`job_analyses.input_hash`) are not re-analyzed. If Ollama is not configured,
offline, or the model is missing, or the profile is empty, jobs stay `pending`
with the reason in `jobs.analysis_error`; the search still succeeds.
Non-transient failures retry once on the next search, then become `failed`.
The model must cite real career record ids for every matching skill
(`jobs/matching.rs` drops uncited matches); the score is computed
deterministically: skills 45 %, experience 25 %, role relevance 20 %,
location 10 %.

The AI preference note sent to Ollama uses the quick-search preferences; it is
not yet profile-specific (planned with Milestone 2).

## 9. Sources

| Source | Used by | Endpoint | Search |
|---|---|---|---|
| Remotive | searches | `https://remotive.com/api/remote-jobs?limit&search` | server-side, 1 term per request |
| Jobicy | searches | `https://jobicy.com/api/v2/remote-jobs?count&tag` | server-side (`tag`), 1 term per request |
| Remote OK | searches | `https://remoteok.com/api` | local filter |
| Greenhouse | preview, board import | `boards-api.greenhouse.io/v1/boards/{board}/jobs?content=true` | — |
| Lever | preview, board import | `api.lever.co/v0/postings/{company}?mode=json&skip&limit` | — |
| Ashby | preview, board import | `api.ashbyhq.com/posting-api/job-board/{org}?includeCompensation=true` | — |
| Recruitee | preview, board import | `{company}.recruitee.com/api/offers/` | — |
| Workable | preview, board import | `www.workable.com/api/accounts/{subdomain}?details=true` | — |

Sources disabled in Source Management are skipped by searches, previews and
imports. Every fetch records its outcome in `job_source_settings` (last
success, record count, last error). Evaluated but not integrated sites:
[indian-sources.md](indian-sources.md).

Limitations:

- Feed field mappings and the attribution notes in the adapters were written
  from the earlier implementation and **have not been re-verified against live
  documentation**. Test fixtures in `backend/tests/fixtures/` are hand-written.
  A format change shows up as a failed source (`invalid_response`) or rejected
  records in the run.
- Only public, unauthenticated endpoints are used. 401/403 → `access_denied`
  and is never bypassed; 429 → `rate_limited`, retried honouring `Retry-After`;
  5xx/network errors are retried with exponential backoff (3 retries, 1 s
  base, 30 s cap). Response bodies above 25 MB are refused. No CAPTCHA,
  login or anti-bot circumvention is performed.
- The three feeds list remote jobs; India-specific and on-site coverage is
  limited. Indian job sites were evaluated and have no permitted access
  ([indian-sources.md](indian-sources.md)).

### Source adapter contract

See [source-adapters.md](source-adapters.md).

## 10. API

All under `/api/v1`. Errors use `{ "error": "<CODE>", "message": "<text>" }`
(`400 BAD_REQUEST`, `404 NOT_FOUND`, `409 CONFLICT`, `502 UPSTREAM_ERROR`,
`500 INTERNAL_SERVER_ERROR`).

### Quick search (unchanged contracts)

| Method & path | Purpose |
|---|---|
| `POST /jobs/search` | Body (optional) `{ "keywords": [...], "wait_seconds": 60 }`. `keywords` replaces the saved keywords. Waits up to `wait_seconds` (default 60, max 120, `0` = return now). `200` finished, `202` still running (also when another search was already running, with `notice`). |
| `GET /jobs/search/runs?limit=20&profile_id=` | Recent runs, newest first. `profile_id` (new, optional) limits to one profile. |
| `GET /jobs/search/runs/latest` | Latest run (`404` when none). |
| `GET /jobs/search/runs/{id}` | One run. |
| `GET /jobs/search/preferences`, `PUT /jobs/search/preferences` | Quick-search preferences (partial update). |
| `GET /ai/status` | Ollama reachability, configured model, installed models. |

`SearchRunView` (run responses) gained two fields: `profile_id` and
`profile_name` (`null` for quick searches).

### Search profiles (Milestone 1)

| Method & path | Purpose |
|---|---|
| `GET /jobs/search/profiles` | All profiles, by name. |
| `POST /jobs/search/profiles` | Create → `201`. `409` when the name exists. |
| `GET /jobs/search/profiles/career-defaults` | `{ has_profile, total_years, recent_titles, skills: [{name, category}], location }`. |
| `GET /jobs/search/profiles/{id}` | One profile. |
| `PUT /jobs/search/profiles/{id}` | **Full replacement** of the editable fields (send the whole profile; omitted fields take defaults). |
| `DELETE /jobs/search/profiles/{id}` | `204`. Runs kept, job links removed, jobs kept. |
| `POST /jobs/search/profiles/{id}/duplicate` | Copy named "… (copy)", schedule off → `201`. |
| `POST /jobs/search/profiles/{id}/run` | Run now. Body (optional) `{ "wait_seconds": 60 }`. Same response contract as `POST /jobs/search`. |

Profile response (`SearchProfile`): all editable fields plus `id`,
`skills[].in_career_profile`, `next_run_at`, `last_run_at`, `last_run_id`,
`last_run_status`, `matched_jobs`, `created_at`, `updated_at`.

Create / update body (all fields; defaults shown):

```json
{
  "name": "Backend Engineer – India", "description": null, "enabled": true,
  "job_titles": ["Backend Engineer"], "title_synonyms": [], "include_keywords": ["rust"],
  "exact_phrases": [], "exclude_keywords": [],
  "skills": [{ "name": "Rust", "category": "Languages", "classification": "demonstrated" }],
  "domain_tags": [], "locations": [], "work_modes": [], "employment_types": [],
  "experience_mode": "any", "min_experience_years": null, "max_experience_years": null,
  "salary_min": null, "salary_currency": null,
  "preferred_companies": [], "excluded_companies": [],
  "enabled_sources": ["remotive", "jobicy", "remoteok"],
  "max_results_per_source": 50, "max_age_days": 30, "auto_analyze": true,
  "schedule_enabled": false, "schedule_interval_hours": 12
}
```

### Jobs list filter

`GET /jobs?search_profile_id={id}` (new, optional) returns only jobs linked to
that profile. Other parameters (`status`, `search`, `limit`, `offset`) are
unchanged.

### Sources

- `GET /sources` — board adapters with capabilities.
- `GET /sources/catalog` — every known source (integrated, partner-only,
  manual link) with filters, limitations and sync health.
- `PUT /sources/{id}/settings` — `{ "enabled": false }` (integrated sources
  only).
- `POST /sources/preview` — `{ "source": "lever", "board": "acme", "limit": 50 }`
  fetches a board and returns normalized postings without saving.
- `POST /jobs/import` — imports a Greenhouse/Lever/Ashby/Recruitee/Workable
  board into `jobs` (`{source, board, keywords, location}`).

## 11. Database

| Table | Purpose |
|---|---|
| `jobs` | Canonical jobs (single source of truth for all modules). |
| `job_events` | Job activity (created, source_updated, status changes…). |
| `job_analyses` | One current fit analysis per job. |
| `job_search_preferences` | Single-row quick-search preferences. |
| `job_search_runs` | Search runs; `profile_id`, `profile_name`, `criteria` added in `202612090001`. |
| `job_search_profiles` | Search profiles (`202612090001`). |
| `job_search_profile_matches` | Job ↔ profile links with matched terms, first/last run (`202612090001`). |

## 12. Configuration

Environment variables used by discovery (see `backend/.env.example`):
`DATABASE_URL`, `OLLAMA_MODEL` (empty = AI analysis disabled, jobs stay
pending), `OLLAMA_BASE_URL` (default `http://localhost:11434`),
`OLLAMA_TIMEOUT_SECONDS` (default 300, 10–3600), `OLLAMA_NUM_CTX` (default 8192),
`OLLAMA_MAX_ANALYSES_PER_RUN` (default 40). Search profiles and the scheduler
need no additional configuration.
