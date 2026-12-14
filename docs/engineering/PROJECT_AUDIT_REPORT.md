# Project Audit Report

**Scope:** static review of the whole repository as of Milestone 5.1: the
backend (`backend/src`, migrations, tests), the frontend (`frontend/src`,
`public/sw.js`, configuration), `deploy/` and `docs/`. Nothing was compiled,
run, migrated or deployed. Every finding cites code. "Needs verification"
means it depends on runtime or environment behaviour that static review
cannot settle.

This replaces the documentation-pass audit from Milestone 1/2. That audit's
security items are re-checked below (A-26 to A-29).

**Severity:** Critical = exploitable now with serious impact. High =
exploitable by a signed-in user or a likely data-integrity failure. Medium =
needs special conditions or has limited impact. Low = hardening or
correctness at the edges. Informational = a design note, not a defect.

## Findings

| ID | Area | Finding | Severity | Evidence | Impact | Recommended fix | Status |
|---|---|---|---|---|---|---|---|
| A-01 | Security / SSRF | `POST /jobs/extract` fetches any http(s) URL with the shared client. There is no check of the resolved address, redirects are followed (up to 5), and IP literals are allowed. | **High** | `jobs/extract.rs::extract_from_url` (generic page branch); `api/jobs.rs::extract_job` | On a shared Oracle VM, any signed-in user can make the backend request `http://127.0.0.1:11434` (Ollama), `http://169.254.169.254/` (OCI instance metadata, which includes instance identity data) or private VCN hosts, and read parts of the response back through the extracted "draft". | Allow only http/https on ports 80/443; reject userinfo; resolve through a DNS resolver that refuses non-public addresses (covers redirects and DNS rebinding); reject IP-literal hosts that are not public; cap the body while streaming. | **Fixed**: `jobs/netguard.rs` (new), `jobs/extract.rs`, `jobs/mod.rs` |
| A-02 | Security / DoS | The extract body is read whole with `.text()` and only then truncated to 4 MB. | Medium | `jobs/extract.rs` (`response.text()`) | A huge response exhausts memory. | Stream with a byte cap. | **Fixed**: `jobs/netguard.rs::fetch_page` |
| A-03 | Security / XSS | `apply_url` from external feeds (Ashby/Lever `applyUrl`, Recruitee `careers_apply_url`, Adzuna, Jooble, Jobicy) is stored without a scheme check, and the frontend uses it in `href`s and in `tab.location` / `window.open`. | **High** | `jobs/search.rs::upsert_posting` / `insert_job` bind `posting.apply_url` unvalidated; `frontend/src/components/ApplicationReview.tsx` (open flow), `JobWorkspace.tsx`, `Jobs.tsx` | A malicious or compromised board entry with `javascript:` runs script. React 19 blocks `javascript:` in `href`, but not when the value is assigned to `location` or passed to `window.open` on a same-origin `about:blank` tab. | Keep only http(s) URLs on the server (store NULL otherwise); add a `safeUrl` guard in the frontend; `open_apply` refuses non-http(s). | **Fixed**: `jobs/mod.rs::safe_http_url`, `jobs/search.rs`, `applications/mod.rs`, migration `202612170001`, `frontend/src/lib/format.ts::safeUrl`, `ApplicationReview.tsx`, `JobWorkspace.tsx`, `Jobs.tsx` |
| A-04 | Security / rate limiting | The client key for login/reset limits is the first `X-Forwarded-For` value, which any client can send. | Medium | `infrastructure/http.rs::client_key` | Per-client brute-force limits can be bypassed by rotating the header (per-account limits still apply). | Use the TCP peer address (`ConnectInfo`); trust `X-Forwarded-For` only when the peer is the local reverse proxy (loopback), and then use its last hop. | **Fixed** (residual: per Vercel edge behind the rewrite, documented): `infrastructure/http.rs::client_key`/`ClientKey`, `api/auth.rs`, `main.rs` (`ConnectInfo`) |
| A-05 | Security / auth | `must_change_password` is enforced only by the frontend. | Medium | `App.tsx` (forced navigation); no server check in `infrastructure/http.rs::authenticate` | A user with an admin-set temporary password can keep using the API without changing it. The admin who set it knows it. | Reject everything except `/auth/*` and `/account/*` with 403 `PASSWORD_CHANGE_REQUIRED` while the flag is set. | **Fixed**: `auth/mod.rs` (`CurrentUser.must_change_password`), `infrastructure/http.rs::authenticate` |
| A-06 | Privacy / data retention | `ai_tasks.payload` (the full prompt with job and career text) and `result` are kept forever. | Medium | `ai/mod.rs::submit`, `recover`; no purge | Personal data piles up in a table readable by operators and backups, outside the user's workspace. | Clear `payload` and `result` of finished tasks after a retention period (7 days) in the leader's recovery pass. | **Fixed**: `ai/mod.rs::recover` (7-day retention), index in migration `202612170001` |
| A-07 | Reliability / config | Runtime setting overrides load **after** leader recovery and the `AI_EXECUTION` startup log. The startup warning also counts only `AI_WORKERS` env credentials, not provisioned ones. | Low | `main.rs` (order: leader → recovery → `workers_mode()` log → `settings::reload`) | A wrong startup message ("AI_WORKERS is empty") when workers are provisioned in the UI or `AI_EXECUTION` was set in the UI. | Load overrides right after migrations; count provisioned workers too. | **Fixed**: `main.rs` |
| A-08 | Reliability / multi-instance | Leader recovery (`search::recover_interrupted`, `discovery::recover_interrupted`) marks **every** `running` search failed. Searches started by API requests execute on the instance that received the request, so a restarting leader can fail a search another instance is still running. | Low | `main.rs`, `jobs/search.rs::recover_interrupted` | Only with several API instances. The run is marked failed while jobs are still being saved. | Production default is one instance (documented). For several instances, scope recovery to runs older than the 15-minute stale window. | Confirmed. Not changed: an immediate reset is needed for the single-instance restart case. Documented in ORACLE_DEPLOYMENT.md §1 |
| A-09 | Reliability / AI | With a strict policy (`local_only`) and the PC offline for longer than the dispatcher wait, tasks are cancelled ("Abandoned") and the analysis is marked failed. Nothing is lost: the rules result is saved and the job can be retried, and AI backfill picks rules-only jobs up later. | Low | `ai/mod.rs::recover` (orphaned branch), `dispatch_limit` | Users can read "failed" as data loss. | Document; keep the strict-routing guarantee (never re-route). Retry stays available. | Confirmed (documented) |
| A-10 | Security / sessions | `last_seen_at` is updated only when a session is renewed, so "last active" on the Account page can be up to half the TTL stale. | Low | `auth/mod.rs::resolve` | Misleading session list. | Also refresh `last_seen_at` when it is more than 5 minutes old (cheap, bounded writes). | **Fixed**: `auth/mod.rs::resolve` |
| A-11 | Security / CSRF | `POST /auth/login` has no pre-session CSRF token (login CSRF). | Low | `api/auth.rs::login`, `public_path` | An attacker's page could sign the victim into the attacker's account. SameSite=Lax blocks cross-site POSTs with cookies, and login needs JSON (CORS preflight), so a cross-site form post cannot send it. | Accept: the JSON content type plus a CORS allowlist already prevent cross-site login posts. | Confirmed (accepted risk) |
| A-12 | Security / headers | The API sends no `X-Content-Type-Options`, `Referrer-Policy` or HSTS, and `deploy/oracle/Caddyfile` adds none. | Low | `deploy/oracle/Caddyfile` | Weaker defence in depth (MIME sniffing of exports; downgrade on a first visit). | Add `nosniff`, `Referrer-Policy: no-referrer`, `X-Frame-Options: DENY` and HSTS in the reverse proxy; `nosniff` in the backend too. | **Fixed**: `infrastructure/http.rs::request_id` (nosniff, no-store, no-referrer), `deployment/oracle/caddy/Caddyfile` (HSTS, frame, referrer), `frontend/vercel.json` |
| A-13 | Deployment | `deploy/oracle/` has only a Caddyfile and two unit files. There is no PostgreSQL hardening, backup/restore, update/rollback script, health check, firewall guide or least-privilege DB role. `job-search-os.service` uses `After=postgresql.service` without `Requires`. | Medium | `deploy/oracle/*`, `docs/deployment/deployment-oracle.md` | Production operation depends on manual, undocumented steps. A failed update cannot be rolled back cleanly. | `deployment/oracle/` with scripts, configs and runbooks (Part 3). | **Fixed**: `deployment/oracle/` (new) |
| A-14 | Deployment / DB privileges | The docs connect the backend as the database owner (`jsos`), with full DDL rights at runtime. | Low | `docs/deployment/deployment-oracle.md` §1 | A compromised backend can drop or alter schema. | Separate the owner role (migrations) from the runtime role. Because the backend runs migrations at startup, the documented default keeps one owner role but locks it down: no superuser, `CONNECT` only to its database, local socket/loopback only. The split is documented as an option. | Documented: `deployment/oracle/postgres/create-database.sql` (non-superuser owner role, revoked PUBLIC), ORACLE_DEPLOYMENT.md §3.2 |
| A-15 | Frontend / cookies | Vercel (`*.vercel.app`) and Oracle (`api.<domain>`) are different sites, so the session cookie is third-party unless `/api` is rewritten through Vercel. Browsers blocking third-party cookies would sign users out constantly. | Medium | `frontend/vercel.json` (no rewrite), `auth/mod.rs::session_cookie` | Sign-in may not work for some users in production. | Recommended: a Vercel rewrite of `/api/*` to Oracle (first-party, SameSite=Lax). Don't lower cookie security. | **Fixed** (configuration): `frontend/vercel.json` rewrite (the domain placeholder must be replaced), VERCEL_CONFIGURATION.md |
| A-16 | Security / workers | Any authenticated worker can claim any user's task and sees its prompt. | Informational | `ai/mod.rs::claim` | Workers are admin-provisioned infrastructure; by design they process everyone's AI work. | Document: only run workers on machines you control. | By design |
| A-17 | Privacy | The queue position and AI overview counts are instance-wide (numbers only). Admins see task metadata (purpose, job id, model, worker) but no prompts. | Informational | `jobs/intelligence.rs` status query; `ai/mod.rs::overview` | No content leaks. | Accept. | By design |
| A-18 | Reliability / discovery | Only one discovery cycle runs at a time across all users (`ensure_idle`), so a user's "Discover now" is refused while another user's cycle runs. | Low | `api/discovery.rs::ensure_idle` | Temporary 409 for users. | Accept (protects the shared source rate limits); message explains. | Confirmed (accepted) |
| A-19 | Security / info disclosure | `GET /system` shows any signed-in user the database name, migration number and worker ids. | Low | `api/system.rs::info` | Minor infrastructure disclosure to authenticated users. | Accept for now; the content is non-secret. | Confirmed (accepted) |
| A-20 | Dependencies | Dependency trees (`Cargo.lock`, `package-lock.json`) could not be audited without tools. | Informational | — | Unknown advisories. | Run `cargo audit` and `npm audit` (commands in the final report). | Needs verification |
| A-21 | Build | The Milestone 5.1 code (ownership, auth, config) has never been compiled or tested. | **High (process)** | Whole repository | Compile errors or runtime query errors are likely on the first build. | Run the verification commands before deploying. | Needs verification |
| A-22 | Data integrity | Rows that exist before setup have `user_id IS NULL`. They are invisible (every query filters by `user_id`) until `POST /auth/setup` assigns them. | Informational | `migrations/202612160001…`, `auth::setup` | None while setup is pending; intended. | — | By design |
| A-23 | Reliability / workers | A revoked provisioned worker's running tasks are put back to `pending`, but the worker may still post a result. That result is rejected because its lease token was cleared. | Informational | `ai/mod.rs::revoke_worker`, `submit` | Correct behaviour. | — | Verified statically |
| A-24 | Frontend | Session state: after a 401 the app shows the sign-in screen, and sign-in reloads the page, so no previous user's state stays in memory. The CSRF token is memory-only. Switching backend reloads. | Informational | `App.tsx`, `api/config.ts` | No cross-user or cross-backend leak in the SPA. | — | Verified statically |
| A-25 | PWA | The service worker caches only the static shell, never `/api`, so personal data is not cached. | Informational | `frontend/public/sw.js` | — | — | Verified statically |
| A-26 | Security (previous S2) | DNS rebinding / cross-site requests to the local backend. | — | `infrastructure/http.rs::authenticate` | A rebinding origin has no session cookie (the cookie is bound to the real host), and every data route needs a session plus CSRF. | — | Mitigated by Milestone 5.1 |
| A-27 | Security (previous S5) | Resume claims could be moved between employers and stay verified. | — | `resume/store.rs::merge_content` (scope per record), `resume/validate.rs` (own record first) | — | — | Appears fixed; Needs verification by `resume_test` |
| A-28 | Security | SQL construction: every dynamic SQL uses fixed fragments (`format!` with constants such as `JOB_COLUMNS`, `view_sql`/`order_sql` from enums, resume import's fixed table/column lists) and bound parameters. No injection found. | Informational | `api/jobs.rs::list_jobs`, `resume/import.rs::apply` | — | — | Verified statically |
| A-29 | Security | XSS: no `dangerouslySetInnerHTML` / `innerHTML` in the frontend; feed text is rendered as text. Exports sanitize file names (`resume/export.rs::file_name`). DOCX import caps the uncompressed size at 50 MB (`resume/zip.rs`). | Informational | — | — | — | Verified statically |
| A-31 | Privacy | Uploaded resume files and imports (`resume_imports.original_file`) cannot be deleted by the user. | Low | `api/resume.rs` (no DELETE route) | Personal files are kept indefinitely. | Add an owner-scoped `DELETE /resume/imports/{id}`. | **Fixed** (API; no UI button yet): `api/resume.rs::delete_import`, `lib.rs`; test `audit_regression_test::resume_imports_can_be_deleted_by_their_owner_only` |
| A-32 | Security | The URL-extract user agent impersonated a browser (previous S6). | Low | `jobs/mod.rs::http_client` (removed) | Terms-of-use risk. | Honest user agent. | **Fixed**: `jobs/netguard.rs` |
| A-30 | Logging | Logs carry ids only. No passwords, tokens, cookies, prompts or setting values are logged; `TraceLayer` logs method and path; reset tokens travel in the body and the URL fragment, never the query. | Informational | `api/auth.rs`, `api/admin.rs`, `api/config.rs` | — | — | Verified statically |

## Summary by severity

- **Critical:** none found.
- **High:**
  - A-01: SSRF, including cloud metadata.
  - A-03: unvalidated feed URLs reaching `location` / `window.open`.
  - A-21: the code has never been compiled or tested (a process risk).
- **Medium:**
  - A-02: unbounded extract body.
  - A-04: spoofable rate-limit key.
  - A-05: temporary-password enforcement only in the frontend.
  - A-06: AI payload retention.
  - A-13: incomplete deployment kit.
  - A-15: cross-site cookies.
- **Low:**
  - A-07: settings load order and startup warning.
  - A-08: leader recovery in multi-instance setups.
  - A-09: strict-routing cancellation.
  - A-10: stale `last_seen_at`.
  - A-11: login CSRF.
  - A-12: missing security headers.
  - A-14: runtime DB privileges.
  - A-18: one discovery cycle at a time.
  - A-19: `/system` disclosure.

## Fix log

| Fix | Findings | Regression tests (written, not run) |
|---|---|---|
| Guarded fetching of user-supplied URLs (public-only DNS resolver, checked redirects, ports 80/443, no userinfo, 4 MB streaming cap, honest user agent) | A-01, A-02, A-32 | `jobs/netguard.rs` unit tests; `tests/audit_regression_test.rs::extract_refuses_internal_addresses` |
| Only http(s) links from feeds are stored or offered; frontend `safeUrl` on every link sink; data migration clears old unsafe links | A-03 | `jobs/mod.rs::feed_urls_must_be_http`; `audit_regression_test::unsafe_apply_links_are_never_returned` |
| Rate-limit key from the TCP peer; `X-Forwarded-For` only from the loopback proxy (last hop) | A-04 | `infrastructure/http.rs::rate_limit_key_trusts_forwarded_for_only_from_the_local_proxy` |
| Server-side temporary-password gate | A-05 | `audit_regression_test::temporary_password_must_be_changed_first` |
| AI prompt/response retention (7 days) | A-06 | — (SQL in the leader's recovery pass) |
| Settings loaded before use; worker warning counts provisioned workers | A-07 | — |
| `last_seen_at` refreshed at most every 5 minutes | A-10 | — |
| Security headers (backend, Caddy, Vercel) | A-12 | `audit_regression_test::api_responses_have_security_headers` |
| Production deployment kit and runbooks | A-13, A-14, A-15 | `deployment/oracle/scripts/healthcheck.sh` (operational checks) |

**Migration added (not executed):** `backend/migrations/202612170001_audit_hardening.sql`.

**Open (by decision or for later):**

- A-08: multi-instance recovery.
- A-09: strict-routing cancellation (documented).
- A-11: login CSRF (accepted).
- A-16 and A-17: by design.
- A-18 and A-19: accepted.
- A-20: dependency audit, to be run by you.
- A-21: compile and test, to be run by you.
