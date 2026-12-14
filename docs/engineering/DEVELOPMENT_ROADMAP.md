# Development Roadmap

Ordered so each step builds on the previous. IDs are referenced from other
documents. Complexity: S (≤½ day) · M (1–2 days) · L (3+ days). Issue IDs
(H1, M3 …) refer to [CODEBASE_HEALTH_REPORT.md](CODEBASE_HEALTH_REPORT.md).
The product milestones (M3–M6) from the older [roadmap.md](roadmap.md) are
kept in §9.

## 0. Baseline (do first)

| ID | Task | Outcome | Files | Deps | Priority | Cx | Acceptance criteria |
|---|---|---|---|---|---|---|---|
| BASE-01 | `git init` and initial commit | History and safe rollback | repo root | — | Critical | S | `.env` not committed; `git status` clean |
| BASE-02 | Install Rust 1.85+, build and test the backend | Known build state | `backend/` | BASE-01 | Critical | S–M | `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test` pass against a test DB; failures logged as issues |
| BASE-03 | Build and lint the frontend | Known build state | `frontend/` | BASE-01 | Critical | S | `npm run build` and `npm run lint` pass |
| BASE-04 | Manual smoke test of the main flows | Verified feature statuses | — | BASE-02/03 | High | S | Checklist in [TESTING_DOCUMENTATION.md](TESTING_DOCUMENTATION.md) §5 run; FEATURE_TRACKER updated |

## 1. Critical fixes

| ID | Task | Outcome | Files | Deps | Priority | Cx | Acceptance criteria |
|---|---|---|---|---|---|---|---|
| BUG-01 | ~~Fix URL extraction in UI (H1)~~ **Done 2026-12-09** | Extract fills the form | `Jobs.tsx`, `api/jobs.ts` | — | — | S | Met: fields filled, method + warnings shown |
| BUG-02 | ~~Fix "Analyze fit" (H2)~~ **Done 2026-12-09** | Drawer shows the real analysis | `Jobs.tsx`, `api/jobs.ts` | — | — | S–M | Met: queued/running progress, result on completion, failure shown |
| BUG-08 | Fix inbox status changes (H6) | Status dropdown / shortlist work | `Jobs.tsx`, `api/jobs.ts` or `api/jobs.rs` | BASE-02 | High | S | Changing status saves and writes a `status_changed` event |
| BUG-03 | Resume claim integrity (H3, H4) | Claims can't move between entries or cite foreign records | `resume/store.rs`, `resume/validate.rs` | BASE-02 | High | M | New tests: moved claim → re-validated as new; cross-record evidence → unsupported |
| BUG-04 | Import apply robustness (M1, M2) | No 500s; atomic | `resume/import.rs`, `api/resume.rs`, `jobs/text.rs` | BASE-02 | High | S–M | Long values truncated to column size; apply in one transaction; retry doesn't duplicate |
| BUG-05 | Lever page-cap freshness (M9) | No false expiries | `api/jobs.rs`, `sources/lever.rs` | BASE-02 | Medium | S | Capped fetch doesn't call `record_board_check` |
| BUG-06 | Transient Ollama outage handling (M10) | Jobs stay pending instead of mass-failing | `jobs/intelligence.rs`, `worker.rs` | BASE-02 | Medium | S–M | Ollama down → jobs remain/return to pending; docs match |
| BUG-07 | Career validation → 400/409 (M14) | Clear errors | `api/career.rs` | BASE-02 | Medium | S | Wrong type → 400; duplicate skill → 409; check violation → 400 |

## 2. Missing functionality (UI for existing backend)

| ID | Task | Outcome | Files | Deps | Priority | Cx | Acceptance criteria |
|---|---|---|---|---|---|---|---|
| FEAT-01 | Job Opportunity Workspace drawer | Freshness, sources, profile matches, related jobs, events visible | `Jobs.tsx` (split), `api/jobs.ts` | BUG-02, ARCH-01 | High | M | Uses `GET /jobs/{id}/workspace` |
| FEAT-02 | Inbox views + lifecycle override | Filter by new/high-fit/expired…; mark active/expired/closed | `Jobs.tsx` | FEAT-01 | Medium | M | Uses `view` and `PUT /lifecycle` |
| FEAT-03 | Analysis queue UI + "Retry failed" | Visible queue position; one-click retry | `Jobs.tsx`, `JobSearchPanel.tsx` | BUG-02 | Medium | S | Uses `/analysis/status`, `/analysis/retry-failed` |
| FEAT-04 | Quick-search preferences editor | All prefs editable | `JobSearchPanel.tsx` | — | Low | S | Uses `PUT /jobs/search/preferences` |
| FEAT-05 | Company board preview/import UI | Import Greenhouse/Lever/Ashby boards | new component | — | Low | M | Uses `/sources`, `/sources/preview`, `/jobs/import` |
| FEAT-06 | Respect claim `decision` (M5) | Rejected claims excluded | `resume/mod.rs`, `store.rs` | BUG-03 | Medium | S | Rejected claim not exported, not a blocker |
| FEAT-07 | Delete resume imports | Privacy | `api/resume.rs`, `lib.rs`, `ResumeStudio.tsx` | — | Low | S | `DELETE /resume/imports/{id}` |

## 3. Architecture improvements

| ID | Task | Outcome | Files | Deps | Priority | Cx | Acceptance criteria |
|---|---|---|---|---|---|---|---|
| ARCH-01 | Format and split `Jobs.tsx`/`api/jobs.ts` (M15) | Readable code | `frontend/src` | BASE-03 | High | M | Prettier added; Jobs split into list, drawer, form; no behaviour change |
| ARCH-02 | Single frontend `request()` helper (L6) | Consistent errors | `frontend/src/api/*` | ARCH-01 | Medium | S | One implementation; network errors handled everywhere |
| ARCH-03 | Serve `frontend/dist` from Axum | One process/port for local "production" | `lib.rs`, `Cargo.toml` (`tower-http` `fs`) | BASE-02 | Medium | S | `cargo run --release` serves UI and API |
| ARCH-04 | Remove dead code (M16, L1–L5) | Smaller codebase | `jobs/matching.rs`, `ai.rs`, `.tmp`, assets, devDeps | BASE-02 | Low | S | Build/tests pass; `extract_json` moved |
| ARCH-05 | Optimistic concurrency for resume edits (M3) | No lost updates | `resume/store.rs`, `ResumeStudio.tsx` | BUG-03 | Medium | M | Stale `updated_at` → 409; UI reloads |
| ARCH-06 | Refactor large functions (M17) | Testable units | `search.rs`, `analysis.rs`, `fit.rs`, `validate.rs` | TEST-02 | Low | L | Behaviour unchanged by tests |

## 4. Performance

| ID | Task | Outcome | Files | Deps | Priority | Cx | Acceptance criteria |
|---|---|---|---|---|---|---|---|
| PERF-01 | Server-side inbox filtering + pagination (M13) | Scales past 300 jobs | `Jobs.tsx`, `api/jobs.ts` | ARCH-01 | Medium | M | Uses `status`, `search`, `view`, `limit`, `offset`; counts from the server |
| PERF-02 | Stop full inbox reload every 5 s during analysis | Less load | `JobSearchPanel.tsx` | PERF-01 | Low | S | Only changed rows refreshed |
| PERF-03 | Cache compiled regexes, profile index (L8, L20) | Faster analysis/generation | `analysis.rs`, `jd_extract.rs`, `resume/generate.rs`, `store.rs` | BASE-02 | Low | S | Benchmarks not worse |

## 5. Security

| ID | Task | Outcome | Files | Deps | Priority | Cx | Acceptance criteria |
|---|---|---|---|---|---|---|---|
| SEC-01 | Host/Origin guard middleware; require JSON content type (M8) | Blocks cross-site and DNS-rebinding requests | `lib.rs` | BASE-02 | High | S | Foreign `Origin`/`Host` → 403 |
| SEC-02 | SSRF guard + body cap + honest UA in extract (M7) | Safe URL fetching | `jobs/extract.rs`, `jobs/mod.rs` | BASE-02 | Medium | S–M | Private/loopback targets rejected; >4 MB stops reading |
| SEC-03 | Refuse non-loopback bind without a token; optional bearer token | Safe if exposed | `config`, `lib.rs`, frontend client | SEC-01 | Medium | M | Startup error on `0.0.0.0` without `API_TOKEN` |
| SEC-04 | Warn on non-local `OLLAMA_BASE_URL` | Privacy awareness | `main.rs` | — | Low | S | Warning logged |
| SEC-05 | `cargo audit` / `npm audit` | Known vulnerable deps flagged | CI | CI-01 | Medium | S | Audits pass in CI |

## 6. UI/UX

| ID | Task | Outcome | Files | Deps | Priority | Cx | Acceptance criteria |
|---|---|---|---|---|---|---|---|
| UX-01 | Polling resilience + AbortController (M11, M12) | No frozen progress / stale data | `JobSearchPanel`, `SearchProfiles`, `ResumeStudio`, `Jobs` | ARCH-02 | Medium | M | Transient error → retry; quick switching shows correct data |
| UX-02 | Accessibility fixes (L17) | Keyboard/screen-reader usable | `Jobs.tsx`, `App.tsx` | ARCH-01 | Medium | S–M | Dialog semantics, Escape, focus trap, labels |
| UX-03 | Client validation (L18) | Fewer server errors | `CareerData.tsx`, `SearchProfiles.tsx` | — | Low | S | Required fields, min ≤ max |
| UX-04 | Update stale labels/title/README (L16) | Polished app | `App.tsx`, `index.html`, `frontend/README.md` | — | Low | S | — |
| UX-05 | Refresh profile after import apply | No reload needed | `App.tsx`, `CareerData.tsx`, `ResumeStudio.tsx` | — | Low | S | Applied records appear immediately |

## 7. Testing

| ID | Task | Outcome | Files | Deps | Priority | Cx | Acceptance criteria |
|---|---|---|---|---|---|---|---|
| TEST-01 | Frontend test setup (Vitest + Testing Library) | Regression safety | `frontend/` | BASE-03 | High | S | Tests for BUG-01/02 |
| TEST-02 | DB integration tests: upsert/dedup, board check, worker, retry | Coverage of M2 | `backend/tests/` | BASE-02 | High | M | Tests pass on a clean DB |
| TEST-03 | Resume HTTP tests incl. import apply and concurrency | Coverage | `backend/tests/resume_test.rs` | BUG-03/04 | Medium | M | — |
| TEST-04 | Make `health_test` skip without DB (L15) | Consistent | `tests/health_test.rs` | — | Low | S | — |
| TEST-05 | E2E happy path (Playwright, mocked feeds/Ollama) | Whole-flow check | new | TEST-01 | Low | L | Runs in CI |

## 8. Deployment readiness

| ID | Task | Outcome | Files | Deps | Priority | Cx | Acceptance criteria |
|---|---|---|---|---|---|---|---|
| CI-01 | GitHub Actions (or similar): fmt, clippy, test with Postgres service, npm build/lint | Automatic checks | `.github/workflows/` | BASE-01..03 | High | M | Green on main |
| DEP-01 | Release packaging script (backend binary + dist) | One-step local install | `scripts/` | ARCH-03 | Low | S | Documented in DEPLOYMENT_GUIDE |
| DEP-02 | Backup script (`pg_dump`) | Recoverability | `scripts/` | — | Low | S | Restore tested |
| DOC-01 | Retire/redirect outdated docs; fix `docs/ai/job-intelligence.md` references | Single truth | `docs/`, code comments | — | Low | S | No contradictions |

## 9. Future enhancements (product milestones)

| ID | Milestone | Summary | Deps |
|---|---|---|---|
| FUT-01 | M3 Resume ↔ Application | Resume Readiness Score, export history, Prepare Application (approved version required), manual "submitted" | BUG-03, FEAT-06 |
| FUT-02 | M4 Application tracking | List, workspace, status transitions, follow-ups, timeline | FUT-01 |
| FUT-03 | M5 Interview preparation | Rounds, questions, Resume Defense, STAR help, mock interviews | FUT-02 |
| FUT-04 | M6 Career intelligence | Dashboard, conversion metrics, skill demand, learning recommendations | FUT-02 |
| FUT-05 | Additional sources | India-focused/legitimate public boards after terms review | — |
| FUT-06 | Later | Gmail integration (explicit OAuth), browser extension | SEC-03 |

## Suggested order

BASE-01 → BASE-02 → BASE-03 → BASE-04 → BUG-08 → TEST-01 → BUG-03 →
BUG-04 → SEC-01 → CI-01 → ARCH-01 → ARCH-02 → BUG-05..07 → SEC-02 → TEST-02 →
FEAT-01 → FEAT-03 → FEAT-02 → UX-01 → PERF-01 → ARCH-03 → remaining items →
FUT-01…
