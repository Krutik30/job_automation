# Features Documentation

Status values match [FEATURE_TRACKER.md](../engineering/FEATURE_TRACKER.md). "Verified" here
means *verified by reading code and tests*; nothing was executed in this
documentation pass (no Rust toolchain was available).

---

## 1. My Profile

- **Purpose:** the single user's identity and contact details; prerequisite
  for every career record.
- **Workflow:** open the app → My Profile form → Save (POST first time, PUT
  after).
- **Business logic:** exactly one profile (DB singleton index). `full_name`
  required; loose email check; blanks stored as null.
- **Files:** `frontend/src/App.tsx`, `frontend/src/api/client.ts`,
  `backend/src/api/profile.rs`, `backend/src/profile/mod.rs`.
- **API:** `GET/POST/PUT /profile`. **DB:** `user_profiles`.
- **Status:** Completed.

## 2. Career data (experience, projects, skills, education, certifications, evidence)

- **Purpose:** the single source of truth for career facts used by fit
  scoring and resume generation.
- **Workflow:** collapsible section per type → Add / Edit / Delete (confirm).
  Achievements one per line; technologies comma-separated.
- **Business logic:** generic CRUD (`resource_handlers!`) with field
  whitelist and required fields; DB checks for date order and enums.
- **Files:** `frontend/src/components/CareerData.tsx`,
  `frontend/src/api/career.ts`, `backend/src/api/career.rs`.
- **API:** `/{experiences|projects|skills|education|certifications|evidence}`.
- **DB:** six career tables.
- **Status:** Completed. Gaps: type/length errors return 500; evidence
  `storage_key` has no file storage behind it.

## 3. Job Inbox (manual jobs, extraction, review)

- **Purpose:** one inbox for every job, whatever its source.
- **Workflow:** paste URL → Extract → review the form → Save; or add
  manually. Filter by text/status/search profile; open the drawer; change
  status (`new → … → shortlisted/rejected/applied`); notes; delete.
- **Business logic:** `JobInput::clean` validation; duplicate check by
  normalized URL, else fingerprint; every change writes a `job_events` row.
- **Files:** `frontend/src/components/Jobs.tsx`, `frontend/src/api/jobs.ts`,
  `backend/src/api/jobs.rs`, `backend/src/jobs/mod.rs`,
  `backend/src/jobs/extract.rs`.
- **API:** `/jobs`, `/jobs/{id}`, `/jobs/extract`.
- **DB:** `jobs`, `job_events`.
- **Status:** Partially completed — URL extraction was fixed on 2026-12-09, but
  **status changes from the inbox are expected to fail**: the UI sends only
  `{status}` while `PUT /jobs/{id}` requires company/title (H6).
  The inbox loads at most 300 jobs and filters client-side.

## 4. Job Intelligence (Milestone 2)

### 4.1 Queued fit analysis
- **Purpose:** explainable Job Fit Score for each job.
- **Workflow:** "Analyze fit" in the drawer, or automatic after a search
  (`auto_analyze`).
- **Logic:**
  1. `POST /jobs/{id}/analyze` sets `pending` (trigger `manual`) and
     returns 202.
  2. A single global worker claims jobs (manual/recovery first; search jobs
     capped by `OLLAMA_MAX_ANALYSES_PER_RUN`).
  3. Rules JD analysis → optional Ollama JD extraction (claims verified
     against the posting text) → deterministic fit (`fit.rs`, weights:
     required skills 35, preferred 10, experience 15, title 10,
     responsibilities 15, domain 10, seniority 5; unassessable components
     dropped and re-normalised).
  4. Labels: ≥75 strong_fit, 55–74 good_fit, 35–54 stretch, else weak_fit;
     `insufficient_profile` without profile data. Confidence by assessed
     weight (≥70 high, 40–69 medium).
  5. Watchdog every 30 s; startup recovery re-queues or fails after 3
     attempts.
- **Files:** `jobs/{worker,intelligence,jd_extract,analysis,fit,skills,ollama}.rs`,
  `api/jobs.rs`.
- **API:** `/jobs/{id}/analyze`, `/jobs/{id}/analysis`,
  `/jobs/{id}/analysis/status`, `/jobs/analysis/retry-failed`.
- **DB:** `jobs.analysis_*`, `job_analyses`.
- **Status:** Completed. The drawer polls the analysis status (queue
  position, elapsed time) and loads the result when done (fixed
  2026-12-09). No UI yet for retry-failed.

### 4.2 Freshness and lifecycle
- **Purpose:** show whether a posting is still live.
- **Logic:** state derived in SQL (`freshness.rs`): `new`, `active`,
  `possibly_expired`, `expired`, `reposted`, `closed`, from `first_seen_at`,
  `last_verified_at`, `missed_checks` (full company-board fetches only),
  `posted_at`, `reposted_at`, `source_closed_at` and manual
  `lifecycle_override`. Aggregator feeds never increment `missed_checks`.
- **API:** `GET /jobs?view=…`, `PUT /jobs/{id}/lifecycle`.
- **Status:** Backend completed (`closed` only via manual override — no
  adapter reports closure). **No UI.**

### 4.3 Deduplication and source links
- **Logic (`search::upsert_posting`, `dedup.rs`):**
  - Same source and source id → refresh; repost if the posted date moved
    ≥7 days.
  - Already linked → duplicate.
  - Same normalized URL, or same fingerprint + compatible location + both
    descriptions ≥300 chars + bigram Jaccard ≥0.85 → link to the existing job.
  - Same source, new id → new job with `repost_of`.
- **DB:** `job_source_links`, `jobs.repost_*`.
- **Status:** Completed (backend). Visible only through
  `/jobs/{id}/workspace` (no UI).

### 4.4 Job Opportunity Workspace
- `GET /jobs/{id}/workspace` aggregates job, freshness, analysis status,
  analysis, sources, profile matches, related jobs and events.
- **Status:** API completed; **no UI** (client wrapper exists but is unused).

## 5. Discovery — quick search

- **Purpose:** one-click search of free remote-job feeds.
- **Workflow:** Job Inbox → Quick search → keywords → Search Now; progress
  and per-source counts; AI badge.
- **Logic:**
  1. Saved preferences (single row).
  2. One run at a time (unique index).
  3. Concurrent fetch (Remotive, Jobicy, Remote OK; ≤3 keywords → one
     request per keyword for Remotive/Jobicy).
  4. Filter, dedupe, upsert, then queue analysis.
  5. The request waits up to `wait_seconds` (default 60), else returns 202.
- **Files:** `JobSearchPanel.tsx`, `jobs/search.rs`, `jobs/sources*.rs`,
  `api/search.rs`.
- **API:** `/jobs/search`, `/jobs/search/runs*`, `/jobs/search/preferences`,
  `/ai/status`.
- **DB:** `job_search_preferences`, `job_search_runs`, `jobs`.
- **Status:** Completed. Preferences can only be changed through the API
  (the UI only sends keywords). `job_search_preferences.boards` is unused.

## 6. Discovery — search profiles (Milestone 1)

- **Purpose:** several named, schedulable searches with rich criteria.
- **Workflow:** Search Profiles → New/Edit (titles, synonyms, keywords,
  phrases, exclusions, classified skills, domains, locations, work modes,
  employment types, experience, salary, companies, sources, freshness,
  limits, schedule) → Run now / History / Show jobs / Duplicate /
  Enable-Disable / Delete.
- **Logic:** profile → `SearchPreferences` + `ProfileCriteria` on the same
  engine; matches stored in `job_search_profile_matches` with matched
  terms. The scheduler (starts 30 s after boot, ticks every 60 s) runs one
  due profile at a time and only while the backend runs.
- **Files:** `SearchProfiles.tsx`, `jobs/profiles.rs`, `jobs/search.rs`,
  `api/search.rs`.
- **API:** `/jobs/search/profiles*`.
- **DB:** `job_search_profiles`, `job_search_profile_matches`,
  `job_search_runs.profile_*`.
- **Status:** Completed (code + 2 DB integration tests). Not run in this
  environment.

## 7. Company board preview and import (Greenhouse, Lever, Ashby)

- **Logic:** adapters with retries, pagination and body caps; import upserts
  postings and records a full-board check (`missed_checks`).
- **API:** `/sources`, `/sources/preview`, `/jobs/import`.
- **Status:** Backend completed with adapter tests; **no UI**. Known issue:
  a Lever board truncated at 50 pages is still treated as a complete listing.

## 8. Resume Studio

- **Purpose:** a truthful, job-specific resume built only from career
  evidence.
- **Workflow:**
  1. Pick a job (or "Open in Resume Studio" from the drawer).
  2. Optional JD analysis preview → Generate (polls).
  3. Editor: accept/reject/edit statements, confirm statements needing
     confirmation (saved as evidence notes), regenerate a section.
  4. Coverage and questions; career story; compare with the original or
     another version.
  5. Save → Approve (read-only, supersedes the earlier approved version) →
     export DOCX/PDF.
  6. Duplicate to continue editing.
- **Logic:** see [SYSTEM_ARCHITECTURE.md §5.4](../architecture/SYSTEM_ARCHITECTURE.md).
  - **Unsupported:** no valid evidence record, numbers not in the evidence,
    years above dated history, technology absent from the profile.
  - **Needs confirmation:** technology not in the cited records, scope/
    leadership verbs, or the model flags new information.
  - Unsupported claims are excluded from export and block approval.
- **Files:** `ResumeStudio.tsx`, `api/resume.ts`, `backend/src/resume/*`,
  `backend/src/api/resume.rs`.
- **DB:** `resume_versions`, `career_evidence`.
- **Status:** Partially completed. Works end to end in code with tests, but:
  - The per-claim `decision` (accept/reject) is stored and never read.
  - A client can move or re-cite verified statements across entries
    (validation trusts client evidence ids).
  - Export is allowed for drafts.
  - Edits can be lost to concurrent regenerate/save.
  - Confirming a claim flips `profile_changed`.

  See [CODEBASE_HEALTH_REPORT.md](../engineering/CODEBASE_HEALTH_REPORT.md).

## 9. Resume import and profile onboarding

- **Workflow:** Career Profile (opens automatically for an empty profile) or
  Resume Studio → upload PDF/DOCX/TXT or paste text → *Extract with AI* or
  *Basic extraction (no AI)* → review records grouped by category (approve,
  edit, reject, replace a duplicate with confirmation) → *Save approved*.
- **Logic:** type detected from the content; 8 MB / 50–200k characters; AI
  through the gateway route `resume_import` (local Ollama or a consented
  online provider) with a rules fallback; every proposal carries review
  notes for anything not found verbatim, its source lines and duplicate
  detection; apply is one transaction with values clipped to column limits;
  each write is traced in `resume_import_records`. Originals can be
  downloaded or deleted. Details: [resume-studio.md §11](../backend/resume-studio.md),
  [FILE_STORAGE.md](../architecture/FILE_STORAGE.md), user guide chapter 2.
- **API:** `/resume/imports*`. **DB:** `resume_imports`,
  `resume_import_records`, career tables.
- **Status:** Implemented (December 2026 refinement); not yet runtime-verified.

## 9a. Career Library (Phase 1)

- **Workflow:** Career Profile → Career Library: expand employment/projects
  into contributions, manage Career Tracks and tags, link evidence, write or
  AI-draft presentation variants and approve them.
- **Design:** [CAREER_LIBRARY.md](../architecture/CAREER_LIBRARY.md).
- **Status:** Implemented; not yet runtime-verified. Stabilised in Phase 2
  (rewording keeps a contribution; ownership checked in the database).

## 9b. Career Intelligence & Dynamic Resume Composition (Phase 2)

- **Resume Blueprints** (Career Profile): reusable defaults — track, section
  order, length and limits, preferred/excluded records and tags, preferred
  wording angle, AI rewording on/off; create, edit, duplicate, archive,
  default.
- **Career selection** (Resume Studio → *1. Career selection*): job
  requirements with strong / weak / missing support, recommended employment
  lines, projects, skills, education and certifications with reasons;
  include/exclude, reorder, choose approved wordings, sections and limits;
  re-analyse (user choices kept), restore recommendations. One saved
  selection per job.
- **Composition**: *2. Generate tailored resume* uses only the saved
  selection; versions keep an immutable snapshot of it and show Resume
  Readiness (separate from Job Fit).
- **Design:** [CAREER_INTELLIGENCE.md](../architecture/CAREER_INTELLIGENCE.md).
- **Status:** Implemented; not yet compiled, migrated or runtime-verified.

## 10. AI status

- `GET /ai/status` — configured model, reachability, available models. Shown
  as a badge in Quick search. **Completed.**

## 11. Planned (not implemented)

Applications (Prepare Application, tracking, timeline, follow-ups),
Interview Studio, Dashboard / Career Intelligence, Gmail integration,
browser extension. Sidebar shows Dashboard, Applications and Interview
Preparation as non-clickable placeholders. Source:
[roadmap.md](../engineering/roadmap.md), `App.tsx`.
