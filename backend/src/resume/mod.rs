//! Resume Studio: JD-based, evidence-backed tailored resumes.
//!
//! Pipeline (see [`generate`]):
//! 1. [`profile`] loads the career master profile from the existing profile
//!    tables and indexes every record by id.
//! 2. [`jd`] analyzes the job description with Ollama (rules baseline as a
//!    fallback).
//! 3. [`story`] synthesizes the career story / positioning for the role.
//! 4. [`generate`] builds the resume: facts (employers, titles, dates,
//!    education, certifications, skills) come straight from saved records;
//!    Ollama only rewrites text and must cite record ids.
//! 5. [`validate`] classifies every claim (verified, rewritten, needs
//!    confirmation, user confirmed, unsupported) and computes JD coverage.
//!    Unsupported or unconfirmed claims never reach an approved resume or an
//!    export.
//! 6. [`store`] persists versions; [`export`] renders DOCX / PDF / text;
//!    [`import`] stores original resumes and extracts records for review.

pub mod export;
pub mod generate;
pub mod import;
pub mod jd;
pub mod library;
pub mod profile;
pub mod store;
pub mod story;
pub mod validate;
pub mod zip;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClaimStatus {
    /// Same wording as a saved record.
    Verified,
    /// Reworded, but every fact checks out against the cited records.
    Rewritten,
    /// Plausible but adds something not stated in the cited records
    /// (technology in another record, leadership verb, model flagged it).
    NeedsConfirmation,
    /// Confirmed by the user; backed by a saved career_evidence note.
    UserConfirmed,
    /// Not backed by any saved record. Never exported or approved.
    Unsupported,
}

impl ClaimStatus {
    /// May appear in an approved resume / export.
    pub fn is_final(self) -> bool {
        matches!(self, ClaimStatus::Verified | ClaimStatus::Rewritten | ClaimStatus::UserConfirmed)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    #[default]
    Pending,
    Accepted,
    Rejected,
}

/// Link from a claim to the saved record that supports it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvidenceLink {
    /// profile | experience | project | skill | education | certification | evidence
    pub kind: String,
    pub id: String,
    pub label: String,
    /// The part of the record that supports the claim, when known.
    #[serde(default)]
    pub excerpt: Option<String>,
}

fn yes() -> bool {
    true
}

/// One professional statement in the resume with its evidence.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Claim {
    pub id: String,
    pub text: String,
    /// Wording in the saved records this claim was derived from.
    #[serde(default)]
    pub original_text: Option<String>,
    /// Text as suggested by the AI (kept for accept / reject).
    #[serde(default)]
    pub suggested_text: Option<String>,
    #[serde(default)]
    pub evidence: Vec<EvidenceLink>,
    pub status: ClaimStatus,
    #[serde(default)]
    pub issues: Vec<String>,
    #[serde(default = "yes")]
    pub included: bool,
    /// profile | ai | user
    #[serde(default)]
    pub origin: String,
    #[serde(default)]
    pub decision: Decision,
}

impl Claim {
    pub fn new_id() -> String {
        Uuid::new_v4().to_string()
    }

    /// Claim copied verbatim from a saved record.
    pub fn verified(text: &str, evidence: EvidenceLink) -> Self {
        Claim {
            id: Self::new_id(),
            text: text.trim().to_string(),
            original_text: Some(text.trim().to_string()),
            suggested_text: None,
            evidence: vec![evidence],
            status: ClaimStatus::Verified,
            issues: Vec::new(),
            included: true,
            origin: "profile".into(),
            decision: Decision::Accepted,
        }
    }

    /// Exported / approved only when included and final.
    pub fn is_exportable(&self) -> bool {
        self.included && self.status.is_final() && !self.text.trim().is_empty()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ResumeHeader {
    pub name: String,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub location: Option<String>,
    #[serde(default)]
    pub links: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillItem {
    pub name: String,
    /// skill | project
    pub source_kind: String,
    pub source_id: String,
    /// Mentioned by the job description.
    #[serde(default)]
    pub matches_jd: bool,
    #[serde(default = "yes")]
    pub included: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillGroup {
    pub category: String,
    pub skills: Vec<SkillItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExperienceEntry {
    pub record_id: Uuid,
    pub title: String,
    pub company: String,
    pub location: Option<String>,
    pub employment_type: Option<String>,
    pub start_date: Option<NaiveDate>,
    pub end_date: Option<NaiveDate>,
    pub is_current: bool,
    #[serde(default = "yes")]
    pub included: bool,
    /// 0-100 relevance to the job description.
    #[serde(default)]
    pub relevance: u8,
    pub bullets: Vec<Claim>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectEntry {
    pub record_id: Uuid,
    pub name: String,
    pub role: Option<String>,
    #[serde(default)]
    pub technologies: Vec<String>,
    pub url: Option<String>,
    #[serde(default = "yes")]
    pub included: bool,
    #[serde(default)]
    pub relevance: u8,
    pub bullets: Vec<Claim>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EducationEntry {
    pub record_id: Uuid,
    pub institution: String,
    pub degree: Option<String>,
    pub field_of_study: Option<String>,
    pub start_date: Option<NaiveDate>,
    pub end_date: Option<NaiveDate>,
    pub grade: Option<String>,
    #[serde(default = "yes")]
    pub included: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CertificationEntry {
    pub record_id: Uuid,
    pub name: String,
    pub issuer: Option<String>,
    pub issue_date: Option<NaiveDate>,
    #[serde(default = "yes")]
    pub included: bool,
}

/// The resume document. Facts are copied from records; text is in claims.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResumeContent {
    pub header: ResumeHeader,
    pub headline: Claim,
    pub summary: Vec<Claim>,
    pub skills: Vec<SkillGroup>,
    pub experience: Vec<ExperienceEntry>,
    pub projects: Vec<ProjectEntry>,
    pub education: Vec<EducationEntry>,
    pub certifications: Vec<CertificationEntry>,
    /// Output order of the sections (summary, skills, experience, projects,
    /// education, certifications). Empty = the standard order; a section
    /// left out is not rendered. Set from the job's career selection.
    #[serde(default)]
    pub section_order: Vec<String>,
}

impl ResumeContent {
    /// Sections in output order.
    pub fn sections(&self) -> Vec<&str> {
        const STANDARD: [&str; 6] = ["summary", "skills", "experience", "projects", "education", "certifications"];
        let custom: Vec<&str> = self
            .section_order
            .iter()
            .map(String::as_str)
            .filter(|s| STANDARD.contains(s))
            .collect();
        if custom.is_empty() { STANDARD.to_vec() } else { custom }
    }

    /// Every claim, mutable (headline, summary, bullets).
    pub fn claims_mut(&mut self) -> Vec<&mut Claim> {
        let mut out: Vec<&mut Claim> = vec![&mut self.headline];
        out.extend(self.summary.iter_mut());
        for e in &mut self.experience {
            out.extend(e.bullets.iter_mut());
        }
        for p in &mut self.projects {
            out.extend(p.bullets.iter_mut());
        }
        out
    }

    pub fn claims(&self) -> Vec<&Claim> {
        let mut out: Vec<&Claim> = vec![&self.headline];
        out.extend(self.summary.iter());
        for e in &self.experience {
            out.extend(e.bullets.iter());
        }
        for p in &self.projects {
            out.extend(p.bullets.iter());
        }
        out
    }

    pub fn find_claim_mut(&mut self, id: &str) -> Option<&mut Claim> {
        self.claims_mut().into_iter().find(|c| c.id == id)
    }
}

/// A question for the user instead of inventing missing information.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InfoRequest {
    pub id: String,
    pub question: String,
    pub reason: String,
    #[serde(default)]
    pub requirement: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeywordCoverage {
    pub term: String,
    /// required | preferred | keyword
    pub importance: String,
    pub in_resume: bool,
    pub in_profile: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Coverage {
    pub items: Vec<KeywordCoverage>,
    pub required_total: usize,
    pub required_covered: usize,
    pub preferred_total: usize,
    pub preferred_covered: usize,
    /// 0-100, required terms count double.
    pub score: u8,
    /// In your profile but not yet in this resume.
    pub missing_supported: Vec<String>,
    /// Required by the JD with no evidence anywhere in your profile.
    pub unsupported_requirements: Vec<String>,
}

/// Split free text into sentences / bullet lines.
pub fn split_sentences(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line
            .trim()
            .trim_start_matches(['•', '-', '*', '·', '–', '—', '▪', '●'])
            .trim();
        if line.is_empty() {
            continue;
        }
        let mut current = String::new();
        let chars: Vec<char> = line.chars().collect();
        for (i, c) in chars.iter().enumerate() {
            current.push(*c);
            let next = chars.get(i + 1);
            let after = chars.get(i + 2);
            let ends = matches!(c, '.' | '!' | '?')
                && next.is_some_and(|n| n.is_whitespace())
                && after.is_some_and(|a| a.is_uppercase());
            if ends {
                let s = current.trim().to_string();
                if !s.is_empty() {
                    out.push(s);
                }
                current.clear();
            }
        }
        let s = current.trim().to_string();
        if !s.is_empty() {
            out.push(s);
        }
    }
    out
}

/// Lowercase words joined by single spaces (for wording comparison).
pub fn normalize_words(text: &str) -> String {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn format_month(date: Option<NaiveDate>) -> Option<String> {
    date.map(|d| d.format("%b %Y").to_string())
}

/// "Jan 2020 – Present" / "2019 – Mar 2022" / "".
pub fn date_range(start: Option<NaiveDate>, end: Option<NaiveDate>, current: bool) -> String {
    let start = format_month(start);
    let end = if current { Some("Present".to_string()) } else { format_month(end) };
    match (start, end) {
        (Some(s), Some(e)) => format!("{s} – {e}"),
        (Some(s), None) => s,
        (None, Some(e)) => e,
        (None, None) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_sentences_and_bullets() {
        let s = split_sentences("• Built APIs in Rust. Reduced latency by 30%.\n- Mentored two engineers\n\nv1.2 shipped");
        assert_eq!(s, vec!["Built APIs in Rust.", "Reduced latency by 30%.", "Mentored two engineers", "v1.2 shipped"]);
    }

    #[test]
    fn formats_dates() {
        let d = NaiveDate::from_ymd_opt(2020, 1, 15);
        assert_eq!(date_range(d, None, true), "Jan 2020 – Present");
        assert_eq!(date_range(d, NaiveDate::from_ymd_opt(2022, 3, 1), false), "Jan 2020 – Mar 2022");
        assert_eq!(date_range(None, None, false), "");
    }

    #[test]
    fn exportable_requires_final_status() {
        let mut c = Claim::verified("Built X", EvidenceLink { kind: "experience".into(), id: "1".into(), label: "x".into(), excerpt: None });
        assert!(c.is_exportable());
        c.status = ClaimStatus::NeedsConfirmation;
        assert!(!c.is_exportable());
        c.status = ClaimStatus::UserConfirmed;
        assert!(c.is_exportable());
        c.included = false;
        assert!(!c.is_exportable());
    }
}
