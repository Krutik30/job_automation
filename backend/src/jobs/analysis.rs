//! Job description analysis: shared result types and the deterministic
//! rules-based analyzer (always available, no external services).

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::LazyLock};

use super::{Job, skills, text::{contains_term, truncate}};

// ---------------------------------------------------------------------------
// Result types (shared by rules engine and AI engine)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ExperienceRequirement {
    pub min_years: Option<f32>,
    pub max_years: Option<f32>,
    pub statements: Vec<String>,
}

/// Structured job description analysis.
///
/// Top-level fields are the *effective* values used by Job Fit and the UI.
/// They come from deterministic rules over the posting text; when Ollama
/// ran, validated AI additions are merged in and every AI contribution is
/// also listed separately in [`JdAnalysis::ai`] so facts and interpretations
/// stay distinguishable. Absent information stays `None` / empty.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct JdAnalysis {
    pub summary: String,
    pub required_skills: Vec<String>,
    pub preferred_skills: Vec<String>,
    pub technologies: Vec<String>,
    pub experience: ExperienceRequirement,
    pub responsibilities: Vec<String>,
    /// Lines mentioning degrees or certifications (verbatim from the posting).
    pub qualifications: Vec<String>,
    pub keywords: Vec<String>,
    pub location: Option<String>,
    /// remote | hybrid | onsite | unknown
    pub work_arrangement: String,
    /// intern | junior | mid | senior | lead | staff | principal | manager | director | not_specified
    pub seniority: String,
    pub employment_type: Option<String>,
    /// Only when explicitly stated (saved salary field or verbatim posting text).
    pub salary: Option<String>,
    pub concerns: Vec<String>,

    // --- Milestone 2 additions (absent in older stored analyses) -----------
    /// Job title as saved.
    pub title: String,
    /// Industry / domain keywords found in the posting text.
    pub domains: Vec<String>,
    /// Education requirement lines (verbatim).
    pub education: Vec<String>,
    /// Certification requirement lines (verbatim).
    pub certifications: Vec<String>,
    /// Unclear or contradictory points.
    pub ambiguities: Vec<String>,
    /// rules | ai_assisted
    pub method: String,
    /// Where each required/preferred skill came from.
    pub skill_sources: Vec<SkillSource>,
    /// What Ollama contributed (interpretations), when it ran.
    pub ai: Option<AiJdNotes>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SkillSource {
    pub skill: String,
    /// required | preferred
    pub importance: String,
    /// rules | ai | both
    pub source: String,
}

/// Ollama's contribution to a JD analysis. Everything here is an AI
/// interpretation of the posting; values that were merged into the
/// effective analysis were first checked against the posting text.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AiJdNotes {
    pub provider: String,
    pub model: String,
    pub prompt_version: String,
    pub summary: String,
    pub seniority: String,
    pub domain: Option<String>,
    pub required_skills: Vec<String>,
    pub preferred_skills: Vec<String>,
    pub responsibilities: Vec<String>,
    pub education: Vec<String>,
    pub certifications: Vec<String>,
    pub required_years: Option<f32>,
    pub concerns: Vec<String>,
    pub ambiguities: Vec<String>,
    /// Effective fields that use an AI value (e.g. "seniority", "skill: Kafka").
    pub accepted: Vec<String>,
    /// AI claims dropped because they could not be found in the posting.
    pub rejected: Vec<String>,
    /// True when the stored AI extraction was reused (same posting text,
    /// model and prompt version) and only the fit was recomputed.
    pub reused: bool,
}

/// Reference to a saved career record that supports a claim.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct EvidenceRef {
    /// skill | experience | project | education | certification | evidence | profile
    pub kind: String,
    pub id: Option<String>,
    pub label: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SkillMatch {
    pub skill: String,
    /// required | preferred
    pub importance: String,
    pub note: String,
    pub evidence: Vec<EvidenceRef>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SkillGap {
    pub skill: String,
    pub importance: String,
    pub note: String,
    /// Related skills the candidate does have (transferable, not a match).
    pub transferable_from: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RelevantItem {
    pub kind: String,
    pub id: Option<String>,
    pub label: String,
    pub why: String,
    pub matched_terms: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FitAnalysis {
    pub score: Option<u8>,
    /// strong_fit | good_fit | stretch | weak_fit | insufficient_profile
    pub label: String,
    pub summary: String,
    pub reasoning: Vec<String>,
    pub strong_matches: Vec<SkillMatch>,
    pub partial_matches: Vec<SkillMatch>,
    pub missing_skills: Vec<SkillGap>,
    pub relevant_experience: Vec<RelevantItem>,
    pub weaknesses: Vec<String>,
    pub questions: Vec<String>,
    pub candidate_years: Option<f32>,
    pub candidate_seniority: Option<String>,

    // --- Milestone 2: transparent Job Fit Score (absent in older rows) -----
    /// Scoring method id, e.g. "job-fit-v2" (deterministic; no LLM score).
    pub method: String,
    /// Weighted components; `score: None` = not assessed (excluded).
    pub components: Vec<FitComponent>,
    /// One entry per required/preferred skill.
    pub skills: Vec<SkillAssessment>,
    /// Sum of the weights that could be assessed (0-100).
    pub assessed_weight: u32,
    /// high | medium | low, from `assessed_weight`.
    pub confidence: String,
    pub disclaimer: String,
    // --- matching v3: kept separate from the score (absent in older rows) ---
    /// Share of *required* skills with strong evidence (0-1); `None` when
    /// the posting lists no required skills. Not a hiring probability.
    pub evidence_coverage: Option<f32>,
    /// Dimensions of the posting the rules could not resolve
    /// ("experience: …"). Explains uncertainty; never lowers the score.
    pub uncertainty: Vec<String>,
}

/// One weighted part of the Job Fit Score.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FitComponent {
    /// required_skills | preferred_skills | experience | title | responsibilities | domain | seniority
    pub key: String,
    pub label: String,
    /// Percent weight before renormalization.
    pub weight: u32,
    /// 0-100, or `None` when it could not be assessed.
    pub score: Option<u8>,
    /// match | partial | does_not_match | not_evidenced | not_assessed
    pub status: String,
    pub detail: String,
    pub evidence: Vec<EvidenceRef>,
    /// Item-level detail (e.g. each responsibility and the record covering it).
    pub items: Vec<FitItem>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FitItem {
    pub text: String,
    /// match | partial | not_evidenced
    pub status: String,
    pub matched_terms: Vec<String>,
    pub evidence: Vec<EvidenceRef>,
}

/// How one JD skill relates to the saved career evidence.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SkillAssessment {
    pub skill: String,
    /// required | preferred
    pub importance: String,
    /// demonstrated  used in a saved work experience or project
    /// partial       listed in skills / certification / education / evidence only
    /// learning      only listed as beginner or marked learning/interested
    /// not_evidenced no saved record mentions it (not the same as lacking it)
    pub status: String,
    /// Credit used in the score: 1.0, 0.5 or 0.0.
    pub credit: f32,
    pub note: String,
    pub evidence: Vec<EvidenceRef>,
    /// Related skills you have (transferable; never counted as a match).
    pub related: Vec<String>,
    /// Evidence class (matching v3): strong | partial | transferable |
    /// learning | missing | unverified. Explains `status`; never changes the
    /// credit. Absent in older stored analyses.
    pub evidence_class: String,
}

/// Evidence class of one assessment (deterministic).
pub fn evidence_class(status: &str, related: &[String]) -> &'static str {
    match status {
        "demonstrated" => "strong",
        "partial" => "partial",
        "learning" => "learning",
        "not_evidenced" if !related.is_empty() => "transferable",
        "not_evidenced" => "missing",
        _ => "unverified",
    }
}

pub fn label_for_score(score: u8) -> &'static str {
    match score {
        75..=100 => "strong_fit",
        55..=74 => "good_fit",
        35..=54 => "stretch",
        _ => "weak_fit",
    }
}

pub fn label_text(label: &str) -> &'static str {
    match label {
        "strong_fit" => "Strong fit",
        "good_fit" => "Good fit",
        "stretch" => "Stretch",
        "weak_fit" => "Weak fit",
        _ => "Insufficient profile data",
    }
}

// ---------------------------------------------------------------------------
// Sections
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Intro,
    About,
    Responsibilities,
    Required,
    Preferred,
    Benefits,
}

const PREFERRED_HEADINGS: &[&str] = &[
    "nice to have", "nice-to-have", "preferred", "bonus", "good to have", "pluses", "desirable",
    "would be great", "extra credit", "a plus", "added advantage", "great to have",
];
const REQUIRED_HEADINGS: &[&str] = &[
    "requirement", "qualification", "must have", "must-have", "what you'll need",
    "what you will need", "what you need", "looking for", "who you are", "you have",
    "you bring", "what you bring", "skills", "experience", "about you", "your profile",
    "eligibility", "competenc", "you should have", "you'll have", "ideal candidate",
    "desired profile", "candidate profile",
];
const RESPONSIBILITY_HEADINGS: &[&str] = &[
    "responsibilit", "what you'll do", "what you will do", "what you'll be doing",
    "the role", "your role", "role overview", "day to day", "day-to-day", "duties",
    "your impact", "what you'll work on", "key result", "in this role", "job description",
    "the opportunity", "your mission", "what you will be doing", "role description",
];
const BENEFIT_HEADINGS: &[&str] = &[
    "benefit", "perks", "what we offer", "compensation", "why join", "why you'll love",
    "salary", "pay range", "total rewards", "we offer", "what's in it for you",
];
const ABOUT_HEADINGS: &[&str] = &[
    "about us", "about the company", "who we are", "our mission", "about the team",
    "company overview", "our story", "about ", "equal opportunity", "eeo",
];

fn strip_bullet(line: &str) -> (bool, String) {
    let trimmed = line.trim();
    let mut chars = trimmed.chars();
    match chars.next() {
        Some('•' | '-' | '*' | '·' | '–' | '—' | '▪' | '●' | '◦' | '‣' | '✓' | '✔') => {
            (true, chars.as_str().trim().to_string())
        }
        Some(c) if c.is_ascii_digit() => {
            let rest = trimmed.trim_start_matches(|ch: char| ch.is_ascii_digit());
            if let Some(stripped) = rest.strip_prefix('.').or_else(|| rest.strip_prefix(')')) {
                if stripped.starts_with(' ') {
                    return (true, stripped.trim().to_string());
                }
            }
            (false, trimmed.to_string())
        }
        _ => (false, trimmed.to_string()),
    }
}

fn classify_heading(line: &str) -> Option<Section> {
    let (is_bullet, content) = strip_bullet(line);
    if is_bullet {
        return None;
    }
    let lower = content.to_lowercase();
    let ends_colon = lower.ends_with(':');
    let words = lower.split_whitespace().count();
    let has_digit = lower.chars().any(|c| c.is_ascii_digit());

    if lower.chars().count() > 80 || (!ends_colon && (words > 7 || has_digit)) {
        return None;
    }
    let lower = lower.trim_end_matches(':').trim();

    let any = |keys: &[&str]| keys.iter().any(|k| lower.contains(k));

    if any(PREFERRED_HEADINGS) {
        Some(Section::Preferred)
    } else if any(RESPONSIBILITY_HEADINGS) {
        Some(Section::Responsibilities)
    } else if any(REQUIRED_HEADINGS) {
        Some(Section::Required)
    } else if any(BENEFIT_HEADINGS) {
        Some(Section::Benefits)
    } else if any(ABOUT_HEADINGS) {
        Some(Section::About)
    } else {
        None
    }
}

struct Line {
    section: Section,
    text: String,
    lower: String,
}

fn split_lines(description: &str) -> (Vec<Line>, bool) {
    let mut section = Section::Intro;
    let mut lines = Vec::new();
    let mut has_required_section = false;

    for raw in description.lines() {
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        if let Some(next) = classify_heading(raw) {
            section = next;
            if next == Section::Required {
                has_required_section = true;
            }
            // Headings like "Requirements: 5+ years of Rust" carry content too.
            if let Some((_, rest)) = raw.split_once(':') {
                let rest = rest.trim();
                if rest.len() > 3 {
                    lines.push(Line { section, text: rest.to_string(), lower: rest.to_lowercase() });
                }
            } else if !skills::detect(raw, &[]).is_empty() {
                // Short lines such as "Experience with Kafka" look like headings
                // but still carry a requirement.
                lines.push(Line { section, text: raw.to_string(), lower: raw.to_lowercase() });
            }
            continue;
        }
        let (_, text) = strip_bullet(raw);
        if text.is_empty() {
            continue;
        }
        lines.push(Line { section, lower: text.to_lowercase(), text });
    }

    (lines, has_required_section)
}

const PREFERRED_MARKERS: &[&str] = &[
    "nice to have", "nice-to-have", "preferred", "a plus", "is a plus", "bonus", "ideally",
    "good to have", "desirable", "advantage", "familiarity with", "exposure to", "not required",
    "would be great", "huge plus",
];
const REQUIRED_MARKERS: &[&str] = &[
    "must", "required", "requirement", "strong", "proficien", "expert", "solid", "deep ",
    "extensive", "years of", "hands-on", "experience with", "experience in", "expertise",
    "knowledge of", "working knowledge", "mastery",
];

const ACTION_VERBS: &[&str] = &[
    "build", "design", "develop", "lead", "own", "collaborate", "work ", "drive", "implement",
    "maintain", "partner", "write", "create", "manage", "deliver", "architect", "mentor",
    "improve", "support", "ensure", "participate", "contribute", "define", "help", "analyze",
    "optimize", "troubleshoot", "review", "translate", "you will", "you'll", "establish",
    "scale", "ship", "champion", "coordinate", "research", "evaluate", "monitor", "automate",
];

// ---------------------------------------------------------------------------
// Regexes
// ---------------------------------------------------------------------------

static YEARS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(\d{1,2}(?:\.\d)?)\s*(?:\+|plus)?\s*(?:(?:-|–|to)\s*(\d{1,2})\s*\+?)?\s*(?:years?|yrs?)",
    )
    .expect("valid regex")
});

static WORD_YEARS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(one|two|three|four|five|six|seven|eight|nine|ten|twelve|fifteen)\b\s*(?:\(\d+\))?\s*\+?\s*(?:or more\s+)?(?:years?|yrs?)",
    )
    .expect("valid regex")
});

static SALARY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:[$£€₹]|\b(?:usd|eur|gbp|inr|cad|aud|rs\.?)\s?)\s?\d[\d,]*(?:\.\d+)?\s?(?:k|lpa|lakhs?|l|m)?\b(?:\s?(?:-|–|to)\s?(?:[$£€₹]|(?:usd|eur|gbp|inr|cad|aud|rs\.?)\s?)?\s?\d[\d,]*(?:\.\d+)?\s?(?:k|lpa|lakhs?|l|m)?\b)?(?:\s?(?:per|/|a)\s?(?:year|yr|annum|hour|hr|month))?|\b\d{1,3}(?:\.\d)?\s?(?:-|–|to)\s?\d{1,3}(?:\.\d)?\s?(?:lpa|lakhs?)\b",
    )
    .expect("valid regex")
});

fn word_number(word: &str) -> Option<f32> {
    Some(match word.to_lowercase().as_str() {
        "one" => 1.0,
        "two" => 2.0,
        "three" => 3.0,
        "four" => 4.0,
        "five" => 5.0,
        "six" => 6.0,
        "seven" => 7.0,
        "eight" => 8.0,
        "nine" => 9.0,
        "ten" => 10.0,
        "twelve" => 12.0,
        "fifteen" => 15.0,
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// Seniority
// ---------------------------------------------------------------------------

pub fn seniority_rank(level: &str) -> Option<i32> {
    Some(match level {
        "intern" => 0,
        "junior" => 1,
        "mid" => 2,
        "senior" => 3,
        "lead" | "staff" | "manager" => 4,
        "principal" => 5,
        "director" => 6,
        _ => return None,
    })
}

/// Detect seniority from a job title (and optional min years fallback).
pub fn detect_seniority(title: &str, min_years: Option<f32>) -> String {
    let t = format!(" {} ", title.to_lowercase().replace([',', '(', ')', '/', '-'], " "));
    let has = |k: &str| t.contains(k);

    let level = if has(" intern ") || has(" internship ") || has(" co op ") {
        "intern"
    } else if has(" director ") || has(" head of ") || has(" vp ") || has(" vice president ") {
        "director"
    } else if has(" principal ") || has(" distinguished ") || has(" fellow ") {
        "principal"
    } else if has(" staff ") {
        "staff"
    } else if has(" manager ")
        && (has(" engineering ") || has(" engineer ") || has(" development ") || has(" software "))
    {
        "manager"
    } else if has(" lead ") || has(" tech lead ") || has(" architect ") {
        "lead"
    } else if has(" senior ") || has(" sr ") || has(" sr. ") || has(" iii ") || has(" iv ") {
        "senior"
    } else if has(" junior ")
        || has(" jr ")
        || has(" jr. ")
        || has(" entry ")
        || has(" graduate ")
        || has(" trainee ")
        || has(" fresher ")
        || has(" associate ")
        || t.trim_end().ends_with(" i")
    {
        "junior"
    } else if has(" ii ") || has(" mid ") || has(" intermediate ") {
        "mid"
    } else {
        match min_years {
            Some(y) if y < 2.0 => "junior",
            Some(y) if y < 5.0 => "mid",
            Some(y) if y < 8.0 => "senior",
            Some(_) => "lead",
            None => "not_specified",
        }
    };
    level.to_string()
}

/// Seniority stated in the posting text when the title and years say
/// nothing ("entry-level", "freshers welcome", "senior-level role").
/// `lower` must be lowercase.
pub fn seniority_from_text(lower: &str) -> Option<String> {
    const PHRASES: &[(&str, &[&str])] = &[
        ("intern", &["internship", "intern position"]),
        ("junior", &["entry-level", "entry level", "freshers", "fresher", "new grad", "graduate program", "early career", "early-career", "sde-1", "sde 1", "sde i "]),
        ("mid", &["mid-level", "mid level", "sde-2", "sde 2", "sde ii "]),
        ("senior", &["senior-level", "senior level", "sde-3", "sde 3", "sde iii "]),
        ("lead", &["tech lead", "technical lead", "team lead"]),
    ];
    PHRASES
        .iter()
        .find(|(_, keys)| keys.iter().any(|k| lower.contains(k)))
        .map(|(level, _)| level.to_string())
}

// ---------------------------------------------------------------------------
// Keywords
// ---------------------------------------------------------------------------

const STOPWORDS: &[&str] = &[
    "about", "above", "across", "after", "again", "against", "also", "among", "and", "any",
    "are", "around", "based", "because", "been", "before", "being", "below", "between", "both",
    "but", "can", "could", "did", "does", "doing", "down", "during", "each", "either", "etc",
    "ever", "every", "few", "for", "from", "further", "had", "has", "have", "having", "help",
    "here", "how", "including", "into", "its", "itself", "just", "like", "make", "many", "may",
    "more", "most", "much", "must", "need", "needs", "new", "not", "now", "off", "once",
    "only", "other", "our", "ours", "out", "over", "own", "part", "per", "role", "same",
    "should", "some", "such", "than", "that", "the", "their", "them", "then", "there",
    "these", "they", "this", "those", "through", "under", "until", "upon", "very", "want",
    "was", "well", "were", "what", "when", "where", "which", "while", "who", "whom", "why",
    "will", "with", "within", "without", "work", "working", "would", "you", "your", "yours",
    "able", "ability", "join", "team", "teams", "company", "candidate", "candidates", "looking",
    "strong", "experience", "years", "year", "skills", "including", "across", "using", "use",
    "great", "good", "best", "plus", "preferred", "required", "requirements", "responsibilities",
    "opportunity", "opportunities", "please", "apply", "applicants", "equal", "employer",
    "status", "regard", "without", "location", "benefits", "salary", "offer", "people",
    "world", "every", "day", "all", "one", "two", "who", "get", "take", "within", "ensure",
    "provide", "support", "understanding", "knowledge", "environment", "time", "high",
    "highly", "level", "excellent", "related", "relevant", "similar", "other", "following",
    "us", "we", "an", "a", "of", "to", "in", "on", "or", "is", "be", "as", "at", "by", "it",
    "if", "so", "do", "up", "no", "yes", "end", "full", "key", "across", "build", "building",
];

/// Crude stem so "designing", "designed" and "designs" compare equal.
pub fn stem(word: &str) -> String {
    let w = word.to_lowercase();
    for suffix in ["ing", "ed", "es", "s"] {
        if w.chars().count() > suffix.len() + 4 {
            if let Some(base) = w.strip_suffix(suffix) {
                return base.to_string();
            }
        }
    }
    w
}

/// Distinct, stemmed, meaningful words (length >= 4, not stopwords).
/// Used for responsibility and title overlap in Job Fit.
pub fn significant_terms(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for token in tokenize(text) {
        if token.chars().count() < 4 || STOPWORDS.contains(&token.as_str()) || ACTION_FILLER.contains(&token.as_str()) {
            continue;
        }
        let s = stem(&token);
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

/// Generic verbs that say nothing about the work itself.
const ACTION_FILLER: &[&str] = &[
    "collaborate", "collaborating", "partner", "partnering", "contribute", "contributing",
    "participate", "participating", "responsible", "closely", "various", "multiple", "other",
    "ensuring", "drive", "driving", "deliver", "delivering", "maintain", "maintaining",
];

fn tokenize(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '+' || c == '#'))
        .filter(|w| w.len() >= 3 && !w.chars().all(|c| c.is_ascii_digit()))
        .map(str::to_string)
        .collect()
}

fn extract_keywords(description: &str, skills_found: &[String]) -> Vec<String> {
    let mut keywords: Vec<String> = skills_found.iter().take(15).cloned().collect();
    let skill_lower: Vec<String> = skills_found.iter().map(|s| s.to_lowercase()).collect();
    let tokens = tokenize(description);

    let mut bigrams: HashMap<String, usize> = HashMap::new();
    for pair in tokens.windows(2) {
        if STOPWORDS.contains(&pair[0].as_str()) || STOPWORDS.contains(&pair[1].as_str()) {
            continue;
        }
        *bigrams.entry(format!("{} {}", pair[0], pair[1])).or_default() += 1;
    }
    let mut bigram_list: Vec<(String, usize)> =
        bigrams.into_iter().filter(|(_, c)| *c >= 2).collect();
    bigram_list.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));

    let mut unigrams: HashMap<String, usize> = HashMap::new();
    for token in &tokens {
        if token.len() >= 4 && !STOPWORDS.contains(&token.as_str()) {
            *unigrams.entry(token.clone()).or_default() += 1;
        }
    }
    let mut unigram_list: Vec<(String, usize)> =
        unigrams.into_iter().filter(|(_, c)| *c >= 3).collect();
    unigram_list.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));

    let push = |keywords: &mut Vec<String>, term: String| {
        let lower = term.to_lowercase();
        let already = keywords.iter().any(|k| {
            let k = k.to_lowercase();
            k == lower || k.contains(&lower) || lower.contains(&k)
        });
        if !already && !skill_lower.contains(&lower) {
            keywords.push(term);
        }
    };

    for (term, _) in bigram_list.into_iter().take(8) {
        push(&mut keywords, term);
    }
    for (term, _) in unigram_list.into_iter().take(10) {
        push(&mut keywords, term);
    }

    keywords.truncate(28);
    keywords
}

// ---------------------------------------------------------------------------
// Domains
// ---------------------------------------------------------------------------

/// Industry / domain → phrases that identify it. Deliberately specific:
/// generic words ("security", "media", "data") are not used.
pub const DOMAINS: &[(&str, &[&str])] = &[
    ("Healthcare", &["healthcare", "health care", "healthtech", "health tech", "clinical", "hospital", "patient", "ehr", "emr", "hipaa", "medical", "pharma", "life sciences"]),
    ("Fintech / Financial services", &["fintech", "payments", "banking", "lending", "financial services", "trading", "wealth management", "capital markets", "neobank"]),
    ("Insurance", &["insurance", "insurtech"]),
    ("E-commerce / Retail", &["e-commerce", "ecommerce", "online retail", "retail", "marketplace"]),
    ("Education", &["edtech", "education technology", "e-learning", "elearning", "learning management"]),
    ("Logistics / Supply chain", &["logistics", "supply chain", "warehouse", "fleet management", "shipping"]),
    ("Travel / Hospitality", &["travel", "hospitality", "airline", "booking platform"]),
    ("Telecom", &["telecom", "telecommunications", "5g", "network operator"]),
    ("Advertising / Marketing tech", &["adtech", "ad tech", "martech", "programmatic advertising"]),
    ("Cybersecurity", &["cybersecurity", "cyber security", "information security", "infosec", "threat detection", "security operations"]),
    ("Gaming", &["gaming", "game studio", "game development"]),
    ("Real estate / Proptech", &["proptech", "real estate"]),
    ("Energy / Climate", &["renewable energy", "climate tech", "cleantech", "energy sector", "utilities"]),
    ("Automotive / Mobility", &["automotive", "mobility", "electric vehicle"]),
    ("Government / Public sector", &["government", "public sector", "govtech"]),
    ("HR tech", &["hr tech", "hrtech", "recruiting platform", "payroll"]),
    ("Media / Streaming", &["streaming platform", "video streaming", "publishing", "media company"]),
];

/// Domains whose identifying phrases appear in `text` (any case).
pub fn detect_domains(text: &str) -> Vec<String> {
    let lower = text.to_lowercase();
    DOMAINS
        .iter()
        .filter(|(_, phrases)| phrases.iter().any(|p| contains_term(&lower, p)))
        .map(|(name, _)| name.to_string())
        .collect()
}

/// Identifying phrases of a domain name (empty for unknown names).
pub fn domain_phrases(domain: &str) -> &'static [&'static str] {
    DOMAINS
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(domain))
        .map(|(_, phrases)| *phrases)
        .unwrap_or(&[])
}

// ---------------------------------------------------------------------------
// Analyzer
// ---------------------------------------------------------------------------

fn push_unique(list: &mut Vec<String>, value: String) {
    if !list.iter().any(|v| v.eq_ignore_ascii_case(&value)) {
        list.push(value);
    }
}

fn detect_arrangement(job: &Job, lower: &str) -> String {
    if job.work_arrangement != "unknown" {
        return job.work_arrangement.clone();
    }
    let location = job.location.clone().unwrap_or_default().to_lowercase();

    let hybrid = lower.contains("hybrid") || location.contains("hybrid");
    let negated_remote = ["not remote", "no remote", "not a remote", "non-remote", "remote is not"]
        .iter()
        .any(|n| lower.contains(n));
    let remote = !negated_remote
        && (location.contains("remote")
            || ["fully remote", "100% remote", "remote-first", "remote first", "work from home",
                "work from anywhere", "remote role", "remote position", "this is a remote",
                "remote (", "remote -", "remote,", "remote opportunity", "wfh"]
                .iter()
                .any(|k| lower.contains(k)));
    let onsite = ["on-site", "onsite", "on site", "in-office", "in office", "work from office",
                  "wfo", "office-based", "office based"]
        .iter()
        .any(|k| lower.contains(k));

    let arrangement = if hybrid {
        "hybrid"
    } else if remote {
        "remote"
    } else if onsite || negated_remote {
        "onsite"
    } else {
        "unknown"
    };
    arrangement.to_string()
}

fn detect_employment_type(job: &Job, lower: &str) -> Option<String> {
    if let Some(t) = &job.employment_type {
        return Some(t.clone());
    }
    let options = [
        ("contract-to-hire", "Contract-to-hire"),
        ("contract to hire", "Contract-to-hire"),
        ("full-time", "Full-time"),
        ("full time", "Full-time"),
        ("part-time", "Part-time"),
        ("part time", "Part-time"),
        ("internship", "Internship"),
        ("freelance", "Freelance"),
        ("contractor", "Contract"),
        ("contract role", "Contract"),
        ("contract position", "Contract"),
        ("temporary", "Temporary"),
        ("permanent", "Permanent"),
    ];
    options
        .iter()
        .find(|(k, _)| lower.contains(k))
        .map(|(_, v)| v.to_string())
}

fn detect_location(job: &Job, lines: &[Line]) -> Option<String> {
    if let Some(location) = &job.location {
        return Some(location.clone());
    }
    lines.iter().find_map(|line| {
        let lower = &line.lower;
        if lower.starts_with("location") || lower.starts_with("based in") || lower.starts_with("office location") {
            line.text
                .split_once(':')
                .map(|(_, v)| v.trim().to_string())
                .filter(|v| !v.is_empty() && v.len() < 120)
        } else {
            None
        }
    })
}

fn detect_experience(lines: &[Line]) -> ExperienceRequirement {
    let mut result = ExperienceRequirement::default();
    let mut best_min: Option<f32> = None;
    let mut best_max: Option<f32> = None;

    for line in lines {
        if line.section == Section::Benefits || line.section == Section::About {
            continue;
        }
        let lower = &line.lower;
        let context = lower.contains("experience")
            || lower.contains("exp ")
            || lower.contains("exp:")
            || lower.contains("exp.")
            || lower.contains("background")
            || lower.contains("working")
            || lower.contains("professional")
            || lower.contains("industry");
        if !context {
            continue;
        }

        let mut matched = false;
        for cap in YEARS_RE.captures_iter(&line.text) {
            let min = cap.get(1).and_then(|m| m.as_str().parse::<f32>().ok());
            let max = cap.get(2).and_then(|m| m.as_str().parse::<f32>().ok());
            // "0-2 years" (fresher roles) is a real requirement: accept 0
            // when an upper bound is given.
            if let Some(min) = min.filter(|v| (*v > 0.0 || max.is_some_and(|m| m > 0.0)) && *v <= 25.0) {
                matched = true;
                if best_min.is_none_or(|b| min > b) {
                    best_min = Some(min);
                    best_max = max.filter(|m| *m >= min);
                }
            }
        }
        for cap in WORD_YEARS_RE.captures_iter(&line.text) {
            if let Some(min) = cap.get(1).and_then(|m| word_number(m.as_str())) {
                matched = true;
                if best_min.is_none_or(|b| min > b) {
                    best_min = Some(min);
                    best_max = None;
                }
            }
        }
        if matched && result.statements.len() < 5 {
            result.statements.push(truncate(&line.text, 220));
        }
    }

    result.min_years = best_min;
    result.max_years = best_max;
    result
}

/// Minimum years of experience a job description asks for, if stated
/// (same rules as the JD analyzer). Used by search-profile experience
/// filters.
pub fn required_years(description: &str) -> Option<f32> {
    let (lines, _) = split_lines(description);
    detect_experience(&lines).min_years
}

fn detect_concerns(
    job: &Job,
    lower: &str,
    analysis: &JdAnalysis,
) -> Vec<String> {
    let mut concerns = Vec::new();
    let desc_len = job.description.chars().count();

    if desc_len == 0 {
        concerns.push("No job description saved — paste the full description to get a useful analysis.".into());
    } else if desc_len < 600 {
        concerns.push("Job description is very short; key details may be missing. Check the original posting.".into());
    }
    if analysis.salary.is_none() {
        concerns.push("No salary or compensation range is listed.".into());
    }
    if analysis.work_arrangement == "unknown" {
        concerns.push("Work arrangement (remote / hybrid / on-site) is not stated.".into());
    }
    if analysis.location.is_none() {
        concerns.push("Location is not specified.".into());
    }
    if analysis.experience.min_years.is_none() && desc_len > 0 {
        concerns.push("No explicit years-of-experience requirement; seniority has to be inferred.".into());
    }
    if analysis.required_skills.len() > 15 {
        concerns.push(format!(
            "Very long list of required skills ({}); the role may be poorly scoped or expect one person to cover several jobs.",
            analysis.required_skills.len()
        ));
    }
    if let Some(min) = analysis.experience.min_years {
        if (analysis.seniority == "junior" || analysis.seniority == "intern") && min >= 4.0 {
            concerns.push(format!(
                "Title suggests a junior role but asks for {min}+ years of experience."
            ));
        }
    }

    let phrase_checks: &[(&[&str], &str)] = &[
        (&["fast-paced", "fast paced"], "Describes a fast-paced environment; ask about workload and pace."),
        (&["wear many hats", "wearing many hats"], "\"Wear many hats\" suggests broad or loosely defined scope."),
        (&["rockstar", "rock star", "ninja", "guru", "superstar"], "Buzzword-heavy language (rockstar/ninja); expectations may be unrealistic."),
        (&["work under pressure", "tight deadlines", "high-pressure", "high pressure"], "Mentions pressure or tight deadlines."),
        (&["on-call", "on call rotation", "pager"], "On-call duties are mentioned."),
        (&["unable to sponsor", "not able to sponsor", "no visa sponsorship", "without sponsorship", "cannot sponsor", "will not sponsor", "not provide sponsorship", "no sponsorship"], "Visa sponsorship is not offered."),
        (&["unpaid"], "Mentions unpaid work."),
        (&["commission only", "commission-only"], "Commission-only compensation."),
        (&["relocat"], "Relocation is mentioned; clarify whether it is required or supported."),
        (&["weekend", "night shift", "rotational shift", "rotating shift"], "Mentions weekend, night or rotational shifts."),
        (&["bond", "service agreement"], "Mentions a bond or service agreement."),
    ];
    for (needles, message) in phrase_checks {
        if needles.iter().any(|n| lower.contains(n)) {
            concerns.push(message.to_string());
        }
    }

    if lower.contains("travel") {
        if let Some(cap) = Regex::new(r"(\d{1,3})\s?%\s*(?:of\s+)?(?:the\s+)?(?:time\s+)?travel|travel[^.\n]{0,40}?(\d{1,3})\s?%")
            .ok()
            .and_then(|re| re.captures(lower))
        {
            let pct = cap.get(1).or_else(|| cap.get(2)).map(|m| m.as_str()).unwrap_or("?");
            concerns.push(format!("Travel requirement mentioned (~{pct}%)."));
        }
    }

    if let Some(employment) = &analysis.employment_type {
        let e = employment.to_lowercase();
        if e.contains("contract") || e.contains("temporary") || e.contains("freelance") {
            concerns.push(format!("{employment} role, not a permanent position."));
        }
    }

    concerns
}

/// Rules-based JD analysis. `extra_skills` are the candidate's own skill
/// names and technologies, so they are always recognized.
pub fn analyze_jd(job: &Job, extra_skills: &[String]) -> JdAnalysis {
    let description = job.description.as_str();
    let full_text = format!("{}\n{}", job.title, description);
    let lower = full_text.to_lowercase();
    let (lines, has_required_section) = split_lines(description);

    // --- Skills -----------------------------------------------------------
    let detected = skills::detect(&full_text, extra_skills);
    let mut required: Vec<(String, usize)> = Vec::new();
    let mut preferred: Vec<(String, usize)> = Vec::new();
    let mut technologies: Vec<String> = Vec::new();

    for skill in &detected {
        let mut req_hits = 0usize;
        let mut pref_hits = 0usize;
        let mut other_hits = 0usize;

        for line in &lines {
            if line.section == Section::About || line.section == Section::Benefits {
                continue;
            }
            if !skills::mentions(&line.text, &line.lower, skill) {
                continue;
            }
            let pref_marker = PREFERRED_MARKERS.iter().any(|m| line.lower.contains(m));
            let req_marker = REQUIRED_MARKERS.iter().any(|m| line.lower.contains(m));

            if line.section == Section::Preferred || pref_marker {
                pref_hits += 1;
            } else if line.section == Section::Required || req_marker {
                req_hits += 1;
            } else {
                other_hits += 1;
            }
        }

        // Skills mentioned only in the title count as required.
        let in_title = skills::mentions(&job.title, &job.title.to_lowercase(), skill);
        let weight = skills::mention_count(&full_text, &lower, skill).max(1);

        if req_hits > 0 || in_title {
            required.push((skill.clone(), weight + req_hits * 2));
        } else if pref_hits > 0 {
            preferred.push((skill.clone(), weight));
        } else if other_hits > 0 && !has_required_section {
            required.push((skill.clone(), weight));
        }

        if skills::is_tech(skill) && (req_hits + pref_hits + other_hits > 0 || in_title) {
            push_unique(&mut technologies, skill.clone());
        }
    }

    required.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    preferred.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let required_skills: Vec<String> = required.into_iter().map(|(s, _)| s).collect();
    let preferred_skills: Vec<String> = preferred.into_iter().map(|(s, _)| s).collect();

    // --- Responsibilities -------------------------------------------------
    let mut responsibilities: Vec<String> = lines
        .iter()
        .filter(|l| l.section == Section::Responsibilities)
        .map(|l| l.text.clone())
        .filter(|t| t.chars().count() >= 15)
        .map(|t| truncate(&t, 300))
        .take(15)
        .collect();
    if responsibilities.is_empty() {
        responsibilities = lines
            .iter()
            .filter(|l| matches!(l.section, Section::Intro | Section::Responsibilities))
            .filter(|l| ACTION_VERBS.iter().any(|v| l.lower.starts_with(v)))
            .map(|l| truncate(&l.text, 300))
            .take(12)
            .collect();
    }

    // --- Qualifications ---------------------------------------------------
    let qualification_terms = [
        "degree", "bachelor", "master", "phd", "ph.d", "b.tech", "btech", "b.e.", "m.tech",
        "mba", "b.s.", "m.s.", "bs/ms", "bs or ms", "computer science", "certification",
        "certified", "diploma", "equivalent experience", "graduate", "mca", "bca",
    ];
    let qualifications: Vec<String> = lines
        .iter()
        .filter(|l| l.section != Section::Benefits && l.section != Section::About)
        .filter(|l| qualification_terms.iter().any(|q| l.lower.contains(q)))
        .map(|l| truncate(&l.text, 250))
        .take(8)
        .collect();

    // --- Other attributes -------------------------------------------------
    let experience = detect_experience(&lines);
    let mut seniority = detect_seniority(&job.title, experience.min_years);
    if seniority == "not_specified" {
        seniority = seniority_from_text(&lower).unwrap_or(seniority);
    }
    let work_arrangement = detect_arrangement(job, &lower);
    let employment_type = detect_employment_type(job, &lower);
    let location = detect_location(job, &lines);
    let salary = job.salary_text.clone().or_else(|| {
        SALARY_RE
            .find(description)
            .map(|m| m.as_str().trim().to_string())
            .filter(|s| s.chars().any(|c| c.is_ascii_digit()) && s.len() >= 3)
    });

    let mut all_skills = required_skills.clone();
    for s in &preferred_skills {
        push_unique(&mut all_skills, s.clone());
    }
    let keywords = extract_keywords(description, &all_skills);

    // --- Education / certifications (verbatim lines) ------------------------
    let cert_terms = ["certification", "certified", "certificate"];
    let certifications: Vec<String> = qualifications
        .iter()
        .filter(|q| {
            let l = q.to_lowercase();
            cert_terms.iter().any(|t| l.contains(t))
        })
        .cloned()
        .collect();
    let education: Vec<String> = qualifications
        .iter()
        .filter(|q| !certifications.contains(q))
        .cloned()
        .collect();

    // --- Ambiguities ----------------------------------------------------------
    let mut ambiguities = Vec::new();
    if !has_required_section && !required_skills.is_empty() && preferred_skills.is_empty() {
        ambiguities.push(
            "The posting does not separate required from preferred skills; all detected skills are treated as required."
                .to_string(),
        );
    }
    if seniority != "not_specified"
        && detect_seniority(&job.title, None) == "not_specified"
        && seniority_from_text(&lower).is_none()
    {
        ambiguities.push(format!(
            "Seniority is not in the title; \"{seniority}\" is inferred from the years of experience requested."
        ));
    }
    let mentions_remote = lower.contains("remote");
    let mentions_office = ["on-site", "onsite", "in-office", "work from office"].iter().any(|k| lower.contains(k));
    if mentions_remote && mentions_office && work_arrangement != "hybrid" {
        ambiguities.push("The posting mentions both remote and on-site/office work; confirm the actual arrangement.".to_string());
    }

    let skill_sources = required_skills
        .iter()
        .map(|s| SkillSource { skill: s.clone(), importance: "required".into(), source: "rules".into() })
        .chain(preferred_skills.iter().map(|s| SkillSource {
            skill: s.clone(),
            importance: "preferred".into(),
            source: "rules".into(),
        }))
        .collect();

    let mut analysis = JdAnalysis {
        summary: String::new(),
        required_skills,
        preferred_skills,
        technologies,
        experience,
        responsibilities,
        qualifications,
        keywords,
        location,
        work_arrangement,
        seniority,
        employment_type,
        salary,
        concerns: Vec::new(),
        title: job.title.clone(),
        domains: detect_domains(&full_text),
        education,
        certifications,
        ambiguities,
        method: "rules".into(),
        skill_sources,
        ai: None,
    };

    analysis.concerns = detect_concerns(job, &lower, &analysis);
    analysis.summary = build_summary(job, &analysis);
    analysis
}

fn build_summary(job: &Job, a: &JdAnalysis) -> String {
    let mut parts = Vec::new();
    let level = match a.seniority.as_str() {
        "not_specified" => String::new(),
        other => format!("{} ", capitalize(other)),
    };
    parts.push(format!("{}{} role at {}", level, job.title, job.company));
    if a.work_arrangement != "unknown" {
        parts.push(a.work_arrangement.clone());
    }
    if let Some(location) = &a.location {
        parts.push(location.clone());
    }
    if let Some(min) = a.experience.min_years {
        parts.push(match a.experience.max_years {
            Some(max) => format!("{min}-{max} years experience"),
            None => format!("{min}+ years experience"),
        });
    }
    if !a.required_skills.is_empty() {
        let top: Vec<&str> = a.required_skills.iter().take(5).map(String::as_str).collect();
        parts.push(format!("core skills: {}", top.join(", ")));
    }
    parts.join(" · ")
}

pub fn capitalize(value: &str) -> String {
    let mut chars = value.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use uuid::Uuid;

    fn job(title: &str, description: &str) -> Job {
        Job {
            id: Uuid::new_v4(),
            company: "Acme".into(),
            title: title.into(),
            location: None,
            work_arrangement: "unknown".into(),
            employment_type: None,
            salary_text: None,
            salary_min: None,
            salary_max: None,
            salary_currency: None,
            source: "manual".into(),
            source_job_id: None,
            job_url: None,
            description: description.into(),
            status: "new".into(),
            decision_notes: None,
            notes: None,
            posted_at: None,
            reviewed_at: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }

    #[test]
    fn analyzes_sections_and_skills() {
        let jd = "About us\nWe build things.\n\nWhat you'll do:\n- Design and build APIs in Rust\n- Collaborate with product\n\nRequirements:\n- 5+ years of professional software experience\n- Strong experience with PostgreSQL and Docker\n- Bachelor's degree in Computer Science\n\nNice to have:\n- Kubernetes\n- Experience with React\n\nThis is a fully remote role. Salary: $140,000 - $170,000 per year.";
        let a = analyze_jd(&job("Senior Backend Engineer", jd), &[]);

        assert!(a.required_skills.contains(&"PostgreSQL".to_string()));
        assert!(a.required_skills.contains(&"Docker".to_string()));
        assert!(a.preferred_skills.contains(&"Kubernetes".to_string()));
        assert!(a.preferred_skills.contains(&"React".to_string()));
        assert_eq!(a.experience.min_years, Some(5.0));
        assert_eq!(a.seniority, "senior");
        assert_eq!(a.work_arrangement, "remote");
        assert!(a.salary.is_some());
        assert_eq!(a.responsibilities.len(), 2);
        assert!(!a.qualifications.is_empty());
        // Milestone 2 fields.
        assert_eq!(a.method, "rules");
        assert_eq!(a.title, "Senior Backend Engineer");
        assert_eq!(a.education.len(), 1);
        assert!(a.certifications.is_empty());
        assert!(a.skill_sources.iter().all(|s| s.source == "rules"));
        assert!(a.ai.is_none());
    }

    #[test]
    fn detects_domains_conservatively() {
        let a = analyze_jd(
            &job("Backend Engineer", "We build software for hospitals and patient records (EHR).\nRequirements:\n- AWS Certified Solutions Architect certification"),
            &[],
        );
        assert_eq!(a.domains, vec!["Healthcare".to_string()]);
        assert_eq!(a.certifications.len(), 1);
        // Generic words alone do not imply a domain.
        assert!(detect_domains("We care about security and social media.").is_empty());
    }

    #[test]
    fn never_invents_salary_or_years() {
        let a = analyze_jd(&job("Engineer", "Build APIs with Rust. Competitive pay."), &[]);
        assert_eq!(a.salary, None);
        assert_eq!(a.experience.min_years, None);
        assert!(a.concerns.iter().any(|c| c.contains("salary")));
    }

    #[test]
    fn significant_terms_stem_and_skip_stopwords() {
        let terms = significant_terms("Designing scalable payment services and designs");
        assert!(terms.contains(&"design".to_string()));
        assert!(terms.contains(&"payment".to_string()) || terms.contains(&"paym".to_string()));
        assert!(!terms.contains(&"and".to_string()));
    }
}
