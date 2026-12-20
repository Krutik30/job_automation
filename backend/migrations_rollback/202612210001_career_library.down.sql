-- Manual rollback of 202612210001_career_library.sql. Run only after a
-- backup and together with the previous backend build. The profile tables
-- keep their data: `work_experiences.achievements` already holds every
-- non-archived contribution. Tracks, tags, evidence links, variants and
-- archived contributions are dropped.

DROP TRIGGER IF EXISTS trg_achievements_from_contributions ON career_contributions;
DROP TRIGGER IF EXISTS trg_contributions_from_achievements ON work_experiences;
DROP TRIGGER IF EXISTS trg_career_links_experience ON work_experiences;
DROP TRIGGER IF EXISTS trg_career_links_project ON projects;
DROP TRIGGER IF EXISTS trg_career_links_skill ON skills;
DROP TRIGGER IF EXISTS trg_career_links_education ON education;
DROP TRIGGER IF EXISTS trg_career_links_certification ON certifications;
DROP TRIGGER IF EXISTS trg_career_links_evidence ON career_evidence;
DROP TABLE IF EXISTS contribution_variants;
DROP TABLE IF EXISTS career_evidence_links;
DROP TABLE IF EXISTS career_tag_links;
DROP TABLE IF EXISTS career_tags;
DROP TABLE IF EXISTS career_track_items;
DROP TABLE IF EXISTS career_tracks;
DROP TABLE IF EXISTS career_contributions;
DROP FUNCTION IF EXISTS career_achievements_from_contributions();
DROP FUNCTION IF EXISTS career_contributions_from_achievements();
DROP FUNCTION IF EXISTS career_asset_deleted();

DELETE FROM _sqlx_migrations WHERE version = 202612210001;
