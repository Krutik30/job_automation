# Testing Documentation

## 1. Frameworks

| Layer | Framework | Notes |
|---|---|---|
| Backend unit tests | Rust built-in `#[test]` / `#[tokio::test]` in `#[cfg(test)]` modules | In most modules under `src/jobs` and `src/resume` |
| Backend integration tests | `backend/tests/*.rs` using `tower::ServiceExt::oneshot` against `create_router`, local axum mock servers, JSON fixtures | Some need PostgreSQL |
| Frontend | Node's built-in test runner (`node --test --experimental-strip-types`, Node ≥ 22.6), no extra dependency | `src/help/help.test.ts` only (Help Centre content); otherwise `tsc -b` and `oxlint` |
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
npm test                                     # Help Centre content tests
```

## 3. Integration test inventory

| File | Tests | DB needed | Covers |
|---|---|---|---|
| `health_test.rs` | 1 | **Yes — `expect`s `DATABASE_URL` and panics if unset** | `GET /api/v1/health` → 200 |
| `source_adapters_test.rs` | 10 | No | Greenhouse board and single posting, Lever pagination and 50-page cap warning, Lever single posting, Ashby unlisted/malformed records, HTTP error classification (404/403/500/bad JSON/wrong shape/bad slug), 429 retry, source isolation, determinism |
| `feed_search_test.rs` | 5 | No | Server-side keyword search, a failing feed doesn't block others, one request per keyword + merge, fallback to one request for >3 keywords, disabled sources not called |
| `search_profiles_test.rs` | 2 | Yes (skips with a message if unset) | Profile CRUD, duplicate, schedule fields, route validation, quick-search API unchanged. Fails if another search is running in the same DB. |
| `career_library_test.rs` | 1 | Yes (skip if unset) | Achievements ⇄ contributions sync, partial career updates, duplicate-free contributions and tags, tracks as references, cross-user 404s, variant approval checks, archive on line removal, track deletion keeps assets |
| `composition_test.rs` | 4 | Yes (skip if unset) | Phase 2: rewording a form line keeps the contribution and resets approved wordings, restore without duplicates; blueprints (create, duplicate, unique names, section validation, cross-user 404s); selection analyse with rules only (no AI), learning/missing requirements not claimed, user choices kept on re-analysis, stale revision 409, only approved wordings usable, restore, composition contains only selected lines, independent selections per job, cross-user isolation; review regressions: deleting a contribution/employment used by a selection wording, learning skill inclusion rejected, immutable snapshots and same-user selection on versions, re-import does not re-add a reworded line and restores an archived one as the same contribution |
| `resume_import_test.rs` | 2 | Yes (skip if unset) | Resume onboarding: upload typed by content, owner-only read/download/extract/delete (404 for others), basic extraction, approve/edit/reject, no duplicates on re-submit, replace requires confirmation, traceability rows, delete file vs delete import. No AI or network |
| `ai_gateway_test.rs` | 2 | Yes (skip if unset) | Write-only encrypted provider keys, admin-only configuration, strict online routes blocked without consent (no network calls) |
| `deployment_config_test.rs` | 1 (one function on purpose: it changes environment variables) | Partly (HTTP part skips if unset) | Local-dev defaults unchanged; `AI_EXECUTION_ENABLED=false` disables Ollama config, availability, online providers, gateway calls and worker dispatch; `cloud_lightweight` disables AI even with `OLLAMA_MODEL` and does not probe Ollama; explicit variable beats profile; `/ready` independent of AI; `/system` reports switch and profile; AI-only endpoint returns 400 with the AI-disabled message |
| `resume_store_test.rs` | 4 | 3 yes (skip if unset) / 1 no | Export saved once and served byte for byte; same artifact id; checksum; cross-user 404; draft edit → new artifact, old kept; artifacts immutable; tampered bytes → 409 and integrity report; approved content immutable; label; snapshot of 3 formats; submitted version in library search; version not deletable while referenced; job deletion keeps resume and files; missing file is an error, nothing re-created; storage keys and credential masking |
| `discovery_scope_test.rs` | 9 | 3 yes (skip if unset) / 6 no | Region classification by source hints; scope filtering; URL normalisation; genuine separate vacancies; synonyms never used for dedup; Brave off unless enabled; insert/unchanged; link provenance; region stored; probable duplicate suggested, both kept; different vacancy no suggestion; `/jobs?scope=` lists; unknown only in All; profile scope default/update/validation; per-scope sources validation; duplicate confirm hides (kept, reversible), cross-user 404; intelligence from recorded runs only (measured vs not recorded, per-source rates, own runs only, admin-only provider view, no invented cost) |
| `vectors_test.rs` | 3 | Yes (skip if unset); local mock embedding server | Incremental indexing, no repeated embedding, content-hash and model-version re-index, owner isolation, dimension constraint, deletion cleanup, failure recovery (failed + attempts), same-employer similarity without merging, word-search fallback and owner filter, evidence suggestions degrade to none |
| `migrations_test.rs` | 3 | No | Unique, ordered, well-formed versions; rollback scripts for recent migrations; no mandatory pgvector |
| `system_diagnostics_test.rs` | 1 | Yes (skip if unset) | Diagnostics 401/403/200; measured vs configured labels; no connection string, DB host/password or keys in the response; `/system` has no diagnostics; new settings listed and not editable |
| `resume_test.rs` | 6 | 4 no / 2 yes (skip if unset) | Mock Ollama: evidence-backed generation, fabricated bullets marked unsupported, export omits non-final claims, section regeneration, fallback when Ollama is down or unset. DB: per-job versions, approval read-only, duplicate numbering, superseding; inbox still lists jobs |

Fixtures: `backend/tests/fixtures/{ashby_board,greenhouse_jobs,jobicy,lever_postings,remoteok,remotive}.json`.

DB tests run migrations on the target database and create rows tagged
`resume-test` / `zz-test-*`, removed at the end (not on failure). **Use a
separate test database**, not your real one.

## 4. Unit test coverage (by module)

Unit tests exist in: `jobs/{analysis,dedup,extract,fit,freshness,intelligence,jd_extract,matching,mod,ollama,profiles,search,sources,text,worker}.rs`,
`jobs/sources/*.rs`, `resume/{mod,profile,jd,story,generate,validate,store,export,zip,import}.rs`,
`library.rs`, `composition/{mod,matching,readiness}.rs`, `api/resume.rs` (import outcome lines).
Phase 2 unit tests: requirement support levels, ranking and reasons, learning/excluded skills, variant choice by angle,
composition plan (only selected lines, removed lines and unapproved wordings dropped; only linked evidence; learning
skills dropped; whole-history years), settings validation, readiness (missing evidence does not lower readiness; omitted
sections are not "shown"), tag-only and learning support, wording terms not evidence, short-term/phrase matching,
composed generation without AI, custom export section order.
Intelligence and vector units: `ai/policy.rs` (rules-only never calls, hard switch wins, hybrid only for
unresolved dimensions, low relevance is not a dimension), `vectors` (off by default, model+dimensions required,
independent of AI settings, dimension validation, hashes), `vectors/search_api.rs`, `jobs/fit.rs` (evidence classes,
learning never credited, strong evidence traceable), `jobs/intelligence.rs` (input hash reuse), `dedup` (requisition ids).
Resume Store / discovery units: `resume/library.rs` (formats, LIKE escaping, content hash, deterministic
renderers, HTML escaping), `storage/object.rs` (RFC 4231 HMAC, AWS SigV4 example, config validation),
`jobs/region.rs`, `jobs/scope.rs`, `jobs/synonyms.rs`, `dedup::probable`, `web/provider.rs` (global phrasing,
Brave order), `jobs/discovery_metrics.rs` (health levels, range validation).
Deployment: `config/deployment.rs` (profile defaults, explicit override, invalid profile, warnings) and `api/system.rs`
(`/proc` parsing).
Frontend `help.test.ts`: 20 required sections, unique ids, related/`help:`/glossary/workflow targets, every `HelpLink`
target, real routes, search ranking, no promise of automatic applying, Interview Studio as planned, profiles match the
backend, no secret-looking Vite variables.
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
