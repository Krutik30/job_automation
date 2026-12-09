# Feature Tracker

Statuses are based on code inspection only; **nothing was executed** in
this pass (see [PROJECT_AUDIT_REPORT.md](PROJECT_AUDIT_REPORT.md)).
"Completed" = implemented end to end in code, with tests where noted.

Legend: **Completed** · **Partially Completed** · **Not Implemented** ·
**Needs Investigation** · **Broken**

| Feature | Status | Related Files | Dependencies | Priority | Notes |
|---|---|---|---|---|---|
| Health / readiness | Completed | `api/health.rs` | DB | — | `health_test.rs` (needs DB) |
| AI status | Completed | `jobs/ollama.rs`, `api/search.rs`, `JobSearchPanel.tsx` | Ollama | — | |
| User profile | Completed | `api/profile.rs`, `profile/mod.rs`, `App.tsx` | — | — | Singleton |
| Career records CRUD (6 types) | Completed | `api/career.rs`, `CareerData.tsx`, `api/career.ts` | Profile | Medium | Type/length errors → 500 (M14) |
| Evidence file storage | Not Implemented | `career_evidence.storage_key` | — | Low | Column + text field only |
| Manual job entry | Completed | `api/jobs.rs`, `jobs/mod.rs`, `Jobs.tsx` | — | — | |
| Job status / notes / events | Completed | `api/jobs.rs` `patch_job`, `JobWorkspace.tsx` | — | — | Status/notes via `PATCH /jobs/{id}`; timeline in the workspace (Milestone 2, not yet run) |
| URL job extraction — backend | Completed | `jobs/extract.rs` | Network | Medium | SSRF/body cap (M7) |
| URL job extraction — UI | Completed | `Jobs.tsx` `extract` | backend extract | — | Fixed 2026-12-09 (was H1); checked in the browser against a stand-in API |
| Fit analysis — backend queue/worker/watchdog | Completed | `jobs/{worker,intelligence,jd_extract,fit,analysis}.rs` | Ollama optional | — | Unit tests; no DB tests |
| Fit analysis — UI ("Analyze fit") | Completed | `Jobs.tsx` `runAnalysis`/`watchAnalysis` | analysis API | — | Fixed 2026-12-09 (was H2): polls status, shows result; checked against a stand-in API |
| Analysis status / retry failed — UI | Not Implemented | `api/jobs.ts` (unused wrappers) | API exists | Medium | |
| Freshness / repost / lifecycle — backend | Completed | `jobs/freshness.rs`, `search.rs`, `api/jobs.rs` | — | — | `closed` only via manual override |
| Freshness views / lifecycle override — UI | Completed | `Jobs.tsx` view filter, `JobWorkspace.tsx` | API | — | Milestone 2, not yet run |
| Cross-source dedup + source links | Completed | `jobs/dedup.rs`, `search.rs` | — | — | No DB integration test |
| Job Opportunity Workspace — API | Completed | `api/jobs.rs:get_workspace` | — | — | |
| Job Opportunity Workspace — UI | Completed | `JobWorkspace.tsx` | API | — | Milestone 2, not yet run |
| Quick search (Remotive/Jobicy/Remote OK) | Completed | `jobs/search.rs`, `jobs/sources/*`, `JobSearchPanel.tsx` | Feeds | — | `feed_search_test.rs` |
| Quick-search preferences editing — UI | Not Implemented | `PUT /jobs/search/preferences` unused | API | Low | Only keywords editable |
| Search profiles CRUD/duplicate/run | Completed | `jobs/profiles.rs`, `SearchProfiles.tsx` | search engine | — | `search_profiles_test.rs` (DB) |
| Scheduled profile runs | Completed | `profiles::spawn_scheduler` | backend running | — | In-process only |
| Inbox filter by search profile | Completed | `Jobs.tsx`, `GET /jobs?search_profile_id` | — | — | Client-side filtering over 300 jobs |
| Inbox pagination / server-side filters | Partially Completed | `api/jobs.rs` (supports), `api/jobs.ts:136` (300 cap) | — | Medium | M13 |
| Board preview / import (Greenhouse, Lever, Ashby) — backend | Completed | `jobs/sources/*`, `api/sources.rs`, `api/jobs.rs:import_board` | Network | — | `source_adapters_test.rs`; Lever cap issue (M9) |
| Board preview / import — UI | Completed (import) | `SourceManagement.tsx` | API | — | Preview has no UI; Recruitee + Workable added |
| Resume JD analysis | Completed | `resume/jd.rs` | Ollama optional | — | |
| Resume generation + validation | Partially Completed | `resume/{generate,validate,story,store}.rs` | Ollama optional | **High** | Claim-moving/cross-citation bypass (H3, H4); substring number check (M4) |
| Resume editing / confirm / regenerate | Partially Completed | `resume/store.rs`, `ResumeStudio.tsx` | — | Medium | Lost updates (M3); `decision` unused (M5) |
| Resume approval / versions / duplicate | Completed | `resume/store.rs` | — | — | DB-tested |
| Resume export DOCX/PDF/TXT | Completed | `resume/export.rs`, `zip.rs` | — | — | Allowed for drafts; long words overflow in PDF |
| Resume import (upload, extract, apply) | Partially Completed | `resume/import.rs`, `api/resume.rs` | Ollama required | Medium | Apply can 500 / not atomic (M1, M2) |
| Anthropic fallback | Not Implemented (removed) | `jobs/ai.rs` tombstone | — | — | Old docs still mention it |
| Prepare Application / application tracking | Not Implemented | — | Resume approval | Planned (M3–M4) | Sidebar placeholder |
| Interview preparation | Not Implemented | — | Applications | Planned (M5) | Sidebar placeholder |
| Dashboard / career intelligence | Not Implemented | — | Applications | Planned (M6) | Sidebar placeholder |
| Authentication | Not Implemented | — | — | Needed only for non-local use | By design |
| Frontend tests / CI | Not Implemented | — | — | Medium | |
| Backend build & test pass | Needs Investigation | whole crate | Rust 1.85+ | **High** | No toolchain available here; older docs say parts were never compiled |
| Feed field mappings vs live APIs | Needs Investigation | `jobs/sources/*.rs` | Network | Medium | Fixtures only; old roadmap says not re-verified |
