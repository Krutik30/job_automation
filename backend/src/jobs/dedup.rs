//! Conservative duplicate and repost detection for discovered postings.
//!
//! Rules (see `docs/ai/job-intelligence.md`):
//! - Same source + same source id → the same posting (handled by the caller).
//! - Same normalized posting/application URL → duplicate (`same_url`).
//! - Same company + title fingerprint AND compatible location AND both
//!   descriptions substantial (300+ chars) AND near-identical text (word
//!   bigram Jaccard ≥ 0.85) → duplicate (`same_content`); from the *same*
//!   source with a different id it is treated as a repost instead.
//! - Anything less certain (e.g. same title and company only) stays separate.
//!   Titles alone never merge jobs.

use chrono::NaiveDate;
use std::collections::HashSet;

use super::freshness::REPOST_MIN_GAP_DAYS;

pub const SIMILARITY_THRESHOLD: f32 = 0.85;
pub const MIN_DESCRIPTION_CHARS: usize = 300;
/// An incoming description shorter than this share of the stored one is
/// treated as an incomplete copy and does not replace it.
pub const MIN_REPLACEMENT_RATIO: f32 = 0.6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Match {
    SameUrl,
    SameContent,
    /// Same employer and the same employer requisition id.
    SameRequisition,
}

impl Match {
    pub fn reason(self) -> &'static str {
        match self {
            Match::SameUrl => "same_url",
            Match::SameContent => "same_content",
            Match::SameRequisition => "same_requisition",
        }
    }
}

/// The fields of a posting that matter for duplicate detection.
#[derive(Debug, Clone, Copy)]
pub struct Posting<'a> {
    pub fingerprint: &'a str,
    pub url_normalized: Option<&'a str>,
    pub location: Option<&'a str>,
    pub description: &'a str,
    /// Employer requisition / job-req id when the source provides one.
    pub requisition: Option<&'a str>,
}

fn company_of(fingerprint: &str) -> &str {
    fingerprint.split('|').next().unwrap_or("")
}

/// Both postings carry a requisition id: Some(true) same, Some(false)
/// different (different requisitions are different vacancies), None unknown.
pub fn same_requisition(a: &Posting<'_>, b: &Posting<'_>) -> Option<bool> {
    match (a.requisition.map(str::trim).filter(|r| !r.is_empty()), b.requisition.map(str::trim).filter(|r| !r.is_empty())) {
        (Some(x), Some(y)) => Some(x.eq_ignore_ascii_case(y)),
        _ => None,
    }
}

fn bigrams(text: &str) -> HashSet<String> {
    let words: Vec<String> = text
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();
    words.windows(2).map(|w| format!("{} {}", w[0], w[1])).collect()
}

/// Jaccard similarity of word bigrams (0.0-1.0).
pub fn similarity(a: &str, b: &str) -> f32 {
    let (a, b) = (bigrams(a), bigrams(b));
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let shared = a.intersection(&b).count();
    let union = a.union(&b).count();
    shared as f32 / union as f32
}

fn norm_location(value: &str) -> String {
    value
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Unknown locations are compatible; known ones must be equal, contain one
/// another, or both be remote.
pub fn locations_compatible(a: Option<&str>, b: Option<&str>) -> bool {
    let (Some(a), Some(b)) = (a, b) else { return true };
    let (a, b) = (norm_location(a), norm_location(b));
    if a.is_empty() || b.is_empty() || a == b || a.contains(&b) || b.contains(&a) {
        return true;
    }
    a.split(' ').any(|w| w == "remote") && b.split(' ').any(|w| w == "remote")
}

/// Is `incoming` confidently the same job as `existing`?
pub fn classify(incoming: &Posting<'_>, existing: &Posting<'_>) -> Option<Match> {
    if let (Some(a), Some(b)) = (incoming.url_normalized, existing.url_normalized) {
        if !a.is_empty() && a == b {
            return Some(Match::SameUrl);
        }
    }
    let company = company_of(incoming.fingerprint);
    let same_employer = !company.is_empty() && company == company_of(existing.fingerprint);
    match same_requisition(incoming, existing) {
        Some(true) if same_employer => return Some(Match::SameRequisition),
        // Different requisition ids at the same employer: separate vacancies.
        Some(false) if same_employer => return None,
        _ => {}
    }
    let substantial = incoming.description.trim().chars().count() >= MIN_DESCRIPTION_CHARS
        && existing.description.trim().chars().count() >= MIN_DESCRIPTION_CHARS;
    if incoming.fingerprint == existing.fingerprint
        && !incoming.fingerprint.trim_matches('|').is_empty()
        && locations_compatible(incoming.location, existing.location)
        && substantial
        && similarity(incoming.description, existing.description) >= SIMILARITY_THRESHOLD
    {
        return Some(Match::SameContent);
    }
    None
}

/// Similarity at or above which a same-company, same-title posting with a
/// compatible location is offered as a *possible* duplicate.
pub const PROBABLE_THRESHOLD: f32 = 0.5;

/// Level 4 (probable duplicate): never merged automatically. Returns a
/// score (0-1) and the reasons when `incoming` may be the same vacancy as
/// `existing` but `classify` was not certain:
/// - same company + title fingerprint (strong identity) and compatible
///   location are required — the same title in another city is a separate
///   vacancy;
/// - descriptions similar (≥ `PROBABLE_THRESHOLD`) but below the merge
///   threshold, or too short to compare.
///
/// Substantial, clearly different descriptions return `None`: a company may
/// have several genuine openings with the same title.
pub fn probable(incoming: &Posting<'_>, existing: &Posting<'_>) -> Option<(f32, Vec<&'static str>)> {
    if incoming.fingerprint != existing.fingerprint
        || incoming.fingerprint.trim_matches('|').is_empty()
        || !locations_compatible(incoming.location, existing.location)
        || same_requisition(incoming, existing) == Some(false)
        || classify(incoming, existing).is_some()
    {
        return None;
    }
    let mut reasons = vec!["same company and title", "compatible location"];
    let short = incoming.description.trim().chars().count() < MIN_DESCRIPTION_CHARS
        || existing.description.trim().chars().count() < MIN_DESCRIPTION_CHARS;
    let sim = similarity(incoming.description, existing.description);
    if short {
        reasons.push("description too short to compare");
        Some((0.5 + 0.3 * sim, reasons))
    } else if sim >= PROBABLE_THRESHOLD {
        reasons.push("similar description");
        Some((0.5 + 0.5 * sim, reasons))
    } else {
        None
    }
}

/// Keep the stored description when the incoming one is empty or much
/// shorter (an incomplete copy).
pub fn keep_existing_description(existing: &str, incoming: &str) -> bool {
    let existing_len = existing.trim().chars().count();
    let incoming_len = incoming.trim().chars().count();
    if incoming_len == 0 {
        return true;
    }
    if existing_len == 0 {
        return false;
    }
    (incoming_len as f32) < existing_len as f32 * MIN_REPLACEMENT_RATIO
}

/// The source posting date moved forward enough to call it a repost.
/// Missing dates never count (no date is ever invented).
pub fn is_repost_date(previous: Option<NaiveDate>, current: Option<NaiveDate>) -> bool {
    match (previous, current) {
        (Some(prev), Some(cur)) => (cur - prev).num_days() >= REPOST_MIN_GAP_DAYS,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn long(text: &str) -> String {
        format!("{text} ").repeat(40)
    }

    fn posting<'a>(fp: &'a str, url: Option<&'a str>, loc: Option<&'a str>, desc: &'a str) -> Posting<'a> {
        Posting { fingerprint: fp, url_normalized: url, location: loc, description: desc, requisition: None }
    }

    #[test]
    fn same_url_is_a_duplicate() {
        let a = posting("acme|engineer", Some("https://acme.com/jobs/1"), None, "");
        let b = posting("other|role", Some("https://acme.com/jobs/1"), None, "");
        assert_eq!(classify(&a, &b), Some(Match::SameUrl));
    }

    #[test]
    fn title_and_company_alone_never_merge() {
        let d1 = long("Build payment services in Rust for merchants");
        let d2 = long("Lead the mobile team shipping iOS and Android apps");
        let a = posting("acme|software engineer", None, Some("Pune"), &d1);
        let b = posting("acme|software engineer", None, Some("Pune"), &d2);
        assert_eq!(classify(&a, &b), None);
        // Short descriptions are uncertain even when identical.
        let c = posting("acme|software engineer", None, None, "Build things");
        assert_eq!(classify(&c, &c), None);
    }

    #[test]
    fn same_content_needs_compatible_location() {
        let d = long("Build payment services in Rust for merchants across India");
        let a = posting("acme|backend engineer", None, Some("Bengaluru, India"), &d);
        let b = posting("acme|backend engineer", None, Some("Bengaluru"), &d);
        assert_eq!(classify(&a, &b), Some(Match::SameContent));
        let c = posting("acme|backend engineer", None, Some("Berlin, Germany"), &d);
        assert_eq!(classify(&a, &c), None);
        assert!(locations_compatible(Some("Remote - India"), Some("Remote (Worldwide)")));
    }

    #[test]
    fn probable_duplicates_are_suggested_not_merged() {
        let d1 = long("Build payment services in Rust for merchants across India today");
        // Same posting, lightly edited: similar but under the merge threshold.
        let d2 = format!("{} Also on-call duties and hiring. Benefits include insurance and learning budget.", long("Build payment services in Rust for merchants across India"))
            .replace("today", "now");
        let a = posting("acme|backend engineer", None, Some("Pune"), &d1);
        let b = posting("acme|backend engineer", None, Some("Pune"), &d2);
        if classify(&a, &b).is_none() {
            let (score, reasons) = probable(&a, &b).expect("similar same-title posting is a candidate");
            assert!(score >= 0.5 && reasons.contains(&"same company and title"));
        }
        // Genuinely different vacancies with the same title: no candidate.
        let other = long("Lead the mobile team shipping iOS and Android apps");
        assert!(probable(&a, &posting("acme|backend engineer", None, Some("Pune"), &other)).is_none());
        // Same title in another city: separate vacancy.
        assert!(probable(&a, &posting("acme|backend engineer", None, Some("Berlin, Germany"), &d1)).is_none());
        // Short descriptions: uncertain, offered for review.
        let s1 = posting("acme|backend engineer", None, None, "Rust role");
        let s2 = posting("acme|backend engineer", None, None, "Backend role");
        assert!(probable(&s1, &s2).unwrap().1.contains(&"description too short to compare"));
        // Certain duplicates are handled by `classify`, not here.
        assert!(probable(&a, &a).is_none());
    }

    #[test]
    fn requisition_ids_decide_when_present() {
        let d = long("Build payment services in Rust for merchants across India");
        let mut a = posting("acme|backend engineer", None, Some("Pune"), &d);
        let mut b = posting("acme|backend engineer", None, Some("Pune"), &d);
        a.requisition = Some("REQ-1");
        b.requisition = Some("REQ-2");
        // Identical text but different requisitions: separate vacancies.
        assert_eq!(classify(&a, &b), None);
        assert!(probable(&a, &b).is_none());
        b.requisition = Some("req-1");
        assert_eq!(classify(&a, &b), Some(Match::SameRequisition));
        // Same requisition at another employer proves nothing.
        let c = Posting { fingerprint: "other|backend engineer", requisition: Some("REQ-1"), ..a };
        assert_ne!(classify(&a, &c), Some(Match::SameRequisition));
    }

    #[test]
    fn incomplete_descriptions_do_not_replace_complete_ones() {
        let full = "x".repeat(2000);
        assert!(keep_existing_description(&full, ""));
        assert!(keep_existing_description(&full, &"x".repeat(300)));
        assert!(!keep_existing_description(&full, &"x".repeat(1900)));
        assert!(!keep_existing_description("", "new text"));
    }

    #[test]
    fn repost_dates_are_conservative() {
        let d = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok();
        assert!(is_repost_date(d("2026-10-01"), d("2026-11-01")));
        assert!(!is_repost_date(d("2026-10-01"), d("2026-10-03")));
        assert!(!is_repost_date(None, d("2026-11-01")));
        assert!(!is_repost_date(d("2026-11-01"), None));
    }
}
