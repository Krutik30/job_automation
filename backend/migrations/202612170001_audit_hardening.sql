-- Project audit hardening (docs/engineering/PROJECT_AUDIT_REPORT.md).
--
-- A-03: application links from external feeds are kept only when they are
-- absolute http(s) URLs. New rows are filtered in code
-- (jobs::safe_http_url); this clears earlier non-http values such as
-- `javascript:` or `data:` links. Only the unusable link is cleared: the
-- job, its posting URL and its history stay. Not reversible (the cleared
-- values were unsafe by definition).
UPDATE jobs
   SET apply_url = NULL
 WHERE apply_url IS NOT NULL
   AND apply_url !~* '^https?://[^[:space:]]+$';

UPDATE job_source_links
   SET apply_url = NULL
 WHERE apply_url IS NOT NULL
   AND apply_url !~* '^https?://[^[:space:]]+$';

-- A-06: finished AI tasks keep their prompt/response for 7 days
-- (ai::recover clears them afterwards). Index for that sweep.
CREATE INDEX IF NOT EXISTS idx_ai_tasks_finished
    ON ai_tasks (completed_at)
    WHERE status IN ('completed', 'failed', 'cancelled');
