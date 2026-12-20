# Cloud Lightweight deployment (about 2 GB RAM)

Run the API, PostgreSQL, job discovery and scheduled tasks on a small
Oracle Cloud VM **without Ollama, models or any AI call**. Every feature
that uses AI elsewhere uses its rules-only or manual path here.

Kit: [deployment/oracle/cloud-lightweight](../../deployment/oracle/cloud-lightweight/README.md).
Base procedure (users, Caddy, systemd, backups): [ORACLE_DEPLOYMENT](ORACLE_DEPLOYMENT.md).
Configuration design: [CONFIGURATION_ARCHITECTURE](../architecture/CONFIGURATION_ARCHITECTURE.md).

> Nothing in this guide changes host settings automatically. Each file is
> installed deliberately by the operator. Values are starting points, not
> measurements: check them on your VM (see *Monitoring*).

## 1. The four ways to run Job Search OS

Choosing a backend and choosing where AI runs are **independent**. The
browser picks a backend (`VITE_BACKENDS`, System configuration → Backend
connection); each backend decides for itself where AI may run.

| Mode | Frontend | Backend + database | AI |
|---|---|---|---|
| 1. Local development | Laptop | Laptop, local PostgreSQL (`REQUIRE_LOCAL_DATABASE=true` in the dev stack) | Local Ollama, optional |
| 2. Laptop + cloud backend | Laptop | OCI API, canonical OCI PostgreSQL | Whatever the cloud backend allows. The laptop's Ollama is usable **only as a compute node** (see below) |
| 3. Phone | Browser / installed PWA | OCI API | Off unless the server has a provider configured; no local model on the phone, ever |
| 4. Cloud lightweight | — | OCI: API, PostgreSQL, discovery, schedules | None (`AI_EXECUTION_ENABLED=false`) |

**Laptop Ollama with a cloud backend.** A cloud backend cannot reach
`localhost:11434` on a laptop, and Ollama must never be exposed publicly.
The implemented, secure path is the **portable compute node**
([COMPUTE_NODES](COMPUTE_NODES.md)): the worker on the laptop authenticates
with its own credential, connects *outbound* over HTTPS, claims queued AI
tasks and posts results. That requires `AI_EXECUTION_ENABLED=true` and
`AI_EXECUTION=workers` on the server, i.e. the `portable_compute` profile —
not Cloud Lightweight. There is no other laptop-to-cloud AI path, and none
is simulated.

## 2. Deployment profiles

`DEPLOYMENT_PROFILE` labels the deployment and supplies **defaults**.
Explicit variables always win; unset = behaviour from before profiles
existed. Environment only; shown read-only in the app.

| Profile | `AI_EXECUTION_ENABLED` | `DATABASE_MAX_CONNECTIONS` | `DISCOVERY_MAX_CONCURRENT_SOURCES` |
|---|---|---|---|
| *(unset)* | true | 10 | 0 (all sources at once) |
| `local_development` | true | 10 | 0 |
| `cloud_lightweight` | **false** | 5 | 3 |
| `cloud_external_ai` | true | 5 | 3 |
| `portable_compute` | true | 10 | 0 |

Startup logs the resolved values and **warns** (never refuses) about risky
combinations: an unknown profile, `cloud_lightweight` with AI enabled, a
cloud profile calling Ollama directly on the server, `portable_compute`
without workers mode, and `local_development` with a non-local database
(use `REQUIRE_LOCAL_DATABASE=true` to refuse that).

## 3. `AI_EXECUTION_ENABLED=false`

The hard switch, read from the environment only (an administrator cannot
turn it on from the browser). When false:

- `jobs::ollama::config()` returns nothing, so no feature starts an AI call;
- the AI gateway refuses every call before choosing a target (defence in depth);
- the worker dispatcher queues nothing (`ai_tasks` stays empty);
- `/ai/status` returns at once without contacting `OLLAMA_BASE_URL`;
- online providers count as not configured; no paid request is ever made;
- AI backfill never queues work (`ai_available()` is false).

What users see: rules-based job analysis and Job Fit, basic resume import,
rules-based requirement extraction in career selection, resumes built from
their own wording (still validated), and a clear message on AI-only actions
(*Draft with AI*, *Extract with AI*): "AI is switched off on this server
(AI_EXECUTION_ENABLED=false). Everything else works; use the manual or
rules-based option instead." The AI gateway, providers, consent and budget
code are unchanged and simply unused.

## 4. Install

Follow [ORACLE_DEPLOYMENT](ORACLE_DEPLOYMENT.md) with these differences:

1. **Skip** every Ollama, model and AI-worker step (no `ollama` install, no
   `ollama pull`, no `job-search-os-worker.service`).
2. Use [`backend.env.example`](../../deployment/oracle/cloud-lightweight/backend.env.example)
   from the kit as `/etc/job-search-os/backend.env`.
3. Install the PostgreSQL override
   [`postgres-lightweight.conf`](../../deployment/oracle/cloud-lightweight/postgres-lightweight.conf)
   as `conf.d/20-lightweight.conf` and restart PostgreSQL.
4. Install the systemd drop-in
   [`systemd/memory.conf`](../../deployment/oracle/cloud-lightweight/systemd/memory.conf),
   then `systemctl daemon-reload` and restart the backend.
5. **Build the backend elsewhere.** Compiling Rust needs much more than
   2 GB; build the release binary (or image) on a larger machine or in CI
   and copy it with the existing deploy script.

The database stays the canonical production PostgreSQL on the VM. Do not
create a second production database; migrations run at backend start as
usual and need no profile-specific changes.

## 5. Memory budget (2 GB VM)

Budget, not measurement — verify with *Monitoring*.

| Consumer | Budget | Controlled by |
|---|---|---|
| Kernel, systemd, sshd, Caddy, journald | ~300 MB | — |
| PostgreSQL shared buffers | 128 MB | `shared_buffers` |
| PostgreSQL backends (≈20 × 5–10 MB + `work_mem` per operation) | ~200–300 MB | `max_connections`, `work_mem` |
| Backend process | ≤ 384 MB soft / 512 MB hard | `MemoryHigh` / `MemoryMax`, `TOKIO_WORKER_THREADS`, pools |
| OS page cache (helps PostgreSQL) | the rest, ~700 MB+ | `effective_cache_size` hint |

Why the backend stays small: two Tokio worker threads, a 5-connection pool
with idle connections closed after five minutes, at most three job feeds
fetched at once and four job pages crawled at once, an AI queue that stays
empty, and no in-memory caches beyond a 30-second settings snapshot. Resume
exports and imports are bounded by the existing 8 MB upload limit.

Large work does not block requests: searches, discovery cycles, analyses and
resume generation run as background tasks; only the leader instance runs
schedulers.

### Swap

Swap is an optional **safety buffer**, not extra RAM. With swap, a short
spike slows the VM down instead of the kernel killing a process; sustained
swapping means the budget above is wrong and must be lowered. A 1–2 GB swap
file with `vm.swappiness=10` is a reasonable buffer on a 2 GB VM. The
operator creates it — this project never changes host settings. The
systemd drop-in limits the backend's swap (`MemorySwapMax=128M`) so the
backend, not PostgreSQL, is throttled first.

### Docker (optional)

[`docker-compose.yml`](../../deployment/oracle/cloud-lightweight/docker-compose.yml)
runs only the backend (512 MB `mem_limit`) and PostgreSQL (640 MB, with the
same tuning flags). Docker counts page cache towards a container's limit;
leave headroom. Never run the compose database and the systemd database as
two production databases.

## 6. Monitoring

- **In the app:** System configuration → Diagnostics (administrators).
  Shows database connectivity and round trip, pool usage, database size,
  AI state, scheduler leader, last discovery cycle, running searches,
  waiting analyses, storage, and — on Linux — backend RSS, host memory and
  swap read from `/proc`. Live values are labelled **measured**; others are
  configuration. Nothing is estimated; unavailable values show as such.
- **On the VM:** `systemctl status job-search-os` (current memory),
  `free -m`, `vmstat 5`, `journalctl -u job-search-os -p warning`, and the
  existing `deployment/oracle/scripts/healthcheck.sh`.
- `/api/v1/ready` (public) reports database connectivity, the AI switch and
  whether this instance is the leader; it does not depend on AI.

## 7. Shutdown and recovery

Unchanged and profile-independent: SIGTERM lets in-flight requests finish
(30 s), the leader's advisory lock is released with its connection, and on
the next start the leader marks interrupted searches, discovery cycles and
resume generations as failed so they can be retried. With AI disabled
there are no worker leases to recover. A missed discovery slot runs once
after a restart.

## 8. Moving to AI later

| Goal | Change |
|---|---|
| Online providers | `DEPLOYMENT_PROFILE=cloud_external_ai`, `AI_EXECUTION_ENABLED=true`, `AI_CREDENTIALS_KEY`; then enable providers and `ONLINE_AI_ENABLED` in Operations. Users still need to consent; budgets apply. |
| Laptop or PC as AI | `DEPLOYMENT_PROFILE=portable_compute`, `AI_EXECUTION_ENABLED=true`, `AI_EXECUTION=workers`, `OLLAMA_MODEL`; provision a compute node. |

## 9. Manual verification checklist

Not executed as part of the change that introduced this profile — run it on
the VM:

1. Start the backend; the log shows `Deployment profile profile=cloud_lightweight ai_execution_enabled=false`.
2. `curl -s 127.0.0.1:3000/api/v1/ready` → `"ai_execution_enabled":false`, `"database":"connected"`.
3. `ss -ltnp | grep 11434` → nothing (no Ollama).
4. In the app: System configuration shows *AI is disabled on this server*; Diagnostics shows **measured** values.
5. Run discovery; jobs get rules-based Job Fit.
6. *Draft with AI* shows the AI-disabled message; *Basic extraction* works.
7. `SELECT count(*) FROM ai_tasks WHERE created_at > now() - interval '1 hour';` → 0.

## 10. Resume files and discovery on this profile

- Saved resume artifacts: prefer `FILE_STORAGE=object` (private OCI bucket)
  so files do not grow the database or the VM disk; see
  [RESUME_STORE](../architecture/RESUME_STORE.md).
- Discovery stays HTTP-only. Browser rendering (Playwright) is not part of
  the application; if ever added it must run on a separate compute
  environment, never on this VM ([DISCOVERY_ENGINE](../discovery/DISCOVERY_ENGINE.md) §5).
- Brave Search is off unless `BRAVE_SEARCH_ENABLED=true`, with daily, monthly
  and per-run caps; SearXNG, if you run one, should be on another host.

## 11. Intelligence and embeddings on this profile

`AI_EXECUTION_ENABLED=false` makes the effective intelligence mode
`rules_only`. Leave `EMBEDDING_EXECUTION=disabled` (the default): no embedding
model is initialised or downloaded, the indexer stays idle, and searches use
words. A phone using this backend never triggers model or embedding work.

## Limitations

- Memory figures are starting points; the right values depend on data
  volume and usage.
- `DISCOVERY_MAX_CONCURRENT_SOURCES` bounds feed fetching; internet
  discovery (ATS boards, career pages, web search) is bounded by its own
  per-run budgets and a fixed page concurrency of 4.
- Diagnostics read memory from `/proc` (Linux only); in containers they
  show the container's view.
