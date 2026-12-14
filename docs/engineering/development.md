# Development Setup

## 1. Prerequisites

| Tool | Notes |
|---|---|
| Rust + Cargo | Edition 2024 crate → Rust 1.85 or newer. |
| Node.js + npm | A version supported by Vite 8 (see the Vite documentation). |
| PostgreSQL | 13 or newer (migrations use the built-in `gen_random_uuid()`). |
| Ollama | Optional. Needed for AI fit analysis, AI resume tailoring and resume record extraction. |
| Git | |

Docker is not required.

## 2. Environment configuration

```powershell
cd backend
Copy-Item .env.example .env
```

| Variable | Required | Default | Purpose |
|---|---|---|---|
| `DATABASE_URL` | yes | — | `postgres://USER:PASSWORD@localhost:5432/job_search_os` |
| `APP_HOST` | no | `127.0.0.1` | Keep on localhost (no authentication). |
| `APP_PORT` | no | `3000` | The Vite proxy expects 3000. |
| `APP_NAME`, `APP_ENV` | no | | Informational. |
| `RUST_LOG` | no | `info` | Log filter. |
| `OLLAMA_MODEL` | no | empty | Model name exactly as in `ollama list`. Empty = AI disabled (rules fallbacks). |
| `OLLAMA_BASE_URL` | no | `http://localhost:11434` | |
| `OLLAMA_TIMEOUT_SECONDS` | no | `300` | Per request, 10–3600. |
| `OLLAMA_NUM_CTX` | no | `8192` | Context window, 2048–131072. |
| `OLLAMA_MAX_ANALYSES_PER_RUN` | no | `40` | Jobs analyzed after one search. |

`.env` is git-ignored; never commit it.

## 3. PostgreSQL

Create a database and a user, for example in `psql`:

```sql
CREATE DATABASE job_search_os;
```

Put the credentials in `DATABASE_URL`. The backend applies pending migrations
automatically on startup.

## 4. Ollama (optional)

1. Install Ollama and start it (`ollama serve`, or the desktop app).
2. Pull a model, e.g. `ollama pull qwen2.5:7b`.
3. Set `OLLAMA_MODEL` to the exact name shown by `ollama list` and restart the
   backend. `GET /api/v1/ai/status` (and the Job Inbox badge) shows whether the
   model is reachable.

CPU-only machines may need a larger `OLLAMA_TIMEOUT_SECONDS` or a smaller
model.

## 5. Run the application

Backend:

```powershell
cd backend
cargo run
```

http://127.0.0.1:3000 — health `GET /api/v1/health`, readiness `GET /api/v1/ready`.

Frontend (second terminal):

```powershell
cd frontend
npm install
npm run dev
```

http://localhost:5173 (Vite proxies `/api` to port 3000).

`scripts/dev.ps1` opens both in separate PowerShell windows.

## 6. Database migrations

- Files: `backend/migrations/<YYYYMMDDNNNN>_<description>.sql`.
- Applied automatically at startup (`sqlx::migrate!`), in filename order.
- **Never edit an applied migration** (SQLx checksums would fail at startup);
  add a new one.
- Keep migrations additive: no `DROP` of user data; new columns with defaults.

Current migrations: see the table in `docs/architecture/architecture.md` §4. Milestone 1
adds `202612090001_job_search_profiles.sql` (new tables
`job_search_profiles`, `job_search_profile_matches`; nullable `profile_id`,
`profile_name`, `criteria` on `job_search_runs`). Nothing is removed or
rewritten.

To apply manually without starting the app you can use `sqlx-cli`
(`cargo install sqlx-cli`, then `sqlx migrate run` in `backend/`), but this is
optional.

## 7. Local verification commands

The code in this repository is written and reviewed statically; build and test
it locally:

```powershell
cd backend
cargo fmt --check
cargo check --all-targets
cargo clippy --all-targets -- -D warnings
cargo test                      # unit tests + mock-server tests; DB tests skip without DATABASE_URL
$env:DATABASE_URL="postgres://..." ; cargo test   # include database-backed tests
cargo test --test search_profiles_test           # Milestone 1 (needs DATABASE_URL)
cargo test --test resume_test
cargo test --test feed_search_test
cargo test --lib -- catalog locations recruitee workable patch   # Milestone 2 unit tests

cd ../frontend
npm install
npm run build                   # tsc -b && vite build
npm run lint                    # oxlint
```

Milestone 2 adds migration `202612110001_job_source_settings.sql` (applied at
startup). Mobile/PWA checks: [mobile-pwa.md](../frontend/mobile-pwa.md) (`npm run preview`,
DevTools → Application). Phone access on a trusted LAN: `npm run dev -- --host`
(see the security note there).

Database-backed tests create rows tagged `resume-test` / `zz-test-*` and remove
them. `search_profiles_test` creates a run row, so it fails if another search
is running in the same database at that moment.

## 8. Development workflow

1. Read the relevant `docs/*.md` and the module's doc comments.
2. Schema change → new migration file; update `docs/architecture/architecture.md` §4 and the
   feature document.
3. New endpoint → route in `backend/src/lib.rs`, handler in `backend/src/api/`,
   client in `frontend/src/api/`; update the feature document's API section and
   the README endpoint overview.
4. Add unit tests next to the code (`#[cfg(test)]`) and integration tests in
   `backend/tests/`.
5. Run the commands in §7.

## 9. Troubleshooting

| Symptom | Check |
|---|---|
| Backend exits with "DATABASE_URL is missing" | `backend/.env` exists and sets `DATABASE_URL`. |
| "Failed to execute database migrations" | An applied migration file was edited, or PostgreSQL is older than 13. Restore the file; add a new migration instead. |
| Jobs stay "AI pending" | `OLLAMA_MODEL` empty, Ollama not running, or model not pulled — see the AI badge / `GET /api/v1/ai/status`. Also check that the career profile has skills, experience or projects. |
| Ollama timeouts | Raise `OLLAMA_TIMEOUT_SECONDS` or use a smaller model. |
| A source shows `invalid_response` | The feed format changed; see `docs/discovery/job-discovery.md` §9. |
| "A search is already running" | Only one search runs at a time; wait for it (runs stuck longer than 15 minutes are marked failed on the next start). |
| Scheduled profile did not run | The backend must be running; the profile must be enabled and scheduled; check `next_run_at` on the profile card and the backend log. |
| Frontend shows network errors | Backend not running on port 3000, or a different `APP_PORT` (update `frontend/vite.config.ts`). |
