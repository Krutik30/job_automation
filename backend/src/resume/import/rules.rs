//! Basic resume extraction without AI: section headings, contact details,
//! date ranges and bullets. Produces the same JSON shape as the AI
//! extraction so both go through the same review (`super::proposals`).
//! Everything found here is marked for review by the caller.

use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

use super::YEAR;
use crate::jobs::text::truncate;


static EMAIL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}").expect("valid regex"));
static PHONE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\+?\d[\d\s().-]{8,16}\d").expect("valid regex"));
static LINKEDIN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:https?://)?(?:[a-z]{2,3}\.)?linkedin\.com/in/[A-Za-z0-9_%-]+/?").expect("valid regex"));
static GITHUB: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:https?://)?(?:www\.)?github\.com/[A-Za-z0-9_-]+/?").expect("valid regex"));
const MONTH: &str = r"(?:jan|feb|mar|apr|may|jun|jul|aug|sep|sept|oct|nov|dec)[a-z]*\.?,?";
static RANGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?i)\(?((?:{MONTH}\s+)?(?:\d{{1,2}}/)?(?:19|20)\d{{2}})\s*(?:-|–|—|to|until)\s*((?:{MONTH}\s+)?(?:\d{{1,2}}/)?(?:19|20)\d{{2}}|present|current|now|ongoing|today|till date|to date|date)\)?"
    ))
    .expect("valid regex")
});

/// "Mar'20" / "Mar’ 20" → "Mar 2020" (two-digit years ≤ 50 are 20xx).
static SHORT_YEAR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(jan|feb|mar|apr|may|jun|jul|aug|sep|sept|oct|nov|dec)[a-z]*\.?\s*['’]\s*(\d{2})\b").expect("valid regex")
});

fn expand_short_years(text: &str) -> String {
    SHORT_YEAR
        .replace_all(text, |c: &regex::Captures| {
            let yy: u32 = c[2].parse().unwrap_or(0);
            let century = if yy <= 50 { 2000 } else { 1900 };
            format!("{} {}", &c[1], century + yy)
        })
        .into_owned()
}

fn with_scheme(url: &str) -> String {
    if url.to_lowercase().starts_with("http") { url.to_string() } else { format!("https://{url}") }
}

/// Email, phone, LinkedIn and GitHub from the text (rules only; these are
/// never sent to an AI model for extraction).
pub fn contact_details(text: &str) -> Vec<(String, Value)> {
    let head: String = text.lines().take(15).collect::<Vec<_>>().join("\n");
    let mut out = Vec::new();
    if let Some(m) = EMAIL.find(&head).or_else(|| EMAIL.find(text)) {
        out.push(("email".into(), json!(truncate(m.as_str(), 255))));
    }
    if let Some(m) = PHONE.find_iter(&head).find(|m| m.as_str().chars().filter(char::is_ascii_digit).count() >= 10) {
        out.push(("phone".into(), json!(truncate(m.as_str().trim(), 30))));
    }
    if let Some(m) = LINKEDIN.find(text) {
        out.push(("linkedin_url".into(), json!(with_scheme(m.as_str()))));
    }
    if let Some(m) = GITHUB.find(text) {
        out.push(("github_url".into(), json!(with_scheme(m.as_str()))));
    }
    out
}

fn heading(line: &str) -> Option<&'static str> {
    let l = line.trim().trim_end_matches(':').trim().to_lowercase();
    if l.is_empty() || l.chars().count() > 40 {
        return None;
    }
    const MAP: &[(&str, &[&str])] = &[
        ("summary", &["summary", "professional summary", "profile", "career summary", "about me", "about", "objective", "career objective", "professional profile"]),
        ("experience", &["experience", "work experience", "professional experience", "employment history", "work history", "employment", "career history", "relevant experience"]),
        ("education", &["education", "academic background", "education and training", "academic qualifications", "qualifications", "academics"]),
        ("skills", &["skills", "technical skills", "key skills", "core skills", "core competencies", "skills and tools", "technologies", "tech stack", "skills & tools", "technical expertise"]),
        ("projects", &["projects", "key projects", "personal projects", "selected projects", "academic projects"]),
        ("certifications", &["certifications", "certificates", "licenses and certifications", "licenses & certifications", "certifications and training", "courses and certifications"]),
    ];
    MAP.iter().find(|(_, names)| names.contains(&l.as_str())).map(|(k, _)| *k)
}

fn is_bullet(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with(['-', '*', '•', '·', '▪', '●', '◦', '–', '>']) || t.split_once(['.', ')']).is_some_and(|(n, _)| !n.is_empty() && n.len() <= 2 && n.chars().all(|c| c.is_ascii_digit()))
}

fn strip_bullet(line: &str) -> String {
    let t = line.trim_start();
    let t = if let Some((n, rest)) = t.split_once(['.', ')'])
        && !n.is_empty()
        && n.len() <= 2
        && n.chars().all(|c| c.is_ascii_digit())
    {
        rest
    } else {
        t.trim_start_matches(['-', '*', '•', '·', '▪', '●', '◦', '–', '>'])
    };
    t.trim().to_string()
}

const TITLE_WORDS: &[&str] = &[
    "engineer", "developer", "manager", "analyst", "lead", "intern", "consultant", "architect", "designer", "scientist",
    "specialist", "director", "head", "officer", "associate", "administrator", "tester", "qa", "programmer", "trainee",
    "executive", "coordinator", "president", "founder", "owner", "sde", "devops", "sre", "researcher", "teacher", "accountant",
];

fn looks_like_title(s: &str) -> bool {
    let l = s.to_lowercase();
    TITLE_WORDS.iter().any(|w| l.split(|c: char| !c.is_alphanumeric()).any(|t| t == *w))
}

/// Split "Title at Company" / "Company | Title" / "Title, Company".
fn title_company(parts: &[String]) -> Option<(String, String)> {
    match parts {
        [a, b, ..] => Some(if looks_like_title(b) && !looks_like_title(a) { (b.clone(), a.clone()) } else { (a.clone(), b.clone()) }),
        _ => None,
    }
}

fn split_header(header: &str) -> Vec<String> {
    let mut h = header.to_string();
    for sep in [" at ", " @ ", " | ", " – ", " — ", " - ", ", "] {
        h = h.replace(sep, "\u{1f}");
    }
    h.split('\u{1f}').map(|p| p.trim().trim_matches(['(', ')', ',', '|']).trim().to_string()).filter(|p| !p.is_empty()).collect()
}

fn looks_like_name(line: &str) -> bool {
    let words: Vec<&str> = line.split_whitespace().collect();
    (2..=4).contains(&words.len())
        && line.chars().count() <= 60
        && line.chars().all(|c| c.is_alphabetic() || c == ' ' || c == '.' || c == '\'' || c == '-')
        && heading(line).is_none()
}

/// Rules-only extraction producing the same shape as the AI output.
pub fn basic_extract(text: &str) -> Value {
    let expanded = expand_short_years(text);
    let text = expanded.as_str();
    let mut sections: Vec<(&'static str, Vec<String>)> = vec![("header", Vec::new())];
    for line in text.lines() {
        if let Some(h) = heading(line) {
            sections.push((h, Vec::new()));
        } else if !line.trim().is_empty()
            && let Some((_, lines)) = sections.last_mut()
        {
            lines.push(line.trim().to_string());
        }
    }
    let lines_of = |name: &str| -> Vec<String> {
        sections.iter().filter(|(n, _)| *n == name).flat_map(|(_, l)| l.clone()).collect()
    };

    // Profile
    let header = lines_of("header");
    let full_name = header.iter().find(|l| looks_like_name(l)).cloned().unwrap_or_default();
    let headline = header
        .iter()
        .skip_while(|l| **l != full_name)
        .nth(1)
        .filter(|l| l.chars().count() <= 120 && !l.contains('@') && l.chars().filter(char::is_ascii_digit).count() < 5)
        .cloned()
        .unwrap_or_default();
    let summary = lines_of("summary").into_iter().map(|l| strip_bullet(&l)).collect::<Vec<_>>().join(" ");

    // Skills: "Label: a, b, c" or plain lists.
    let mut skills: Vec<Value> = Vec::new();
    for line in lines_of("skills") {
        let line = strip_bullet(&line);
        let (category, list) = match line.split_once(':') {
            Some((label, rest)) if label.chars().count() <= 40 => (label.trim().to_string(), rest.to_string()),
            _ => (String::new(), line.clone()),
        };
        for item in list.split([',', ';', '|', '•', '·']) {
            let name = item.trim().trim_end_matches('.').trim();
            if !name.is_empty() && name.chars().count() <= 60 && name.split_whitespace().count() <= 5 {
                skills.push(json!({ "name": name, "category": category }));
            }
        }
    }

    // Experience: a line with a date range starts an entry.
    let mut experiences: Vec<Value> = Vec::new();
    let exp_lines = lines_of("experience");
    let mut previous: Option<String> = None;
    for line in &exp_lines {
        if let Some(caps) = RANGE.captures(line) {
            let header_text = RANGE.replace(line, "").trim().trim_matches(['|', ',', '-', '–', '(', ')']).trim().to_string();
            let mut parts = split_header(&header_text);
            if parts.len() < 2
                && let Some(prev) = previous.take()
            {
                parts.insert(0, prev);
            }
            let Some((title, company)) = title_company(&parts) else {
                previous = None;
                continue;
            };
            let end = caps.get(2).map_or("", |m| m.as_str()).to_lowercase();
            let current = ["present", "current", "now", "ongoing", "today", "till date", "to date", "date"].contains(&end.trim());
            experiences.push(json!({
                "job_title": title, "company_name": company,
                "start": caps.get(1).map_or("", |m| m.as_str()),
                "end": if current { "" } else { caps.get(2).map_or("", |m| m.as_str()) },
                "is_current": current, "achievements": [], "description": ""
            }));
            previous = None;
        } else if is_bullet(line) {
            if let Some(last) = experiences.last_mut()
                && let Some(a) = last["achievements"].as_array_mut()
                && a.len() < 20
            {
                a.push(json!(strip_bullet(line)));
            }
            previous = None;
        } else {
            if let Some(prev) = previous.replace(line.clone())
                && let Some(last) = experiences.last_mut()
            {
                let d = last["description"].as_str().unwrap_or("").to_string();
                last["description"] = json!(format!("{d} {prev}").trim().to_string());
            }
        }
    }

    // Education: lines naming an institution; degree on the same or a nearby line.
    const INSTITUTION: &[&str] = &["university", "college", "institute", "school", "academy", "iit", "nit", "iiit", "polytechnic", "vidyalaya"];
    const DEGREE: &[&str] = &["bachelor", "master", "b.tech", "btech", "b.e", "m.tech", "mtech", "mba", "bsc", "b.sc", "msc", "m.sc", "phd", "ph.d", "diploma", "bca", "mca", "b.com", "bcom", "m.e", "associate"];
    let edu = lines_of("education");
    let mut education: Vec<Value> = Vec::new();
    for (i, line) in edu.iter().enumerate() {
        let l = line.to_lowercase();
        if !INSTITUTION.iter().any(|w| l.split(|c: char| !c.is_alphanumeric()).any(|t| t == *w)) {
            continue;
        }
        let near: Vec<&String> = edu.iter().skip(i.saturating_sub(1)).take(3).collect();
        let degree_line = near.iter().find(|n| DEGREE.iter().any(|d| n.to_lowercase().contains(d))).map(|s| s.to_string()).unwrap_or_default();
        let years: Vec<String> = near.iter().flat_map(|n| YEAR.find_iter(n).map(|m| m.as_str().to_string()).collect::<Vec<_>>()).collect();
        let institution = split_header(&RANGE.replace(&strip_bullet(line), "")).into_iter().find(|p| {
            let p = p.to_lowercase();
            INSTITUTION.iter().any(|w| p.contains(w))
        });
        let degree = if degree_line == *line { String::new() } else { RANGE.replace(&strip_bullet(&degree_line), "").trim().to_string() };
        education.push(json!({
            "institution": institution.unwrap_or_else(|| strip_bullet(line)),
            "degree": degree,
            "start": years.first().cloned().unwrap_or_default(),
            "end": years.get(1).cloned().unwrap_or_default(),
        }));
    }

    // Certifications: one per line.
    let certifications: Vec<Value> = lines_of("certifications")
        .iter()
        .map(|l| strip_bullet(l))
        .filter(|l| !l.is_empty() && l.chars().count() <= 150)
        .map(|l| {
            let year = YEAR.find(&l).map(|m| m.as_str().to_string()).unwrap_or_default();
            let name = YEAR.replace_all(&l, "").trim().trim_matches(['(', ')', ',', '-', '–']).trim().to_string();
            json!({ "name": name, "issue_date": year })
        })
        .collect();

    // Projects: short non-bullet lines are names; bullets describe the last one.
    let mut projects: Vec<Value> = Vec::new();
    for line in lines_of("projects") {
        if is_bullet(&line) || line.chars().count() > 100 {
            if let Some(last) = projects.last_mut() {
                let d = last["description"].as_str().unwrap_or("").to_string();
                last["description"] = json!(format!("{d} {}", strip_bullet(&line)).trim().to_string());
            }
        } else if let Some((_, techs)) = line.split_once(':').filter(|(l, _)| ["tech", "technologies", "stack", "tools"].contains(&l.trim().to_lowercase().as_str())) {
            if let Some(last) = projects.last_mut() {
                last["technologies"] = json!(techs.split([',', ';', '|']).map(str::trim).filter(|t| !t.is_empty()).collect::<Vec<_>>());
            }
        } else {
            projects.push(json!({ "name": line.trim_end_matches(':'), "description": "", "technologies": [] }));
        }
    }

    json!({
        "profile": { "full_name": full_name, "headline": headline, "professional_summary": summary },
        "experiences": experiences, "projects": projects, "skills": skills,
        "education": education, "certifications": certifications
    })
}
