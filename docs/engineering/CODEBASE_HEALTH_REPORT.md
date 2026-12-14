# Codebase Health Report

Static review of all backend (`backend/src`, `backend/tests`, migrations) and
frontend (`frontend/src`, config) files, 2026-12-09. Nothing was compiled or
executed (no Rust toolchain on this machine). The high-severity items were
re-checked by hand against the cited lines.

Severity: **Critical** (data loss/security in normal use) · **High**
(feature broken or core guarantee violated) · **Medium** · **Low**.
Priority: **P1** next · **P2** soon · **P3** when touching the area.

No Critical issues were found. No SQL injection, no `dangerouslySetInnerHTML`,
and no `unwrap`/`panic` risk on untrusted data in non-test code.

## High

| ID | Issue | Location | Impact | Recommendation | Priority |
|---|---|---|---|---|---|
| H1 | ~~URL extraction result read with the wrong shape~~ **Fixed 2026-12-09** | `frontend/src/components/Jobs.tsx` `extract` | Now reads `draft`, fills all fields, shows method + warnings | — | Done |
| H2 | ~~"Analyze fit" stored the `202` status as the analysis; no polling~~ **Fixed 2026-12-09** | `Jobs.tsx` `runAnalysis`/`watchAnalysis` | Now polls `/analysis/status` (queue position, elapsed time), loads the result when done, stops when the drawer closes/switches | — | Done |
| H3 | Resume edits: claims matched by id across the whole resume, so a verified bullet can be moved to another employer and keep its evidence/status | `backend/src/resume/store.rs:445-511` | Breaks the "every claim grounded in evidence" guarantee | Match claims within the same entry (`record_id`); treat moved claims as new | P1 |
| H4 | Re-validation trusts client `evidence[].id`; any real record id passes | `backend/src/resume/validate.rs:316-330` | Bullet under employer A can cite employer B's record and pass the number/tech checks | Restrict evidence to the entry's own record (+ skills/evidence notes) | P1 |
| H6 | ~~Inbox status changes sent only `{status}` to a full-replacement PUT~~ **Fixed (Milestone 2)** | `Jobs.tsx` `changeStatus` → `PATCH /jobs/{id}` (`api/jobs.rs` `patch_job`) | Status/notes now use the partial endpoint | — | Done |
| H5 | ~~No UI for Milestone 2 features~~ **Fixed (Milestone 2)**: Job Workspace, inbox views, lifecycle override | `JobWorkspace.tsx`, `Jobs.tsx` | Retry-failed still has no button | — | Done |

## Medium

| ID | Issue | Location | Impact | Recommendation | Priority |
|---|---|---|---|---|---|
| M1 | Resume import apply: `truncate(..,200)` appends "…" (201 chars into VARCHAR(200)); optional fields up to 600 chars into VARCHAR(50–200) | `resume/import.rs:183,223,239,266,279`; `jobs/text.rs:223` | 500 error part-way through apply | Truncate to column size without exceeding; per-column limits | P1 |
| M2 | Import apply not transactional; only skills have a unique guard | `resume/import.rs:296`, `api/resume.rs:442-453` | Partial inserts; duplicates on retry | Wrap in a transaction; re-check duplicates at apply time | P2 |
| M3 | Lost updates: `regenerate_section`, `save_content`, `confirm_claim` do read-modify-write without an `updated_at` check | `resume/store.rs:552-751` | A user's edit can be overwritten by a slow regeneration | Optimistic concurrency (as `approve` already does) | P2 |
| M4 | Number check is a substring match ("4%" passes against "40%") | `resume/validate.rs:239` | Invented metrics can pass | Token/number-boundary matching | P2 |
| M5 | Claim `decision` (accepted/rejected) stored but never read | `resume/store.rs:451-453` | A rejected-but-included claim is exported and doesn't block approval | Exclude rejected claims or remove the field | P2 |
| M6 | `profile_changed` flips to true after confirming a claim (evidence is part of the profile hash) | `resume/profile.rs:286` | Misleading "profile changed" warning | Exclude evidence created by this version from the hash, or document | P3 |
| M7 | SSRF + unbounded body in URL extraction; spoofed browser UA | `jobs/extract.rs:150-170`, `jobs/mod.rs:~296` | Local network probing (with S2), memory spikes | Block private ranges, cap the body, use the honest UA | P2 |
| M8 | No Host/Origin check; raw-body endpoints accept cross-site `text/plain` POSTs | `api/search.rs` | A malicious web page can trigger searches; DNS rebinding could read data | Host/Origin middleware | P2 |
| M9 | Board import treats Lever results capped at 50 pages as a full listing | `api/jobs.rs:401`, `jobs/sources/lever.rs:147` | False "missed" checks → wrongly expired jobs | Skip `record_board_check` when the fetch has a page-cap warning | P2 |
| M10 | When Ollama is unreachable at pass start, every job in the pass is marked failed (docs say "stay pending") | `jobs/intelligence.rs:147,218-225`, `jobs/ollama.rs:60,92` | Mass failures needing manual retry | Keep jobs pending on transient errors, or fix the docs | P2 |
| M11 | Frontend polling stops forever after one transient error | `JobSearchPanel.tsx:45-55`, `SearchProfiles.tsx:254-264`, `ResumeStudio.tsx:204-210` | Progress view freezes at "running" | Retry with backoff | P2 |
| M12 | Stale/racing loads: no `AbortController`; analysis of a previous job can show for a new one | `Jobs.tsx:60,63`, `ResumeStudio.tsx:165-218` | Wrong data shown | Abort or guard by id | P2 |
| M13 | Inbox loads at most 300 jobs, filters/counts client-side; full reload every 5 s during analysis | `api/jobs.ts:136`, `JobSearchPanel.tsx:50` | Wrong counts with more jobs; needless load | Use server-side `status/search/view/offset`; refresh only changed rows | P2 |
| M14 | Career-record type/length errors return 500 | `api/career.rs` (`jsonb_populate_record`) | Poor UX; opaque errors | Validate types/lengths → 400; map 23505 → 409, 23514 → 400 | P2 |
| M15 | Unreadable minified source | `Jobs.tsx` (multi-KB lines), `api/jobs.ts`, `Jobs.css` | Hard to review/maintain | Format with Prettier; split components | P2 |
| M16 | ~550 lines of dead legacy code | `jobs/matching.rs` (all but `extract_json`), `sources::fetch_board` (sources.rs:714) | Maintenance cost, confusion | Move `extract_json` to `text.rs`/`ollama.rs`; delete the rest | P3 |
| M17 | Very large functions | `search::upsert_posting` (~200 lines), `analysis::analyze_jd` (~186), `fit::analyze_fit` (~160), `search::run_search` (~157), `validate::Validator::claim` (~170) | Hard to test/change | Extract steps | P3 |
| M18 | Backend not verified to build | whole crate | Unknown compile/test state | Install Rust 1.85+, run fmt/clippy/test | P1 |

## Low

| ID | Issue | Location | Recommendation |
|---|---|---|---|
| L1 | Stray empty file | `backend/src/jobs/ollama_tail.tmp` | Delete |
| L2 | Tombstone file | `backend/src/jobs/ai.rs` | Delete |
| L3 | Unused template assets | `frontend/src/assets/{hero.png,react.svg,vite.svg}`, `frontend/public/icons.svg` | Delete |
| L4 | Unused devDependencies | `@vitejs/devtools`, `@vitejs/devtools-rolldown`, `@vitejs/devtools-vite` | Remove |
| L5 | Unused column `job_search_preferences.boards`; `resume_versions.profile_snapshot` written never read; `RESUME_PROMPT_VERSION` unused | migrations, `resume/generate.rs:33` | Use or document |
| L6 | Four copies of fetch/`handleResponse`, inconsistent network-error handling | `frontend/src/api/*.ts` | One shared `request()` |
| L7 | Duplicated helpers: 4 truncate functions, priority SQL twice, 3 reqwest clients, keyword matching in `Filter` and `PostingText` | `jobs/*` | Consolidate |
| L8 | Regexes compiled per call | `analysis.rs:878`, `jd_extract.rs:231` | `OnceLock`/`LazyLock` |
| L9 | `ILIKE` search doesn't escape `%`/`_` | `api/jobs.rs:248` | Escape |
| L10 | `queued_for_analysis` overcounts | `search.rs:1357` | Count actual queue transitions |
| L11 | `analyze_and_store` final update lacks `WHERE analysis_status='running'` | `intelligence.rs:219` | Add guard |
| L12 | 15-min stale-run reaping can fail a slow but live run | `search.rs:484` | Heartbeat column |
| L13 | Non-transactional update + event | `api/jobs.rs` `update_job` | Transaction |
| L14 | Inconsistent status codes (career create 200, delete JSON body vs 204 elsewhere) | `api/career.rs` | Document; align in a v2 |
| L15 | `health_test.rs` panics without `DATABASE_URL` (others skip) | `tests/health_test.rs` | Skip like the others |
| L16 | Stale UI labels ("Milestone 1" footer, fixed "active" nav, `<title>frontend</title>`, template README) | `App.tsx:165,193,201`, `index.html`, `frontend/README.md` | Update |
| L17 | Accessibility: drawer without `role="dialog"`/Escape/focus trap; clickable `<article>`s with nested buttons; unlabeled "×" | `Jobs.tsx:76-77` | Fix semantics |
| L18 | Missing client validation (required markers without `required`, min>max experience) | `CareerData.tsx:350`, `SearchProfiles.tsx` | Add |
| L19 | ZIP unpack cap truncates silently; no CRC check | `resume/zip.rs:129` | Error on cap |
| L20 | Repeated profile loads/index rebuilds (n²) and 7 queries per `GET /resume/versions/{id}` | `resume/generate.rs:171`, `store.rs:187` | Cache per request |
| L21 | Stale docs and code comments referencing the non-existent `docs/ai/job-intelligence.md`; old docs describe the removed Anthropic fallback | `docs/*.md`, `freshness.rs:7`, `dedup.rs:3`, migration 10 | Update/redirect |
| L22 | `tsconfig` doesn't set `strict` explicitly; oxlint has no exhaustive-deps rule | `frontend/tsconfig.app.json`, `.oxlintrc.json` | Set explicitly |
| L23 | Multiple approved resumes possible for versions whose job was deleted (`job_id` NULL) | `uq_resume_versions_one_approved` | Acceptable; document |

## Summary by category

| Category | Count |
|---|---|
| Broken integrations (frontend ↔ backend) | H6, H5 (H1, H2 fixed) |
| Core-guarantee/validation gaps | H3, H4, M4, M5, M14 |
| Data integrity / concurrency | M1, M2, M3, M9, M10, L11–L13 |
| Security | M7, M8 (see [SECURITY_DOCUMENTATION.md](../security/SECURITY_DOCUMENTATION.md)) |
| Performance | M13, L8, L20 |
| Dead/unused code | M16, L1–L5 |
| Maintainability | M15, M17, L6, L7 |
| UX/accessibility | M11, M12, L16–L18 |
