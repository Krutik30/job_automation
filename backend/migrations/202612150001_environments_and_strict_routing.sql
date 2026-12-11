-- Milestone 5 follow-up: independent backend / AI configuration.
--
-- 1. A stable identity for this database, so the frontend can show which
--    database it is talking to (local and production stay separate; data is
--    never merged or copied when you switch backends).
-- 2. Strict routing policies: run only on local or only on cloud workers.
--    (202612140001 is left untouched; its CHECK constraints are replaced.)

CREATE TABLE system_meta (
    id SMALLINT PRIMARY KEY DEFAULT 1,
    database_id UUID NOT NULL DEFAULT gen_random_uuid(),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (id = 1)
);
INSERT INTO system_meta (id) VALUES (1) ON CONFLICT DO NOTHING;

-- Drop the old policy CHECKs whatever PostgreSQL named them.
DO $$
DECLARE c record;
BEGIN
    FOR c IN SELECT conrelid::regclass AS tbl, conname FROM pg_constraint
             WHERE contype = 'c'
               AND ((conrelid = 'ai_tasks'::regclass AND pg_get_constraintdef(oid) LIKE '%policy%')
                 OR (conrelid = 'ai_settings'::regclass AND pg_get_constraintdef(oid) LIKE '%default_policy%'))
    LOOP
        EXECUTE format('ALTER TABLE %s DROP CONSTRAINT %I', c.tbl, c.conname);
    END LOOP;
END $$;

ALTER TABLE ai_tasks ADD CONSTRAINT ai_tasks_policy_check
    CHECK (policy IN ('local_only', 'cloud_only', 'local_preferred', 'cloud_preferred', 'any_available'));

ALTER TABLE ai_settings ADD CONSTRAINT ai_settings_default_policy_check
    CHECK (default_policy IS NULL OR default_policy IN ('local_only', 'cloud_only', 'local_preferred', 'cloud_preferred', 'any_available'));
