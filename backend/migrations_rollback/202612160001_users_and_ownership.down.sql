-- MANUAL rollback of 202612160001_users_and_ownership.sql (Milestone 5.1).
--
-- NOT run automatically (sqlx only applies migrations/). Run it yourself,
-- after a backup, only together with redeploying the pre-5.1 backend:
--
--   pg_dump -Fc "$DATABASE_URL" > before-5.1-rollback.dump
--   psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -1 -f migrations_rollback/202612160001_users_and_ownership.down.sql
--
-- Data-preserving: no job, profile, resume, application or history row is
-- deleted. Accounts, sessions, reset links, per-user settings and UI
-- configuration overrides ARE dropped (they do not exist before 5.1).
--
-- The pre-5.1 schema is single-tenant (one career profile, one preferences
-- row, globally unique source ids). The guard below refuses to run when more
-- than one user owns data, because those rows could not satisfy the old
-- uniqueness rules. Export and remove the extra users' data first.

DO $$
DECLARE
    owners INTEGER;
BEGIN
    SELECT COUNT(DISTINCT user_id) INTO owners FROM (
        SELECT user_id FROM user_profiles WHERE user_id IS NOT NULL
        UNION ALL SELECT user_id FROM jobs WHERE user_id IS NOT NULL
        UNION ALL SELECT user_id FROM job_search_profiles WHERE user_id IS NOT NULL
        UNION ALL SELECT user_id FROM job_search_preferences WHERE user_id IS NOT NULL
        UNION ALL SELECT user_id FROM resume_versions WHERE user_id IS NOT NULL
        UNION ALL SELECT user_id FROM applications WHERE user_id IS NOT NULL
    ) o;
    IF owners > 1 THEN
        RAISE EXCEPTION 'Rollback refused: % users own data. The single-user schema cannot hold it.', owners;
    END IF;
END $$;

-- Uniqueness back to single-tenant ------------------------------------------
ALTER TABLE job_search_preferences DROP CONSTRAINT IF EXISTS uq_job_search_preferences_user;
-- Keep one preferences row (the owner's, else the oldest) as id = 1.
DELETE FROM job_search_preferences p
 WHERE ctid NOT IN (SELECT ctid FROM job_search_preferences ORDER BY (user_id IS NULL), updated_at DESC LIMIT 1);
UPDATE job_search_preferences SET id = 1;
ALTER TABLE job_search_preferences ALTER COLUMN id SET NOT NULL;
ALTER TABLE job_search_preferences ALTER COLUMN id SET DEFAULT 1;
ALTER TABLE job_search_preferences ADD CONSTRAINT job_search_preferences_pkey PRIMARY KEY (id);
ALTER TABLE job_search_preferences ADD CONSTRAINT job_search_preferences_id_check CHECK (id = 1);

DROP INDEX IF EXISTS uq_job_search_profiles_name;
CREATE UNIQUE INDEX uq_job_search_profiles_name ON job_search_profiles (LOWER(name));

DROP INDEX IF EXISTS uq_job_search_runs_running;
CREATE UNIQUE INDEX uq_job_search_runs_running ON job_search_runs (status) WHERE status = 'running';

DROP INDEX IF EXISTS uq_job_source_links_source_id;
CREATE UNIQUE INDEX uq_job_source_links_source_id ON job_source_links (source, source_job_id) WHERE source_job_id IS NOT NULL;

DROP INDEX IF EXISTS uq_jobs_source_job;
CREATE UNIQUE INDEX uq_jobs_source_job ON jobs (source, source_job_id) WHERE source_job_id IS NOT NULL;

DROP INDEX IF EXISTS uq_user_profiles_user;
CREATE UNIQUE INDEX user_profiles_singleton_idx ON user_profiles ((true));

-- Ownership columns -----------------------------------------------------------
DROP INDEX IF EXISTS idx_jobs_user;
DROP INDEX IF EXISTS idx_job_search_runs_user;
DROP INDEX IF EXISTS idx_job_search_profiles_user;
DROP INDEX IF EXISTS idx_resume_versions_user;
DROP INDEX IF EXISTS idx_resume_imports_user;
DROP INDEX IF EXISTS idx_applications_user;

ALTER TABLE discovery_cycles DROP COLUMN IF EXISTS user_id;
ALTER TABLE ai_tasks DROP COLUMN IF EXISTS user_id;
ALTER TABLE applications DROP COLUMN IF EXISTS user_id;
ALTER TABLE resume_versions DROP COLUMN IF EXISTS user_id;
ALTER TABLE resume_imports DROP COLUMN IF EXISTS user_id;
ALTER TABLE job_search_profiles DROP COLUMN IF EXISTS user_id;
ALTER TABLE job_search_runs DROP COLUMN IF EXISTS user_id;
ALTER TABLE job_search_preferences DROP COLUMN IF EXISTS user_id;
ALTER TABLE job_source_links DROP COLUMN IF EXISTS user_id;
ALTER TABLE jobs DROP COLUMN IF EXISTS user_id;
ALTER TABLE user_profiles DROP COLUMN IF EXISTS user_id;

ALTER TABLE ai_workers DROP COLUMN IF EXISTS provisioned_at;
ALTER TABLE ai_workers DROP COLUMN IF EXISTS secret_hash;

-- Accounts --------------------------------------------------------------------
DROP TABLE IF EXISTS app_settings;
DROP TABLE IF EXISTS user_settings;
DROP TABLE IF EXISTS password_reset_tokens;
DROP TABLE IF EXISTS user_sessions;
DROP TABLE IF EXISTS users;

-- Let sqlx forget the migration so the pre-5.1 backend starts cleanly.
DELETE FROM _sqlx_migrations WHERE version = 202612160001;
