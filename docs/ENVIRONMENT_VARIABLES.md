# Environment Variables

All configuration is read by the backend from process environment variables.
`backend/src/main.rs` calls `dotenvy::dotenv()`, so a `backend/.env` file is
loaded automatically when the backend is started from the `backend/`
directory. The frontend has **no** environment variables (its API base is the
relative path `/api/v1`, proxied by Vite — see `frontend/vite.config.ts`).

Template: [`backend/.env.example`](../backend/.env.example). `.env` and `.env.*`
(except `.env.example`) are git-ignored (`.gitignore`).

> Never commit real values. The examples below are placeholders.

## Reference

| Variable | Required | Default | Valid range / format | Purpose | Read in |
|---|---|---|---|---|---|
| `DATABASE_URL` | **Yes** | — | `postgres://USER:PASSWORD@HOST:5432/DB` | PostgreSQL connection string. Startup fails with `DATABASE_URL is missing from environment configuration` if unset. Also required by DB-backed integration tests. | `src/main.rs:22`, `tests/*.rs` |
| `APP_HOST` | No | `127.0.0.1` | host / IP | Bind address. **Keep on localhost** — the API has no authentication. | `src/config/mod.rs` |
| `APP_PORT` | No | `3000` | `u16` (startup error if not a number) | Bind port. The Vite proxy targets `127.0.0.1:3000`, so changing it requires editing `frontend/vite.config.ts`. | `src/config/mod.rs` |
| `APP_NAME` | No | `Personal Job Search OS` | string | Returned by `GET /api/v1/health` as `application`. `.env.example` sets `job-search-os-backend`. | `src/config/mod.rs`, `src/api/health.rs` |
| `APP_ENV` | No | `development` | string | Stored in `AppConfig.environment`; **not used for any behaviour** today. | `src/config/mod.rs` |
| `RUST_LOG` | No | `info` | `tracing_subscriber` `EnvFilter` syntax, e.g. `info,sqlx=warn` | Log level/filter. | `src/main.rs` |
| `OLLAMA_MODEL` | No | unset (AI disabled) | model name exactly as in `ollama list`, e.g. `qwen2.5:7b` | Enables local AI. When empty, job analysis is rules-only and resume generation uses deterministic wording. | `src/jobs/ollama.rs` (`config()`) |
| `OLLAMA_BASE_URL` | No | `http://localhost:11434` | URL (trailing `/` stripped) | Ollama server. | `src/jobs/ollama.rs` |
| `OLLAMA_TIMEOUT_SECONDS` | No | `300` | clamped to 10–3600 | Per-request timeout. The analysis worker stops one job after this + 60 s (`worker::hard_limit`); the watchdog abandons jobs still `running` after this + 120 s. | `src/jobs/ollama.rs`, `src/jobs/worker.rs` (`hard_limit`) |
| `OLLAMA_NUM_CTX` | No | `8192` | clamped to 2048–131072 | Model context window; job descriptions are trimmed to fit. | `src/jobs/ollama.rs` |
| `OLLAMA_NUM_PREDICT` | No | `768` | clamped to 128–8192 | Max output tokens for JD extraction. | `src/jobs/ollama.rs` |
| `OLLAMA_KEEP_ALIVE` | No | unset (Ollama default) | ≤ 20 chars, e.g. `30m` (longer values ignored) | How long Ollama keeps the model loaded. | `src/jobs/ollama.rs` |
| `OLLAMA_MAX_ANALYSES_PER_RUN` | No | `40` | clamped to 1–1000 | Max search-queued analyses processed per worker pass. Manual "Analyze" requests are not limited. | `src/jobs/worker.rs` |

Invalid numeric values for the `OLLAMA_*` variables are silently ignored
(the default is used); only `APP_PORT` fails startup when invalid.

## Removed / stale variables

| Variable | Status |
|---|---|
| `ANTHROPIC_API_KEY`, `ANTHROPIC_MODEL` | **No longer read by any code.** `backend/src/jobs/ai.rs` is a tombstone comment and is not declared in `jobs/mod.rs`. The root `README.md` (before this documentation pass), `docs/architecture.md` §6 and `docs/development.md` §2 still describe them — those statements are outdated. |

## Example (placeholders only)

```dotenv
APP_HOST=127.0.0.1
APP_PORT=3000
RUST_LOG=info
DATABASE_URL=postgres://<user>:<password>@localhost:5432/job_search_os
OLLAMA_BASE_URL=http://localhost:11434
OLLAMA_MODEL=<model-name-from-ollama-list>
OLLAMA_TIMEOUT_SECONDS=300
```

## Observations

- `backend/.env.example` documents all variables above. The local
  `backend/.env` currently present in the restored project is an older
  layout (no `OLLAMA_NUM_CTX` etc. — those are optional, so it still works).
- A real `backend/.env` exists in the working tree. It is git-ignored, but
  since this project is not currently a Git repository, make sure it is not
  copied or archived with the source by accident.
