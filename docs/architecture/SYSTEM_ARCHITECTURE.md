# System Architecture

Personal Job Search OS is a **local-first modular monolith**: one Rust/Axum
process, one React single-page app, one PostgreSQL database and an optional
local Ollama server. All statements are based on the source as of
2026-12-09; the older [architecture.md](architecture.md) is partly outdated
(see [PROJECT_AUDIT_REPORT.md](../engineering/PROJECT_AUDIT_REPORT.md)).

## 1. High-level architecture

```mermaid
flowchart LR
    subgraph User machine
        B[Browser] -->|http://localhost:5173| V[Vite dev server<br/>React SPA]
        V -->|proxy /api| A[Axum backend<br/>127.0.0.1:3000]
        A -->|SQLx pool, 10 conns| P[(PostgreSQL)]
        A -->|/api/chat, /api/tags| O[Ollama :11434<br/>optional]
        subgraph Backend process
            A
            W[Analysis worker<br/>+ watchdog 30s]
            S[Profile scheduler<br/>tick 60s]
            G[Resume generation tasks]
        end
        W --> P
        W --> O
        S --> P
        G --> P
        G --> O
    end
    A -->|HTTPS, public APIs| F[Remotive · Jobicy · Remote OK]
    A -->|HTTPS, public APIs| BRD[Greenhouse · Lever · Ashby]
    A -->|HTTPS GET| U[User-supplied job URLs]
```

There is no message queue, cache, object storage, auth provider or external
scheduler. Background work is Tokio tasks whose state lives in database rows,
so the UI can poll and startup can recover it.

## 2. Components

| Component | Technology | Responsibility |
|---|---|---|
| Frontend | React 19, TypeScript 7, Vite 8, plain CSS | Single scrolling page with anchor navigation: Profile, Career data, Job Inbox (+ Search Profiles, Quick search), Resume Studio |
| HTTP API | Axum 0.8, tower-http `TraceLayer` | `/api/v1/*` routes, JSON, `AppError` mapping |
| Domain: profile | `profile/`, `api/profile.rs`, `api/career.rs` | Single user profile, six career record types |
| Domain: jobs | `jobs/` | Canonical jobs, sources/adapters, search engine, dedup, freshness, analysis (rules + Ollama), fit scoring, search profiles, scheduler, worker |
| Domain: resume | `resume/` | JD profile, career story, generation, validation, versions, export (DOCX/PDF/TXT), import |
| Persistence | PostgreSQL + SQLx runtime queries | 17 tables, migrations embedded in binary |
| AI | Ollama `/api/chat` with JSON-schema `format`, temperature 0 | JD extraction, resume wording, career story, resume import extraction. Always optional, output always validated |

## 3. Backend layering

```mermaid
flowchart TD
    main[main.rs<br/>startup, recovery, spawn tasks] --> lib[lib.rs<br/>create_router]
    lib --> api[api/*<br/>health · profile · career · jobs · sources · search · resume]
    api --> jobs[jobs/*]
    api --> resume[resume/*]
    api --> profile[profile/]
    resume --> jobs
    jobs --> infra[infrastructure · config · errors · state]
    resume --> infra
    api --> infra
```

`resume` reuses `jobs` (`Job`, rules JD analyzer, `ollama`, `skills`,
`text`, `matching::extract_json`, `sources::fnv1a64`); `jobs` never imports
`resume`.

### `jobs/` internal dependencies

```mermaid
flowchart LR
    search --> sources
    search --> dedup
    search --> freshness
    search --> worker
    profiles --> search
    profiles --> fit
    profiles --> analysis
    worker --> intelligence
    intelligence --> jd_extract
    intelligence --> analysis
    intelligence --> fit
    jd_extract --> ollama
    jd_extract --> matching[matching::extract_json]
    fit --> skills
    analysis --> skills
    sources --> srcmods[sources/greenhouse · lever · ashby · remotive · jobicy · remoteok · http]
    extract --> sources
```

## 4. Startup sequence (`backend/src/main.rs`)

```mermaid
sequenceDiagram
    participant M as main
    participant DB as PostgreSQL
    M->>M: dotenv, tracing, AppConfig::from_env
    M->>DB: create_pool (max 10)
    M->>DB: sqlx::migrate! (embedded migrations)
    M->>DB: jobs::search::recover_interrupted (fail stale runs, re-queue analyses)
    M->>DB: resume::store::recover_interrupted (generating → failed)
    M->>M: log Ollama config (or warn rules-only)
    M->>M: spawn analysis watchdog (30 s)
    M->>M: spawn profile scheduler (start +30 s, tick 60 s)
    M->>M: bind APP_HOST:APP_PORT, serve with graceful Ctrl+C shutdown
```

## 5. Request / data flows

### 5.1 API request flow
```mermaid
sequenceDiagram
    participant UI as React component
    participant C as src/api/*.ts
    participant AX as Axum handler
    participant D as Domain module
    participant DB as PostgreSQL
    UI->>C: call wrapper
    C->>AX: fetch /api/v1/... (JSON)
    AX->>AX: extract + validate input
    AX->>D: domain call
    D->>DB: bound SQL
    DB-->>D: rows
    D-->>AX: result / error
    AX-->>C: JSON or {error,message}
    C-->>UI: data or thrown Error(message)
```

### 5.2 Job discovery
```mermaid
flowchart LR
    T{Trigger} -->|Search Now| QS[job_search_preferences]
    T -->|Run now / scheduler| SP[job_search_profiles → criteria]
    QS --> BR[begin_run<br/>unique 'running' index = lock]
    SP --> BR
    BR --> FS[fetch_sources<br/>JoinSet, 120 s per source]
    FS --> FL[Filter: company, keywords, age,<br/>work mode, location, profile criteria]
    FL --> CL[JobInput::clean]
    CL --> UP[upsert_posting<br/>same id → refresh / repost<br/>linked → duplicate<br/>URL/fingerprint+similarity → link]
    UP --> J[(jobs, job_source_links,<br/>job_events, profile_matches)]
    UP --> RUN[(job_search_runs counters)]
    J -->|auto_analyze| WK[spawn_analysis]
```

### 5.3 Job analysis
```mermaid
sequenceDiagram
    participant UI
    participant API as POST /jobs/{id}/analyze
    participant W as Worker (single, global)
    participant O as Ollama
    participant DB
    UI->>API: analyze
    API->>DB: analysis_status = pending, trigger = manual
    API-->>UI: 202 AnalysisStatusView
    API->>W: spawn_analysis
    W->>DB: claim job (pending → running), manual/recovery first
    W->>W: rules JD analysis (analysis::analyze_jd)
    alt OLLAMA_MODEL set and description ≥ 80 chars
        W->>O: /api/chat, JSON schema, temp 0
        O-->>W: structured JD
        W->>W: jd_extract::merge — reject claims not in posting text
    end
    W->>W: fit::analyze_fit — deterministic weighted score
    W->>DB: upsert job_analyses, status completed/failed
    Note over W: hard limit = OLLAMA_TIMEOUT + 60 s, watchdog abandons after +120 s
```

### 5.4 Resume generation
```mermaid
flowchart LR
    J[Job] --> JD[jd::analyze<br/>Ollama or rules]
    P[Career profile<br/>profile::load] --> ST[story::synthesize]
    JD --> ST
    ST --> BC[generate::base_content<br/>verified record lines]
    BC --> RW[AI rewrite: experience,<br/>projects, headline, summary]
    RW --> VAL[validate::Validator::claim<br/>numbers, years, tech, scope verbs]
    VAL --> DR[(resume_versions draft)]
    DR --> ED[User edit / confirm / regenerate]
    ED --> VAL
    DR --> AP[approve<br/>blockers check, supersede]
    AP --> EX[export DOCX / PDF / TXT]
```

### 5.5 Application workflow (user view)
```mermaid
flowchart LR
    A[Create profile] --> B[Add career records]
    B --> C[Create search profile / quick search]
    C --> D[Jobs land in Job Inbox]
    D --> E[Fit analysis]
    E --> F[Shortlist / reject]
    F --> G[Open in Resume Studio]
    G --> H[Generate, edit, confirm, approve]
    H --> I[Export and apply manually]
```

## 6. Authentication flow

There is **no authentication or authorization**. The trust boundary is the
loopback interface: `APP_HOST` defaults to `127.0.0.1`. There are no users,
sessions, tokens or roles; the database holds exactly one profile
(`user_profiles_singleton_idx`). See
[SECURITY_DOCUMENTATION.md](../security/SECURITY_DOCUMENTATION.md).

```mermaid
flowchart LR
    R[Any HTTP client that can reach 127.0.0.1:3000] -->|no credentials| API[All /api/v1 routes]
```

## 7. Technology decisions (as evidenced in code)

| Decision | Evidence / rationale in code |
|---|---|
| Modular monolith, in-process background tasks | Comments in `main.rs`, `docs/architecture/architecture.md`; state persisted for recovery |
| SQLx runtime queries, no ORM, SQL migrations only | `Cargo.toml` features; `infrastructure/database.rs` |
| DB constraints as concurrency guards | Unique partial indexes for one running search and one approved resume |
| Deterministic scoring, AI for extraction/wording only | `fit.rs` (`job-fit-v2`), `jd_extract::merge`, `resume/validate.rs` |
| Hand-written DOCX/PDF/ZIP | `resume/export.rs`, `resume/zip.rs` — avoids heavy crates (only `flate2`, `crc32fast`) |
| Freshness derived at read time | `freshness::STATE_SQL` |
| No router / state library on frontend | `package.json` has only `react`, `react-dom` |

## 8. Deployment architecture

Local only — see [DEPLOYMENT_GUIDE.md](../deployment/DEPLOYMENT_GUIDE.md).

```mermaid
flowchart LR
    subgraph Localhost
        FE[frontend/dist via vite preview<br/>or reverse proxy] -->|/api| BE[job-search-os-backend binary]
        BE --> PG[(PostgreSQL)]
        BE --> OL[Ollama]
    end
```
