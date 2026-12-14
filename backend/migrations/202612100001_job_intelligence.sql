-- Milestone 2: job intelligence.
--
-- Additive only. Reuses the canonical `jobs`, `job_analyses` and
-- `job_events` tables; no second jobs table is created.
--
-- 1. Analysis lifecycle: when an analysis started/finished and what queued
--    it. Status values are unchanged:
--      not_requested (not analyzed) -> pending (queued) -> running (analyzing)
--      -> completed | failed
-- 2. Freshness: first seen / last verified timestamps, consecutive misses on
--    full company-board checks, source-reported closure, reposts and manual
--    lifecycle corrections. The displayed state is derived, not stored.
-- 3. Source links: every source posting that resolved to a canonical job
--    (origin and confident duplicates), so source ids and URLs are kept.
-- ---------------------------------------------------------------------------
-- 1. Analysis lifecycle
-- ---------------------------------------------------------------------------
ALTER TABLE jobs
ADD COLUMN analysis_started_at TIMESTAMPTZ,
    ADD COLUMN analysis_finished_at TIMESTAMPTZ,
    -- manual (Analyze button) | search (auto-analysis after a search)
    -- | recovery (re-queued after a backend restart). NULL = legacy row,
    -- treated like 'search'.
ADD COLUMN analysis_trigger VARCHAR(20),
    ADD CONSTRAINT jobs_analysis_trigger_check CHECK (
        analysis_trigger IS NULL
        OR analysis_trigger IN ('manual', 'search', 'recovery')
    );
-- Jobs left 'pending' by the old synchronous Analyze button would never be
-- picked up (the worker only ran after a search). Re-queue manual jobs with
-- priority so they are processed after the next backend start.
UPDATE jobs
SET analysis_trigger = 'manual'
WHERE analysis_status = 'pending'
    AND source = 'manual';
UPDATE jobs
SET analysis_trigger = 'search'
WHERE analysis_status = 'pending'
    AND analysis_trigger IS NULL;
CREATE INDEX idx_jobs_analysis_running ON jobs (analysis_started_at)
WHERE analysis_status = 'running';
-- ---------------------------------------------------------------------------
-- 2. Freshness and lifecycle
-- ---------------------------------------------------------------------------
ALTER TABLE jobs -- First time this canonical job was saved or discovered.
ADD COLUMN first_seen_at TIMESTAMPTZ,
    -- Last time the job's own source (jobs.source + jobs.source_job_id)
    -- returned this posting in a successful response. `last_seen_at`
    -- (existing) is the last time ANY linked source returned it.
ADD COLUMN last_verified_at TIMESTAMPTZ,
    -- Consecutive successful full company-board fetches (Greenhouse, Lever,
    -- Ashby import) that did NOT contain this posting. Aggregator feeds never
    -- increment it: their results are filtered and capped, so absence there
    -- says nothing.
ADD COLUMN missed_checks INTEGER NOT NULL DEFAULT 0,
    -- The source explicitly reported the posting as closed. No current
    -- adapter reports closure; kept for adapters that can.
ADD COLUMN source_closed_at TIMESTAMPTZ,
    -- Repost detection (see docs/ai/job-intelligence.md).
ADD COLUMN reposted_at TIMESTAMPTZ,
    ADD COLUMN repost_count INTEGER NOT NULL DEFAULT 0,
    ADD COLUMN repost_of UUID REFERENCES jobs(id) ON DELETE
SET NULL,
    -- Manual correction of the derived state (NULL = automatic).
ADD COLUMN lifecycle_override VARCHAR(20),
    ADD COLUMN lifecycle_note TEXT,
    ADD CONSTRAINT jobs_lifecycle_override_check CHECK (
        lifecycle_override IS NULL
        OR lifecycle_override IN ('active', 'expired', 'closed')
    ),
    ADD CONSTRAINT jobs_missed_checks_check CHECK (missed_checks >= 0),
    ADD CONSTRAINT jobs_repost_count_check CHECK (repost_count >= 0),
    ADD CONSTRAINT jobs_repost_not_self CHECK (
        repost_of IS NULL
        OR repost_of <> id
    );
UPDATE jobs
SET first_seen_at = created_at
WHERE first_seen_at IS NULL;
UPDATE jobs
SET last_verified_at = last_seen_at
WHERE last_verified_at IS NULL
    AND last_seen_at IS NOT NULL;
ALTER TABLE jobs
ALTER COLUMN first_seen_at
SET DEFAULT NOW(),
    ALTER COLUMN first_seen_at
SET NOT NULL;
-- Greenhouse source ids are stored as "board:id": remember the board so a
-- later full-board import can tell which postings disappeared. Lever and
-- Ashby ids do not contain the board, so older imports of those are never
-- marked as missing (conservative).
UPDATE jobs
SET source_metadata = source_metadata || jsonb_build_object('board', split_part(source_job_id, ':', 1))
WHERE source = 'greenhouse'
    AND source_job_id LIKE '%:%'
    AND NOT (source_metadata ? 'board');
CREATE INDEX idx_jobs_first_seen ON jobs (first_seen_at DESC);
CREATE INDEX idx_jobs_posted_at ON jobs (posted_at DESC);
CREATE INDEX idx_jobs_repost_of ON jobs (repost_of)
WHERE repost_of IS NOT NULL;
-- ---------------------------------------------------------------------------
-- 3. Source links (source-specific identifiers and URLs per canonical job)
-- ---------------------------------------------------------------------------
CREATE TABLE job_source_links (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    job_id UUID NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,
    source VARCHAR(50) NOT NULL,
    source_job_id VARCHAR(200),
    job_url TEXT,
    apply_url TEXT,
    -- Posting date as reported by this source (never inferred).
    posted_at DATE,
    -- origin          the posting the canonical job was created from
    -- same_url        same normalized posting/application URL
    -- same_content    same company + title + location and near-identical description
    match_reason VARCHAR(30) NOT NULL,
    first_seen_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    last_seen_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (
        match_reason IN ('origin', 'same_url', 'same_content')
    )
);
CREATE UNIQUE INDEX uq_job_source_links_source_id ON job_source_links (source, source_job_id)
WHERE source_job_id IS NOT NULL;
CREATE INDEX idx_job_source_links_job ON job_source_links (job_id);
-- Every existing source-backed job gets its origin link.
INSERT INTO job_source_links (
        job_id,
        source,
        source_job_id,
        job_url,
        apply_url,
        posted_at,
        match_reason,
        first_seen_at,
        last_seen_at
    )
SELECT id,
    source,
    source_job_id,
    job_url,
    apply_url,
    posted_at,
    'origin',
    created_at,
    COALESCE(last_seen_at, created_at)
FROM jobs
WHERE source_job_id IS NOT NULL ON CONFLICT DO NOTHING;