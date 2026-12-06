
# Personal Job Search OS

A local-first, AI-powered personal job search and career management platform.

## Technology Stack

| Layer | Technology |
|---|---|
| Backend | Rust, Axum, Tokio |
| Frontend | React, TypeScript, Vite |
| Database | PostgreSQL |
| Database access | SQLx |
| Migrations | SQLx migrations |
| Version control | Git |

## Repository Structure

- `backend/` — Rust backend
- `frontend/` — React frontend
- `docs/` — Architecture, development and roadmap
- `scripts/` — Development utilities
- `storage/` — Local application storage

## Getting Started

### Start backend

```powershell
cd backend
cargo run
```

### Start frontend

Open another terminal:

```powershell
cd frontend
npm install
npm run dev
```

Open http://localhost:5173.

## Backend Endpoints

- `GET /api/v1/health`
- `GET /api/v1/ready`

## Development Documentation

- [Architecture](docs/architecture.md)
- [Development Setup](docs/development.md)
- [Product Roadmap](docs/roadmap.md)

## Project Principles

- Local-first development.
- Modular monolith architecture.
- Database changes managed through SQL migrations.
- No secrets committed to Git.
- External actions require human approval.
- Career claims must be grounded in user evidence.

## Current Milestone

M0 — Project Foundation.

Product features will be implemented in subsequent milestones.
