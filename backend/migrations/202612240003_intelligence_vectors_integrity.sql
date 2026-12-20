-- Integrity fixes, India eligibility, run metrics v2, cover-letter history
-- and the optional vector index (docs/ai/VECTOR_INTELLIGENCE.md).
--
-- Version numbering: migrations use a monotonic YYYYMMDDNNNN sequence that
-- has run ahead of the calendar since 202612200001. sqlx orders by version
-- and stores checksums of applied files, so existing names are kept; the
-- next migration must use a version greater than this one (see
-- docs/database/DATABASE_DOCUMENTATION.md §5).
--
-- Additive. Does NOT require the pgvector extension: embeddings are stored
-- as REAL[] (portable, exact). pgvector is used only when it is already
-- installed and VECTOR_STORAGE=pgvector (cast at query time).

-- 1. Resume artifacts: allow the verified storage migration to change ONLY
--    the location of the bytes (backend, key, inline data) when the
--    checksum is unchanged. Every other column stays immutable.
CREATE OR REPLACE FUNCTION resume_artifact_guard() RETURNS trigger AS $$
BEGIN
    IF TG_OP = 'UPDATE' THEN
        IF (NEW.id, NEW.user_id, NEW.resume_version_id, NEW.format, NEW.content_sha256, NEW.template_id,
            NEW.template_version, NEW.renderer_version, NEW.file_name, NEW.content_type, NEW.byte_size,
            NEW.sha256, NEW.provenance, NEW.created_at)
           IS DISTINCT FROM
           (OLD.id, OLD.user_id, OLD.resume_version_id, OLD.format, OLD.content_sha256, OLD.template_id,
            OLD.template_version, OLD.renderer_version, OLD.file_name, OLD.content_type, OLD.byte_size,
            OLD.sha256, OLD.provenance, OLD.created_at) THEN
            RAISE EXCEPTION 'resume artifacts are immutable (only their storage location may move)';
        END IF;
        RETURN NEW;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM resume_versions v WHERE v.id = NEW.resume_version_id AND v.user_id = NEW.user_id) THEN
        RAISE EXCEPTION 'resume artifact owner does not match its version';
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

-- A submitted application keeps its resume version: once submitted, the
-- submitted version and file ids cannot be changed or cleared.
CREATE OR REPLACE FUNCTION application_submission_guard() RETURNS trigger AS $$
BEGIN
    IF OLD.submitted_resume_version_id IS NOT NULL
       AND (NEW.submitted_resume_version_id IS DISTINCT FROM OLD.submitted_resume_version_id
            OR (cardinality(OLD.submitted_artifact_ids) > 0 AND NEW.submitted_artifact_ids IS DISTINCT FROM OLD.submitted_artifact_ids)) THEN
        RAISE EXCEPTION 'the resume an application was submitted with cannot be changed';
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;
CREATE TRIGGER trg_application_submission_guard
    BEFORE UPDATE ON applications
    FOR EACH ROW EXECUTE FUNCTION application_submission_guard();

-- 2. India eligibility separate from region: a worldwide remote job is
--    open to India; "remote, countries not stated" stays NULL (unknown).
ALTER TABLE jobs ADD COLUMN india_eligible BOOLEAN;
UPDATE jobs SET india_eligible = TRUE WHERE region IN ('india', 'remote_india', 'hybrid_india');
UPDATE jobs SET india_eligible = TRUE WHERE region = 'global_remote' AND eligibility = 'Remote, open worldwide';
UPDATE jobs SET india_eligible = FALSE WHERE region = 'country';

-- 3. Run metrics v2 (sources selected/zero-result, unique employers,
--    low-confidence extractions, retained) in one JSONB to avoid a column
--    per measure. NULL = not recorded.
ALTER TABLE job_search_runs ADD COLUMN metrics JSONB;

-- 4. Duplicate suggestions now carry their kind and the signals used.
ALTER TABLE job_duplicate_candidates
    ADD COLUMN kind VARCHAR(20) NOT NULL DEFAULT 'possible_duplicate',
    ADD CONSTRAINT job_duplicate_candidates_kind_check CHECK (kind IN ('possible_duplicate', 'similar_vacancy'));

ALTER TABLE job_source_links DROP CONSTRAINT IF EXISTS job_source_links_match_reason_check;
ALTER TABLE job_source_links ADD CONSTRAINT job_source_links_match_reason_check
    CHECK (match_reason IN ('origin', 'same_url', 'same_content', 'same_requisition'));

-- 5. Cover-letter history: every replaced draft is kept.
CREATE TABLE application_cover_letter_history (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    application_id UUID NOT NULL REFERENCES applications(id) ON DELETE CASCADE,
    user_id UUID REFERENCES users(id) ON DELETE CASCADE,
    cover_letter TEXT NOT NULL,
    replaced_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX idx_cover_letter_history_app ON application_cover_letter_history (application_id, replaced_at DESC);
CREATE OR REPLACE FUNCTION application_cover_letter_history_fn() RETURNS trigger AS $$
BEGIN
    IF OLD.cover_letter IS NOT NULL AND OLD.cover_letter <> '' AND NEW.cover_letter IS DISTINCT FROM OLD.cover_letter THEN
        INSERT INTO application_cover_letter_history (application_id, user_id, cover_letter) VALUES (OLD.id, OLD.user_id, OLD.cover_letter);
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;
CREATE TRIGGER trg_application_cover_letter_history
    AFTER UPDATE OF cover_letter ON applications
    FOR EACH ROW EXECUTE FUNCTION application_cover_letter_history_fn();

-- 6. Vector index (derived data; always rebuildable from source rows).
CREATE TABLE embedding_models (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    provider VARCHAR(30) NOT NULL,
    model VARCHAR(120) NOT NULL,
    dimensions INTEGER NOT NULL CHECK (dimensions BETWEEN 8 AND 8192),
    -- Bump EMBEDDING_VERSION to re-index with the same model.
    version INTEGER NOT NULL DEFAULT 1,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (provider, model, dimensions, version)
);

CREATE TABLE vector_entries (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    -- Owner. Every query filters on it; never shared between users.
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    -- job | contribution | project | requirement
    entity_type VARCHAR(20) NOT NULL,
    -- Source row id, or a content hash for derived texts (requirements).
    entity_key TEXT NOT NULL,
    model_id UUID NOT NULL REFERENCES embedding_models(id) ON DELETE CASCADE,
    content_hash CHAR(64) NOT NULL,
    dimensions INTEGER NOT NULL,
    embedding REAL[],
    -- pending | indexed | failed
    status VARCHAR(10) NOT NULL DEFAULT 'pending',
    attempts INTEGER NOT NULL DEFAULT 0,
    error TEXT,
    indexed_at TIMESTAMPTZ,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT vector_entries_type_check CHECK (entity_type IN ('job', 'contribution', 'project', 'requirement')),
    CONSTRAINT vector_entries_status_check CHECK (status IN ('pending', 'indexed', 'failed')),
    CONSTRAINT vector_entries_dimensions_check CHECK (
        status <> 'indexed' OR (embedding IS NOT NULL AND cardinality(embedding) = dimensions))
);
CREATE UNIQUE INDEX uq_vector_entries ON vector_entries (user_id, entity_type, entity_key, model_id);
CREATE INDEX idx_vector_entries_search ON vector_entries (user_id, model_id, entity_type) WHERE status = 'indexed';
CREATE INDEX idx_vector_entries_failed ON vector_entries (model_id, status) WHERE status = 'failed';

-- Deleting a source row deletes its vectors (no orphaned private data).
CREATE OR REPLACE FUNCTION vector_entries_source_deleted() RETURNS trigger AS $$
BEGIN
    DELETE FROM vector_entries WHERE entity_type = TG_ARGV[0] AND entity_key = OLD.id::text;
    RETURN OLD;
END;
$$ LANGUAGE plpgsql;
CREATE TRIGGER trg_vectors_job_deleted AFTER DELETE ON jobs
    FOR EACH ROW EXECUTE FUNCTION vector_entries_source_deleted('job');
CREATE TRIGGER trg_vectors_contribution_deleted AFTER DELETE ON career_contributions
    FOR EACH ROW EXECUTE FUNCTION vector_entries_source_deleted('contribution');
CREATE TRIGGER trg_vectors_project_deleted AFTER DELETE ON projects
    FOR EACH ROW EXECUTE FUNCTION vector_entries_source_deleted('project');
