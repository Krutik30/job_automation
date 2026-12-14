-- Engineering refinement: resume onboarding, durable file storage and
-- portable compute nodes. Additive only; existing rows keep working.
--
-- Impact:
--   * resume_imports gains file metadata and a storage location. Existing
--     files stay in original_file (storage_backend = 'database'); size and
--     SHA-256 are backfilled from them (one pass over the table).
--   * resume_import_records traces every profile record written from an
--     import (created/updated, with the source lines).
--   * ai_workers gains the capabilities a compute node advertises (task
--     types, hardware summary). Empty task_types = accepts every task, so
--     existing workers behave exactly as before.

ALTER TABLE resume_imports
    ADD COLUMN storage_backend VARCHAR(20) NOT NULL DEFAULT 'database',
    ADD COLUMN storage_key TEXT,
    ADD COLUMN file_size INTEGER,
    ADD COLUMN file_sha256 CHAR(64),
    -- ai | basic (rules only, no AI)
    ADD COLUMN extraction_method VARCHAR(10),
    -- The user removed the original file but kept the text and records.
    ADD COLUMN file_deleted_at TIMESTAMPTZ,
    ADD CONSTRAINT resume_imports_storage_backend_check CHECK (storage_backend IN ('database', 'filesystem')),
    ADD CONSTRAINT resume_imports_extraction_method_check CHECK (extraction_method IS NULL OR extraction_method IN ('ai', 'basic')),
    ADD CONSTRAINT resume_imports_storage_key_check CHECK (storage_backend <> 'filesystem' OR storage_key IS NOT NULL);

UPDATE resume_imports
SET file_size = octet_length(original_file),
    file_sha256 = encode(sha256(original_file), 'hex')
WHERE original_file IS NOT NULL;

UPDATE resume_imports SET extraction_method = 'ai' WHERE extraction_status = 'completed';

CREATE TABLE resume_import_records (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    import_id UUID NOT NULL REFERENCES resume_imports(id) ON DELETE CASCADE,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    -- profile | experience | project | skill | education | certification
    record_kind VARCHAR(20) NOT NULL,
    record_id UUID NOT NULL,
    proposal_key VARCHAR(100) NOT NULL,
    -- created | updated
    action VARCHAR(10) NOT NULL,
    -- Resume lines the record came from (for verification).
    source_excerpt TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (action IN ('created', 'updated')),
    CHECK (record_kind IN ('profile', 'experience', 'project', 'skill', 'education', 'certification'))
);

CREATE INDEX idx_resume_import_records_import ON resume_import_records (import_id);
CREATE INDEX idx_resume_import_records_record ON resume_import_records (user_id, record_kind, record_id);

ALTER TABLE ai_workers
    -- Task purposes this node accepts (jd_analysis, resume, resume_import,
    -- general, ...). Empty = all.
    ADD COLUMN task_types TEXT[] NOT NULL DEFAULT '{}',
    -- Advertised by the node: { "label", "gpu", "profile", "cpus",
    -- "memory_gb", "max_concurrent", "platform" }. Display only; never
    -- trusted for authorization.
    ADD COLUMN capabilities JSONB NOT NULL DEFAULT '{}'::jsonb;

-- Pending-queue size checks (AI_MAX_PENDING_TASKS) and per-purpose claims.
CREATE INDEX IF NOT EXISTS idx_ai_tasks_pending_purpose ON ai_tasks (purpose) WHERE status = 'pending';
