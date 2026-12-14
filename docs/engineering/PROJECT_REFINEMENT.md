# Project Refinement — Findings, Priorities and Status

Engineering review of the whole project (December 2026), done by reading the
code and the documentation. **Static review only:** nothing was compiled,
tested, migrated or started during this work. "Done" means the change is
written; it is verified only when the commands at the end have been run.

Earlier reviews remain valid and are not repeated here:
[PROJECT_AUDIT_REPORT.md](PROJECT_AUDIT_REPORT.md) (security, A-01…A-32) and
[CODEBASE_HEALTH_REPORT.md](CODEBASE_HEALTH_REPORT.md).

## Architecture as found

- **Backend** (`backend/src`, ~30k lines Rust): `api/` (Axum handlers),
  domain modules (`jobs/`, `resume/`, `applications/`, `ai/`, `auth/`),
  `infrastructure/` (database, HTTP, leader election), `config/settings.rs`
  (runtime configuration). Handlers mostly delegate to domain modules; SQL is
  written with runtime `sqlx` queries next to the domain logic.
- **Background work** runs only on the PostgreSQL-leader instance
  (discovery cycles, analysis watchdog, schedulers, recovery). AI work goes
  through one choke point (`jobs::ollama::chat` → `ai::gateway::execute`) to
  direct Ollama, leased worker tasks (`ai_tasks`) or online providers.
- **Frontend** (`frontend/src`, ~9k lines React/TS): hash router, page
  components, API modules per domain, one theme with CSS variables.
- **Data:** one PostgreSQL database per backend; ownership by `user_id` on
  every user-owned table (Milestone 5.1).

The structure is sound. Most improvements are about completing workflows,
portability and consistency rather than re-architecture.

## Findings and status

Priority: **P1** fix now (correctness, data integrity, security), **P2**
should do (maintainability, efficiency, UX), **P3** later.

| # | Area | Finding | Priority | Status |
|---|---|---|---|---|
| R-01 | Resume import | Only DOCX/TXT; no PDF; no personal details/summary; no per-record edit, reject or explicit replace; no traceability; no download/delete of the original; required AI | P1 | **Done** — PDF (pure-Rust parser behind a panic guard), magic-byte validation, profile/summary proposals, review notes (`uncertain`), source excerpts, edit/reject/replace-with-confirmation, `resume_import_records`, download / delete original, basic no-AI extraction, integrated into Career Profile onboarding |
| R-02 | Resume import | `apply` was not transactional; duplicate check used the extraction-time snapshot; a double submit could insert twice | P1 | **Done** — one transaction, import row `FOR UPDATE`, duplicates re-checked against the current profile, decided proposals never re-applied |
| R-03 | Resume import | `truncate` appends "…" (201 chars into `VARCHAR(200)`), 600-char optional values into `VARCHAR(50–200)` → 500 part-way through | P1 | **Done** — `fit_to_columns` clips every value to its column limit at the single write point |
| R-04 | Storage | Uploaded files only as `BYTEA`, no size/hash metadata, no storage abstraction, content type taken from the client | P1 | **Done** — `storage.rs` (database / filesystem backends), metadata columns, detected content type, safe downloads, backups for the filesystem volume |
| R-05 | Compute | AI capacity tied to the Oracle VM and the Windows PC; each new machine needed a Rust toolchain | P1 | **Done** — Docker compute-node kit (`deployment/compute-node/`) using the existing worker protocol |
| R-06 | Workers | Nodes could not limit task types; no hardware/capability information; no per-node history | P2 | **Done** — `task_types` and `capabilities` in heartbeats, enforced in `claim` and `available`; Operations shows hardware, accepted tasks and 24-hour history |
| R-07 | AI gateway | Identical concurrent requests (double click, retry while running) each called the model | P2 | **Done** — in-flight coalescing per user + purpose + body (no caching after completion) |
| R-08 | AI queue | Workers mode inserted tasks without bound while a worker was online but slow → runaway queue | P2 | **Done** — `AI_MAX_PENDING_TASKS` (default 200) |
| R-09 | Production safety | Nothing prevented a development backend from using a production `DATABASE_URL` | P1 | **Done** — `REQUIRE_LOCAL_DATABASE` startup guard, set by the local stack |
| R-10 | Docs | 42 flat files; duplicates (`architecture.md`/`SYSTEM_ARCHITECTURE.md`, `roadmap.md`/`DEVELOPMENT_ROADMAP.md`, `development.md`/`DEVELOPMENT_GUIDELINES.md`, three deployment entry points); DB migration history stopped at migration 10 | P2 | **Done** — folders by topic, all links rewritten, index marks the canonical document of each pair, history completed. Older duplicates kept (they still hold unique notes) and labelled |
| R-11 | Help | No end-user manual or in-app help | P2 | **Done** — `docs/user-guide/` (24 topics) rendered by the searchable Help page |
| R-12 | Frontend | Loading/error/empty/badge markup re-implemented per component; `ResumeStudio.tsx` held the import UI | P2 | **Partly done** — shared `ui/Feedback` primitives used by new components; import UI extracted to `ResumeImport.tsx`. Migrating every existing page to the primitives is **open** (mechanical, low risk; do it page by page with a visual check) |
| R-13 | Backend size | `jobs/search.rs` (1.7k lines), `jobs/profiles.rs`, `jobs/fit.rs`, `jobs/analysis.rs` (1.2–1.3k) | P3 | **Open** — cohesive modules with tests; splitting without compiling is riskier than the benefit. Split along existing sections (criteria / run orchestration / persistence) when next changed. `resume/import.rs` was split now (`import/rules.rs`) |
| R-14 | Workflows | Interview Studio is a placeholder; cover letters are rule-based; no reminders/notifications | P3 | **Open** — documented honestly in the user guide; gateway routes for `cover_letter` and `interview` already exist |
| R-15 | Limits | Rate limits and budgets are per backend instance; budgets can be overshot by in-flight calls | P3 | **Accepted** — single production instance; documented ([ADR 0004](../decisions/0004-no-new-infrastructure.md)) |
| R-16 | Lists | Career record lists are unpaginated | P3 | **Accepted** — bounded by one person's profile; job, import and task lists are already paginated/limited |
| R-17 | Errors | `expect` only on HTTP-client construction at startup and provably-safe invariants | — | **No change** — fail-fast at startup is intended |
| R-18 | Shutdown/recovery | Worker graceful shutdown hands tasks back; leases re-queue lost work; leader recovery resets interrupted runs | — | **Verified by reading** — no change needed |
| R-19 | Dependencies | No unused crates or npm packages found; `pdf-extract` and tokio `fs` added with a stated reason | — | **Done** |

## Backend changes

- `resume/import.rs` + `resume/import/rules.rs`: onboarding workflow (R-01…R-03).
- `api/resume.rs`: upload validation by content, storage backends, download /
  delete-file endpoints, `extract?mode=`, transactional `apply` with edits,
  explicit replace and traceability.
- `storage.rs`: storage abstraction (R-04).
- `ai/mod.rs`: purpose-aware availability and claims, capability heartbeats,
  pending-queue cap, per-worker 24-hour history (R-06, R-08).
- `ai/gateway.rs`: in-flight request coalescing (R-07).
- `bin/ai_worker.rs`: `WORKER_SECRET_FILE`, task types, model filter,
  capabilities, health file, dev-only `WORKER_ALLOW_HTTP`.
- `infrastructure/database.rs` + `main.rs`: `REQUIRE_LOCAL_DATABASE` (R-09).
- `config/settings.rs`: `FILE_STORAGE`, `FILE_STORAGE_DIR`,
  `REQUIRE_LOCAL_DATABASE` (read-only), `AI_MAX_PENDING_TASKS` (editable).
- Migration `202612200001_onboarding_storage_compute.sql` (+ manual rollback).

Public API contracts are preserved: existing request fields still work
(`apply` accepts `{keys}` alone); responses only gained fields.

## Frontend changes

- `components/ResumeImport.tsx` (+ CSS): review screen grouped by category
  with approve/edit/reject/replace, notes, source excerpts, original-file
  actions and progress messages for long AI runs. Used by Career Profile
  (opens automatically for an empty profile) and Resume Studio.
- `components/ui/Feedback.tsx`: `Busy`, `Notice`, `EmptyState`, `Badge`;
  `lib/errors.ts`.
- `pages/Help.tsx`, `lib/Markdown.tsx`, `lib/slug.ts`: Help & User Guide.
- Operations worker cards: hardware, accepted task types, 24-hour history.
- `vite.config.ts`: proxy target overridable for the dev stack; dev server may
  read only `../docs/user-guide` outside the frontend.

## Deployment and operations

- `backend/Dockerfile` (worker and backend targets, non-root, health check),
  `backend/.dockerignore`.
- `deployment/compute-node/`: compose (+ GPU override), env template, Docker
  secret, scripts for Windows and Linux, README, HARDWARE, TROUBLESHOOTING.
- `deployment/local-dev/`: optional full stack with a disposable database.
- Oracle: `StateDirectory` for the file volume, file-volume backup unit and
  script, install script updated.

## Remaining work (prioritised)

1. Run the verification commands below and fix anything they report.
2. Capture Help screenshots from a demo instance (no real personal data).
3. Migrate existing pages to the shared feedback primitives (R-12).
4. Split the four large `jobs/` modules when they are next changed (R-13).
5. Interview Studio and AI cover letters (R-14) on the existing gateway routes.
6. OCI Object Storage backend if files outgrow the VM disk.

## Verification commands (not run here)

```powershell
cd backend; cargo build --all-targets
```
```powershell
cd backend; cargo test --lib
```
```powershell
cd backend; cargo test --test resume_import_test --test ai_gateway_test
```
```powershell
cd frontend; npm run lint; npm run build
```
```powershell
docker compose -f deployment/compute-node/docker-compose.yml config
```
