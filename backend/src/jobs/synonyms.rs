//! Versioned title normalisation rules (docs/discovery/RANKING.md).
//!
//! Used **only** for relevance (does a job title match a wanted title?),
//! never for duplicate detection: two postings are never merged because
//! their titles are synonyms. Similar titles do not imply identical
//! responsibilities, so a synonym match ranks a job, it proves nothing.
//!
//! The rules are data in one place (no scattered hardcoded lists); bump
//! `RULES_VERSION` whenever they change. Users add their own synonyms per
//! search profile ("Alternative titles").

pub const RULES_VERSION: u16 = 1;

/// Phrases rewritten before word matching (lowercase, longest first).
const PHRASES: &[(&str, &str)] = &[
    ("software development engineer", "software engineer"),
    ("server-side", "backend"),
    ("server side", "backend"),
    ("back-end", "backend"),
    ("back end", "backend"),
    ("front-end", "frontend"),
    ("front end", "frontend"),
    ("full-stack", "fullstack"),
    ("full stack", "fullstack"),
    ("dev ops", "devops"),
    ("machine learning", "ml"),
    ("quality assurance", "qa"),
    ("site reliability", "sre"),
];

/// Single words mapped to a canonical word.
const WORDS: &[(&str, &str)] = &[
    ("sde", "software engineer"),
    ("swe", "software engineer"),
    ("developer", "engineer"),
    ("dev", "engineer"),
    ("programmer", "engineer"),
    ("sr", "senior"),
    ("jr", "junior"),
    ("mgr", "manager"),
];

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '+' || c == '#'))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// Canonical words of a title: lowercase, phrases rewritten, abbreviations
/// expanded, "developer" → "engineer". Seniority and level words are kept
/// (matching only needs every wanted word to be present).
pub fn canonical_words(title: &str) -> Vec<String> {
    let mut t = format!(" {} ", title.to_lowercase());
    for (from, to) in PHRASES {
        t = t.replace(from, to);
    }
    let mut out: Vec<String> = Vec::new();
    for w in words(&t) {
        let mapped = WORDS.iter().find(|(k, _)| *k == w).map(|(_, v)| v.to_string()).unwrap_or(w);
        for part in mapped.split(' ') {
            // "sde" → "software engineer" (two words).
            if !out.iter().any(|x| x == part) {
                out.push(part.to_string());
            }
        }
    }
    out
}

/// Every canonical word of `wanted` appears in the canonical words of
/// `job_title`.
pub fn title_matches(job_title: &str, wanted: &str) -> bool {
    let have = canonical_words(job_title);
    let want = canonical_words(wanted);
    !want.is_empty() && want.iter().all(|w| have.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requested_synonyms_match() {
        assert!(title_matches("SDE II", "Software Engineer"));
        assert!(title_matches("Software Developer", "Software Engineer"));
        assert!(title_matches("Server-side Engineer", "Backend Engineer"));
        assert!(title_matches("Java Backend Engineer", "Java Developer"));
        assert!(title_matches("Full Stack Developer", "Full-Stack Engineer"));
        assert!(title_matches("Sr. Backend Developer", "Senior Backend Engineer"));
    }

    #[test]
    fn different_roles_do_not_match() {
        assert!(!title_matches("Frontend Engineer", "Backend Engineer"));
        assert!(!title_matches("Java Developer", "Python Developer"));
        assert!(!title_matches("Engineering Manager", "Software Engineer"));
        assert!(!title_matches("Anything", ""));
    }

    #[test]
    fn rules_are_versioned() {
        assert!(RULES_VERSION >= 1);
    }
}
