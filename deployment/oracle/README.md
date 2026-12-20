# deployment/oracle

Production deployment kit for the Oracle Cloud VM. Read
[docs/deployment/ORACLE_DEPLOYMENT.md](../../docs/deployment/ORACLE_DEPLOYMENT.md) first; it says
where each file is installed and in which order.

| Folder | Contents |
|---|---|
| `caddy/` | Reverse proxy and TLS (`Caddyfile`) |
| `systemd/` | Backend, Oracle AI worker, nightly backup service and timer |
| `postgres/` | Loopback-only and SCRAM config, `pg_hba` lines, role and database creation |
| `env/` | Templates for `/etc/job-search-os/backend.env` and `worker.env` (no real values) |
| `ollama/` | systemd drop-in that keeps Ollama on 127.0.0.1 |
| `cloud-lightweight/` | 2 GB VM without Ollama or AI: env template, PostgreSQL override, systemd memory limits, optional compose ([guide](../../docs/deployment/CLOUD_LIGHTWEIGHT.md)) |
| `scripts/` | `install.sh`, `deploy.sh` (pre-deploy backup, automatic binary rollback), `rollback.sh`, `backup.sh`, `restore.sh`, `healthcheck.sh` |

The Windows PC worker helper is in [`../windows-worker/`](../windows-worker/).
