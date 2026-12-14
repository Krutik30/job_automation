# Distributed AI Workers (Milestone 5)

> Since the AI gateway milestone, Ollama is one target of the multi-provider
> gateway ([AI_GATEWAY.md](AI_GATEWAY.md)). With the default task routes
> (`ollama_default`), everything below works unchanged.

## Two separate settings

| Setting | Question it answers | Values |
|---|---|---|
| `AI_EXECUTION` | **Where** do model calls run? | `direct` (this backend calls `OLLAMA_BASE_URL`) \| `workers` (queued `ai_tasks`, executed by workers) |
| `AI_ROUTING_POLICY` | **Which worker** runs a task? Applies only when `AI_EXECUTION=workers`. | `any_available`, `local_only`, `cloud_only`, `local_preferred`, `cloud_preferred` |

`AI_EXECUTION` (and `AI_ENABLED`, `OLLAMA_MODEL`, timeouts and retries) can
be changed by an administrator in Operations → Configuration without a
restart. The routing policy, preferred worker and preferred model are
changed in the same place and stored in `ai_settings`. Environment values
are defaults.

## Model

- **Queue of record:** `jobs.analysis_status` (unchanged). The analysis
  worker runs only on the leader instance and processes analyses as before.
- **Execution layer:** with `AI_EXECUTION=workers`, every Ollama `/api/chat`
  call (`jobs::ollama::chat` — JD analysis, Resume Studio, import extraction)
  becomes one `ai_tasks` row. An authenticated worker claims it, runs it
  against its local Ollama and posts the raw response, which the backend
  handles exactly as a direct call. `AI_EXECUTION=direct` (default) is the
  original behaviour.
- **Workers:** `src/bin/ai_worker.rs`, one per machine (`oracle-1` cloud,
  `windows-pc` local). They use only the `/api/v1/worker/*` endpoints over
  HTTPS. No database access, no inbound ports.
- **Credentials (Milestone 5.1):** a worker is provisioned in one of two ways:
  - an `AI_WORKERS` entry in the backend environment, or
  - Operations → Configuration → Worker credentials → Add worker
    (`POST /api/v1/ai/workers`). The secret is returned **once**; only its
    SHA-256 is stored in `ai_workers.secret_hash`. The same screen can rotate
    a secret or revoke it (`DELETE /api/v1/ai/workers/{id}/credentials`).
    Revoking disables the worker and puts its running tasks back in the
    queue.
- **Tenant context:** every task carries `ai_tasks.user_id`, the user whose
  request produced it (analysis of their job, their resume, their import).
  The prompt contains only that user's job and career data. A worker sees a
  prompt only while it executes the task, and never sees which user it
  belongs to.

## Lifecycle

| Step | Behaviour |
|---|---|
| Register / heartbeat | `POST /worker/heartbeat` every 15 s: models from `/api/tags`, versions, running task ids. Online = heartbeat within 45 s and enabled. |
| Claim | `POST /worker/claim {max}`: one `UPDATE … WHERE id IN (SELECT … FOR UPDATE SKIP LOCKED)`, so a task can never be claimed twice. It respects pause, worker enabled/capacity, model, allowed workers, preferred worker and policy. Each claim issues a new `lease_token`. |
| Lease | 90 s, extended by each heartbeat while running, never past `timeout + 30 s`. An expired lease → `pending` again (or `failed` after `max_attempts`). |
| Result | `POST /worker/tasks/{id}/result {lease_token, ok, status_code, response \| error, retryable}`. Accepted only with the current token; resubmitting the same result is a no-op; a stale token → 409 and the result is discarded. Retryable errors re-queue while attempts remain. |
| Release | On worker shutdown, unfinished tasks are handed back without using an attempt. |
| Dispatcher wait | The backend caller waits up to `(timeout + 30) × attempts + 120 s`, then cancels the task and reports a timeout (the job analysis can be retried). |
| Recovery | The leader's 30 s watchdog re-queues expired leases and cancels tasks nobody is waiting for. |

## Routing

| Policy | Rule |
|---|---|
| `any_available` | Any eligible worker (automatic) |
| `local_only` / `cloud_only` | Only workers of that kind; otherwise the task waits |
| `cloud_preferred` | Cloud workers first. A local worker may take the task only when no cloud worker is online, has the model, is allowed and has free capacity. |
| `local_preferred` | Mirror image |

- Preferred worker: only that worker takes the task while it is free.
  Allowed workers and model are hard constraints.
- Priority: manual analyses 10, Resume Studio/other 5, search analyses 0.
- The policy, preferred worker, allowed workers and model are copied onto the
  task at creation and never changed. Operations-page changes apply to new
  tasks only.
- Defaults come from `AI_ROUTING_POLICY`, `AI_PREFERRED_WORKER`,
  `AI_PREFERRED_MODEL`, `AI_ALLOWED_WORKERS`, `AI_TASK_TIMEOUT_SECONDS` and
  `AI_TASK_MAX_ATTEMPTS`.

## Execution independence

With no eligible worker online (or AI paused):
- Discovery and rules-based Job Fit scoring keep running.
- Manual analyses stay **queued**, shown as "Waiting for an AI worker".
- Discovered jobs get their rules score now and are upgraded later by the AI
  backfill.
- Resume Studio falls back to deterministic wording, with a warning (existing
  behaviour).
- `/ready` stays ready.

## Single instance and security

- A PostgreSQL advisory lock elects one leader that runs the discovery and
  profile schedulers, the analysis worker/watchdog and startup recovery.
  Other instances serve the API only.
- People sign in with per-user accounts: an HttpOnly session cookie plus a
  CSRF header (Milestone 5.1). The `/api/v1/ai/*` operations API needs an
  **admin** session. `/api/v1/ai/status` is open to any signed-in user.
- Worker endpoints need `X-Worker-Id` + `Authorization: Bearer <secret>`.
  The check is constant-time for env secrets and compares hashes for
  provisioned ones. A worker identity is never a user session and cannot
  call user APIs, and a user session cannot call worker APIs. Worker
  requests are rate limited to 240/min per worker id. Sign-in is limited to
  20 attempts per client and 8 per account per 15 minutes.
- CORS allows only `CORS_ALLOWED_ORIGINS`.
- Logs carry a request id; error bodies never include internal details.
- Worker secrets and URLs containing keys are never logged.

## Limits (known)

- Job analyses run one at a time on the leader (as before). Several workers
  help when analysis and Resume Studio / import calls overlap, or when one
  machine is offline; they do not yet analyse multiple jobs in parallel.
- A task whose backend caller restarted is still executed once if a worker
  already holds it; the result is discarded (wasted work, no corruption).
- The in-memory rate limiter is per instance.
