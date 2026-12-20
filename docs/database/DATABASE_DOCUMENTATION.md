# Database Documentation

- **Engine:** PostgreSQL 13+ (migrations use the built-in `gen_random_uuid()`).
- **Access:** SQLx 0.8 with runtime (non-macro) queries — `sqlx::query`,
  `query_as`, `query_scalar` with bound parameters. No compile-time
  `query!` macros, so no `DATABASE_URL` is needed at build time.
- **Pool:** `PgPoolOptions` with `max_connections(10)`, `acquire_timeout(10s)`
  (`backend/src/infrastructure/database.rs`).
- **Schema source of truth:** SQL files in `backend/migrations/`, embedded with
  `sqlx::migrate!("./migrations")` and applied automatically at backend
  startup. There is no ORM and no down-migrations.

Every fact below was read from the migration files. Column lists are
complete as of migration `202612100001`.

## 1. Migration history

| # | File | Adds / changes |
|---|---|---|
| 1 | `202612050001_create_user_profiles.sql` | `user_profiles` (id, full_name, email, timestamps) |
| 2 | `202612050002_expand_user_profiles.sql` | Profile columns: headline, summary, phone, location, LinkedIn/GitHub/portfolio URLs |
| 3 | `202612050003_create_career_data.sql` | Singleton index on `user_profiles`; `work_experiences`, `projects`, `skills`, `education`, `certifications`, `career_evidence` |
| 4 | `202612060001_create_jobs.sql` | `jobs`, `job_analyses`, `job_events` |
| 5 | `202612070001_job_discovery_mvp.sql` | Source/analysis columns on `jobs`; component scores on `job_analyses`; `job_search_preferences`; `job_search_runs` |
| 6 | `202612070002_search_run_analysis_counts.sql` | Analysis-phase counters on `job_search_runs` |
| 7 | `202612080001_resume_studio.sql` | `resume_imports`, `resume_versions` |
| 8 | `202612080002_resume_studio_constraints.sql` | One-approved-per-job index, version/approval checks |
| 9 | `202612090001_job_search_profiles.sql` | `job_search_profiles`, `job_search_profile_matches`; profile columns on `job_search_runs` |
| 10 | `202612100001_job_intelligence.sql` | Analysis lifecycle, freshness and repost columns on `jobs`; `job_source_links` (+ backfill) |
| 11 | `202612110001_job_source_settings.sql` | `job_source_settings` (per-source enable/sync state) |
| 12 | `202612120001_discovery_cycles.sql` | `discovery_cycles` (twice-daily automated discovery; one running cycle) |
| 13 | `202612130001_applications.sql` | `applications` (one per job), application statuses |
| 14 | `202612140001_ai_workers.sql` | `ai_workers`, `ai_tasks` (leased AI task queue), `ai_settings` |
| 15 | `202612150001_environments_and_strict_routing.sql` | `system_meta` (database id); strict `local_only` / `cloud_only` policies |
| 16 | `202612160001_users_and_ownership.sql` | `users`, `user_sessions`, `password_reset_tokens`, `user_settings`, `app_settings`; `user_id` ownership on every user-owned table; provisioned worker credentials |
| 17 | `202612170001_audit_hardening.sql` | Audit fixes (unsafe application links cleared, AI payload retention, constraints) — see the audit report |
| 18 | `202612180001_internet_discovery.sql` | `discovery_targets`, `discovery_target_syncs`, `search_provider_usage` (+ seed) |
| 19 | `202612190001_ai_gateway.sql` | `ai_providers` (encrypted keys), `ai_task_routes`, `ai_usage`; AI consent/limit columns on `user_settings` |
| 20 | `202612200001_onboarding_storage_compute.sql` | `resume_imports` file metadata and storage location (`storage_backend`, `storage_key`, `file_size`, `file_sha256`, `extraction_method`, `file_deleted_at`; size/hash backfilled); `resume_import_records` (traceability); `ai_workers.task_types` and `capabilities`; pending-task purpose index |
| 21 | `202612210001_career_library.sql` | `career_contributions` (backfilled from `achievements`), `career_tracks`, `career_track_items`, `career_tags`, `career_tag_links`, `career_evidence_links`, `contribution_variants`; link-cleanup and achievements⇄contributions triggers ([CAREER_LIBRARY.md](../architecture/CAREER_LIBRARY.md)) |
| 22 | `202612220001_career_intelligence.sql` | Career Library integrity (ownership triggers via `career_asset_owner`, composite `(id, user_id)` keys NOT VALID, contribution integrity, in-place rewording and locking in the sync triggers, variant reset trigger, conditional unique active text); `resume_blueprints`, `resume_blueprint_items`, `job_resume_selections`, `job_resume_selection_items`; `resume_versions.selection_id/selection_revision/blueprint_id/selection_snapshot`; `uq_jobs_id_user` ([CAREER_INTELLIGENCE.md](../architecture/CAREER_INTELLIGENCE.md)) |
| 23 | `202612230001_composition_review_fixes.sql` | Ownership triggers re-check only changed references (fixes deleting a contribution/employment used by a selection wording); `trg_resume_versions_selection` (immutable `selection_snapshot`, same-user selection and blueprint); `career_contributions.source_text` (first recorded text, backfilled with the sync trigger disabled) |
| 24 | `202612240001_resume_store.sql` | `resume_artifacts` (saved files: format, content/bytes SHA-256, template/renderer versions, storage backend/key or BYTEA, provenance; immutable, owner-checked, RESTRICT to versions); `resume_versions.label`; approved-content trigger; `applications.submitted_resume_version_id` (RESTRICT) + `submitted_artifact_ids`, backfilled for submitted applications; `resume_imports` may use `object` storage |
| 25 | `202612240002_discovery_scope_provenance.sql` | `job_search_profiles.discovery_scope` (india if all locations Indian, else all); `discovery_scope_settings`; `jobs.region/country_code/eligibility/region_rules_version/duplicate_of`; provenance on `job_source_links` (canonical URL, content hash, extraction method, parser version, last fetched, listing status); `job_duplicate_candidates` (pair-unique, owner trigger); run metrics on `job_search_runs` (`scope`, `metrics_version`, reasons, regions, candidates, expired, outside scope); view `search_provider_usage_monthly` |
| 26 | `202612240003_intelligence_vectors_integrity.sql` | Artifact guard allows only verified location moves; `trg_application_submission_guard`; `jobs.india_eligible` (backfilled from region/eligibility); `job_search_runs.metrics` (v2); `job_duplicate_candidates.kind`; `same_requisition` link reason; `application_cover_letter_history` + trigger; `embedding_models`, `vector_entries` (REAL[], owner, dimension check) with source-deletion triggers. No extension required. |

## 2. Entity relationship diagram

```mermaid
erDiagram
    user_profiles ||--o{ work_experiences : "profile_id (CASCADE)"
    user_profiles ||--o{ projects : "profile_id (CASCADE)"
    user_profiles ||--o{ skills : "profile_id (CASCADE)"
    user_profiles ||--o{ education : "profile_id (CASCADE)"
    user_profiles ||--o{ certifications : "profile_id (CASCADE)"
    user_profiles ||--o{ career_evidence : "profile_id (CASCADE)"
    user_profiles ||--o{ resume_imports : "profile_id (SET NULL)"
    user_profiles ||--o{ resume_versions : "profile_id (SET NULL)"

    jobs ||--o| job_analyses : "job_id UNIQUE (CASCADE)"
    jobs ||--o{ job_events : "job_id (CASCADE)"
    jobs ||--o{ job_source_links : "job_id (CASCADE)"
    jobs ||--o{ job_search_profile_matches : "job_id (CASCADE)"
    jobs ||--o{ resume_versions : "job_id (SET NULL)"
    jobs |o--o{ jobs : "repost_of (SET NULL)"

    job_search_profiles ||--o{ job_search_profile_matches : "profile_id (CASCADE)"
    job_search_profiles |o--o{ job_search_runs : "profile_id (SET NULL)"
    job_search_runs |o--o{ job_search_profiles : "last_run_id (SET NULL)"
    job_search_runs |o--o{ job_search_profile_matches : "first/last_run_id (SET NULL)"

    resume_imports |o--o{ resume_versions : "source_import_id (SET NULL)"
    resume_versions |o--o{ resume_versions : "parent_version_id (SET NULL)"

    job_search_preferences {
        smallint id PK "always 1"
    }
```

`job_search_preferences` is a standalone single-row table (no foreign keys).

## 3. Tables

### 3.1 Career profile

#### `user_profiles` (single row)
| Column | Type | Null | Default | Notes |
|---|---|---|---|---|
| `id` | UUID | PK | — | Generated by the backend (`Uuid::new_v4`) |
| `full_name` | VARCHAR(150) | NOT NULL | | Required, ≤150 chars (validated in `profile/mod.rs`) |
| `email` | VARCHAR(255) | yes | | Loose validation (`@` and `.`) |
| `headline` | VARCHAR(200) | yes | | |
| `professional_summary` | TEXT | yes | | |
| `phone` | VARCHAR(30) | yes | | |
| `location` | VARCHAR(200) | yes | | |
| `linkedin_url`, `github_url`, `portfolio_url` | TEXT | yes | | |
| `created_at`, `updated_at` | TIMESTAMPTZ | NOT NULL | `NOW()` | |

Constraint: `user_profiles_singleton_idx` — `UNIQUE ((true))` makes the table
hold at most one row. A second `POST /profile` returns `409`.

#### `work_experiences`
| Column | Type | Null | Default |
|---|---|---|---|
| `id` | UUID PK | | `gen_random_uuid()` |
| `profile_id` | UUID FK → `user_profiles` ON DELETE CASCADE | NOT NULL | |
| `company_name` | VARCHAR(200) | NOT NULL | |
| `job_title` | VARCHAR(200) | NOT NULL | |
| `employment_type` | VARCHAR(50) | yes | |
| `location` | VARCHAR(200) | yes | |
| `start_date`, `end_date` | DATE | yes | |
| `is_current` | BOOLEAN | NOT NULL | `FALSE` |
| `description` | TEXT | yes | |
| `achievements` | TEXT[] | NOT NULL | `'{}'` |
| `display_order` | INTEGER | NOT NULL | `0` |
| `created_at`, `updated_at` | TIMESTAMPTZ | NOT NULL | `NOW()` |

Checks: `end_date >= start_date` (when both set); `NOT is_current OR end_date IS NULL`.

#### `projects`
`id`, `profile_id` (FK CASCADE), `name` VARCHAR(200) NOT NULL, `role`
VARCHAR(150), `description` TEXT, `technologies` TEXT[] NOT NULL `'{}'`,
`project_url` TEXT, `repository_url` TEXT, `start_date`/`end_date` DATE,
`outcomes` TEXT, `display_order` INT NOT NULL 0, timestamps.
Check: `end_date >= start_date`.

#### `skills`
`id`, `profile_id` (FK CASCADE), `name` VARCHAR(150) NOT NULL, `category`
VARCHAR(100), `proficiency` VARCHAR(30), `years_experience` NUMERIC(4,1),
`display_order` INT NOT NULL 0, timestamps.
Checks: `proficiency IN ('beginner','intermediate','advanced','expert')`;
`years_experience >= 0`. Unique: `uq_skills_profile_name (profile_id, LOWER(name))`.

#### `education`
`id`, `profile_id` (FK CASCADE), `institution` VARCHAR(200) NOT NULL,
`degree` VARCHAR(150), `field_of_study` VARCHAR(200), `location`
VARCHAR(200), `start_date`/`end_date` DATE, `grade` VARCHAR(100),
`description` TEXT, timestamps. Check: `end_date >= start_date`.

#### `certifications`
`id`, `profile_id` (FK CASCADE), `name` VARCHAR(200) NOT NULL,
`issuing_organization` VARCHAR(200), `issue_date`/`expiry_date` DATE,
`credential_id` VARCHAR(200), `credential_url` TEXT, timestamps.
Check: `expiry_date >= issue_date`.

#### `career_evidence`
`id`, `profile_id` (FK CASCADE), `title` VARCHAR(200) NOT NULL,
`evidence_type` VARCHAR(30) NOT NULL — `IN ('document','link','note')`,
`description` TEXT, `source_url` TEXT, `storage_key` TEXT (no file storage
is implemented; the column is unused by upload logic), `recorded_at`
TIMESTAMPTZ, timestamps. Resume Studio stores user-confirmed facts here as
`note` evidence.

Indexes: `idx_<table>_profile` on `profile_id` for all six career tables.

### 3.2 Jobs

#### `jobs` — the canonical job record
| Column | Type | Null | Default | Notes |
|---|---|---|---|---|
| `id` | UUID PK | | `gen_random_uuid()` | |
| `company` | VARCHAR(200) | NOT NULL | | |
| `title` | VARCHAR(250) | NOT NULL | | |
| `location` | VARCHAR(250) | yes | | |
| `work_arrangement` | VARCHAR(20) | NOT NULL | `'unknown'` | `remote`/`hybrid`/`onsite`/`unknown` |
| `employment_type` | VARCHAR(60) | yes | | |
| `salary_text` | VARCHAR(200) | yes | | |
| `salary_min`, `salary_max` | BIGINT | yes | | `min >= 0`, `max >= min` |
| `salary_currency` | VARCHAR(10) | yes | | |
| `source` | VARCHAR(50) | NOT NULL | `'manual'` | `manual`, `remotive`, `jobicy`, `remoteok`, `greenhouse`, `lever`, `ashby` |
| `source_job_id` | VARCHAR(200) | yes | | Greenhouse ids are `board:id` |
| `job_url` | TEXT | yes | | |
| `url_normalized` | TEXT | yes | | Used for duplicate detection |
| `fingerprint` | TEXT | NOT NULL | | Company/title/location fingerprint |
| `description` | TEXT | NOT NULL | `''` | |
| `status` | VARCHAR(30) | NOT NULL | `'new'` | `new`, `awaiting_review`, `reviewed`, `shortlisted`, `rejected`, `applied` |
| `decision_notes`, `notes` | TEXT | yes | | |
| `posted_at` | DATE | yes | | As reported by the source |
| `reviewed_at` | TIMESTAMPTZ | yes | | Set when status becomes reviewed/shortlisted/rejected |
| `created_at`, `updated_at` | TIMESTAMPTZ | NOT NULL | `NOW()` | |
| `apply_url` | TEXT | yes | | (m5) |
| `source_metadata` | JSONB | NOT NULL | `'{}'` | (m5) tags, department, `board`, … |
| `content_hash` | TEXT | yes | | (m5) change detection |
| `last_seen_at` | TIMESTAMPTZ | yes | | (m5) last time any linked source returned it |
| `analysis_status` | VARCHAR(20) | NOT NULL | `'not_requested'` | (m5) `not_requested`/`pending`/`running`/`completed`/`failed` |
| `analysis_error` | TEXT | yes | | (m5) |
| `analysis_attempts` | INTEGER | NOT NULL | `0` | (m5) |
| `analysis_requested_at` | TIMESTAMPTZ | yes | | (m5) queue order |
| `analysis_started_at`, `analysis_finished_at` | TIMESTAMPTZ | yes | | (m10) |
| `analysis_trigger` | VARCHAR(20) | yes | | (m10) `manual`/`search`/`recovery` |
| `first_seen_at` | TIMESTAMPTZ | NOT NULL | `NOW()` | (m10) backfilled from `created_at` |
| `last_verified_at` | TIMESTAMPTZ | yes | | (m10) own source confirmed it |
| `missed_checks` | INTEGER | NOT NULL | `0` | (m10) consecutive full-board fetches without it; `>= 0` |
| `source_closed_at` | TIMESTAMPTZ | yes | | (m10) no adapter sets it yet |
| `reposted_at` | TIMESTAMPTZ | yes | | (m10) |
| `repost_count` | INTEGER | NOT NULL | `0` | (m10) `>= 0` |
| `repost_of` | UUID FK → `jobs` ON DELETE SET NULL | yes | | (m10) `<> id` |
| `lifecycle_override` | VARCHAR(20) | yes | | (m10) `active`/`expired`/`closed` |
| `lifecycle_note` | TEXT | yes | | (m10) |

(m5 = migration 5, m10 = migration 10.)

Freshness state (`new | active | possibly_expired | expired | reposted |
closed`) is **derived in SQL at read time** (`jobs/freshness.rs`
`STATE_SQL`/`REASON_SQL`), never stored.

Indexes: `idx_jobs_status`, `idx_jobs_created_at (DESC)`,
`idx_jobs_fingerprint`, `idx_jobs_url_normalized`, `idx_jobs_source`,
`uq_jobs_source_job (source, source_job_id) WHERE source_job_id IS NOT NULL`
(unique), `idx_jobs_analysis_queue (analysis_requested_at) WHERE
analysis_status='pending'`, `idx_jobs_analysis_running (analysis_started_at)
WHERE analysis_status='running'`, `idx_jobs_first_seen (DESC)`,
`idx_jobs_posted_at (DESC)`, `idx_jobs_repost_of WHERE repost_of IS NOT NULL`.

#### `job_analyses` — one current analysis per job
`id` PK; `job_id` UUID **UNIQUE** FK → `jobs` CASCADE; `method` VARCHAR(20)
`IN ('rules','ai')`; `model` VARCHAR(100); `jd_analysis` JSONB NOT NULL;
`fit_analysis` JSONB NOT NULL; `fit_score` SMALLINT 0–100; `fit_label`
VARCHAR(30) NOT NULL; `description_hash` TEXT NOT NULL; `warnings` TEXT[];
`skill_score`, `experience_score`, `role_score`, `location_score` SMALLINT
0–100 (m5); `input_hash` TEXT (m5); `match_details` JSONB (m5, legacy
pre-Milestone-2 Ollama match result); timestamps.

#### `job_events` — activity history
`id` PK; `job_id` FK CASCADE; `event_type` VARCHAR(40) NOT NULL (e.g.
`created`, `updated`, `status_changed`, `lifecycle_corrected`, analysis
events); `from_status`, `to_status` VARCHAR(30); `note` TEXT; `created_at`.
Index `idx_job_events_job (job_id, created_at DESC)`.

#### `job_source_links` (m10)
Every source posting that resolved to a canonical job.
`id` PK; `job_id` FK CASCADE; `source` VARCHAR(50) NOT NULL; `source_job_id`
VARCHAR(200); `job_url`, `apply_url` TEXT; `posted_at` DATE; `match_reason`
VARCHAR(30) `IN ('origin','same_url','same_content')`; `first_seen_at`,
`last_seen_at` TIMESTAMPTZ NOT NULL. Unique `(source, source_job_id) WHERE
source_job_id IS NOT NULL`; index on `job_id`. Migration 10 backfills an
`origin` link for every existing source-backed job.

### 3.3 Discovery

#### `job_search_preferences` (single row, `id = 1`)
`keywords`, `locations`, `work_modes`, `excluded_keywords`,
`excluded_companies` TEXT[]; `enabled_sources` TEXT[] default
`{remotive,jobicy,remoteok}`; `boards` JSONB `[]`; `max_results_per_source`
INT 50 (1–500); `max_age_days` INT 30 (1–365); `auto_analyze` BOOL TRUE;
`updated_at`. Drives the legacy "quick search".

#### `job_search_runs`
`id` PK; `status` `IN ('running','completed','partial','failed')`; `trigger`
VARCHAR(20) (`manual`, `scheduled`); `started_at`, `completed_at`; counters
`discovered`, `matched`, `inserted`, `updated`, `unchanged`, `duplicates`,
`skipped`, `failed`, `queued_for_analysis`, `rejected`, `analyzed`,
`analysis_failed` (INT, default 0); `source_results` JSONB; `error` TEXT;
`analysis_state` `IN ('idle','running','completed','skipped','stopped','handed_off')`;
`analysis_message` TEXT; `profile_id` FK → `job_search_profiles` SET NULL;
`profile_name` VARCHAR(100) and `criteria` JSONB (snapshots).

Indexes: `idx_job_search_runs_started (started_at DESC)`,
`idx_job_search_runs_profile (profile_id, started_at DESC)`, and
**`uq_job_search_runs_running` — unique on `status` WHERE `status='running'`:
the database guarantees at most one running search.**

#### `job_search_profiles`
Named search configurations. Key columns: `name` VARCHAR(100) (unique,
case-insensitive), `description`, `enabled`; targeting `job_titles`,
`title_synonyms`, `include_keywords`, `exact_phrases`, `exclude_keywords`
TEXT[], `skills` JSONB array of `{name, category, classification}` with
classification `demonstrated|needs_strengthening|learning|interested`,
`domain_tags`; filters `locations`, `work_modes`, `employment_types`,
`experience_mode` (`any|profile|manual`), `min/max_experience_years` REAL,
`salary_min` BIGINT, `salary_currency`, `preferred_companies`,
`excluded_companies`, `enabled_sources`, `max_results_per_source` (1–500),
`max_age_days` (1–365), `auto_analyze`; scheduling `schedule_enabled`,
`schedule_interval_hours` (1–168, default 12), `next_run_at`, `last_run_at`,
`last_run_id` FK → runs SET NULL; timestamps.
Index `idx_job_search_profiles_due (next_run_at) WHERE enabled AND schedule_enabled`.

#### `job_search_profile_matches`
PK `(job_id, profile_id)`; both FKs CASCADE; `first_run_id`, `last_run_id`
FK SET NULL; `matched_terms` JSONB; `first_matched_at`, `last_matched_at`.
Index `(profile_id, last_matched_at DESC)`.

### 3.4 Resume Studio

#### `resume_imports`
`id` PK; `profile_id` FK SET NULL; `file_name` VARCHAR(255); `content_type`
VARCHAR(150); `original_file` BYTEA (the uploaded file, stored in the DB);
`original_text` TEXT NOT NULL; `extraction_status`
`IN ('not_requested','completed','failed')`; `extraction_error`; `extracted`
JSONB; `model`; `created_at`. Index on `created_at DESC`. Since
`202612200001`: `storage_backend` (`database` | `filesystem`; filesystem rows
must have `storage_key`), `storage_key`, `file_size`, `file_sha256`,
`extraction_method` (`ai` | `basic`), `file_deleted_at`. `extracted` holds the
proposals with their review state (`status`, `uncertain`, `notes`,
`source_excerpt`, `record_id`).

#### `resume_import_records`
Traceability of every profile record written from an import: `import_id` FK
CASCADE, `user_id` FK CASCADE, `record_kind`, `record_id`, `proposal_key`,
`action` (`created` | `updated`), `source_excerpt`, `created_at`. Indexes on
`import_id` and `(user_id, record_kind, record_id)`.

#### `resume_versions`
`id` PK; `job_id` FK → `jobs` SET NULL; `job_title`, `job_company`
(snapshots); `version_number` INT ≥ 1; `parent_version_id` (self FK);
`source_import_id` FK → `resume_imports`; `profile_id`;
`profile_snapshot` JSONB; `profile_hash`; `jd_analysis`, `story`, `content`,
`coverage` JSONB; `questions` JSONB `[]`; `warnings` TEXT[]; `model`;
`status` `IN ('generating','draft','approved','superseded','failed')`;
`progress`, `error`; `approved_at` (required when approved); timestamps.

Indexes: unique `(job_id, version_number) WHERE job_id IS NOT NULL`;
**unique `(job_id) WHERE status='approved'` — at most one approved resume per
job**; `(job_id, created_at DESC)`.

### 3.5 Career Library

See [CAREER_LIBRARY.md](../architecture/CAREER_LIBRARY.md). All tables carry
`user_id` (FK `users` CASCADE). `career_contributions`: FK to exactly one of
`work_experiences` / `projects` (CASCADE), `source_import_id` (SET NULL),
`archived_at`. `career_tracks`: unique `(user_id, lower(name))`, one default
per user. `career_tags`: unique `(user_id, category, lower(name))`.
`career_track_items`, `career_tag_links`, `career_evidence_links`: composite
primary keys on (target, asset_type, asset_id), index on
`(user_id, asset_type, asset_id)`. `contribution_variants`: FK contribution
CASCADE, track SET NULL, `approved_at` required when approved. Triggers:
`career_asset_deleted` (removes links of deleted assets),
`career_contributions_from_achievements` /
`career_achievements_from_contributions` (two-way sync, guarded by
`pg_trigger_depth()`).

Since `202612220001`: ownership of every polymorphic reference is checked by
triggers (`career_asset_owner(kind, id)`); composite foreign keys
`(track_id, user_id)`, `(tag_id, user_id)`, `(contribution_id, user_id)`
(NOT VALID: enforced for new rows); `career_contribution_integrity` (parent in
the user's profile, never moved); the forward sync updates a reworded line's
contribution in place; the reverse sync locks the employment row;
`trg_contribution_text_changed` returns approved variants to draft;
`uq_career_contributions_active_text` (one active copy of a text per record,
created only when existing data allows).

### 3.6 Resume Blueprints and job-specific selections

See [CAREER_INTELLIGENCE.md](../architecture/CAREER_INTELLIGENCE.md).

- `resume_blueprints`: `user_id` CASCADE; `name` unique per user
  (case-insensitive); `track_id` SET NULL (owner-checked); `section_order`
  TEXT[] (subset of the six sections); `max_experiences` 1–20,
  `max_bullets_per_experience` 1–15, `max_projects` 0–10, `max_skills` 0–60,
  `target_pages` 1–3; `preferred_angle`; `use_approved_variants`;
  `ai_tailoring`; `is_default` (one per user, not when archived);
  `archived_at`.
- `resume_blueprint_items`: PK `(blueprint_id, asset_type, asset_id)`; FK
  `(blueprint_id, user_id)` CASCADE; `preference` prefer | exclude; asset
  types include `tag`.
- `job_resume_selections`: unique `(user_id, job_id)`; FK `(job_id, user_id)
  → jobs (id, user_id)` CASCADE; `blueprint_id`, `track_id` SET NULL
  (owner-checked); `revision` ≥ 1; `settings`, `jd_analysis`,
  `requirements` JSONB; `profile_hash`; `analyzed_at`.
- `job_resume_selection_items`: PK `(selection_id, asset_type, asset_id)`; FK
  `(selection_id, user_id)` CASCADE; `included`, `recommended`, `origin`
  (recommended | blueprint | user), `user_override`, `variant_id` → variants
  SET NULL (contributions only; same contribution, same user), `position`,
  `score` 0–100, `reasons` JSONB, `requirement_keys` TEXT[], `options` JSONB.
- `resume_versions`: `selection_id`, `blueprint_id` (SET NULL),
  `selection_revision`, `selection_snapshot` JSONB (written once).
- Deleting a career asset removes its blueprint and selection references
  (`career_asset_deleted`); resume versions keep their snapshot.

## 4. Data-integrity rules enforced by the database

| Rule | Mechanism |
|---|---|
| One user profile | `user_profiles_singleton_idx` |
| One search running at a time | `uq_job_search_runs_running` |
| One analysis per job | `job_analyses.job_id UNIQUE` |
| One approved resume per job | `uq_resume_versions_one_approved` |
| One career selection per job and user | `uq_job_resume_selections_job` |
| Resume version selection snapshot never changes; its selection/blueprint are the same user's | `trg_resume_versions_selection` |
| Career references belong to the same user | `career_asset_owner` triggers, composite `(id, user_id)` keys |
| No duplicate source posting | `uq_jobs_source_job`, `uq_job_source_links_source_id` |
| Unique skill names / profile names (case-insensitive) | `uq_skills_profile_name`, `uq_job_search_profiles_name` |
| Saved resume files never change and belong to their version's owner | `trg_resume_artifact_guard` |
| Approved / superseded resume content never changes | `trg_resume_version_content_guard` |
| A resume with saved files or a submission cannot be deleted by a cascade | `ON DELETE RESTRICT` on `resume_artifacts.resume_version_id`, `applications.submitted_resume_version_id` |
| One duplicate suggestion per job pair, both jobs of the same user | `uq_job_duplicate_candidates_pair`, `trg_job_duplicate_candidate_owner_check` |
| Enumerations | `CHECK … IN (…)` constraints listed above |

## 5. Migration strategy

**Version numbers.** Files are named `YYYYMMDDNNNN_name.sql`. Since
`202612200001` the sequence has run ahead of the calendar (e.g.
`202612240003` exists on 2026-12-19); it is a monotonic sequence, not a
date. Do not rename applied migrations (sqlx stores each version and
checksum). Every new migration must use a version greater than the newest
file; `tests/migrations_test.rs` checks uniqueness, ordering, format and that
recent migrations have rollback scripts. sqlx applies a lower, unapplied
version too, so an out-of-order file would run late — avoid it.

1. Add a new file `backend/migrations/<YYYYMMDDNNNN>_<description>.sql`
   (filename order = apply order).
2. **Never edit an applied migration** — SQLx stores checksums and startup
   fails with "Failed to execute database migrations".
3. Keep migrations additive: new nullable columns or columns with defaults;
   backfill with `UPDATE` in the same migration if needed; no `DROP` of user
   data. Existing migrations follow this (`202612070002` and `202612080002`
   explicitly avoid touching earlier files).
4. Migrations run automatically at startup; optionally
   `sqlx migrate run` (requires `cargo install sqlx-cli`).
5. There are no down-migrations; roll back by restoring a backup.

## 6. Backup

No backup tooling exists in the repository. For a local install, use
`pg_dump -Fc job_search_os > backup.dump` and `pg_restore` (see
[DEPLOYMENT_GUIDE.md](../deployment/DEPLOYMENT_GUIDE.md#8-backup-and-recovery)). Note that
`resume_imports.original_file` stores uploaded files as BYTEA, so backups
contain personal documents.
