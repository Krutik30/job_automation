//! Job description analysis: shared result types and the deterministic
//! rules-based analyzer (always available, no external services).

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::LazyLock};

use super::{Job, skills, text::truncate};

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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct JdAnalysis {
    pub summary: String,
    pub required_skills: Vec<String>,
    pub preferred_skills: Vec<String>,
    pub technologies: Vec<String>,
    pub experience: ExperienceRequirement,
    pub responsibilities: Vec<String>,
    pub qualifications: Vec<String>,
    pub keywords: Vec<String>,
    pub location: Option<String>,
    /// remote | hybrid | onsite | unknown
    pub work_arrangement: String,
    /// intern | junior | mid | senior | lead | staff | principal | manager | director | not_specified
    pub seniority: String,
    pub employment_type: Option<String>,
    pub salary: Option<String>,
    pub concerns: Vec<String>,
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
            if let Some(min) = min.filter(|v| *v > 0.0 && *v <= 25.0) {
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
    let seniority = detect_seniority(&job.title, experience.min_years);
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
    }
}
