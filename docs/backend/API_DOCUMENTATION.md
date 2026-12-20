# API Documentation

- **Base URL:** `http://127.0.0.1:3000/api/v1` (dev frontend uses relative `/api/v1` via the Vite proxy).
- **Format:** JSON request and response bodies (`Content-Type: application/json`), except resume export (file bytes).
- **Authentication:** **none.** Single-user local app; every endpoint is open to anything that can reach the port. See [SECURITY_DOCUMENTATION.md](../security/SECURITY_DOCUMENTATION.md).
- **Route registry:** `backend/src/lib.rs` (`create_router`). Handlers: `backend/src/api/*.rs`.
- **Body limit:** axum default 2 MB; `POST /resume/imports` 12 MB.

## 1. Errors

All handler errors use `AppError` (`backend/src/errors/app_error.rs`):

```json
{ "error": "BAD_REQUEST", "message": "Job title is required" }
```

| HTTP | `error` | Meaning |
|---|---|---|
| 400 | `BAD_REQUEST` | Validation failure (message is user-facing) |
| 404 | `NOT_FOUND` | Resource missing |
| 409 | `CONFLICT` | Duplicate, read-only, busy, approval blocked |
| 500 | `INTERNAL_SERVER_ERROR` | Unexpected error; generic message, details only in the log |
| 502 | `UPSTREAM_ERROR` | Job board / feed / Ollama failure (message explains it) |
| 503 | `SERVICE_UNAVAILABLE` | `/ready` when the DB is unreachable |

Malformed JSON or wrong types for typed bodies are rejected by axum's `Json`
extractor (400/415/422, **plain-text body, not the JSON format above**).
Career-record endpoints accept `serde_json::Value`, so a wrong value *type*
there surfaces as a 500 from PostgreSQL.

## 1a. Authentication (Milestone 5.1)

Every endpoint except those marked *public* needs the `jsos_session` cookie
(`fetch(..., { credentials: 'include' })`). POST, PUT, PATCH and DELETE also
need `X-CSRF-Token: <csrf_token from login or /auth/me>`. Missing session →
401; bad CSRF or non-admin on an admin route → 403. User data is always
scoped to the caller, and another user's ids answer 404.

| Method | Path | Notes |
|---|---|---|
| GET | `/auth/setup-status` | *public* — `{needs_setup, setup_enabled}` |
| POST | `/auth/setup` | *public, one-time* — `{setup_token, email, display_name?, password}` → 201, sets cookie, `{user, csrf_token}` |
| POST | `/auth/login` | *public* — `{email, password}` → sets cookie, `{user, csrf_token, session_expires_at}`; generic 401; rate limited (429) |
| POST | `/auth/logout` | revokes this session, clears cookie |
| POST | `/auth/logout-all` | revokes all of the caller's sessions |
| GET | `/auth/me` | `{user, csrf_token}` |
| POST | `/auth/password` | `{current_password, new_password}` → 204; other sessions revoked |
| GET / DELETE | `/auth/sessions`, `/auth/sessions/{id}` | own sessions only |
| POST | `/auth/reset` | *public* — `{token, new_password}`; single use, 60 min |
| GET / PUT | `/account/settings` | `{auto_prepare_on_interest: bool \| null}` |
| GET / POST | `/admin/users` | admin — list / create `{email, display_name?, password, role}` (temporary password) |
| PUT | `/admin/users/{id}` | admin — `{display_name?, email?, role?, enabled?}`; last admin protected |
| POST | `/admin/users/{id}/reset` | admin — `{token, expires_at}` shown once |
| POST | `/admin/users/{id}/revoke-sessions` | admin |
| GET | `/config` | admin — settings (value, source, editable, restart_required, secret masked), AI settings, workers, providers, system |
| PUT | `/config/{key}` | admin — `{value: string \| null}`; validated; infrastructure keys → 400 |
| POST | `/ai/workers` | admin — `{id, kind}` → `{secret}` shown once |
| DELETE | `/ai/workers/{id}/credentials` | admin — revoke a provisioned worker |
| DELETE | `/resume/imports/{id}` | delete one of your uploaded resumes (file and text) |

A temporary password (`must_change_password`) limits a session to `/auth/*` and `/account/*` (403 `PASSWORD_CHANGE_REQUIRED`). `POST /jobs/extract` refuses private, loopback and metadata addresses (400).

## 2. Health

| Method | Path | Response |
|---|---|---|
| GET | `/health` | `200 {"status":"healthy","application":"<APP_NAME>","version":"0.1.0"}` |
| GET | `/ready` | `200 {"status":"ready","database":"connected","ai_execution":"direct\|workers","ai_execution_enabled":bool,"ai_available":bool,"workers_online":n,"leader":bool}`; `503` if `SELECT 1` fails. Never depends on AI. |
| GET | `/system` | signed in — deployment, database (label, name, id, location, latest migration), AI mode/policy/availability, workers, `ai_execution_enabled`, `online_ai_enabled`, `deployment_profile {id, label, summary}` |
| GET | `/system/diagnostics` | **admin** — resolved profile; `database` (connected, round_trip_ms, pool_open, pool_idle, size_bytes, latest_migration); `ai` (switch and source, mode, online providers ready, available_now, workers_online, tasks_pending); `scheduler` (discovery times, leader, last cycle, searches running, analyses waiting); `storage` (backend, writable); `memory` (Linux `/proc` only). Live values are `{value, source:"measured"}`; unavailable = `null`. No connection strings, hosts, keys or user data. 401 anonymous, 403 non-admin. |
| GET | `/ai/status` | `OllamaStatus`: `provider`, `configured`, `base_url`, `model`, `reachable`, `version`, `model_available`, `available_models[]`, `timeout_seconds`, `num_ctx`, `num_predict`, `error`. With `AI_EXECUTION_ENABLED=false` it returns at once (`reachable:false`, `error` = the AI-disabled message) without contacting Ollama. |

## 3. Profile (`api/profile.rs`)

| Method | Path | Body | Response |
|---|---|---|---|
| GET | `/profile` | — | `UserProfile` or `null` |
| POST | `/profile` | `ProfileInput` | `201 UserProfile`; `409` if one exists |
| PUT | `/profile` | `ProfileInput` | `200 UserProfile`; `404` if none |

`ProfileInput`: `full_name` (required, ≤150 chars), `email` (optional; must
contain `@` and `.`), `headline`, `professional_summary`, `phone`,
`location`, `linkedin_url`, `github_url`, `portfolio_url`. Blank strings are
stored as `null`. Other length limits are enforced only by the DB column
sizes (→ 500 on overflow).

## 4. Career records (`api/career.rs`)

Six resources share one generic implementation (macro `resource_handlers!`).
All require an existing profile (`404 "Create your profile before adding career data"`).

| Method | Path | Response |
|---|---|---|
| GET | `/{resource}` | `200 [record]` ordered by `display_order` (experiences, projects, skills) or `created_at` |
| POST | `/{resource}` | `200 record` (note: 200, not 201) |
| PUT | `/{resource}/{id}` | `200 record`; full replacement of allowed columns; `404` |
| DELETE | `/{resource}/{id}` | `200 {"message":"Record deleted successfully"}`; `404` |

| `{resource}` | Table | Allowed fields | Required |
|---|---|---|---|
| `experiences` | `work_experiences` | company_name, job_title, employment_type, location, start_date, end_date, is_current, description, achievements[], display_order | company_name, job_title |
| `projects` | `projects` | name, role, description, technologies[], project_url, repository_url, start_date, end_date, outcomes, display_order | name |
| `skills` | `skills` | name, category, proficiency (`beginner`…`expert`), years_experience, display_order | name |
| `education` | `education` | institution, degree, field_of_study, location, start_date, end_date, grade, description | institution |
| `certifications` | `certifications` | name, issuing_organization, issue_date, expiry_date, credential_id, credential_url | name |
| `evidence` | `career_evidence` | title, evidence_type (`document`/`link`/`note`), description, source_url, storage_key, recorded_at | title, evidence_type |

Unknown fields → `400 "Unknown field: x"`. Dates are `YYYY-MM-DD`. Check
constraints (date order, enums) and duplicate skill names produce `500`
(not mapped to 400/409).

## 5. Jobs (`api/jobs.rs`)

### `GET /jobs`
Query: `status` (one of `new, awaiting_review, reviewed, shortlisted, rejected, applied`),
`search` (ILIKE on company/title/location), `search_profile_id` (UUID),
`view` (`all, new, recent, reposted, possibly_expired, expired, high_fit, needs_analysis, analysis_failed, shortlisted, rejected`),
`limit` (default 50, clamped 1–500), `offset`.
Response: `JobListItem[]` newest first — job summary fields,
`description_preview` (320 chars), analysis (`fit_score`, `fit_label`,
`fit_confidence`, `analysis_status`, `analysis_error`, `analysis_model`,
`matching_skills`, `missing_skills`, `match_explanation`, timestamps),
freshness (`freshness`, `freshness_reason`, `first_seen_at`, `last_seen_at`,
`last_verified_at`, `reposted_at`, `lifecycle_override`), `source_count`.

### `POST /jobs`
Body `JobInput`: `company` (required, ≤200), `title` (required, ≤250),
`location`, `work_arrangement` (`remote|hybrid|onsite|unknown`),
`employment_type`, `salary_text`, `salary_min`, `salary_max`,
`salary_currency`, `source`, `source_job_id`, `job_url` (must start with
`http://`/`https://`), `description`, `notes`, `posted_at`.
Response `201 Job`; `409` if the normalized URL (or, without URL, the
fingerprint) already exists.

### `GET /jobs/{id}` · `PUT /jobs/{id}` · `DELETE /jobs/{id}`
- PUT body: full `JobInput` **plus** optional `status`, `decision_notes`.
  Replaces all job fields; records a `status_changed` or `updated` event;
  sets `reviewed_at` for reviewed/shortlisted/rejected.
- DELETE → `204`; cascades to analyses, events, source links, profile matches;
  resume versions keep a `NULL` `job_id`.

### `POST /jobs/extract`
Body `{"url": "https://..."}` → `ExtractResult {draft: JobInput, method, warnings[]}`.
Fetches the URL server-side (Greenhouse/Lever/Ashby API if recognised,
otherwise JSON-LD `JobPosting`, otherwise page text). Nothing is saved.
Errors → 400 with message.

### `POST /jobs/import`
Body `{source, board, keywords?, location?}` where `source` ∈
`greenhouse|lever|ashby` (optional if `board` is a board URL).
Imports the board's postings filtered by keywords/location; records a
full-board check for freshness. Response `ImportBoardResponse`: `source`,
`board`, `fetched`, `imported`, `duplicates`, `updated`, `unchanged`,
`rejected`, `skipped`, `missing_from_board`, `jobs[]`. Errors: 400 invalid
board, 404 board not found, 502 upstream. *No frontend UI uses this.*

### Analysis
| Method | Path | Response |
|---|---|---|
| POST | `/jobs/{id}/analyze` | `202 AnalysisStatusView` — queues (does not wait); idempotent while queued/running |
| GET | `/jobs/{id}/analysis/status` | `AnalysisStatusView`: `status` (`not_requested|pending|running|completed|failed`), `label`, `error`, `attempts`, `trigger`, `requested_at`, `started_at`, `finished_at`, `elapsed_seconds`, `timeout_seconds`, `queue_position`, `worker_active`, `ai_configured` |
| GET | `/jobs/{id}/analysis` | `AnalysisResponse`: `method` (`ai|rules`), `model`, `jd_analysis`, `fit_analysis`, `fit_score`, `fit_label`, `description_hash`, `warnings`, `match_details` (legacy), timestamps; `404` if never analyzed |
| POST | `/jobs/analysis/retry-failed` | `202 {"queued": n}` |

### Freshness, events, workspace
| Method | Path | Body / Response |
|---|---|---|
| PUT | `/jobs/{id}/lifecycle` | Body `{state: "active"|"expired"|"closed"|null, note?}` (note ≤500 chars). Response `FreshnessView`. Records `lifecycle_corrected` event. |
| GET | `/jobs/{id}/events` | `JobEvent[]` newest first |
| GET | `/jobs/{id}/workspace` | `{job, freshness, analysis_status, analysis, sources[], profile_matches[], related_jobs[], events[]}` |

## 6. Sources (`api/sources.rs`)

| Method | Path | Body | Response |
|---|---|---|---|
| GET | `/sources` | — | `[{id, name, board_hint, capabilities}]` for greenhouse, lever, ashby |
| POST | `/sources/preview` | `{source?, board, limit? (1–200, default 50)}` | `PreviewResponse` — postings, rejected/skipped records, warnings. Nothing saved. |

## 7. Discovery (`api/search.rs`)

### Quick search
| Method | Path | Body / Query | Response |
|---|---|---|---|
| POST | `/jobs/search` | Optional `{keywords?: string[], wait_seconds?: 0–120 (default 60)}`; empty body allowed | `200 SearchRunView` if finished within the wait, else `202`. If a search is already running: `202` with that run and `notice`. `400` if no sources enabled. |
| GET | `/jobs/search/runs` | `limit` (default 20), `profile_id` | `SearchRunView[]` |
| GET | `/jobs/search/runs/latest` | — | `SearchRunView`; `404` if none |
| GET | `/jobs/search/runs/{id}` | — | `SearchRunView` |
| GET | `/jobs/search/preferences` | — | `SearchPreferences` |
| PUT | `/jobs/search/preferences` | Partial `{keywords, locations, work_modes, excluded_keywords, excluded_companies, enabled_sources, max_results_per_source, max_age_days, auto_analyze}` | `SearchPreferences`. `enabled_sources` ⊆ `remotive, jobicy, remoteok`. *No UI.* |

`SearchRunView`: `id`, `status` (`running|completed|partial|failed`),
`trigger` (`manual|scheduled`), timestamps, `sources_attempted`,
`sources_succeeded`, `sources_failed`, counters (`discovered`, `matched`,
`inserted`, `updated`, `unchanged`, `duplicates`, `skipped`, `rejected`,
`failed`, `queued_for_analysis`, `analyzed`, `analysis_failed`,
`awaiting_analysis`), `analysis_state`, `analysis_message`, `ai_model`,
`source_results[]`, `error`, `profile_id`, `profile_name`, `notice?`.

### Search profiles
| Method | Path | Response |
|---|---|---|
| GET | `/jobs/search/profiles` | `SearchProfile[]` |
| POST | `/jobs/search/profiles` | `201 SearchProfile` |
| GET | `/jobs/search/profiles/career-defaults` | `CareerDefaults` (inferred years, recent titles, career skills) |
| GET | `/jobs/search/profiles/{id}` | `SearchProfile` |
| PUT | `/jobs/search/profiles/{id}` | `SearchProfile` — full replacement; omitted fields take defaults |
| DELETE | `/jobs/search/profiles/{id}` | `204`; jobs and runs kept |
| POST | `/jobs/search/profiles/{id}/duplicate` | `201 SearchProfile` |
| POST | `/jobs/search/profiles/{id}/run` | Same contract as `POST /jobs/search` (`{wait_seconds?}`) |

`ProfileInput` (all optional, `#[serde(default)]`): `name` (required
non-empty, ≤100, unique case-insensitive → 409), `description`, `enabled`,
`job_titles`, `title_synonyms`, `include_keywords`, `exact_phrases`,
`exclude_keywords`, `skills: [{name, category?, classification}]`
(classification `demonstrated|needs_strengthening|learning|interested`),
`domain_tags`, `locations`, `work_modes`, `employment_types`,
`experience_mode` (`any|profile|manual`), `min_experience_years`,
`max_experience_years`, `salary_min`, `salary_currency`,
`preferred_companies`, `excluded_companies`, `enabled_sources`,
`max_results_per_source` (1–500), `max_age_days` (1–365), `auto_analyze`,
`schedule_enabled`, `schedule_interval_hours` (1–168). Detailed list/length
limits: `backend/src/jobs/profiles.rs` (`validate`).

## 8. Resume Studio (`api/resume.rs`)

Error mapping: not found → 404; no profile / invalid → 400; read-only, busy,
blocked, conflict → 409; Ollama failure → 502; DB → 500.

| Method | Path | Body | Response / errors |
|---|---|---|---|
| POST | `/resume/jd-analysis` | `{job_id}` | `{job_id, analysis: JdProfile, warnings[]}`; nothing stored; rules fallback with warning if Ollama fails |
| GET | `/resume/versions` | query `job_id?` | `VersionSummary[]` (≤200, newest first, includes `coverage_score`) |
| POST | `/resume/versions` | `{job_id}` | `202 ResumeVersion` (`status: "generating"`); poll `GET /resume/versions/{id}`. 400 description < 50 chars or empty profile; 409 generation already running for the job. Composes from the job's saved career selection (created with the recommendations when missing); the version fails with a message when the selection includes no employment and no project |
| GET | `/resume/versions/{id}` | — | `ResumeVersion` + `profile_changed`, `approval_blockers`; since Phase 2 also `selection_id`, `selection_revision`, `blueprint_id`, `selection` (immutable snapshot), `selection_changed`, `readiness` |
| PUT | `/resume/versions/{id}` | `{content: ResumeContent}` | Save edits (drafts only → else 409). Limits: ≤600 chars per statement, ≤30 bullets per entry, ≤12 summary sentences. Changed statements are re-validated. |
| POST | `/resume/versions/{id}/regenerate` | `{section, record_id?}` — section ∈ `headline, summary, skills, experience, projects, education, certifications` | `ResumeVersion`; 502 if AI needed and unavailable |
| POST | `/resume/versions/{id}/claims/{claim_id}/confirm` | empty or `{note?}` (≤2000) | Confirms a statement; stores a `career_evidence` note |
| POST | `/resume/versions/{id}/approve` | — | Approves (read-only afterwards), supersedes the previous approved version for the job; 409 with blockers |
| POST | `/resume/versions/{id}/duplicate` | — | `201` new draft with `parent_version_id` |
| GET | `/resume/versions/{id}/export` | query `format=docx|pdf|txt|text`, `disposition=inline?` | File bytes with `Content-Disposition`, `Cache-Control: no-store`. Allowed for **any** status with content. Unsupported/excluded statements are omitted. |
| GET | `/resume/imports` | — | ≤50 import summaries |
| POST | `/resume/imports` | `{file_name?, content_type?, data_base64?, text?}` | `201 ImportView`. PDF, DOCX or UTF-8 text (type detected from the content; `.doc` and scanned PDFs rejected with a reason), file ≤8 MB, text 50–200 000 chars. Stored per `FILE_STORAGE` |
| GET | `/resume/imports/{id}` | — | `ImportView`: proposals (with `status`, `uncertain`, `notes`, `source_excerpt`, `duplicate_of`), `extraction_method`, `ai_configured`, file metadata |
| GET | `/resume/imports/{id}/file` | — | Original upload as an attachment (detected type, `nosniff`); 404 when deleted |
| DELETE | `/resume/imports/{id}/file` | — | Removes only the original file; text, proposals and traceability stay → `ImportView` |
| POST | `/resume/imports/{id}/extract?mode=auto\|ai\|basic` | — | `auto` (default): AI through the gateway (route `resume_import`), basic text rules when AI is not configured or fails (notice in `extraction_error`). `ai`: 400 if not configured, 502 on failure. `basic`: rules only. Earlier decisions are kept |
| POST | `/resume/imports/{id}/apply` | `{keys[], edits?: {key: {field: value}}, replace?: key[], confirm_replace?: bool, reject?: key[]}` | One transaction, import row locked. Approved proposals are inserted; duplicates are skipped unless in `replace` **and** `confirm_replace` (400 otherwise); personal details fill empty fields only unless replaced. Edits are validated per field. Each write is traced in `resume_import_records`. → `{inserted: [{kind,label,id,action}], skipped[], import}` |

Version `status`: `generating → draft → approved → superseded`, or `failed`.

## 8a. Career Library (`api/library.rs`)

All routes are scoped to the signed-in user; another user's ids answer 404.
`asset_type` ∈ `experience|project|skill|education|certification|contribution|evidence` (`track` for tags).

| Method | Path | Body | Result |
|---|---|---|---|
| GET | `/library` | — | `{assets, contributions, tracks, tags, tag_links, track_items, evidence_links, variants, suggested_tracks, tag_categories}` |
| POST | `/library/contributions` | `{experience_id | project_id, kind?, text}` | `201 Contribution`; 409 for the same text under the same record |
| PUT / DELETE | `/library/contributions/{id}` | `{kind?, text?, display_order?, archived?}` | Edits the user's fact; approved variants return to draft when the text changes |
| POST | `/library/tracks` · PUT/DELETE `/library/tracks/{id}` | `{name, description?, is_default?, archived?}` | One default per user; 409 for a duplicate name; delete removes memberships only |
| PUT / DELETE | `/library/tracks/{id}/items/{asset_type}/{asset_id}` | `{relevance?: primary|secondary}` (JSON body required for PUT) | 204 |
| POST | `/library/tags` · PUT/DELETE `/library/tags/{id}` | `{category, name}` | POST returns the existing tag for a duplicate (case-insensitive) |
| PUT / DELETE | `/library/tags/{id}/links/{asset_type}/{asset_id}` | — | 204 |
| PUT / DELETE | `/library/evidence/{id}/links/{asset_type}/{asset_id}` | — | 204 |
| POST | `/library/contributions/{id}/variants` | `{angle, text, track_id?, approve?}` | User wording; `approve` refused (400) when it adds numbers |
| POST | `/library/contributions/{id}/variants/draft` | `{angle, track_id?}` | AI draft via the gateway (purpose `resume`); always `draft`; 400 if AI not configured, 502 on AI failure |
| PUT / DELETE | `/library/variants/{id}` | `{angle?, text?, track_id?}` | Any edit returns it to draft |
| POST | `/library/variants/{id}/approve` · `/reject` | — | Approve re-runs the checks |

Change to existing career routes: `PUT /experiences|projects|skills|education|certifications|evidence/{id}`
now update only the fields present in the body.

Phase 2 changes: `PUT /library/contributions/{id}` returns 409 when a new text
or a restore (`archived: false`) would duplicate an active contribution of the
same record. Rewording a line in `PUT /experiences/{id}` (`achievements`)
keeps the same contribution (same id, tags, tracks, evidence, variants; its
approved variants return to draft).

## 8b. Resume Blueprints and job-specific selections (`api/composition.rs`)

Scoped to the signed-in user; another user's ids answer 404. Errors: 400
invalid input, 404 not found, 409 conflict (duplicate name, stale revision),
502 AI failure.

| Method | Path | Body | Result |
|---|---|---|---|
| GET | `/blueprints` | — | `Blueprint[]` (≤200, with `items`) |
| POST | `/blueprints` | `{name, description?, track_id?, section_order?, max_experiences?, max_bullets_per_experience?, max_projects?, max_skills?, target_pages?, preferred_angle?, use_approved_variants?, ai_tailoring?, is_default?, archived?, items?: [{asset_type, asset_id, preference: prefer|exclude}]}` | `201 Blueprint`; omitted settings take defaults; 409 duplicate name (case-insensitive); 404 for a track/asset/tag that is not the caller's |
| GET · PUT · DELETE | `/blueprints/{id}` | PUT: same body as POST (replaces settings and preferences) | `Blueprint` / 204. Deleting keeps job selections and versions (their `blueprint_id` becomes null) |
| POST | `/blueprints/{id}/duplicate` | — | `201 Blueprint` named "… (copy)" |
| GET | `/jobs/{id}/selection` | — | `SelectionView`; 404 until analysed |
| POST | `/jobs/{id}/selection/analyze` | empty or `{blueprint_id?: uuid|null, track_id?: uuid|null, settings?, reanalyze_jd?, reset_choices?}` (absent = keep, `null` = none) | `SelectionView`. Runs the JD analysis only the first time or with `reanalyze_jd` (AI via the gateway, purpose `resume`; rules fallback with a warning). Keeps items the user changed unless `reset_choices`. 409 when the selection was saved while the analysis ran |
| PUT | `/jobs/{id}/selection` | `{revision, settings?, items: [{asset_type, asset_id, included, position, variant_id?, options?: {include_description}}]}` | `SelectionView`; 409 when `revision` is stale; 400 when `variant_id` is not an approved variant of that contribution, or when including a skill marked learning/interested; assets that were not candidates may be added (ownership checked) |
| POST | `/jobs/{id}/selection/restore` | — | `SelectionView` with the recommendations (user choices dropped) |

`SelectionView`: `{id, job_id, job_title, job_company, blueprint_id, blueprint_name, track_id, revision, settings, jd_analysis, requirements[], items[], summary, job_fit, blueprint_hint, profile_changed, analyzed_at, updated_at, warnings[]}`.
`requirements[]`: `{key, kind, importance, text, support: strong|partial|missing, learning, supported_by[], explanation}`.
`items[]`: `{asset_type, asset_id, parent_type, parent_id, label, detail, text, included, recommended, origin, user_override, variant_id, wording, variants[], position, score, reasons[], requirement_keys[], options, evidence[], tags[], available, learning}`.
Design: [CAREER_INTELLIGENCE.md](../architecture/CAREER_INTELLIGENCE.md).

## 9. Outbound HTTP calls made by the backend

| Target | URL pattern | Used by |
|---|---|---|
| Remotive | `https://remotive.com/api/remote-jobs?limit=…[&search=…]` | search |
| Jobicy | `https://jobicy.com/api/v2/remote-jobs?count=…[&tag=…]` | search |
| Remote OK | `https://remoteok.com/api` | search |
| Greenhouse | `https://boards-api.greenhouse.io/v1/boards/{board}/jobs?content=true` | preview, import, extract |
| Lever | `https://api.lever.co/v0/postings/{company}?mode=json&skip=&limit=100` | preview, import, extract |
| Ashby | `https://api.ashbyhq.com/posting-api/job-board/{org}?includeCompensation=true` | preview, import, extract |
| Ollama | `{OLLAMA_BASE_URL}/api/chat`, `/api/tags`, `/api/version` | AI |
| Any user URL | `POST /jobs/extract` | extract |

## 10. Endpoints without frontend usage

`GET /ready`, `GET /sources`, `POST /sources/preview`, `POST /jobs/import`,
`PUT /jobs/search/preferences`, `GET /jobs/search/profiles/{id}`,
`GET /jobs/{id}/analysis/status`, `POST /jobs/analysis/retry-failed`,
`GET /jobs/{id}/events`, `GET /jobs/{id}/workspace`,
`PUT /jobs/{id}/lifecycle` (the last five have client wrappers in
`frontend/src/api/jobs.ts` that no component calls).

## 8c. Resume Store, India / Global discovery and Discovery Intelligence (Dec 2026)

Resume Store ([RESUME_STORE](../architecture/RESUME_STORE.md)):

| Method | Path | Notes |
|---|---|---|
| GET | `/resume/library` | `q`, `company`, `title`, `from`, `to` (dates), `application_status` (status or `none`), `format`, `submitted`, `limit`, `offset` |
| GET | `/resume/library/{id}` | `{entry, artifacts[], history[]}` |
| PUT | `/resume/library/{id}/label` | `{label}` → 204 |
| GET | `/resume/versions/{id}/export?format=pdf\|docx\|html\|txt` | **changed:** returns the saved artifact for the current content (saved on first use); headers `X-Resume-Artifact-Id`, `X-Content-SHA256` |
| POST | `/resume/versions/{id}/artifacts` | `{format, rerender?}` → 201 new / 200 existing |
| GET | `/resume/artifacts/{id}` | exact saved bytes; 409 when missing or checksum mismatch (never re-rendered) |
| GET | `/admin/resume-artifacts/integrity` | admin; `{checked, ok, missing[], checksum_mismatch[], unreadable[], orphan_files[]}` |

Applications gain `submitted_resume_version_id`.

Discovery ([INDIA_AND_GLOBAL](../discovery/INDIA_AND_GLOBAL.md), [DEDUPLICATION](../discovery/DEDUPLICATION.md), [DISCOVERY_INTELLIGENCE](../discovery/DISCOVERY_INTELLIGENCE.md)):

| Method | Path | Notes |
|---|---|---|
| GET | `/jobs` | new params `scope` (india · global · all), `region`, `include_duplicates`; rows gain `region`, `country_code`, `eligibility`, `duplicate_of`, `possible_duplicates` |
| — | `/jobs/search/profiles` | profiles gain `discovery_scope` (default `india`; omitted on update = unchanged) |
| GET | `/discovery/scopes` | sources per scope and your choices |
| PUT | `/discovery/scopes/{india\|global}` | `{enabled_sources: [...] \| null}` |
| GET | `/jobs/duplicates?status=pending\|confirmed\|dismissed\|all` | possible duplicates |
| POST | `/jobs/duplicates/{id}` | `{decision: "confirm", keep}` \| `{decision: "dismiss"}` \| `{decision: "reopen"}` → 204 |
| GET | `/discovery/intelligence` | `from`, `to`, `scope` (any · india · global · all), `source`; your runs only |
| GET | `/discovery/intelligence/admin` | admin: provider usage and caps, registry |
| POST | `/discovery/providers/searxng/health` | admin; one test query |

## 8d. Intelligence, vectors and integrity (Dec 2026)

| Method | Path | Notes |
|---|---|---|
| GET | `/system` | adds `intelligence_mode` (effective) and `configured_intelligence_mode` |
| GET | `/system/vectors` | embedding / vector availability and your own indexing counts (no endpoints or credentials) |
| GET | `/system/diagnostics` | adds `vectors` (all users, counts only) |
| GET | `/search/semantic?q=&types=job,contribution,project&scope=&limit=` | your own records; `{mode: semantic\|deterministic, reason, items[]}` |
| GET | `/resume/artifacts/{id}/manifest` | generation manifest derived from immutable rows |
| POST | `/admin/resume-artifacts/migrate?batch=` | admin; verified, resumable move into the configured storage backend |
| — | `/jobs/{id}/analysis` | fit gains `evidence_coverage`, `uncertainty`; skills gain `evidence_class` |
| — | `/jobs/{id}/selection` | gains `semantic_evidence[]` (hints, never proof) |

