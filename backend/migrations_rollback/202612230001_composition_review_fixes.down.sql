-- Manual rollback of 202612230001_composition_review_fixes.sql. Run only
-- after a backup and together with the previous backend build. Restores the
-- 202612220001 trigger bodies (including the delete failure that migration
-- fixed) and drops `source_text`.

DROP TRIGGER IF EXISTS trg_resume_versions_selection ON resume_versions;
DROP FUNCTION IF EXISTS resume_version_selection_check();
DROP INDEX IF EXISTS idx_career_contributions_source_text;
ALTER TABLE career_contributions DROP COLUMN IF EXISTS source_text;

CREATE OR REPLACE FUNCTION career_reference_owner_check() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF career_asset_owner(NEW.asset_type, NEW.asset_id) IS DISTINCT FROM NEW.user_id THEN
        RAISE EXCEPTION 'Referenced career record % % does not belong to this user', NEW.asset_type, NEW.asset_id
            USING ERRCODE = 'foreign_key_violation';
    END IF;
    RETURN NEW;
END $$;

CREATE OR REPLACE FUNCTION job_selection_item_check() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF career_asset_owner(NEW.asset_type, NEW.asset_id) IS DISTINCT FROM NEW.user_id THEN
        RAISE EXCEPTION 'Referenced career record % % does not belong to this user', NEW.asset_type, NEW.asset_id
            USING ERRCODE = 'foreign_key_violation';
    END IF;
    IF NEW.variant_id IS NOT NULL AND NOT EXISTS (
        SELECT 1 FROM contribution_variants v
        WHERE v.id = NEW.variant_id AND v.user_id = NEW.user_id AND v.contribution_id = NEW.asset_id
    ) THEN
        RAISE EXCEPTION 'The wording does not belong to this contribution' USING ERRCODE = 'foreign_key_violation';
    END IF;
    RETURN NEW;
END $$;

CREATE OR REPLACE FUNCTION career_contribution_integrity() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    ok BOOLEAN;
BEGIN
    IF TG_OP = 'UPDATE' THEN
        IF NEW.experience_id IS DISTINCT FROM OLD.experience_id OR NEW.project_id IS DISTINCT FROM OLD.project_id
           OR NEW.user_id <> OLD.user_id OR NEW.profile_id <> OLD.profile_id THEN
            RAISE EXCEPTION 'A contribution stays with its original employment or project'
                USING ERRCODE = 'check_violation';
        END IF;
        RETURN NEW;
    END IF;
    SELECT EXISTS (
        SELECT 1 FROM user_profiles p
        WHERE p.id = NEW.profile_id AND p.user_id = NEW.user_id
          AND (NEW.experience_id IS NULL OR EXISTS (SELECT 1 FROM work_experiences w WHERE w.id = NEW.experience_id AND w.profile_id = p.id))
          AND (NEW.project_id IS NULL OR EXISTS (SELECT 1 FROM projects x WHERE x.id = NEW.project_id AND x.profile_id = p.id))
    ) INTO ok;
    IF NOT ok THEN
        RAISE EXCEPTION 'The contribution''s employment or project does not belong to this user'
            USING ERRCODE = 'foreign_key_violation';
    END IF;
    RETURN NEW;
END $$;

DELETE FROM _sqlx_migrations WHERE version = 202612230001;
