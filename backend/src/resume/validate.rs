//! Claim-to-evidence validation and JD keyword coverage.
//!
//! Deterministic checks (no AI) applied to every generated or edited claim:
//! - it must cite at least one real saved record id;
//! - every number / metric must appear in the cited records (years of
//!   experience are checked against dated work history);
//! - every technology must appear in the cited records; one that exists
//!   elsewhere in the profile needs confirmation, one that exists nowhere is
//!   unsupported;
//! - leadership / ownership verbs not supported by the cited records need
//!   confirmation (no exaggerated responsibilities).

use regex::Regex;
use std::sync::LazyLock;

use super::{
    Claim, ClaimStatus, Coverage, Decision, EvidenceLink, KeywordCoverage, ResumeContent,
    jd::JdProfile,
    normalize_words,
    profile::{MasterProfile, RecordIndex},
};
use crate::jobs::{skills, text::contains_term};

static NUMBER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b\d[\d,]*(?:\.\d+)?\b").expect("valid regex"));
static YEARS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(\d{1,2}(?:\.\d)?)\s*\+?\s*(?:years|yrs)\b").expect("valid regex")
});

/// Verbs that claim leadership or ownership, with the words that must appear
/// in the cited records (or the job title) to support them. Entries of 5+
/// characters also match as word prefixes ("manag" → "managed").
const SCOPE_VERBS: &[(&str, &[&str])] = &[
    ("led", &["led", "lead", "leads", "leading", "leader", "leadership"]),
    ("spearheaded", &["spearhead", "led", "lead", "leading"]),
    ("headed", &["head", "headed", "heading", "led", "lead"]),
    ("owned", &["own", "owned", "owner", "ownership", "owning"]),
    ("managed", &["manag"]),
    ("architected", &["architect"]),
    ("directed", &["directed", "director", "directing"]),
    ("mentored", &["mentor", "coach"]),
    ("supervised", &["supervis", "manag"]),
    ("founded", &["founded", "founder", "cofounded"]),
];

fn has_word(words: &[&str], stem: &str) -> bool {
    words
        .iter()
        .any(|w| *w == stem || (stem.len() >= 5 && w.starts_with(stem)))
}

/// What is being validated (affects which evidence is acceptable).
#[derive(Debug, Clone)]
pub enum Scope {
    /// Bullet under an experience or project entry; `source_lines` are the
    /// record statements the model said it used.
    Bullet { record_id: String, source_lines: Vec<String> },
    /// Summary sentence: may mention any skill from the skills table.
    Summary,
    /// Headline: evidence is derived automatically from titles and skills.
    Headline,
}

/// Unvalidated claim as proposed by the model or the user.
#[derive(Debug, Clone, Default)]
pub struct ProposedClaim {
    pub text: String,
    pub evidence_ids: Vec<String>,
    /// The model said this adds information not in the records.
    pub flagged_new: bool,
    pub original_text: Option<String>,
    /// ai | user | profile
    pub origin: String,
}

pub struct Validator<'a> {
    pub profile: &'a MasterProfile,
    pub index: RecordIndex,
    skill_names: Vec<String>,
    total_years: Option<f32>,
}

fn excerpt_for(lines: &[String], claim_lower: &str) -> Option<String> {
    let claim_words: Vec<&str> = claim_lower.split_whitespace().filter(|w| w.len() > 3).collect();
    lines
        .iter()
        .map(|l| {
            let l_lower = normalize_words(l);
            let score = claim_words.iter().filter(|w| l_lower.contains(*w)).count();
            (score, l)
        })
        .filter(|(score, _)| *score > 0)
        .max_by_key(|(score, _)| *score)
        .map(|(_, l)| l.clone())
}

impl<'a> Validator<'a> {
    pub fn new(profile: &'a MasterProfile) -> Self {
        Self {
            profile,
            index: profile.index(),
            skill_names: profile.skill_names(),
            total_years: profile.total_years(),
        }
    }

    fn link(&self, id: &str, claim_lower: &str) -> Option<EvidenceLink> {
        let r = self.index.get(id)?;
        Some(EvidenceLink {
            kind: r.kind.to_string(),
            id: r.id.clone(),
            label: r.label.clone(),
            excerpt: excerpt_for(&r.lines, claim_lower),
        })
    }

    fn skill_record_for(&self, tech: &str) -> Option<String> {
        self.profile
            .skills
            .iter()
            .find(|s| skills::canonical(&s.name).eq_ignore_ascii_case(tech) || s.name.eq_ignore_ascii_case(tech))
            .map(|s| s.id.to_string())
    }

    /// Ids of records whose text mentions `tech`.
    fn records_mentioning(&self, tech: &str) -> Vec<String> {
        self.index
            .iter()
            .filter(|r| skills::mentions(&r.text, &r.lower, tech))
            .map(|r| r.id.clone())
            .collect()
    }

    /// Technologies named in `text` (only tech skills, canonical names).
    pub fn technologies_in(&self, text: &str) -> Vec<String> {
        skills::detect(text, &self.skill_names)
            .into_iter()
            .filter(|s| skills::is_tech(s))
            .collect()
    }

    /// Validate a proposed claim and return the classified claim.
    pub fn claim(&self, proposed: ProposedClaim, scope: &Scope) -> Claim {
        let text = proposed.text.trim().to_string();
        let lower = text.to_lowercase();
        let mut issues: Vec<String> = Vec::new();
        let mut needs_confirmation = proposed.flagged_new;
        let mut unsupported = false;
        if proposed.flagged_new {
            issues.push("The AI marked this as adding information that is not in your records.".into());
        }

        // --- Evidence links ---------------------------------------------------
        let mut ids: Vec<String> = Vec::new();
        for id in &proposed.evidence_ids {
            let id = id.trim().to_string();
            if self.index.get(&id).is_some() {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            } else if !id.is_empty() {
                issues.push(format!("Ignored a reference to an unknown record ({id})."));
            }
        }
        // A bullet is always backed by its own experience / project record.
        let own_record = match scope {
            Scope::Bullet { record_id, .. } => Some(record_id.clone()),
            _ => None,
        }
        .filter(|r| !ids.contains(r) && self.index.get(r).is_some());
        if let Some(record_id) = own_record {
            ids.insert(0, record_id);
        }
        let techs = self.technologies_in(&text);
        if matches!(scope, Scope::Headline | Scope::Summary) {
            // Skills the claim names are evidenced by their skill records.
            for tech in &techs {
                if let Some(id) = self.skill_record_for(tech).filter(|id| !ids.contains(id)) {
                    ids.push(id);
                }
            }
            if matches!(scope, Scope::Headline) {
                if let Some(e) = self.profile.experiences.iter().find(|e| {
                    normalize_words(&e.job_title)
                        .split(' ')
                        .any(|w| w.len() > 3 && lower.contains(w))
                }) {
                    let id = e.id.to_string();
                    if !ids.contains(&id) {
                        ids.push(id);
                    }
                }
                if let Some(p) = self.profile.profile.as_ref().filter(|_| ids.is_empty()) {
                    ids.push(p.id.to_string());
                }
            }
        }
        if ids.is_empty() {
            unsupported = true;
            issues.push("No saved record supports this statement.".into());
        }

        let evidence_lower: String = ids
            .iter()
            .filter_map(|id| self.index.get(id))
            .map(|r| r.lower.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let evidence_text: String = ids
            .iter()
            .filter_map(|id| self.index.get(id))
            .map(|r| r.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let evidence_digits = evidence_lower.replace(',', "");

        // --- Numbers and metrics ------------------------------------------
        let mut year_claims: Vec<String> = Vec::new();
        for cap in YEARS_RE.captures_iter(&text) {
            if let Some(n) = cap.get(1).and_then(|m| m.as_str().parse::<f32>().ok()) {
                year_claims.push(cap[1].to_string());
                let supported = self.total_years.is_some_and(|have| n <= have + 0.01)
                    || evidence_digits.contains(&format!("{} years", &cap[1]));
                if !supported {
                    unsupported = true;
                    issues.push(format!(
                        "Claims {} years of experience; your dated work history shows {}.",
                        &cap[1],
                        self.total_years.map(|y| format!("about {y}")).unwrap_or_else(|| "no dates".into())
                    ));
                }
            }
        }
        for m in NUMBER_RE.find_iter(&text) {
            let number = m.as_str().replace(',', "");
            if year_claims.contains(&number) {
                continue;
            }
            if !evidence_digits.contains(&number) {
                unsupported = true;
                issues.push(format!("The number \"{}\" does not appear in the cited records.", m.as_str()));
            }
        }

        // --- Technologies -----------------------------------------------------
        for tech in &techs {
            if skills::mentions(&evidence_text, &evidence_lower, tech) {
                continue;
            }
            let elsewhere = self.records_mentioning(tech);
            if elsewhere.is_empty() {
                unsupported = true;
                issues.push(format!("{tech} does not appear anywhere in your profile."));
            } else {
                needs_confirmation = true;
                issues.push(format!(
                    "{tech} is in your profile, but not in the record this statement is based on. Confirm you used it here."
                ));
            }
        }

        // --- Scope / ownership --------------------------------------------
        let evidence_words: Vec<&str> = evidence_lower
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        for (verb, stems) in SCOPE_VERBS {
            if contains_term(&lower, verb) && !stems.iter().any(|s| has_word(&evidence_words, s)) {
                needs_confirmation = true;
                issues.push(format!(
                    "\"{verb}\" implies more responsibility than your records state. Confirm or reword."
                ));
            }
        }

        // --- Status -------------------------------------------------------
        let normalized = normalize_words(&text);
        let verbatim = ids.iter().filter_map(|id| self.index.get(id)).any(|r| {
            r.lines.iter().any(|l| normalize_words(l) == normalized)
        }) || match scope {
            Scope::Bullet { source_lines, .. } => source_lines.iter().any(|l| normalize_words(l) == normalized),
            _ => false,
        };
        let status = if text.is_empty() {
            issues.push("Empty statement.".into());
            ClaimStatus::Unsupported
        } else if unsupported {
            ClaimStatus::Unsupported
        } else if needs_confirmation {
            ClaimStatus::NeedsConfirmation
        } else if verbatim {
            ClaimStatus::Verified
        } else {
            ClaimStatus::Rewritten
        };

        let evidence: Vec<EvidenceLink> = ids.iter().filter_map(|id| self.link(id, &normalized)).collect();
        let origin = if proposed.origin.is_empty() { "ai".to_string() } else { proposed.origin };
        Claim {
            id: Claim::new_id(),
            original_text: proposed.original_text,
            suggested_text: (origin == "ai").then(|| text.clone()),
            text,
            evidence,
            status,
            issues,
            // Unsupported statements never appear unless the user fixes them.
            included: status != ClaimStatus::Unsupported,
            origin,
            decision: Decision::Pending,
        }
    }

    /// Re-check a claim after the user edited it, keeping its id, links and
    /// history. Evidence notes the user confirmed keep the claim confirmed.
    pub fn revalidate(&self, claim: &mut Claim, scope: &Scope) {
        let confirmed_ids: Vec<String> = claim
            .evidence
            .iter()
            .filter(|e| e.kind == "evidence")
            .map(|e| e.id.clone())
            .collect();
        let proposed = ProposedClaim {
            text: claim.text.clone(),
            evidence_ids: claim.evidence.iter().map(|e| e.id.clone()).collect(),
            flagged_new: false,
            original_text: claim.original_text.clone(),
            origin: "user".into(),
        };
        let fresh = self.claim(proposed, scope);
        let keep_confirmed = claim.status == ClaimStatus::UserConfirmed
            && !confirmed_ids.is_empty()
            && claim.suggested_text.as_deref() == Some(claim.text.as_str());
        claim.evidence = fresh.evidence;
        claim.issues = fresh.issues;
        claim.status = if keep_confirmed { ClaimStatus::UserConfirmed } else { fresh.status };
        if claim.status == ClaimStatus::Unsupported {
            claim.included = false;
        }
        claim.origin = "user".into();
    }
}

/// Reasons the resume cannot be approved yet.
pub fn approval_blockers(content: &ResumeContent) -> Vec<String> {
    let mut out = Vec::new();
    for claim in content.claims() {
        if !claim.included {
            continue;
        }
        match claim.status {
            ClaimStatus::NeedsConfirmation => out.push(format!(
                "Needs your confirmation: \"{}\"",
                crate::jobs::text::truncate(&claim.text, 90)
            )),
            ClaimStatus::Unsupported => out.push(format!(
                "Unsupported statement still included: \"{}\"",
                crate::jobs::text::truncate(&claim.text, 90)
            )),
            _ => {}
        }
    }
    if content.experience.iter().all(|e| !e.included) && content.projects.iter().all(|p| !p.included) {
        out.push("Include at least one work experience or project.".into());
    }
    out
}

/// Plain text of everything that would be exported (final claims only).
/// Exportable text of the resume: only sections that are rendered (in
/// `content.section_order`), so coverage and readiness match the export.
pub fn resume_text(content: &ResumeContent) -> String {
    let sections = content.sections();
    let on = |s: &str| sections.contains(&s);
    let mut parts: Vec<String> = Vec::new();
    if content.headline.is_exportable() {
        parts.push(content.headline.text.clone());
    }
    if on("summary") {
        parts.extend(content.summary.iter().filter(|c| c.is_exportable()).map(|c| c.text.clone()));
    }
    if on("skills") {
        for g in &content.skills {
            parts.extend(g.skills.iter().filter(|s| s.included).map(|s| s.name.clone()));
        }
    }
    if on("experience") {
        for e in content.experience.iter().filter(|e| e.included) {
            parts.push(format!("{} {}", e.title, e.company));
            parts.extend(e.bullets.iter().filter(|c| c.is_exportable()).map(|c| c.text.clone()));
        }
    }
    if on("projects") {
        for p in content.projects.iter().filter(|p| p.included) {
            parts.push(format!("{} {}", p.name, p.technologies.join(" ")));
            parts.extend(p.bullets.iter().filter(|c| c.is_exportable()).map(|c| c.text.clone()));
        }
    }
    if on("education") {
        for ed in content.education.iter().filter(|e| e.included) {
            parts.push(format!(
                "{} {} {}",
                ed.degree.clone().unwrap_or_default(),
                ed.field_of_study.clone().unwrap_or_default(),
                ed.institution
            ));
        }
    }
    if on("certifications") {
        for c in content.certifications.iter().filter(|c| c.included) {
            parts.push(c.name.clone());
        }
    }
    parts.join("\n")
}

fn term_in(text: &str, lower: &str, term: &str) -> bool {
    skills::mentions(text, lower, term) || contains_term(lower, &term.to_lowercase())
}

/// JD keyword coverage of the exportable resume text.
pub fn coverage(jd: &JdProfile, content: &ResumeContent, profile: &MasterProfile) -> Coverage {
    let resume = resume_text(content);
    let resume_lower = resume.to_lowercase();
    let index = profile.index();
    let profile_text: String = index.iter().map(|r| r.text.as_str()).collect::<Vec<_>>().join("\n");
    let profile_lower = profile_text.to_lowercase();

    let mut items: Vec<KeywordCoverage> = Vec::new();
    let mut push = |term: &str, importance: &str| {
        let term = term.trim();
        if term.is_empty() || items.iter().any(|i| i.term.eq_ignore_ascii_case(term)) {
            return;
        }
        items.push(KeywordCoverage {
            term: term.to_string(),
            importance: importance.to_string(),
            in_resume: term_in(&resume, &resume_lower, term),
            in_profile: term_in(&profile_text, &profile_lower, term),
        });
    };
    for t in &jd.required_skills {
        push(t, "required");
    }
    for t in &jd.preferred_skills {
        push(t, "preferred");
    }
    for t in jd.technologies.iter().chain(jd.keywords.iter()).take(40) {
        push(t, "keyword");
    }

    let count = |imp: &str, covered: bool| {
        items
            .iter()
            .filter(|i| i.importance == imp && (!covered || i.in_resume))
            .count()
    };
    let required_total = count("required", false);
    let required_covered = count("required", true);
    let preferred_total = count("preferred", false);
    let preferred_covered = count("preferred", true);
    let denominator = 2 * required_total + preferred_total;
    let score = if denominator == 0 {
        0
    } else {
        ((100 * (2 * required_covered + preferred_covered) + denominator / 2) / denominator).min(100) as u8
    };
    let missing_supported = items
        .iter()
        .filter(|i| !i.in_resume && i.in_profile)
        .map(|i| i.term.clone())
        .collect();
    let unsupported_requirements = items
        .iter()
        .filter(|i| i.importance == "required" && !i.in_profile)
        .map(|i| i.term.clone())
        .collect();
    Coverage {
        items,
        required_total,
        required_covered,
        preferred_total,
        preferred_covered,
        score,
        missing_supported,
        unsupported_requirements,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resume::profile::fixtures::{sample_profile, uuid};

    fn bullet(text: &str, ids: &[u128]) -> (ProposedClaim, Scope) {
        (
            ProposedClaim {
                text: text.into(),
                evidence_ids: ids.iter().map(|i| uuid(*i).to_string()).collect(),
                origin: "ai".into(),
                ..Default::default()
            },
            Scope::Bullet { record_id: uuid(10).to_string(), source_lines: vec![] },
        )
    }

    #[test]
    fn verbatim_claim_is_verified() {
        let p = sample_profile();
        let v = Validator::new(&p);
        let (c, s) = bullet("Reduced p99 latency of the ledger service by 40%", &[10]);
        let claim = v.claim(c, &s);
        assert_eq!(claim.status, ClaimStatus::Verified, "{:?}", claim.issues);
        assert_eq!(claim.evidence[0].kind, "experience");
        assert!(claim.evidence[0].excerpt.as_deref().unwrap().contains("40%"));
    }

    #[test]
    fn faithful_rewrite_is_rewritten() {
        let p = sample_profile();
        let v = Validator::new(&p);
        let (c, s) = bullet("Cut ledger service p99 latency by 40% through Rust performance work", &[10]);
        let claim = v.claim(c, &s);
        assert_eq!(claim.status, ClaimStatus::Rewritten, "{:?}", claim.issues);
        assert!(claim.included);
    }

    #[test]
    fn invented_metric_is_unsupported_and_excluded() {
        let p = sample_profile();
        let v = Validator::new(&p);
        let (c, s) = bullet("Reduced ledger latency by 65% for 3 million users", &[10]);
        let claim = v.claim(c, &s);
        assert_eq!(claim.status, ClaimStatus::Unsupported);
        assert!(!claim.included);
        assert!(claim.issues.iter().any(|i| i.contains("65")));
    }

    #[test]
    fn unknown_technology_is_unsupported() {
        let p = sample_profile();
        let v = Validator::new(&p);
        let (c, s) = bullet("Built payment APIs in Rust deployed on Kubernetes", &[10]);
        let claim = v.claim(c, &s);
        assert_eq!(claim.status, ClaimStatus::Unsupported);
        assert!(claim.issues.iter().any(|i| i.contains("Kubernetes")));
    }

    #[test]
    fn technology_from_another_record_needs_confirmation() {
        let p = sample_profile();
        let v = Validator::new(&p);
        // Docker is a saved skill but not mentioned in the PayCo experience.
        let (c, s) = bullet("Built payment APIs in Rust and packaged them with Docker", &[10]);
        let claim = v.claim(c, &s);
        assert_eq!(claim.status, ClaimStatus::NeedsConfirmation, "{:?}", claim.issues);
        assert!(claim.included);
    }

    #[test]
    fn exaggerated_ownership_needs_confirmation() {
        let p = sample_profile();
        let v = Validator::new(&p);
        let (c, s) = bullet("Led the migration of batch jobs from cron to Kafka consumers", &[10]);
        let claim = v.claim(c, &s);
        assert_eq!(claim.status, ClaimStatus::NeedsConfirmation);
        assert!(claim.issues.iter().any(|i| i.contains("led")));
    }

    #[test]
    fn claim_without_evidence_is_unsupported() {
        let p = sample_profile();
        let v = Validator::new(&p);
        let claim = v.claim(
            ProposedClaim { text: "Award-winning engineer".into(), evidence_ids: vec!["made-up".into()], ..Default::default() },
            &Scope::Summary,
        );
        assert_eq!(claim.status, ClaimStatus::Unsupported);
        assert!(claim.issues.iter().any(|i| i.contains("unknown record")));
    }

    #[test]
    fn years_of_experience_checked_against_history() {
        let p = sample_profile();
        let v = Validator::new(&p);
        let ok = v.claim(
            ProposedClaim { text: "Backend engineer with 5+ years of experience in Rust".into(), evidence_ids: vec![uuid(1).to_string()], ..Default::default() },
            &Scope::Summary,
        );
        assert_eq!(ok.status, ClaimStatus::Rewritten, "{:?}", ok.issues);
        let too_many = v.claim(
            ProposedClaim { text: "Backend engineer with 15 years of experience".into(), evidence_ids: vec![uuid(1).to_string()], ..Default::default() },
            &Scope::Summary,
        );
        assert_eq!(too_many.status, ClaimStatus::Unsupported);
    }

    #[test]
    fn user_edit_is_revalidated() {
        let p = sample_profile();
        let v = Validator::new(&p);
        let (c, s) = bullet("Reduced p99 latency of the ledger service by 40%", &[10]);
        let mut claim = v.claim(c, &s);
        let id = claim.id.clone();
        claim.text = "Reduced p99 latency of the ledger service by 90%".into();
        v.revalidate(&mut claim, &s);
        assert_eq!(claim.id, id);
        assert_eq!(claim.status, ClaimStatus::Unsupported);
        assert!(!claim.included);
        assert_eq!(claim.origin, "user");
    }
}
