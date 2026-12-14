# Compute Node Troubleshooting

Start with `.\scripts\status.ps1` (Windows) or `sh ./scripts/status.sh`
(Linux): it shows container health, installed models, GPU visibility and the
last worker log lines.

| Symptom | Likely cause | Fix |
|---|---|---|
| `start` says *Missing .env* or *Missing secrets/worker_secret* | Setup step skipped | Copy `.env.example` to `.env`; put the secret (one line) in `secrets/worker_secret`. |
| Worker log: `Configuration error: WORKER_API_URL must use https://` | `http://` address for a remote backend | Use the backend's `https://` API address. |
| Worker log: `Heartbeat rejected: HTTP 401` | Wrong id or secret, or the credential was revoked/re-keyed | Re-key the worker in Operations → Configuration → Worker credentials and update `secrets/worker_secret`, then `start` again. |
| Worker log: `Heartbeat failed: … dns error` / `connection refused` | No route to the backend | Check `WORKER_API_URL` in a browser on this machine (`…/api/v1/health`); check proxy/firewall for outbound HTTPS. |
| Operations shows the node **Online** but it never runs tasks | The requested model is not advertised; task type filtered out; the routing policy excludes `local` workers; the node is disabled; AI is paused | Compare the model in Configuration with *Models* on the node card; check *Accepts*; use `local_only`, `local_preferred` or `any_available`; enable the node; resume AI. |
| Node card says *None of WORKER_MODELS … is installed* | Models not downloaded | Run `pull-models`. Names must match `ollama list` exactly (e.g. `qwen2.5:7b`). |
| `worker` container **unhealthy** | No accepted heartbeat for 90 s | See the 401/network rows above; `docker compose logs worker`. |
| `ollama` container **unhealthy** or restarting | Out of memory or a broken image | Lower `OLLAMA_MEMORY_LIMIT`/model size, check `docker compose logs ollama`, run `update`. |
| Tasks fail with *Ollama did not answer within N s* | Model too large or slow for this machine | Use a smaller model or lower concurrency (see HARDWARE.md); an administrator can raise the worker task timeout. |
| `nvidia-smi failed` in status / GPU not used | GPU not passed through | Linux: install the NVIDIA Container Toolkit and restart Docker. Windows: update the NVIDIA driver and Docker Desktop, enable the WSL2 backend. Confirm `COMPUTE_GPU=nvidia`. |
| Docker Desktop: containers stop when Windows sleeps | Host sleep | Disable sleep while the node should work; tasks in progress are re-queued automatically. |
| Disk full | Many/large models | `docker compose exec ollama ollama rm <model>`; move models with `OLLAMA_MODELS_DIR`. |
| Build fails at `cargo build` | Old Docker without BuildKit, or no internet for crates | Update Docker (BuildKit is the default); allow outbound HTTPS to crates.io during the build. |

## What happens when the node goes away

- **Graceful stop** (`stop`, Ctrl+C, Windows shutdown with Docker stopping
  containers): the worker stops claiming, waits up to 30 s for running tasks,
  then hands the rest back to the queue for another node.
- **Crash, power loss, network loss**: the backend stops receiving heartbeats;
  task leases (90 s, extended while heartbeats arrive) expire and the leader
  backend re-queues them up to the task's retry limit. Results that arrive
  after a lease was lost are rejected, so a task is never applied twice.
- No application data lives on the node, so nothing needs to be restored.

## Logs

```powershell
docker compose logs -f worker
```
```powershell
docker compose logs -f ollama
```
The worker never logs prompts, results or secrets — only task ids and errors.
