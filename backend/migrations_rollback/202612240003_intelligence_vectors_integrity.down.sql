-- Rollback of 202612240003. Manual use only. Vectors are derived data and
-- can be rebuilt; cover-letter history is lost.
DROP TRIGGER IF EXISTS trg_vectors_project_deleted ON projects;
DROP TRIGGER IF EXISTS trg_vectors_contribution_deleted ON career_contributions;
DROP TRIGGER IF EXISTS trg_vectors_job_deleted ON jobs;
DROP FUNCTION IF EXISTS vector_entries_source_deleted();
DROP TABLE IF EXISTS vector_entries;
DROP TABLE IF EXISTS embedding_models;
DROP TRIGGER IF EXISTS trg_application_cover_letter_history ON applications;
DROP FUNCTION IF EXISTS application_cover_letter_history_fn();
DROP TABLE IF EXISTS application_cover_letter_history;
ALTER TABLE job_duplicate_candidates DROP CONSTRAINT IF EXISTS job_duplicate_candidates_kind_check, DROP COLUMN IF EXISTS kind;
ALTER TABLE job_search_runs DROP COLUMN IF EXISTS metrics;
-- Fails if links with match_reason 'same_requisition' exist (relabel them first).
ALTER TABLE job_source_links DROP CONSTRAINT IF EXISTS job_source_links_match_reason_check;
ALTER TABLE job_source_links ADD CONSTRAINT job_source_links_match_reason_check
    CHECK (match_reason IN ('origin', 'same_url', 'same_content'));
ALTER TABLE jobs DROP COLUMN IF EXISTS india_eligible;
DROP TRIGGER IF EXISTS trg_application_submission_guard ON applications;
DROP FUNCTION IF EXISTS application_submission_guard();
-- Restore the stricter artifact guard (no location moves).
CREATE OR REPLACE FUNCTION resume_artifact_guard() RETURNS trigger AS $$
BEGIN
    IF TG_OP = 'UPDATE' THEN
        RAISE EXCEPTION 'resume artifacts are immutable (create a new artifact instead)';
    END IF;
    IF NOT EXISTS (SELECT 1 FROM resume_versions v WHERE v.id = NEW.resume_version_id AND v.user_id = NEW.user_id) THEN
        RAISE EXCEPTION 'resume artifact owner does not match its version';
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;
DELETE FROM _sqlx_migrations WHERE version = 202612240003;
