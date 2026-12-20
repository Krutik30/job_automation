//! Career Intelligence & Dynamic Resume Composition.
//!
//! - [`blueprints`]: reusable Resume Blueprints (defaults, not filters).
//! - [`matching`]: the explainable JD-to-Career matching engine (pure
//!   functions over the user's own Career Library).
//! - [`selection`]: the persisted, user-controlled job-specific selection
//!   (`job_resume_selections` + items) and its resolution into a
//!   [`Composition`].
//! - [`readiness`]: the Resume Readiness indicator of a generated resume
//!   (separate from Job Fit).
//!
//! Resume Studio composes a resume from a [`Composition`] through
//! [`Composition::plan`]: a filtered, ordered view of the Master Career
//! Profile that contains only the selected records and contribution lines.
//! Nothing is copied into new master records; resume versions store the
//! composition as an immutable snapshot.

pub mod blueprints;
pub mod matching;
pub mod readiness;
pub mod selection;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

use crate::resume::{jd::JdProfile, profile::MasterProfile};
pub use matching::Requirement;

/// Resume sections in their default output order.
pub const SECTIONS: &[&str] = &["summary", "skills", "experience", "projects", "education", "certifications"];

/// Effective composition settings of a job's selection (initialised from a
/// blueprint, then overridable per job).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub section_order: Vec<String>,
    pub max_experiences: u8,
    pub max_bullets_per_experience: u8,
    pub max_projects: u8,
    pub max_skills: u8,
    /// Length target (pages) used for limits and the readiness length check.
    pub target_pages: u8,
    /// Prefer approved variants whose angle contains this text.
    pub preferred_angle: Option<String>,
    pub use_approved_variants: bool,
    /// Allow the AI to reword selected bullets (approved variants are never
    /// reworded).
    pub ai_tailoring: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            section_order: SECTIONS.iter().map(|s| s.to_string()).collect(),
            max_experiences: 6,
            max_bullets_per_experience: 5,
            max_projects: 3,
            max_skills: 25,
            target_pages: 2,
            preferred_angle: None,
            use_approved_variants: true,
            ai_tailoring: true,
        }
    }
}

impl Settings {
    /// Reject out-of-range values (same limits as the blueprint table).
    pub fn validate(&self) -> Result<(), String> {
        let mut seen: Vec<&str> = Vec::new();
        for s in &self.section_order {
            if !SECTIONS.contains(&s.as_str()) {
                return Err(format!("Unknown resume section '{s}'"));
            }
            if seen.contains(&s.as_str()) {
                return Err(format!("Section '{s}' is listed twice"));
            }
            seen.push(s);
        }
        if !seen.contains(&"experience") && !seen.contains(&"projects") {
            return Err("A resume needs the experience or the projects section".into());
        }
        let checks = [
            (self.max_experiences, 1, 20, "max_experiences"),
            (self.max_bullets_per_experience, 1, 15, "max_bullets_per_experience"),
            (self.max_projects, 0, 10, "max_projects"),
            (self.max_skills, 0, 60, "max_skills"),
            (self.target_pages, 1, 3, "target_pages"),
        ];
        for (value, min, max, name) in checks {
            if value < min || value > max {
                return Err(format!("{name} must be between {min} and {max}"));
            }
        }
        if self.preferred_angle.as_deref().is_some_and(|a| a.chars().count() > 80) {
            return Err("preferred_angle is longer than 80 characters".into());
        }
        Ok(())
    }

    pub fn has_section(&self, section: &str) -> bool {
        self.section_order.iter().any(|s| s == section)
    }
}

/// One selected contribution line with its chosen wording.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComposedLine {
    pub contribution_id: Uuid,
    /// The original fact at resolution time.
    pub text: String,
    #[serde(default)]
    pub variant_id: Option<Uuid>,
    #[serde(default)]
    pub variant_text: Option<String>,
    #[serde(default)]
    pub variant_angle: Option<String>,
}

/// A selected employment or project with its selected lines, in order.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComposedRecord {
    pub id: Uuid,
    /// Use the record's description sentences as well.
    pub include_description: bool,
    pub lines: Vec<ComposedLine>,
}

/// A resolved job-specific selection: what Resume Studio composes from.
/// Stored verbatim in `resume_versions.selection_snapshot`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Composition {
    pub selection_id: Uuid,
    pub revision: i32,
    pub blueprint_id: Option<Uuid>,
    pub track_id: Option<Uuid>,
    pub settings: Settings,
    pub experiences: Vec<ComposedRecord>,
    pub projects: Vec<ComposedRecord>,
    pub skills: Vec<Uuid>,
    pub education: Vec<Uuid>,
    pub certifications: Vec<Uuid>,
    #[serde(default)]
    pub requirements: Vec<Requirement>,
    #[serde(default)]
    pub jd_analysis: Option<JdProfile>,
    pub resolved_at: DateTime<Utc>,
    #[serde(default)]
    pub notes: Vec<String>,
}

/// Current state of the user's contributions and approved wordings.
#[derive(Debug, Clone, Default)]
pub struct Live {
    /// Active (not archived) contribution id → current text.
    pub contributions: HashMap<Uuid, String>,
    /// Approved variant id → (contribution id, text, angle).
    pub approved_variants: HashMap<Uuid, (Uuid, String, String)>,
    /// (asset_type, asset_id) → linked evidence ids.
    pub evidence_links: HashMap<(String, Uuid), Vec<Uuid>>,
    /// Lower-case skill names marked learning / interested.
    pub learning: HashSet<String>,
}

/// An approved wording to use instead of the original line.
#[derive(Debug, Clone)]
pub struct VariantUse {
    pub record_id: Uuid,
    pub original: String,
    pub text: String,
    pub angle: String,
}

/// What generation works from: the composed (filtered) profile plus the
/// approved wordings to apply.
#[derive(Debug, Clone)]
pub struct Plan {
    pub profile: MasterProfile,
    pub composition: Composition,
    pub variants: Vec<VariantUse>,
    pub notes: Vec<String>,
}

impl Composition {
    /// Composed profile: only the selected records, in the selected order,
    /// with employment achievements / project outcomes replaced by the
    /// selected contribution lines. Facts always come from the current
    /// profile (`master`); lines removed or archived since the selection was
    /// saved are left out with a note, and wordings that are no longer
    /// approved fall back to the original.
    ///
    /// Privacy: the composed profile is what generation sends to the AI, so
    /// it keeps only evidence linked to a selected record or line, never
    /// the whole evidence list. Skills marked learning/interested are left
    /// out (never presented as demonstrated skills). Years of experience are
    /// those of the whole dated history.
    pub fn plan(&self, master: &MasterProfile, live: &Live) -> Plan {
        let mut notes = self.notes.clone();
        let mut variants = Vec::new();
        let mut lines_for = |record: &ComposedRecord, label: &str, notes: &mut Vec<String>| -> Vec<String> {
            let mut out = Vec::new();
            for line in &record.lines {
                let Some(current) = live.contributions.get(&line.contribution_id) else {
                    notes.push(format!("A selected line of {label} was removed or archived since the selection was saved; it was left out."));
                    continue;
                };
                if current != &line.text {
                    notes.push(format!("A selected line of {label} was reworded since the selection was saved; the current wording was used."));
                }
                if let Some(vid) = line.variant_id {
                    match live.approved_variants.get(&vid) {
                        Some((cid, text, angle)) if *cid == line.contribution_id => variants.push(VariantUse {
                            record_id: record.id,
                            original: current.clone(),
                            text: text.clone(),
                            angle: angle.clone(),
                        }),
                        _ => notes.push(format!(
                            "A chosen wording for {label} is no longer approved; the original contribution was used."
                        )),
                    }
                }
                if !out.contains(current) {
                    out.push(current.clone());
                }
            }
            out
        };

        let mut experiences = Vec::new();
        for record in &self.experiences {
            let Some(e) = master.experience(record.id) else {
                notes.push("An employment in this selection no longer exists in your profile.".into());
                continue;
            };
            let label = format!("{} @ {}", e.job_title, e.company_name);
            let mut e = e.clone();
            e.achievements = lines_for(record, &label, &mut notes);
            if !record.include_description {
                e.description = None;
            }
            experiences.push(e);
        }
        let mut projects = Vec::new();
        for record in &self.projects {
            let Some(p) = master.project(record.id) else {
                notes.push("A project in this selection no longer exists in your profile.".into());
                continue;
            };
            let label = format!("project {}", p.name);
            let mut p = p.clone();
            let lines = lines_for(record, &label, &mut notes);
            if !lines.is_empty() {
                p.outcomes = Some(lines.join("\n"));
                if !record.include_description {
                    p.description = None;
                }
            } else if !record.include_description {
                p.description = None;
                p.outcomes = None;
            }
            projects.push(p);
        }
        let pick = |ids: &[Uuid]| ids.to_vec();
        let mut skills = Vec::new();
        for id in pick(&self.skills) {
            let Some(s) = master.skills.iter().find(|s| s.id == id) else { continue };
            if live.learning.contains(&s.name.trim().to_lowercase()) {
                notes.push(format!(
                    "\"{}\" is marked learning or interested in a search profile, so it was left out of the skills section.",
                    s.name
                ));
                continue;
            }
            skills.push(s.clone());
        }
        let education = pick(&self.education)
            .into_iter()
            .filter_map(|id| master.education.iter().find(|s| s.id == id).cloned())
            .collect();
        let certifications = pick(&self.certifications)
            .into_iter()
            .filter_map(|id| master.certifications.iter().find(|s| s.id == id).cloned())
            .collect();
        // Evidence linked to anything selected (records, lines, skills…).
        let mut selected: Vec<(&str, Uuid)> = Vec::new();
        selected.extend(experiences.iter().map(|e| ("experience", e.id)));
        selected.extend(projects.iter().map(|p| ("project", p.id)));
        selected.extend(self.experiences.iter().chain(self.projects.iter()).flat_map(|r| r.lines.iter().map(|l| ("contribution", l.contribution_id))));
        selected.extend(self.skills.iter().map(|id| ("skill", *id)));
        selected.extend(self.education.iter().map(|id| ("education", *id)));
        selected.extend(self.certifications.iter().map(|id| ("certification", *id)));
        let linked: HashSet<Uuid> = selected
            .iter()
            .filter_map(|(t, id)| live.evidence_links.get(&(t.to_string(), *id)))
            .flatten()
            .copied()
            .collect();
        let evidence = master.evidence.iter().filter(|e| linked.contains(&e.id)).cloned().collect();
        notes.dedup();
        Plan {
            profile: MasterProfile {
                profile: master.profile.clone(),
                experiences,
                projects,
                skills,
                education,
                certifications,
                // Not rendered; available to the validator and the AI as
                // support for the selected statements only.
                evidence,
                total_years_override: master.total_years(),
            },
            composition: self.clone(),
            variants,
            notes,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resume::profile::fixtures::{sample_profile, uuid};

    fn composition() -> Composition {
        Composition {
            selection_id: Uuid::nil(),
            revision: 1,
            blueprint_id: None,
            track_id: None,
            settings: Settings::default(),
            experiences: vec![ComposedRecord {
                id: uuid(10),
                include_description: false,
                lines: vec![ComposedLine {
                    contribution_id: uuid(100),
                    text: "Migrated batch jobs from cron to Kafka consumers".into(),
                    variant_id: Some(uuid(200)),
                    variant_text: None,
                    variant_angle: None,
                }],
            }],
            projects: vec![],
            skills: vec![uuid(30)],
            education: vec![],
            certifications: vec![],
            requirements: vec![],
            jd_analysis: None,
            resolved_at: Utc::now(),
            notes: vec![],
        }
    }

    #[test]
    fn plan_keeps_only_selected_records_and_lines() {
        let master = sample_profile();
        let mut live = Live::default();
        live.contributions.insert(uuid(100), "Migrated batch jobs from cron to Kafka consumers".into());
        live.approved_variants.insert(uuid(200), (uuid(100), "Moved scheduled batch jobs onto Kafka consumers".into(), "Data".into()));
        let plan = composition().plan(&master, &live);
        assert_eq!(plan.profile.experiences.len(), 1);
        assert_eq!(plan.profile.experiences[0].achievements, vec!["Migrated batch jobs from cron to Kafka consumers".to_string()]);
        assert!(plan.profile.experiences[0].description.is_none());
        assert!(plan.profile.projects.is_empty());
        assert_eq!(plan.profile.skills.len(), 1);
        assert!(plan.profile.education.is_empty());
        assert_eq!(plan.variants.len(), 1);
        assert!(plan.notes.is_empty(), "{:?}", plan.notes);
    }

    #[test]
    fn plan_drops_removed_lines_and_unapproved_wordings() {
        let master = sample_profile();
        let plan = composition().plan(&master, &Live::default());
        assert!(plan.profile.experiences[0].achievements.is_empty());
        assert!(plan.variants.is_empty());
        assert!(!plan.notes.is_empty());
    }

    #[test]
    fn plan_limits_evidence_skips_learning_skills_and_keeps_total_years() {
        let mut master = sample_profile();
        let ev = |n: u128, title: &str| crate::resume::profile::EvidenceRecord {
            id: uuid(n), title: title.into(), evidence_type: "note".into(), description: None, source_url: None,
        };
        master.evidence = vec![ev(60, "Linked to the selected role"), ev(61, "Private, unrelated note")];
        let full_years = master.total_years();
        let mut live = Live::default();
        live.contributions.insert(uuid(100), "Migrated batch jobs from cron to Kafka consumers".into());
        live.evidence_links.insert(("experience".into(), uuid(10)), vec![uuid(60)]);
        live.learning.insert("kafka".into());
        let mut c = composition();
        c.skills = vec![uuid(30), uuid(32)]; // Rust, Kafka (learning)
        let plan = c.plan(&master, &live);
        let ids: Vec<Uuid> = plan.profile.evidence.iter().map(|e| e.id).collect();
        assert_eq!(ids, vec![uuid(60)], "only evidence linked to a selected record reaches the AI");
        assert_eq!(plan.profile.skills.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), vec!["Rust"]);
        assert!(plan.notes.iter().any(|n| n.contains("Kafka")));
        // Only the current role is selected, but the years are the whole history.
        assert_eq!(plan.profile.total_years(), full_years);
    }

    #[test]
    fn settings_validation() {
        assert!(Settings::default().validate().is_ok());
        let mut s = Settings { section_order: vec!["skills".into(), "skills".into()], ..Default::default() };
        assert!(s.validate().is_err());
        s.section_order = vec!["summary".into()];
        assert!(s.validate().is_err(), "experience or projects required");
        s.section_order = vec!["experience".into()];
        s.max_projects = 11;
        assert!(s.validate().is_err());
    }
}
