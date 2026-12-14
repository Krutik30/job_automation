# Changelog

All notable changes to this project. Format based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

The project has no Git history (the working copy is a restored folder with no
`.git`). The entries below are **reconstructed** from migration file names
(which carry dates), code comments that name milestones, and the existing
`docs/engineering/roadmap.md`. Dates are migration dates, not release dates. Nothing
here has been tagged or released; `backend/Cargo.toml` is at `0.1.0` and
`frontend/package.json` at `0.0.0`.


## Unreleased — Engineering refinement, resume onboarding, compute nodes (2026-12-12)

Written and statically reviewed only; not compiled, tested or migrated.

### Added
- Resume import / career-profile onboarding: PDF support, basic (no-AI)
  extraction, per-record review with notes and source excerpts, edit, reject,
  explicit replace with confirmation, traceability (`resume_import_records`),
  download / delete of the original file. Integrated into Career Profile.
- File storage abstraction (`FILE_STORAGE=database|filesystem`) with size and
  SHA-256 metadata; Oracle file-volume backup unit and script.
- Portable Docker compute node (`deployment/compute-node/`): Ollama + worker,
  GPU override, Windows/Linux scripts, hardware and troubleshooting guides.
  Optional full local stack (`deployment/local-dev/`).
- Worker capabilities: task types, models filter, hardware summary, health
  file; Operations shows them with 24-hour history.
- Help & User Guide page backed by `docs/user-guide/`.
- Shared frontend feedback primitives (`components/ui/Feedback.tsx`).
- Decision records (`docs/decisions/`), file storage and compute-node
  architecture docs, `PROJECT_REFINEMENT.md`.

### Changed
- AI gateway coalesces identical in-flight requests; workers mode refuses new
  AI work beyond `AI_MAX_PENDING_TASKS`.
- Uploads are typed by content, not by the client's content type.
- Documentation reorganised into topic folders; links updated.

### Fixed
- Resume import apply was not transactional and could fail part-way on
  over-long values (`truncate` added "…" beyond `VARCHAR` limits).
- Database documentation listed migrations only up to number 10.

### Security
- `REQUIRE_LOCAL_DATABASE` guard for development stacks.
- Downloads are attachments with `nosniff`; storage keys are server-generated.

### Migration
- `202612200001_onboarding_storage_compute.sql` (additive; backfills file size
  and hash). Manual rollback in `backend/migrations_rollback/`.

## [Unreleased]

### Multi-provider AI gateway
- Added: `ai::gateway` in front of every AI feature (single choke point `jobs::ollama::chat`):
  - Ollama direct/workers unchanged;
  - Google Gemini, OpenAI and Anthropic Claude as online providers (`ai/providers.rs`);
  - per-task routes with 9 modes (strict, preferred with explicit fallback, any available, per-user choice).
- Added: AES-256-GCM encrypted write-only API keys, kill switch (`ONLINE_AI_ENABLED`, off), per-user
  per-provider consent, contact-detail redaction, backend and per-user monthly budgets, rate and
  concurrency limits, retries, usage accounting without prompts.
- Added: Operations → Configuration → AI Providers, Operations → AI usage, Account → AI and privacy.
- Docs: `docs/ai/AI_GATEWAY.md`. Migration `202612190001_ai_gateway.sql`.

### Internet job discovery
- Added: discovery layers in `jobs/web/`, all feeding the existing run pipeline (filters, dedup, per-user
  storage, analysis queue):
  - web search (Brave Search API, self-hosted SearXNG; profile-driven queries, daily/run caps);
  - an auto-discovered company ATS board registry (synced through the official board APIs, per-user
    rotation, expiry detection);
  - robots.txt-respecting career-page crawling (links, sitemaps, RSS/Atom; JSON-LD first, low-confidence
    text fallback).
- Added: discovery dashboard (`GET /discovery/dashboard`, Discover → Discovery coverage), extraction
  confidence on job cards, catalog statuses (credentials_required, partial, unsupported), 10 discovery
  settings in Operations → Configuration.
- Added: SmartRecruiters company-board adapter (public Posting API; first 60 postings per board in full).
- Added: `docs/discovery/SOURCE_COVERAGE.md`. Migration `202612180001_internet_discovery.sql`.

### Project audit, hardening and Oracle deployment kit
- Security:
  - SSRF-safe URL extraction (`jobs/netguard.rs`: public-only DNS, checked redirects, 4 MB cap).
  - Only http(s) apply links (server and frontend).
  - Rate-limit key from the TCP peer.
  - Server-side temporary-password gate.
  - 7-day AI prompt retention.
  - Security headers.
  - Owner-scoped `DELETE /resume/imports/{id}`.
- Deployment: `deployment/oracle/` (Caddy, hardened systemd units, PostgreSQL config and role, env
  templates, install/deploy/rollback/backup/restore/healthcheck scripts, backup timer, Ollama drop-in),
  `deployment/windows-worker/`, Vercel `/api` rewrite. `deploy/oracle/` moved there.
- Docs: PROJECT_AUDIT_REPORT, ORACLE_DEPLOYMENT, DEPLOYMENT_ARCHITECTURE, OLLAMA_WORKER_SETUP,
  VERCEL_CONFIGURATION.
- Migration: `202612170001_audit_hardening.sql`.

### Milestone 5.1 — Configuration UI, multi-user accounts, private workspaces
- Added: user accounts (Argon2id), HttpOnly cookie sessions with CSRF, roles admin/user, one-time
  setup (`SETUP_TOKEN`), password change, admin-issued reset links, session list/revoke,
  logout-everywhere, admin Users page (accounts only), Account page, sign-in/setup/reset screens.
- Added: per-user ownership (`user_id`) on all user data. All APIs, background discovery, analysis
  context, resume generation, imports and exports are scoped to the owner; another user's ids → 404.
- Added: Operations → Configuration — runtime settings (`app_settings`, validated, UI → env → default),
  environment management (add/edit/remove/default/test backends in the browser), worker credential
  provisioning (secret shown once, hash stored), rotate/revoke.
- Changed: per-user preferences (`user_settings.auto_prepare_on_interest`); discovery cycles run every
  enabled user's profiles; `/ai/*`, `/config`, `/admin/*`, `/discovery/cycles` are admin-only; discovery run/retry is scoped to the caller (admins retry for everyone).
- Removed: shared `APP_API_TOKEN` and the bind-address token check.
- Migration: `202612160001_users_and_ownership.sql` (manual rollback:
  `backend/migrations_rollback/202612160001_users_and_ownership.down.sql`).

### Milestone 2 — Job Intelligence, Mobile and Indian Sources
- Added: Job Opportunity Workspace, inbox views, `PATCH /jobs/{id}` (fixes inbox status changes),
  source catalog + Source Management UI (`GET /sources/catalog`, `PUT /sources/{id}/settings`),
  Recruitee and Workable adapters, Indian city location aliases, responsive mobile layout, PWA
  manifest/icons/service worker (static shell only).
- Migration: `202612110001_job_source_settings.sql`.
- Evaluated Indian job sites: none has permitted access (manual link only).

### Fixed
- Job Inbox "Extract" now reads the backend's `draft` response, fills all
  fields and shows how the page was read plus any warnings (`Jobs.tsx`,
  `api/jobs.ts`).
- Job Inbox "Analyze fit" now polls the queued analysis (queue position,
  elapsed time) and shows the result when it completes; polling stops when
  the drawer is closed or another job is opened.

### Added
- Documentation set under `docs/` (this pass, 2026-12-09): README,
  overview, architecture, structure, database, API, features, setup,
  environment, guidelines, testing, deployment, security, troubleshooting,
  codebase health, feature tracker, roadmap, AI context, project rules,
  audit report.

## Milestone 2 — Job Intelligence (migration `202612100001`, in code)
### Added
- Queued analysis lifecycle: `analysis_started_at/finished_at/trigger`,
  `POST /jobs/{id}/analyze` returns `202` and queues; analysis watchdog
  (`jobs/worker.rs`); `GET /jobs/{id}/analysis/status`;
  `POST /jobs/analysis/retry-failed`.
- Structured JD extraction (`jobs/jd_extract.rs`) and analysis lifecycle
  helpers (`jobs/intelligence.rs`).
- Derived job freshness (`new/active/possibly_expired/expired/reposted/closed`),
  repost detection, manual lifecycle override (`PUT /jobs/{id}/lifecycle`),
  inbox `view` filter.
- `job_source_links` table and cross-source deduplication (`jobs/dedup.rs`).
- Job Opportunity Workspace API (`GET /jobs/{id}/workspace`).
### Removed
- Optional Anthropic API fallback (`jobs/ai.rs` reduced to a tombstone; the
  `ANTHROPIC_*` variables are no longer read).
### Known gaps
- No frontend UI yet for freshness, workspace, events, lifecycle or
  retry-failed. See [FEATURE_TRACKER.md](engineering/FEATURE_TRACKER.md).

## Milestone 1 — Search Profiles (migration `202612090001`)
### Added
- `job_search_profiles`, `job_search_profile_matches`; profile columns on
  `job_search_runs`.
- Search profile CRUD, duplicate, run now, in-process scheduler,
  career-defaults endpoint, inbox filter by profile.

## Resume Studio (migrations `202612080001`, `202612080002`)
### Added
- `resume_imports`, `resume_versions`; JD analysis, career story,
  evidence-validated generation, versions, approval, editing, section
  regeneration, DOCX/PDF/TXT export, resume import.

## Job Discovery MVP (migrations `202612070001`, `202612070002`)
### Added
- Free feed search (Remotive, Jobicy, Remote OK), `job_search_preferences`,
  `job_search_runs`, Ollama fit analysis worker, run counters.

## Job Collection (migration `202612060001`)
### Added
- `jobs`, `job_analyses`, `job_events`; manual jobs, URL extraction,
  Greenhouse/Lever/Ashby board adapters, rules-based analysis.

## Foundation and Career Profile (migrations `202612050001`–`202612050003`)
### Added
- Axum backend, React frontend, PostgreSQL, SQLx migrations, health and
  readiness, single user profile and career records.

---

## Template for future entries

```markdown
## [x.y.z] - YYYY-MM-DD
### Added
- New feature (link to doc / PR).
### Changed
- Behaviour change; note API or schema impact.
### Fixed
- Bug fix (issue reference).
### Removed
- Removed feature or file.
### Security
- Security-relevant change.
### Migrations
- `YYYYMMDDNNNN_name.sql` — what it adds.
```
