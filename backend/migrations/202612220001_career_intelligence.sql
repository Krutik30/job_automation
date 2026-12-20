-- Career Intelligence & Dynamic Resume Composition (Phase 2).
--
-- Part A stabilises the Career Library (Phase 1, migration 202612210001):
--   * editing a line in the employment form keeps the same contribution
--     (identity, tags, tracks, evidence and variants) instead of archiving
--     it and creating a new one;
--   * the achievements array is rebuilt under a row lock, so concurrent
--     Career Library edits cannot leave it stale;
--   * approved variants return to draft whenever the original text changes,
--     whichever path changed it;
--   * ownership of every polymorphic reference is checked in the database,
--     not only in the API;
--   * a contribution can never move to another employment or project.
--
-- Part B adds Resume Blueprints, job-specific career selections and the
-- link from resume versions to the exact selection they were built from.
--
-- Additive only: no existing row is deleted or rewritten. New ownership
-- foreign keys are added NOT VALID (enforced for every new or changed row,
-- existing rows are not re-checked), so the migration cannot fail on an
-- existing database.

-- ===========================================================================
-- Part A — Career Library stabilisation
-- ===========================================================================

-- Owner (users.id) of any career asset, or NULL when it does not exist.
CREATE FUNCTION career_asset_owner(kind TEXT, asset UUID) RETURNS UUID
LANGUAGE sql STABLE AS $$
    SELECT CASE kind
        WHEN 'experience' THEN (SELECT p.user_id FROM work_experiences x JOIN user_profiles p ON p.id = x.profile_id WHERE x.id = asset)
        WHEN 'project' THEN (SELECT p.user_id FROM projects x JOIN user_profiles p ON p.id = x.profile_id WHERE x.id = asset)
        WHEN 'skill' THEN (SELECT p.user_id FROM skills x JOIN user_profiles p ON p.id = x.profile_id WHERE x.id = asset)
        WHEN 'education' THEN (SELECT p.user_id FROM education x JOIN user_profiles p ON p.id = x.profile_id WHERE x.id = asset)
        WHEN 'certification' THEN (SELECT p.user_id FROM certifications x JOIN user_profiles p ON p.id = x.profile_id WHERE x.id = asset)
        WHEN 'evidence' THEN (SELECT p.user_id FROM career_evidence x JOIN user_profiles p ON p.id = x.profile_id WHERE x.id = asset)
        WHEN 'contribution' THEN (SELECT user_id FROM career_contributions WHERE id = asset)
        WHEN 'track' THEN (SELECT user_id FROM career_tracks WHERE id = asset)
        WHEN 'tag' THEN (SELECT user_id FROM career_tags WHERE id = asset)
    END
$$;

-- BEFORE INSERT/UPDATE on reference tables with (user_id, asset_type, asset_id).
CREATE FUNCTION career_reference_owner_check() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF career_asset_owner(NEW.asset_type, NEW.asset_id) IS DISTINCT FROM NEW.user_id THEN
        RAISE EXCEPTION 'Referenced career record % % does not belong to this user', NEW.asset_type, NEW.asset_id
            USING ERRCODE = 'foreign_key_violation';
    END IF;
    RETURN NEW;
END $$;

CREATE TRIGGER trg_tag_links_owner BEFORE INSERT OR UPDATE ON career_tag_links
    FOR EACH ROW EXECUTE FUNCTION career_reference_owner_check();
CREATE TRIGGER trg_track_items_owner BEFORE INSERT OR UPDATE ON career_track_items
    FOR EACH ROW EXECUTE FUNCTION career_reference_owner_check();

CREATE FUNCTION career_evidence_link_owner_check() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF career_asset_owner('evidence', NEW.evidence_id) IS DISTINCT FROM NEW.user_id
       OR career_asset_owner(NEW.asset_type, NEW.asset_id) IS DISTINCT FROM NEW.user_id THEN
        RAISE EXCEPTION 'Evidence link refers to a record of another user' USING ERRCODE = 'foreign_key_violation';
    END IF;
    RETURN NEW;
END $$;

CREATE TRIGGER trg_evidence_links_owner BEFORE INSERT OR UPDATE ON career_evidence_links
    FOR EACH ROW EXECUTE FUNCTION career_evidence_link_owner_check();

-- Tables with an optional track_id: the track must be the same user's.
CREATE FUNCTION career_track_ref_check() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.track_id IS NOT NULL AND career_asset_owner('track', NEW.track_id) IS DISTINCT FROM NEW.user_id THEN
        RAISE EXCEPTION 'Track does not belong to this user' USING ERRCODE = 'foreign_key_violation';
    END IF;
    RETURN NEW;
END $$;

CREATE TRIGGER trg_variants_track_owner BEFORE INSERT OR UPDATE OF track_id ON contribution_variants
    FOR EACH ROW EXECUTE FUNCTION career_track_ref_check();

-- Composite ownership keys: a link, membership or variant always has the
-- same user as its tag, track or contribution.
ALTER TABLE career_tracks ADD CONSTRAINT uq_career_tracks_id_user UNIQUE (id, user_id);
ALTER TABLE career_tags ADD CONSTRAINT uq_career_tags_id_user UNIQUE (id, user_id);
ALTER TABLE career_contributions ADD CONSTRAINT uq_career_contributions_id_user UNIQUE (id, user_id);
ALTER TABLE career_track_items ADD CONSTRAINT fk_career_track_items_owner
    FOREIGN KEY (track_id, user_id) REFERENCES career_tracks (id, user_id) ON DELETE CASCADE NOT VALID;
ALTER TABLE career_tag_links ADD CONSTRAINT fk_career_tag_links_owner
    FOREIGN KEY (tag_id, user_id) REFERENCES career_tags (id, user_id) ON DELETE CASCADE NOT VALID;
ALTER TABLE contribution_variants ADD CONSTRAINT fk_contribution_variants_owner
    FOREIGN KEY (contribution_id, user_id) REFERENCES career_contributions (id, user_id) ON DELETE CASCADE NOT VALID;

-- A contribution belongs to its user's own employment/project and stays
-- with it (it is never moved to another record or user).
CREATE FUNCTION career_contribution_integrity() RETURNS trigger LANGUAGE plpgsql AS $$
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

CREATE TRIGGER trg_career_contribution_integrity BEFORE INSERT OR UPDATE ON career_contributions
    FOR EACH ROW EXECUTE FUNCTION career_contribution_integrity();

-- Array written (employment form, resume import, legacy API). Replaces the
-- Phase 1 version: a line edited in place keeps its contribution.
CREATE OR REPLACE FUNCTION career_contributions_from_achievements() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    owner UUID;
    old_lines TEXT[] := '{}';
    new_lines TEXT[];
    n INT;
    old_t TEXT;
    new_t TEXT;
BEGIN
    IF pg_trigger_depth() > 1 THEN
        RETURN NULL; -- written by the reverse sync below
    END IF;
    IF TG_OP = 'UPDATE' THEN
        IF NEW.achievements IS NOT DISTINCT FROM OLD.achievements THEN
            RETURN NULL;
        END IF;
        old_lines := COALESCE(OLD.achievements, '{}');
    END IF;
    new_lines := COALESCE(NEW.achievements, '{}');
    SELECT user_id INTO owner FROM user_profiles WHERE id = NEW.profile_id;
    IF owner IS NULL THEN
        RETURN NULL;
    END IF;

    -- 1. In-place edits: the line at position i was replaced by a line that
    --    did not exist before, and the old line is gone. It is the same work
    --    reworded, so the contribution keeps its id and associations (its
    --    approved variants return to draft via trg_contribution_text_changed).
    n := LEAST(cardinality(old_lines), cardinality(new_lines));
    FOR i IN 1..n LOOP
        old_t := old_lines[i];
        new_t := new_lines[i];
        CONTINUE WHEN old_t IS NULL OR new_t IS NULL OR old_t = new_t;
        CONTINUE WHEN old_t = ANY (new_lines) OR new_t = ANY (old_lines);
        CONTINUE WHEN btrim(new_t) = '' OR char_length(new_t) > 2000;
        CONTINUE WHEN EXISTS (SELECT 1 FROM career_contributions WHERE experience_id = NEW.id AND text = new_t);
        UPDATE career_contributions SET text = new_t, updated_at = NOW()
        WHERE id = (SELECT c.id FROM career_contributions c
                    WHERE c.experience_id = NEW.id AND c.text = old_t AND c.archived_at IS NULL
                    ORDER BY c.created_at LIMIT 1);
    END LOOP;

    -- 2. Lines removed from the array: archive (keeps tags, tracks, variants).
    UPDATE career_contributions c SET archived_at = NOW(), updated_at = NOW()
    WHERE c.experience_id = NEW.id AND c.archived_at IS NULL AND NOT (c.text = ANY (new_lines));

    -- 3. Lines present: keep the array order.
    UPDATE career_contributions c SET display_order = a.ord::int, updated_at = NOW()
    FROM (SELECT DISTINCT ON (t) t, ord FROM unnest(new_lines) WITH ORDINALITY AS u(t, ord) ORDER BY t, ord) a
    WHERE c.experience_id = NEW.id AND c.archived_at IS NULL AND c.text = a.t
      AND c.display_order IS DISTINCT FROM a.ord::int;

    -- 4. Lines added back: restore the most recently archived contribution
    --    with that text, unless an active one already has it.
    UPDATE career_contributions c SET archived_at = NULL, display_order = a.ord::int, updated_at = NOW()
    FROM (SELECT DISTINCT ON (t) t, ord FROM unnest(new_lines) WITH ORDINALITY AS u(t, ord) ORDER BY t, ord) a
    WHERE c.experience_id = NEW.id AND c.text = a.t AND c.archived_at IS NOT NULL
      AND c.id = (SELECT x.id FROM career_contributions x
                  WHERE x.experience_id = NEW.id AND x.text = a.t
                  ORDER BY x.archived_at DESC NULLS LAST LIMIT 1)
      AND NOT EXISTS (SELECT 1 FROM career_contributions y
                      WHERE y.experience_id = NEW.id AND y.text = a.t AND y.archived_at IS NULL);

    -- 5. New lines.
    INSERT INTO career_contributions (user_id, profile_id, experience_id, kind, text, source, display_order)
    SELECT owner, NEW.profile_id, NEW.id, 'achievement', a.t, 'profile', a.ord::int
    FROM (SELECT DISTINCT ON (t) t, ord FROM unnest(new_lines) WITH ORDINALITY AS u(t, ord)
          WHERE btrim(t) <> '' AND char_length(t) <= 2000 ORDER BY t, ord) a
    WHERE NOT EXISTS (SELECT 1 FROM career_contributions c WHERE c.experience_id = NEW.id AND c.text = a.t);
    RETURN NULL;
END $$;

-- Contributions written (Career Library): rebuild the array. Replaces the
-- Phase 1 version: the employment row is locked first, so the rebuild (a
-- new snapshot per statement) sees every concurrently committed change.
CREATE OR REPLACE FUNCTION career_achievements_from_contributions() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    exp UUID;
    lines TEXT[];
BEGIN
    IF pg_trigger_depth() > 1 THEN
        RETURN NULL; -- written by the forward sync above, or by a cascade
    END IF;
    IF TG_OP = 'DELETE' THEN
        exp := OLD.experience_id;
    ELSE
        exp := NEW.experience_id;
    END IF;
    IF exp IS NULL THEN
        RETURN NULL;
    END IF;
    PERFORM 1 FROM work_experiences WHERE id = exp FOR UPDATE;
    SELECT COALESCE(array_agg(c.text ORDER BY c.display_order, c.created_at), '{}') INTO lines
    FROM career_contributions c
    WHERE c.experience_id = exp AND c.archived_at IS NULL;
    UPDATE work_experiences w SET achievements = lines, updated_at = NOW()
    WHERE w.id = exp AND w.achievements IS DISTINCT FROM lines;
    RETURN NULL;
END $$;

-- The original text changed (Career Library edit or in-place form edit):
-- approved wordings must be reviewed again.
CREATE FUNCTION career_contribution_text_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    UPDATE contribution_variants
    SET status = 'draft', approved_at = NULL, updated_at = NOW(),
        review_notes = array_append(review_notes, 'The original contribution changed; review this wording again.')
    WHERE contribution_id = NEW.id AND status = 'approved';
    RETURN NULL;
END $$;

CREATE TRIGGER trg_contribution_text_changed
    AFTER UPDATE OF text ON career_contributions
    FOR EACH ROW WHEN (OLD.text IS DISTINCT FROM NEW.text)
    EXECUTE FUNCTION career_contribution_text_changed();

-- At most one active contribution with the same text per employment or
-- project. Created only when existing data already satisfies it (it does
-- unless rows were written outside the application); otherwise a notice is
-- raised and the API-level duplicate checks remain the safeguard.
DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM career_contributions WHERE archived_at IS NULL
        GROUP BY COALESCE(experience_id, project_id), md5(text) HAVING COUNT(*) > 1
    ) THEN
        CREATE UNIQUE INDEX uq_career_contributions_active_text
            ON career_contributions (COALESCE(experience_id, project_id), md5(text)) WHERE archived_at IS NULL;
    ELSE
        RAISE NOTICE 'Duplicate active contributions found; uq_career_contributions_active_text was not created.';
    END IF;
END $$;

-- ===========================================================================
-- Part B — Resume Blueprints and job-specific selections
-- ===========================================================================

-- Reusable defaults for a kind of resume (e.g. "Backend Engineer Resume").
-- Preferences, not filters: a job's selection can override every one.
CREATE TABLE resume_blueprints (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name VARCHAR(80) NOT NULL,
    description TEXT,
    track_id UUID REFERENCES career_tracks(id) ON DELETE SET NULL,
    -- Sections in output order; a section left out is not rendered.
    section_order TEXT[] NOT NULL DEFAULT ARRAY['summary', 'skills', 'experience', 'projects', 'education', 'certifications'],
    max_experiences SMALLINT NOT NULL DEFAULT 6,
    max_bullets_per_experience SMALLINT NOT NULL DEFAULT 5,
    max_projects SMALLINT NOT NULL DEFAULT 3,
    max_skills SMALLINT NOT NULL DEFAULT 25,
    -- Length target used for warnings and default limits (1-3 pages).
    target_pages SMALLINT NOT NULL DEFAULT 2,
    -- Prefer approved variants whose angle matches (case-insensitive).
    preferred_angle VARCHAR(80),
    use_approved_variants BOOLEAN NOT NULL DEFAULT TRUE,
    -- Let the AI reword selected bullets (approved variants are never reworded).
    ai_tailoring BOOLEAN NOT NULL DEFAULT TRUE,
    is_default BOOLEAN NOT NULL DEFAULT FALSE,
    archived_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT uq_resume_blueprints_id_user UNIQUE (id, user_id),
    CHECK (btrim(name) <> ''),
    CHECK (section_order <@ ARRAY['summary', 'skills', 'experience', 'projects', 'education', 'certifications']::TEXT[]),
    CHECK (max_experiences BETWEEN 1 AND 20),
    CHECK (max_bullets_per_experience BETWEEN 1 AND 15),
    CHECK (max_projects BETWEEN 0 AND 10),
    CHECK (max_skills BETWEEN 0 AND 60),
    CHECK (target_pages BETWEEN 1 AND 3),
    CHECK (NOT (is_default AND archived_at IS NOT NULL))
);

CREATE UNIQUE INDEX uq_resume_blueprints_name ON resume_blueprints (user_id, lower(name));
CREATE UNIQUE INDEX uq_resume_blueprints_default ON resume_blueprints (user_id) WHERE is_default;

CREATE TRIGGER trg_blueprints_track_owner BEFORE INSERT OR UPDATE OF track_id ON resume_blueprints
    FOR EACH ROW EXECUTE FUNCTION career_track_ref_check();

-- Preferred / excluded assets and tags of a blueprint (references only).
CREATE TABLE resume_blueprint_items (
    blueprint_id UUID NOT NULL,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    asset_type VARCHAR(20) NOT NULL,
    asset_id UUID NOT NULL,
    -- prefer | exclude
    preference VARCHAR(10) NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (blueprint_id, asset_type, asset_id),
    FOREIGN KEY (blueprint_id, user_id) REFERENCES resume_blueprints (id, user_id) ON DELETE CASCADE,
    CHECK (asset_type IN ('experience', 'project', 'skill', 'education', 'certification', 'contribution', 'tag')),
    CHECK (preference IN ('prefer', 'exclude'))
);

CREATE INDEX idx_resume_blueprint_items_asset ON resume_blueprint_items (user_id, asset_type, asset_id);

CREATE TRIGGER trg_blueprint_items_owner BEFORE INSERT OR UPDATE ON resume_blueprint_items
    FOR EACH ROW EXECUTE FUNCTION career_reference_owner_check();

-- One reviewable career selection per (user, job). `revision` increases on
-- every save; resume versions record the revision and a snapshot.
ALTER TABLE jobs ADD CONSTRAINT uq_jobs_id_user UNIQUE (id, user_id);

CREATE TABLE job_resume_selections (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    job_id UUID NOT NULL,
    blueprint_id UUID REFERENCES resume_blueprints(id) ON DELETE SET NULL,
    track_id UUID REFERENCES career_tracks(id) ON DELETE SET NULL,
    revision INTEGER NOT NULL DEFAULT 1,
    -- Effective section order and limits for this job (blueprint overrides).
    settings JSONB NOT NULL DEFAULT '{}'::jsonb,
    -- Job description analysis used for matching (reused by generation).
    jd_analysis JSONB,
    -- Requirements with support level and supporting assets.
    requirements JSONB NOT NULL DEFAULT '[]'::jsonb,
    -- Career profile content hash at analysis time (detects later changes).
    profile_hash TEXT,
    analyzed_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT uq_job_resume_selections_id_user UNIQUE (id, user_id),
    CONSTRAINT uq_job_resume_selections_job UNIQUE (user_id, job_id),
    FOREIGN KEY (job_id, user_id) REFERENCES jobs (id, user_id) ON DELETE CASCADE,
    CHECK (revision >= 1)
);

CREATE TRIGGER trg_selections_track_owner BEFORE INSERT OR UPDATE OF track_id ON job_resume_selections
    FOR EACH ROW EXECUTE FUNCTION career_track_ref_check();

CREATE FUNCTION job_selection_blueprint_check() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.blueprint_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM resume_blueprints b WHERE b.id = NEW.blueprint_id AND b.user_id = NEW.user_id) THEN
        RAISE EXCEPTION 'Blueprint does not belong to this user' USING ERRCODE = 'foreign_key_violation';
    END IF;
    RETURN NEW;
END $$;

CREATE TRIGGER trg_selections_blueprint_owner BEFORE INSERT OR UPDATE OF blueprint_id ON job_resume_selections
    FOR EACH ROW EXECUTE FUNCTION job_selection_blueprint_check();

-- Every candidate asset of a selection, included or not, with its
-- explanation. References only: the facts stay in the profile tables.
CREATE TABLE job_resume_selection_items (
    selection_id UUID NOT NULL,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    asset_type VARCHAR(20) NOT NULL,
    asset_id UUID NOT NULL,
    included BOOLEAN NOT NULL,
    -- What the matching engine recommended (kept next to the user's choice).
    recommended BOOLEAN NOT NULL DEFAULT FALSE,
    -- recommended | blueprint | user
    origin VARCHAR(12) NOT NULL DEFAULT 'recommended',
    -- The user changed inclusion, wording or order (kept on re-analysis).
    user_override BOOLEAN NOT NULL DEFAULT FALSE,
    -- Approved wording to use for a contribution (NULL = original text).
    variant_id UUID REFERENCES contribution_variants(id) ON DELETE SET NULL,
    position INTEGER NOT NULL DEFAULT 0,
    -- Relevance points 0-100 (explainable ranking, not a probability).
    score SMALLINT NOT NULL DEFAULT 0,
    reasons JSONB NOT NULL DEFAULT '[]'::jsonb,
    requirement_keys TEXT[] NOT NULL DEFAULT '{}',
    -- e.g. {"include_description": true}
    options JSONB NOT NULL DEFAULT '{}'::jsonb,
    PRIMARY KEY (selection_id, asset_type, asset_id),
    FOREIGN KEY (selection_id, user_id) REFERENCES job_resume_selections (id, user_id) ON DELETE CASCADE,
    CHECK (asset_type IN ('experience', 'contribution', 'project', 'skill', 'education', 'certification')),
    CHECK (origin IN ('recommended', 'blueprint', 'user')),
    CHECK (score BETWEEN 0 AND 100),
    CHECK (variant_id IS NULL OR asset_type = 'contribution')
);

CREATE INDEX idx_job_resume_selection_items_asset ON job_resume_selection_items (user_id, asset_type, asset_id);

CREATE FUNCTION job_selection_item_check() RETURNS trigger LANGUAGE plpgsql AS $$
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

CREATE TRIGGER trg_selection_items_owner BEFORE INSERT OR UPDATE ON job_resume_selection_items
    FOR EACH ROW EXECUTE FUNCTION job_selection_item_check();

-- Resume versions remember the selection they were composed from. The
-- snapshot (resolved selection: ids, order, chosen wording, settings) is
-- written once at generation and never changed, so an approved resume stays
-- reproducible after the profile or the selection changes.
ALTER TABLE resume_versions
    ADD COLUMN selection_id UUID REFERENCES job_resume_selections(id) ON DELETE SET NULL,
    ADD COLUMN selection_revision INTEGER,
    ADD COLUMN blueprint_id UUID REFERENCES resume_blueprints(id) ON DELETE SET NULL,
    ADD COLUMN selection_snapshot JSONB;

-- Link cleanup when an asset is deleted now also covers blueprint and
-- selection references (resume versions keep their snapshot).
CREATE OR REPLACE FUNCTION career_asset_deleted() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM career_tag_links WHERE asset_type = TG_ARGV[0] AND asset_id = OLD.id;
    DELETE FROM career_track_items WHERE asset_type = TG_ARGV[0] AND asset_id = OLD.id;
    DELETE FROM career_evidence_links WHERE asset_type = TG_ARGV[0] AND asset_id = OLD.id;
    DELETE FROM resume_blueprint_items WHERE asset_type = TG_ARGV[0] AND asset_id = OLD.id;
    DELETE FROM job_resume_selection_items WHERE asset_type = TG_ARGV[0] AND asset_id = OLD.id;
    RETURN NULL;
END $$;

CREATE TRIGGER trg_career_links_tag AFTER DELETE ON career_tags FOR EACH ROW EXECUTE FUNCTION career_asset_deleted('tag');
