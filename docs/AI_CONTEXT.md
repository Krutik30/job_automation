# AI Context — Personal Job Search OS

> Read this first. It is a condensed, verified map of the project so you
> don't need to re-scan every file. Last updated: 2026-12-09 (full static
> analysis; nothing compiled). **Update this file whenever architecture,
> schema, endpoints or known bugs change.**

## 1. Summary

Single-user, local-first job search + resume tailoring app.
- **Backend:** Rust/Axum on `127.0.0.1:3000`.
- **Frontend:** React SPA via Vite on `:5173`, which proxies `/api`.
- **Database:** PostgreSQL.
- **AI:** optional local Ollama.
- **Authentication:** none, by design.

Core promise: every resume claim and fit judgement is grounded in the
user's saved career records; AI only extracts or rewords, and code validates
and scores.

## 2. Stack

- **Backend:** Rust edition 2024 (≥1.85), axum 0.8, tokio, sqlx 0.8
  (runtime queries, no `query!` macros), reqwest 0.12 rustls, serde, regex,
  chrono, uuid, tracing, flate2 + crc32fast (hand-written DOCX/PDF/ZIP).
- **Frontend:** React 19, TS ~7.0, Vite 8, oxlint. No router or state
  library, no tests.
- **DB:** PostgreSQL 13+; 10 migrations, 17 tables.

## 3. Layout (what to open)

```
backend/src/main.rs        startup: migrations, recovery, watchdog, scheduler
backend/src/lib.rs         ALL routes (/api/v1/...)
backend/src/api/           handlers: health, profile, career (generic macro), jobs, sources, search, resume
backend/src/jobs/          job engine (see §6)
backend/src/resume/        Resume Studio (see §7)
backend/src/errors/app_error.rs   AppError → {"error","message"}
backend/migrations/        schema (never edit applied files)
backend/tests/             integration tests + fixtures
frontend/src/App.tsx       shell + profile form; renders CareerData, Jobs, ResumeStudio
frontend/src/components/   CareerData, Jobs (+SearchProfiles, JobSearchPanel), ResumeStudio
frontend/src/api/          client.ts, career.ts, jobs.ts, resume.ts (types + fetch wrappers)
```

## 4. Commands

```powershell
cd backend; cargo run                       # needs backend/.env with DATABASE_URL
cargo test; cargo clippy --all-targets -- -D warnings; cargo fmt --check
cd frontend; npm install; npm run dev; npm run build; npm run lint
.\scripts\dev.ps1                           # both
```

Env vars: `DATABASE_URL` (required), `APP_HOST`, `APP_PORT`, `APP_NAME`,
`APP_ENV` (unused), `RUST_LOG`, `OLLAMA_MODEL` (empty = AI off),
`OLLAMA_BASE_URL`, `OLLAMA_TIMEOUT_SECONDS`, `OLLAMA_NUM_CTX`,
`OLLAMA_NUM_PREDICT`, `OLLAMA_KEEP_ALIVE`, `OLLAMA_MAX_ANALYSES_PER_RUN`.
`ANTHROPIC_*` are **dead**: the fallback was removed.

## 5. Database (key facts)

- **Profile:** `user_profiles` (singleton) → `work_experiences`, `projects`,
  `skills`, `education`, `certifications`, `career_evidence`, all with
  `profile_id` and ON DELETE CASCADE.
- **`jobs` (canonical):** `status` is one of new, awaiting_review, reviewed,
  shortlisted, rejected, applied.
  - `analysis_status`: not_requested → pending → running → completed | failed.
  - Freshness columns: `first_seen_at`, `last_verified_at`,
    `missed_checks`, `reposted_at`, `repost_of`, `lifecycle_override`.
    The freshness *state* is derived in SQL (`jobs/freshness.rs`), never
    stored.
- **Other job tables:**
  - `job_analyses`: one row per job, holds the JSONB `jd_analysis` and
    `fit_analysis`.
  - `job_events`: activity history.
  - `job_source_links`: origin, same_url or same_content.
- **Search:**
  - `job_search_preferences`: single row, id = 1.
  - `job_search_runs`: a unique index on `status='running'` means only one
    search can run at a time.
  - `job_search_profiles`, `job_search_profile_matches`.
- **Resume:**
  - `resume_imports`: the original file is stored as BYTEA.
  - `resume_versions`: status is generating, draft, approved, superseded or
    failed; a unique index allows one approved version per job.

Full detail: [DATABASE_DOCUMENTATION.md](DATABASE_DOCUMENTATION.md).

## 6. Job engine (`backend/src/jobs`)

- **Search** (`search.rs`):
  1. `begin_run` takes the DB lock.
  2. `fetch_sources` runs concurrently (`JoinSet`, 120 s per source).
  3. `Filter`, then `JobInput::clean`, then `upsert_posting`.
  4. `upsert_posting` dedups: same source id → refresh or repost; existing
     link → duplicate; URL or fingerprint + location + Jaccard ≥ 0.85 →
     link.
  5. Run counters are stored; if `auto_analyze` is on, the analysis worker
     is spawned.
- **Sources:**
  - Feeds (search): remotive, jobicy, remoteok.
  - Boards (preview/import/extract only): greenhouse, lever, ashby.
  - Shared client in `sources/http.rs`: retries, `Retry-After`, 100 per page
    × 50 pages, 25 MB cap.
- **Profiles** (`profiles.rs`): CRUD, `ProfileCriteria`, scheduler (60 s
  tick, starts 30 s after boot, runs one due profile at a time).
- **Analysis:**
  - `worker.rs`: one global worker; manual and recovery jobs first; search
    jobs capped per pass; hard limit = timeout + 60 s; watchdog every 30 s.
  - `intelligence.rs` pipeline: rules `analysis::analyze_jd`, then optional
    Ollama `jd_extract` (claims verified against the posting), then
    `fit::analyze_fit`.
  - Fit weights: required skills 35, preferred 10, experience 15, title 10,
    responsibilities 15, domain 10, seniority 5.
  - Labels: ≥75 strong, 55–74 good, 35–54 stretch, otherwise weak.
- **Shared helpers:** `ollama.rs` (config re-read from env on every call),
  `skills.rs` (dictionary), `text.rs`, `extract.rs` (URL → draft).
- **Legacy:** `matching.rs` is legacy; only `extract_json` is used.
  `ai.rs` and `ollama_tail.tmp` are junk files.

## 7. Resume Studio (`backend/src/resume`)

- **Generation:** `store::start_generation` (per-job advisory lock, inserts
  a `generating` row, spawns the task), then `generate::generate`:
  1. JD profile.
  2. Career story.
  3. `base_content` (verified record lines).
  4. AI rewrites, each passed through `validate::Validator::claim`.
  5. Questions and coverage.
- **Claim statuses:**
  - Verified / Rewritten: OK.
  - NeedsConfirmation: a technology not in the cited record, scope verbs, or
    new information.
  - Unsupported: no evidence, numbers or years not in the evidence, or a
    technology unknown to the profile. Unsupported claims block approval and
    are excluded from export.
- **Edits:** `merge_content` keeps the server's facts; changed claims are
  re-validated. `approve` uses a transaction plus an `updated_at` check.
  Export is TXT, DOCX or PDF, all hand-written.
- **Import:** DOCX or text → Ollama proposals → `apply` inserts career rows.

## 8. API shape

Everything is under `/api/v1`. Errors are `{error: CODE, message}`. Status
codes:
- `202`: queued work (analyze, search still running, resume generate).
- `204`: job, profile or search-profile delete.
- Career create returns `200`, and career delete returns a JSON message.

Full list: [API_DOCUMENTATION.md](API_DOCUMENTATION.md).

## 9. Conventions

- Handlers stay thin; logic lives in domain modules.
- Validate input at the API boundary and return `AppError`.
- All SQL values are bound; `format!` only interpolates constants or
  whitelisted values.
- Schema changes go in new, additive migrations.
- Background work stores its state in the DB and is recovered at startup.
- The frontend calls the backend only through `src/api/*`; errors are shown
  with `role="alert"`.

See [DEVELOPMENT_GUIDELINES.md](DEVELOPMENT_GUIDELINES.md) and
[PROJECT_RULES.md](PROJECT_RULES.md).

## 10. Known bugs (verified in code)

Fixed 2026-12-09: H1 (Extract) and H2 (Analyze fit) in `Jobs.tsx`.

| ID | Bug | Where |
|---|---|---|
| — | H6 (status changes) fixed in Milestone 2 via `PATCH /jobs/{id}` | `api/jobs.rs` `patch_job` |
| H3/H4 | Resume edits can move a claim between entries or cite another record's evidence and stay Verified | `resume/store.rs:445-511`, `validate.rs:316-330` |
| M1/M2 | Import apply: values too long for their columns cause a 500; not transactional | `resume/import.rs` |
| M3 | Lost updates (regenerate, save, confirm) | `resume/store.rs` |
| M5 | Claim `decision` is never read | `resume/store.rs` |
| M9 | A Lever board capped at 50 pages is treated as a full listing (false expiries) | `api/jobs.rs:401` |
| M10 | An Ollama outage at the start of a pass fails every job in the pass | `jobs/intelligence.rs` |

Full list: [CODEBASE_HEALTH_REPORT.md](CODEBASE_HEALTH_REPORT.md).

## 11. Status

- **Done in code:** profile and career data, jobs, quick search, search
  profiles and scheduler, board adapters, Milestone 2 backend (queue,
  freshness, dedup, workspace API), Resume Studio, import.
- **Missing:** UI for the Milestone 2 features; applications, interviews
  and dashboard (planned Milestones 3–6); auth; CI; frontend tests.
- **Unverified:** whether the backend compiles and its tests pass (no
  toolchain was available during the analysis).

Milestone 2 (sources catalog, Recruitee/Workable, Job Workspace, mobile/PWA): see docs/roadmap.md, job-intelligence.md, source-adapters.md, indian-sources.md, mobile-pwa.md.

Next tasks, in order: BASE-01…04, then BUG-03, BUG-04,
SEC-01, CI-01 ([DEVELOPMENT_ROADMAP.md](DEVELOPMENT_ROADMAP.md)).

## 12. Implementation decisions to respect

- `jobs` is the only job table. Duplicates become `job_source_links`, not
  new rows; reposts are new rows with `repost_of`.
- Only full company-board fetches count as missed checks; aggregator feeds
  never do.
- Scores are computed in code; model output is never used as a score.
- The DB constraints are the concurrency locks: one running search, one
  approved resume per job, one profile.
- Approved resume versions are immutable; to change one, duplicate it.
- Nothing is ever submitted or applied automatically.

## 13. Check dependencies before changing

| Thing | Who depends on it |
|---|---|
| `jobs::Job`, `JobInput`, `JOB_COLUMNS` | api/jobs, search, resume store and jd, frontend `Job` type |
| `JobListItem` columns and the `freshness::STATE_SQL`/`VIEWS` fragments | `GET /jobs` SQL, workspace, frontend list |
| `search::upsert_posting`, `spawn_analysis` | quick search, profile runs, board import, analyze endpoint |
| `ollama::config` / `chat_*` | worker, jd_extract, resume (jd, story, generate, import), `/ai/status` |
| `matching::extract_json` | jd_extract, resume modules (despite the file being "legacy") |
| `skills.rs` dictionary | analysis, fit, jd_extract, profiles, resume validate and generate |
| `resume::Claim`/`ResumeContent` JSON shape | stored JSONB in `resume_versions.content`, frontend `ResumeStudio.tsx` |
| `AppError` body shape | all four frontend `request` helpers |
| Migration files | SQLx checksums: never edit |
| `APP_PORT` | `frontend/vite.config.ts` proxy target |
