-- Rollback of 202612240001_resume_store.sql. Manual use only (sqlx does not
-- run down migrations). WARNING: dropping resume_artifacts loses the record
-- of saved files; with FILE_STORAGE=filesystem/object the bytes stay in
-- storage and must be removed or archived by hand. Take a backup first.

ALTER TABLE resume_imports DROP CONSTRAINT resume_imports_storage_backend_check;
-- Fails if any import is stored in object storage (move those first).
ALTER TABLE resume_imports ADD CONSTRAINT resume_imports_storage_backend_check
    CHECK (storage_backend IN ('database', 'filesystem'));

DROP INDEX IF EXISTS idx_applications_submitted_version;
ALTER TABLE applications DROP COLUMN IF EXISTS submitted_artifact_ids;
ALTER TABLE applications DROP COLUMN IF EXISTS submitted_resume_version_id;

DROP TRIGGER IF EXISTS trg_resume_version_content_guard ON resume_versions;
DROP FUNCTION IF EXISTS resume_version_content_guard();
DROP TRIGGER IF EXISTS trg_resume_artifact_guard ON resume_artifacts;
DROP FUNCTION IF EXISTS resume_artifact_guard();
DROP TABLE IF EXISTS resume_artifacts;

ALTER TABLE resume_versions DROP COLUMN IF EXISTS label;

DELETE FROM _sqlx_migrations WHERE version = 202612240001;
