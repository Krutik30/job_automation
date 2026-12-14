-- Manual rollback of 202612200001_onboarding_storage_compute.sql.
-- Run ONLY after restoring the previous backend build, and only after a
-- backup. Files stored with FILE_STORAGE=filesystem are NOT moved back into
-- the database by this script: copy them back first (see
-- docs/architecture/FILE_STORAGE.md) or they become unreachable.

DROP INDEX IF EXISTS idx_ai_tasks_pending_purpose;
ALTER TABLE ai_workers DROP COLUMN IF EXISTS capabilities;
ALTER TABLE ai_workers DROP COLUMN IF EXISTS task_types;

DROP TABLE IF EXISTS resume_import_records;

ALTER TABLE resume_imports DROP CONSTRAINT IF EXISTS resume_imports_storage_key_check;
ALTER TABLE resume_imports DROP CONSTRAINT IF EXISTS resume_imports_extraction_method_check;
ALTER TABLE resume_imports DROP CONSTRAINT IF EXISTS resume_imports_storage_backend_check;
ALTER TABLE resume_imports DROP COLUMN IF EXISTS file_deleted_at;
ALTER TABLE resume_imports DROP COLUMN IF EXISTS extraction_method;
ALTER TABLE resume_imports DROP COLUMN IF EXISTS file_sha256;
ALTER TABLE resume_imports DROP COLUMN IF EXISTS file_size;
ALTER TABLE resume_imports DROP COLUMN IF EXISTS storage_key;
ALTER TABLE resume_imports DROP COLUMN IF EXISTS storage_backend;

DELETE FROM _sqlx_migrations WHERE version = 202612200001;
