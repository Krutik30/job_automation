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
| `config`, `state`, `errors`, `infrastructure` | Environment config, shared state (`PgPool`), `AppError` → JSON error responses, DB pool and migrations. `config::settings` holds runtime settings (UI override → env → default, validated). `infrastructure::http` holds the session/CSRF/role middleware, CORS with credentials, and rate limiting. |
| `auth` | Milestone 5.1: users (Argon2id), sessions (hashed cookie tokens, sliding plus absolute expiry), CSRF tokens, password change/reset, one-time setup, per-user settings, `CurrentUser` / `AdminUser` extractors. |
| `api/auth`, `api/admin`, `api/config` | Login/logout/sessions/account; admin user management (accounts only); Operations → Configuration. |
| `profile` | User profile model (`user_profiles`). |
| `api/` | HTTP handlers: `health`, `profile`, `career` (experiences, projects, skills, education, certifications, evidence), `jobs`, `sources`, `search` (search, runs, preferences, **search profiles**, AI status), `resume`. |
| `jobs/` | Job collection and intelligence: canonical `Job` model, `sources` (adapters + HTTP), `search` (engine, filters, upsert, analysis worker), `profiles` (search profiles, criteria, scheduler), `analysis` (rules JD analyzer), `fit` (candidate data, rules fit), `ollama` (client, status, match prompt), `matching` (validation + deterministic scoring), `skills` (skill dictionary), `text`, `extract` (URL extraction), `catalog` (source catalog + settings/sync health), `locations` (Indian city aliases), `freshness`, `dedup`, `intelligence`, `jd_extract`, `worker` (Milestone 2 — see `docs/ai/job-intelligence.md`), `discovery` (twice-daily cycles, Milestone 3 — see `docs/discovery/automated-discovery.md`). |
| `jobs/web/` | Internet discovery layers feeding the same search pipeline: `provider` (Brave / SearXNG, query generation, quotas), `registry` (shared company ATS board and career-site registry, URL classification, restricted hosts), `robots` (RFC 9309, pacing), `crawl` (JSON-LD / page extraction, links, sitemaps, feeds). `jobs/netguard.rs` guards every fetch of a discovered URL. See [SOURCE_COVERAGE.md](../discovery/SOURCE_COVERAGE.md). |
| `resume/` | Resume Studio: profile view, JD analysis, career story, generation, validation, versions, export, import (see `docs/backend/resume-studio.md`). |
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
| Shell / PWA | `App.tsx`, `pwa.ts`, `public/sw.js`, `public/manifest.webmanifest` | Sidebar (desktop), menu + bottom bar (phones), offline banner — see `docs/frontend/mobile-pwa.md`. |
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
| `202612120001` | `discovery_cycles`, `jobs.expires_at` (Milestone 3) |
| `202612130001` | `applications` (Milestone 4 — see `docs/backend/application-pipeline.md`) |
| `202612140001` | `ai_workers`, `ai_tasks`, `ai_settings` (Milestone 5 — see `docs/ai/distributed-ai.md`) |
| `202612150001` | `system_meta` (database id), strict `local_only` / `cloud_only` policies — see `docs/deployment/environments.md` |

Rules: the `jobs` table is the single canonical job record for every module;
career tables are the single source of truth for career facts; new modules
reference them by foreign key instead of copying them.

## 5. Main flows

### Job discovery
See `docs/discovery/job-discovery.md`. Quick search or a search profile → concurrent
feed fetch → validation → filters (preferences + profile criteria) → dedupe →
upsert into `jobs` → profile links → queued Ollama fit analysis.

### Job fit analysis
`POST /jobs/{id}/analyze` or the background worker: candidate data + job →
Ollama (structured JSON) → evidence validation (only real record ids) →
deterministic score → `job_analyses`. Rules-only fallback when Ollama is not
configured.

### Resume generation
See `docs/backend/resume-studio.md`. Job + career profile → JD analysis → career story →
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

## 7. Security boundaries and multi-user model (Milestone 5.1)

### Identity

- **People:** per-user accounts on each backend. Login creates a random
  256-bit session token sent as the `jsos_session` cookie (HttpOnly,
  SameSite=Lax by default, Secure in production). Only its SHA-256 is
  stored in `user_sessions`. Sessions have a sliding idle expiry and an
  absolute expiry. They are revoked by logout, logout-everywhere, a password
  change (other sessions), a password reset (all sessions), or when an admin
  disables the account or revokes its sessions.
- **CSRF:** every session has a synchronizer token. It is returned by login
  and `GET /auth/me`, kept in frontend memory only, and required as
  `X-CSRF-Token` on POST/PUT/PATCH/DELETE.
- **Passwords:** Argon2id, at least 12 characters, never logged or returned.
  Login answers the same way for an unknown email, a wrong password and a
  disabled account, and verifies against a dummy hash so timing is equal.
  Attempts are rate limited per client and per account.
- **Bootstrap:** there is no default account and no public sign-up.
  `POST /auth/setup` needs `SETUP_TOKEN` and works only while no user
  exists. It creates the first admin and, in one transaction, assigns every
  unowned row to that admin.
- **Reset:** an admin issues a single-use, 60-minute reset token (stored as a
  hash). The admin never sees or sets the user's password.
- **Workers:** a machine identity (`X-Worker-Id` + Bearer secret) from
  `AI_WORKERS` or UI provisioning (hash stored). It is never a user session.
  Worker routes accept no cookies, and user routes accept no worker secrets.

### Authorization

The `authenticate` middleware (`infrastructure/http.rs`) runs on every
request:

1. Public paths: `/health`, `/ready`, `/auth/login`, `/auth/setup`,
   `/auth/setup-status`, `/auth/reset`, and `/worker/*` (which has its own
   credentials).
2. Every other path needs a valid session cookie, or the answer is 401.
3. Non-GET/HEAD requests need the session's CSRF token, or the answer is 403.
4. Admin paths need `role = admin`, or the answer is 403. These are
   `/admin/*`, `/ai/*` (except `/ai/status`), `/config*`,
   `/discovery/cycles` and source-settings writes. The handlers also take the
   `AdminUser` extractor (defence in depth).
5. The resolved `CurrentUser` is added to the request. Every user-data
   handler takes it and passes `user.id` into each query.

**Admin is not a data super-user.** Admin APIs manage accounts,
configuration and workers only. No query reads another user's jobs,
profile, resumes or applications, for admins or for anyone else.

### Ownership (application-level, no RLS)

| Owned directly (`user_id`) | Owned through a parent (checked via the parent) |
|---|---|
| `user_profiles` (one per user), `jobs`, `job_source_links`, `job_search_preferences` (one per user), `job_search_runs`, `job_search_profiles`, `resume_imports`, `resume_versions`, `applications`, `ai_tasks` (tenant context), `discovery_cycles` (manual cycles), `user_settings` | career tables → `user_profiles`; `job_analyses`, `job_events`, `job_search_profile_matches` → `jobs` |

- Reads and writes filter by `user_id` in SQL. A request for another
  user's id answers **404**, the same as a missing row, so existence is not
  leaked and IDOR is prevented.
- Uniqueness is per user: one career profile, one preferences row and one
  running search per user. Search-profile names and source ids
  (`(user_id, source, source_job_id)`) are unique per user. Two users who
  discover the same posting each get their own job row.
- Background work keeps the owner:
  - discovery cycles iterate enabled users' profiles, and each run is owned
    by the profile's user (users without profiles get their quick search);
  - the analysis worker loads each job owner's career context;
  - resume generation, JD analysis and imports run with
    `ai::CallContext.user_id`;
  - AI prompts contain only that user's data.
- Exports (resume DOCX/PDF/TXT, application packages) load through the
  owner-scoped functions.
- Row-level security is **not** used. A partly enforced RLS design was
  rejected in favour of one consistently applied application-level rule.
- Deleting accounts is not offered: admins disable them, which revokes all
  sessions and keeps the data. Ownership FKs are `ON DELETE RESTRICT`.

### Other boundaries

- In production the backend binds `127.0.0.1` behind Caddy (TLS).
  PostgreSQL and Ollama are never exposed.
- CORS allows only `CORS_ALLOWED_ORIGINS`, with credentials, and the
  headers `content-type`, `x-csrf-token` and `x-request-id`.
- All SQL uses bound parameters. Dynamic SQL in resume import uses fixed
  table and column lists.
- Request size: axum default 2 MB; resume import route 12 MB; resume edits,
  imports and search profiles have field/length limits.
- Job descriptions, imported resumes and feed data are untrusted: they are
  delimited in prompts, outputs are validated, and React renders them as
  text. Files are never written to disk.
- Logs carry ids, never passwords, tokens, cookies, setting values or
  career content.
- External job sources: public endpoints only; access-denied responses and
  rate limits are honoured, never bypassed.
- No external action (applying, emailing) is performed by the application.

## 8. Local-first execution

Everything runs on the user's computer: PostgreSQL, the backend, the Vite dev
server and Ollama. Scheduled searches run only while the backend is running;
nothing happens while the computer is off. Data stays in the local database.
