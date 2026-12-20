# AI Context — Personal Job Search OS

> Read this first. It is a condensed map of the project so you don't need to
> re-scan every file. Last updated: 2026-12-12, after the engineering
> refinement (resume onboarding, compute nodes, storage, user guide; §9c).
> Milestones 2–5 and later work were written and statically reviewed only: **nothing has been compiled,
> tested, migrated or deployed** by the assistant. **Update this file
> whenever architecture, schema, endpoints or known bugs change.**

## 1. Summary

Single-user job search, resume tailoring and application preparation app:
- **Local development:** Rust/Axum on `127.0.0.1:3000`, React/Vite on
  `:5173` (proxies `/api`), local PostgreSQL, local Ollama.
- **Production:** backend + PostgreSQL on an Oracle Cloud VM behind Caddy
  (HTTPS); the frontend on Vercel.
- **Distributed AI (optional):** Ollama work runs on authenticated workers
  (Oracle VM and/or your Windows PC) that connect outbound to the backend
  API.
- **Accounts (Milestone 5.1):** per-user accounts on each backend, with
  HttpOnly session cookies and a CSRF header. Roles are `admin` and `user`.
  Every user has a private workspace; admins manage accounts and
  configuration but cannot see other users' data. There is no public
  sign-up: the first admin is created with `SETUP_TOKEN`.

Core promises:
- Every resume claim and fit judgement is grounded in the saved career
  records. AI only extracts or rewords; code validates and scores.
- Nothing is ever submitted or applied automatically.
- The app keeps working (discovery, rules scoring, data) with no AI online.

## 2. Stack

- **Backend:** Rust edition 2024 (≥ 1.88 for let-chains), axum 0.8, tokio,
  sqlx 0.8 (runtime queries, no `query!` macros), reqwest 0.12 rustls,
  serde, regex, chrono, uuid, tracing, flate2 + crc32fast (hand-written
  DOCX/PDF/ZIP).
  - Two binaries: `job-search-os-backend` (the `default-run`) and
    `ai_worker`.
- **Frontend:** React 19, TS ~7.0, Vite 8, oxlint, hash routing
  (`lib/router.ts`), no state library, no tests. It is a PWA (manifest plus a
  service worker that caches only the static shell).
- **DB:** PostgreSQL 13+, 15 migrations (latest `202612150001`).

## 3. Layout (what to open)

```
backend/src/main.rs          startup: security check, migrations, ai::init, leader lock, leader-only recovery, watchdog, scheduler, SIGTERM
backend/src/lib.rs           ALL routes + middleware layers (auth → CORS → trace → request id)
backend/src/api/             handlers: health, profile, career, jobs, sources, search, resume, discovery, applications, workers (worker + ops), system
backend/src/jobs/            job engine (§6), discovery.rs (twice-daily cycles), catalog.rs, locations.rs
backend/src/resume/          Resume Studio (§7)
backend/src/applications/    job-to-application pipeline (§8)
backend/src/ai/mod.rs        distributed Ollama broker (§9)
backend/src/infrastructure/  database.rs, http.rs (auth, CORS, request id, rate limits), leader.rs (advisory lock)
backend/src/bin/ai_worker.rs worker binary (Oracle / Windows)
backend/migrations/          schema (never edit applied files)
deployment/oracle/               systemd units, Caddyfile
frontend/src/App.tsx         shell: rail nav, mobile tab bar, sign-in gate, route switch
frontend/src/pages/          Home, Discover, SavedJobs, Applications, CareerProfile, Insights, InterviewStudio, Operations, JobListPage
frontend/src/components/     JobCard, JobDetail, JobWorkspace, ApplicationReview, DiscoveryStatusBar, BackendPanel, SignIn, SearchProfiles, CareerData, ResumeStudio
frontend/src/api/            config.ts (backends, tokens, authFetch), jobs, discovery, applications, ops, system, resume, career, client, sources
frontend/src/lib/            router.ts, format.ts, useJobAnalysis.ts
```

Retired but still on disk (not imported): `components/Jobs.tsx`,
`JobSearchPanel.tsx`, `SourceManagement.tsx`, plus the junk files
`jobs/ai.rs` and `jobs/ollama_tail.tmp`.

## 4. Commands

```powershell
cd backend; cargo run                                  # backend (needs backend/.env with DATABASE_URL)
cd backend; cargo run --release --bin ai_worker        # AI worker (reads worker.env)
cargo test; cargo clippy --all-targets -- -D warnings; cargo fmt --check
cd frontend; npm install; npm run dev; npm run build; npm run lint
```

DB-backed integration tests create their own `zz-test-…@example.test` users
and sessions (`backend/tests/common/mod.rs`) and remove them afterwards.
`setup_creates_the_admin_and_assigns_existing_data` is `#[ignore]`d: it
needs an empty database (`JSOS_SETUP_TEST_DATABASE_URL`).

Key env vars (full list in [ENVIRONMENT_VARIABLES.md](deployment/ENVIRONMENT_VARIABLES.md)):

| Area | Variables |
|---|---|
| Core | `DATABASE_URL`, `APP_HOST`, `APP_PORT`, `APP_ENV` (`production` ⇒ token required) |
| Ollama | `OLLAMA_*` (as before) |
| Discovery | `DISCOVERY_ENABLED`, `DISCOVERY_TIMES` (IST, default `08:00,20:00`) |
| Scoring | `ANALYSIS_RULES_PRESCORE`, `ANALYSIS_AI_BACKFILL` |
| Applications | `AUTO_PREPARE_ON_INTEREST` |
| Providers | `ADZUNA_APP_ID/KEY`, `ADZUNA_COUNTRY`, `JOOBLE_API_KEY`, `JOOBLE_API_URL` |
| Security | `SETUP_TOKEN`, `SESSION_TTL_HOURS`, `SESSION_MAX_DAYS`, `SESSION_COOKIE_SECURE`, `SESSION_COOKIE_SAMESITE`, `CORS_ALLOWED_ORIGINS` (`APP_API_TOKEN` removed) |
| AI workers | `AI_EXECUTION` (`direct`\|`workers`), `AI_WORKERS` (`id:cloud\|local:secret`), `AI_ROUTING_POLICY`, `AI_PREFERRED_WORKER/MODEL`, `AI_ALLOWED_WORKERS`, `AI_TASK_TIMEOUT_SECONDS`, `AI_TASK_MAX_ATTEMPTS` |
| Labels | `DEPLOYMENT_NAME`, `DATABASE_LABEL` |
| Worker (`worker.env`) | `WORKER_API_URL/ID/SECRET/OLLAMA_URL/MAX_CONCURRENT` |
| Frontend (public) | `VITE_BACKENDS` (JSON `[{id,name,url}]`), `VITE_DEFAULT_BACKEND`, `VITE_API_BASE_URL` |

`ANTHROPIC_*` are dead. Ollama is the only LLM provider.

## 5. Database (key facts)

- **Profile:** `user_profiles` (singleton) → six career tables
  (`profile_id`, ON DELETE CASCADE).
- **`jobs` (canonical, only job table):**
  - `status` is one of new, awaiting_review, reviewed, shortlisted
    (= Interested / Saved), rejected, applied.
  - `analysis_status`: not_requested → pending → running → completed |
    failed.
  - Freshness: `posted_at` (source only), `first_seen_at`, `last_seen_at`,
    `last_verified_at`, `expires_at` (source closing date only),
    `missed_checks`, reposts, `lifecycle_override`. The freshness state is
    derived in SQL (`freshness.rs`).
- **Job-related:** `job_analyses` (1 per job), `job_events` (activity,
  including `application_*`), `job_source_links`.
- **Discovery:**
  - `job_search_preferences` (single row).
  - `job_search_runs`: unique `running` index = one search at a time.
  - `job_search_profiles` and `job_search_profile_matches`
    (`matched_terms.relevant` / `mismatches`).
  - `discovery_cycles`: unique `running`.
  - `job_source_settings`: per-source enable flag and sync health.
- **Resume:**
  - `resume_imports`.
  - `resume_versions`: one approved per job.
- **Applications:** `applications` (one per job, unique), with status
  `preparing → ready_for_review → approved → applying → submitted |
  withdrawn`, `resume_version_id`, `cover_letter`, timestamps.
- **AI:**
  - `ai_workers` (identity, kind, enabled, concurrency, models, heartbeat,
    counters).
  - `ai_tasks`: one Ollama call; policy, model, priority, payload, result,
    `lease_token`, `lease_expires_at`, attempts.
  - `ai_settings`: single row of overrides (paused, policy, preferred
    worker/model).
- **Meta:** `system_meta.database_id`, a stable id shown in the UI so you
  can tell databases apart.

Migrations after `202612110001`:

| Migration | Adds |
|---|---|
| `202612120001` | `discovery_cycles`, `jobs.expires_at` |
| `202612130001` | `applications` |
| `202612140001` | `ai_workers`, `ai_tasks`, `ai_settings` |
| `202612150001` | `system_meta` + strict policies |

## 6. Job engine and discovery (`backend/src/jobs`)

- **Search** (`search.rs`): `begin_run` (lock; skips disabled feeds and
  feeds without credentials) → concurrent `fetch_sources` → `Filter` →
  `JobInput::clean` → `upsert_posting` (dedup) → `record_expiry` → profile
  match → queue analysis.
- **Sources:**
  - Feeds: remotive, jobicy, remoteok.
  - India-wide feeds, credentials required: **adzuna** (predicted salaries
    are not stored), **jooble** (no posting date).
  - Company boards (preview/import): greenhouse, lever, ashby, recruitee,
    workable.
  - `catalog.rs` lists every source, including pending ones (careerjet,
    youth4work) and manual-only ones (Naukri, Foundit, LinkedIn, …).
  - The source HTTP client never logs URLs or keys.
  - Indian city aliases live in `locations.rs`.
- **Discovery** (`discovery.rs`): twice daily at 08:00 and 20:00 IST.
  - Runs every enabled profile with all live sources.
  - India scope: remote and worldwide jobs pass.
  - `auto_analyze` is forced on.
  - `ProfileCriteria.show_all`: no exclusion by title, keyword, experience or
    score, and no per-source cap. Only explicit exclusions, location scope
    and age apply.
  - The most recent missed slot runs once after a restart.
  - `POST /discovery/retry` re-runs only failed sources.
- **Profiles** (`profiles.rs`): CRUD, criteria and the 60 s scheduler loop
  (also drives discovery ticks). **Leader-only.**
- **Analysis** (`worker.rs`, `intelligence.rs`):
  - One worker, **leader-only**: `spawn_analysis` is a no-op elsewhere.
  - Manual and recovery jobs go first. Search jobs beyond
    `OLLAMA_MAX_ANALYSES_PER_RUN` get a rules-only pre-score.
  - The 30 s watchdog also re-queues expired AI leases and backfills rules
    scores with AI, 10 jobs at a time, once per job.
  - Without an available worker (workers mode): manual analyses wait
    (`waiting_for_worker`) and search jobs are rules-scored.
  - Fit weights: required skills 35, preferred 10, experience 15, title 10,
    responsibilities 15, domain 10, seniority 5.
  - Ranking (`GET /jobs?sort=match`): `match_tier` 1 strong · 2 good ·
    3 stretch · 4 weak · 5 not scored.

## 7. Resume Studio (`backend/src/resume`)

Unchanged since Milestone 2:
- Generate → validate claims → draft → edit/confirm/regenerate → approve
  (blocks unsupported claims) → export TXT, DOCX or PDF.
- Export downloads in the frontend use `downloadExport` (authenticated fetch
  → blob) because links cannot carry the token.

## 8. Application pipeline (`backend/src/applications`)

- ☆ Interested (`PATCH /jobs/{id}` → `shortlisted`, unless
  `AUTO_PREPARE_ON_INTEREST=false`) or "Prepare application" triggers
  `prepare(job)`, which is idempotent:
  - Upserts the application.
  - Queues analysis if missing.
  - Reuses or starts a resume version.
- `refresh` derives readiness. It adds a **deterministic cover letter**
  using only demonstrated skills and their evidence labels, with no AI.
- **Review step** (`ApplicationReview.tsx`, `GET /applications/{id}`
  package):
  - Approve calls the resume approval.
  - `open` records the visit and returns the apply URL.
  - `submitted` is self-reported, and sets the job to `applied`.

## 9. Distributed AI (`backend/src/ai`)

- `jobs::ollama::chat()` is the single choke point. With
  `AI_EXECUTION=workers` the request body becomes an `ai_tasks` row via
  `ai::dispatch`, which waits for the result. Callers don't change. The
  default `direct` mode calls `OLLAMA_BASE_URL`.
- **Workers** use `/api/v1/worker/*` with `X-Worker-Id` and a Bearer secret:
  - `heartbeat`: models, plus lease extension for tasks still running.
  - `claim`: `FOR UPDATE SKIP LOCKED`, respecting policy, model,
    allowed/preferred worker and capacity.
  - `result`: idempotent per `lease_token`; a stale token → 409.
  - `release`: hands a task back on shutdown.
- **Leases:** 90 s, renewed by heartbeat, capped at timeout + 30 s.
  - An expired lease re-queues the task, or fails it after the last attempt.
  - The dispatcher cancels its task after
    `(timeout + 30) × attempts + 120 s`.
- **Policies:** `local_only`, `cloud_only` (strict: they wait),
  `local_preferred`, `cloud_preferred` (fallback only when the preferred
  kind has no free online worker), `any_available`. The policy is copied
  onto each task and never changed.
- **Priorities:** manual analysis 10, resume and other 5, search 0
  (`ai::with_context`).
- **Ops API** (`/api/v1/ai/*`, app token): overview, settings
  (pause/policy/preferred), worker enable/concurrency, retry (re-queues the
  job analysis).

## 10. Production and environments

- **Middleware** (`infrastructure/http.rs`):
  - `authenticate`: a session cookie is required except on health, ready,
    login, setup, setup-status, reset and `/worker/*`. Non-GET requests need
    `X-CSRF-Token`. Admin paths need role admin. The middleware inserts
    `CurrentUser`.
  - CORS allowlist, plus the private-network preflight header.
  - `X-Request-Id`.
  - Rate limits: 20 auth attempts per client and 8 per account per 15 min;
    240 worker requests/min.
- **Startup:** loads `app_settings` overrides, refreshes them every 30 s,
  and logs a warning while no user exists yet (setup pending).
- **Leader** (`leader.rs`): `pg_try_advisory_lock` on a dedicated
  connection. Only the leader runs schedulers, analysis, the watchdog and
  startup recovery.
- **Endpoints:**
  - `/ready` reports DB, AI mode and availability, workers online and the
    leader flag. AI never makes it unready.
  - `/system` (authenticated) reports the deployment, database
    label/name/id/location, and AI mode, policy and workers.
- **Frontend:** backends come only from explicit `VITE_BACKENDS`. Switching
  checks `/health` first, confirms, then reloads; tokens are stored per
  backend. Each backend has its own DB and AI settings, and nothing is
  merged. See [environments.md](deployment/environments.md) for the five supported
  backend × AI combinations.

## 9b. AI gateway (`backend/src/ai/gateway.rs`)

- **One choke point:** every AI call goes through `jobs::ollama::chat` →
  `ai::gateway::execute`. Never call a provider directly from a feature.
- **Routing:** the task (from `CallContext.purpose` and priority) selects
  the route (`ai_task_routes`). Ollama targets reuse direct mode or the
  `ai_tasks` worker queue; online providers (`ai/providers.rs`) get the same
  canonical request and return an Ollama-shaped answer.
- **Online calls require:** the `ONLINE_AI_ENABLED` kill switch, the user's
  consent for that provider (`user_settings`), budget headroom, and the
  rate and concurrency limits. Strict modes never fall back.
- **Credentials and logging:** keys are encrypted (`ai/crypto.rs`) and
  write-only. `ai_usage` stores metadata only. See
  [AI_GATEWAY.md](ai/AI_GATEWAY.md).

## 9a. Internet discovery (`backend/src/jobs/web`)

- **Not a second pipeline.** `web::discover` returns `FetchedSource`s that
  `search::run_search` treats like any feed. The layers are `web_search`,
  `ats_boards` and `career_pages`.
- **Registry:** `discovery_targets` is shared public board/site data.
  `discovery_target_syncs` tracks syncs per user, so each user's jobs come
  from their own syncs. `search_provider_usage` holds the daily quotas.
- **Rules:**
  - Every discovered URL goes through `netguard`.
  - robots.txt follows `web/robots.rs`.
  - Restricted portals (`registry::RESTRICTED_HOSTS`) are never fetched.
  - Low-confidence extraction is flagged
    (`source_metadata.extraction_confidence`).
- **Statuses:** [SOURCE_COVERAGE.md](discovery/SOURCE_COVERAGE.md). Dashboard:
  `GET /discovery/dashboard`.

## 10a. Multi-user (Milestone 5.1)

- **Modules:**
  - `auth/mod.rs`: users, sessions, passwords, reset, setup, `CurrentUser`
    and `AdminUser` extractors.
  - `api/auth.rs`, `api/admin.rs`, `api/config.rs`.
  - `config/settings.rs`: runtime settings, resolved as UI override → env →
    default.
  - Migration `202612160001_users_and_ownership.sql`; manual rollback in
    `backend/migrations_rollback/`.
- **Rule:** every handler that touches user data takes `user: CurrentUser`
  and passes `user.id` into SQL (`WHERE … AND user_id = $n`). Another
  user's id answers 404. New user-owned tables need a `user_id` column, an
  entry in `auth::OWNED_TABLES` (so setup assigns legacy rows), and scoped
  queries. Never add an admin bypass to user data.
- **Background work:** discovery iterates enabled users and each run is owned
  by its user. The analysis worker loads the job owner's context. Resume and
  import AI calls run inside `ai::with_context(CallContext { user_id, … })`.
- **Per-user uniqueness:** one profile and one preferences row per user;
  `(user_id, source, source_job_id)`; profile names per user; one running
  search per user.
- **Workers:** credentials come from `AI_WORKERS` or from the UI
  (`POST /ai/workers`, secret shown once, `ai_workers.secret_hash`).
- **Frontend:**
  - `api/config.ts` `authFetch` uses `credentials: 'include'` and adds the
    in-memory CSRF header.
  - `App.tsx` gates on `GET /auth/me`.
  - Pages: `AuthScreens` (setup, login, reset), `Account`, `AdminUsers`,
    and Operations → Configuration (`ConfigurationPanel`, `BackendPanel`
    environment management).

## 11. API shape

- Everything is under `/api/v1`. Errors are `{error: CODE, message}`.
- `202` for queued work: analyze, search running, resume generate, prepare
  application, discovery run/retry.
- Groups added in M3–M5:
  - `/discovery/*`
  - `/applications/*`
  - `/worker/*`
  - `/ai/*`
  - `/system`
  - `PATCH /jobs/{id}`
  - `GET /jobs` gains `sort` (`newest`\|`match`\|`posted`\|`discovered`\|`company`)
    and `posted_within_days` (1/3/7/14/30; a job with no posting date uses
    its discovery date).

See [API_DOCUMENTATION.md](backend/API_DOCUMENTATION.md) (pre-M3) and the M3–M5 docs
listed in §15.

## 12. Conventions

- Handlers stay thin; logic lives in domain modules. Validate at the API
  boundary and return `AppError`.
- All SQL values are bound. `format!` only interpolates constants or
  whitelisted values (e.g. `sort_sql`).
- Schema changes only through new, additive migrations.
- Background work keeps its state in the DB, is recovered at startup and
  runs only on the leader.
- Frontend:
  - Calls the backend only through `src/api/*` via `request` / `authFetch`.
  - Pages live in `src/pages`; design tokens are in `styles/theme.css` (light
    theme only).

## 9c. Refinement: onboarding, storage, compute nodes, help (Dec 2026)

- **Resume onboarding** (`resume/import.rs`, `import/rules.rs`,
  `api/resume.rs`, `components/ResumeImport.tsx`): PDF (`pdf-extract` in
  `spawn_blocking` + `catch_unwind`), DOCX, TXT validated by magic bytes;
  `extract?mode=auto|ai|basic` (AI via gateway purpose `resume_import`, rules
  fallback); proposals carry `status`, `uncertain`, `notes`,
  `source_excerpt`; `apply` = one transaction, row `FOR UPDATE`, duplicates
  re-checked, `replace` needs `confirm_replace`, profile fill-only unless
  replaced, values clipped by `fit_to_columns`, writes traced in
  `resume_import_records`. Shown in Career Profile (auto-open when empty) and
  Resume Studio.
- **Storage** (`storage.rs`): `FILE_STORAGE=database|filesystem`,
  server-generated keys, atomic writes; rows hold backend/key/size/SHA-256.
  Ownership is checked on the row before any storage call.
- **Workers:** heartbeats carry `task_types` and `capabilities`
  (whitelisted); `claim`/`available` filter by task purpose;
  `AI_MAX_PENDING_TASKS` caps the queue; Operations shows hardware and
  24-hour history. Worker binary: `WORKER_SECRET_FILE`, `WORKER_TASK_TYPES`,
  `WORKER_MODELS`, `WORKER_HEALTH_FILE`, dev-only `WORKER_ALLOW_HTTP`.
- **Gateway:** identical in-flight requests (user + purpose + body) are
  coalesced; nothing cached after completion.
- **Docker:** `backend/Dockerfile` (targets `worker`, `backend`);
  `deployment/compute-node/` (Ollama + worker, no published ports, GPU
  override, scripts); `deployment/local-dev/` (disposable DB,
  `REQUIRE_LOCAL_DATABASE=true` guard in `main.rs`).
- **Help:** `pages/Help.tsx` renders `docs/user-guide/0*.md` (admin chapter
  06 excluded from the bundle) with `lib/Markdown.tsx` (no raw HTML).
- **Docs** are in topic folders; see [README.md](README.md) and
  [decisions/](decisions/README.md). Migration `202612200001` (not run).

## 9d. Career Library Phase 1 (`library.rs`, `api/library.rs`)

Contributions (pieces of employment/projects), user tracks (+ primary/secondary
items), categorised tags, evidence links and contribution variants; migration
`202612210001`. All references are (`asset_type`, `asset_id`) with API
ownership checks (`library::owns`) and delete-cleanup triggers. Triggers keep
`work_experiences.achievements` ⇄ contributions in step (array edits archive,
never delete); Resume Studio still reads `achievements`. Career `PUT` routes
are partial updates. Import replace is append-only for list fields and marks
new contributions `source = import`. Variants: AI drafts never auto-approved;
numbers not in the original block approval. UI: `components/CareerLibrary.tsx`,
`LibraryTools.tsx` on Career Profile. Design: [architecture/CAREER_LIBRARY.md](architecture/CAREER_LIBRARY.md).

## 9e. Career Intelligence & Dynamic Resume Composition (Phase 2, `composition/`)

Migration `202612220001`: Phase 1 fixes (in-place rewording keeps the
contribution, reverse sync locks the employment row, variant reset trigger,
ownership triggers `career_asset_owner`, composite `(id, user_id)` keys NOT
VALID, contribution integrity) + `resume_blueprints(_items)`,
`job_resume_selections(_items)`, `resume_versions.selection_*`.
`composition/matching.rs`: deterministic engine — requirements from
`JdProfile` with support strong (records/evidence) / partial (skill list or
tag) / missing (incl. learning skills); explainable relevance points; default
selection by limits. `composition/selection.rs`: analyse (JD analysis stored
and reused; AI via gateway purpose `resume`), save (revision check,
`user_override`), restore, resolve → `Composition`. `Composition::plan` →
composed `MasterProfile`; `generate::generate_composed` /
`regenerate_composed` use it; `store::start_generation` resolves the
selection in the background task and stores `selection_snapshot`.
`ResumeContent.section_order` drives export. `readiness.rs`: Resume
Readiness (separate from Job Fit). API `api/composition.rs`
(`/blueprints`, `/jobs/{id}/selection[/analyze|/restore]`). UI:
`CareerSelection.tsx` (in Resume Studio), `ResumeBlueprints.tsx` (Career
Profile), `api/composition.ts`. Imported project outcomes → project
contributions. Design: [architecture/CAREER_INTELLIGENCE.md](architecture/CAREER_INTELLIGENCE.md).
Final review (migration `202612230001`): ownership triggers skip unchanged
references (delete fix), immutable `selection_snapshot` trigger,
`career_contributions.source_text`; composed profile keeps only linked
evidence and `total_years_override`; tag-only = missing; learning skills
blocked; analysis upsert checks revision; `resume_text` follows
`section_order`.

## 9f. Help Centre and deployment configuration (Dec 2026)

`config/deployment.rs`: `DEPLOYMENT_PROFILE` (defaults only) and the
environment-only `AI_EXECUTION_ENABLED` hard switch, checked in
`ollama::config`, `gateway::execute_once`/`online_configured`,
`ai::dispatch_with_policy` and `ollama::status`. Pool size
`DATABASE_MAX_CONNECTIONS`; feed concurrency
`DISCOVERY_MAX_CONCURRENT_SOURCES` (semaphore in `search::fetch_sources`).
`GET /system/diagnostics` (AdminUser; `{value, source:"measured"}`).
Frontend: `pages/SystemConfiguration.tsx` (`#/system`), Help Centre in
`src/help/` (articles as data, `help.test.ts` via `npm test`), `HelpLink`
on screens, Markdown `help:` links. Never claim laptop Ollama works with a
cloud backend except as a compute node. Docs:
[architecture/CONFIGURATION_ARCHITECTURE.md](architecture/CONFIGURATION_ARCHITECTURE.md),
[deployment/CLOUD_LIGHTWEIGHT.md](deployment/CLOUD_LIGHTWEIGHT.md).

## 9g. Resume Store, India / Global discovery, Discovery Intelligence (Dec 2026)

Resume Store: `resume/library.rs` (`ensure` = saved artifact for current
content or render+store once; `read` verifies SHA-256, never re-renders;
`snapshot` on approve/submit; `list`/`detail`; `integrity`),
`api/resume_library.rs`, `export::to_html` + `RENDERER_VERSION`,
`storage::put` + `storage/object.rs` (SigV4, private bucket). Tables:
`resume_artifacts` (immutable, RESTRICT), `applications.submitted_resume_version_id`.
Discovery: `jobs/scope.rs` (india/global/all; `allowed`, `region_allowed`,
per-user `discovery_scope_settings`), `jobs/region.rs` (classify; remote ≠
India; unknown ≠ India), `jobs/synonyms.rs` (title matching only),
`dedup::probable` + `search::record_duplicate_candidate`,
`jobs/duplicates.rs` (confirm/dismiss/reopen; `jobs.duplicate_of`),
`jobs/discovery_metrics.rs` (`metrics_version`; never estimate older runs).
Brave: `BRAVE_SEARCH_ENABLED` + daily/monthly/per-run caps, SearXNG first.
No browser automation (Playwright deferred to an isolated worker). Docs:
architecture/RESUME_STORE.md, discovery/INDIA_AND_GLOBAL.md,
DISCOVERY_ENGINE.md, DEDUPLICATION.md, RANKING.md, DISCOVERY_INTELLIGENCE.md.

## 9h. Intelligence modes, matching v3, vectors (Dec 2026)

`ai/policy.rs`: `INTELLIGENCE_MODE` rules_only/hybrid/ai_enhanced
(`AI_EXECUTION_ENABLED=false` → rules_only; `ollama::config()` None in
rules_only); `jd_uncertainty` dimensions gate AI in
`jobs::intelligence::analyze_and_store` and `resume::jd::analyze`; story AI only
in ai_enhanced. Fit: `evidence_class`, `evidence_coverage`, `uncertainty`.
`vectors/`: embeddings (`EMBEDDING_*`, Ollama only, default disabled,
independent of AI), `vector_entries` REAL[] + SQL dot product (pgvector
optional), `index_batch` (hash/model/version), `suggest_evidence`,
`suggest_job_duplicates` (same employer), `search_api` (word fallback).
Discovery: `jobs.india_eligible`, region rules v2, requisition dedup,
metrics v2 JSONB. Resume Store: manifest, `migrate_storage`, object upload
verify + retry, submission guard trigger. Docs: ai/AI_USAGE_INVENTORY.md,
ai/INTELLIGENCE_EXECUTION.md, ai/VECTOR_INTELLIGENCE.md.

## 13. Known bugs and limits (from code review; not runtime-verified)

| ID | Issue | Where |
|---|---|---|
| H3/H4 | Resume edits can move a claim between entries or cite another record's evidence and stay Verified | `resume/store.rs`, `resume/validate.rs` |
| M3 | Lost updates (regenerate, save, confirm) | `resume/store.rs` |
| M5 | Claim `decision` is never read | `resume/store.rs` |
| M9 | A Lever board capped at 50 pages is treated as a full listing | `api/jobs.rs` import |
| M10 | Direct mode: an Ollama outage at pass start fails the pass's jobs (workers mode waits instead) | `jobs/intelligence.rs` |
| — | Job analyses run one at a time on the leader; several workers don't parallelize analysis | `jobs/worker.rs` |
| — | A task whose dispatcher restarted may still execute once (the result is discarded) | `ai/mod.rs` |
| — | Rate limiter is per instance; logs are key=value, not JSON | `infrastructure/http.rs` |
| — | Adzuna field mapping is unverified against a live response (docs refused automated reading) | `sources/adzuna.rs` |
| — | Show-all keeps the whole Remote OK feed (ranked low) | `jobs/discovery.rs` |
| — | No contacts or follow-ups model; Interview Studio is a placeholder | — |

## 14. Implementation decisions to respect

- `jobs` is the only job table. Duplicates become `job_source_links`;
  reposts are new rows with `repost_of`.
- Only full company-board fetches count as missed checks.
- Scores are computed in code, never by the model. Learning and interested
  skills never count as demonstrated.
- Show all: matching ranks jobs and never hides them (except explicit user
  exclusions, India scope and age).
- DB constraints are the concurrency locks: one running search, one running
  discovery cycle, one approved resume per job, one application per job.
- AI routing belongs to each backend. Frontend backend switching never
  changes it, and backends never share or merge data.
- Workers never touch PostgreSQL. Ollama and PostgreSQL are never public.
- Never submit applications. "Submitted" is self-reported.
- Source Management stays out of the UI. The backend catalog, settings and
  sync health remain.

## 15. Check dependencies before changing

| Thing | Who depends on it |
|---|---|
| `jobs::Job`, `JobInput`, `JobListItem` columns | api/jobs, search, applications, resume, frontend `Job` type and cards |
| `freshness::STATE_SQL` / `VIEWS`, `sort_sql` | `GET /jobs`, workspace, Discover, Home, Insights |
| `search::upsert_posting`, `spawn_analysis` | quick search, profile runs, discovery cycles, board import, analyze, applications |
| `ProfileCriteria` (`show_all`, `matched_terms`) | search Filter, discovery, stored run snapshots (`#[serde(default)]`) |
| `ollama::chat` / `config` | **all AI**: analysis, resume, import, `ai::dispatch`, `/ai/status` |
| `ai_tasks` claim SQL and policies | worker binary protocol, ops page, migration CHECKs |
| `leader::is_leader` | scheduler, watchdog, spawn_analysis, startup recovery |
| `infrastructure/http.rs` public paths | worker API, health, frontend sign-in |
| `api/config.ts` (`API_BASE`, `authFetch`, per-backend tokens) | every frontend API module, SignIn, BackendPanel |
| `resume::Claim` / `ResumeContent` | `resume_versions.content`, ResumeStudio, applications cover letter |
| Migration files | SQLx checksums: never edit |

Docs by milestone:
- **M2:** [job-intelligence.md](ai/job-intelligence.md),
  [source-adapters.md](discovery/source-adapters.md),
  [indian-sources.md](discovery/indian-sources.md), [mobile-pwa.md](frontend/mobile-pwa.md).
- **M3:** [automated-discovery.md](discovery/automated-discovery.md).
- **M4:** [application-pipeline.md](backend/application-pipeline.md).
- **M5:** [distributed-ai.md](ai/distributed-ai.md),
  [deployment-oracle.md](deployment/deployment-oracle.md),
  [environments.md](deployment/environments.md).
- **Roadmap:** [roadmap.md](engineering/roadmap.md).
