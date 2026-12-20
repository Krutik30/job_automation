//! Resume Readiness: how well a generated resume communicates the evidence
//! that was selected for the job.
//!
//! Deliberately separate from Job Fit (how well the career evidence matches
//! the role, computed by job analysis). Readiness never looks at evidence
//! the user does not have: a requirement with no supporting evidence (or
//! only a tag, or only a learning skill) lowers Job Fit and is listed as an
//! evidence gap, never as a Readiness problem. Readiness reads the same text
//! the export renders (`validate::resume_text`, section order respected).
//! Neither score is a probability of being hired.

use serde::{Deserialize, Serialize};

use super::{
    Settings,
    matching::{Doc, Requirement, requirement_matches},
};
use crate::resume::{ClaimStatus, ResumeContent, validate};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadinessPart {
    pub name: String,
    /// 0-100
    pub score: u8,
    pub weight: u8,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Readiness {
    /// 0-100 weighted average of the parts.
    pub score: u8,
    pub parts: Vec<ReadinessPart>,
    /// Supported requirements that the resume text does not show yet.
    pub not_shown: Vec<String>,
    pub estimated_pages: f32,
}

/// Rough page estimate of the exportable content (single-column layout).
pub fn estimate_pages(content: &ResumeContent) -> f32 {
    // Only rendered sections count (same rule as the export).
    let sections = content.sections();
    let on = |s: &str| sections.contains(&s);
    let mut lines = 4.0_f32; // name, contact, headline
    let summary: usize = content.summary.iter().filter(|c| c.is_exportable()).map(|c| c.text.chars().count()).sum();
    if summary > 0 && on("summary") {
        lines += 2.0 + (summary as f32 / 95.0).ceil();
    }
    let skills: usize = content.skills.iter().flat_map(|g| g.skills.iter()).filter(|s| s.included).count();
    if skills > 0 && on("skills") {
        lines += 2.0 + (skills as f32 / 8.0).ceil();
    }
    let bullet_lines = |text: &str| (text.chars().count() as f32 / 95.0).ceil().max(1.0);
    if on("experience") {
        for e in content.experience.iter().filter(|e| e.included) {
            lines += 2.5;
            lines += e.bullets.iter().filter(|c| c.is_exportable()).map(|c| bullet_lines(&c.text)).sum::<f32>();
        }
    }
    if on("projects") {
        for p in content.projects.iter().filter(|p| p.included) {
            lines += 2.5;
            lines += p.bullets.iter().filter(|c| c.is_exportable()).map(|c| bullet_lines(&c.text)).sum::<f32>();
        }
    }
    if on("education") {
        lines += content.education.iter().filter(|e| e.included).count() as f32 * 2.0;
    }
    if on("certifications") {
        lines += content.certifications.iter().filter(|c| c.included).count() as f32;
    }
    lines += 2.0 * sections.len() as f32; // headings
    ((lines / 52.0) * 10.0).round() / 10.0
}

const OUTCOME_WORDS: &[&str] = &[
    "reduced", "increased", "improved", "cut", "saved", "grew", "decreased", "accelerated", "eliminated", "enabled",
    "delivered", "launched", "shipped", "automated", "migrated", "scaled",
];

pub fn compute(content: &ResumeContent, requirements: &[Requirement], settings: &Settings) -> Readiness {
    let text = validate::resume_text(content);
    let doc = Doc::new(&text);

    // 1. Supported requirements shown in the resume (40).
    let supported: Vec<&Requirement> = requirements.iter().filter(|r| r.support != "missing" && r.kind != "experience").collect();
    let not_shown: Vec<String> = supported.iter().filter(|r| !requirement_matches(r, &doc)).map(|r| r.text.clone()).collect();
    let coverage = if supported.is_empty() {
        100
    } else {
        (((supported.len() - not_shown.len()) * 100) / supported.len()) as u8
    };

    // 2. Statement quality: included statements that are final (30).
    let included: Vec<_> = content
        .claims()
        .into_iter()
        .filter(|c| c.included && !c.text.trim().is_empty())
        .collect();
    let final_count = included.iter().filter(|c| c.status.is_final()).count();
    let unresolved = included.iter().filter(|c| matches!(c.status, ClaimStatus::NeedsConfirmation | ClaimStatus::Unsupported)).count();
    let quality = if included.is_empty() { 0 } else { ((final_count * 100) / included.len()) as u8 };

    // 3. Outcomes shown (10): bullets that state a result or a number the
    //    records already contain. Never a reason to invent one.
    let bullets: Vec<_> = content
        .experience
        .iter()
        .filter(|e| e.included)
        .flat_map(|e| e.bullets.iter())
        .chain(content.projects.iter().filter(|p| p.included).flat_map(|p| p.bullets.iter()))
        .filter(|c| c.is_exportable())
        .collect();
    let with_outcome = bullets
        .iter()
        .filter(|c| {
            let l = c.text.to_lowercase();
            l.chars().any(|ch| ch.is_ascii_digit()) || OUTCOME_WORDS.iter().any(|w| l.starts_with(w) || l.contains(&format!(" {w} ")))
        })
        .count();
    let outcomes = if bullets.is_empty() { 0 } else { ((with_outcome * 100) / bullets.len()).min(100) as u8 };

    // 4. Length fit (20).
    let pages = estimate_pages(content);
    let target = settings.target_pages.max(1) as f32;
    let length = if pages <= target + 0.15 {
        if pages < target * 0.4 { 70 } else { 100 }
    } else {
        (100.0 - ((pages - target) * 60.0)).clamp(0.0, 100.0) as u8
    };

    let parts = vec![
        ReadinessPart {
            name: "Requirements shown".into(),
            score: coverage,
            weight: 40,
            detail: if not_shown.is_empty() {
                "Every job requirement your records support is visible in this resume.".into()
            } else {
                format!("{} supported requirement(s) are not visible yet: {}.", not_shown.len(), not_shown.join(", "))
            },
        },
        ReadinessPart {
            name: "Verified statements".into(),
            score: quality,
            weight: 30,
            detail: if unresolved == 0 {
                "All included statements are verified, reworded from evidence or confirmed by you.".into()
            } else {
                format!("{unresolved} included statement(s) need confirmation or rewording before approval.")
            },
        },
        ReadinessPart {
            name: "Results communicated".into(),
            score: outcomes,
            weight: 10,
            detail: format!(
                "{with_outcome} of {} bullets state a result. Add outcomes to your records only if they are true; the AI never adds numbers.",
                bullets.len()
            ),
        },
        ReadinessPart {
            name: "Length".into(),
            score: length,
            weight: 20,
            detail: format!("About {pages:.1} page(s) for a target of {} page(s).", settings.target_pages),
        },
    ];
    let total_weight: u32 = parts.iter().map(|p| p.weight as u32).sum();
    let score = (parts.iter().map(|p| p.score as u32 * p.weight as u32).sum::<u32>() / total_weight.max(1)) as u8;
    Readiness { score, parts, not_shown, estimated_pages: pages }
}

#[cfg(test)]
mod tests {
    #[test]
    fn omitted_sections_do_not_count_as_shown() {
        use crate::resume::{generate::base_content, jd::JdProfile, profile::fixtures::sample_profile, story::rules_story};
        let p = sample_profile();
        let jd = JdProfile { required_skills: vec!["Docker".into()], ..Default::default() };
        let inv = super::super::matching::Inventory { master: p.clone(), ..Default::default() };
        let m = super::super::matching::run(&jd, "Backend Engineer", &inv, &super::super::matching::Preferences::default());
        let mut content = base_content(&p, &jd, &rules_story(&jd, &p));
        let shown = super::compute(&content, &m.requirements, &super::Settings::default());
        assert!(shown.not_shown.is_empty(), "Docker is in the skills section");
        // The skills section is left out: Docker is no longer visible.
        content.section_order = vec!["experience".into(), "education".into()];
        let hidden = super::compute(&content, &m.requirements, &super::Settings::default());
        assert_eq!(hidden.not_shown, vec!["Docker".to_string()]);
        assert!(hidden.estimated_pages < shown.estimated_pages);
    }

    use super::*;
    use crate::composition::matching::{Inventory, Preferences, run};
    use crate::resume::{
        generate::base_content,
        jd::JdProfile,
        profile::fixtures::sample_profile,
        story::rules_story,
    };

    #[test]
    fn readiness_counts_only_supported_requirements() {
        let p = sample_profile();
        let jd = JdProfile {
            required_skills: vec!["Rust".into(), "Kubernetes".into()],
            preferred_skills: vec!["Kafka".into()],
            ..Default::default()
        };
        let inv = Inventory { master: p.clone(), ..Default::default() };
        let m = run(&jd, "Backend Engineer", &inv, &Preferences::default());
        let content = base_content(&p, &jd, &rules_story(&jd, &p));
        let r = compute(&content, &m.requirements, &Settings::default());
        // Kubernetes is missing from the records: it lowers Job Fit, not Readiness.
        assert!(!r.not_shown.iter().any(|t| t == "Kubernetes"));
        assert!(r.parts[0].score == 100, "{:?}", r.parts[0]);
        assert_eq!(r.parts[1].score, 100);
        assert!(r.score > 50 && r.score <= 100);
        assert!(r.estimated_pages > 0.0);
    }
}
