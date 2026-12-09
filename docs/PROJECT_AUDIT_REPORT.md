# Project Audit Report

Date: 2026-12-09 · Scope: entire `restored_project/` · Method: static
reading of every source, SQL, config and doc file (backend core, migrations
and API read directly; `jobs/`, `resume/` and frontend analysed in parallel
and their High findings re-checked against the cited lines). **No code was
compiled or executed** — the machine has Node.js but no Rust toolchain,
`psql` or Ollama, and `npm install` was not run.

## 1. Overall health

| Area | Rating | Summary |
|---|---|---|
| Architecture | **Good** | Clear modular monolith, one-way dependencies, DB-enforced invariants, background work recoverable, local-first boundaries respected |
| Backend code quality | **Good, with hotspots** | Consistent error model, bound SQL, timeouts everywhere, solid unit-test coverage; several 150–200-line functions; ~550 lines of dead legacy code |
| Frontend code quality | **Fair** | Works for most flows, but two High integration bugs, no tests, minified/unformatted core files, duplicated fetch logic, a 300-job cap |
| Security | **Acceptable for localhost only** | No auth by design; no SQL injection or XSS found; SSRF in extract, no Host/Origin guard, resume-integrity bypass |
| Feature completion | **Backend ahead of UI** | M1 complete; M2 backend complete but without UI; Resume Studio functional with integrity gaps; M3–M6 not started |
| Tests | **Fair (backend) / none (frontend)** | ~24 integration tests plus many unit tests; no CI; no DB tests for M2 persistence |
| Documentation | **Now complete** (this pass) | Old docs were partly stale; the new set reflects the code |
| Build verification | **Unknown** | Older docs state parts were never compiled by the developer; not verifiable here |

## 2. Analysed vs not analysed

| Analysed (all files) | Not analysed / not possible |
|---|---|
| `backend/src/**` (51 .rs files), `backend/tests/**` (5 test files, 6 fixtures), `backend/migrations/*` (10), `Cargo.toml`, `.env.example`, `.env` (keys only — values not read into docs), `frontend/src/**`, `frontend` configs, `scripts/dev.ps1`, root configs, existing `docs/*.md` | `Cargo.lock` / `package-lock.json` contents (dependency trees not audited); binary assets; runtime behaviour; live feed APIs; actual DB state |

Modules analysed: backend 7 top-level modules (`api`, `config`, `errors`,
`infrastructure`, `jobs`, `profile`, `resume`) with 51 source files;
frontend 12 TS/TSX files + 7 CSS files.

## 3. Documentation completion and consistency

| Check | Result |
|---|---|
| All requested files exist in `docs/` | ✅ 15 essential + FEATURE_TRACKER, DEVELOPMENT_ROADMAP, AI_CONTEXT, PROJECT_RULES, PROJECT_AUDIT_REPORT, plus CODEBASE_HEALTH_REPORT (Phase 4 output) |
| Relative links between docs | ✅ All resolve (checked by script) |
| Mermaid diagrams | ✅ Reviewed by hand for syntax (12 diagrams: flowchart, sequence, ER). Not rendered with mermaid-cli |
| Setup commands vs config | ✅ Ports (3000/5173), proxy, scripts (`dev`, `build`, `lint`, `preview`), crate name, migration path, env vars match the code. ⚠️ Not executed |
| API docs vs `lib.rs` | ✅ All 75 method/path combinations (route handlers) documented |
| DB docs vs migrations | ✅ All 17 tables, columns, checks, indexes |
| Old docs vs code | ❌ `architecture.md` §2/§6, `development.md` §2, `job-discovery.md` status table and root README mentioned the removed Anthropic fallback and/or called Milestone 2 features "planned". Root README updated; the older docs are kept and flagged |
| Code comments referencing docs | ❌ `docs/job-intelligence.md` is referenced (freshness.rs, dedup.rs, migration 10) but does not exist |

## 4. Critical and high issues

No **Critical** issues. **High:**

1. ~~**H1** UI URL extraction~~ and ~~**H2** "Analyze fit"~~ — fixed 2026-12-09.
2. **H6** Inbox status changes send only `{status}` to an endpoint that
   requires the full job (found while fixing H1/H2).
3. **H3/H4** Resume claims can be moved or re-cited, defeating the
   evidence guarantee (`resume/store.rs`, `resume/validate.rs`).
4. **H5** Milestone 2 backend has no UI.
5. **M18 (treated as High)** Backend build/test state unknown.

Full list: [CODEBASE_HEALTH_REPORT.md](CODEBASE_HEALTH_REPORT.md).

## 5. Security observations

See [SECURITY_DOCUMENTATION.md](SECURITY_DOCUMENTATION.md):
- **Confirmed:** no auth (by design), SSRF and unbounded body in extract,
  spoofed browser user agent, uploaded files never deletable.
- **Potential:** cross-site and DNS-rebinding access to the localhost API.
- **Not found:** SQL injection, XSS sinks, panics on untrusted input.

## 6. Feature completion

See [FEATURE_TRACKER.md](FEATURE_TRACKER.md):
- **Completed:** 19 rows.
- **Partially completed:** 4.
- **Broken:** 2 (both UI).
- **Not implemented:** 12, including the planned milestones and UI for
  existing APIs.
- **Needs investigation:** 2.

## 7. Undocumented modules (before this pass)

`jobs/dedup.rs`, `jobs/freshness.rs`, `jobs/intelligence.rs`,
`jobs/jd_extract.rs`, `jobs/worker.rs`, migration `202612100001`, and the
endpoints `/jobs/analysis/retry-failed`, `/jobs/{id}/analysis/status`,
`/jobs/{id}/lifecycle`, `/jobs/{id}/workspace`. All are now covered in
FEATURES §4, API §5 and DATABASE §3.2.

## 8. Assumptions and unknowns

| # | Item | Status |
|---|---|---|
| U1 | Does the backend compile with current crate versions and Rust ≥1.85? | Unknown — no toolchain |
| U2 | Do the tests pass? | Unknown |
| U3 | Does the frontend build with TypeScript ~7.0 / Vite 8? | Unknown — `npm install` not run |
| U4 | Do the live feed/board APIs still match the adapter mappings? | Unknown — fixtures only |
| U5 | Is `strict` enabled implicitly by TypeScript 7? | Not confirmed |
| U6 | Node.js minimum version | Assumed from Vite's published requirements, not from the repo |
| U7 | Project history | No Git history; CHANGELOG reconstructed from migration names and comments |
| U8 | Purpose of the `restored_project` folder name | Assumed to be a restored copy of the original repo; `.git` absent |
| U9 | `storage/` directory | Reserved; no code writes to it |
| U10 | Whether the local `backend/.env` values are valid | Not inspected (secrets) |

## 9. Recommended next steps (production-readiness for local use)

1. `git init` and commit (BASE-01).
2. Install Rust 1.85+, then run `cargo fmt --check`, `cargo clippy` and
   `cargo test` against a **separate test database**; fix what fails
   (BASE-02).
3. `npm ci`, `npm run build`, `npm run lint` (BASE-03); smoke test the main
   flows (BASE-04).
4. Fix BUG-08 (inbox status changes) and add the first
   frontend tests (TEST-01).
5. Fix BUG-03 (resume claim integrity) and BUG-04 (import apply).
6. Add Host/Origin guard middleware (SEC-01) and the extract SSRF guard
   (SEC-02).
7. Add CI (CI-01) running steps 2–3 on every change.
8. Format and split `Jobs.tsx`/`api/jobs.ts` (ARCH-01), then build the
   Milestone 2 UI (FEAT-01…03).
9. Serve the built frontend from Axum (ARCH-03) for a single-binary local
   install; add a backup script (DEP-02).
10. Then continue with product Milestones 3–6 (FUT-01…04).

Ordered task list with acceptance criteria:
[DEVELOPMENT_ROADMAP.md](DEVELOPMENT_ROADMAP.md).
