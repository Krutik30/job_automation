-- Resume Studio integrity constraints.
-- (202612080001 is left untouched because it may already be applied.)

-- At most one approved resume per job. Approving a version supersedes the
-- previous approved version in the same transaction.
CREATE UNIQUE INDEX uq_resume_versions_one_approved
    ON resume_versions (job_id)
    WHERE status = 'approved' AND job_id IS NOT NULL;

ALTER TABLE resume_versions
    ADD CONSTRAINT resume_versions_version_number_check CHECK (version_number >= 1),
    ADD CONSTRAINT resume_versions_approved_at_check
        CHECK (status <> 'approved' OR approved_at IS NOT NULL);
