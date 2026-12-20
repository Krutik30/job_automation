-- Review fixes for Career Intelligence (migration 202612220001).
--
-- 1. Deleting a contribution (or its employment/project) failed when a job
--    selection used one of its approved wordings: the variant's ON DELETE
--    SET NULL updated the selection item, and the item ownership trigger
--    then looked up the contribution that was already being deleted.
--    Ownership is now re-checked on UPDATE only when the reference changes.
-- 2. Resume versions: the selection snapshot cannot change once written, and
--    the selection / blueprint of a version must be the same user's
--    (previously enforced only in application code).
-- 3. Contributions remember the text they were first recorded with
--    (`source_text`), so a repeated resume import does not re-add a line the
--    user has since reworded.
--
-- Additive; no existing row is deleted. `source_text` is backfilled from the
-- current text with the sync trigger disabled (no achievements rewrite).

CREATE OR REPLACE FUNCTION career_reference_owner_check() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'UPDATE' AND NEW.asset_type = OLD.asset_type AND NEW.asset_id = OLD.asset_id AND NEW.user_id = OLD.user_id THEN
        RETURN NEW; -- reference unchanged (e.g. a cascading SET NULL elsewhere)
    END IF;
    IF career_asset_owner(NEW.asset_type, NEW.asset_id) IS DISTINCT FROM NEW.user_id THEN
        RAISE EXCEPTION 'Referenced career record % % does not belong to this user', NEW.asset_type, NEW.asset_id
            USING ERRCODE = 'foreign_key_violation';
    END IF;
    RETURN NEW;
END $$;

CREATE OR REPLACE FUNCTION job_selection_item_check() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NOT (TG_OP = 'UPDATE' AND NEW.asset_type = OLD.asset_type AND NEW.asset_id = OLD.asset_id AND NEW.user_id = OLD.user_id)
       AND career_asset_owner(NEW.asset_type, NEW.asset_id) IS DISTINCT FROM NEW.user_id THEN
        RAISE EXCEPTION 'Referenced career record % % does not belong to this user', NEW.asset_type, NEW.asset_id
            USING ERRCODE = 'foreign_key_violation';
    END IF;
    -- A wording is checked only when it is set or changed (SET NULL passes).
    IF NEW.variant_id IS NOT NULL
       AND (TG_OP = 'INSERT' OR NEW.variant_id IS DISTINCT FROM OLD.variant_id)
       AND NOT EXISTS (
           SELECT 1 FROM contribution_variants v
           WHERE v.id = NEW.variant_id AND v.user_id = NEW.user_id AND v.contribution_id = NEW.asset_id
       ) THEN
        RAISE EXCEPTION 'The wording does not belong to this contribution' USING ERRCODE = 'foreign_key_violation';
    END IF;
    RETURN NEW;
END $$;

-- Resume versions: immutable snapshot, same-user selection and blueprint.
CREATE FUNCTION resume_version_selection_check() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'UPDATE' AND OLD.selection_snapshot IS NOT NULL
       AND NEW.selection_snapshot IS DISTINCT FROM OLD.selection_snapshot THEN
        RAISE EXCEPTION 'The selection snapshot of a resume version cannot be changed' USING ERRCODE = 'check_violation';
    END IF;
    IF NEW.selection_id IS NOT NULL AND (TG_OP = 'INSERT' OR NEW.selection_id IS DISTINCT FROM OLD.selection_id)
       AND NOT EXISTS (SELECT 1 FROM job_resume_selections s WHERE s.id = NEW.selection_id AND s.user_id = NEW.user_id) THEN
        RAISE EXCEPTION 'The career selection does not belong to this user' USING ERRCODE = 'foreign_key_violation';
    END IF;
    IF NEW.blueprint_id IS NOT NULL AND (TG_OP = 'INSERT' OR NEW.blueprint_id IS DISTINCT FROM OLD.blueprint_id)
       AND NOT EXISTS (SELECT 1 FROM resume_blueprints b WHERE b.id = NEW.blueprint_id AND b.user_id = NEW.user_id) THEN
        RAISE EXCEPTION 'The blueprint does not belong to this user' USING ERRCODE = 'foreign_key_violation';
    END IF;
    RETURN NEW;
END $$;

CREATE TRIGGER trg_resume_versions_selection BEFORE INSERT OR UPDATE ON resume_versions
    FOR EACH ROW EXECUTE FUNCTION resume_version_selection_check();

-- Text a contribution was first recorded with (import / form / Library).
ALTER TABLE career_contributions ADD COLUMN source_text TEXT;
ALTER TABLE career_contributions DISABLE TRIGGER trg_achievements_from_contributions;
UPDATE career_contributions SET source_text = text WHERE source_text IS NULL;
ALTER TABLE career_contributions ENABLE TRIGGER trg_achievements_from_contributions;
CREATE INDEX idx_career_contributions_source_text ON career_contributions (COALESCE(experience_id, project_id), md5(source_text));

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
        NEW.source_text := COALESCE(OLD.source_text, NEW.source_text, OLD.text);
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
    NEW.source_text := COALESCE(NEW.source_text, NEW.text);
    RETURN NEW;
END $$;
