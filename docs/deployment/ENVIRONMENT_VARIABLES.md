# Environment Variables

The backend reads its configuration from process environment variables.
`backend/src/main.rs` calls `dotenvy::dotenv()`, so a `backend/.env` file is
loaded automatically when the backend starts from the `backend/` directory.

Templates: [`backend/.env.example`](../../backend/.env.example),
[`backend/worker.env.example`](../../backend/worker.env.example) and
[`frontend/.env.example`](../../frontend/.env.example). `.env` and `.env.*`
(except the examples) are git-ignored.

> Never commit real values. The examples below are placeholders.

## How a value is resolved (Milestone 5.1)

Runtime settings are read through `config::settings::get(key)`:

1. **UI override.** An administrator saved a value in Operations →
   Configuration. It is stored in `app_settings` and applies only to keys
   marked **UI** below.
2. **Environment.** The variable from the process environment or `backend/.env`.
3. **Default.** The built-in default.

The backend validates every UI change (type, range, allowed values). An
override applies at once on the instance that saved it and within 30 seconds
on any other instance using the same database. "Use environment" deletes the
override.

**Infrastructure** variables (database, bind address, CORS, cookies, the
setup token, credentials) are never editable from the UI. Change them in the
environment and restart. Secret values are never returned by any API; the UI
shows only "configured" or "not set".

## Reference

**UI** = editable in Operations → Configuration. **Restart** = only applies after a restart.

### Core and infrastructure

| Variable | Required | Default | Format | Purpose | UI | Restart |
|---|---|---|---|---|---|---|
| `DATABASE_URL` | **Yes** | — | `postgres://USER:PASSWORD@HOST:5432/DB` | PostgreSQL connection. Secret. Also used by DB-backed tests. | — | ✓ |
| `APP_HOST` | No | `127.0.0.1` | host / IP | Bind address. Keep `127.0.0.1` behind a reverse proxy (Caddy). PostgreSQL and Ollama are never exposed. | — | ✓ |
| `APP_PORT` | No | `3000` | `u16` | Bind port (startup fails if invalid). | — | ✓ |
| `APP_NAME` | No | `Personal Job Search OS` | string | Returned by `/health`. | — | ✓ |
| `APP_ENV` | No | `development` | `development` \| `production` | `production` turns on Secure session cookies by default. | — | ✓ |
| `RUST_LOG` | No | `info` | `EnvFilter` syntax | Log filter. Logs never contain passwords, tokens, cookies or career data. | — | ✓ |
| `CORS_ALLOWED_ORIGINS` | Cross-origin frontends | unset | comma list of exact origins | Browser origins allowed to call the API **with credentials**. Never `*`. | — | ✓ |
| `DEPLOYMENT_NAME`, `DATABASE_LABEL` | No | derived | short labels | Shown in the Environment panel. | — | ✓ |
| `REQUIRE_LOCAL_DATABASE` | No | `false` | boolean | `true` = refuse to start unless `DATABASE_URL` points at localhost or the local compose database (`postgres`/`db`). Set by `deployment/local-dev`. | — | ✓ |
| `FILE_STORAGE` | No | `database` | `database` \| `filesystem` | Where uploaded files are stored ([FILE_STORAGE.md](../architecture/FILE_STORAGE.md)). | — | ✓ |
| `FILE_STORAGE_DIR` | With `filesystem` | unset | absolute path | Persistent volume for files, e.g. `/var/lib/job-search-os/files` on Oracle. Back it up with the database. | — | ✓ |

### Accounts and sessions (Milestone 5.1)

| Variable | Required | Default | Format | Purpose | UI | Restart |
|---|---|---|---|---|---|---|
| `SETUP_TOKEN` | First start | unset | 32+ random chars (secret) | One-time token for "Create the administrator". Works only while the database has no user. The first admin receives all existing data. Remove it after setup. | — | ✓ |
| `SESSION_TTL_HOURS` | No | `168` | 1–720 | Sliding idle expiry of a session. | — | ✓ |
| `SESSION_MAX_DAYS` | No | `30` | 1–365 | Absolute session lifetime. | — | ✓ |
| `SESSION_COOKIE_SECURE` | No | `true` in production | `true` \| `false` | HTTPS-only cookie. Forced on with `SameSite=None`. | — | ✓ |
| `SESSION_COOKIE_SAMESITE` | No | `lax` | `lax` \| `strict` \| `none` | `lax` when the frontend and API are on the same site; `none` only for a different site (HTTPS required). | — | ✓ |

**Removed:** `APP_API_TOKEN`. The shared Bearer token was replaced by
per-user accounts with HttpOnly session cookies. The backend ignores it;
delete it from old `.env` files and from Vercel.

### Intelligence mode and embeddings

See [INTELLIGENCE_EXECUTION](../ai/INTELLIGENCE_EXECUTION.md) and [VECTOR_INTELLIGENCE](../ai/VECTOR_INTELLIGENCE.md).

| Variable | Required | Default | Format | Purpose | UI | Restart |
|---|---|---|---|---|---|---|
| `INTELLIGENCE_MODE` | No | `hybrid` | `rules_only` \| `hybrid` \| `ai_enhanced` | Language-model use policy. `AI_EXECUTION_ENABLED=false` always means rules_only. | ✓ | — |
| `EMBEDDING_EXECUTION` | No | `disabled` | `disabled` \| `local` \| `hybrid` \| `online` | Embedding generation, independent of conversational AI. online is not implemented (acts as local). | read-only | ✓ |
| `EMBEDDING_PROVIDER` | No | `ollama` | `ollama` | Only provider implemented. | read-only | ✓ |
| `EMBEDDING_MODEL` | With embeddings | unset | model name | Installed by the operator; never downloaded by the app. | read-only | ✓ |
| `EMBEDDING_DIMENSIONS` | With embeddings | unset | 8–8192 | Must match the model; other lengths are rejected. | read-only | ✓ |
| `EMBEDDING_VERSION` | No | `1` | integer | Bump to re-index with the same model. | read-only | ✓ |
| `EMBEDDING_OLLAMA_URL` | No | `OLLAMA_BASE_URL` | URL | Embedding endpoint (loopback / private only). | read-only | ✓ |
| `EMBEDDING_BATCH_SIZE` | No | `16` | 0–256 | Records embedded per minute; 0 disables background indexing. | read-only | ✓ |
| `VECTOR_STORAGE` | No | `postgres` | `postgres` \| `pgvector` \| `disabled` | Exact search on `REAL[]`; pgvector only if the extension is installed. | read-only | ✓ |
| `SEMANTIC_SEARCH_ENABLED` | No | `true` | boolean | Use vectors for search and suggestions when available. | ✓ | — |
| `SEMANTIC_EVIDENCE_MIN_SIMILARITY` / `SEMANTIC_DUPLICATE_MIN_SIMILARITY` / `SEMANTIC_SEARCH_MIN_SIMILARITY` | No | `0.55` / `0.92` / `0.30` | 0–1 | Separate thresholds per use. | ✓ | — |

### Resume Store artifact storage

`FILE_STORAGE` = `database` (default) | `filesystem` | `object` applies to
uploaded resumes and saved resume artifacts ([RESUME_STORE](../architecture/RESUME_STORE.md)).

| Variable | Required | Default | Format | Purpose | UI | Restart |
|---|---|---|---|---|---|---|
| `OBJECT_STORAGE_ENDPOINT` | With `object` | unset | `https://<ns>.compat.objectstorage.<region>.oraclecloud.com` | S3-compatible API origin (no path). | read-only | ✓ |
| `OBJECT_STORAGE_BUCKET` | With `object` | unset | bucket name | **Private** bucket; never public, no pre-authenticated requests. | read-only | ✓ |
| `OBJECT_STORAGE_REGION` | With `object` | unset | e.g. `ap-mumbai-1` | Signing region. | read-only | ✓ |
| `OBJECT_STORAGE_ACCESS_KEY_ID` | With `object` | unset | secret | Customer secret key id of a user limited to the bucket. | read-only (masked) | ✓ |
| `OBJECT_STORAGE_SECRET_ACCESS_KEY` | With `object` | unset | secret | Never shown or logged. | read-only (masked) | ✓ |

### Deployment profile and resource limits

See [CLOUD_LIGHTWEIGHT](CLOUD_LIGHTWEIGHT.md) and
[CONFIGURATION_ARCHITECTURE](../architecture/CONFIGURATION_ARCHITECTURE.md).
A profile only supplies defaults; an explicit variable always wins.

| Variable | Required | Default | Format | Purpose | UI | Restart |
|---|---|---|---|---|---|---|
| `DEPLOYMENT_PROFILE` | No | unset (previous behaviour) | `local_development` \| `cloud_lightweight` \| `cloud_external_ai` \| `portable_compute` | Labels the deployment and supplies the defaults below. Unknown values are ignored with a warning. | read-only | ✓ |
| `AI_EXECUTION_ENABLED` | No | `true`; `false` with `cloud_lightweight` | boolean | **Hard AI switch.** `false` = no Ollama call, no worker task, no online provider request, no Ollama probe, whatever `AI_ENABLED`, routes or consents say. Environment only. | read-only | ✓ |
| `DATABASE_MAX_CONNECTIONS` | No | `10`; `5` with the cloud profiles | 1–100 | PostgreSQL pool size of this backend. Idle connections close after 5 minutes. | read-only | ✓ |
| `DISCOVERY_MAX_CONCURRENT_SOURCES` | No | `0`; `3` with the cloud profiles | 0–64 | Job feeds fetched at once in one search (`0` = all enabled sources). | read-only | ✓ |
| `TOKIO_WORKER_THREADS` | No | CPU cores | integer | Read by the Tokio runtime at startup; `2` is enough on a 2 GB VM. | read-only | ✓ |

### AI: execution and routing

`AI_EXECUTION` and `AI_ROUTING_POLICY` are separate settings:

- **`AI_EXECUTION`** decides **where** model calls run. `direct` means this
  backend calls `OLLAMA_BASE_URL`. `workers` means every call becomes an
  `ai_tasks` row, executed by an authenticated worker.
- **`AI_ROUTING_POLICY`** decides **which worker** runs a task. It applies
  only when `AI_EXECUTION=workers` and is ignored in `direct` mode.

| `AI_ROUTING_POLICY` | Behaviour |
|---|---|
| `any_available` (default) | The first idle worker that has the model. |
| `local_only` | Only `kind=local` workers. Tasks wait when none is online. |
| `cloud_only` | Only `kind=cloud` workers. Tasks wait when none is online. |
| `local_preferred` | A local worker first; a cloud worker when no local worker is available. |
| `cloud_preferred` | A cloud worker first; a local worker when no cloud worker is available. |

The environment value is the default. The live policy, preferred worker and
preferred model are changed in Operations and stored in `ai_settings`.

| Variable | Required | Default | Format | Purpose | UI | Restart |
|---|---|---|---|---|---|---|
| `AI_ENABLED` | No | `true` | boolean | Master switch. Off means rules-only everywhere and no AI work is queued. | ✓ | — |
| `AI_EXECUTION` | No | `direct` | `direct` \| `workers` | Where Ollama calls run (see above). | ✓ | — |
| `OLLAMA_MODEL` | No | unset (AI off) | model name as in `ollama list` | Model for analysis and resumes. | ✓ | — |
| `OLLAMA_BASE_URL` | No | `http://localhost:11434` | URL | Ollama for `direct` mode. Keep it private. | — | ✓ |
| `OLLAMA_TIMEOUT_SECONDS` | No | `300` | 10–3600 | Per-request timeout. | ✓ | — |
| `OLLAMA_NUM_CTX`, `OLLAMA_NUM_PREDICT`, `OLLAMA_KEEP_ALIVE` | No | `8192`, `768`, Ollama default | see `.env.example` | Model tuning. | — | ✓ |
| `OLLAMA_MAX_ANALYSES_PER_RUN` | No | `40` | 1–1000 | Search-queued analyses per worker pass. | ✓ | — |
| `ANALYSIS_RULES_PRESCORE` | No | `true` | boolean | Rules-only score for jobs beyond the AI cap. | ✓ | — |
| `ANALYSIS_AI_BACKFILL` | No | `true` | boolean | Upgrade rules-only scores with AI when the queue is idle. | ✓ | — |
| `AI_ROUTING_POLICY` | No | `any_available` | one of the 5 policies | Default worker routing (workers mode). | Operations | — |
| `AI_PREFERRED_WORKER`, `AI_PREFERRED_MODEL` | No | unset | worker id / model | Routing defaults. | Operations | — |
| `AI_ALLOWED_WORKERS` | No | all | comma list | Restricts routing to these workers. | — | ✓ |
| `AI_TASK_TIMEOUT_SECONDS` | No | `OLLAMA_TIMEOUT_SECONDS` | 10–3600 | Per-attempt timeout on a worker. | ✓ | — |
| `AI_TASK_MAX_ATTEMPTS` | No | `3` | 1–10 | Attempts per task. | ✓ | — |
| `AI_MAX_PENDING_TASKS` | No | `200` | 10–10000 | Workers mode: new AI work is skipped (rules-only result) while this many tasks wait, so an offline node cannot build a runaway queue. | ✓ | — |
| `ONLINE_AI_ENABLED` | No | `false` | boolean | Kill switch for all online AI providers ([AI_GATEWAY.md](../ai/AI_GATEWAY.md)). | ✓ | — |
| `AI_MONTHLY_BUDGET_USD`, `AI_USER_MONTHLY_BUDGET_USD` | No | `20`, `5` | whole USD | Monthly online AI budgets (backend, default per user). | ✓ | — |
| `OLLAMA_DIRECT_KIND` | No | `local` | `local` \| `cloud` | Where direct-mode Ollama runs (for strict local/Oracle routes). | ✓ | — |
| `AI_CREDENTIALS_KEY` | To store provider keys | unset | 64 hex (secret) | AES-256-GCM key for provider API keys stored in the UI. | — | ✓ |
| `GEMINI_API_KEY`, `OPENAI_API_KEY`, `ANTHROPIC_API_KEY` | No | unset | secret | Environment alternative to stored provider keys. | — | ✓ |
| `AI_WORKERS` | No | unset | `id:cloud\|local:secret,…` (secrets 32+ chars) | Environment-provisioned worker credentials. Workers can also be provisioned in the UI (only a hash is stored). | — (UI provisions others) | ✓ |

### Discovery, sources and applications

| Variable | Required | Default | Format | Purpose | UI | Restart |
|---|---|---|---|---|---|---|
| `DISCOVERY_ENABLED` | No | `true` | boolean | Automated discovery for every enabled user. | ✓ | — |
| `DISCOVERY_TIMES` | No | `08:00,20:00` | `HH:MM` list, IST | Discovery slots. | ✓ | — |
| `ADZUNA_APP_ID`, `ADZUNA_APP_KEY` | For Adzuna | unset | secret | Adzuna India feed. | — | ✓ |
| `ADZUNA_COUNTRY` | No | `in` | two-letter code | Adzuna country. | — | ✓ |
| `JOOBLE_API_KEY` | For Jooble | unset | secret | Jooble feed. | — | ✓ |
| `JOOBLE_API_URL` | No | `https://jooble.org/api` | https URL | Only if Jooble names another host. | — | ✓ |
| `WEB_DISCOVERY_ENABLED`, `ATS_DISCOVERY_ENABLED`, `CAREER_CRAWL_ENABLED` | No | `true` | boolean | Internet discovery layers ([SOURCE_COVERAGE.md](../discovery/SOURCE_COVERAGE.md)). | ✓ | — |
| `WEB_SEARCH_MAX_QUERIES_PER_RUN`, `WEB_SEARCH_PAGES_PER_QUERY` | No | `8`, `2` | 0–50, 1–5 | Search requests per run. | ✓ | — |
| `BRAVE_DAILY_QUERY_LIMIT` | No | `30` | 0–10000 | Hard daily cap for Brave (billed per request after the monthly credit). | ✓ | — |
| `WEB_PAGES_PER_RUN`, `ATS_BOARDS_PER_RUN`, `CAREER_SITES_PER_RUN`, `CAREER_PAGES_PER_SITE` | No | `40`, `12`, `5`, `10` | see UI | Crawl and sync budgets per run. | ✓ | — |
| `BRAVE_SEARCH_API_KEY` | For web search | unset | secret | Brave Search API key. | — | ✓ |
| `SEARXNG_URL` | No | unset | URL of your own instance | Self-hosted SearXNG (`format=json`). | — | ✓ |
| `SEARXNG_DAILY_QUERY_LIMIT` | No | `500` | integer | Daily cap for SearXNG (tried first). | ✓ | — |
| `BRAVE_SEARCH_ENABLED` | No | `false` | boolean | Brave is used only when this is on **and** a key is set (a key alone no longer enables it). Fallback after SearXNG. | ✓ | — |
| `BRAVE_MONTHLY_QUERY_LIMIT` | No | `300` | 0–1000000 | Calendar-month cap for Brave (all users). | ✓ | — |
| `BRAVE_MAX_REQUESTS_PER_RUN` | No | `5` | 0–50 | Brave requests per discovery run. | ✓ | — |
| `BRAVE_PRICE_PER_1000_USD` | No | unset | decimal | Your plan's price; only used to show an estimate next to recorded usage. | ✓ | — |
| `AUTO_PREPARE_ON_INTEREST` | No | `true` | boolean | **Instance default.** Each user can override it in Account (`user_settings`). | ✓ | — |

### AI worker (`worker.env`, not the backend)

| Variable | Purpose |
|---|---|
| `WORKER_API_URL` | Backend URL (HTTPS, or `http://127.0.0.1:3000` on the VM itself). |
| `WORKER_ID`, `WORKER_SECRET` | Machine identity, separate from user accounts. It comes from `AI_WORKERS` or from Operations → Configuration → Worker credentials, where the secret is shown once. |
| `WORKER_OLLAMA_URL` | Local Ollama. The worker only makes outbound connections. |
| `WORKER_MAX_CONCURRENT`, `WORKER_POLL_SECONDS`, `WORKER_ENV_FILE` | Worker tuning. |
| `WORKER_SECRET_FILE` | Read the secret from a file (Docker secret) instead of `WORKER_SECRET`. |
| `WORKER_TASK_TYPES` | Purposes the node accepts: `jd_analysis`, `resume`, `resume_import`, `general` (empty = all). Enforced by the backend's claim query. |
| `WORKER_MODELS` | Models to advertise (must be installed; empty = all installed). |
| `WORKER_LABEL`, `WORKER_HARDWARE_PROFILE`, `WORKER_GPU` | Display-only capabilities on the Operations page. |
| `WORKER_HEALTH_FILE` | File written after each accepted heartbeat (container health check). |
| `WORKER_ALLOW_HTTP` | `true` allows `http://` to a non-localhost backend. **Local development compose only.** |

Docker compute nodes add Ollama container settings (`OLLAMA_CPU_LIMIT`,
`OLLAMA_MEMORY_LIMIT`, `OLLAMA_NUM_PARALLEL`, `COMPUTE_GPU`, …), documented in
[deployment/compute-node/.env.example](../../deployment/compute-node/.env.example).

### Frontend (Vite, build time, **public**)

| Variable | Purpose |
|---|---|
| `VITE_BACKENDS`, `VITE_DEFAULT_BACKEND` | Explicit backends ([environments.md](environments.md)). More can be added at runtime in Operations; they are stored in that browser only. |
| `VITE_API_BASE_URL` | Single-backend shorthand. Empty means same origin. |

The frontend never holds secrets. It uses no tokens: sign-in uses an
HttpOnly cookie, and the CSRF token stays in memory only.

## Removed / stale variables

| Variable | Status |
|---|---|
| `APP_API_TOKEN` | Removed in Milestone 5.1 (per-user accounts). Ignored. |
| `ANTHROPIC_API_KEY`, `ANTHROPIC_MODEL` | No longer read by any code. |

## Example (local development, placeholders)

```dotenv
APP_HOST=127.0.0.1
APP_PORT=3000
RUST_LOG=info
DATABASE_URL=postgres://<user>:<password>@localhost:5432/job_search_os
OLLAMA_BASE_URL=http://localhost:11434
OLLAMA_MODEL=<model-name-from-ollama-list>
# First start only; remove after creating the administrator:
SETUP_TOKEN=<openssl rand -hex 32>
```
