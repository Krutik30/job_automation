-- Milestone 1: job search profiles.
--
-- Additive only. The existing single-row `job_search_preferences` table keeps
-- driving the legacy "Search Now" quick search and its API. Profiles are
-- independent, named search configurations that run through the same engine
-- and write into the same canonical `jobs` table.

CREATE TABLE job_search_profiles (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    name VARCHAR(100) NOT NULL,
    description TEXT,
    -- Disabled profiles are paused: never run by the scheduler.
    enabled BOOLEAN NOT NULL DEFAULT TRUE,

    -- Targeting. Titles and synonyms are matched against the job title;
    -- keywords and phrases against title, tags and description.
    job_titles TEXT[] NOT NULL DEFAULT '{}',
    title_synonyms TEXT[] NOT NULL DEFAULT '{}',
    include_keywords TEXT[] NOT NULL DEFAULT '{}',
    exact_phrases TEXT[] NOT NULL DEFAULT '{}',
    exclude_keywords TEXT[] NOT NULL DEFAULT '{}',
    -- [{ "name": "Rust", "category": "Languages", "classification": "demonstrated" }]
    -- classification: demonstrated | needs_strengthening | learning | interested.
    -- Search terms only; the career `skills` table stays the source of truth
    -- for professional skills.
    skills JSONB NOT NULL DEFAULT '[]'::jsonb,
    domain_tags TEXT[] NOT NULL DEFAULT '{}',

    -- Filters.
    locations TEXT[] NOT NULL DEFAULT '{}',
    work_modes TEXT[] NOT NULL DEFAULT '{}',
    employment_types TEXT[] NOT NULL DEFAULT '{}',
    -- any | profile (inferred from dated work history) | manual
    experience_mode VARCHAR(10) NOT NULL DEFAULT 'any',
    min_experience_years REAL,
    max_experience_years REAL,
    salary_min BIGINT,
    salary_currency VARCHAR(10),
    preferred_companies TEXT[] NOT NULL DEFAULT '{}',
    excluded_companies TEXT[] NOT NULL DEFAULT '{}',
    enabled_sources TEXT[] NOT NULL DEFAULT ARRAY['remotive', 'jobicy', 'remoteok']::TEXT[],
    max_results_per_source INTEGER NOT NULL DEFAULT 50,
    max_age_days INTEGER NOT NULL DEFAULT 30,
    auto_analyze BOOLEAN NOT NULL DEFAULT TRUE,

    -- Scheduling (runs only while the backend is running).
    schedule_enabled BOOLEAN NOT NULL DEFAULT FALSE,
    schedule_interval_hours INTEGER NOT NULL DEFAULT 12,
    next_run_at TIMESTAMPTZ,
    last_run_at TIMESTAMPTZ,
    last_run_id UUID REFERENCES job_search_runs(id) ON DELETE SET NULL,

    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),

    CHECK (char_length(trim(name)) > 0),
    CHECK (experience_mode IN ('any', 'profile', 'manual')),
    CHECK (min_experience_years IS NULL OR min_experience_years >= 0),
    CHECK (max_experience_years IS NULL OR max_experience_years >= 0),
    CHECK (min_experience_years IS NULL OR max_experience_years IS NULL
           OR max_experience_years >= min_experience_years),
    CHECK (salary_min IS NULL OR salary_min >= 0),
    CHECK (max_results_per_source BETWEEN 1 AND 500),
    CHECK (max_age_days BETWEEN 1 AND 365),
    CHECK (schedule_interval_hours BETWEEN 1 AND 168),
    CHECK (jsonb_typeof(skills) = 'array')
);

CREATE UNIQUE INDEX uq_job_search_profiles_name ON job_search_profiles (LOWER(name));

CREATE INDEX idx_job_search_profiles_due
    ON job_search_profiles (next_run_at)
    WHERE enabled AND schedule_enabled;

-- Search runs remember which profile (if any) they ran for. The name and
-- criteria are snapshots so history stays readable after edits or deletion.
ALTER TABLE job_search_runs
    ADD COLUMN profile_id UUID REFERENCES job_search_profiles(id) ON DELETE SET NULL,
    ADD COLUMN profile_name VARCHAR(100),
    ADD COLUMN criteria JSONB;

CREATE INDEX idx_job_search_runs_profile ON job_search_runs (profile_id, started_at DESC);

-- Which profiles found which canonical jobs (no job data is duplicated).
CREATE TABLE job_search_profile_matches (
    job_id UUID NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,
    profile_id UUID NOT NULL REFERENCES job_search_profiles(id) ON DELETE CASCADE,
    first_run_id UUID REFERENCES job_search_runs(id) ON DELETE SET NULL,
    last_run_id UUID REFERENCES job_search_runs(id) ON DELETE SET NULL,
    -- { "titles": [], "keywords": [], "phrases": [], "skills": [{name, classification}],
    --   "domains": [], "preferred_company": false }
    matched_terms JSONB NOT NULL DEFAULT '{}'::jsonb,
    first_matched_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    last_matched_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (job_id, profile_id)
);

CREATE INDEX idx_job_search_profile_matches_profile
    ON job_search_profile_matches (profile_id, last_matched_at DESC);
