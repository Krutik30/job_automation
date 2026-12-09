-- Milestone 2: source management.
--
-- Additive only. One row per integrated source (created on first use).
-- A missing row means "enabled, never synced". The source catalog itself
-- (names, integration status, filters, limitations) lives in code
-- (backend/src/jobs/catalog.rs); this table only stores user settings and
-- sync health.

CREATE TABLE job_source_settings (
    source VARCHAR(50) PRIMARY KEY,
    -- Disabled sources are skipped by every search, preview and import.
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    last_attempt_at TIMESTAMPTZ,
    last_success_at TIMESTAMPTZ,
    -- Records returned by the last successful fetch.
    last_fetched INTEGER,
    last_error TEXT,
    last_error_at TIMESTAMPTZ,
    -- Consecutive failed fetches since the last success.
    consecutive_failures INTEGER NOT NULL DEFAULT 0,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (char_length(trim(source)) > 0),
    CHECK (last_fetched IS NULL OR last_fetched >= 0),
    CHECK (consecutive_failures >= 0)
);
