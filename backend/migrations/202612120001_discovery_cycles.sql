-- Milestone 3: automated twice-daily discovery.
--
-- Additive only. A discovery cycle runs every enabled search profile through
-- the existing search engine (one `job_search_runs` row per profile); this
-- table records the cycle as a whole for status, history and retries.

CREATE TABLE discovery_cycles (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    -- scheduled | startup_catch_up | manual | retry
    trigger VARCHAR(20) NOT NULL,
    -- The schedule slot this cycle covers (NULL for manual / retry).
    scheduled_for TIMESTAMPTZ,
    status VARCHAR(20) NOT NULL DEFAULT 'running',
    started_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    completed_at TIMESTAMPTZ,
    -- Sources used (retries use only the previously failed ones).
    sources TEXT[] NOT NULL DEFAULT '{}',
    profiles_total INTEGER NOT NULL DEFAULT 0,
    profiles_completed INTEGER NOT NULL DEFAULT 0,
    run_ids UUID[] NOT NULL DEFAULT '{}',
    new_jobs INTEGER NOT NULL DEFAULT 0,
    updated_jobs INTEGER NOT NULL DEFAULT 0,
    failed_sources TEXT[] NOT NULL DEFAULT '{}',
    -- [{ "source": "...", "error": "..." }]
    source_errors JSONB NOT NULL DEFAULT '[]'::jsonb,
    error TEXT,
    CHECK (status IN ('running', 'completed', 'partial', 'failed')),
    CHECK (trigger IN ('scheduled', 'startup_catch_up', 'manual', 'retry'))
);

CREATE INDEX idx_discovery_cycles_started ON discovery_cycles (started_at DESC);
CREATE INDEX idx_discovery_cycles_slot ON discovery_cycles (scheduled_for DESC) WHERE scheduled_for IS NOT NULL;

-- At most one discovery cycle at a time.
CREATE UNIQUE INDEX uq_discovery_cycles_running ON discovery_cycles (status) WHERE status = 'running';

-- Closing date when the source publishes one (never inferred). A past
-- `expires_at` makes the derived freshness state "expired".
ALTER TABLE jobs ADD COLUMN expires_at TIMESTAMPTZ;
CREATE INDEX idx_jobs_expires_at ON jobs (expires_at) WHERE expires_at IS NOT NULL;

-- Runs started by discovery cycles use trigger 'discovery' (column has no
-- CHECK constraint; documented here for reference).
