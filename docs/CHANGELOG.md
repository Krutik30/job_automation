# Changelog

All notable changes to this project. Format based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

The project has no Git history (the working copy is a restored folder with no
`.git`). The entries below are **reconstructed** from migration file names
(which carry dates), code comments that name milestones, and the existing
`docs/engineering/roadmap.md`. Dates are migration dates, not release dates. Nothing
here has been tagged or released; `backend/Cargo.toml` is at `0.1.0` and
`frontend/package.json` at `0.0.0`.



## Unreleased — Architecture consolidation, AI independence, vectors (2026-12-19)

Written and statically reviewed only; not compiled, tested, migrated or
deployed. Migration `202612240003` (additive; no extension required).

### Fixed
- India runs dropped worldwide-remote jobs that are open to India; India
  eligibility is now stored separately (`jobs.india_eligible`), unknown kept
  as unknown. Region rules v2 re-classify older jobs in the background.
- A submitted application's resume version and files could be changed by a
  later update; now blocked by a trigger.
- Missing artifact bytes were detected by matching an error message; now a
  distinct error.
- Object storage had no retries or upload verification; now three attempts
  with backoff and a read-back checksum before the row is written.

### Added
- `INTELLIGENCE_MODE` (rules_only · hybrid default · ai_enhanced) with
  uncertainty-gated AI for job analysis and the resume JD profile; the
  career-story AI call runs only in ai_enhanced.
- Matching v3: per-skill evidence class (strong, partial, transferable,
  learning, missing, unverified), evidence coverage and posting uncertainty,
  kept separate from the score.
- Optional vector intelligence: local Ollama embeddings, `REAL[]` storage
  (pgvector optional), incremental indexing, semantic search with word
  fallback, "possibly related" evidence in career selection, same-employer
  semantic duplicate suggestions; System configuration status.
- Requisition-id duplicate rule; run metrics v2 (sources selected / zero
  results, unique employers, retained, low confidence).
- Resume artifact manifest endpoint; verified, resumable storage migration;
  cover-letter history.
- Docs: AI_USAGE_INVENTORY, INTELLIGENCE_EXECUTION, VECTOR_INTELLIGENCE,
  ADR 0010; migration numbering rule; two Help articles.

## Unreleased — Resume Store, India / Global discovery, Discovery Intelligence (2026-12-19)

Written and statically reviewed only; not compiled, tested, migrated or
deployed. Migrations `202612240001`, `202612240002` (additive).

### Added
- **Resume Store**: every export is saved once (`resume_artifacts`, checksum,
  renderer/template versions, provenance) and served byte for byte; HTML
  rendering; approval and submission snapshot PDF/DOCX/HTML; the exact
  submitted version is recorded; **Resume Library** page (search, filters,
  preview, downloads, history, compare, new version from an old one);
  admin integrity check. Private **object storage** backend
  (`FILE_STORAGE=object`, S3-compatible, OCI).
- **India / Global / All** discovery scopes per search profile, per-scope
  source preferences, rule-based **regions** with eligibility (remote never
  assumed to include India; unknown never India), scope tabs and region
  filter in Discover; background classification of existing jobs.
- **Possible duplicates** (level 4): suggested, never merged; confirm
  (reversible, provenance kept) or dismiss. Provenance on source links
  (canonical URL, content hash, extraction method, parser version, last
  fetched, listing status).
- Versioned **title synonyms** for relevance (never for dedup).
- **Discovery Intelligence** (Operations): run, source and region metrics
  from stored records; provider usage and registry for admins.
- Brave cost controls: `BRAVE_SEARCH_ENABLED`, monthly and per-run caps,
  optional price for an estimate; SearXNG first with fallback and an
  on-demand health check.
- Docs: RESUME_STORE, INDIA_AND_GLOBAL, DISCOVERY_ENGINE (incl. Playwright
  decision), DEDUPLICATION, RANKING, DISCOVERY_INTELLIGENCE; ADR 0009; four
  Help articles.

### Changed
- **Brave Search is off unless `BRAVE_SEARCH_ENABLED=true`** (a key alone no
  longer enables it); SearXNG is tried before Brave.
- `GET /resume/versions/{id}/export` returns the saved file instead of a new
  rendering.
- The Discover "India" location filter no longer matches jobs without a
  location.

## Unreleased — Help Centre and lightweight cloud configuration (2026-12-19)

Written and statically reviewed only; not compiled, tested or deployed. No
database migration.

### Added
- **Help Centre**: 20 searchable task articles with availability labels
  (available / optional / planned / needs external setup), walkthroughs,
  troubleshooting (symptom → cause → solution), FAQs, related articles,
  glossary, interactive workflow diagram and the full user guide; mobile
  layout; contextual Help links on the main screens
  ([HELP_CENTRE](frontend/HELP_CENTRE.md)).
- **System configuration** page: backend connection, AI execution,
  deployment profile, administrator diagnostics (measured vs configured) and
  where each setting lives.
- `DEPLOYMENT_PROFILE`, `AI_EXECUTION_ENABLED` (environment-only hard AI
  switch), `DATABASE_MAX_CONNECTIONS`, `DISCOVERY_MAX_CONCURRENT_SOURCES`;
  `TOKIO_WORKER_THREADS` documented.
- `GET /api/v1/system/diagnostics` (admin); `/system` and `/ready` report
  the AI switch and profile.
- Cloud Lightweight kit (`deployment/oracle/cloud-lightweight`) and guide
  ([CLOUD_LIGHTWEIGHT](deployment/CLOUD_LIGHTWEIGHT.md)); ADR 0008.
- Tests (not run): `deployment_config_test.rs`, `system_diagnostics_test.rs`,
  unit tests in `config/deployment.rs` and `api/system.rs`,
  `frontend/src/help/help.test.ts` (`npm test`).

### Changed
- The PostgreSQL pool closes idle connections after five minutes.
- The backend chip and Operations link to System configuration.

## Unreleased — Career Intelligence final review (2026-12-12)

Written and statically reviewed only; not compiled, tested or migrated.

### Fixed
- Deleting a contribution or employment used by a job selection's approved
  wording no longer fails (migration `202612230001`).
- Only evidence linked to selected items is sent to the AI during
  generation; years of experience stay those of the whole history.
- Tag-only matches are evidence gaps, not weak support; learning skills get
  no support and cannot be included in a resume; approved wordings no longer
  count as evidence; stricter short-term and phrase matching.
- A re-analysis can no longer overwrite a concurrent save (409).
- Coverage, Readiness and length follow the exported sections.
- Re-importing a resume no longer re-adds reworded lines; archived lines
  are restored as the same contribution.
- Selection snapshots are immutable in the database.

## Unreleased — Career Intelligence & Dynamic Resume Composition (2026-12-12)

Written and statically reviewed only; not compiled, tested or migrated.

### Added
- Resume Blueprints (`/api/v1/blueprints`) and a Resume Blueprints section on
  Career Profile.
- JD-to-Career matching engine with requirement support levels (strong /
  partial / missing), explainable relevance points and default selection.
- Job-specific career selections (`/api/v1/jobs/{id}/selection`, analyse,
  save, restore) and the Career selection workspace in Resume Studio.
- Resume Readiness for versions composed from a selection.
- Migration `202612220001_career_intelligence.sql` (+ manual rollback);
  tests `composition_test.rs` and unit tests in `composition/`.

### Changed
- Resume generation composes from the job's saved selection (recommended
  selection created when missing); versions store an immutable selection
  snapshot; export and preview follow the selected section order.
- Imported project outcomes become project contributions.

### Fixed (Career Library Phase 1)
- Rewording a line in the employment form keeps its contribution and
  associations instead of archiving it and creating a new one.
- Concurrent Career Library edits can no longer leave `achievements` stale.
- Approved variants return to draft on every change of the original text.
- Ownership of tag, track, evidence, blueprint and selection references is
  enforced in the database; restore/rewording cannot duplicate active lines.

## Unreleased — Career Library Phase 1 (2026-12-12)

Written and statically reviewed only; not compiled, tested or migrated.

### Added
- Career contributions under employment and projects (backfilled from
  achievements), Career Tracks with primary/secondary membership and a
  default track, categorised duplicate-free tags, evidence links, and
  presentation variants with deterministic checks and explicit approval.
- `/api/v1/library` endpoints; Career Library section on Career Profile.
- Migration `202612210001_career_library.sql` (+ manual rollback).

### Changed
- Career `PUT` routes update only the fields sent.
- Resume import replace appends list lines instead of overwriting them;
  imported lines are traced as `source = import` contributions.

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
