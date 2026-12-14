# Ollama and AI Worker Setup

This page covers Ollama execution (online providers are optional and
covered in [AI_GATEWAY.md](../ai/AI_GATEWAY.md)). Where Ollama runs is set per
backend, independently of where the backend itself runs. For a Docker-based
worker on any computer (with optional NVIDIA GPU), use the portable compute
node instead of the native setup below:
[deployment/compute-node](../../deployment/compute-node/README.md).

- **`AI_EXECUTION`** sets **where** model calls run:
  - `direct`: the backend calls `OLLAMA_BASE_URL` itself.
  - `workers`: calls become queued `ai_tasks`, executed by authenticated
    workers.
- **`AI_ROUTING_POLICY`** sets **which worker** gets a task. It applies only
  in `workers` mode.

| Policy | Behaviour |
|---|---|
| `any_available` | Any eligible worker. |
| `local_preferred` | Local workers first; a cloud worker only when no local worker is online, has the model, is allowed and has capacity. |
| `cloud_preferred` | The mirror of `local_preferred`. |
| `local_only` | **Strict.** Only local workers. When none is online, tasks wait and are never re-routed. |
| `cloud_only` | **Strict.** Only cloud workers. |

The policy is copied onto each task when it is created, so changing it
affects new tasks only.

## Option A: Local AI (Windows PC runs Ollama)

The Oracle backend and database stay on Oracle. Your PC runs the worker,
which connects **outbound** over HTTPS. It needs no inbound port, port
forward or firewall rule.

1. In the app, go to **Operations → Configuration**:
   - Set AI execution to `workers`.
   - Under **Worker credentials**, add the worker `windows-pc` with kind
     **Local PC**. Copy the secret shown; it is shown only once and only
     its hash is stored.
   - Set the routing policy to `local_only` (strict) or `local_preferred`.
2. On the PC:
   ```powershell
   ollama pull <model>          # same name as OLLAMA_MODEL / preferred model
   ```
   ```powershell
   cd backend; cargo build --release --bin ai_worker
   ```
   ```powershell
   Copy-Item worker.env.example worker.env
   ```
   Fill in `backend\worker.env`:
   ```dotenv
   WORKER_API_URL=https://api.your-domain.example   # the Oracle API host, https only
   WORKER_ID=windows-pc
   WORKER_SECRET=<secret from step 1>
   WORKER_OLLAMA_URL=http://127.0.0.1:11434
   WORKER_MAX_CONCURRENT=1
   ```
   Do **not** use the Vercel URL: worker calls go to the API host directly.
3. Run it once to try it (`cd backend; .\target\release\ai_worker.exe`).
   Then register it to start at logon:
   ```powershell
   powershell -ExecutionPolicy Bypass -File deployment\windows-worker\install-worker-task.ps1
   ```
   The script checks the config, restricts `worker.env` to your user and
   creates a restarting Scheduled Task.

Keep Ollama on its default `127.0.0.1:11434`. Never set
`OLLAMA_HOST=0.0.0.0`.

## Option B: Oracle AI (Ollama on the Oracle VM)

Two ways:

- **Workers mode (recommended):**
  1. Install Ollama on the VM and add the drop-in that keeps it on loopback:
     ```bash
     curl -fsSL https://ollama.com/install.sh | sh
     sudo install -D -m 644 deployment/oracle/ollama/override.conf /etc/systemd/system/ollama.service.d/override.conf
     sudo systemctl daemon-reload && sudo systemctl restart ollama
     ollama pull <model>
     ```
  2. In Operations → Configuration, add the worker `oracle-1` (kind
     **Cloud**) and copy the secret.
  3. Install the worker on the VM:
     ```bash
     sudo deployment/oracle/scripts/install.sh --with-worker
     ```
     Put the secret in `/etc/job-search-os/worker.env`
     (`WORKER_API_URL=http://127.0.0.1:3000`).
  4. Start it:
     ```bash
     sudo systemctl enable --now job-search-os-worker
     ```
  5. Set the policy to `cloud_only` or `cloud_preferred`.
- **Direct mode:** set AI execution to `direct` with
  `OLLAMA_BASE_URL=http://127.0.0.1:11434` in `backend.env`. It is simpler,
  with no queue or worker. Routing policies don't apply.

For Ollama on **another private Oracle machine**, run the worker on that
machine with `WORKER_API_URL=https://api.your-domain.example` (or the
backend's private VCN address over a private subnet). Ollama stays on that
machine's loopback.

## Option C: Both

Run both workers (A and B). Then pick `any_available`, `local_preferred` or
`cloud_preferred`; the strict modes still work. If the PC goes offline,
`local_preferred` moves new and waiting tasks to the cloud worker, while
`local_only` keeps them waiting.

## Worker lifecycle and safety

- **Heartbeat** every 15 s. A worker is online when its last heartbeat was
  within 45 s and it is enabled.
- **Claims** are atomic (`FOR UPDATE SKIP LOCKED`), so no task runs twice
  at the same time. Each claim gets a fresh lease token, and results are
  accepted only with the current token.
- **Lease** of 90 s, extended by heartbeats. When the worker goes offline,
  the lease expires and the task returns to `pending`, or becomes `failed`
  after `AI_TASK_MAX_ATTEMPTS`.
- **Shutdown** (Ctrl+C or SIGTERM) releases unfinished tasks without
  spending an attempt.
- **Waiting callers:** a task nobody waits for any more is cancelled, and
  the job analysis can be retried (Analyze / Retry failed). The rules-based
  score is always saved.
- **Trust:** a worker processes whichever user's tasks it claims, so run
  workers only on machines you control. Revoke a lost machine's credential
  in Operations: its running tasks go back to the queue and later results
  are rejected.
- **Retention:** prompts and responses of finished tasks are cleared after
  7 days (`ai::AI_TASK_RETENTION_DAYS`).

## Where things are configured

| Setting | In the app (admin, no restart) | Infrastructure (restart or service) |
|---|---|---|
| AI on/off, `AI_EXECUTION`, model, timeouts, retries | Operations → Configuration | Env default in `backend.env` |
| Routing policy, preferred worker, preferred model, pause | Operations | Env default `AI_ROUTING_POLICY`, … |
| Worker enable/disable, max concurrency | Operations → Overview | — |
| Worker credentials | Operations → Configuration → Worker credentials (add, rotate, revoke) | Or `AI_WORKERS` in `backend.env` + backend restart |
| `AI_ALLOWED_WORKERS`, `OLLAMA_BASE_URL` | — | `backend.env` + restart |
| Worker URL, id, secret, Ollama URL, concurrency | — | `worker.env` + worker restart |
| Ollama bind address and models | — | Ollama service (`override.conf`, `ollama pull`) |

**Operations → Overview** shows each worker's status, models, heartbeat,
running/completed/failed counts, the AI task queue (pending/running,
24-hour results), the job analyses waiting, failed tasks with Retry, and
recent tasks.
