//! Career master profile: read-only view over the existing profile tables
//! (`user_profiles`, `work_experiences`, `projects`, `skills`, `education`,
//! `certifications`, `career_evidence`). Nothing is copied into new tables.

use chrono::{Datelike, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool};
use std::collections::HashMap;
use uuid::Uuid;

use super::split_sentences;
use crate::jobs::sources::fnv1a64;

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct ProfileRecord {
    pub id: Uuid,
    pub full_name: String,
    pub email: Option<String>,
    pub headline: Option<String>,
    pub professional_summary: Option<String>,
    pub phone: Option<String>,
    pub location: Option<String>,
    pub linkedin_url: Option<String>,
    pub github_url: Option<String>,
    pub portfolio_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct ExperienceRecord {
    pub id: Uuid,
    pub company_name: String,
    pub job_title: String,
    pub employment_type: Option<String>,
    pub location: Option<String>,
    pub start_date: Option<NaiveDate>,
    pub end_date: Option<NaiveDate>,
    pub is_current: bool,
    pub description: Option<String>,
    pub achievements: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct ProjectRecord {
    pub id: Uuid,
    pub name: String,
    pub role: Option<String>,
    pub description: Option<String>,
    pub technologies: Vec<String>,
    pub project_url: Option<String>,
    pub repository_url: Option<String>,
    pub start_date: Option<NaiveDate>,
    pub end_date: Option<NaiveDate>,
    pub outcomes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct SkillRecord {
    pub id: Uuid,
    pub name: String,
    pub category: Option<String>,
    pub proficiency: Option<String>,
    pub years: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct EducationRecord {
    pub id: Uuid,
    pub institution: String,
    pub degree: Option<String>,
    pub field_of_study: Option<String>,
    pub location: Option<String>,
    pub start_date: Option<NaiveDate>,
    pub end_date: Option<NaiveDate>,
    pub grade: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct CertificationRecord {
    pub id: Uuid,
    pub name: String,
    pub issuing_organization: Option<String>,
    pub issue_date: Option<NaiveDate>,
    pub expiry_date: Option<NaiveDate>,
    pub credential_id: Option<String>,
    pub credential_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct EvidenceRecord {
    pub id: Uuid,
    pub title: String,
    pub evidence_type: String,
    pub description: Option<String>,
    pub source_url: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MasterProfile {
    pub profile: Option<ProfileRecord>,
    pub experiences: Vec<ExperienceRecord>,
    pub projects: Vec<ProjectRecord>,
    pub skills: Vec<SkillRecord>,
    pub education: Vec<EducationRecord>,
    pub certifications: Vec<CertificationRecord>,
    pub evidence: Vec<EvidenceRecord>,
    /// Years of experience of the whole dated work history, set on a
    /// composed (job-specific) profile so that leaving older roles out of a
    /// resume does not reduce the years the user can truthfully state.
    /// Never serialized: snapshots and the profile hash are unchanged.
    #[serde(skip)]
    pub total_years_override: Option<f32>,
}

/// One user's master profile (never another user's: Milestone 5.1).
pub async fn load(pool: &PgPool, user_id: Uuid) -> Result<MasterProfile, sqlx::Error> {
    let profile = sqlx::query_as::<_, ProfileRecord>(
        "SELECT id, full_name, email, headline, professional_summary, phone, location,
                linkedin_url, github_url, portfolio_url
         FROM user_profiles WHERE user_id = $1",
    )
    .bind(user_id)
    .fetch_optional(pool)
    .await?;
    let Some(profile) = profile else {
        return Ok(MasterProfile::default());
    };
    let pid = profile.id;

    let experiences = sqlx::query_as::<_, ExperienceRecord>(
        "SELECT id, company_name, job_title, employment_type, location, start_date, end_date,
                is_current, description, achievements
         FROM work_experiences WHERE profile_id = $1
         ORDER BY is_current DESC, start_date DESC NULLS LAST, display_order",
    )
    .bind(pid)
    .fetch_all(pool)
    .await?;
    let projects = sqlx::query_as::<_, ProjectRecord>(
        "SELECT id, name, role, description, technologies, project_url, repository_url,
                start_date, end_date, outcomes
         FROM projects WHERE profile_id = $1 ORDER BY display_order, start_date DESC NULLS LAST",
    )
    .bind(pid)
    .fetch_all(pool)
    .await?;
    let skills = sqlx::query_as::<_, SkillRecord>(
        "SELECT id, name, category, proficiency, years_experience::float8 AS years
         FROM skills WHERE profile_id = $1 ORDER BY display_order, name",
    )
    .bind(pid)
    .fetch_all(pool)
    .await?;
    let education = sqlx::query_as::<_, EducationRecord>(
        "SELECT id, institution, degree, field_of_study, location, start_date, end_date, grade, description
         FROM education WHERE profile_id = $1 ORDER BY end_date DESC NULLS FIRST, start_date DESC NULLS LAST",
    )
    .bind(pid)
    .fetch_all(pool)
    .await?;
    let certifications = sqlx::query_as::<_, CertificationRecord>(
        "SELECT id, name, issuing_organization, issue_date, expiry_date, credential_id, credential_url
         FROM certifications WHERE profile_id = $1 ORDER BY issue_date DESC NULLS LAST",
    )
    .bind(pid)
    .fetch_all(pool)
    .await?;
    let evidence = sqlx::query_as::<_, EvidenceRecord>(
        "SELECT id, title, evidence_type, description, source_url
         FROM career_evidence WHERE profile_id = $1 ORDER BY created_at DESC",
    )
    .bind(pid)
    .fetch_all(pool)
    .await?;

    Ok(MasterProfile {
        profile: Some(profile),
        experiences,
        projects,
        skills,
        education,
        certifications,
        evidence,
        total_years_override: None,
    })
}

fn year(d: Option<NaiveDate>) -> String {
    d.map(|d| d.year().to_string()).unwrap_or_default()
}

/// A saved record flattened for evidence checks.
#[derive(Debug, Clone)]
pub struct IndexedRecord {
    pub kind: &'static str,
    pub id: String,
    pub label: String,
    pub text: String,
    pub lower: String,
    /// Individual statements (description sentences, achievements, outcomes).
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct RecordIndex {
    records: HashMap<String, IndexedRecord>,
    order: Vec<String>,
}

impl RecordIndex {
    fn push(&mut self, kind: &'static str, id: Uuid, label: String, text: String, lines: Vec<String>) {
        let id = id.to_string();
        let lower = text.to_lowercase();
        self.order.push(id.clone());
        self.records.insert(id.clone(), IndexedRecord { kind, id, label, text, lower, lines });
    }

    pub fn get(&self, id: &str) -> Option<&IndexedRecord> {
        self.records.get(id.trim())
    }

    pub fn iter(&self) -> impl Iterator<Item = &IndexedRecord> {
        self.order.iter().filter_map(|id| self.records.get(id))
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }
}

impl MasterProfile {
    /// No skills, experience or projects to build a resume from.
    pub fn is_empty(&self) -> bool {
        self.profile.is_none()
            || (self.experiences.is_empty() && self.projects.is_empty() && self.skills.is_empty())
    }

    /// Skill names plus project technologies, de-duplicated.
    pub fn skill_names(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        let all = self
            .skills
            .iter()
            .map(|s| s.name.clone())
            .chain(self.projects.iter().flat_map(|p| p.technologies.iter().cloned()));
        for name in all {
            let name = name.trim().to_string();
            if !name.is_empty() && !names.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
                names.push(name);
            }
        }
        names
    }

    /// Years of dated work experience (overlaps merged), rounded to 0.5.
    pub fn total_years(&self) -> Option<f32> {
        if self.total_years_override.is_some() {
            return self.total_years_override;
        }
        let today = Utc::now().date_naive();
        let mut ranges: Vec<(NaiveDate, NaiveDate)> = self
            .experiences
            .iter()
            .filter_map(|e| {
                let start = e.start_date?;
                let end = if e.is_current { today } else { e.end_date? };
                (end >= start).then_some((start, end))
            })
            .collect();
        if ranges.is_empty() {
            return None;
        }
        ranges.sort();
        let mut total = 0i64;
        let (mut cs, mut ce) = ranges[0];
        for &(s, e) in &ranges[1..] {
            if s <= ce {
                ce = ce.max(e);
            } else {
                total += (ce - cs).num_days();
                cs = s;
                ce = e;
            }
        }
        total += (ce - cs).num_days();
        Some(((total as f32 / 365.25) * 2.0).round() / 2.0)
    }

    pub fn latest_title(&self) -> Option<&str> {
        self.experiences.first().map(|e| e.job_title.as_str())
    }

    /// Stable hash of the profile content (career profile version reference).
    pub fn content_hash(&self) -> String {
        fnv1a64(&[&serde_json::to_string(self).unwrap_or_default()])
    }

    pub fn experience(&self, id: Uuid) -> Option<&ExperienceRecord> {
        self.experiences.iter().find(|e| e.id == id)
    }

    pub fn project(&self, id: Uuid) -> Option<&ProjectRecord> {
        self.projects.iter().find(|p| p.id == id)
    }

    /// Statements of an experience: description sentences + achievements.
    pub fn experience_lines(e: &ExperienceRecord) -> Vec<String> {
        let mut lines = split_sentences(e.description.as_deref().unwrap_or(""));
        for a in &e.achievements {
            lines.extend(split_sentences(a));
        }
        lines
    }

    pub fn project_lines(p: &ProjectRecord) -> Vec<String> {
        let mut lines = split_sentences(p.description.as_deref().unwrap_or(""));
        lines.extend(split_sentences(p.outcomes.as_deref().unwrap_or("")));
        lines
    }

    /// Index every record by id with its full text (dates included so that
    /// years in claims can be checked).
    pub fn index(&self) -> RecordIndex {
        let mut idx = RecordIndex::default();
        if let Some(p) = &self.profile {
            let text = format!(
                "{}\n{}\n{}\n{}",
                p.full_name,
                p.headline.clone().unwrap_or_default(),
                p.professional_summary.clone().unwrap_or_default(),
                p.location.clone().unwrap_or_default()
            );
            let mut lines = split_sentences(p.headline.as_deref().unwrap_or(""));
            lines.extend(split_sentences(p.professional_summary.as_deref().unwrap_or("")));
            idx.push("profile", p.id, "Profile headline / summary".into(), text, lines);
        }
        for e in &self.experiences {
            let lines = Self::experience_lines(e);
            let text = format!(
                "{} at {} {} {} {}-{}\n{}",
                e.job_title,
                e.company_name,
                e.employment_type.clone().unwrap_or_default(),
                e.location.clone().unwrap_or_default(),
                year(e.start_date),
                if e.is_current { "present".to_string() } else { year(e.end_date) },
                lines.join("\n")
            );
            idx.push("experience", e.id, format!("{} @ {}", e.job_title, e.company_name), text, lines);
        }
        for p in &self.projects {
            let lines = Self::project_lines(p);
            let text = format!(
                "{} {} {}-{}\nTechnologies: {}\n{}",
                p.name,
                p.role.clone().unwrap_or_default(),
                year(p.start_date),
                year(p.end_date),
                p.technologies.join(", "),
                lines.join("\n")
            );
            idx.push("project", p.id, format!("Project: {}", p.name), text, lines);
        }
        for s in &self.skills {
            let years = s.years.map(|y| format!("{y} years")).unwrap_or_default();
            let text = format!(
                "{} {} {} {}",
                s.name,
                s.category.clone().unwrap_or_default(),
                s.proficiency.clone().unwrap_or_default(),
                years
            );
            idx.push("skill", s.id, format!("Skill: {}", s.name), text, vec![]);
        }
        for ed in &self.education {
            let label = match (&ed.degree, &ed.field_of_study) {
                (Some(d), Some(f)) => format!("{d} in {f}, {}", ed.institution),
                (Some(d), None) => format!("{d}, {}", ed.institution),
                _ => ed.institution.clone(),
            };
            let text = format!(
                "{label} {} {}-{} {}\n{}",
                ed.grade.clone().unwrap_or_default(),
                year(ed.start_date),
                year(ed.end_date),
                ed.location.clone().unwrap_or_default(),
                ed.description.clone().unwrap_or_default()
            );
            let lines = split_sentences(ed.description.as_deref().unwrap_or(""));
            idx.push("education", ed.id, label, text, lines);
        }
        for c in &self.certifications {
            let text = format!(
                "{} {} {}",
                c.name,
                c.issuing_organization.clone().unwrap_or_default(),
                year(c.issue_date)
            );
            idx.push("certification", c.id, format!("Certification: {}", c.name), text, vec![]);
        }
        for ev in &self.evidence {
            let text = format!("{}\n{}", ev.title, ev.description.clone().unwrap_or_default());
            let mut lines = vec![ev.title.clone()];
            lines.extend(split_sentences(ev.description.as_deref().unwrap_or("")));
            idx.push("evidence", ev.id, format!("Evidence: {}", ev.title), text, lines);
        }
        idx
    }
}

#[cfg(test)]
pub mod fixtures {
    //! Sample profile shared by resume unit tests.
    use super::*;

    pub fn uuid(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }

    pub fn sample_profile() -> MasterProfile {
        MasterProfile {
            profile: Some(ProfileRecord {
                id: uuid(1),
                full_name: "Asha Rao".into(),
                email: Some("asha@example.com".into()),
                headline: Some("Backend Engineer".into()),
                professional_summary: Some(
                    "Backend engineer building payment services in Rust and PostgreSQL.".into(),
                ),
                phone: None,
                location: Some("Pune, India".into()),
                linkedin_url: Some("https://linkedin.com/in/asha".into()),
                github_url: None,
                portfolio_url: None,
            }),
            experiences: vec![
                ExperienceRecord {
                    id: uuid(10),
                    company_name: "PayCo".into(),
                    job_title: "Senior Software Engineer".into(),
                    employment_type: Some("Full-time".into()),
                    location: Some("Pune".into()),
                    start_date: NaiveDate::from_ymd_opt(2021, 4, 1),
                    end_date: None,
                    is_current: true,
                    description: Some("Build payment APIs in Rust and PostgreSQL.".into()),
                    achievements: vec![
                        "Reduced p99 latency of the ledger service by 40%".into(),
                        "Migrated batch jobs from cron to Kafka consumers".into(),
                    ],
                },
                ExperienceRecord {
                    id: uuid(11),
                    company_name: "WebWorks".into(),
                    job_title: "Software Engineer".into(),
                    employment_type: None,
                    location: None,
                    start_date: NaiveDate::from_ymd_opt(2018, 6, 1),
                    end_date: NaiveDate::from_ymd_opt(2021, 3, 31),
                    is_current: false,
                    description: Some("Developed internal tools with Python and Django.".into()),
                    achievements: vec![],
                },
            ],
            projects: vec![ProjectRecord {
                id: uuid(20),
                name: "Ledger CLI".into(),
                role: Some("Author".into()),
                description: Some("Open-source CLI for double-entry bookkeeping.".into()),
                technologies: vec!["Rust".into(), "SQLite".into()],
                project_url: None,
                repository_url: Some("https://github.com/asha/ledger".into()),
                start_date: None,
                end_date: None,
                outcomes: Some("Used by 200 developers.".into()),
            }],
            skills: vec![
                SkillRecord { id: uuid(30), name: "Rust".into(), category: Some("Languages".into()), proficiency: Some("advanced".into()), years: Some(4.0) },
                SkillRecord { id: uuid(31), name: "PostgreSQL".into(), category: Some("Databases".into()), proficiency: None, years: None },
                SkillRecord { id: uuid(32), name: "Kafka".into(), category: None, proficiency: None, years: None },
                SkillRecord { id: uuid(33), name: "Docker".into(), category: Some("Tools".into()), proficiency: None, years: None },
            ],
            education: vec![EducationRecord {
                id: uuid(40),
                institution: "Pune University".into(),
                degree: Some("B.E.".into()),
                field_of_study: Some("Computer Engineering".into()),
                location: None,
                start_date: NaiveDate::from_ymd_opt(2014, 6, 1),
                end_date: NaiveDate::from_ymd_opt(2018, 5, 31),
                grade: None,
                description: None,
            }],
            certifications: vec![CertificationRecord {
                id: uuid(50),
                name: "AWS Certified Developer".into(),
                issuing_organization: Some("Amazon".into()),
                issue_date: NaiveDate::from_ymd_opt(2022, 1, 1),
                expiry_date: None,
                credential_id: None,
                credential_url: None,
            }],
            evidence: vec![],
            total_years_override: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::*;

    #[test]
    fn indexes_records_with_text_and_lines() {
        let p = sample_profile();
        let idx = p.index();
        assert_eq!(idx.len(), 1 + 2 + 1 + 4 + 1 + 1);
        let exp = idx.get(&uuid(10).to_string()).unwrap();
        assert_eq!(exp.kind, "experience");
        assert_eq!(exp.lines.len(), 3);
        assert!(exp.lower.contains("2021-present"));
        assert!(idx.get("not-an-id").is_none());
        assert!(p.skill_names().contains(&"SQLite".to_string()));
        assert!(p.total_years().unwrap() >= 7.5);
        assert_eq!(p.content_hash(), sample_profile().content_hash());
    }
}
