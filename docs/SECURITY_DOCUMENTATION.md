# Security Documentation

Threat model: a single user's personal data (contact details, work history,
resumes) on their own machine. The main risks are exposure of the
unauthenticated API beyond the user, and untrusted external content (job
feeds, web pages, uploaded files, model output). Findings are labelled
**Confirmed** (visible in code) or **Potential** (depends on environment;
not demonstrated).

## 1. Authentication

None. No users, sessions, tokens, API keys or CSRF tokens. The only control
is `APP_HOST=127.0.0.1` (default, `config/mod.rs`).

## 2. Authorization

None needed for the single-user design; every endpoint can read and modify
everything. User roles: none.

## 3. Data protection

| Data | Stored | Protection |
|---|---|---|
| Profile, career records, resumes, imports (incl. original files as BYTEA) | Local PostgreSQL | DB credentials in `backend/.env`; no encryption at rest beyond what the OS/DB provide |
| Job data | Local PostgreSQL | Public data |
| Secrets | `backend/.env` (git-ignored) | Only `DATABASE_URL` contains a secret |
| Data sent externally | Job feed/board requests contain only search keywords / board slugs; Ollama is local | Anthropic fallback removed — no personal data leaves the machine unless `OLLAMA_BASE_URL` points to a remote host |

Logs: `AppError` logs internal error text; it doesn't log request bodies.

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
| S1 | Unauthenticated API; exposed if `APP_HOST` is changed to `0.0.0.0` or the port is forwarded | Confirmed (by design) | High if exposed / Low on localhost | `config/mod.rs`, `lib.rs` | Refuse non-loopback binds unless an auth token is configured |
| S2 | DNS rebinding / cross-site requests to `127.0.0.1:3000` from a malicious web page: no `Host`/`Origin` check. JSON endpoints need a CORS preflight (blocked, because no CORS layer exists), but `POST /jobs/search` and `POST /jobs/search/profiles/{id}/run` read a raw body, so a `text/plain` cross-site POST can trigger a search. With DNS rebinding, a page could read all data. | Potential | Medium | `api/search.rs` (`Bytes` bodies), no host check middleware | Add middleware allowing only `Host: localhost/127.0.0.1:<port>` and rejecting foreign `Origin`; require JSON content type |
| S3 | SSRF via `POST /jobs/extract`: fetches any URL, including localhost/private IPs (e.g. the Ollama API or router admin pages) | Confirmed | Medium (local user is the only caller, but combines with S2) | `jobs/extract.rs:150-170` | Block loopback, link-local and private ranges after DNS resolution; allow http/https only |
| S4 | Unbounded response body in extract (`.text()` before truncating to 4 MB) → memory exhaustion from a huge page | Confirmed | Low | `jobs/extract.rs` | Stream with a byte cap (as `sources/http.rs` does with 25 MB) |
| S5 | Resume integrity: a client can move a verified statement to another employer, or cite another record as evidence, and it stays `Verified` | Confirmed | High (product integrity; truthfulness guarantee) | `resume/store.rs:445-511`, `resume/validate.rs:316-330` | Match claims per entry; restrict evidence ids to the entry's own record (+ skills) |
| S6 | Spoofed browser user agent in extract, contradicting the honest-UA policy of the source client | Confirmed | Low (terms-of-use) | `jobs/mod.rs:~296` | Use the honest UA |
| S7 | `OLLAMA_BASE_URL` pointing to a remote server would send career data off-machine | Potential (configuration) | Medium | `jobs/ollama.rs` | Warn at startup when the host isn't loopback |
| S8 | Uploaded resumes (BYTEA) are kept forever with no delete endpoint | Confirmed | Low (privacy) | `resume_imports` | Add delete / retention |
| S9 | Real `backend/.env` in the working folder of a non-Git project → risk of copying it along with the source | Potential | Low | `backend/.env` | `git init` before sharing; keep `.gitignore` |
| S10 | Error bodies from axum extractor rejections reveal serde messages | Confirmed | Low | axum defaults | Acceptable locally |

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
