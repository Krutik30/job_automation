-- Resume Store (docs/architecture/RESUME_STORE.md).
--
-- Additive. Existing rows are not rewritten except the one-line backfill of
-- `applications.submitted_resume_version_id` for applications already
-- marked submitted (their current resume is the one they were submitted
-- with: the app never changes an application's resume after approval).
--
-- What already existed and is reused:
--   * every generated version is a `resume_versions` row (job title and
--     company are copied, `job_id` is SET NULL when a job is deleted), with
--     its structured content, selection snapshot, blueprint and selection
--     revision;
--   * `storage.rs` (database | filesystem backends) for uploaded files.
-- What was missing: exports were rendered on every download and never
-- kept. `resume_artifacts` stores each exported file exactly once.

-- 1. A user-facing name for a version (search in the Resume Library).
ALTER TABLE resume_versions ADD COLUMN label VARCHAR(120);

-- 2. Saved artifacts. Bytes live in the configured storage backend
--    (FILE_STORAGE); this table holds metadata, checksum and location.
--    `data` is used only by the database backend (small files; see
--    docs/architecture/RESUME_STORE.md §Storage for the justification).
CREATE TABLE resume_artifacts (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    -- RESTRICT: a version with saved artifacts can never be deleted by a
    -- cascade; deletion must go through the documented retention path.
    resume_version_id UUID NOT NULL REFERENCES resume_versions(id) ON DELETE RESTRICT,
    format VARCHAR(10) NOT NULL,
    -- SHA-256 of the structured content that was rendered.
    content_sha256 CHAR(64) NOT NULL,
    template_id VARCHAR(40) NOT NULL,
    template_version INTEGER NOT NULL,
    renderer_version INTEGER NOT NULL,
    file_name VARCHAR(200) NOT NULL,
    content_type VARCHAR(100) NOT NULL,
    byte_size INTEGER NOT NULL,
    -- SHA-256 of the stored bytes (verified on every download).
    sha256 CHAR(64) NOT NULL,
    storage_backend VARCHAR(20) NOT NULL,
    storage_key TEXT,
    data BYTEA,
    -- Version status, blueprint, selection id/revision at render time.
    provenance JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT resume_artifacts_format_check CHECK (format IN ('pdf', 'docx', 'txt', 'html')),
    CONSTRAINT resume_artifacts_backend_check CHECK (storage_backend IN ('database', 'filesystem', 'object')),
    CONSTRAINT resume_artifacts_location_check CHECK (
        (storage_backend = 'database' AND data IS NOT NULL AND storage_key IS NULL)
        OR (storage_backend <> 'database' AND data IS NULL AND storage_key IS NOT NULL)),
    CONSTRAINT resume_artifacts_size_check CHECK (byte_size >= 0 AND byte_size <= 20971520)
);
-- One artifact per (version, format, rendered content, renderer, template).
CREATE UNIQUE INDEX uq_resume_artifacts_rendering ON resume_artifacts
    (resume_version_id, format, content_sha256, renderer_version, template_id, template_version);
CREATE INDEX idx_resume_artifacts_user ON resume_artifacts (user_id, created_at DESC);
CREATE INDEX idx_resume_artifacts_version ON resume_artifacts (resume_version_id, format, created_at DESC);

-- Artifacts are immutable and belong to the version's owner.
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

CREATE TRIGGER trg_resume_artifact_guard
    BEFORE INSERT OR UPDATE ON resume_artifacts
    FOR EACH ROW EXECUTE FUNCTION resume_artifact_guard();

-- 3. Approved (and later superseded) versions never change content. The
--    application code already refuses this; the trigger makes it a rule.
CREATE OR REPLACE FUNCTION resume_version_content_guard() RETURNS trigger AS $$
BEGIN
    IF OLD.status IN ('approved', 'superseded')
       AND (NEW.content IS DISTINCT FROM OLD.content OR NEW.job_title IS DISTINCT FROM OLD.job_title
            OR NEW.job_company IS DISTINCT FROM OLD.job_company) THEN
        RAISE EXCEPTION 'an approved resume version is read-only (duplicate it to make changes)';
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER trg_resume_version_content_guard
    BEFORE UPDATE ON resume_versions
    FOR EACH ROW EXECUTE FUNCTION resume_version_content_guard();

-- 4. Which exact version (and files) an application was submitted with.
--    RESTRICT: a submitted resume can never be removed by a cascade.
ALTER TABLE applications
    ADD COLUMN submitted_resume_version_id UUID REFERENCES resume_versions(id) ON DELETE RESTRICT,
    ADD COLUMN submitted_artifact_ids UUID[] NOT NULL DEFAULT '{}';

UPDATE applications
SET submitted_resume_version_id = resume_version_id
WHERE status = 'submitted' AND resume_version_id IS NOT NULL AND submitted_resume_version_id IS NULL;

CREATE INDEX idx_applications_submitted_version ON applications (submitted_resume_version_id)
    WHERE submitted_resume_version_id IS NOT NULL;

-- 5. Uploaded resumes may also live in object storage now.
ALTER TABLE resume_imports DROP CONSTRAINT resume_imports_storage_backend_check;
ALTER TABLE resume_imports ADD CONSTRAINT resume_imports_storage_backend_check
    CHECK (storage_backend IN ('database', 'filesystem', 'object'));
