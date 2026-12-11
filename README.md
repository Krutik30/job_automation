# Personal Job Search OS

A local-first, AI-assisted personal job search and career management
platform. It discovers jobs from free public sources, compares them with your
real career evidence, and prepares truthful, job-specific resumes — with you
in control of every career claim and every external action.

Everything runs on your computer: PostgreSQL, a Rust backend, a React
frontend and (optionally) a local Ollama model.

## Current capabilities

Status: ✅ implemented · 🧪 implemented, needs local verification · 🗓 planned.
Details in [docs/FEATURE_TRACKER.md](docs/FEATURE_TRACKER.md) (current,
code-verified) and [docs/roadmap.md](docs/roadmap.md) (product milestones).

| Area | Capability | Status |
|---|---|---|
| Career profile | Profile, experience, projects, skills, education, certifications, evidence | ✅ |
| Job Inbox | Manual jobs, URL extraction, statuses, notes, events, fit analysis, inbox views, quick status/notes (`PATCH`) | ✅ / 🧪 (M2 changes) |
| Job intelligence | Freshness/repost detection, cross-source dedup, structured JD, explainable Job Fit, **Job Opportunity Workspace** ([docs](docs/job-intelligence.md)) | 🧪 (Milestone 2) |
| Discovery | Quick search over Remotive, Jobicy, Remote OK; run history; Ollama fit analysis | ✅ |
| Discovery | **Search profiles**: titles, keywords, phrases, classified skills, domains, locations, experience, employment type, salary, companies, schedule, per-profile history | 🧪 (Milestone 1) |
| Sources | Automatic (Source Management UI removed in M3; backend catalog kept), Adzuna + Jooble (keys required), Recruitee + Workable boards, Indian city aliases; Indian job sites evaluated — manual link only ([docs](docs/indian-sources.md)) | 🧪 (Milestone 2) |
| Mobile | Responsive layout, installable PWA shell, offline banner ([docs](docs/mobile-pwa.md)) | 🧪 (Milestone 2) |
| Resume Studio | JD analysis, career story, evidence-validated tailored resumes, versions, approval, editing, DOCX/PDF export, resume import | 🧪 |
| Applications | Prepare application, tracking, timeline, follow-ups | 🗓 |
| Interviews | Interview Studio, Resume Defense, mock interviews | 🗓 |
| Insights | Dashboard, skill gap intelligence | 🗓 |

## Technology stack

| Layer | Technology |
|---|---|
| Backend | Rust, Axum, Tokio |
| Frontend | React, TypeScript, Vite |
| Database | PostgreSQL (13+) |
| Database access / migrations | SQLx |
| AI | Local Ollama (optional; deterministic fallbacks) |
| Architecture | Modular monolith, local-first |

## Repository structure

- `backend/` — Rust backend (`src/api` HTTP handlers, `src/jobs` discovery and
  job intelligence, `src/resume` Resume Studio, `migrations/` SQL migrations,
  `tests/` integration tests)
- `frontend/` — React frontend (`src/components`, `src/api`)
- `docs/` — architecture, development, roadmap and feature documentation
- `scripts/` — development utilities (`dev.ps1` starts backend and frontend)
- `storage/` — local application storage (git-ignored)

## Getting started

Prerequisites: Rust, Node.js + npm, PostgreSQL 13+, optionally Ollama. Full
instructions: [docs/development.md](docs/development.md).

```powershell
# Backend
cd backend
Copy-Item .env.example .env    # set DATABASE_URL (and OLLAMA_MODEL to enable AI)
cargo run                      # http://127.0.0.1:3000, migrations run automatically

# Frontend (second terminal)
cd frontend
npm install
npm run dev                    # http://localhost:5173
```

Configuration reference: `backend/.env.example` and
[docs/development.md §2](docs/development.md).

## API overview

All endpoints are under `/api/v1`.

- Health: `GET /health`, `GET /ready`
- Career profile: `/profile`, `/experiences`, `/projects`, `/skills`,
  `/education`, `/certifications`, `/evidence` (CRUD)
- Jobs: `/jobs` (list with `status`, `search`, `search_profile_id` filters;
  create), `/jobs/{id}`, `/jobs/extract`, `/jobs/import`,
  `/jobs/{id}/analyze`, `/jobs/{id}/analysis`, `/jobs/{id}/analysis/status`,
  `/jobs/analysis/retry-failed`, `/jobs/{id}/lifecycle`,
  `/jobs/{id}/workspace`, `/jobs/{id}/events` — full reference in
  [docs/API_DOCUMENTATION.md](docs/API_DOCUMENTATION.md)
- Sources: `GET /sources`, `POST /sources/preview`, `GET /sources/catalog`,
  `PUT /sources/{id}/settings` — see [Source adapters](docs/source-adapters.md)
- Discovery: `POST /jobs/search`, `/jobs/search/runs` (`?profile_id=`),
  `/jobs/search/runs/latest`, `/jobs/search/runs/{id}`,
  `/jobs/search/preferences`, `/jobs/search/profiles` (+ `/{id}`,
  `/{id}/duplicate`, `/{id}/run`, `/career-defaults`), `GET /ai/status` —
  see [Job Discovery](docs/job-discovery.md)
- Resume Studio: `/resume/jd-analysis`, `/resume/versions` (+ `/{id}`,
  `/regenerate`, `/claims/{claim_id}/confirm`, `/approve`, `/duplicate`,
  `/export`), `/resume/imports` (+ `/{id}`, `/extract`, `/apply`) — see
  [Resume Studio](docs/resume-studio.md)

## Documentation

Start at the **[documentation index](docs/README.md)**. New developers and AI
assistants: read [docs/AI_CONTEXT.md](docs/AI_CONTEXT.md) first.

| Topic | Document |
|---|---|
| Overview | [Project overview](docs/PROJECT_OVERVIEW.md) |
| Architecture | [System architecture](docs/SYSTEM_ARCHITECTURE.md) · [Project structure](docs/PROJECT_STRUCTURE.md) |
| Data & API | [Database](docs/DATABASE_DOCUMENTATION.md) · [API](docs/API_DOCUMENTATION.md) |
| Features | [Features](docs/FEATURES_DOCUMENTATION.md) · [Feature tracker](docs/FEATURE_TRACKER.md) |
| Setup | [Setup & installation](docs/SETUP_AND_INSTALLATION.md) · [Environment variables](docs/ENVIRONMENT_VARIABLES.md) · [Troubleshooting](docs/TROUBLESHOOTING.md) |
| Development | [Guidelines](docs/DEVELOPMENT_GUIDELINES.md) · [Project rules](docs/PROJECT_RULES.md) · [Testing](docs/TESTING_DOCUMENTATION.md) · [Changelog](docs/CHANGELOG.md) |
| Operations | [Deployment](docs/DEPLOYMENT_GUIDE.md) · [Security](docs/SECURITY_DOCUMENTATION.md) |
| Quality & planning | [Codebase health](docs/CODEBASE_HEALTH_REPORT.md) · [Development roadmap](docs/DEVELOPMENT_ROADMAP.md) · [Audit report](docs/PROJECT_AUDIT_REPORT.md) |

Milestone 3: [automated discovery](docs/automated-discovery.md) · Milestone 2 notes: [job intelligence](docs/job-intelligence.md) ·
[source adapters](docs/source-adapters.md) · [Indian sources & restrictions](docs/indian-sources.md) ·
[mobile & PWA](docs/mobile-pwa.md).

Feature notes:
[architecture](docs/architecture.md), [development](docs/development.md),
[roadmap](docs/roadmap.md), [job discovery](docs/job-discovery.md),
[Resume Studio](docs/resume-studio.md).

## Project principles

- Local-first; no paid AI required. Career data stays on your machine: AI
  runs only on your local Ollama (the former Anthropic fallback was removed
  in Milestone 2; `ANTHROPIC_API_KEY` is no longer read).
- Modular monolith; schema changes only through SQL migrations.
- Career claims must be grounded in your saved evidence; unsupported claims
  never reach an approved resume or an export.
- External actions (applying, emailing) always require your explicit action;
  the application never submits anything on its own.
- No secrets committed to Git.

## Current milestone

**Milestone 5 — Hybrid cloud & distributed AI workers** (implemented, needs
local verification; migration `202612140001`): Oracle backend + PostgreSQL,
Vercel frontend, token auth, Ollama workers on Oracle and/or your Windows PC
(outbound only), Operations page. See
[docs/deployment-oracle.md](docs/deployment-oracle.md) and
[docs/distributed-ai.md](docs/distributed-ai.md).

**Milestone 4 — Automated Job-to-Application Pipeline** (implemented, needs
local verification; migration `202612130001`): Interested / Prepare
application → analysis, tailored resume and cover letter drafts → one review
step → you apply on the employer's site. See
[docs/application-pipeline.md](docs/application-pipeline.md).

**Milestone 3 — Automated India Discovery and Career Workspace**
(implemented, needs local verification; migration `202612120001`): twice-daily
discovery, Adzuna/Jooble (free keys required), show-all ranked matching and a
redesigned UI. See [docs/automated-discovery.md](docs/automated-discovery.md).
