# Personal Job Search OS — Documentation

A local-first, single-user, AI-assisted job search and career management
application: Rust/Axum backend, React/Vite frontend, PostgreSQL, optional
local Ollama.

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
| Preview built frontend | `npm run preview` |

## Documentation index

| Document | Contents |
|---|---|
| [PROJECT_OVERVIEW.md](PROJECT_OVERVIEW.md) | Objectives, requirements, audience, use cases, scope |
| [SYSTEM_ARCHITECTURE.md](SYSTEM_ARCHITECTURE.md) | Architecture, components, flows, diagrams |
| [PROJECT_STRUCTURE.md](PROJECT_STRUCTURE.md) | Every important folder and file |
| [DATABASE_DOCUMENTATION.md](DATABASE_DOCUMENTATION.md) | Tables, keys, indexes, ERD, migrations |
| [API_DOCUMENTATION.md](API_DOCUMENTATION.md) | All endpoints, bodies, responses, errors |
| [FEATURES_DOCUMENTATION.md](FEATURES_DOCUMENTATION.md) | Every feature with workflow, logic, files, status |
| [SETUP_AND_INSTALLATION.md](SETUP_AND_INSTALLATION.md) | Local setup and setup troubleshooting |
| [ENVIRONMENT_VARIABLES.md](ENVIRONMENT_VARIABLES.md) | Every configuration variable |
| [DEVELOPMENT_GUIDELINES.md](DEVELOPMENT_GUIDELINES.md) | Conventions, checklists, Git workflow |
| [TESTING_DOCUMENTATION.md](TESTING_DOCUMENTATION.md) | Test inventory, commands, gaps |
| [DEPLOYMENT_GUIDE.md](DEPLOYMENT_GUIDE.md) | Build, serve, monitor, back up |
| [SECURITY_DOCUMENTATION.md](SECURITY_DOCUMENTATION.md) | Security model, risks, improvements |
| [TROUBLESHOOTING.md](TROUBLESHOOTING.md) | Common errors and fixes |
| [CHANGELOG.md](CHANGELOG.md) | Reconstructed history and template |
| [CODEBASE_HEALTH_REPORT.md](CODEBASE_HEALTH_REPORT.md) | Code quality issues with severity |
| [FEATURE_TRACKER.md](FEATURE_TRACKER.md) | Feature status table |
| [DEVELOPMENT_ROADMAP.md](DEVELOPMENT_ROADMAP.md) | Ordered task list |
| [AI_CONTEXT.md](AI_CONTEXT.md) | Condensed context for AI assistants |
| [PROJECT_RULES.md](PROJECT_RULES.md) | Rules for future changes |
| [PROJECT_AUDIT_REPORT.md](PROJECT_AUDIT_REPORT.md) | Health, findings, unknowns, next steps |

Older documents (kept; partly outdated — see the audit report):
[architecture.md](architecture.md), [development.md](development.md),
[roadmap.md](roadmap.md), [job-discovery.md](job-discovery.md),
[resume-studio.md](resume-studio.md). The last two still hold the most
detailed design notes for their features.
