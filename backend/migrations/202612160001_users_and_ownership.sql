-- Milestone 5.1: multi-user accounts, sessions and private workspaces.
--
-- Additive and data-preserving. Existing rows get user_id = NULL here and are
-- assigned to the first administrator by the one-time setup
-- (POST /api/v1/auth/setup). Every API query filters by user_id, so
-- unassigned rows are invisible to everyone until then — never exposed to an
-- arbitrary user. Manual rollback: backend/migrations_rollback/.
--
-- Ownership model:
--   owner column (user_id)  user_profiles, jobs, job_source_links,
--                           job_search_preferences, job_search_runs,
--                           job_search_profiles, resume_imports,
--                           resume_versions, applications, ai_tasks,
--                           discovery_cycles (manual cycles only)
--   owned through parent    career tables (→ user_profiles), job_analyses,
--                           job_events, job_search_profile_matches (→ jobs)

-- ---------------------------------------------------------------------------
-- Accounts
-- ---------------------------------------------------------------------------
CREATE TABLE users (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    email VARCHAR(255) NOT NULL,
    display_name VARCHAR(150),
    -- Argon2id PHC string. Never returned by any API.
    password_hash TEXT NOT NULL,
    role VARCHAR(10) NOT NULL DEFAULT 'user',
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    must_change_password BOOLEAN NOT NULL DEFAULT FALSE,
    password_changed_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    last_login_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (role IN ('admin', 'user')),
    CHECK (position('@' IN email) > 1)
);
CREATE UNIQUE INDEX uq_users_email ON users (LOWER(email));

-- Browser sessions. Only a SHA-256 hash of the cookie value is stored.
CREATE TABLE user_sessions (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    token_hash CHAR(64) NOT NULL,
    -- Synchronizer CSRF token for state-changing requests.
    csrf_token CHAR(64) NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    last_seen_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    expires_at TIMESTAMPTZ NOT NULL,
    revoked_at TIMESTAMPTZ,
    user_agent VARCHAR(200)
);
CREATE UNIQUE INDEX uq_user_sessions_token ON user_sessions (token_hash);
CREATE INDEX idx_user_sessions_user ON user_sessions (user_id) WHERE revoked_at IS NULL;

-- Admin-issued, single-use, expiring password reset links (hash only).
CREATE TABLE password_reset_tokens (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    token_hash CHAR(64) NOT NULL,
    created_by UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    expires_at TIMESTAMPTZ NOT NULL,
    used_at TIMESTAMPTZ
);
CREATE UNIQUE INDEX uq_password_reset_token ON password_reset_tokens (token_hash);

-- Per-user preferences (application preparation, …).
CREATE TABLE user_settings (
    user_id UUID PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    -- NULL = use the instance default (AUTO_PREPARE_ON_INTEREST).
    auto_prepare_on_interest BOOLEAN,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Instance configuration edited from Operations → Configuration (admin).
-- Overrides the environment for whitelisted runtime keys only.
CREATE TABLE app_settings (
    key VARCHAR(64) PRIMARY KEY,
    value TEXT NOT NULL,
    updated_by UUID REFERENCES users(id) ON DELETE SET NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Worker credentials provisioned from the UI (hash only; AI_WORKERS in the
-- environment keeps working).
ALTER TABLE ai_workers ADD COLUMN secret_hash CHAR(64);
ALTER TABLE ai_workers ADD COLUMN provisioned_at TIMESTAMPTZ;

-- ---------------------------------------------------------------------------
-- Ownership columns (ON DELETE RESTRICT: deleting a user never silently
-- deletes their data; accounts are disabled instead)
-- ---------------------------------------------------------------------------
ALTER TABLE user_profiles ADD COLUMN user_id UUID REFERENCES users(id) ON DELETE RESTRICT;
ALTER TABLE jobs ADD COLUMN user_id UUID REFERENCES users(id) ON DELETE RESTRICT;
ALTER TABLE job_source_links ADD COLUMN user_id UUID REFERENCES users(id) ON DELETE RESTRICT;
ALTER TABLE job_search_preferences ADD COLUMN user_id UUID REFERENCES users(id) ON DELETE RESTRICT;
ALTER TABLE job_search_runs ADD COLUMN user_id UUID REFERENCES users(id) ON DELETE RESTRICT;
ALTER TABLE job_search_profiles ADD COLUMN user_id UUID REFERENCES users(id) ON DELETE RESTRICT;
ALTER TABLE resume_imports ADD COLUMN user_id UUID REFERENCES users(id) ON DELETE RESTRICT;
ALTER TABLE resume_versions ADD COLUMN user_id UUID REFERENCES users(id) ON DELETE RESTRICT;
ALTER TABLE applications ADD COLUMN user_id UUID REFERENCES users(id) ON DELETE RESTRICT;
ALTER TABLE ai_tasks ADD COLUMN user_id UUID REFERENCES users(id) ON DELETE SET NULL;
ALTER TABLE discovery_cycles ADD COLUMN user_id UUID REFERENCES users(id) ON DELETE SET NULL;

-- Child rows inherit the parent's owner (kept in sync by the application).
CREATE INDEX idx_jobs_user ON jobs (user_id, created_at DESC);
CREATE INDEX idx_job_search_runs_user ON job_search_runs (user_id, started_at DESC);
CREATE INDEX idx_job_search_profiles_user ON job_search_profiles (user_id);
CREATE INDEX idx_resume_versions_user ON resume_versions (user_id, created_at DESC);
CREATE INDEX idx_resume_imports_user ON resume_imports (user_id, created_at DESC);
CREATE INDEX idx_applications_user ON applications (user_id, updated_at DESC);

-- ---------------------------------------------------------------------------
-- Uniqueness becomes per user
-- ---------------------------------------------------------------------------
-- One career profile per user (was: one per database).
DROP INDEX IF EXISTS user_profiles_singleton_idx;
CREATE UNIQUE INDEX uq_user_profiles_user ON user_profiles (user_id);

-- Two users may discover the same posting: each gets their own job row.
DROP INDEX IF EXISTS uq_jobs_source_job;
CREATE UNIQUE INDEX uq_jobs_source_job ON jobs (user_id, source, source_job_id) WHERE source_job_id IS NOT NULL;
DROP INDEX IF EXISTS uq_job_source_links_source_id;
CREATE UNIQUE INDEX uq_job_source_links_source_id ON job_source_links (user_id, source, source_job_id) WHERE source_job_id IS NOT NULL;

-- One running search per user (was: per database).
DROP INDEX IF EXISTS uq_job_search_runs_running;
CREATE UNIQUE INDEX uq_job_search_runs_running
    ON job_search_runs ((COALESCE(user_id, '00000000-0000-0000-0000-000000000000'::uuid)))
    WHERE status = 'running';

-- Search profile names are unique per user.
DROP INDEX IF EXISTS uq_job_search_profiles_name;
CREATE UNIQUE INDEX uq_job_search_profiles_name ON job_search_profiles (user_id, LOWER(name));

-- Quick-search preferences: one row per user (was: a single id = 1 row).
ALTER TABLE job_search_preferences DROP CONSTRAINT IF EXISTS job_search_preferences_pkey;
ALTER TABLE job_search_preferences DROP CONSTRAINT IF EXISTS job_search_preferences_id_check;
ALTER TABLE job_search_preferences ALTER COLUMN id DROP DEFAULT;
ALTER TABLE job_search_preferences ALTER COLUMN id DROP NOT NULL;
ALTER TABLE job_search_preferences ADD CONSTRAINT uq_job_search_preferences_user UNIQUE (user_id);

-- One application per job stays (jobs are per user, so per user too).
