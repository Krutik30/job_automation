# Testing Documentation

## 1. Frameworks

| Layer | Framework | Notes |
|---|---|---|
| Backend unit tests | Rust built-in `#[test]` / `#[tokio::test]` in `#[cfg(test)]` modules | In most modules under `src/jobs` and `src/resume` |
| Backend integration tests | `backend/tests/*.rs` using `tower::ServiceExt::oneshot` against `create_router`, local axum mock servers, JSON fixtures | Some need PostgreSQL |
| Frontend | **None** — no test runner, no test files | Type-checking (`tsc -b`) and `oxlint` only |
| End-to-end | **None** | |
| CI | **None** in the repository | |

## 2. Commands

```powershell
cd backend
cargo test                                   # everything (DB tests skip or fail without DATABASE_URL — see §4)
cargo test --lib                             # unit tests only
cargo test --test source_adapters_test       # one integration file
cargo test --test feed_search_test
cargo test --test resume_test
cargo test --test search_profiles_test       # needs DATABASE_URL
cargo test --test health_test                # needs DATABASE_URL (panics otherwise)
cargo test dedup                              # tests whose name contains "dedup"

cd ..\frontend
npm run build                                # type check + bundle
npm run lint
```

## 3. Integration test inventory

| File | Tests | DB needed | Covers |
|---|---|---|---|
| `health_test.rs` | 1 | **Yes — `expect`s `DATABASE_URL` and panics if unset** | `GET /api/v1/health` → 200 |
| `source_adapters_test.rs` | 10 | No | Greenhouse board and single posting, Lever pagination and 50-page cap warning, Lever single posting, Ashby unlisted/malformed records, HTTP error classification (404/403/500/bad JSON/wrong shape/bad slug), 429 retry, source isolation, determinism |
| `feed_search_test.rs` | 5 | No | Server-side keyword search, a failing feed doesn't block others, one request per keyword + merge, fallback to one request for >3 keywords, disabled sources not called |
| `search_profiles_test.rs` | 2 | Yes (skips with a message if unset) | Profile CRUD, duplicate, schedule fields, route validation, quick-search API unchanged. Fails if another search is running in the same DB. |
| `resume_import_test.rs` | 2 | Yes (skip if unset) | Resume onboarding: upload typed by content, owner-only read/download/extract/delete (404 for others), basic extraction, approve/edit/reject, no duplicates on re-submit, replace requires confirmation, traceability rows, delete file vs delete import. No AI or network |
| `ai_gateway_test.rs` | 2 | Yes (skip if unset) | Write-only encrypted provider keys, admin-only configuration, strict online routes blocked without consent (no network calls) |
| `resume_test.rs` | 6 | 4 no / 2 yes (skip if unset) | Mock Ollama: evidence-backed generation, fabricated bullets marked unsupported, export omits non-final claims, section regeneration, fallback when Ollama is down or unset. DB: per-job versions, approval read-only, duplicate numbering, superseding; inbox still lists jobs |

Fixtures: `backend/tests/fixtures/{ashby_board,greenhouse_jobs,jobicy,lever_postings,remoteok,remotive}.json`.

DB tests run migrations on the target database and create rows tagged
`resume-test` / `zz-test-*`, removed at the end (not on failure). **Use a
separate test database**, not your real one.

## 4. Unit test coverage (by module)

Unit tests exist in: `jobs/{analysis,dedup,extract,fit,freshness,intelligence,jd_extract,matching,mod,ollama,profiles,search,sources,text,worker}.rs`,
`jobs/sources/*.rs`, `resume/{mod,profile,jd,story,generate,validate,store,export,zip,import}.rs`.
No unit tests: `jobs/skills.rs`, `api/*`, `config`, `errors`, `profile`.

## 5. Test scenarios worth automating next

| Area | Scenario | Type |
|---|---|---|
| Jobs API | Create → duplicate URL → 409; update status writes event | Integration (DB) |
| Dedup | Two feeds return the same posting → one job, two `job_source_links` | Integration (DB) |
| Freshness | Board import without a posting increments `missed_checks`; state becomes `possibly_expired` | Integration (DB) |
| Worker | Analyze queues → worker completes → status `completed`; watchdog abandons stuck jobs | Integration (DB + mock Ollama) |
| Retry | `retry-failed` re-queues | Integration |
| Career | Wrong type in body → should be 400 (currently 500) | Integration |
| Resume | Moving a verified claim to another entry is rejected | Integration (after fix) |
| Resume | Import apply with long values does not 500 | Integration (after fix) |
| Resume | Concurrent save + regenerate doesn't lose edits | Integration (after fix) |
| Frontend | Extract fills the form from `draft` | Component test (Vitest + Testing Library) |
| Frontend | Analyze polls until completed | Component test |
| E2E | Profile → search profile run (mocked feeds) → analyze → generate resume → approve → export | Playwright |

## 6. Known testing gaps

- No frontend tests at all; the UI bugs found here (extract, analyze — now fixed — and status changes) would
  have been caught by simple component tests.
- No DB integration tests for `upsert_posting`, dedup persistence,
  `record_board_check`, the worker/watchdog, `request_analysis`,
  `retry_failed`.
- No HTTP-level tests for most Resume Studio endpoints or `import::apply`.
- No concurrency tests (read-modify-write races in resume store).
- `health_test.rs` panics instead of skipping without `DATABASE_URL`
  (inconsistent with the other DB tests).
- No CI, so none of this runs automatically.
- **In this documentation pass no tests were run** (no Rust toolchain on the
  machine). The older docs state the Resume Studio and Milestone 1 code had
  "not yet been compiled or run by the developer".
