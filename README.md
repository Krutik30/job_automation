# Personal Job Search OS

A private, AI-assisted job search and career management platform. It
discovers jobs from permitted public sources, compares them with your real
career evidence, and prepares truthful, job-specific resumes and
applications — with you in control of every career claim and every external
action.

## Architecture

```
Vercel (React frontend) ──HTTPS──▶ Oracle Cloud backend (Rust/Axum)
                                     ├─ PostgreSQL — the single canonical database
                                     ├─ uploaded files (database or persistent volume)
                                     ├─ discovery + scheduling, AI task queue
                                     └─ AI gateway ──▶ Ollama compute nodes (Oracle VM, your PC,
                                                       any Docker machine; outbound-only workers)
                                                   └─▶ Gemini / OpenAI / Claude (opt-in, per-user consent)
```

Users, profiles, jobs, resumes, applications and history live only in the
Oracle database. Computers that run AI are interchangeable: connect a
powerful machine with [deployment/compute-node](deployment/compute-node/README.md)
when it is available and switch it off when it is not — nothing is lost.

## Current capabilities

Status: ✅ implemented · 🧪 implemented, needs local verification · 🗓 planned.
Details in [docs/engineering/FEATURE_TRACKER.md](docs/engineering/FEATURE_TRACKER.md) and
[docs/engineering/PROJECT_REFINEMENT.md](docs/engineering/PROJECT_REFINEMENT.md).

| Area | Capability | Status |
|---|---|---|
| Accounts | Multi-user accounts, private workspaces, admin user management | 🧪 |
| Career profile | Profile, experience, projects, skills, education, certifications, evidence | ✅ |
| Onboarding | Import an existing resume (PDF/DOCX/TXT), AI or basic extraction, per-record review, traceability | 🧪 |
| Discovery | Search profiles, twice-daily automated discovery, job APIs, ATS boards, web search, permitted career-page crawling ([coverage](docs/discovery/SOURCE_COVERAGE.md)) | 🧪 |
| Job intelligence | Dedup, freshness/reposts, structured JD, explainable Job Fit Score, job workspace | 🧪 |
| Resume Studio | Evidence-validated tailored resumes, versions, approval, DOCX/PDF/TXT export | 🧪 |
| Applications | Interested → prepared package (resume, cover letter) → your approval → you apply → tracking | 🧪 |
| AI | Multi-provider gateway (Ollama, Gemini, OpenAI, Anthropic), per-task routing, consent, budgets, usage dashboard | 🧪 |
| Compute | Distributed workers; portable Docker compute nodes with GPU support | 🧪 |
| Help | In-app searchable user guide | 🧪 |
| Interviews | Interview Studio | 🗓 |
| Notifications | Reminders, email/push notifications | 🗓 |

## Technology stack

| Layer | Technology |
|---|---|
| Backend | Rust, Axum, Tokio |
| Frontend | React, TypeScript, Vite |
| Database | PostgreSQL (13+) |
| Database access / migrations | SQLx |
| AI | AI gateway: Ollama (direct or workers/compute nodes), optional Gemini/OpenAI/Anthropic; deterministic fallbacks |
| Deployment | Oracle Cloud VM (systemd, Caddy), Vercel, Docker compute nodes |
| Architecture | Modular monolith, one canonical database |

## Repository structure

- `backend/` — Rust backend (`src/api` HTTP handlers, `src/jobs` discovery and
  job intelligence, `src/resume` Resume Studio, `migrations/` SQL migrations,
  `tests/` integration tests)
- `frontend/` — React frontend (`src/components`, `src/api`)
- `docs/` — documentation by topic, plus the end-user guide (`docs/user-guide/`)
- `deployment/` — `oracle/` (production), `compute-node/` (portable AI),
  `local-dev/` (optional full stack), `windows-worker/`
- `scripts/` — development utilities (`dev.ps1` starts backend and frontend)
- `storage/` — local file storage during development (git-ignored)

## Getting started

Prerequisites: Rust, Node.js + npm, PostgreSQL 13+, optionally Ollama. Full
instructions: [docs/engineering/development.md](docs/engineering/development.md).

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
[docs/engineering/development.md §2](docs/engineering/development.md).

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
  [docs/backend/API_DOCUMENTATION.md](docs/backend/API_DOCUMENTATION.md)
- Sources: `GET /sources`, `POST /sources/preview`, `GET /sources/catalog`,
  `PUT /sources/{id}/settings` — see [Source adapters](docs/discovery/source-adapters.md)
- Discovery: `POST /jobs/search`, `/jobs/search/runs` (`?profile_id=`),
  `/jobs/search/runs/latest`, `/jobs/search/runs/{id}`,
  `/jobs/search/preferences`, `/jobs/search/profiles` (+ `/{id}`,
  `/{id}/duplicate`, `/{id}/run`, `/career-defaults`), `GET /ai/status` —
  see [Job Discovery](docs/discovery/job-discovery.md)
- Resume Studio: `/resume/jd-analysis`, `/resume/versions` (+ `/{id}`,
  `/regenerate`, `/claims/{claim_id}/confirm`, `/approve`, `/duplicate`,
  `/export`), `/resume/imports` (+ `/{id}`, `/file`, `/extract`, `/apply`) — see
  [Resume Studio](docs/backend/resume-studio.md)

## Documentation

Start at the **[documentation index](docs/README.md)**. New developers and AI
assistants: read [docs/AI_CONTEXT.md](docs/AI_CONTEXT.md) first.

| Topic | Document |
|---|---|
| Overview | [Project overview](docs/getting-started/PROJECT_OVERVIEW.md) |
| Architecture | [System architecture](docs/architecture/SYSTEM_ARCHITECTURE.md) · [Project structure](docs/architecture/PROJECT_STRUCTURE.md) |
| Data & API | [Database](docs/database/DATABASE_DOCUMENTATION.md) · [API](docs/backend/API_DOCUMENTATION.md) |
| Features | [Features](docs/getting-started/FEATURES_DOCUMENTATION.md) · [Feature tracker](docs/engineering/FEATURE_TRACKER.md) |
| Setup | [Setup & installation](docs/getting-started/SETUP_AND_INSTALLATION.md) · [Environment variables](docs/deployment/ENVIRONMENT_VARIABLES.md) · [Troubleshooting](docs/operations/TROUBLESHOOTING.md) |
| Development | [Guidelines](docs/engineering/DEVELOPMENT_GUIDELINES.md) · [Project rules](docs/engineering/PROJECT_RULES.md) · [Testing](docs/engineering/TESTING_DOCUMENTATION.md) · [Changelog](docs/CHANGELOG.md) |
| Operations | [Deployment](docs/deployment/DEPLOYMENT_GUIDE.md) · [Security](docs/security/SECURITY_DOCUMENTATION.md) |
| Quality & planning | [Codebase health](docs/engineering/CODEBASE_HEALTH_REPORT.md) · [Development roadmap](docs/engineering/DEVELOPMENT_ROADMAP.md) · [Audit report](docs/engineering/PROJECT_AUDIT_REPORT.md) |

Milestone 3: [automated discovery](docs/discovery/automated-discovery.md) · Milestone 2 notes: [job intelligence](docs/ai/job-intelligence.md) ·
[source adapters](docs/discovery/source-adapters.md) · [Indian sources & restrictions](docs/discovery/indian-sources.md) ·
[mobile & PWA](docs/frontend/mobile-pwa.md).

Feature notes:
[architecture](docs/architecture/architecture.md), [development](docs/engineering/development.md),
[roadmap](docs/engineering/roadmap.md), [job discovery](docs/discovery/job-discovery.md),
[Resume Studio](docs/backend/resume-studio.md).

## Project principles

- One canonical production database (Oracle PostgreSQL); compute is
  replaceable and never holds application data.
- No external AI without permission: online providers are off by default and
  need the administrator's switch plus each user's consent per provider.
- Modular monolith; schema changes only through SQL migrations.
- Career claims must be grounded in your saved evidence; unsupported claims
  never reach an approved resume or an export.
- External actions (applying, emailing) always require your explicit action;
  the application never submits anything on its own.
- No secrets committed to Git or shipped in the frontend.

## Current milestone

**Engineering refinement, resume onboarding, portable compute nodes and
user guide** (written, needs local verification; migration `202612200001`).
See [docs/engineering/PROJECT_REFINEMENT.md](docs/engineering/PROJECT_REFINEMENT.md),
[deployment/compute-node](deployment/compute-node/README.md) and the
[user guide](docs/user-guide/README.md).

**Milestone 5 — Hybrid cloud & distributed AI workers** (implemented, needs
local verification; migration `202612140001`): Oracle backend + PostgreSQL,
Vercel frontend, token auth, Ollama workers on Oracle and/or your Windows PC
(outbound only), Operations page. See
[docs/deployment/deployment-oracle.md](docs/deployment/deployment-oracle.md) and
[docs/ai/distributed-ai.md](docs/ai/distributed-ai.md).

**Milestone 4 — Automated Job-to-Application Pipeline** (implemented, needs
local verification; migration `202612130001`): Interested / Prepare
application → analysis, tailored resume and cover letter drafts → one review
step → you apply on the employer's site. See
[docs/backend/application-pipeline.md](docs/backend/application-pipeline.md).

**Milestone 3 — Automated India Discovery and Career Workspace**
(implemented, needs local verification; migration `202612120001`): twice-daily
discovery, Adzuna/Jooble (free keys required), show-all ranked matching and a
redesigned UI. See [docs/discovery/automated-discovery.md](docs/discovery/automated-discovery.md).
