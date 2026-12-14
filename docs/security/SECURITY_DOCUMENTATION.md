# Security Documentation

Threat model (Milestone 5.1): several people's personal data (contact
details, work history, resumes, applications) on one backend, Oracle Cloud
or a local PC. Each person has a private workspace. The main risks are one
user reaching another's data, session theft or forgery, and untrusted
external content (job feeds, web pages, uploaded files, model output). Findings are labelled
**Confirmed** (visible in code) or **Potential** (depends on environment;
not demonstrated).

## 1. Authentication

Implemented in Milestone 5.1 (see [architecture.md §7](../architecture/architecture.md)):

- **Passwords:** per-user accounts with Argon2id hashes and a 12-character
  minimum. Hashes are never returned or logged.
- **Sessions:** a random 256-bit session token in the `jsos_session`
  HttpOnly cookie (SameSite Lax by default, Secure in production). Only its
  SHA-256 is stored. Expiry is sliding (`SESSION_TTL_HOURS`) and absolute
  (`SESSION_MAX_DAYS`). Users can revoke one session, all sessions
  (logout-everywhere), or have them revoked on a password change or reset.
- **CSRF:** a synchronizer token per session, sent as `X-CSRF-Token`, held
  only in memory by the frontend. Nothing is stored in localStorage.
- **Brute force:** generic login errors and a dummy-hash timing equalizer.
  Limits are 20 attempts per client and 8 per account per 15 minutes, for
  login, reset and password change.
- **Bootstrap:** no default password and no public sign-up. The one-time
  setup needs `SETUP_TOKEN` and works only while no user exists.
- **Reset:** admin-issued, single-use, 60-minute token (stored as a hash).
- **Workers:** a separate machine identity (id plus secret; env or hashed
  provisioned secret). Never accepted as, or mixed with, a user session.

## 2. Authorization

- **Roles:** `admin` and `user`. Admin routes (`/admin/*`, `/ai/*` except
  `/ai/status`, `/config*`, `/discovery/cycles`, source-settings writes) are
  checked in the middleware and again by the `AdminUser` extractor.
- **Ownership:** every user-owned table has a `user_id` (or inherits it from
  its parent), and every query filters by the caller's id. Another user's
  id answers 404 (no IDOR, no existence leak). Admin grants **no** access to
  other users' data.
- **Background work** keeps the owner: discovery runs, analysis context,
  and the AI task `user_id`.
- No row-level security: enforcement is application-level, by design.

## 3. Data protection

| Data | Stored | Protection |
|---|---|---|
| Profile, career records, resumes, imports | PostgreSQL of the backend (Oracle in production) | Per-user ownership on every query; DB credentials only in the backend environment; encryption at rest is the VM disk's |
| Uploaded original files | `FILE_STORAGE=database` (BYTEA) or `filesystem` (backend-only volume, `0700`) | Owner-checked row before any access; server-generated keys; type detected from content; attachment + `nosniff` downloads ([FILE_STORAGE.md](../architecture/FILE_STORAGE.md)) |
| Job data | Local PostgreSQL | Public data |
| Secrets | `backend/.env` (git-ignored) | Only `DATABASE_URL` contains a secret |
| Data sent externally | Job feed/board requests contain only search keywords / board slugs. AI: your own Ollama nodes, or online providers only with the admin kill switch on **and** the user's per-provider consent | Gateway redaction (emails, phones) for online providers; compute nodes see only claimed task payloads ([AI_GATEWAY.md](../ai/AI_GATEWAY.md), [COMPUTE_NODES.md](../deployment/COMPUTE_NODES.md)) |

Logs: `AppError` logs internal error text; it doesn't log request bodies.
Auth and configuration events log user ids, setting keys and worker ids,
never passwords, tokens, cookies, setting values or career content.

## 4. Input validation

| Area | Validation | Gaps |
|---|---|---|
| Profile | Name required ≤150, loose email | Other lengths only by DB (→ 500) |
| Career records | Field whitelist, required fields | No type/length checks → DB errors as 500 |
| Jobs | Required company/title, lengths, URL scheme, status/arrangement enums | `search` ILIKE doesn't escape `%`/`_` (functional, not injection) |
| Search prefs/profiles | Source whitelist, ranges, list/length limits | — |
| Resume edits | Length/count limits; server-side merge keeps facts | Claim ids/evidence trusted from client (see §6) |
| Imports | 12 MB body, 8 MB file, 50–200k chars, DOCX/text only, 50 MB unzip cap | Unzip cap silently truncates |
| SQL | All values bound; `format!` only with constants/whitelists | **No SQL injection found** |

## 5. Untrusted content handling

- Feed/board data is parsed into typed structs, HTML converted to text
  (`text::html_to_text`), stored as text, rendered by React (escaped). No
  `dangerouslySetInnerHTML` in the frontend.
- External `job_url`/`apply_url` go into `href`; React 19 blocks
  `javascript:` URLs. Backend validates `http(s)` only for manual jobs.
- Model output is parsed as JSON against a schema and every claim is
  re-checked against source text (`jd_extract::merge`, `resume/validate.rs`).
- DOCX import is parsed in memory; nothing is written to disk (no path
  traversal); export file names are ASCII-sanitised.

## 6. Security risks

| # | Risk | Status | Severity | Location | Recommendation |
|---|---|---|---|---|---|
| S1 | ~~Unauthenticated API~~ — resolved in Milestone 5.1 (per-user sessions, CSRF, roles, ownership) | Resolved | — | `infrastructure/http.rs`, `auth/` | Keep the "every handler takes `CurrentUser`" rule |
| S2 | DNS rebinding / cross-site requests to the local backend | **Mitigated** (Milestone 5.1): every data route needs the session cookie (bound to the real host) plus CSRF | — | `infrastructure/http.rs` | — |
| S3 | SSRF via `POST /jobs/extract` | **Fixed** (audit A-01/A-02) | — | `jobs/netguard.rs` | Public-only DNS resolver, checked redirects, ports 80/443, body cap |
| S4 | Unbounded extract body | **Fixed** (A-02) | — | `jobs/netguard.rs::fetch_page` | 4 MB streaming cap |
| S5 | Resume integrity: a client can move a verified statement to another employer, or cite another record as evidence, and it stays `Verified` | Confirmed | High (product integrity; truthfulness guarantee) | `resume/store.rs:445-511`, `resume/validate.rs:316-330` | Match claims per entry; restrict evidence ids to the entry's own record (+ skills) |
| S6 | Spoofed browser user agent in extract | **Fixed**: the guarded client sends an honest user agent | — | `jobs/netguard.rs` | — |
| S7 | `OLLAMA_BASE_URL` pointing to a remote server would send career data off-machine | Potential (configuration) | Medium | `jobs/ollama.rs` | Warn at startup when the host isn't loopback |
| S8 | Uploaded resumes (BYTEA) are kept forever with no delete endpoint | Confirmed | Low (privacy) | `resume_imports` | Add delete / retention |
| S9 | Real `backend/.env` in the working folder of a non-Git project → risk of copying it along with the source | Potential | Low | `backend/.env` | `git init` before sharing; keep `.gitignore` |
| S16 | `javascript:` apply links from feeds | **Fixed** (A-03): server keeps http(s) only, frontend `safeUrl` | — | `jobs::safe_http_url`, `lib/format.ts::safeUrl` | — |
| S10 | Error bodies from axum extractor rejections reveal serde messages | Confirmed | Low | axum defaults | Acceptable locally |
| S11 | Rate limits are in memory per instance. The client key is now the TCP peer; `X-Forwarded-For` is trusted only from loopback (Caddy). Behind the Vercel rewrite the per-client limit counts per Vercel edge address | Partly fixed (A-04) | Low | `infrastructure/http.rs::client_key` | Move limits to PostgreSQL for several instances |
| S12 | `must_change_password` | **Fixed** (A-05): enforced by the API middleware | — | `infrastructure/http.rs::authenticate` | — |
| S13 | Login is not CSRF-protected (login CSRF); SameSite=Lax mitigates cross-site form posts | Potential | Low | `api/auth.rs` | Pre-session CSRF token if needed |
| S14 | Analysis queue position and AI-overview counts are instance-wide (counts only, no content); admins see task metadata (purpose, job id, model) but not prompts | Confirmed (by design) | Low | `jobs/intelligence.rs`, `ai/mod.rs` | Accept, or scope counts per user |
| S15 | `ai_tasks.payload`/`result` retention | **Fixed** (A-06): cleared 7 days after completion | — | `ai/mod.rs::recover` | — |

## 7. Dependency risks

- No `cargo audit` / `npm audit` results are available (no toolchain run,
  no CI). Run `cargo install cargo-audit; cargo audit` and `npm audit`.
- Crates are mainstream (axum, tokio, sqlx, reqwest with rustls, serde).
  The DOCX/PDF/ZIP handling is hand-written instead of using libraries —
  smaller dependency surface, but parser bugs are the project's own
  responsibility (the ZIP reader has bounds checks and an unpack cap; no
  CRC/ZIP64).
- Frontend: only `react`, `react-dom` at runtime. Devtools packages
  `@vitejs/devtools*` are unused and can be removed.
- Very new major versions (TypeScript ~7.0, Vite 8, Rust edition 2024) —
  make sure the local toolchain matches.

## 8. Recommended improvements (priority order)

1. Fix S5 (resume truthfulness is the product's core guarantee).
2. Add Host/Origin-check middleware (S2) and require JSON content type.
3. SSRF guard and body cap in extract (S3, S4).
4. Refuse non-loopback `APP_HOST` without an auth token (S1); add an
   optional bearer token if remote access is ever needed.
5. Validate career record types/lengths (return 400, not 500).
6. Startup warning for non-local Ollama (S7); delete endpoint for imports
   (S8).
7. Add `cargo audit`/`npm audit` to a CI workflow.
