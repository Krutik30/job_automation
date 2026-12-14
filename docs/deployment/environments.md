# Backend Environments and AI Execution — Independent Choices

Two settings are independent:

| Setting | Where it lives | Changed by |
|---|---|---|
| **Which backend** the app talks to (Local PC / Oracle Cloud) | The browser: the explicit list in `VITE_BACKENDS` plus backends added in Operations (stored in that browser) | Operations → Environment (switch, add, edit, remove, default, test) or the sign-in screen |
| **Where that backend runs AI** (Ollama) | That backend: `AI_EXECUTION` and `AI_ROUTING_POLICY` (env defaults, admin overrides in its own database), worker credentials | Admin: Operations → Configuration |

Switching backend never changes any backend's AI settings. Changing a
backend's AI preference never changes which backend the browser uses.

## Data separation

- Each backend has **its own PostgreSQL**: local stays local, production stays
  on Oracle.
- Switching backend only redirects requests. The page reloads, so nothing
  from the previous backend stays in memory.
- No data is copied, merged or migrated. The service worker never caches API
  data.
- The browser stores only backend names/URLs, the selected backend and the
  default backend. It stores no password, session or token: the session is
  an HttpOnly cookie set by that backend, and the CSRF token is kept in
  memory.
- **Accounts are per backend (Milestone 5.1).** Each backend has its own
  users, sessions and private workspaces. Signing in to Oracle does not sign
  you in locally, and an account on one backend does not exist on the other.
  Inside a backend, every user sees only their own jobs, profile, resumes and
  applications; administrators manage accounts but cannot open other users'
  data.
- Operations → Environment shows the active backend, its deployment name, its
  database (label, name, location relative to the server, short database id)
  and its AI mode and workers. Different databases show different ids.

## AI execution preferences (per backend)

| Preference | Setting |
|---|---|
| Local Ollama | Local backend: `AI_EXECUTION=direct` with local `OLLAMA_BASE_URL`. Any backend in workers mode: `AI_ROUTING_POLICY=local_only`. |
| Oracle Cloud Ollama | Oracle backend: `AI_EXECUTION=direct` (Ollama on the VM) or workers + `cloud_only` |
| Automatic | workers + `any_available` |
| Local preferred, cloud fallback | workers + `local_preferred` |
| Cloud preferred, local fallback | workers + `cloud_preferred` |

`AI_EXECUTION` (direct | workers) chooses whether the backend calls Ollama
itself or queues tasks for workers. `AI_ROUTING_POLICY` (the 5 policies
above) only chooses among workers and is ignored in direct mode. See
[ENVIRONMENT_VARIABLES.md](ENVIRONMENT_VARIABLES.md#ai-execution-and-routing).

Strict policies (`local_only`, `cloud_only`) wait when no worker of that kind
is online. Work stays queued and is never sent to the other kind.

## Supported combinations

| # | Backend | AI | How | Network requirements |
|---|---|---|---|---|
| 1 | Local | Local Ollama | Default: `AI_EXECUTION=direct`, `OLLAMA_BASE_URL=http://127.0.0.1:11434` | None |
| 2 | Local | Oracle Ollama | **(a) Simplest:** an SSH tunnel *from your PC* to the VM, `ssh -N -L 11435:127.0.0.1:11434 ubuntu@<vm>`, then `OLLAMA_BASE_URL=http://127.0.0.1:11435` (direct mode). **(b) Worker mode:** reverse tunnel `ssh -N -R 127.0.0.1:3100:127.0.0.1:3000 ubuntu@<vm>`, then run a second worker on the VM with `WORKER_API_URL=http://127.0.0.1:3100` and credentials from the **local** backend's `AI_WORKERS`. | SSH (port 22) from your PC to the VM only. No public ports, Ollama stays on the VM's localhost. Works only while the tunnel is up. |
| 3 | Oracle | Oracle Ollama | `AI_EXECUTION=workers` + the `oracle-1` worker on the VM (or `direct` with Ollama on the VM) | None beyond the deployment guide |
| 4 | Oracle | Windows Ollama | Workers mode, `windows-pc` worker on your PC (`WORKER_API_URL=https://api…`), policy `local_only` or `local_preferred` | Outbound HTTPS from the PC; no public IP |
| 5 | Oracle | Both | Both workers, policy `any_available`, `local_preferred` or `cloud_preferred` | As 3 + 4 |

Not supported:
- Exposing Ollama, PostgreSQL or the local backend to the internet.
- A worker connecting to PostgreSQL directly.
- Sharing one database between local and production.

## Frontend ↔ backend reachability

| Frontend opened from | Oracle backend (`https://api…`) | Local backend (`http://127.0.0.1:3000`) |
|---|---|---|
| `npm run dev` on your PC | ✓ (add `http://localhost:5173` to Oracle's `CORS_ALLOWED_ORIGINS`) | ✓ (Vite proxy or the URL) |
| Vercel, in a browser on the PC running the local backend | ✓ | ✓ only in browsers that allow HTTPS pages to call loopback (Chromium-based; the backend answers the Private Network Access preflight). The local backend must list the Vercel origin in `CORS_ALLOWED_ORIGINS`. Sign-in also needs a cross-site cookie (`SESSION_COOKIE_SAMESITE=none`), which browsers that block third-party cookies refuse. Prefer `npm run dev` for the local backend. |
| Vercel on a phone / another device | ✓ | ✗ "localhost" is the phone itself. Shown as "Not reachable from this device", and switching is disabled. |

The switcher checks each configured backend's public `/health` from the
current device before allowing a switch. Only explicitly configured URLs are
used.

## Configuration summary

- **Frontend (Vercel, public):**
  - `VITE_BACKENDS`: JSON list of `{id, name, url}`.
  - `VITE_DEFAULT_BACKEND`: id selected until you choose another.
  - `VITE_API_BASE_URL`: single-backend shorthand.
- **Each backend:**
  - `DEPLOYMENT_NAME` and `DATABASE_LABEL`: labels shown in the app.
  - `CORS_ALLOWED_ORIGINS`: browser origins allowed to call it.
  - `SETUP_TOKEN` (first start only) and `SESSION_*`: its own accounts and sessions.
  - `AI_EXECUTION`, `AI_ROUTING_POLICY`, `AI_WORKERS`: its AI defaults. Admins can change them in Operations → Configuration.
- **Each worker:**
  - `WORKER_API_URL`: the backend it serves. A worker serves exactly one
    backend; run two worker processes to serve both.

## Cookies, CORS and Vercel (Milestone 5.1)

Sign-in uses an HttpOnly session cookie, so the browser must send cookies
to the backend:

- **Recommended:** serve the API on the same site as the frontend. Use
  either a Vercel rewrite of `/api/:path*` to `https://api.your-domain/api/:path*`
  (then `VITE_API_BASE_URL` stays empty) or `app.example.com` +
  `api.example.com`. Keep `SESSION_COOKIE_SAMESITE=lax`.
- **Different sites** (e.g. `*.vercel.app` → `api.example.com`): set
  `SESSION_COOKIE_SAMESITE=none` (Secure is forced) and list the frontend in
  `CORS_ALLOWED_ORIGINS`. Browsers that block third-party cookies will not
  keep the session; use the rewrite instead.

A rewrite in `frontend/vercel.json` looks like this. Replace the host before
adding it:

```json
"rewrites": [{ "source": "/api/:path*", "destination": "https://api.your-domain.example/api/:path*" }]
```
