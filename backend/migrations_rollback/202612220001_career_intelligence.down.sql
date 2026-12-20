-- Manual rollback of 202612220001_career_intelligence.sql. Run only after a
-- backup and together with the previous backend build.
--
-- Dropped: resume blueprints, job-specific selections and the selection
-- columns of resume_versions (the resume content itself is kept). The
-- Career Library keeps its data; its sync functions return to the Phase 1
-- behaviour (an edited form line archives the old contribution and adds a
-- new one).

ALTER TABLE resume_versions
    DROP COLUMN IF EXISTS selection_snapshot,
    DROP COLUMN IF EXISTS blueprint_id,
    DROP COLUMN IF EXISTS selection_revision,
    DROP COLUMN IF EXISTS selection_id;

DROP TABLE IF EXISTS job_resume_selection_items;
DROP TABLE IF EXISTS job_resume_selections;
DROP TABLE IF EXISTS resume_blueprint_items;
DROP TABLE IF EXISTS resume_blueprints;
ALTER TABLE jobs DROP CONSTRAINT IF EXISTS uq_jobs_id_user;
DROP FUNCTION IF EXISTS job_selection_item_check();
DROP FUNCTION IF EXISTS job_selection_blueprint_check();

DROP TRIGGER IF EXISTS trg_career_links_tag ON career_tags;
DROP TRIGGER IF EXISTS trg_contribution_text_changed ON career_contributions;
DROP TRIGGER IF EXISTS trg_career_contribution_integrity ON career_contributions;
DROP TRIGGER IF EXISTS trg_variants_track_owner ON contribution_variants;
DROP TRIGGER IF EXISTS trg_evidence_links_owner ON career_evidence_links;
DROP TRIGGER IF EXISTS trg_track_items_owner ON career_track_items;
DROP TRIGGER IF EXISTS trg_tag_links_owner ON career_tag_links;
DROP INDEX IF EXISTS uq_career_contributions_active_text;
ALTER TABLE contribution_variants DROP CONSTRAINT IF EXISTS fk_contribution_variants_owner;
ALTER TABLE career_tag_links DROP CONSTRAINT IF EXISTS fk_career_tag_links_owner;
ALTER TABLE career_track_items DROP CONSTRAINT IF EXISTS fk_career_track_items_owner;
ALTER TABLE career_contributions DROP CONSTRAINT IF EXISTS uq_career_contributions_id_user;
ALTER TABLE career_tags DROP CONSTRAINT IF EXISTS uq_career_tags_id_user;
ALTER TABLE career_tracks DROP CONSTRAINT IF EXISTS uq_career_tracks_id_user;
DROP FUNCTION IF EXISTS career_contribution_text_changed();
DROP FUNCTION IF EXISTS career_contribution_integrity();
DROP FUNCTION IF EXISTS career_track_ref_check();
DROP FUNCTION IF EXISTS career_evidence_link_owner_check();
DROP FUNCTION IF EXISTS career_reference_owner_check();
DROP FUNCTION IF EXISTS career_asset_owner(TEXT, UUID);

-- Phase 1 function bodies.
CREATE OR REPLACE FUNCTION career_asset_deleted() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM career_tag_links WHERE asset_type = TG_ARGV[0] AND asset_id = OLD.id;
    DELETE FROM career_track_items WHERE asset_type = TG_ARGV[0] AND asset_id = OLD.id;
    DELETE FROM career_evidence_links WHERE asset_type = TG_ARGV[0] AND asset_id = OLD.id;
    RETURN NULL;
END $$;

CREATE OR REPLACE FUNCTION career_contributions_from_achievements() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    owner UUID;
BEGIN
    IF pg_trigger_depth() > 1 THEN
        RETURN NULL;
    END IF;
    IF TG_OP = 'UPDATE' AND NEW.achievements IS NOT DISTINCT FROM OLD.achievements THEN
        RETURN NULL;
    END IF;
    SELECT user_id INTO owner FROM user_profiles WHERE id = NEW.profile_id;
    IF owner IS NULL THEN
        RETURN NULL;
    END IF;
    UPDATE career_contributions c SET archived_at = NOW(), updated_at = NOW()
    WHERE c.experience_id = NEW.id AND c.archived_at IS NULL AND NOT (c.text = ANY (NEW.achievements));
    UPDATE career_contributions c SET archived_at = NULL, display_order = a.ord::int, updated_at = NOW()
    FROM (SELECT DISTINCT ON (t) t, ord FROM unnest(NEW.achievements) WITH ORDINALITY AS u(t, ord) ORDER BY t, ord) a
    WHERE c.experience_id = NEW.id AND c.text = a.t;
    INSERT INTO career_contributions (user_id, profile_id, experience_id, kind, text, source, display_order)
    SELECT owner, NEW.profile_id, NEW.id, 'achievement', a.t, 'profile', a.ord::int
    FROM (SELECT DISTINCT ON (t) t, ord FROM unnest(NEW.achievements) WITH ORDINALITY AS u(t, ord)
          WHERE btrim(t) <> '' AND char_length(t) <= 2000 ORDER BY t, ord) a
    WHERE NOT EXISTS (SELECT 1 FROM career_contributions c WHERE c.experience_id = NEW.id AND c.text = a.t);
    RETURN NULL;
END $$;

CREATE OR REPLACE FUNCTION career_achievements_from_contributions() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    exp UUID;
BEGIN
    IF pg_trigger_depth() > 1 THEN
        RETURN NULL;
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

DELETE FROM _sqlx_migrations WHERE version = 202612220001;
