# Personal Job Search OS — Documentation

A private, multi-user, AI-assisted job search and career management
application: Rust/Axum backend on Oracle Cloud, React/Vite frontend on
Vercel, one canonical PostgreSQL database, AI through a gateway (local or
remote Ollama compute nodes, optionally Gemini/OpenAI/Claude with consent).

## Project purpose

Discover jobs from free public sources, keep one deduplicated and
freshness-aware record per job, score fit against the user's saved career
evidence, and produce tailored resumes in which every claim is backed by
evidence. Nothing is applied for or sent on the user's behalf.

## Key features

- Single user profile and career records (experience, projects, skills,
  education, certifications, evidence)
- Job Inbox: manual jobs, URL extraction, statuses, notes
- Discovery: quick search over Remotive / Jobicy / Remote OK; search profiles
  with rich criteria and in-process scheduling; Greenhouse / Lever / Ashby
  board preview and import (API only)
- Job intelligence: queued analysis worker, deterministic Job Fit Score,
  optional Ollama JD extraction, cross-source dedup, repost detection,
  derived freshness (backend; UI pending)
- Resume Studio: JD analysis, career story, evidence-validated generation,
  editing, confirmation, approval, DOCX/PDF/TXT export, resume import

## Technology stack

| Layer | Technology |
|---|---|
| Backend | Rust (edition 2024, ≥1.85), Axum 0.8, Tokio, SQLx 0.8, reqwest 0.12 (rustls) |
| Frontend | React 19, TypeScript ~7.0, Vite 8, oxlint |
| Database | PostgreSQL 13+ |
| AI | Ollama (optional, local) |

## Prerequisites

Rust 1.85+, Node.js + npm (Vite 8-compatible), PostgreSQL 13+, optionally
Ollama.

## Quick start

```powershell
cd backend
Copy-Item .env.example .env      # set DATABASE_URL (and OLLAMA_MODEL for AI)
cargo run                        # http://127.0.0.1:3000 — migrations run automatically
```

```powershell
cd frontend
npm install
npm run dev                      # http://localhost:5173
```

Or `.\scripts\dev.ps1` to open both.

## Commands

| Task | Command |
|---|---|
| Run backend (dev) | `cd backend; cargo run` |
| Build backend | `cargo build --release` |
| Test backend | `cargo test` |
| Lint backend | `cargo fmt --check; cargo clippy --all-targets -- -D warnings` |
| Run frontend (dev) | `cd frontend; npm run dev` |
| Build frontend | `npm run build` |
| Lint frontend | `npm run lint` |
| Test Help Centre content | `npm test` (Node ≥ 22.6) |
| Preview built frontend | `npm run preview` |

## Documentation index

Technical documentation is grouped by topic. The end-user manual is separate
([user-guide/](user-guide/README.md)) and is also shown in the app under
**Help**.

| Folder | Documents |
|---|---|
| [getting-started/](getting-started/) | [PROJECT_OVERVIEW](getting-started/PROJECT_OVERVIEW.md) · [SETUP_AND_INSTALLATION](getting-started/SETUP_AND_INSTALLATION.md) · [FEATURES_DOCUMENTATION](getting-started/FEATURES_DOCUMENTATION.md) |
| [user-guide/](user-guide/README.md) | End-user manual, 24 topics in 8 chapters (shown as *Full user guide* in the in-app Help Centre, next to its 20 task articles) |
| [architecture/](architecture/) | [SYSTEM_ARCHITECTURE](architecture/SYSTEM_ARCHITECTURE.md) (canonical) · [PROJECT_STRUCTURE](architecture/PROJECT_STRUCTURE.md) · [FILE_STORAGE](architecture/FILE_STORAGE.md) · [CAREER_LIBRARY](architecture/CAREER_LIBRARY.md) · [CAREER_INTELLIGENCE](architecture/CAREER_INTELLIGENCE.md) · [CONFIGURATION_ARCHITECTURE](architecture/CONFIGURATION_ARCHITECTURE.md) · [RESUME_STORE](architecture/RESUME_STORE.md) · [architecture.md](architecture/architecture.md) (older design notes) |
| [backend/](backend/) | [API_DOCUMENTATION](backend/API_DOCUMENTATION.md) · [resume-studio](backend/resume-studio.md) · [application-pipeline](backend/application-pipeline.md) |
| [frontend/](frontend/) | [mobile-pwa](frontend/mobile-pwa.md) · [HELP_CENTRE](frontend/HELP_CENTRE.md) |
| [database/](database/) | [DATABASE_DOCUMENTATION](database/DATABASE_DOCUMENTATION.md) |
| [ai/](ai/) | [AI_USAGE_INVENTORY](ai/AI_USAGE_INVENTORY.md) · [INTELLIGENCE_EXECUTION](ai/INTELLIGENCE_EXECUTION.md) · [VECTOR_INTELLIGENCE](ai/VECTOR_INTELLIGENCE.md) (incl. embedding providers) · [AI_GATEWAY](ai/AI_GATEWAY.md) · [distributed-ai](ai/distributed-ai.md) · [job-intelligence](ai/job-intelligence.md) |
| [discovery/](discovery/) | [INDIA_AND_GLOBAL](discovery/INDIA_AND_GLOBAL.md) · [DISCOVERY_ENGINE](discovery/DISCOVERY_ENGINE.md) (stages, providers, Brave, SearXNG, Playwright decision) · [DEDUPLICATION](discovery/DEDUPLICATION.md) · [RANKING](discovery/RANKING.md) · [DISCOVERY_INTELLIGENCE](discovery/DISCOVERY_INTELLIGENCE.md) · [job-discovery](discovery/job-discovery.md) · [automated-discovery](discovery/automated-discovery.md) · [SOURCE_COVERAGE](discovery/SOURCE_COVERAGE.md) · [source-adapters](discovery/source-adapters.md) · [indian-sources](discovery/indian-sources.md) |
| [deployment/](deployment/) | [DEPLOYMENT_ARCHITECTURE](deployment/DEPLOYMENT_ARCHITECTURE.md) · [ORACLE_DEPLOYMENT](deployment/ORACLE_DEPLOYMENT.md) (canonical production guide) · [CLOUD_LIGHTWEIGHT](deployment/CLOUD_LIGHTWEIGHT.md) (2 GB VM, no AI) · [COMPUTE_NODES](deployment/COMPUTE_NODES.md) · [OLLAMA_WORKER_SETUP](deployment/OLLAMA_WORKER_SETUP.md) · [VERCEL_CONFIGURATION](deployment/VERCEL_CONFIGURATION.md) · [environments](deployment/environments.md) · [ENVIRONMENT_VARIABLES](deployment/ENVIRONMENT_VARIABLES.md) · [DEPLOYMENT_GUIDE](deployment/DEPLOYMENT_GUIDE.md) (general/local) · [deployment-oracle](deployment/deployment-oracle.md) (redirect) |
| [security/](security/) | [SECURITY_DOCUMENTATION](security/SECURITY_DOCUMENTATION.md) |
| [operations/](operations/) | [TROUBLESHOOTING](operations/TROUBLESHOOTING.md) (technical; user troubleshooting is in the user guide) |
| [engineering/](engineering/) | [PROJECT_REFINEMENT](engineering/PROJECT_REFINEMENT.md) (latest review) · [PROJECT_AUDIT_REPORT](engineering/PROJECT_AUDIT_REPORT.md) · [CODEBASE_HEALTH_REPORT](engineering/CODEBASE_HEALTH_REPORT.md) · [DEVELOPMENT_GUIDELINES](engineering/DEVELOPMENT_GUIDELINES.md) (canonical; [development.md](engineering/development.md) older) · [PROJECT_RULES](engineering/PROJECT_RULES.md) · [TESTING_DOCUMENTATION](engineering/TESTING_DOCUMENTATION.md) · [FEATURE_TRACKER](engineering/FEATURE_TRACKER.md) · [DEVELOPMENT_ROADMAP](engineering/DEVELOPMENT_ROADMAP.md) (canonical; [roadmap.md](engineering/roadmap.md) older) |
| [decisions/](decisions/README.md) | Architecture decision records (canonical database, compute nodes, file storage, no new infrastructure, resume onboarding, career library, resume composition, deployment profiles, resume store and discovery scopes, intelligence modes and vectors) |
| this folder | [AI_CONTEXT](AI_CONTEXT.md) (condensed context for AI assistants) · [CHANGELOG](CHANGELOG.md) |

Deployment kits live outside `docs/`: [deployment/oracle](../deployment/oracle/README.md)
([cloud-lightweight](../deployment/oracle/cloud-lightweight/README.md)),
[deployment/compute-node](../deployment/compute-node/README.md),
[deployment/local-dev](../deployment/local-dev/README.md),
[deployment/windows-worker](../deployment/windows-worker/).
