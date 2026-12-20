-- Career Library (Phase 1): contributions, tracks, tags, evidence links and
-- presentation variants on top of the existing Master Career Profile.
--
-- Additive only. Existing records and IDs are unchanged. The profile tables
-- stay the single source of truth; tracks, tags and evidence links refer to
-- them and are never copies.
--
-- Asset references: tags, tracks and evidence links refer to any career
-- asset by (asset_type, asset_id). PostgreSQL cannot enforce a foreign key
-- across several tables, so:
--   * the API verifies ownership of every referenced asset, and
--   * AFTER DELETE triggers on each asset table remove its links (deleting a
--     link or a track never deletes an asset).
--
-- Contributions and the legacy `work_experiences.achievements` array are
-- kept in step by triggers, so Resume Studio, job fit and existing APIs
-- keep reading `achievements` unchanged:
--   * writing the array (existing experience form, resume import) creates
--     contributions for new lines and archives contributions whose line was
--     removed (never deletes them, so tags/variants are not lost);
--   * writing contributions (Career Library) rewrites the array from the
--     non-archived contributions in display order.
-- Existing resume versions keep their own profile snapshot and are not
-- affected.

-- Asset types usable in references.
-- experience | project | skill | education | certification | contribution | evidence | track

CREATE TABLE career_contributions (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    profile_id UUID NOT NULL REFERENCES user_profiles(id) ON DELETE CASCADE,
    -- Exactly one parent: the employment or the project it belongs to.
    experience_id UUID REFERENCES work_experiences(id) ON DELETE CASCADE,
    project_id UUID REFERENCES projects(id) ON DELETE CASCADE,
    -- responsibility | achievement | contribution
    kind VARCHAR(20) NOT NULL DEFAULT 'contribution',
    -- The original fact, as the user (or their resume) stated it.
    text TEXT NOT NULL,
    -- manual (Career Library) | profile (experience form) | import | migrated
    source VARCHAR(20) NOT NULL DEFAULT 'manual',
    source_import_id UUID REFERENCES resume_imports(id) ON DELETE SET NULL,
    display_order INTEGER NOT NULL DEFAULT 0,
    archived_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (num_nonnulls(experience_id, project_id) = 1),
    CHECK (kind IN ('responsibility', 'achievement', 'contribution')),
    CHECK (source IN ('manual', 'profile', 'import', 'migrated')),
    CHECK (btrim(text) <> '' AND char_length(text) <= 2000)
);

CREATE INDEX idx_career_contributions_experience ON career_contributions (experience_id, display_order) WHERE experience_id IS NOT NULL;
CREATE INDEX idx_career_contributions_project ON career_contributions (project_id, display_order) WHERE project_id IS NOT NULL;
CREATE INDEX idx_career_contributions_user ON career_contributions (user_id);

CREATE TABLE career_tracks (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name VARCHAR(80) NOT NULL,
    description TEXT,
    is_default BOOLEAN NOT NULL DEFAULT FALSE,
    display_order INTEGER NOT NULL DEFAULT 0,
    archived_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (btrim(name) <> ''),
    CHECK (NOT (is_default AND archived_at IS NOT NULL))
);

CREATE UNIQUE INDEX uq_career_tracks_name ON career_tracks (user_id, lower(name));
CREATE UNIQUE INDEX uq_career_tracks_default ON career_tracks (user_id) WHERE is_default;

-- Membership: a reference to an existing asset, never a copy.
CREATE TABLE career_track_items (
    track_id UUID NOT NULL REFERENCES career_tracks(id) ON DELETE CASCADE,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    asset_type VARCHAR(20) NOT NULL,
    asset_id UUID NOT NULL,
    -- primary | secondary relevance of the asset for this track
    relevance VARCHAR(10) NOT NULL DEFAULT 'primary',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (track_id, asset_type, asset_id),
    CHECK (asset_type IN ('experience', 'project', 'skill', 'education', 'certification', 'contribution', 'evidence')),
    CHECK (relevance IN ('primary', 'secondary'))
);

CREATE INDEX idx_career_track_items_asset ON career_track_items (user_id, asset_type, asset_id);

CREATE TABLE career_tags (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    -- technical_skill | responsibility | domain | capability | work_type |
    -- relevance | preference | other. A tag is a label, never proof of
    -- proficiency: skill classification stays in `skills` and evidence.
    category VARCHAR(20) NOT NULL,
    name VARCHAR(80) NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (category IN ('technical_skill', 'responsibility', 'domain', 'capability', 'work_type', 'relevance', 'preference', 'other')),
    CHECK (btrim(name) <> '')
);

CREATE UNIQUE INDEX uq_career_tags_name ON career_tags (user_id, category, lower(name));

CREATE TABLE career_tag_links (
    tag_id UUID NOT NULL REFERENCES career_tags(id) ON DELETE CASCADE,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    asset_type VARCHAR(20) NOT NULL,
    asset_id UUID NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (tag_id, asset_type, asset_id),
    CHECK (asset_type IN ('experience', 'project', 'skill', 'education', 'certification', 'contribution', 'evidence', 'track'))
);

CREATE INDEX idx_career_tag_links_asset ON career_tag_links (user_id, asset_type, asset_id);

-- Which evidence supports which asset (the existing career_evidence rows).
CREATE TABLE career_evidence_links (
    evidence_id UUID NOT NULL REFERENCES career_evidence(id) ON DELETE CASCADE,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    asset_type VARCHAR(20) NOT NULL,
    asset_id UUID NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (evidence_id, asset_type, asset_id),
    CHECK (asset_type IN ('experience', 'project', 'skill', 'education', 'certification', 'contribution'))
);

CREATE INDEX idx_career_evidence_links_asset ON career_evidence_links (user_id, asset_type, asset_id);

-- Alternative wordings of ONE contribution (same work, different angle).
-- The contribution's text is never changed by a variant.
CREATE TABLE contribution_variants (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    contribution_id UUID NOT NULL REFERENCES career_contributions(id) ON DELETE CASCADE,
    -- e.g. "Backend", "Data engineering", "Automation"
    angle VARCHAR(80) NOT NULL,
    text TEXT NOT NULL,
    -- user (written by the user) | ai (AI draft)
    origin VARCHAR(10) NOT NULL,
    -- draft | approved | rejected. Only approved variants are reusable.
    status VARCHAR(10) NOT NULL DEFAULT 'draft',
    track_id UUID REFERENCES career_tracks(id) ON DELETE SET NULL,
    model VARCHAR(100),
    -- Deterministic checks against the original (numbers/terms not found).
    review_notes TEXT[] NOT NULL DEFAULT '{}',
    approved_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (origin IN ('user', 'ai')),
    CHECK (status IN ('draft', 'approved', 'rejected')),
    CHECK (status <> 'approved' OR approved_at IS NOT NULL),
    CHECK (btrim(text) <> '' AND char_length(text) <= 2000),
    CHECK (btrim(angle) <> '')
);

CREATE INDEX idx_contribution_variants_contribution ON contribution_variants (contribution_id);

-- ---------------------------------------------------------------------------
-- Link cleanup when an asset is deleted (TG_ARGV[0] = asset type).
-- ---------------------------------------------------------------------------
CREATE FUNCTION career_asset_deleted() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM career_tag_links WHERE asset_type = TG_ARGV[0] AND asset_id = OLD.id;
    DELETE FROM career_track_items WHERE asset_type = TG_ARGV[0] AND asset_id = OLD.id;
    DELETE FROM career_evidence_links WHERE asset_type = TG_ARGV[0] AND asset_id = OLD.id;
    RETURN NULL;
END $$;

CREATE TRIGGER trg_career_links_experience AFTER DELETE ON work_experiences FOR EACH ROW EXECUTE FUNCTION career_asset_deleted('experience');
CREATE TRIGGER trg_career_links_project AFTER DELETE ON projects FOR EACH ROW EXECUTE FUNCTION career_asset_deleted('project');
CREATE TRIGGER trg_career_links_skill AFTER DELETE ON skills FOR EACH ROW EXECUTE FUNCTION career_asset_deleted('skill');
CREATE TRIGGER trg_career_links_education AFTER DELETE ON education FOR EACH ROW EXECUTE FUNCTION career_asset_deleted('education');
CREATE TRIGGER trg_career_links_certification AFTER DELETE ON certifications FOR EACH ROW EXECUTE FUNCTION career_asset_deleted('certification');
CREATE TRIGGER trg_career_links_contribution AFTER DELETE ON career_contributions FOR EACH ROW EXECUTE FUNCTION career_asset_deleted('contribution');
CREATE TRIGGER trg_career_links_evidence AFTER DELETE ON career_evidence FOR EACH ROW EXECUTE FUNCTION career_asset_deleted('evidence');
CREATE TRIGGER trg_career_links_track AFTER DELETE ON career_tracks FOR EACH ROW EXECUTE FUNCTION career_asset_deleted('track');

-- ---------------------------------------------------------------------------
-- achievements[] ⇄ contributions synchronisation
-- ---------------------------------------------------------------------------

-- Array written (experience form, resume import, legacy API).
CREATE FUNCTION career_contributions_from_achievements() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    owner UUID;
BEGIN
    IF pg_trigger_depth() > 1 THEN
        RETURN NULL; -- written by the reverse sync below
    END IF;
    IF TG_OP = 'UPDATE' AND NEW.achievements IS NOT DISTINCT FROM OLD.achievements THEN
        RETURN NULL;
    END IF;
    SELECT user_id INTO owner FROM user_profiles WHERE id = NEW.profile_id;
    IF owner IS NULL THEN
        RETURN NULL;
    END IF;
    -- Lines removed from the array: archive (keeps tags, tracks, variants).
    UPDATE career_contributions c SET archived_at = NOW(), updated_at = NOW()
    WHERE c.experience_id = NEW.id AND c.archived_at IS NULL AND NOT (c.text = ANY (NEW.achievements));
    -- Lines still (or again) present: order, and un-archive.
    UPDATE career_contributions c SET archived_at = NULL, display_order = a.ord::int, updated_at = NOW()
    FROM (SELECT DISTINCT ON (t) t, ord FROM unnest(NEW.achievements) WITH ORDINALITY AS u(t, ord) ORDER BY t, ord) a
    WHERE c.experience_id = NEW.id AND c.text = a.t;
    -- New lines.
    INSERT INTO career_contributions (user_id, profile_id, experience_id, kind, text, source, display_order)
    SELECT owner, NEW.profile_id, NEW.id, 'achievement', a.t, 'profile', a.ord::int
    FROM (SELECT DISTINCT ON (t) t, ord FROM unnest(NEW.achievements) WITH ORDINALITY AS u(t, ord)
          WHERE btrim(t) <> '' AND char_length(t) <= 2000 ORDER BY t, ord) a
    WHERE NOT EXISTS (SELECT 1 FROM career_contributions c WHERE c.experience_id = NEW.id AND c.text = a.t);
    RETURN NULL;
END $$;

CREATE TRIGGER trg_contributions_from_achievements
    AFTER INSERT OR UPDATE OF achievements ON work_experiences
    FOR EACH ROW EXECUTE FUNCTION career_contributions_from_achievements();

-- Contributions written (Career Library): rebuild the array.
CREATE FUNCTION career_achievements_from_contributions() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    exp UUID;
BEGIN
    IF pg_trigger_depth() > 1 THEN
        RETURN NULL; -- written by the forward sync above, or by a cascade
    END IF;
    IF TG_OP = 'DELETE' THEN
        exp := OLD.experience_id;
    ELSE
        exp := NEW.experience_id;
    END IF;
    IF exp IS NOT NULL THEN
        UPDATE work_experiences w
        SET achievements = COALESCE((SELECT array_agg(c.text ORDER BY c.display_order, c.created_at)
                                     FROM career_contributions c
                                     WHERE c.experience_id = exp AND c.archived_at IS NULL), '{}'),
            updated_at = NOW()
        WHERE w.id = exp;
    END IF;
    RETURN NULL;
END $$;


-- ---------------------------------------------------------------------------
-- Backfill: every existing achievement line becomes a contribution of its
-- employment (same text, same order). The reverse-sync trigger is created
-- after the backfill so existing arrays are not rewritten.
-- ---------------------------------------------------------------------------
INSERT INTO career_contributions (user_id, profile_id, experience_id, kind, text, source, display_order)
SELECT p.user_id, w.profile_id, w.id, 'achievement', a.t, 'migrated', a.ord::int
FROM work_experiences w
JOIN user_profiles p ON p.id = w.profile_id AND p.user_id IS NOT NULL
CROSS JOIN LATERAL (
    SELECT DISTINCT ON (t) t, ord FROM unnest(w.achievements) WITH ORDINALITY AS u(t, ord)
    WHERE btrim(t) <> '' AND char_length(t) <= 2000 ORDER BY t, ord
) a;

CREATE TRIGGER trg_achievements_from_contributions
    AFTER INSERT OR UPDATE OR DELETE ON career_contributions
    FOR EACH ROW EXECUTE FUNCTION career_achievements_from_contributions();
