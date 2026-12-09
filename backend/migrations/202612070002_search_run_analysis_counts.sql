-- Search run counters for rejected records and the AI analysis phase.
-- (202612070001 is left untouched because it may already be applied.)

ALTER TABLE job_search_runs
    ADD COLUMN rejected INTEGER NOT NULL DEFAULT 0,
    ADD COLUMN analyzed INTEGER NOT NULL DEFAULT 0,
    ADD COLUMN analysis_failed INTEGER NOT NULL DEFAULT 0,
    ADD COLUMN analysis_state VARCHAR(20) NOT NULL DEFAULT 'idle',
    ADD COLUMN analysis_message TEXT,
    ADD CONSTRAINT job_search_runs_analysis_state_check
        CHECK (analysis_state IN ('idle', 'running', 'completed', 'skipped', 'stopped', 'handed_off'));
