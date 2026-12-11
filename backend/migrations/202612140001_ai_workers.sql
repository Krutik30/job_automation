-- Milestone 5: distributed Ollama workers.
--
-- Additive only. The job analysis queue stays `jobs.analysis_status`; these
-- tables only record *where* each Ollama call runs (`ai_tasks`) and which
-- workers exist (`ai_workers`). Workers talk to the backend API, never to
-- this database. Worker secrets are NOT stored here (they live in the
-- backend's environment, AI_WORKERS).

CREATE TABLE ai_workers (
    -- Identity from AI_WORKERS (e.g. "oracle-1", "windows-pc").
    id VARCHAR(64) PRIMARY KEY,
    -- cloud | local
    kind VARCHAR(10) NOT NULL,
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    max_concurrent INTEGER NOT NULL DEFAULT 1,
    -- Model names advertised by the worker's Ollama (`/api/tags`).
    models TEXT[] NOT NULL DEFAULT '{}',
    ollama_version VARCHAR(50),
    worker_version VARCHAR(50),
    last_heartbeat_at TIMESTAMPTZ,
    status_message TEXT,
    tasks_completed BIGINT NOT NULL DEFAULT 0,
    tasks_failed BIGINT NOT NULL DEFAULT 0,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (kind IN ('cloud', 'local')),
    CHECK (max_concurrent BETWEEN 1 AND 16)
);

CREATE TABLE ai_tasks (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    -- chat (one Ollama /api/chat request); room for future task types.
    kind VARCHAR(20) NOT NULL DEFAULT 'chat',
    -- jd_analysis | resume | general (what the call is for)
    purpose VARCHAR(30) NOT NULL DEFAULT 'general',
    -- Job whose analysis created the task (for "retry" from the ops page).
    job_id UUID REFERENCES jobs(id) ON DELETE SET NULL,
    -- pending → running → completed | failed | cancelled
    status VARCHAR(12) NOT NULL DEFAULT 'pending',
    -- cloud_preferred | local_preferred | any_available (never changed after insert)
    policy VARCHAR(20) NOT NULL,
    preferred_worker VARCHAR(64),
    allowed_workers TEXT[] NOT NULL DEFAULT '{}',
    model VARCHAR(100),
    priority INTEGER NOT NULL DEFAULT 0,
    payload JSONB NOT NULL,
    result JSONB,
    result_status INTEGER,
    error TEXT,
    attempts INTEGER NOT NULL DEFAULT 0,
    max_attempts INTEGER NOT NULL DEFAULT 3,
    timeout_secs INTEGER NOT NULL DEFAULT 300,
    worker_id VARCHAR(64) REFERENCES ai_workers(id) ON DELETE SET NULL,
    -- New token per claim: results are accepted only with the current token.
    lease_token UUID,
    lease_expires_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    claimed_at TIMESTAMPTZ,
    completed_at TIMESTAMPTZ,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (status IN ('pending', 'running', 'completed', 'failed', 'cancelled')),
    CHECK (policy IN ('cloud_preferred', 'local_preferred', 'any_available')),
    CHECK (attempts >= 0 AND max_attempts BETWEEN 1 AND 10),
    CHECK (timeout_secs BETWEEN 10 AND 3600)
);

CREATE INDEX idx_ai_tasks_pending ON ai_tasks (priority DESC, created_at) WHERE status = 'pending';
CREATE INDEX idx_ai_tasks_running ON ai_tasks (lease_expires_at) WHERE status = 'running';
CREATE INDEX idx_ai_tasks_recent ON ai_tasks (created_at DESC);
CREATE INDEX idx_ai_tasks_worker ON ai_tasks (worker_id) WHERE status = 'running';

-- Operator overrides (single row). NULL = use the environment default.
CREATE TABLE ai_settings (
    id SMALLINT PRIMARY KEY DEFAULT 1,
    paused BOOLEAN NOT NULL DEFAULT FALSE,
    default_policy VARCHAR(20),
    preferred_worker VARCHAR(64),
    preferred_model VARCHAR(100),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (id = 1),
    CHECK (default_policy IS NULL OR default_policy IN ('cloud_preferred', 'local_preferred', 'any_available'))
);
INSERT INTO ai_settings (id) VALUES (1) ON CONFLICT DO NOTHING;
