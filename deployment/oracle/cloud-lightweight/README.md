# Cloud Lightweight profile (Oracle VM, about 2 GB RAM)

Files for running Job Search OS on a small Oracle Cloud VM **without Ollama,
models or AI calls**. The full guide, including memory budgeting, swap and
monitoring, is [docs/deployment/CLOUD_LIGHTWEIGHT.md](../../../docs/deployment/CLOUD_LIGHTWEIGHT.md).

| File | Use |
|---|---|
| `backend.env.example` | `/etc/job-search-os/backend.env` for this profile (`DEPLOYMENT_PROFILE=cloud_lightweight`, `AI_EXECUTION_ENABLED=false`, small pools). |
| `postgres-lightweight.conf` | `conf.d/20-lightweight.conf`: smaller PostgreSQL memory settings. |
| `systemd/memory.conf` | Drop-in for `job-search-os.service`: `MemoryHigh` / `MemoryMax`. |
| `docker-compose.yml` | Optional container alternative (backend + PostgreSQL only, with memory limits). |

Everything else (install script, Caddy, backups, systemd unit) is the
standard Oracle deployment in [`../`](../README.md). Skip every Ollama and
worker step there. Nothing here changes host settings by itself: you install
each file deliberately.
