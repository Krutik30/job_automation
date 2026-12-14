# Setup and Installation

Local development setup on Windows (the project's scripts are PowerShell),
macOS or Linux. Everything runs locally; Docker is not used.

## 1. Prerequisites

| Tool | Version | Why | Verified from |
|---|---|---|---|
| Rust + Cargo | **1.85+** (crate uses `edition = "2024"`) | Backend | `backend/Cargo.toml` |
| Node.js + npm | A release supported by Vite 8 (Node 20.19+/22.12+ per Vite's own requirements — check Vite docs) | Frontend | `frontend/package.json` |
| PostgreSQL | **13+** (`gen_random_uuid()` is built in from 13) | Database | migrations |
| Ollama | Any recent version | Optional local AI | `backend/src/jobs/ollama.rs` |

> The Rust toolchain was **not installed** on the machine where this
> documentation was written, so the backend build was not re-verified here.

## 2. Get the code

The project folder (`restored_project/`) is currently **not a Git
repository**. Initialise one before making changes:

```powershell
git init
git add .
git commit -m "Initial import of restored project"
```

`.gitignore` already excludes `.env`, `target/`, `node_modules/`, `dist/` and
`storage/*`.

## 3. Database

1. Install PostgreSQL 13+ and make sure it is running.
2. Create a database (and optionally a dedicated user):

   ```sql
   CREATE DATABASE job_search_os;
   -- optional:
   CREATE USER job_search WITH PASSWORD '<choose-a-password>';
   GRANT ALL PRIVILEGES ON DATABASE job_search_os TO job_search;
   ```

   On PostgreSQL 15+ also grant schema rights to a non-owner user:
   `\c job_search_os` then `GRANT ALL ON SCHEMA public TO job_search;`.
3. Tables are created automatically by the backend on first start (SQLx
   migrations). No seed data is required.

## 4. Backend configuration

```powershell
cd backend
Copy-Item .env.example .env
```

Edit `backend/.env` and set at least `DATABASE_URL`. Full reference:
[ENVIRONMENT_VARIABLES.md](../deployment/ENVIRONMENT_VARIABLES.md).

## 5. Ollama (optional)

```powershell
ollama pull qwen2.5:7b
ollama list
```

Set `OLLAMA_MODEL` to the exact name from `ollama list`, restart the backend,
and check `GET http://127.0.0.1:3000/api/v1/ai/status`. Without a model the
app still works: job analysis is rules-based and resume text is assembled
deterministically.

## 6. Run

Backend (terminal 1):

```powershell
cd backend
cargo run
```

Listens on `http://127.0.0.1:3000`. On start it connects to PostgreSQL,
applies migrations, resets interrupted searches/generations, starts the
analysis watchdog and the search-profile scheduler.

Frontend (terminal 2):

```powershell
cd frontend
npm install
npm run dev
```

Open `http://localhost:5173`. Vite proxies `/api` to `127.0.0.1:3000`.

Both at once (opens two PowerShell windows):

```powershell
.\scripts\dev.ps1
```

## 7. Verify the installation

```powershell
Invoke-RestMethod http://127.0.0.1:3000/api/v1/health
Invoke-RestMethod http://127.0.0.1:3000/api/v1/ready
Invoke-RestMethod http://127.0.0.1:3000/api/v1/ai/status
```

`/health` returns `{"status":"healthy",...}`; `/ready` returns
`{"status":"ready","database":"connected"}` or HTTP 503.

Then in the UI: create your profile (My Profile) — career records and
searches depend on it.

## 8. Build and quality commands

| Command | Where | Purpose |
|---|---|---|
| `cargo build --release` | `backend/` | Release binary `target/release/job-search-os-backend` |
| `cargo fmt --check` | `backend/` | Formatting |
| `cargo clippy --all-targets -- -D warnings` | `backend/` | Lints |
| `cargo test` | `backend/` | Unit + integration tests (see [TESTING_DOCUMENTATION.md](../engineering/TESTING_DOCUMENTATION.md)) |
| `npm run build` | `frontend/` | `tsc -b && vite build` → `frontend/dist` |
| `npm run lint` | `frontend/` | `oxlint` |
| `npm run preview` | `frontend/` | Serve the built bundle |

## 9. Troubleshooting setup

| Symptom | Cause / fix |
|---|---|
| `DATABASE_URL is missing from environment configuration` | `backend/.env` missing, or backend started from a directory other than `backend/` (dotenv looks in the current directory and its parents). |
| `Failed to connect to PostgreSQL` | Server not running, wrong credentials/port, or DB not created. |
| `Failed to execute database migrations` | An already-applied migration file was edited, or PostgreSQL < 13. Restore the original file. |
| `APP_PORT must be a valid port number` | Non-numeric `APP_PORT`. |
| `Failed to bind application address` | Port 3000 already in use. Change `APP_PORT` **and** `frontend/vite.config.ts` proxy target. |
| `error: feature edition2024 is required` / edition error | Rust older than 1.85 — `rustup update`. |
| Frontend shows network errors / 502 from proxy | Backend not running. |
| `npm install` fails on engine checks | Upgrade Node.js. |
| AI badge says unavailable | Ollama not running, model not pulled, or `OLLAMA_MODEL` misspelled. |

More: [TROUBLESHOOTING.md](../operations/TROUBLESHOOTING.md).
