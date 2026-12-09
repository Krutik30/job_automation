# Changelog

All notable changes to this project. Format based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

The project has no Git history (the working copy is a restored folder with no
`.git`). The entries below are **reconstructed** from migration file names
(which carry dates), code comments that name milestones, and the existing
`docs/roadmap.md`. Dates are migration dates, not release dates. Nothing
here has been tagged or released; `backend/Cargo.toml` is at `0.1.0` and
`frontend/package.json` at `0.0.0`.

## [Unreleased]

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
  retry-failed. See [FEATURE_TRACKER.md](FEATURE_TRACKER.md).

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
