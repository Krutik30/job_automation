# Project Structure

```
restored_project/
├── README.md                 Root readme (links to docs/)
├── .editorconfig             UTF-8, LF, 4-space (2 for JSON/YAML)
├── .gitignore                .env, target, node_modules, dist, storage/*
├── scripts/dev.ps1           Opens backend + frontend in two PowerShell windows
├── storage/.gitkeep          Reserved for local app data (unused by code today)
├── docs/                     Documentation (this set + older lowercase docs)
├── backend/                  Rust crate job-search-os-backend
└── frontend/                 React + Vite SPA
```

Line counts are approximate (`wc -l`), total ≈ 27k lines of source, SQL,
CSS and docs.

## 1. Backend (`backend/`)

| Path | Purpose |
|---|---|
| `Cargo.toml` / `Cargo.lock` | Crate `job-search-os-backend` 0.1.0, edition 2024. Deps: axum 0.8, tokio, sqlx 0.8 (postgres, migrate, uuid, chrono, json), reqwest 0.12 (rustls, gzip), serde/serde_json, regex, chrono, uuid, tracing, tower-http, dotenvy, anyhow, flate2, crc32fast |
| `.env.example` | Configuration template — see [ENVIRONMENT_VARIABLES.md](../deployment/ENVIRONMENT_VARIABLES.md) |
| `.env` | Local secrets (git-ignored; **do not share**) |
| `migrations/*.sql` | 10 schema migrations — see [DATABASE_DOCUMENTATION.md](../database/DATABASE_DOCUMENTATION.md) |
| `tests/` | Integration tests + JSON fixtures for each feed — see [TESTING_DOCUMENTATION.md](../engineering/TESTING_DOCUMENTATION.md) |

### `backend/src/`

| File / folder | Lines | Responsibility | Depends on | Used by |
|---|---|---|---|---|
| `main.rs` | 84 | Startup: env, logging, pool, migrations, recovery, watchdog, scheduler, server | everything below | — |
| `lib.rs` | 221 | `create_router` — all routes | `api` | `main.rs`, tests |
| `state.rs` | 14 | `AppState { config, db }` | config | handlers |
| `storage.rs` | ~230 | Durable file storage (`database` / `filesystem`), keys, atomic writes | settings | api/resume |
| `config/mod.rs` | 33 | `AppConfig::from_env` (APP_*) | — | main, health |
| `errors/app_error.rs` | 105 | `AppError` → JSON error responses | axum | all handlers |
| `infrastructure/database.rs` | ~70 | `create_pool`, `run_migrations`, `is_local_url` (REQUIRE_LOCAL_DATABASE) | sqlx | main |
| `profile/mod.rs` | 53 | `UserProfile`, `ProfileInput::validate` | — | api/profile |

#### `src/api/` — HTTP handlers
| File | Lines | Endpoints |
|---|---|---|
| `health.rs` | 37 | `/health`, `/ready` |
| `profile.rs` | 127 | `/profile` |
| `career.rs` | 324 | Generic CRUD macro for experiences, projects, skills, education, certifications, evidence |
| `jobs.rs` | 719 | `/jobs` list/CRUD, extract, board import, analysis queue/status, lifecycle, events, workspace |
| `sources.rs` | 145 | `/sources`, `/sources/preview`; `source_error` mapping |
| `search.rs` | 278 | Quick search, runs, preferences, search profiles, `/ai/status` |
| `resume.rs` | 462 | Resume Studio endpoints |

#### `src/jobs/` — job collection & intelligence
| File | Lines | Responsibility |
|---|---|---|
| `mod.rs` | 352 | `Job`, `JobListItem`, `JobInput::clean` validation, `fingerprint`, `normalize_url`, browser-UA `http_client` (used by extract) |
| `sources.rs` | 859 | `SourceAdapter` trait, board registry (greenhouse/lever/ashby), `FEED_SOURCES` (remotive/jobicy/remoteok), `fetch_feed`, `resolve_board`, `filter_jobs`, `fnv1a64` |
| `sources/http.rs` | 321 | Source HTTP client: retries with backoff, `Retry-After`, pagination caps (100/page, 50 pages), 25 MB body cap, typed `SourceError` |
| `sources/{greenhouse,lever,ashby,remotive,jobicy,remoteok}.rs` | 111–295 | One adapter per source (URL building, mapping to `JobInput`) |
| `search.rs` | 1572 | Search engine: preferences, `begin_run` lock, `fetch_sources`, `Filter`, `run_search`, `upsert_posting`, `touch_seen`, `record_board_check`, run views, `recover_interrupted` |
| `profiles.rs` | 1243 | Search profiles CRUD/validation, `ProfileCriteria`, `career_defaults`, `start_run`, `spawn_scheduler` |
| `dedup.rs` | 191 | Cross-source duplicate classification (URL, fingerprint + location + bigram Jaccard ≥ 0.85), repost dates |
| `freshness.rs` | 138 | SQL fragments for derived freshness state/reason, inbox views, lifecycle overrides |
| `worker.rs` | 374 | Single global analysis worker, priority queue, per-run cap, hard limit, watchdog, startup recovery |
| `intelligence.rs` | 510 | `analyze_and_store`, `request_analysis`, `retry_failed`, `status_view` |
| `jd_extract.rs` | 525 | Ollama JD extraction schema/prompt, `merge` (verify AI claims against posting text), `reapply` |
| `analysis.rs` | 1201 | Result types, rules-based `analyze_jd`, `label_for_score` |
| `fit.rs` | 1293 | Candidate loading, deterministic Job Fit Score (`job-fit-v2`) |
| `matching.rs` | 737 | **Legacy** Ollama match scoring; only `extract_json` is still used |
| `ollama.rs` | 385 | Ollama config from env, `chat_json`, `chat_json_bounded`, `status` |
| `skills.rs` | 259 | Curated skill dictionary, aliases, detection |
| `text.rs` | 259 | HTML→text, entity decoding, whole-term matching, `truncate` |
| `extract.rs` | 517 | Job extraction from a URL (board APIs → JSON-LD → page text) |
| `ai.rs` | 8 | **Tombstone** (removed Anthropic fallback; not compiled) — safe to delete |
| `ollama_tail.tmp` | 0 | **Stray empty file**, unreferenced — safe to delete |

#### `src/resume/` — Resume Studio
| File | Lines | Responsibility |
|---|---|---|
| `mod.rs` | 386 | Claim/content types (`Claim`, `ClaimStatus`, `ResumeContent`, `Coverage`), helpers |
| `profile.rs` | 518 | Read-only `MasterProfile` view of career tables, `RecordIndex`, `content_hash` |
| `jd.rs` | 318 | `JdProfile` (rules baseline + Ollama) |
| `story.rs` | 414 | Career story / positioning |
| `generate.rs` | 1053 | Base content from records, AI rewrites, section regeneration, questions |
| `validate.rs` | 596 | Claim validation, approval blockers, keyword coverage |
| `store.rs` | 847 | Persistence and lifecycle (generate, save/merge, confirm, approve, duplicate, regenerate, recovery) |
| `export.rs` | 622 | Hand-written TXT, DOCX (Office Open XML) and PDF 1.4 |
| `zip.rs` | 153 | Minimal ZIP writer/reader (50 MB unpack cap) |
| `import.rs` | ~950 | Upload validation, PDF/DOCX/TXT text, AI extraction, review notes, edits, column limits, transactional apply helpers |
| `import/rules.rs` | ~270 | Basic (no-AI) extraction: headings, contacts, date ranges, bullets |

## 2. Frontend (`frontend/`)

| Path | Purpose |
|---|---|
| `package.json` | Scripts `dev`, `build` (`tsc -b && vite build`), `lint` (oxlint), `preview`. Deps: react 19, react-dom 19. Dev: typescript ~7.0, vite ^8.4, @vitejs/plugin-react, oxlint, @vitejs/devtools* (unused) |
| `vite.config.ts` | Port 5173; proxy `/api` → `http://127.0.0.1:3000` |
| `tsconfig*.json` | `noUnusedLocals/Parameters`, `verbatimModuleSyntax`; `strict` not set explicitly |
| `.oxlintrc.json` | react, typescript, oxc plugins; `rules-of-hooks` error |
| `index.html` | Root page (title still "frontend") |
| `README.md` | Unmodified Vite template |
| `public/favicon.svg` | Used; `public/icons.svg` unused |

### `frontend/src/`
| File | Lines | Responsibility |
|---|---|---|
| `main.tsx` | 10 | Mounts `<App/>` in StrictMode |
| `App.tsx` | 469 | Shell (sidebar, top bar), My Profile form, hosts all sections, passes job → Resume Studio |
| `api/client.ts` | 69 | Profile + health client |
| `api/career.ts` | 82 | Career record client |
| `api/jobs.ts` | 165 | Jobs, search, profiles, AI types + wrappers (minified style) |
| `api/resume.ts` | 128 | Resume Studio types + wrappers, `exportUrl`, `fileToBase64` |
| `types/profile.ts` | 40 | Profile types |
| `components/CareerData.tsx` | 504 | Config-driven CRUD for six career resources |
| `components/Jobs.tsx` | 79 (very long lines) | Job Inbox: list, filters, add/extract, drawer, analysis view |
| `components/SearchProfiles.tsx` | 356 | Search profile list/form/run/history |
| `components/JobSearchPanel.tsx` | 127 | Quick search + AI status badge, polling |
| `components/ResumeStudio.tsx` | ~490 | Versions, editor, preview/export, compare, coverage, story (import via `ResumeImport`) |
| `components/ResumeImport.tsx` | ~290 | Resume import / onboarding review (Career Profile + Resume Studio) |
| `components/ui/Feedback.tsx` | ~35 | Shared `Busy`, `Notice`, `EmptyState`, `Badge` |
| `pages/Help.tsx`, `lib/Markdown.tsx` | ~130 / ~120 | Help & User Guide (renders `docs/user-guide`) |
| `*.css`, `App.css`, `index.css` | — | Per-component and global styles |
| `assets/hero.png`, `react.svg`, `vite.svg` | — | **Unused** template assets |

## 3. Documentation (`docs/`)

Grouped by topic (index in [README.md](../README.md)): `getting-started/`,
`user-guide/` (end-user manual, rendered by the Help page), `architecture/`,
`backend/`, `frontend/`, `database/`, `ai/`, `discovery/`, `deployment/`,
`security/`, `operations/`, `engineering/`, `decisions/` (ADRs);
`AI_CONTEXT.md` and `CHANGELOG.md` stay at the top. Older lowercase design
notes (`architecture.md`, `development.md`, `roadmap.md`, `job-discovery.md`,
`resume-studio.md`) are kept in their topic folders.

## 3a. Deployment (`deployment/`)

- `oracle/` — production VM kit (Caddy, systemd units incl. file backup,
  PostgreSQL config, install/deploy/backup/restore scripts).
- `compute-node/` — portable AI compute node (Docker Compose: Ollama +
  `ai_worker`, GPU override, scripts, hardware/troubleshooting guides).
- `local-dev/` — optional full local stack (disposable PostgreSQL).
- `windows-worker/` — native Windows worker scheduled task.
- `backend/Dockerfile` builds the `worker` and `backend` images.

