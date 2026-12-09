-- Job discovery MVP: search preferences, search runs, source metadata on the
-- existing jobs table, AI analysis status, and match component scores.

-- Source metadata and analysis status on the canonical jobs table.
ALTER TABLE jobs
    ADD COLUMN apply_url TEXT,
    ADD COLUMN source_metadata JSONB NOT NULL DEFAULT '{}'::jsonb,
    ADD COLUMN content_hash TEXT,
    ADD COLUMN last_seen_at TIMESTAMPTZ,
    ADD COLUMN analysis_status VARCHAR(20) NOT NULL DEFAULT 'not_requested',
    ADD COLUMN analysis_error TEXT,
    ADD COLUMN analysis_attempts INTEGER NOT NULL DEFAULT 0,
    ADD COLUMN analysis_requested_at TIMESTAMPTZ,
    ADD CONSTRAINT jobs_analysis_status_check
        CHECK (analysis_status IN ('not_requested', 'pending', 'running', 'completed', 'failed'));

CREATE INDEX idx_jobs_analysis_queue
    ON jobs (analysis_requested_at)
    WHERE analysis_status = 'pending';

CREATE INDEX idx_jobs_source ON jobs (source);

-- Component scores and full structured match result for AI analyses.
ALTER TABLE job_analyses
    ADD COLUMN skill_score SMALLINT,
    ADD COLUMN experience_score SMALLINT,
    ADD COLUMN role_score SMALLINT,
    ADD COLUMN location_score SMALLINT,
    ADD COLUMN input_hash TEXT,
    ADD COLUMN match_details JSONB,
    ADD CONSTRAINT job_analyses_component_scores_check CHECK (
        (skill_score IS NULL OR skill_score BETWEEN 0 AND 100)
        AND (experience_score IS NULL OR experience_score BETWEEN 0 AND 100)
        AND (role_score IS NULL OR role_score BETWEEN 0 AND 100)
        AND (location_score IS NULL OR location_score BETWEEN 0 AND 100)
    );

-- Single-user search preferences (one row, id = 1).
CREATE TABLE job_search_preferences (
    id SMALLINT PRIMARY KEY DEFAULT 1,
    keywords TEXT[] NOT NULL DEFAULT '{}',
    locations TEXT[] NOT NULL DEFAULT '{}',
    work_modes TEXT[] NOT NULL DEFAULT '{}',
    excluded_keywords TEXT[] NOT NULL DEFAULT '{}',
    excluded_companies TEXT[] NOT NULL DEFAULT '{}',
    enabled_sources TEXT[] NOT NULL DEFAULT ARRAY['remotive', 'jobicy', 'remoteok']::TEXT[],
    boards JSONB NOT NULL DEFAULT '[]'::jsonb,
    max_results_per_source INTEGER NOT NULL DEFAULT 50,
    max_age_days INTEGER NOT NULL DEFAULT 30,
    auto_analyze BOOLEAN NOT NULL DEFAULT TRUE,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (id = 1),
    CHECK (max_results_per_source BETWEEN 1 AND 500),
    CHECK (max_age_days BETWEEN 1 AND 365)
);

-- Search run history with counts per run and per source.
CREATE TABLE job_search_runs (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    status VARCHAR(20) NOT NULL DEFAULT 'running',
    trigger VARCHAR(20) NOT NULL DEFAULT 'manual',
    started_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    completed_at TIMESTAMPTZ,
    discovered INTEGER NOT NULL DEFAULT 0,
    matched INTEGER NOT NULL DEFAULT 0,
    inserted INTEGER NOT NULL DEFAULT 0,
    updated INTEGER NOT NULL DEFAULT 0,
    unchanged INTEGER NOT NULL DEFAULT 0,
    duplicates INTEGER NOT NULL DEFAULT 0,
    skipped INTEGER NOT NULL DEFAULT 0,
    failed INTEGER NOT NULL DEFAULT 0,
    queued_for_analysis INTEGER NOT NULL DEFAULT 0,
    source_results JSONB NOT NULL DEFAULT '[]'::jsonb,
    error TEXT,
    CHECK (status IN ('running', 'completed', 'partial', 'failed'))
);

CREATE INDEX idx_job_search_runs_started ON job_search_runs (started_at DESC);

-- At most one running search at a time.
CREATE UNIQUE INDEX uq_job_search_runs_running
    ON job_search_runs (status)
    WHERE status = 'running';
