# System Architecture

Personal Job Search OS is a local-first **modular monolith**: one Rust/Axum
backend process, one React/TypeScript single-page frontend, one local
PostgreSQL database, and an optional local Ollama server. Nothing is sent to
third-party services except requests to public job feeds/company boards and
user-supplied job URLs. AI runs only on the local Ollama.

This document describes what is implemented. Planned modules are marked
**(planned)**.

## 1. Overview

```mermaid
flowchart LR
    UI[React SPA<br/>Vite dev server :5173] -->|/api proxy| API[Axum backend :3000]
    API --> DB[(PostgreSQL)]
    API -->|optional| OLL[Ollama :11434]
    API -->|public HTTP| FEEDS[Remotive · Jobicy · Remote OK<br/>Greenhouse · Lever · Ashby · Recruitee · Workable]
    SCHED[In-process scheduler<br/>Tokio task] --> API
```

- The frontend calls `/api/v1/...`; Vite proxies `/api` to
  `http://127.0.0.1:3000` in development.
- Background work (searches, AI analysis worker, resume generation, profile
  scheduler) runs as Tokio tasks inside the backend process. There is no queue
  service, cache or external scheduler. Work stops when the process stops; on
  startup, runs/generations left `running` are marked failed/pending.

## 2. Backend modules (`backend/src`)

| Module | Responsibility |
|---|---|
| `main.rs` | Load `.env`, connect DB, run migrations, recover interrupted work, start the search-profile scheduler, serve HTTP. |
| `lib.rs` | Router: all `/api/v1` routes. |
| `config`, `state`, `errors`, `infrastructure` | Environment config, shared state (`PgPool`), `AppError` → JSON error responses, DB pool and migrations. |
| `profile` | User profile model (`user_profiles`). |
| `api/` | HTTP handlers: `health`, `profile`, `career` (experiences, projects, skills, education, certifications, evidence), `jobs`, `sources`, `search` (search, runs, preferences, **search profiles**, AI status), `resume`. |
| `jobs/` | Job collection and intelligence: canonical `Job` model, `sources` (adapters + HTTP), `search` (engine, filters, upsert, analysis worker), `profiles` (search profiles, criteria, scheduler), `analysis` (rules JD analyzer), `fit` (candidate data, rules fit), `ollama` (client, status, match prompt), `matching` (validation + deterministic scoring), `skills` (skill dictionary), `text`, `extract` (URL extraction), `catalog` (source catalog + settings/sync health), `locations` (Indian city aliases), `freshness`, `dedup`, `intelligence`, `jd_extract`, `worker` (Milestone 2 — see `docs/job-intelligence.md`). |
| `resume/` | Resume Studio: profile view, JD analysis, career story, generation, validation, versions, export, import (see `docs/resume-studio.md`). |
| applications **(planned)** | Application records, status, timeline, follow-ups. |
| interviews **(planned)** | Rounds, question generation, Resume Defense, mock interviews. |
| analytics **(planned)** | Dashboard metrics, skill demand. |

Dependencies point one way where possible: `api` → domain modules →
`infrastructure`. `resume` reuses `jobs` (Job model, rules analyzer, Ollama
client, skills dictionary); `jobs` does not depend on `resume`.

## 3. Frontend (`frontend/src`)

Single page with anchor navigation (no router library):

| Section (anchor) | Component | Notes |
|---|---|---|
| My Profile (`#profile`) | `App.tsx`, `CareerData.tsx` | Profile and career records. |
| Job Inbox (`#jobs`) | `Jobs.tsx` | List, filters (status, search, **found by search profile**), job workspace, inbox views (freshness/fit), fit analysis, "Open in Resume Studio". |
| Search Profiles (`#search-profiles`) | `SearchProfiles.tsx` (inside the inbox) | Profile list, form, run now, history, show jobs. |
| Quick search | `JobSearchPanel.tsx` (inside the inbox) | Saved-preferences search and AI status. |
| Job workspace | `JobWorkspace.tsx` (opened from the inbox) | Overview, description, JD analysis, job fit, sources, activity; Resume/Application/Interview tabs reserved. |
| Sources (`#sources`) | `SourceManagement.tsx` | Source catalog, enable/disable, sync health, company-board import. |
| Shell / PWA | `App.tsx`, `pwa.ts`, `public/sw.js`, `public/manifest.webmanifest` | Sidebar (desktop), menu + bottom bar (phones), offline banner — see `docs/mobile-pwa.md`. |
| Resume Studio (`#resume`) | `ResumeStudio.tsx` | Versions, editor, preview/export, compare, coverage, story, import. |
| Dashboard, Applications, Interview Preparation | — | Shown in the navigation as **planned** (not clickable). |

API clients: `api/client.ts` (profile), `api/career.ts`, `api/jobs.ts` (jobs,
search, profiles), `api/resume.ts`. Styles are per component
(`Jobs.css`, `SearchProfiles.css`, `ResumeStudio.css`, `CareerData.css`) with
globals in `App.css`/`index.css`.

## 4. Database

Schema is defined only by SQL migrations in `backend/migrations/` (applied at
startup by `sqlx::migrate!`). Applied migrations are never edited.

```mermaid
erDiagram
    user_profiles ||--o{ work_experiences : has
    user_profiles ||--o{ projects : has
    user_profiles ||--o{ skills : has
    user_profiles ||--o{ education : has
    user_profiles ||--o{ certifications : has
    user_profiles ||--o{ career_evidence : has
    jobs ||--o| job_analyses : "current analysis"
    jobs ||--o{ job_events : history
    job_search_runs }o--o| job_search_profiles : "run for"
    job_search_profiles ||--o{ job_search_profile_matches : found
    jobs ||--o{ job_search_profile_matches : "found by"
    jobs ||--o{ resume_versions : "tailored for"
    resume_imports ||--o{ resume_versions : "source import"
    resume_versions ||--o{ resume_versions : "parent version"
```

| Migration | Adds |
|---|---|
| `202612050001`–`202612050003` | `user_profiles` (single profile), career tables |
| `202612060001` | `jobs`, `job_analyses`, `job_events` |
| `202612070001`, `202612070002` | Discovery: job source/analysis columns, `job_search_preferences`, `job_search_runs` |
| `202612080001`, `202612080002` | `resume_imports`, `resume_versions`, resume constraints |
| `202612090001` | `job_search_profiles`, `job_search_profile_matches`, profile columns on `job_search_runs` |
| `202612100001` | Analysis lifecycle, freshness/repost columns on `jobs`, `job_source_links` |
| `202612110001` | `job_source_settings` (source enable/disable, sync health) |

Rules: the `jobs` table is the single canonical job record for every module;
career tables are the single source of truth for career facts; new modules
reference them by foreign key instead of copying them.

## 5. Main flows

### Job discovery
See `docs/job-discovery.md`. Quick search or a search profile → concurrent
feed fetch → validation → filters (preferences + profile criteria) → dedupe →
upsert into `jobs` → profile links → queued Ollama fit analysis.

### Job fit analysis
`POST /jobs/{id}/analyze` or the background worker: candidate data + job →
Ollama (structured JSON) → evidence validation (only real record ids) →
deterministic score → `job_analyses`. Rules-only fallback when Ollama is not
configured.

### Resume generation
See `docs/resume-studio.md`. Job + career profile → JD analysis → career story →
record-based content → AI wording → deterministic validation → draft →
edit/confirm/regenerate → approve (immutable) → export.

### Application lifecycle **(planned, Milestones 3–4)**
A job becomes an application only when the user prepares one: application
record linked to the job and the exact approved resume version, timeline
events, manual "submitted" confirmation. No automatic submission.

### Interview lifecycle **(planned, Milestone 5)**
Interview rounds per application; preparation from the JD, analysis and the
submitted resume version.

## 6. AI integration

- **Ollama** (`jobs/ollama.rs`) is the AI provider. Enabled only when
  `OLLAMA_MODEL` is set. Requests use `/api/chat` with a JSON schema
  (`format`), temperature 0, timeout `OLLAMA_TIMEOUT_SECONDS`.
- Everything has a deterministic fallback: rules JD analysis and fit, resume
  assembled from records, searches without analysis (jobs stay `pending`).
- Model output is never trusted: JSON is parsed, record ids are checked against
  real records, scores are computed in code, resume statements are validated.
- No external AI provider: the former Anthropic fallback was removed in
  Milestone 2 (`ANTHROPIC_*` variables are no longer read).

## 7. Security boundaries

- The backend binds to `127.0.0.1` by default and has no authentication: it is
  a single-user local application and must not be exposed to a network.
- All SQL uses bound parameters. Dynamic SQL in resume import uses fixed table
  and column lists.
- Request size: axum default 2 MB; resume import route 12 MB; resume edits,
  imports and search profiles have field/length limits.
- Job descriptions, imported resumes and feed data are untrusted: delimited in
  prompts, outputs validated, rendered as text by React. Files are never
  written to disk (DOCX import is parsed in memory with size caps; export file
  names are sanitized).
- External job sources: public endpoints only; access-denied and rate limits
  are honoured, never bypassed.
- No external action (applying, emailing) is performed by the application.

## 8. Local-first execution

Everything runs on the user's computer: PostgreSQL, the backend, the Vite dev
server and Ollama. Scheduled searches run only while the backend is running;
nothing happens while the computer is off. Data stays in the local database.
