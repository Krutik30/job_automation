# Troubleshooting

Setup-specific problems: [SETUP_AND_INSTALLATION.md §9](../getting-started/SETUP_AND_INSTALLATION.md#9-troubleshooting-setup).

## 1. Debugging basics

| Tool | How |
|---|---|
| Backend logs | stdout of `cargo run`. More detail: `$env:RUST_LOG="debug,sqlx=warn,hyper=info"; cargo run`. Every failed request logs `Application request failed` with the internal error (`errors/app_error.rs`). |
| API errors | Body is `{"error":"<CODE>","message":"..."}`. `INTERNAL_SERVER_ERROR` hides the real cause — check the backend log. |
| Health | `GET /api/v1/health`, `/ready`, `/ai/status`. |
| Search runs | `GET /api/v1/jobs/search/runs?limit=5` — status, per-source results, `error`, `analysis_state`, `analysis_message`. |
| Analysis of one job | `GET /api/v1/jobs/{id}/analysis/status` — status, error, attempts, queue position, `worker_active`, `ai_configured`. |
| Database | `psql job_search_os` — e.g. `SELECT status, error FROM job_search_runs ORDER BY started_at DESC LIMIT 5;` |
| Frontend | Browser DevTools → Network tab (`/api/v1/...` responses), Console. |

## 2. Common errors

| Symptom | Possible cause | Solution |
|---|---|---|
| UI: "Create your profile before adding career data" (404) | No `user_profiles` row | Save My Profile first. |
| UI: "A profile already exists" (409) | Second `POST /profile` | Use update (the UI does this automatically after a profile exists). |
| Career save returns 500 | Wrong value type for a column (e.g. text in a date field) or value longer than the column — these are DB errors, not validated up front | Check the backend log; fix the input. (Roadmap BUG-07.) |
| "A search is already running" / search returns 202 with a notice | Only one search at a time (DB unique index) | Wait; poll the run. Runs stuck > 15 min are failed at the next search start; runs left `running` by a crash are reset on startup. |
| "No job sources are enabled" (400) | `enabled_sources` empty | Enable at least one of `remotive`, `jobicy`, `remoteok`. |
| A source shows failed / `invalid_response` in run results | Feed down, rate-limited (429 honoured with retry), or format changed | Other sources still complete. Check `source_results` in the run. Adapter fixtures in `backend/tests/fixtures/` show expected shapes. |
| Jobs stay "Queued"/"AI pending" | `OLLAMA_MODEL` empty, worker cap `OLLAMA_MAX_ANALYSES_PER_RUN` reached (remaining search jobs wait for the next search), or Ollama unreachable | Check `/ai/status`; manual "Analyze" bypasses the cap. `POST /jobs/analysis/retry-failed` re-queues failures (no UI button yet). |
| Many jobs "failed" at once | Ollama was unreachable at the start of a worker pass: the whole pass is marked failed (rules analysis is still saved) | Start Ollama, then retry failed. |
| Analysis timed out | Model slow on CPU | Raise `OLLAMA_TIMEOUT_SECONDS`, lower `OLLAMA_NUM_PREDICT`/`OLLAMA_NUM_CTX`, or use a smaller model. |
| Changing a job's status (dropdown or shortlist) shows "Company is required" | **Known bug** (H6): the UI sends only the status, but the API needs the full job | Edit the job and change the status there until BUG-08 is fixed. |
| "Extract" fills fewer fields than expected | The page had no board API or structured data; the note under the box says how it was read | Fill in the rest manually. |
| URL extraction returns 400 | Unsupported page, blocked fetch or non-HTTP URL | Paste the description manually. |
| Board import marks many jobs "possibly expired" | Lever boards > 50 pages are capped but still treated as complete listings | Known issue (BUG-05). Use lifecycle override. |
| Scheduled profile never runs | Backend not running, profile disabled, schedule off, or another search held the lock (retried next minute) | Check `next_run_at` on the profile and the log. |
| Resume generation stuck on "generating" after restart | Interrupted generation | Startup recovery marks it; regenerate. |
| Inbox shows at most 300 jobs | Frontend requests `limit=300` and filters client-side | Known limitation (PERF-01). |
| Applied resume import doesn't show in My Profile | Career sections don't refresh across components | Reload the page. |
| Frontend network errors / proxy 502 | Backend not running or on another port | Start backend; keep `APP_PORT=3000` or edit `vite.config.ts`. |
| Startup: "Failed to execute database migrations" | Applied migration edited | Restore the original file; add a new migration instead. |

## 3. Known issues

Full list with severities: [CODEBASE_HEALTH_REPORT.md](../engineering/CODEBASE_HEALTH_REPORT.md).
Top items: inbox status changes (H6), no UI for Milestone 2 features,
no authentication (localhost only), backend not compiled in the current
environment, stale legacy docs (`docs/architecture/architecture.md`,
`docs/discovery/job-discovery.md`, `docs/engineering/development.md` mention removed Anthropic
fallback / "planned" features that now exist).
