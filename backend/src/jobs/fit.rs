//! Candidate fit analysis: compares a JD analysis against the saved profile
//! and career evidence. Every match cites the career records it relies on.

use chrono::{NaiveDate, Utc};
use serde::Serialize;
use sqlx::{FromRow, PgPool};
use std::collections::HashSet;
use uuid::Uuid;

use super::{
    Job,
    analysis::{
        EvidenceRef, FitAnalysis, JdAnalysis, RelevantItem, SkillGap, SkillMatch,
        capitalize, detect_seniority, label_for_score, label_text, seniority_rank,
    },
    skills,
    text::truncate,
};

// ---------------------------------------------------------------------------
// Candidate data
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct ProfileLite {
    pub id: Uuid,
    pub full_name: String,
    pub headline: Option<String>,
    pub professional_summary: Option<String>,
    pub location: Option<String>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct SkillRow {
    pub id: Uuid,
    pub name: String,
    pub category: Option<String>,
    pub proficiency: Option<String>,
    pub years: Option<f64>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct ExperienceRow {
    pub id: Uuid,
    pub company_name: String,
    pub job_title: String,
    pub start_date: Option<NaiveDate>,
    pub end_date: Option<NaiveDate>,
    pub is_current: bool,
    pub description: Option<String>,
    pub achievements: Vec<String>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct ProjectRow {
    pub id: Uuid,
    pub name: String,
    pub role: Option<String>,
    pub description: Option<String>,
    pub technologies: Vec<String>,
    pub outcomes: Option<String>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct EducationRow {
    pub id: Uuid,
    pub institution: String,
    pub degree: Option<String>,
    pub field_of_study: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct CertificationRow {
    pub id: Uuid,
    pub name: String,
    pub issuing_organization: Option<String>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct EvidenceRow {
    pub id: Uuid,
    pub title: String,
    pub evidence_type: String,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct CandidateData {
    pub profile: Option<ProfileLite>,
    pub skills: Vec<SkillRow>,
    pub experiences: Vec<ExperienceRow>,
    pub projects: Vec<ProjectRow>,
    pub education: Vec<EducationRow>,
    pub certifications: Vec<CertificationRow>,
    pub evidence: Vec<EvidenceRow>,
}

impl CandidateData {
    pub fn is_empty(&self) -> bool {
        self.skills.is_empty() && self.experiences.is_empty() && self.projects.is_empty()
    }

    /// Skill names and project technologies, used to extend JD skill detection.
    pub fn skill_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.skills.iter().map(|s| s.name.clone()).collect();
        for project in &self.projects {
            names.extend(project.technologies.iter().cloned());
        }
        names.sort_by_key(|n| n.to_lowercase());
        names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        names
    }

    /// All record ids that may be cited as evidence.
    pub fn evidence_ids(&self) -> HashSet<String> {
        let mut ids = HashSet::new();
        ids.extend(self.skills.iter().map(|r| r.id.to_string()));
        ids.extend(self.experiences.iter().map(|r| r.id.to_string()));
        ids.extend(self.projects.iter().map(|r| r.id.to_string()));
        ids.extend(self.education.iter().map(|r| r.id.to_string()));
        ids.extend(self.certifications.iter().map(|r| r.id.to_string()));
        ids.extend(self.evidence.iter().map(|r| r.id.to_string()));
        if let Some(p) = &self.profile {
            ids.insert(p.id.to_string());
        }
        ids
    }

    pub fn total_years(&self) -> Option<f32> {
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

        let mut total_days = 0i64;
        let (mut cur_start, mut cur_end) = ranges[0];
        for &(start, end) in &ranges[1..] {
            if start <= cur_end {
                cur_end = cur_end.max(end);
            } else {
                total_days += (cur_end - cur_start).num_days();
                cur_start = start;
                cur_end = end;
            }
        }
        total_days += (cur_end - cur_start).num_days();

        let years = total_days as f32 / 365.25;
        Some((years * 2.0).round() / 2.0)
    }

    pub fn latest_title(&self) -> Option<&str> {
        self.experiences
            .iter()
            .max_by_key(|e| (e.is_current, e.end_date.or(e.start_date)))
            .map(|e| e.job_title.as_str())
    }
}

pub async fn load_candidate(pool: &PgPool) -> Result<CandidateData, sqlx::Error> {
    let profile = sqlx::query_as::<_, ProfileLite>(
        "SELECT id, full_name, headline, professional_summary, location
         FROM user_profiles ORDER BY created_at LIMIT 1",
    )
    .fetch_optional(pool)
    .await?;

    let Some(profile) = profile else {
        return Ok(CandidateData::default());
    };
    let pid = profile.id;

    let skills = sqlx::query_as::<_, SkillRow>(
        "SELECT id, name, category, proficiency, years_experience::float8 AS years
         FROM skills WHERE profile_id = $1 ORDER BY display_order, name",
    )
    .bind(pid)
    .fetch_all(pool)
    .await?;

    let experiences = sqlx::query_as::<_, ExperienceRow>(
        "SELECT id, company_name, job_title, start_date, end_date, is_current, description, achievements
         FROM work_experiences WHERE profile_id = $1
         ORDER BY is_current DESC, start_date DESC NULLS LAST",
    )
    .bind(pid)
    .fetch_all(pool)
    .await?;

    let projects = sqlx::query_as::<_, ProjectRow>(
        "SELECT id, name, role, description, technologies, outcomes
         FROM projects WHERE profile_id = $1 ORDER BY display_order, name",
    )
    .bind(pid)
    .fetch_all(pool)
    .await?;

    let education = sqlx::query_as::<_, EducationRow>(
        "SELECT id, institution, degree, field_of_study, description
         FROM education WHERE profile_id = $1 ORDER BY start_date DESC NULLS LAST",
    )
    .bind(pid)
    .fetch_all(pool)
    .await?;

    let certifications = sqlx::query_as::<_, CertificationRow>(
        "SELECT id, name, issuing_organization
         FROM certifications WHERE profile_id = $1 ORDER BY issue_date DESC NULLS LAST",
    )
    .bind(pid)
    .fetch_all(pool)
    .await?;

    let evidence = sqlx::query_as::<_, EvidenceRow>(
        "SELECT id, title, evidence_type, description
         FROM career_evidence WHERE profile_id = $1 ORDER BY created_at DESC",
    )
    .bind(pid)
    .fetch_all(pool)
    .await?;

    Ok(CandidateData {
        profile: Some(profile),
        skills,
        experiences,
        projects,
        education,
        certifications,
        evidence,
    })
}

// ---------------------------------------------------------------------------
// Indexed candidate records
// ---------------------------------------------------------------------------

struct Item {
    kind: &'static str,
    id: Option<String>,
    label: String,
    text: String,
    lower: String,
    tech: Vec<String>,
}

fn index_candidate(c: &CandidateData) -> Vec<Item> {
    let mut items = Vec::new();
    let mut push = |kind: &'static str, id: Option<String>, label: String, text: String, tech: Vec<String>| {
        let lower = text.to_lowercase();
        items.push(Item { kind, id, label, text, lower, tech });
    };

    for e in &c.experiences {
        let text = format!(
            "{}\n{}\n{}",
            e.job_title,
            e.description.clone().unwrap_or_default(),
            e.achievements.join("\n")
        );
        push("experience", Some(e.id.to_string()), format!("{} @ {}", e.job_title, e.company_name), text, vec![]);
    }
    for p in &c.projects {
        let text = format!(
            "{}\n{}\n{}\n{}\n{}",
            p.name,
            p.role.clone().unwrap_or_default(),
            p.description.clone().unwrap_or_default(),
            p.technologies.join(", "),
            p.outcomes.clone().unwrap_or_default()
        );
        let tech = p.technologies.iter().map(|t| t.to_lowercase()).collect();
        push("project", Some(p.id.to_string()), format!("Project: {}", p.name), text, tech);
    }
    for cert in &c.certifications {
        let text = format!("{} {}", cert.name, cert.issuing_organization.clone().unwrap_or_default());
        push("certification", Some(cert.id.to_string()), format!("Certification: {}", cert.name), text, vec![]);
    }
    for ed in &c.education {
        let label = match (&ed.degree, &ed.field_of_study) {
            (Some(d), Some(f)) => format!("{d} in {f}, {}", ed.institution),
            (Some(d), None) => format!("{d}, {}", ed.institution),
            _ => ed.institution.clone(),
        };
        let text = format!(
            "{} {} {} {}",
            ed.institution,
            ed.degree.clone().unwrap_or_default(),
            ed.field_of_study.clone().unwrap_or_default(),
            ed.description.clone().unwrap_or_default()
        );
        push("education", Some(ed.id.to_string()), label, text, vec![]);
    }
    for ev in &c.evidence {
        let text = format!("{}\n{}", ev.title, ev.description.clone().unwrap_or_default());
        push("evidence", Some(ev.id.to_string()), format!("Evidence: {}", ev.title), text, vec![]);
    }
    if let Some(p) = &c.profile {
        let text = format!(
            "{}\n{}",
            p.headline.clone().unwrap_or_default(),
            p.professional_summary.clone().unwrap_or_default()
        );
        if !text.trim().is_empty() {
            push("profile", Some(p.id.to_string()), "Profile headline / summary".into(), text, vec![]);
        }
    }
    items
}

fn skill_row_label(row: &SkillRow) -> String {
    let mut details = Vec::new();
    if let Some(p) = &row.proficiency {
        details.push(p.clone());
    }
    if let Some(y) = row.years {
        details.push(format!("{y} yrs"));
    }
    if details.is_empty() {
        format!("Skill: {}", row.name)
    } else {
        format!("Skill: {} ({})", row.name, details.join(", "))
    }
}

fn skill_row_is_strong(row: &SkillRow) -> bool {
    matches!(row.proficiency.as_deref(), Some("advanced" | "expert"))
        || row.years.is_some_and(|y| y >= 2.0)
}

enum Strength {
    Strong,
    Partial,
    None,
}

fn assess_skill(
    skill: &str,
    candidate: &CandidateData,
    items: &[Item],
) -> (Strength, Vec<EvidenceRef>, String) {
    let canonical = skills::canonical(skill);
    let aliases = skills::aliases_for(skill);
    let mut evidence = Vec::new();
    let mut row_strong = false;
    let mut row_found = false;
    let mut notes: Vec<String> = Vec::new();

    for row in &candidate.skills {
        let name_lower = row.name.trim().to_lowercase();
        if skills::canonical(&row.name).eq_ignore_ascii_case(&canonical) || aliases.contains(&name_lower) {
            row_found = true;
            row_strong |= skill_row_is_strong(row);
            evidence.push(EvidenceRef {
                kind: "skill".into(),
                id: Some(row.id.to_string()),
                label: skill_row_label(row),
            });
            match (&row.proficiency, row.years) {
                (Some(p), Some(y)) => notes.push(format!("listed as {p}, {y} yrs")),
                (Some(p), None) => notes.push(format!("listed as {p}")),
                (None, Some(y)) => notes.push(format!("listed with {y} yrs")),
                (None, None) => notes.push("listed in skills".into()),
            }
        }
    }

    let mut used_at: Vec<String> = Vec::new();
    for item in items {
        let tech_hit = item.tech.iter().any(|t| aliases.contains(t) || skills::canonical(t).eq_ignore_ascii_case(&canonical));
        if tech_hit || skills::mentions(&item.text, &item.lower, skill) {
            if item.kind == "experience" || item.kind == "project" {
                used_at.push(item.label.clone());
            }
            evidence.push(EvidenceRef {
                kind: item.kind.into(),
                id: item.id.clone(),
                label: item.label.clone(),
            });
        }
    }
    if !used_at.is_empty() {
        notes.push(format!("used in {}", used_at.iter().take(3).cloned().collect::<Vec<_>>().join("; ")));
    }

    let has_work = evidence.iter().any(|e| e.kind == "experience");
    let has_project = evidence.iter().any(|e| e.kind == "project");

    let strength = if has_work || row_strong || (row_found && has_project) {
        Strength::Strong
    } else if !evidence.is_empty() {
        Strength::Partial
    } else {
        Strength::None
    };

    (strength, evidence, notes.join("; "))
}

const TITLE_STOPWORDS: &[&str] = &[
    "senior", "junior", "lead", "staff", "principal", "the", "and", "for", "with", "intern",
    "remote", "hybrid", "full", "time", "level", "mid",
];

fn title_tokens(title: &str) -> Vec<String> {
    title
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 3 && !TITLE_STOPWORDS.contains(w))
        .map(str::to_string)
        .collect()
}

// ---------------------------------------------------------------------------
// Fit analysis
// ---------------------------------------------------------------------------

pub fn analyze_fit(job: &Job, jd: &JdAnalysis, candidate: &CandidateData) -> FitAnalysis {
    let mut fit = FitAnalysis {
        candidate_years: candidate.total_years(),
        ..Default::default()
    };

    if candidate.profile.is_none() || candidate.is_empty() {
        fit.label = "insufficient_profile".into();
        fit.summary = "Add your skills, work experience and projects under My Profile to get a fit assessment.".into();
        fit.questions = jd_questions(jd, &[]);
        return fit;
    }

    let items = index_candidate(candidate);

    // Candidate skill universe (for transferable skills).
    let mut candidate_skills: Vec<String> =
        candidate.skills.iter().map(|s| skills::canonical(&s.name)).collect();
    let all_text = items.iter().map(|i| i.text.as_str()).collect::<Vec<_>>().join("\n");
    for s in skills::detect(&all_text, &[]) {
        if !candidate_skills.iter().any(|c| c.eq_ignore_ascii_case(&s)) {
            candidate_skills.push(s);
        }
    }

    // Requirements to assess. Fall back to technologies when the JD has no
    // clearly separated requirement list.
    let mut required = jd.required_skills.clone();
    if required.is_empty() && jd.preferred_skills.is_empty() {
        required = jd.technologies.clone();
    }
    let preferred = jd.preferred_skills.clone();

    let mut req_strong = 0usize;
    let mut req_partial = 0usize;
    let mut pref_strong = 0usize;
    let mut pref_partial = 0usize;

    for (list, importance) in [(&required, "required"), (&preferred, "preferred")] {
        for skill in list.iter() {
            let (strength, evidence, note) = assess_skill(skill, candidate, &items);
            match strength {
                Strength::Strong => {
                    if importance == "required" { req_strong += 1 } else { pref_strong += 1 }
                    fit.strong_matches.push(SkillMatch {
                        skill: skill.clone(),
                        importance: importance.into(),
                        note,
                        evidence,
                    });
                }
                Strength::Partial => {
                    if importance == "required" { req_partial += 1 } else { pref_partial += 1 }
                    fit.partial_matches.push(SkillMatch {
                        skill: skill.clone(),
                        importance: importance.into(),
                        note: if note.is_empty() {
                            "Mentioned in your records, but without clear hands-on evidence.".into()
                        } else {
                            format!("{note} — limited depth of evidence")
                        },
                        evidence,
                    });
                }
                Strength::None => {
                    let transferable: Vec<String> = skills::family_of(skill)
                        .map(|family| {
                            candidate_skills
                                .iter()
                                .filter(|c| {
                                    skills::family_of(c) == Some(family)
                                        && !c.eq_ignore_ascii_case(skill)
                                })
                                .take(3)
                                .cloned()
                                .collect()
                        })
                        .unwrap_or_default();
                    let note = if transferable.is_empty() {
                        "No evidence in your saved profile.".to_string()
                    } else {
                        format!(
                            "No direct evidence; related experience with {} may transfer.",
                            transferable.join(", ")
                        )
                    };
                    fit.missing_skills.push(SkillGap {
                        skill: skill.clone(),
                        importance: importance.into(),
                        note,
                        transferable_from: transferable,
                    });
                }
            }
        }
    }

    // --- Relevant experience ------------------------------------------------
    let jd_terms: Vec<String> = {
        let mut t = required.clone();
        for s in preferred.iter().chain(jd.technologies.iter()) {
            if !t.iter().any(|x| x.eq_ignore_ascii_case(s)) {
                t.push(s.clone());
            }
        }
        t
    };
    let job_title_tokens = title_tokens(&job.title);
    let mut relevant: Vec<(usize, RelevantItem)> = Vec::new();

    for item in items.iter().filter(|i| i.kind == "experience" || i.kind == "project") {
        let matched: Vec<String> = jd_terms
            .iter()
            .filter(|s| {
                skills::mentions(&item.text, &item.lower, s)
                    || item.tech.iter().any(|t| skills::canonical(t).eq_ignore_ascii_case(s))
            })
            .cloned()
            .collect();
        let item_title = item.label.split(" @ ").next().unwrap_or(&item.label);
        let overlap = title_tokens(item_title)
            .into_iter()
            .filter(|t| job_title_tokens.contains(t))
            .count();
        let score = matched.len() * 2 + overlap * 3;
        if score == 0 {
            continue;
        }
        let mut why = Vec::new();
        if overlap > 0 && item.kind == "experience" {
            why.push("similar role title".to_string());
        }
        if !matched.is_empty() {
            why.push(format!(
                "uses {} of the role's skills ({})",
                matched.len(),
                matched.iter().take(5).cloned().collect::<Vec<_>>().join(", ")
            ));
        }
        relevant.push((
            score,
            RelevantItem {
                kind: item.kind.into(),
                id: item.id.clone(),
                label: item.label.clone(),
                why: capitalize(&why.join("; ")),
                matched_terms: matched,
            },
        ));
    }
    relevant.sort_by(|a, b| b.0.cmp(&a.0));
    fit.relevant_experience = relevant.into_iter().take(5).map(|(_, r)| r).collect();

    // --- Experience & seniority ---------------------------------------------
    let candidate_years = fit.candidate_years;
    let candidate_level = candidate
        .latest_title()
        .map(|t| detect_seniority(t, candidate_years));
    fit.candidate_seniority = candidate_level.clone();

    let exp_score: f32 = match (jd.experience.min_years, candidate_years) {
        (_, None) => 0.4,
        (None, Some(_)) => 0.85,
        (Some(min), Some(have)) if have >= min => 1.0,
        (Some(min), Some(have)) if have >= min - 1.0 => 0.7,
        (Some(min), Some(have)) if have >= min * 0.5 => 0.4,
        _ => 0.1,
    };

    let level_gap = match (
        seniority_rank(&jd.seniority),
        candidate_level.as_deref().and_then(seniority_rank),
    ) {
        (Some(role), Some(have)) => Some(role - have),
        _ => None,
    };
    let seniority_score: f32 = match level_gap {
        None => 0.8,
        Some(gap) if gap <= 0 => if gap <= -2 { 0.6 } else { 1.0 },
        Some(1) => 0.6,
        Some(_) => 0.2,
    };

    // --- Score ----------------------------------------------------------------
    let ratio = |strong: usize, partial: usize, total: usize| -> Option<f32> {
        (total > 0).then(|| (strong as f32 + 0.5 * partial as f32) / total as f32)
    };
    let req_ratio = ratio(req_strong, req_partial, required.len());
    let pref_ratio = ratio(pref_strong, pref_partial, preferred.len());

    let (mut req_w, mut pref_w) = (55.0f32, 15.0f32);
    if pref_ratio.is_none() {
        req_w += pref_w;
        pref_w = 0.0;
    }
    let mut total_w = req_w + pref_w + 20.0 + 10.0;
    let mut points = exp_score * 20.0 + seniority_score * 10.0;
    match req_ratio {
        Some(r) => points += r * req_w,
        None => total_w -= req_w,
    }
    if let Some(p) = pref_ratio {
        points += p * pref_w;
    }
    let score = ((points / total_w) * 100.0).round().clamp(0.0, 100.0) as u8;
    fit.score = Some(score);
    fit.label = label_for_score(score).into();

    // --- Reasoning ------------------------------------------------------------
    if !required.is_empty() {
        fit.reasoning.push(format!(
            "Required skills: {} of {} strongly evidenced, {} partially.",
            req_strong,
            required.len(),
            req_partial
        ));
    } else {
        fit.reasoning.push("No explicit skill requirements were detected in the description; the score relies on experience and seniority.".into());
    }
    if !preferred.is_empty() {
        fit.reasoning.push(format!(
            "Preferred skills: {} of {} strongly evidenced, {} partially.",
            pref_strong,
            preferred.len(),
            pref_partial
        ));
    }
    let missing_required: Vec<&str> = fit
        .missing_skills
        .iter()
        .filter(|g| g.importance == "required")
        .map(|g| g.skill.as_str())
        .collect();
    if !missing_required.is_empty() {
        fit.reasoning.push(format!("Missing required: {}.", missing_required.join(", ")));
    }
    match (jd.experience.min_years, candidate_years) {
        (Some(min), Some(have)) => fit.reasoning.push(format!(
            "Experience: about {have} years in your saved work history vs {min}+ requested."
        )),
        (None, Some(have)) => fit.reasoning.push(format!(
            "Experience: about {have} years in your saved work history; no explicit requirement stated."
        )),
        (Some(min), None) => fit.reasoning.push(format!(
            "Role asks for {min}+ years, but your work history has no dates to compare against."
        )),
        (None, None) => {}
    }
    if let (Some(level), true) = (&candidate_level, jd.seniority != "not_specified") {
        fit.reasoning.push(format!(
            "Seniority: role reads as {}, your most recent title reads as {}.",
            jd.seniority, level
        ));
    }
    if let Some(top) = fit.relevant_experience.first() {
        fit.reasoning.push(format!("Most relevant record: {} — {}.", top.label, top.why.to_lowercase()));
    }

    // --- Weaknesses -----------------------------------------------------------
    for gap in fit.missing_skills.iter().filter(|g| g.importance == "required").take(6) {
        fit.weaknesses.push(if gap.transferable_from.is_empty() {
            format!("No evidence of {} (required).", gap.skill)
        } else {
            format!(
                "No direct {} evidence (required); closest is {}.",
                gap.skill,
                gap.transferable_from.join(", ")
            )
        });
    }
    if let (Some(min), Some(have)) = (jd.experience.min_years, candidate_years) {
        if have < min {
            fit.weaknesses.push(format!(
                "About {:.1} years short of the stated {min}+ year requirement.",
                min - have
            ));
        }
    }
    if let Some(gap) = level_gap {
        if gap >= 2 {
            fit.weaknesses.push(format!(
                "Role seniority ({}) is well above your most recent level ({}).",
                jd.seniority,
                candidate_level.clone().unwrap_or_default()
            ));
        } else if gap <= -2 {
            fit.weaknesses.push(format!(
                "Role ({}) may be below your current level ({}); check scope and pay.",
                jd.seniority,
                candidate_level.clone().unwrap_or_default()
            ));
        }
    }
    let needs_degree = jd.qualifications.iter().any(|q| {
        let l = q.to_lowercase();
        (l.contains("degree") || l.contains("bachelor") || l.contains("master"))
            && !l.contains("or equivalent")
            && !l.contains("preferred")
    });
    if needs_degree && candidate.education.is_empty() {
        fit.weaknesses.push("The role lists a degree requirement and no education is saved in your profile.".into());
    }
    let partial_required: Vec<&str> = fit
        .partial_matches
        .iter()
        .filter(|m| m.importance == "required")
        .map(|m| m.skill.as_str())
        .collect();
    if !partial_required.is_empty() {
        fit.weaknesses.push(format!(
            "Thin evidence for required: {}. Add concrete experience or projects if you have them.",
            partial_required.join(", ")
        ));
    }

    fit.questions = jd_questions(jd, &missing_required);

    let strengths: Vec<&str> = fit
        .strong_matches
        .iter()
        .filter(|m| m.importance == "required")
        .take(4)
        .map(|m| m.skill.as_str())
        .collect();
    fit.summary = format!(
        "{} ({score}/100). {}{}",
        label_text(&fit.label),
        if strengths.is_empty() {
            "Few required skills are evidenced in your profile.".to_string()
        } else {
            format!("Strongest overlap: {}.", strengths.join(", "))
        },
        if missing_required.is_empty() {
            String::new()
        } else {
            format!(
                " Main gaps: {}.",
                missing_required.iter().take(4).cloned().collect::<Vec<_>>().join(", ")
            )
        }
    );

    fit
}

/// Questions to investigate with the recruiter / hiring manager.
pub fn jd_questions(jd: &JdAnalysis, missing_required: &[&str]) -> Vec<String> {
    let mut q = Vec::new();
    for skill in missing_required.iter().take(3) {
        q.push(format!(
            "How central is {skill} to the day-to-day work, and is ramp-up time acceptable?"
        ));
    }
    if jd.salary.is_none() {
        q.push("What is the compensation range for this role?".into());
    }
    if jd.work_arrangement == "unknown" {
        q.push("Is the role remote, hybrid or on-site, and which locations are eligible?".into());
    }
    if let Some(min) = jd.experience.min_years {
        q.push(format!(
            "Is the {min}+ years requirement firm, or can strong evidence in the core stack compensate?"
        ));
    }
    let concerns = jd.concerns.join(" ").to_lowercase();
    if concerns.contains("on-call") {
        q.push("What does the on-call rotation look like (frequency, compensation, incident volume)?".into());
    }
    if concerns.contains("sponsorship") {
        q.push("Confirm visa / work authorization requirements before investing time.".into());
    }
    if concerns.contains("relocation") {
        q.push("Is relocation required, and is relocation support provided?".into());
    }
    if concerns.contains("travel") {
        q.push("How much travel is expected and where?".into());
    }
    if jd.required_skills.len() > 15 {
        q.push("Which of the listed skills are truly must-haves for the first six months?".into());
    }
    q.push("What would success look like in the first 90 days?".into());
    q.push("How large is the team, and who would this role report to?".into());
    q.truncate(9);
    q
}

pub fn short(text: &str) -> String {
    truncate(text, 160)
}
