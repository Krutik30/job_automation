-- India / Global discovery, provenance, duplicate candidates and run
-- metrics (docs/discovery/INDIA_AND_GLOBAL.md, docs/discovery/DEDUPLICATION.md,
-- docs/discovery/DISCOVERY_INTELLIGENCE.md).
--
-- Additive. Existing data:
--   * search profiles get a scope: `india` when every location is Indian
--     (the existing India-focused setup), otherwise `all` (unchanged
--     behaviour). Source lists and filters are not touched.
--   * existing jobs keep region NULL ("not classified yet"); the analysis
--     watchdog classifies them in small batches. Nothing is guessed in SQL.
--   * existing runs keep metrics_version NULL: the dashboard reports their
--     new measures as "not recorded" instead of estimating them.
--   * no job, link or run is deleted or merged.

-- 1. Scope per search profile. New profiles default to India.
ALTER TABLE job_search_profiles
    ADD COLUMN discovery_scope VARCHAR(10) NOT NULL DEFAULT 'india',
    ADD CONSTRAINT job_search_profiles_scope_check CHECK (discovery_scope IN ('india', 'global', 'all'));

UPDATE job_search_profiles p
SET discovery_scope = CASE
    WHEN cardinality(p.locations) > 0 AND NOT EXISTS (
        SELECT 1 FROM unnest(p.locations) AS l(loc)
        WHERE LOWER(l.loc) !~ '(india|bengaluru|bangalore|chennai|madras|hyderabad|secunderabad|pune|mumbai|bombay|thane|delhi|ncr|noida|gurugram|gurgaon|ghaziabad|faridabad|ahmedabad|gandhinagar|kolkata|calcutta|kochi|cochin)'
    ) THEN 'india'
    ELSE 'all'
END;

-- 2. The user's own sources per scope (NULL = every source serving it).
CREATE TABLE discovery_scope_settings (
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    scope VARCHAR(10) NOT NULL,
    enabled_sources TEXT[],
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (user_id, scope),
    CONSTRAINT discovery_scope_settings_scope_check CHECK (scope IN ('india', 'global'))
);

-- 3. Region of each job (rules: backend/src/jobs/region.rs).
ALTER TABLE jobs
    ADD COLUMN region VARCHAR(20),
    ADD COLUMN country_code CHAR(2),
    ADD COLUMN eligibility TEXT,
    ADD COLUMN region_rules_version SMALLINT,
    -- Set only when the user confirms a duplicate; the job is kept (history,
    -- provenance) and hidden from the default list.
    ADD COLUMN duplicate_of UUID REFERENCES jobs(id) ON DELETE SET NULL,
    ADD CONSTRAINT jobs_region_check CHECK (region IS NULL OR region IN
        ('india', 'remote_india', 'hybrid_india', 'global_remote', 'country', 'unknown')),
    ADD CONSTRAINT jobs_duplicate_of_self_check CHECK (duplicate_of IS NULL OR duplicate_of <> id);
CREATE INDEX idx_jobs_user_region ON jobs (user_id, region);
CREATE INDEX idx_jobs_unclassified ON jobs (created_at DESC) WHERE region IS NULL;

-- 4. Provenance per source link (existing rows: NULL = not recorded).
ALTER TABLE job_source_links
    ADD COLUMN canonical_url TEXT,
    ADD COLUMN content_hash TEXT,
    ADD COLUMN extraction_method VARCHAR(30),
    ADD COLUMN parser_version SMALLINT,
    ADD COLUMN last_fetched_at TIMESTAMPTZ,
    -- active | closed (the source reported it closed) | not_seen
    ADD COLUMN listing_status VARCHAR(20) NOT NULL DEFAULT 'active',
    ADD CONSTRAINT job_source_links_listing_status_check CHECK (listing_status IN ('active', 'closed', 'not_seen'));

-- Confirming a duplicate never moves or rewrites links: each job keeps its
-- own provenance, and the canonical job lists the sources of the jobs
-- marked `duplicate_of` it (reversible).

-- 5. Possible duplicates (level 4): suggested, never merged automatically.
CREATE TABLE job_duplicate_candidates (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    job_id UUID NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,
    candidate_job_id UUID NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,
    score REAL NOT NULL,
    reasons TEXT[] NOT NULL DEFAULT '{}',
    rules_version SMALLINT NOT NULL,
    -- pending | confirmed (same vacancy) | dismissed (separate vacancies)
    status VARCHAR(20) NOT NULL DEFAULT 'pending',
    decided_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT job_duplicate_candidates_status_check CHECK (status IN ('pending', 'confirmed', 'dismissed')),
    CONSTRAINT job_duplicate_candidates_pair_check CHECK (job_id <> candidate_job_id),
    CONSTRAINT job_duplicate_candidates_score_check CHECK (score >= 0 AND score <= 1)
);
CREATE UNIQUE INDEX uq_job_duplicate_candidates_pair ON job_duplicate_candidates
    (user_id, LEAST(job_id, candidate_job_id), GREATEST(job_id, candidate_job_id));
CREATE INDEX idx_job_duplicate_candidates_pending ON job_duplicate_candidates (user_id, created_at DESC)
    WHERE status = 'pending';

-- Both jobs of a candidate pair belong to the candidate's user.
CREATE OR REPLACE FUNCTION job_duplicate_candidate_owner_check() RETURNS trigger AS $$
BEGIN
    IF (SELECT COUNT(*) FROM jobs j WHERE j.id IN (NEW.job_id, NEW.candidate_job_id) AND j.user_id = NEW.user_id) <> 2 THEN
        RAISE EXCEPTION 'duplicate candidate jobs must belong to the same user';
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;
CREATE TRIGGER trg_job_duplicate_candidate_owner_check
    BEFORE INSERT OR UPDATE OF job_id, candidate_job_id, user_id ON job_duplicate_candidates
    FOR EACH ROW EXECUTE FUNCTION job_duplicate_candidate_owner_check();

-- 6. Run scope and metrics (NULL metrics_version = run before metrics).
ALTER TABLE job_search_runs
    ADD COLUMN scope VARCHAR(10),
    ADD COLUMN metrics_version SMALLINT,
    ADD COLUMN rejected_reasons JSONB,
    ADD COLUMN region_counts JSONB,
    ADD COLUMN duplicate_candidates INTEGER,
    ADD COLUMN expired INTEGER,
    ADD COLUMN outside_scope INTEGER,
    ADD CONSTRAINT job_search_runs_scope_check CHECK (scope IS NULL OR scope IN ('india', 'global', 'all'));
CREATE INDEX idx_job_search_runs_started ON job_search_runs (started_at DESC);

-- 7. Monthly view over the existing daily provider accounting (Brave and
--    SearXNG). Counts only; no query text or results are stored.
CREATE OR REPLACE VIEW search_provider_usage_monthly AS
SELECT provider, date_trunc('month', day)::date AS month,
       SUM(requests)::bigint AS requests, SUM(results)::bigint AS results,
       SUM(rate_limited)::bigint AS rate_limited, SUM(errors)::bigint AS errors,
       MAX(last_success_at) AS last_success_at
FROM search_provider_usage
GROUP BY provider, date_trunc('month', day);
