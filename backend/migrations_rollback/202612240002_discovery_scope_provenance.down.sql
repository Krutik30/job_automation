-- Rollback of 202612240002_discovery_scope_provenance.sql. Manual use only.
-- Loses scopes, regions, duplicate decisions and run metrics recorded since.
DROP VIEW IF EXISTS search_provider_usage_monthly;
DROP INDEX IF EXISTS idx_job_search_runs_started;
ALTER TABLE job_search_runs
    DROP CONSTRAINT IF EXISTS job_search_runs_scope_check,
    DROP COLUMN IF EXISTS outside_scope, DROP COLUMN IF EXISTS expired,
    DROP COLUMN IF EXISTS duplicate_candidates, DROP COLUMN IF EXISTS region_counts,
    DROP COLUMN IF EXISTS rejected_reasons, DROP COLUMN IF EXISTS metrics_version,
    DROP COLUMN IF EXISTS scope;
DROP TRIGGER IF EXISTS trg_job_duplicate_candidate_owner_check ON job_duplicate_candidates;
DROP FUNCTION IF EXISTS job_duplicate_candidate_owner_check();
DROP TABLE IF EXISTS job_duplicate_candidates;
ALTER TABLE job_source_links
    DROP CONSTRAINT IF EXISTS job_source_links_listing_status_check,
    DROP COLUMN IF EXISTS listing_status, DROP COLUMN IF EXISTS last_fetched_at,
    DROP COLUMN IF EXISTS parser_version, DROP COLUMN IF EXISTS extraction_method,
    DROP COLUMN IF EXISTS content_hash, DROP COLUMN IF EXISTS canonical_url;
DROP INDEX IF EXISTS idx_jobs_unclassified;
DROP INDEX IF EXISTS idx_jobs_user_region;
ALTER TABLE jobs
    DROP CONSTRAINT IF EXISTS jobs_duplicate_of_self_check, DROP CONSTRAINT IF EXISTS jobs_region_check,
    DROP COLUMN IF EXISTS duplicate_of, DROP COLUMN IF EXISTS region_rules_version,
    DROP COLUMN IF EXISTS eligibility, DROP COLUMN IF EXISTS country_code, DROP COLUMN IF EXISTS region;
DROP TABLE IF EXISTS discovery_scope_settings;
ALTER TABLE job_search_profiles
    DROP CONSTRAINT IF EXISTS job_search_profiles_scope_check, DROP COLUMN IF EXISTS discovery_scope;
DELETE FROM _sqlx_migrations WHERE version = 202612240002;
