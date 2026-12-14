# Development Guidelines

These guidelines describe the conventions **already used** in the codebase,
plus targeted improvements where the current code is inconsistent (marked
*Improve*).

## 1. General

- Modular monolith: one backend process, one SPA, one database. Do not add
  services, queues or caches without a documented decision.
- Local-first: personal data (profile, career records, resumes) must only go
  to the local PostgreSQL and the configured local Ollama. Outbound HTTP is
  limited to public job feeds/boards and user-supplied job URLs.
- Truthfulness: resume and fit output must be grounded in saved career
  records. Never let model output bypass the validators in
  `backend/src/resume/validate.rs` and `backend/src/jobs/matching.rs`.
- No automatic external actions (applying, emailing).

## 2. Backend (Rust)

### Layout
| Layer | Location | Rule |
|---|---|---|
| Routing | `src/lib.rs` (`create_router`) | Every route is registered here, under `/api/v1`. |
| HTTP handlers | `src/api/<area>.rs` | Parse/validate input, call domain code, map errors to `AppError`. Keep business logic out. |
| Domain | `src/jobs/`, `src/resume/`, `src/profile/` | Business logic, SQL, background tasks. |
| Infrastructure | `src/infrastructure/`, `src/config/`, `src/state.rs`, `src/errors/` | Pool, migrations, config, shared state, errors. |

Dependency direction: `api → domain → infrastructure`. `resume` may use
`jobs`; `jobs` must not depend on `resume`.

### Naming
- Files/modules/functions: `snake_case`; types: `PascalCase`; constants:
  `SCREAMING_SNAKE_CASE` (e.g. `JOB_STATUSES`, `FEED_SOURCES`).
- Request/response types: `<Thing>Request`, `<Thing>Response`, `<Thing>View`,
  `<Thing>Input` (existing pattern in `api/jobs.rs`, `api/search.rs`).
- Database: `snake_case` plural table names, `idx_<table>_<cols>` indexes,
  `uq_<table>_<cols>` unique indexes.

### Errors
- Handlers return `Result<_, AppError>` (`src/errors/app_error.rs`).
- Use `AppError::bad_request` / `not_found` / `conflict` for user errors
  (message shown to the user), `upstream` for failed external sources,
  `unavailable` for readiness, `internal` for everything else (message
  hidden, logged).
- Response body is always `{"error": "<CODE>", "message": "<text>"}`.
- *Improve:* type errors in career-record bodies currently surface as `500`
  (`jsonb_populate_record` failure). Validate types before the query.

### SQL
- Always bind values (`$1`, `.bind(...)`). `format!` may only interpolate
  **compile-time constants** (table/column lists, `freshness::STATE_SQL`,
  view conditions from a fixed whitelist) — this is the existing rule; keep it.
- Multi-statement changes that must be consistent go in a transaction
  (`pool.begin()`).
- *Improve:* `update_job` + `record_event` in `api/jobs.rs` are not
  transactional.

### Validation
- Validate at the API boundary: required fields, max lengths matching the
  column sizes, enumerations matching the `CHECK` constraints, URL schemes
  (`http`/`https`), numeric ranges matching the migration checks.
- Clamp list/limit parameters (`limit.clamp(1, 500)` pattern).

### Background work
- Use `tokio::spawn`; record state in the database (run/version/analysis
  status) so the UI can poll and so `recover_interrupted` can reset it on
  restart.
- Every external call has a timeout (HTTP client 30 s, source 120 s, Ollama
  configurable).

### Formatting / linting
`cargo fmt`, `cargo clippy --all-targets -- -D warnings`. `.editorconfig`:
UTF-8, LF, 4-space indent (2 for JSON/YAML).

## 3. Frontend (React + TypeScript)

- One component per screen section in `src/components/`, with a sibling CSS
  file.
- API access only through `src/api/*.ts`; components never call `fetch`
  directly (except export links built by `exportUrl`).
- Types for API responses live next to their client functions in
  `src/api/*.ts` (and `src/types/profile.ts`). Keep them in sync with the
  Rust `Serialize` structs.
- Show errors in an element with `role="alert"`; show progress on buttons
  (`Saving…`, `Analyzing…`).
- Polling: `setTimeout` chains cleared in the effect cleanup (existing
  pattern). *Improve:* keep polling after transient errors and use
  `AbortController` for loads that can be superseded.
- *Improve:* `Jobs.tsx` and `api/jobs.ts` are written in a minified single-line
  style. Format them (Prettier or equivalent) before changing them; new code
  should use normal formatting.
- *Improve:* consolidate the four copies of `request`/`handleResponse`
  (`client.ts`, `career.ts`, `jobs.ts`, `resume.ts`) into one helper.
- Lint: `npm run lint` (oxlint). Build: `npm run build` (type-checks).

## 4. API development checklist

1. Handler in `backend/src/api/<area>.rs`, route in `backend/src/lib.rs`.
2. Validate input; map errors through `AppError`.
3. Status codes: `201` create, `202` queued/background, `204` delete without
   body, `409` conflict. (*Note:* career-record create returns `200` and
   delete returns a JSON message — keep for compatibility or version it.)
4. Client function in `frontend/src/api/`.
5. Integration test in `backend/tests/`.
6. Update [API_DOCUMENTATION.md](../backend/API_DOCUMENTATION.md) and
   [AI_CONTEXT.md](../AI_CONTEXT.md).

## 5. Database checklist

See [DATABASE_DOCUMENTATION.md §5](../database/DATABASE_DOCUMENTATION.md#5-migration-strategy).
New migration file; additive; never edit applied migrations; update the
database doc.

## 6. Git workflow

The restored project is **not yet a Git repository** — run `git init` first.
Recommended:

- `main` always builds and passes tests.
- Feature branches `feature/<short-name>`, fixes `fix/<short-name>`.
- Small commits with imperative messages (`Add job lifecycle endpoint`).
- Before merging: `cargo fmt --check`, `cargo clippy`, `cargo test`,
  `npm run build`, `npm run lint`.
- Never commit `backend/.env`, `target/`, `node_modules/`, `dist/`,
  `storage/` contents (already in `.gitignore`).
- Record user-visible changes in [CHANGELOG.md](../CHANGELOG.md).
