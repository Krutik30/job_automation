# Portable AI Compute Node

Use any capable computer (Windows with Docker Desktop, or Linux with Docker
Engine) as interchangeable AI capacity for the Oracle-hosted Job Search OS.

```
 Vercel frontend ──HTTPS──▶ Oracle backend ◀──HTTPS (outbound only)── compute node
                              │   PostgreSQL (canonical data)           ├─ ai worker (no ports)
                              │   user files                            └─ Ollama (compose network only)
                              └─ AI task queue (ai_tasks)
```

- **Data stays on Oracle.** The node has no database and no user files. It
  receives only the prompt of a task it has claimed and returns the answer.
  Remove or replace the machine at any time: nothing is lost, running tasks
  return to the queue when their lease expires (or immediately on a graceful
  stop).
- **Same protocol as every worker.** It uses the existing
  `/api/v1/worker/heartbeat|claim|tasks/{id}/result|release` endpoints and
  the existing `ai_tasks` queue. No second queue, no direct database access.
- **Nothing is exposed.** No port is published. The worker connects out to
  the backend over HTTPS with its own credential (separate from user logins).

## Requirements

| | Windows | Linux |
|---|---|---|
| Container runtime | Docker Desktop 4.x with the **WSL2** backend | Docker Engine 24+ with the Compose plugin |
| NVIDIA GPU (optional) | Current NVIDIA driver on Windows; GPU support in Docker Desktop | NVIDIA driver + NVIDIA Container Toolkit |
| Disk | 10 GB for images + 5–50 GB per set of models | same |
| Network | Outbound HTTPS to the backend; nothing inbound | same |

Choose RAM, model size and concurrency with [HARDWARE.md](HARDWARE.md).

## Install (once per computer)

1. **Get the project files** onto the computer (clone or copy the repository).
2. **Create the worker credential** (an administrator, in the app):
   Operations → Configuration → *Worker credentials* → add a worker id such as
   `studio-pc`, kind **local** (any machine that is not the Oracle VM), and
   copy the secret shown once. A new computer can reuse an id (re-key it) or
   get its own; the Operations page lists each one separately.
3. **Configure the node** in `deployment/compute-node/`:
   ```powershell
   Copy-Item .env.example .env
   notepad .env
   ```
   Set `WORKER_API_URL` (the backend's HTTPS address), `WORKER_ID`,
   `WORKER_MODELS`, the hardware values, and `COMPUTE_GPU=nvidia` if the
   machine has an NVIDIA GPU. Put the secret into `secrets/worker_secret`
   (one line). On Linux: `chmod 700 secrets && chmod 644 secrets/worker_secret`.
4. **Start it**:
   ```powershell
   .\scripts\start.ps1
   ```
   Linux: `sh ./scripts/start.sh`. The first start builds the worker image
   (several minutes).
5. **Download the models** listed in `WORKER_MODELS` (large downloads):
   ```powershell
   .\scripts\pull-models.ps1
   ```
6. **Check** with `.\scripts\status.ps1` and on the Operations page: the node
   shows *Online*, its label, hardware profile, models and accepted task types.
7. **Route work to it** (administrator): with `AI_EXECUTION=workers`, a routing
   policy of `local_only`, `local_preferred` or `any_available` sends AI tasks
   to local-kind workers such as this one. Per-task AI routes (Operations →
   AI Providers) choose between Ollama and online providers independently.

The model the backend asks for (`OLLAMA_MODEL`, or the preferred model in
Operations) must be in this node's `WORKER_MODELS` and installed; otherwise
the node is online but never receives those tasks.

## Daily use

| Task | Windows | Linux |
|---|---|---|
| Start | `.\scripts\start.ps1` | `sh ./scripts/start.sh` |
| Stop (graceful, tasks handed back) | `.\scripts\stop.ps1` | `sh ./scripts/stop.sh` |
| Status, GPU and logs | `.\scripts\status.ps1` | `sh ./scripts/status.sh` |
| Add models | edit `WORKER_MODELS`, run `pull-models` | same |
| Update after pulling new project files | `.\scripts\update.ps1` | `sh ./scripts/update.sh` |

Containers restart automatically with Docker (`restart: unless-stopped`).
After a reboot or a network outage the worker reconnects on its own: it keeps
sending heartbeats every 15 s and claims work again once the backend answers.

## Moving to another computer

1. On the old computer: `stop` (or just turn it off — leases expire within
   ~90 s and tasks are re-queued).
2. On the new computer: follow *Install*. Reuse the same worker id with a new
   secret (re-key it in Operations) or create a new id.
3. Optionally revoke the old credential in Operations.

No users, profiles, jobs, resumes or applications are recreated or copied:
they live only in the Oracle database.

## Security

- The secret is read from `secrets/worker_secret` (a Docker secret), never from
  `.env` or the image. Revoking it in Operations stops the node immediately and
  returns its running tasks to the queue.
- `WORKER_API_URL` must be `https://` (plain `http://` only for localhost).
- The worker container is read-only, runs as a non-root user with all Linux
  capabilities dropped, and has a 256 MB memory limit.
- Ollama listens only on the private compose network. Do not add `ports:` to
  `docker-compose.yml`.
- A node can only claim tasks; it cannot list jobs, users or profiles. Each
  task's payload contains only the data of the user who started it.

See [TROUBLESHOOTING.md](TROUBLESHOOTING.md) when something does not work, and
[docs/deployment/COMPUTE_NODES.md](../../docs/deployment/COMPUTE_NODES.md) for
how compute nodes fit the overall architecture.
