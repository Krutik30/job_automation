-- Resume Studio: imported original resumes and tailored resume versions.
-- Career data stays in the existing profile tables (single source of truth);
-- user-confirmed facts are stored as career_evidence notes.

-- Original resumes are stored as uploaded and never modified; only the
-- extraction fields are filled in later.
CREATE TABLE resume_imports (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    profile_id UUID REFERENCES user_profiles(id) ON DELETE SET NULL,
    file_name VARCHAR(255),
    content_type VARCHAR(150),
    original_file BYTEA,
    original_text TEXT NOT NULL,
    extraction_status VARCHAR(20) NOT NULL DEFAULT 'not_requested',
    extraction_error TEXT,
    extracted JSONB,
    model VARCHAR(100),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (extraction_status IN ('not_requested', 'completed', 'failed'))
);

CREATE INDEX idx_resume_imports_created ON resume_imports (created_at DESC);

-- One row per generated (or duplicated) resume. Rows for different jobs are
-- independent; approved rows are read-only.
CREATE TABLE resume_versions (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    job_id UUID REFERENCES jobs(id) ON DELETE SET NULL,
    job_title VARCHAR(250) NOT NULL,
    job_company VARCHAR(200) NOT NULL,
    version_number INTEGER NOT NULL,
    parent_version_id UUID REFERENCES resume_versions(id) ON DELETE SET NULL,
    source_import_id UUID REFERENCES resume_imports(id) ON DELETE SET NULL,
    profile_id UUID REFERENCES user_profiles(id) ON DELETE SET NULL,
    profile_snapshot JSONB NOT NULL DEFAULT '{}'::jsonb,
    profile_hash TEXT,
    jd_analysis JSONB,
    story JSONB,
    content JSONB,
    coverage JSONB,
    questions JSONB NOT NULL DEFAULT '[]'::jsonb,
    warnings TEXT[] NOT NULL DEFAULT '{}',
    model VARCHAR(100),
    status VARCHAR(20) NOT NULL DEFAULT 'generating',
    progress TEXT,
    error TEXT,
    approved_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (status IN ('generating', 'draft', 'approved', 'superseded', 'failed'))
);

CREATE UNIQUE INDEX uq_resume_versions_job_number
    ON resume_versions (job_id, version_number)
    WHERE job_id IS NOT NULL;

CREATE INDEX idx_resume_versions_job ON resume_versions (job_id, created_at DESC);
