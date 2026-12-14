# Vercel Configuration (frontend)

The frontend is a static Vite/React PWA. Everything given to Vercel is
**public**: it ends up in the JavaScript bundle or in `vercel.json`. Never
put a database URL, `SETUP_TOKEN`, worker secret, Ollama address or session
value there.

## The cookie problem and the chosen solution

Sign-in uses an HttpOnly session cookie plus a CSRF header. `*.vercel.app`
and `api.<your-domain>` are **different sites**. A cookie set by the API
would therefore be a third-party cookie, which Safari, Firefox and
increasingly Chrome block. Lowering `SameSite` would not fix that.

**Recommended (configured):** `frontend/vercel.json` rewrites `/api/*` to the
Oracle API. The browser only ever talks to the Vercel origin, so the cookie
is first-party and `SameSite=Lax` keeps protecting against CSRF. No CORS is
involved.

```json
"rewrites": [{ "source": "/api/:path*", "destination": "https://api.your-domain.example/api/:path*" }]
```

**Before the first deploy, replace `api.your-domain.example`** in
`frontend/vercel.json` with your API host. Until then, `/api` calls on
Vercel fail visibly.

**Alternatives:**

- A custom domain on the same site, e.g. `app.example.com` (Vercel) and
  `api.example.com` (Oracle). Set `VITE_API_BASE_URL=https://api.example.com`,
  add the app origin to `CORS_ALLOWED_ORIGINS`, and keep `SameSite=Lax`.
- Not recommended: a direct cross-site API with `SESSION_COOKIE_SAMESITE=none`.
  It works only where third-party cookies are allowed.

## Environment variables (Vercel → Settings → Environment Variables)

| Variable | Value with the rewrite | Notes |
|---|---|---|
| `VITE_API_BASE_URL` | *(empty)* | Same origin, `/api/v1` through the rewrite. |
| `VITE_BACKENDS` | optional, e.g. `[{"id":"oracle","name":"Oracle Cloud","url":""}]` | Only for switchable backends. `url:""` means "this site" (the rewrite). |
| `VITE_DEFAULT_BACKEND` | optional, e.g. `oracle` | |

Nothing else is needed. Rebuild after changing them, because Vite inlines
them at build time.

## Backend settings that must match (`/etc/job-search-os/backend.env`)

| Setting | With the rewrite | With app./api. subdomains |
|---|---|---|
| `SESSION_COOKIE_SAMESITE` | `lax` | `lax` |
| `APP_ENV` | `production` (Secure cookie) | `production` |
| `CORS_ALLOWED_ORIGINS` | not needed for the browser (same origin); list the Vercel URL anyway for direct testing | `https://app.example.com` |

## Rate limiting behind the rewrite

Requests reach Caddy from Vercel's edge, so the per-client login limit
(20 attempts per 15 min) counts **per Vercel edge address**, not per end
user. The per-account limit (8 per 15 min) still protects every account. A
determined attacker spraying many accounts through the same edge could
briefly delay sign-in for others behind that edge. If that becomes a
problem, use the subdomain setup, where Caddy sees each browser's own IP.

## Security headers (`vercel.json`)

Set on the static app: `X-Content-Type-Options: nosniff`, `X-Frame-Options:
DENY`, `Referrer-Policy`, `Strict-Transport-Security` and a restrictive
`Permissions-Policy`. The service worker is served `no-store` and caches only
the static shell, never `/api` responses.

## Switching backends and users

- **Switching backend** reloads the page, so no data from the previous
  backend stays in memory. Each backend has its own cookie, because a
  cookie belongs to its origin, and its own accounts.
- **Signing out, or a session ending (401),** shows the sign-in screen.
  Signing in reloads the page, so nothing of a previous user's workspace
  stays in memory.
- The CSRF token lives in memory only. The browser stores no passwords or
  tokens; `localStorage` holds only backend names/URLs and choices.
- **Local development** is unchanged: `npm run dev` proxies `/api` to
  `127.0.0.1:3000`. `vercel.json` is not used locally.

## Deploy steps

1. Import the repository in Vercel. Set the root directory to `frontend`;
   the framework is detected as Vite. Keep **Include files outside the root
   directory in the Build Step** enabled (the default): the Help page bundles
   the user guide from `docs/user-guide/`. The guide contains no secrets;
   the administrator chapter is excluded from the bundle.
2. Replace the rewrite destination in `frontend/vercel.json` and commit.
3. Set the variables above (or none, for the default rewrite setup).
4. Deploy. Open the site: the first visit to a fresh backend shows "Create
   the administrator".
