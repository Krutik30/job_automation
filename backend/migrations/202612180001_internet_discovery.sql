-- Internet job discovery (docs/discovery/SOURCE_COVERAGE.md, docs/discovery/automated-discovery.md).
-- Additive only. Jobs found by these layers are stored in the existing
-- `jobs` / `job_source_links` tables per user, exactly like other sources.

-- Shared registry of public employer boards and career sites. Public data:
-- no user id. Discovered via web search, career pages or manual imports.
CREATE TABLE discovery_targets (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    -- ats_board: synced through an official ATS board API (source = ATS id)
    -- career_site: crawled (source = 'web'), robots.txt respected
    kind VARCHAR(20) NOT NULL,
    source VARCHAR(30) NOT NULL,
    -- Board slug (ats_board) or host name (career_site), lowercased.
    identifier VARCHAR(255) NOT NULL,
    url TEXT,
    company_name VARCHAR(255),
    -- web_search | career_pages | manual_import | seed
    discovered_via VARCHAR(30) NOT NULL,
    -- active | empty (no postings) | failing (5+ errors in a row) |
    -- blocked (robots/401/403/404: not retried automatically) | disabled
    status VARCHAR(20) NOT NULL DEFAULT 'active',
    discovered_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    last_attempt_at TIMESTAMPTZ,
    last_success_at TIMESTAMPTZ,
    last_error TEXT,
    consecutive_failures INTEGER NOT NULL DEFAULT 0,
    jobs_last_seen INTEGER NOT NULL DEFAULT 0,
    CHECK (kind IN ('ats_board', 'career_site')),
    CHECK (status IN ('active', 'empty', 'failing', 'blocked', 'disabled'))
);
CREATE UNIQUE INDEX uq_discovery_targets ON discovery_targets (source, identifier);
CREATE INDEX idx_discovery_targets_due ON discovery_targets (kind, status, last_attempt_at);

-- When each user's runs last synced a target (each user's jobs come from
-- their own syncs; the registry itself is shared).
CREATE TABLE discovery_target_syncs (
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    target_id UUID NOT NULL REFERENCES discovery_targets(id) ON DELETE CASCADE,
    last_synced_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (user_id, target_id)
);

-- Daily request accounting per web search provider (quota enforcement and
-- the discovery dashboard). No queries or results are stored.
CREATE TABLE search_provider_usage (
    provider VARCHAR(30) NOT NULL,
    day DATE NOT NULL,
    requests INTEGER NOT NULL DEFAULT 0,
    results INTEGER NOT NULL DEFAULT 0,
    rate_limited INTEGER NOT NULL DEFAULT 0,
    errors INTEGER NOT NULL DEFAULT 0,
    last_error TEXT,
    last_success_at TIMESTAMPTZ,
    PRIMARY KEY (provider, day)
);

-- Seed the registry with the boards users already imported, so they are
-- kept in sync automatically (no user data copied: public board ids only).
INSERT INTO discovery_targets (kind, source, identifier, discovered_via)
SELECT DISTINCT 'ats_board', j.source,
       CASE WHEN j.source = 'smartrecruiters' THEN j.source_metadata->>'board' ELSE LOWER(j.source_metadata->>'board') END,
       'manual_import'
FROM jobs j
WHERE j.source IN ('greenhouse', 'lever', 'ashby', 'recruitee', 'workable', 'smartrecruiters')
  AND COALESCE(j.source_metadata->>'board', '') ~ '^[A-Za-z0-9._-]{1,100}$'
ON CONFLICT (source, identifier) DO NOTHING;
