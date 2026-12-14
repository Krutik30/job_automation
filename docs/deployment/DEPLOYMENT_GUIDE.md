# Deployment Guide

## 0. Deployment model (read first)

This is a **single-user, local-first application with no authentication**.
The supported "deployment" is running it on your own computer, bound to
`127.0.0.1`. There is no Dockerfile, CI pipeline, reverse-proxy config,
process-manager unit or hosting configuration in the repository.

Running it on a server reachable by other people is **not safe** until
authentication, CORS/origin controls and TLS are added (see
[SECURITY_DOCUMENTATION.md](../security/SECURITY_DOCUMENTATION.md) and
[DEVELOPMENT_ROADMAP.md](../engineering/DEVELOPMENT_ROADMAP.md) tasks SEC-01…SEC-03).

## 1. Production requirements (local install)

| Component | Requirement |
|---|---|
| OS | Windows, macOS or Linux |
| PostgreSQL | 13+, local, with a dedicated database |
| Backend | Release build of `backend` (Rust 1.85+ to build) |
| Frontend | Static bundle from `npm run build` |
| Ollama | Optional; a model that fits in RAM/VRAM |
| Network | Outbound HTTPS to job feeds (remotive.com, jobicy.com, remoteok.com, boards-api.greenhouse.io, api.lever.co, api.ashbyhq.com) — see [API_DOCUMENTATION.md §9](../backend/API_DOCUMENTATION.md) |

## 2. Build

```powershell
cd backend
cargo build --release          # backend\target\release\job-search-os-backend(.exe)

cd ..\frontend
npm ci
npm run build                  # frontend\dist\
```

Migrations are embedded into the binary at compile time
(`sqlx::migrate!("./migrations")`), so the binary does not need the
`migrations/` folder at runtime.

## 3. Serving the frontend

**Gap:** the backend does **not** serve static files, and the frontend calls
the relative path `/api/v1` with no configurable base URL. In development the
Vite dev server proxies `/api`. For a "production-like" local run you need
one origin that serves both:

- Simplest (works today): `npm run preview` in `frontend/` — Vite preview
  re-uses the `server.proxy` setting, so `/api` is proxied to port 3000.
  Serves on port 4173 by default.
- Or a local reverse proxy (Caddy/nginx) serving `frontend/dist` and
  forwarding `/api/` to `127.0.0.1:3000`.
- Recommended code change (roadmap ARCH-03): serve `frontend/dist` from Axum
  with `tower-http`'s `ServeDir`, giving a single process and port.

Example Caddyfile (not in repo; for illustration):

```
localhost:8080 {
    root * C:/path/to/frontend/dist
    file_server
    reverse_proxy /api/* 127.0.0.1:3000
}
```

## 4. Environment configuration

Set the variables in [ENVIRONMENT_VARIABLES.md](ENVIRONMENT_VARIABLES.md) in
`backend/.env` next to where the binary is started (dotenv searches the
current directory and parents) or as real environment variables. Keep
`APP_HOST=127.0.0.1`. Set `RUST_LOG=info` (or `warn`).

## 5. Database deployment

1. Create the database (see [SETUP_AND_INSTALLATION.md](../getting-started/SETUP_AND_INSTALLATION.md#3-database)).
2. Start the backend — it applies pending migrations automatically.
3. Before upgrading to a build with new migrations, take a backup (§8).

## 6. Run as a background service (optional)

Nothing is provided. Options: Windows Task Scheduler "at log on" task running
the release binary with its working directory set to the folder holding
`.env`; `systemd --user` unit on Linux; `launchd` agent on macOS. Scheduled
search profiles only run while the backend runs.

## 7. Monitoring

- Health: `GET /api/v1/health` (process up), `GET /api/v1/ready` (DB
  reachable, `503` otherwise), `GET /api/v1/ai/status` (Ollama).
- Logs: `tracing` to stdout; HTTP requests via `TraceLayer`. Redirect stdout
  to a file if running as a service. No metrics endpoint exists.
- Background state is visible in the DB: `job_search_runs` (status,
  counters, `error`), `jobs.analysis_status/analysis_error`,
  `resume_versions.status/error`.

## 8. Backup and recovery

The database holds everything, including uploaded resume files
(`resume_imports.original_file`, BYTEA).

```powershell
pg_dump -U <user> -Fc job_search_os -f job_search_os_YYYYMMDD.dump
pg_restore -U <user> -d job_search_os --clean job_search_os_YYYYMMDD.dump
```

Store backups encrypted — they contain personal data. There are no
down-migrations: to roll back a schema upgrade, restore the pre-upgrade dump
and run the previous binary.

## 9. Upgrade procedure

1. Stop the backend (Ctrl+C — graceful shutdown).
2. Back up the database.
3. Build the new version.
4. Start the backend; check the log for "Database migrations completed".
5. Check `/ready` and the UI.

On startup the backend marks searches and resume generations left running as
failed/pending and re-queues interrupted analyses.

## 10. Production-readiness gaps

See [PROJECT_AUDIT_REPORT.md](../engineering/PROJECT_AUDIT_REPORT.md) — mainly: backend not
compiled/tested in this environment, no auth, no static serving, no CI, no
containerisation, frontend bugs in URL extraction and fit analysis.
