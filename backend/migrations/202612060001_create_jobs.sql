-- Part 1: Job collection & intelligence.

CREATE TABLE jobs (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    company VARCHAR(200) NOT NULL,
    title VARCHAR(250) NOT NULL,
    location VARCHAR(250),
    work_arrangement VARCHAR(20) NOT NULL DEFAULT 'unknown',
    employment_type VARCHAR(60),
    salary_text VARCHAR(200),
    salary_min BIGINT,
    salary_max BIGINT,
    salary_currency VARCHAR(10),
    source VARCHAR(50) NOT NULL DEFAULT 'manual',
    source_job_id VARCHAR(200),
    job_url TEXT,
    url_normalized TEXT,
    fingerprint TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    status VARCHAR(30) NOT NULL DEFAULT 'new',
    decision_notes TEXT,
    notes TEXT,
    posted_at DATE,
    reviewed_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (work_arrangement IN ('remote', 'hybrid', 'onsite', 'unknown')),
    CHECK (status IN ('new', 'awaiting_review', 'reviewed', 'shortlisted', 'rejected', 'applied')),
    CHECK (salary_min IS NULL OR salary_min >= 0),
    CHECK (salary_max IS NULL OR salary_min IS NULL OR salary_max >= salary_min)
);

CREATE INDEX idx_jobs_status ON jobs(status);
CREATE INDEX idx_jobs_created_at ON jobs(created_at DESC);
CREATE INDEX idx_jobs_fingerprint ON jobs(fingerprint);
CREATE INDEX idx_jobs_url_normalized ON jobs(url_normalized);

CREATE UNIQUE INDEX uq_jobs_source_job
ON jobs (source, source_job_id)
WHERE source_job_id IS NOT NULL;

-- One current analysis per job (re-running replaces it).
CREATE TABLE job_analyses (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    job_id UUID NOT NULL UNIQUE REFERENCES jobs(id) ON DELETE CASCADE,
    method VARCHAR(20) NOT NULL,
    model VARCHAR(100),
    jd_analysis JSONB NOT NULL,
    fit_analysis JSONB NOT NULL,
    fit_score SMALLINT,
    fit_label VARCHAR(30) NOT NULL,
    description_hash TEXT NOT NULL,
    warnings TEXT[] NOT NULL DEFAULT '{}',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (method IN ('rules', 'ai')),
    CHECK (fit_score IS NULL OR (fit_score >= 0 AND fit_score <= 100))
);

-- Activity history (status changes, analyses, edits). Reused by Part 3.
CREATE TABLE job_events (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    job_id UUID NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,
    event_type VARCHAR(40) NOT NULL,
    from_status VARCHAR(30),
    to_status VARCHAR(30),
    note TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_job_events_job ON job_events(job_id, created_at DESC);
