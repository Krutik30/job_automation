# Configuration architecture

How Job Search OS separates *which backend a browser uses*, *where a backend
may run AI* and *how a server is deployed*, and where each kind of setting
lives. Operational guide: [CLOUD_LIGHTWEIGHT](../deployment/CLOUD_LIGHTWEIGHT.md).
Variable reference: [ENVIRONMENT_VARIABLES](../deployment/ENVIRONMENT_VARIABLES.md).

## Principle: backend selection ⟂ AI execution

```text
Browser ──(VITE_BACKENDS / browser list)──▶ Backend A ──▶ its PostgreSQL
                                                  │
                                                  └─ AI policy of A: switch, route, workers, providers
```

- The frontend chooses a backend. Switching reloads the page; nothing is
  copied, merged or migrated, and the frontend never sends AI settings.
- Each backend owns its AI configuration. A phone, a laptop and a desktop
  using the same backend get the same AI behaviour.
- A backend cannot use a browser's local services. Laptop AI with a cloud
  backend is only possible through an authenticated compute node that
  connects outbound ([decision 0002](../decisions/0002-portable-compute-nodes.md)).

## Layers

| Layer | Where | Who changes it | Code |
|---|---|---|---|
| Frontend connection | Vite build (`VITE_BACKENDS`, `VITE_DEFAULT_BACKEND`, `VITE_API_BASE_URL`) + browser storage (names, URLs) | The user, per browser | `frontend/src/api/config.ts` |
| Backend environment | `/etc/job-search-os/backend.env` / `backend/.env` | Operator; restart | `std::env`, `config::deployment` |
| Runtime settings | `app_settings` (whitelisted keys) | Administrators, Operations → Configuration | `config::settings` |
| AI providers and routes | `ai_providers` (keys encrypted), `ai_task_routes` | Administrators, Operations → AI Providers | `ai::gateway` |
| Per-user AI consent and limits | per-user rows | The user (Account) / administrators (limits) | `ai::gateway` |

Server secrets never enter Vite variables, API responses or logs. Secret
settings are reported only as "configured".

## Deployment profile and the AI switch

`backend/src/config/deployment.rs`:

- `DEPLOYMENT_PROFILE` — `local_development | cloud_lightweight |
  cloud_external_ai | portable_compute`, or unset. Supplies defaults for
  `AI_EXECUTION_ENABLED`, `DATABASE_MAX_CONNECTIONS` and
  `DISCOVERY_MAX_CONCURRENT_SOURCES`; explicit variables win.
- `AI_EXECUTION_ENABLED` — environment-only hard switch, deliberately not a
  UI setting so a browser session can never enable AI on a server that must
  not run it. `AI_ENABLED` (UI) remains the softer, runtime switch;
  both must allow AI.
- `resolve(lookup)` is pure and unit-tested; `warnings(lookup)` produces the
  startup warnings.

Enforcement points (all check the same function):

| Point | Effect when off |
|---|---|
| `jobs::ollama::config()` | `None` → every feature takes its rules/manual path |
| `ai::gateway::execute_once` | refuses before planning targets |
| `ai::gateway::online_configured` | false → online providers unused |
| `ai::dispatch_with_policy` | no `ai_tasks` row is created |
| `jobs::ollama::status` / `GET /ai/status` | no connection attempt |

## Resource controls

| Control | Variable | Default |
|---|---|---|
| API worker threads | `TOKIO_WORKER_THREADS` (read by Tokio) | CPU cores |
| PostgreSQL pool | `DATABASE_MAX_CONNECTIONS` (1–100), idle connections closed after 5 min | 10; 5 on cloud profiles |
| Feed concurrency per search | `DISCOVERY_MAX_CONCURRENT_SOURCES` (0–64, 0 = unbounded) | 0; 3 on cloud profiles |
| Web page crawling | fixed `PAGE_CONCURRENCY` | 4 |
| AI queue | `AI_MAX_PENDING_TASKS` | 200 |
| Discovery | `DISCOVERY_TIMES`, per-run budgets | twice daily |

## System information endpoints

| Endpoint | Access | Content |
|---|---|---|
| `GET /health` | public | name, version, deployment label |
| `GET /ready` | public | database connected, AI execution mode and switch, workers online, leader |
| `GET /system` | signed in | deployment, database label/name/id, AI mode, policy, availability, worker ids, `ai_execution_enabled`, `online_ai_enabled`, `deployment_profile` (id, label, summary) |
| `GET /system/diagnostics` | administrators | resolved profile; measured DB connectivity, round trip, pool, size; AI state; scheduler leader, last cycle, running searches, waiting analyses; storage writability; Linux `/proc` memory |

Diagnostics never return connection strings, hosts, keys, user identities
or career data. Each live value is `{ "value": …, "source": "measured" }`
so the UI can label it; configured values are plain. Values that cannot be
read are `null`, never estimated.

## Frontend

- **System configuration** page (`#/system`, all users): backend
  connection (the existing `BackendPanel`), AI execution, deployment
  profile, diagnostics (administrators only; others see an explanation),
  and where settings live. It changes no server-wide setting.
- Operations keeps the administrator tools (workers, configuration,
  providers, usage) and links to System configuration.
- A backend that predates these fields is treated as "AI enabled, profile
  not reported" (fields are optional in practice).

## Backward compatibility

- No database migration. With no new variable set, behaviour is unchanged
  (pool 10, unbounded feed concurrency, AI as configured).
- Pool idle timeout (5 min) and `min_connections(0)` are the only changes
  that apply to every deployment; both only release idle connections.
- `REQUIRE_LOCAL_DATABASE` remains the only hard database guard; profiles
  never redirect a backend to a different database.
