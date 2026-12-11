-- Milestone 4: job-to-application pipeline.
--
-- One application per canonical job (no duplicates). Job details, JD
-- analysis, skill comparison and the resume live in their existing tables
-- and are referenced, not copied; the title/company snapshot only keeps
-- history readable if the job is deleted. Activity is recorded in
-- `job_events` (event types `application_*`).

CREATE TABLE applications (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    job_id UUID REFERENCES jobs(id) ON DELETE SET NULL,
    job_title VARCHAR(250) NOT NULL,
    job_company VARCHAR(200) NOT NULL,
    -- preparing        analysis and/or resume draft in progress
    -- ready_for_review package complete; waiting for your review
    -- approved         you approved the package (resume version approved)
    -- applying         you opened the original application page
    -- submitted        you confirmed you submitted it (self-reported, not verified)
    -- withdrawn        you stopped this application
    status VARCHAR(20) NOT NULL DEFAULT 'preparing',
    -- interest | prepare (what started it)
    origin VARCHAR(20) NOT NULL DEFAULT 'prepare',
    resume_version_id UUID REFERENCES resume_versions(id) ON DELETE SET NULL,
    cover_letter TEXT,
    -- Last preparation problem (e.g. no description, empty career profile).
    prepare_error TEXT,
    notes TEXT,
    approved_at TIMESTAMPTZ,
    opened_apply_at TIMESTAMPTZ,
    submitted_at TIMESTAMPTZ,
    withdrawn_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (status IN ('preparing', 'ready_for_review', 'approved', 'applying', 'submitted', 'withdrawn')),
    CHECK (origin IN ('interest', 'prepare')),
    CHECK (status <> 'approved' OR approved_at IS NOT NULL),
    CHECK (status <> 'submitted' OR submitted_at IS NOT NULL)
);

-- At most one application per job.
CREATE UNIQUE INDEX uq_applications_job ON applications (job_id) WHERE job_id IS NOT NULL;
CREATE INDEX idx_applications_status ON applications (status, updated_at DESC);
