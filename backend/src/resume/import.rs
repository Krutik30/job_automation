//! Import an existing resume and use it to fill the Master Career Profile.
//!
//! 1. The original file (PDF, DOCX or TXT) and its extracted text are stored
//!    as uploaded and never modified (`resume_imports`).
//! 2. Records are proposed either by the AI gateway (local Ollama or an
//!    explicitly consented online provider, per the `resume_import` route)
//!    or, when AI is unavailable, by basic text rules.
//! 3. Every proposal carries the resume lines it came from, duplicate
//!    detection against the existing profile, and review notes for anything
//!    not found word-for-word in the resume (marked `uncertain`).
//! 4. Only proposals the user approves are written to the existing profile
//!    tables; existing records change only when the user explicitly asks to
//!    replace them. Every written record is traced back to the import
//!    (`resume_import_records`).

use chrono::NaiveDate;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sqlx::{Postgres, Transaction};
use std::sync::LazyLock;
use uuid::Uuid;

use super::{
    jd::{string_field, strings_field},
    profile::MasterProfile,
    zip,
};
use crate::jobs::{
    matching::extract_json,
    ollama::{self, OllamaConfig, OllamaError},
    sources::fnv1a64,
    text::{decode_entities, normalize_whitespace, truncate},
};

pub const MAX_FILE_BYTES: usize = 8 * 1024 * 1024;
/// Upper bound on stored resume text (a long resume is ~20k characters).
pub const MAX_TEXT_CHARS: usize = 200_000;
/// Characters of resume text sent to the model.
const AI_TEXT_CHARS: usize = 14_000;

// ---------------------------------------------------------------------------
// Upload: decoding, format detection, text extraction
// ---------------------------------------------------------------------------

/// Decode standard base64 (padding and whitespace tolerated).
pub fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    let input = input.split_once(";base64,").map_or(input, |(_, data)| data);
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for c in input.bytes() {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            c if c.is_ascii_whitespace() => continue,
            _ => return Err("File data is not valid base64.".into()),
        };
        buffer = (buffer << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Format {
    Pdf,
    Docx,
    Text,
}

impl Format {
    /// Content type stored and served for the file (never the client's).
    pub fn content_type(self) -> &'static str {
        match self {
            Format::Pdf => "application/pdf",
            Format::Docx => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            Format::Text => "text/plain; charset=utf-8",
        }
    }
}

/// Validate the upload by name *and* content (magic bytes). The client's
/// content type is only a hint.
pub fn detect_format(file_name: &str, content_type: &str, bytes: &[u8]) -> Result<Format, String> {
    let lower = file_name.to_lowercase();
    let ct = content_type.to_lowercase();
    if lower.ends_with(".doc") {
        return Err("Legacy .doc files are not supported. Save the resume as .docx or PDF, or paste its text.".into());
    }
    // The name's extension states what the file claims to be; the content
    // type is consulted only when the name has no extension.
    let has_ext = lower.rsplit_once('.').is_some_and(|(_, e)| !e.is_empty() && e.len() <= 5);
    let claims_pdf = lower.ends_with(".pdf") || (!has_ext && ct.contains("pdf"));
    let claims_docx = lower.ends_with(".docx") || (!has_ext && ct.contains("wordprocessingml"));
    if bytes.starts_with(b"%PDF-") {
        return Ok(Format::Pdf);
    }
    if bytes.starts_with(b"PK\x03\x04") {
        if claims_docx || lower.is_empty() {
            return Ok(Format::Docx);
        }
        return Err("This archive is not a Word (.docx) document.".into());
    }
    if claims_pdf {
        return Err("The file is named .pdf but is not a PDF document.".into());
    }
    if claims_docx {
        return Err("The file is named .docx but is not a Word document.".into());
    }
    if std::str::from_utf8(bytes).is_ok() && !bytes.contains(&0) {
        return Ok(Format::Text);
    }
    Err("Unsupported file. Upload a PDF, a Word (.docx) or a plain-text resume, or paste its text.".into())
}

/// Text of a DOCX file: paragraphs become lines.
pub fn docx_text(bytes: &[u8]) -> Result<String, String> {
    let xml = zip::read_file(bytes, "word/document.xml")?;
    let xml = String::from_utf8_lossy(&xml);
    let mut out = String::new();
    let mut rest = xml.as_ref();
    while let Some(start) = rest.find('<') {
        let end = match rest[start..].find('>') {
            Some(e) => start + e,
            None => break,
        };
        let tag = &rest[start + 1..end];
        let name = tag.trim_start_matches('/').split([' ', '/']).next().unwrap_or("");
        let after = &rest[end + 1..];
        match name {
            "w:t" if !tag.starts_with('/') && !tag.ends_with('/') => {
                let close = after.find("</w:t>").unwrap_or(after.len());
                out.push_str(&decode_entities(&after[..close]));
                rest = &after[close..];
                continue;
            }
            "w:tab" => out.push('\t'),
            "w:br" | "w:cr" => out.push('\n'),
            "w:p" if tag.starts_with('/') => out.push('\n'),
            _ => {}
        }
        rest = after;
    }
    Ok(normalize_whitespace(&out))
}

/// Text of a PDF. The parser runs in a blocking task behind a panic guard:
/// malformed PDFs must not take the request (or the server) down.
pub async fn pdf_text(bytes: Vec<u8>) -> Result<String, String> {
    let outcome = tokio::task::spawn_blocking(move || {
        std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem(&bytes))
    })
    .await
    .map_err(|_| "The PDF could not be read.".to_string())?;
    let text = match outcome {
        Ok(Ok(text)) => normalize_whitespace(&text),
        Ok(Err(_)) | Err(_) => {
            return Err("The PDF could not be read (it may be encrypted or damaged). Export it again, upload the .docx, or paste the text.".into());
        }
    };
    if text.chars().filter(|c| c.is_alphanumeric()).count() < 50 {
        return Err("This PDF has no selectable text — it is probably a scanned image. Upload the .docx or paste the text instead.".into());
    }
    Ok(text)
}

/// Extract the text of a validated upload.
pub async fn extract_text(format: Format, bytes: &[u8]) -> Result<String, String> {
    match format {
        Format::Docx => docx_text(bytes),
        Format::Pdf => pdf_text(bytes.to_vec()).await,
        Format::Text => Ok(normalize_whitespace(&String::from_utf8_lossy(bytes))),
    }
}

/// Download name: letters, digits, space, '-', '_', '.' only.
pub fn safe_file_name(name: &str, format: Format) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.') { c } else { '_' })
        .take(120)
        .collect();
    let cleaned = cleaned.trim_matches(['.', ' ']).to_string();
    let ext = match format {
        Format::Pdf => "pdf",
        Format::Docx => "docx",
        Format::Text => "txt",
    };
    let base = if cleaned.is_empty() { "resume".to_string() } else { cleaned };
    if base.to_ascii_lowercase().ends_with(&format!(".{ext}")) { base } else { format!("{base}.{ext}") }
}

pub fn format_of(content_type: Option<&str>) -> Format {
    match content_type.unwrap_or("") {
        ct if ct.contains("pdf") => Format::Pdf,
        ct if ct.contains("wordprocessingml") => Format::Docx,
        _ => Format::Text,
    }
}

// ---------------------------------------------------------------------------
// Proposals
// ---------------------------------------------------------------------------

/// One extracted record awaiting the user's review.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Proposal {
    pub key: String,
    /// profile | experience | project | skill | education | certification
    pub kind: String,
    pub label: String,
    /// Fields named exactly like the target table's columns.
    pub data: Value,
    /// Existing profile record with the same identity, if any.
    pub duplicate_of: Option<String>,
    /// Key text (company, title, name...) was found in the original resume.
    pub found_in_text: bool,
    /// Needs a closer look before approval (see `notes`).
    #[serde(default)]
    pub uncertain: bool,
    /// Review notes ("Start date not found in the resume", ...).
    #[serde(default)]
    pub notes: Vec<String>,
    /// The resume lines this record came from (verification/traceability).
    #[serde(default)]
    pub source_excerpt: Option<String>,
    /// pending | added | updated | rejected
    #[serde(default = "pending")]
    pub status: String,
    /// Profile record created or updated from this proposal.
    #[serde(default)]
    pub record_id: Option<String>,
}

fn pending() -> String {
    "pending".into()
}

pub const KINDS: &[&str] = &["profile", "experience", "project", "skill", "education", "certification"];

/// Columns a proposal of `kind` may set (and the table it goes to).
pub fn columns(kind: &str) -> Option<(&'static str, &'static [&'static str])> {
    Some(match kind {
        "profile" => ("user_profiles", &["full_name", "headline", "professional_summary", "email", "phone", "location", "linkedin_url", "github_url", "portfolio_url"]),
        "experience" => ("work_experiences", &["company_name", "job_title", "location", "employment_type", "start_date", "end_date", "is_current", "description", "achievements"]),
        "project" => ("projects", &["name", "role", "description", "technologies", "outcomes", "project_url"]),
        "skill" => ("skills", &["name", "category"]),
        "education" => ("education", &["institution", "degree", "field_of_study", "grade", "start_date", "end_date"]),
        "certification" => ("certifications", &["name", "issuing_organization", "issue_date"]),
        _ => return None,
    })
}

const ARRAY_COLUMNS: &[&str] = &["achievements", "technologies"];

/// VARCHAR limits of the target columns (career-data and profile
/// migrations). Unlisted columns are TEXT.
fn column_limit(kind: &str, column: &str) -> Option<usize> {
    Some(match (kind, column) {
        ("profile", "full_name") => 150,
        ("profile", "email") => 255,
        ("profile", "phone") => 30,
        ("profile", "headline" | "location") => 200,
        ("experience", "company_name" | "job_title" | "location") => 200,
        ("experience", "employment_type") => 50,
        ("project", "name") => 200,
        ("project", "role") => 150,
        ("skill", "name") => 150,
        ("skill", "category") => 100,
        ("education", "institution" | "field_of_study") => 200,
        ("education", "degree") => 150,
        ("education", "grade") => 100,
        ("certification", "name" | "issuing_organization") => 200,
        _ => return None,
    })
}

/// Clip strings to their column's limit (by characters, no ellipsis), so an
/// over-long value can never fail the insert part-way through.
pub fn fit_to_columns(kind: &str, data: &Value) -> Value {
    let mut out = data.as_object().cloned().unwrap_or_default();
    for (key, value) in out.iter_mut() {
        if let (Some(max), Some(text)) = (column_limit(kind, key), value.as_str())
            && text.chars().count() > max
        {
            *value = Value::String(text.chars().take(max).collect());
        }
    }
    Value::Object(out)
}
const DATE_COLUMNS: &[&str] = &["start_date", "end_date", "issue_date"];
/// Required (NOT NULL) identity fields per kind.
fn required(kind: &str) -> &'static [&'static str] {
    match kind {
        "profile" => &["full_name"],
        "experience" => &["company_name", "job_title"],
        "project" | "skill" | "certification" => &["name"],
        "education" => &["institution"],
        _ => &[],
    }
}

fn extraction_schema() -> Value {
    let s = json!({ "type": "string" });
    let strings = json!({ "type": "array", "items": { "type": "string" } });
    json!({
        "type": "object",
        "properties": {
            "profile": { "type": "object", "properties": {
                "full_name": s, "headline": s, "professional_summary": s, "location": s
            } },
            "experiences": { "type": "array", "items": { "type": "object", "properties": {
                "company_name": s, "job_title": s, "location": s, "employment_type": s,
                "start": s, "end": s, "is_current": { "type": "boolean" },
                "description": s, "achievements": strings
            }, "required": ["company_name", "job_title"] } },
            "projects": { "type": "array", "items": { "type": "object", "properties": {
                "name": s, "role": s, "description": s, "technologies": strings, "outcomes": s, "url": s
            }, "required": ["name"] } },
            "skills": { "type": "array", "items": { "type": "object", "properties": {
                "name": s, "category": s
            }, "required": ["name"] } },
            "education": { "type": "array", "items": { "type": "object", "properties": {
                "institution": s, "degree": s, "field_of_study": s, "start": s, "end": s, "grade": s
            }, "required": ["institution"] } },
            "certifications": { "type": "array", "items": { "type": "object", "properties": {
                "name": s, "issuing_organization": s, "issue_date": s
            }, "required": ["name"] } }
        },
        "required": ["experiences", "projects", "skills", "education", "certifications"]
    })
}

const EXTRACT_PROMPT: &str = "You extract structured career records from ONE resume. Return JSON only.\n\
Rules:\n\
1. Copy facts exactly as written. Never invent or infer employers, titles, dates, technologies, metrics or achievements.\n\
2. Dates as YYYY-MM (or YYYY when only the year is given). Use is_current true for \"Present\"/\"Current\".\n\
3. achievements: the resume's bullet points for that job, verbatim, including any numbers exactly as written.\n\
4. profile.professional_summary: the resume's own summary/profile paragraph, verbatim; empty if there is none.\n\
5. Leave a field empty when the resume does not state it. Do not include email addresses or phone numbers.";

/// "2021-04" / "2021" / "Apr 2021" / "Sept 2021" → first day of that month.
pub fn parse_date(value: &str) -> Option<NaiveDate> {
    let v = value.trim().trim_end_matches('.');
    if v.is_empty() {
        return None;
    }
    let v = v.replace("Sept ", "Sep ").replace("sept ", "sep ");
    if let Ok(d) = NaiveDate::parse_from_str(&format!("{v}-01"), "%Y-%m-%d") {
        return Some(d);
    }
    if let Ok(d) = NaiveDate::parse_from_str(&v, "%Y-%m-%d") {
        return Some(d);
    }
    for fmt in ["%d %b %Y", "%d %B %Y", "%d %b, %Y", "%d %B, %Y", "%d %b. %Y"] {
        if let Ok(d) = NaiveDate::parse_from_str(&format!("01 {v}"), fmt) {
            return Some(d);
        }
    }
    if let Some((m, y)) = v.split_once('/')
        && let (Ok(m), Ok(y)) = (m.trim().parse::<u32>(), y.trim().parse::<i32>())
    {
        return NaiveDate::from_ymd_opt(y, m, 1);
    }
    v.get(..4)
        .filter(|_| v.len() == 4)
        .and_then(|y| y.parse::<i32>().ok())
        .and_then(|y| NaiveDate::from_ymd_opt(y, 1, 1))
}

fn opt(v: &Value, key: &str) -> Value {
    let s = string_field(v, key);
    if s.is_empty() { Value::Null } else { Value::String(s) }
}

fn long_opt(v: &Value, key: &str, max: usize) -> Value {
    let s = v.get(key).and_then(Value::as_str).map(|s| truncate(s.trim(), max)).unwrap_or_default();
    if s.is_empty() { Value::Null } else { Value::String(s) }
}

fn date_value(v: &Value, key: &str) -> Value {
    parse_date(&string_field(v, key)).map_or(Value::Null, |d| Value::String(d.to_string()))
}

fn same(a: &str, b: &str) -> bool {
    !a.trim().is_empty() && a.trim().eq_ignore_ascii_case(b.trim())
}

fn s<'a>(data: &'a Value, key: &str) -> &'a str {
    data.get(key).and_then(Value::as_str).unwrap_or("")
}

/// Existing record with the same identity (re-checked again at apply time).
pub fn find_duplicate(kind: &str, data: &Value, profile: &MasterProfile) -> Option<Uuid> {
    match kind {
        "profile" => profile.profile.as_ref().map(|p| p.id),
        "experience" => profile
            .experiences
            .iter()
            .find(|x| same(&x.company_name, s(data, "company_name")) && same(&x.job_title, s(data, "job_title")))
            .map(|x| x.id),
        "project" => profile.projects.iter().find(|x| same(&x.name, s(data, "name"))).map(|x| x.id),
        "skill" => profile.skills.iter().find(|x| same(&x.name, s(data, "name"))).map(|x| x.id),
        "education" => {
            let degree = s(data, "degree");
            profile
                .education
                .iter()
                .find(|x| {
                    same(&x.institution, s(data, "institution"))
                        && (degree.is_empty() || x.degree.as_deref().is_some_and(|d| same(d, degree)))
                })
                .map(|x| x.id)
        }
        "certification" => profile.certifications.iter().find(|x| same(&x.name, s(data, "name"))).map(|x| x.id),
        _ => None,
    }
}

/// Lowercase, bullets removed, whitespace collapsed (for "is it in the
/// resume?" checks that ignore layout).
fn norm(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| if matches!(c, '•' | '·' | '▪' | '●' | '◦' | '–' | '—' | '\u{2013}' | '\u{2014}') { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+(?:[.,]\d+)?\s*[%x+]?").expect("valid regex"));
pub(crate) static YEAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(19|20)\d{2}\b").expect("valid regex"));

/// Lines of `text` around the first line containing `needle` (≤ 600 chars).
pub fn excerpt(text: &str, needle: &str) -> Option<String> {
    let needle = needle.trim().to_lowercase();
    if needle.is_empty() {
        return None;
    }
    let lines: Vec<&str> = text.lines().collect();
    let at = lines.iter().position(|l| l.to_lowercase().contains(&needle))?;
    let end = (at + 4).min(lines.len());
    Some(truncate(&lines[at..end].join("\n"), 600))
}

/// Review a proposal against the original text: sets `found_in_text`,
/// `uncertain`, `notes` and `source_excerpt`. Pure; tested.
pub fn review(p: &mut Proposal, original_text: &str) {
    let text = norm(original_text);
    let found = |s: &str| !s.trim().is_empty() && text.contains(&norm(s));
    let d = p.data.clone();
    let mut notes: Vec<String> = Vec::new();
    let anchor: String;
    match p.kind.as_str() {
        "experience" => {
            let (company, title) = (s(&d, "company_name"), s(&d, "job_title"));
            if !found(company) {
                notes.push(format!("Employer \"{company}\" was not found word-for-word in the resume."));
            }
            if !found(title) {
                notes.push(format!("Job title \"{title}\" was not found word-for-word in the resume."));
            }
            match s(&d, "start_date").get(..4) {
                None => notes.push("No start date was found; add it if you know it.".into()),
                Some(year) if !text.contains(year) => notes.push(format!("Start year {year} does not appear in the resume.")),
                _ => {}
            }
            if let Some(year) = s(&d, "end_date").get(..4)
                && !text.contains(year)
            {
                notes.push(format!("End year {year} does not appear in the resume."));
            }
            let achievements: Vec<&str> = d.get("achievements").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
            let reworded = achievements.iter().filter(|a| !found(a)).count();
            if reworded > 0 {
                notes.push(format!("{reworded} achievement(s) are not worded exactly as in the resume — compare them with the source."));
            }
            let mut missing_numbers: Vec<String> = Vec::new();
            for a in &achievements {
                for m in NUMBER.find_iter(a) {
                    let n = m.as_str().trim();
                    let digits: String = n.chars().filter(|c| c.is_ascii_digit() || *c == '.' || *c == ',').collect();
                    if !digits.is_empty() && !original_text.contains(&digits) && !missing_numbers.contains(&n.to_string()) {
                        missing_numbers.push(n.to_string());
                    }
                }
            }
            if !missing_numbers.is_empty() {
                notes.push(format!("Numbers not found in the resume: {}. Never keep a metric you cannot support.", missing_numbers.join(", ")));
            }
            p.found_in_text = found(company) && found(title);
            anchor = company.to_string();
        }
        "profile" => {
            let summary = s(&d, "professional_summary");
            if !summary.is_empty() && !found(summary) {
                notes.push("The summary is not worded exactly as in the resume — compare it with the source.".into());
            }
            let name = s(&d, "full_name");
            if !name.is_empty() && !found(name) {
                notes.push("The name was not found in the resume.".into());
            }
            p.found_in_text = name.is_empty() || found(name);
            anchor = if name.is_empty() { summary.chars().take(40).collect() } else { name.to_string() };
        }
        kind => {
            let field = if kind == "education" { "institution" } else { "name" };
            let name = s(&d, field);
            if !found(name) {
                notes.push(format!("\"{name}\" was not found word-for-word in the resume."));
            }
            for col in DATE_COLUMNS {
                if let Some(year) = s(&d, col).get(..4)
                    && !text.contains(year)
                {
                    notes.push(format!("Year {year} does not appear in the resume."));
                }
            }
            p.found_in_text = found(name);
            anchor = name.to_string();
        }
    }
    p.source_excerpt = excerpt(original_text, &anchor).or_else(|| p.source_excerpt.take());
    for n in notes {
        if !p.notes.contains(&n) {
            p.notes.push(n);
        }
    }
    p.uncertain = !p.notes.is_empty() || !p.found_in_text;
}

/// Turn extraction output (AI or basic rules) into reviewable proposals
/// (pure; tested).
pub fn proposals(value: &Value, profile: &MasterProfile, original_text: &str) -> Vec<Proposal> {
    let mut out: Vec<Proposal> = Vec::new();
    let mut push = |kind: &str, label: String, data: Value| {
        let key = format!("{kind}-{}", fnv1a64(&[kind, &label.to_lowercase()]));
        if out.iter().any(|p| p.key == key) {
            return;
        }
        let mut p = Proposal {
            key,
            kind: kind.into(),
            duplicate_of: find_duplicate(kind, &data, profile).map(|d| d.to_string()),
            label,
            data,
            found_in_text: false,
            uncertain: false,
            notes: Vec::new(),
            source_excerpt: None,
            status: pending(),
            record_id: None,
        };
        review(&mut p, original_text);
        out.push(p);
    };
    let items = |key: &str| value.get(key).and_then(Value::as_array).cloned().unwrap_or_default();

    // Profile: AI/heading-derived name, headline and summary, plus contact
    // details read from the text by rules (never asked of the model).
    let ai_profile = value.get("profile").cloned().unwrap_or(Value::Null);
    let contacts = contact_details(original_text);
    let mut data = Map::new();
    data.insert("full_name".into(), opt(&ai_profile, "full_name"));
    data.insert("headline".into(), long_opt(&ai_profile, "headline", 200));
    data.insert("professional_summary".into(), long_opt(&ai_profile, "professional_summary", 3000));
    data.insert("location".into(), opt(&ai_profile, "location"));
    for (k, v) in contacts {
        data.insert(k, v);
    }
    if data.values().any(|v| !v.is_null()) {
        let name = s(&Value::Object(data.clone()), "full_name").to_string();
        let label = if name.is_empty() { "Personal details and summary".into() } else { format!("Personal details: {name}") };
        push("profile", label, Value::Object(data));
    }

    for e in items("experiences") {
        let company = string_field(&e, "company_name");
        let title = string_field(&e, "job_title");
        if company.is_empty() || title.is_empty() {
            continue;
        }
        let current = e.get("is_current").and_then(Value::as_bool).unwrap_or(false);
        let data = json!({
            "company_name": truncate(&company, 200), "job_title": truncate(&title, 200),
            "location": opt(&e, "location"), "employment_type": opt(&e, "employment_type"),
            "start_date": date_value(&e, "start"),
            "end_date": if current { Value::Null } else { date_value(&e, "end") },
            "is_current": current, "description": long_opt(&e, "description", 3000),
            "achievements": strings_field(&e, "achievements", 20),
        });
        push("experience", format!("{title} @ {company}"), data);
    }
    for p in items("projects") {
        let name = string_field(&p, "name");
        if name.is_empty() {
            continue;
        }
        let data = json!({
            "name": truncate(&name, 200), "role": opt(&p, "role"), "description": long_opt(&p, "description", 3000),
            "technologies": strings_field(&p, "technologies", 20), "outcomes": opt(&p, "outcomes"),
            "project_url": opt(&p, "url"),
        });
        push("project", format!("Project: {name}"), data);
    }
    for sk in items("skills") {
        let name = string_field(&sk, "name");
        if name.is_empty() || name.chars().count() > 150 {
            continue;
        }
        let data = json!({ "name": name, "category": opt(&sk, "category") });
        push("skill", format!("Skill: {name}"), data);
    }
    for ed in items("education") {
        let institution = string_field(&ed, "institution");
        if institution.is_empty() {
            continue;
        }
        let degree = string_field(&ed, "degree");
        let data = json!({
            "institution": truncate(&institution, 200), "degree": opt(&ed, "degree"),
            "field_of_study": opt(&ed, "field_of_study"), "grade": opt(&ed, "grade"),
            "start_date": date_value(&ed, "start"), "end_date": date_value(&ed, "end"),
        });
        push("education", format!("{degree} {institution}").trim().to_string(), data);
    }
    for c in items("certifications") {
        let name = string_field(&c, "name");
        if name.is_empty() {
            continue;
        }
        let data = json!({
            "name": truncate(&name, 200), "issuing_organization": opt(&c, "issuing_organization"),
            "issue_date": date_value(&c, "issue_date"),
        });
        push("certification", format!("Certification: {name}"), data);
    }
    out
}

/// Extract with the AI gateway (route `resume_import`).
pub async fn extract(cfg: &OllamaConfig, text: &str, profile: &MasterProfile) -> Result<Vec<Proposal>, OllamaError> {
    let user = format!("<resume>\n{}\n</resume>\n\nExtract the records as JSON.", truncate(text, AI_TEXT_CHARS));
    let content = ollama::chat_json(cfg, EXTRACT_PROMPT, &user, &extraction_schema()).await?;
    let value = extract_json(&content).map_err(OllamaError::BadResponse)?;
    let mut out = proposals(&value, profile, text);
    if text.chars().count() > AI_TEXT_CHARS {
        for p in &mut out {
            p.notes.push("The resume is long; only its first part was read by AI. Check the rest with basic extraction.".into());
            p.uncertain = true;
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Basic extraction (no AI) lives in import/rules.rs
// ---------------------------------------------------------------------------

mod rules;
pub use rules::{basic_extract, contact_details};

/// Rules-only proposals; all marked for review.
pub fn basic(text: &str, profile: &MasterProfile) -> Vec<Proposal> {
    let mut out = proposals(&basic_extract(text), profile, text);
    for p in &mut out {
        p.notes.insert(0, "Found by basic text rules (AI was not used) — check every field.".into());
        p.uncertain = true;
    }
    out
}

// ---------------------------------------------------------------------------
// Review edits and apply
// ---------------------------------------------------------------------------

/// Merge a user's edit into a proposal's data: only the kind's columns,
/// strings trimmed and bounded, dates validated, arrays of strings.
pub fn merge_edit(kind: &str, data: &Value, edit: &Value) -> Result<Value, String> {
    let (_, cols) = columns(kind).ok_or("Unknown record type")?;
    let edit = edit.as_object().ok_or("An edit must be an object of fields")?;
    let mut out = data.as_object().cloned().unwrap_or_default();
    for (k, v) in edit {
        if !cols.contains(&k.as_str()) {
            return Err(format!("'{k}' cannot be edited here"));
        }
        let value = if ARRAY_COLUMNS.contains(&k.as_str()) {
            let items = v.as_array().ok_or(format!("{k} must be a list"))?;
            json!(items.iter().filter_map(Value::as_str).map(|s| truncate(s.trim(), 600)).filter(|s| !s.is_empty()).take(30).collect::<Vec<_>>())
        } else if k == "is_current" {
            json!(v.as_bool().unwrap_or(false))
        } else if DATE_COLUMNS.contains(&k.as_str()) {
            match v.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                None => Value::Null,
                Some(d) => json!(parse_date(d).ok_or(format!("{k}: use YYYY-MM or YYYY"))?.to_string()),
            }
        } else {
            let max = if matches!(k.as_str(), "description" | "professional_summary" | "outcomes") { 3000 } else { 255 };
            match v.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                None => Value::Null,
                Some(s) => json!(truncate(s, max)),
            }
        };
        out.insert(k.clone(), value);
    }
    if out.get("is_current").and_then(Value::as_bool) == Some(true) {
        out.insert("end_date".into(), Value::Null);
    }
    for r in required(kind) {
        if out.get(*r).and_then(Value::as_str).is_none_or(|s| s.trim().is_empty()) {
            return Err(format!("{r} cannot be empty"));
        }
    }
    Ok(Value::Object(out))
}

pub enum Outcome {
    Added(Uuid),
    Updated(Uuid),
    Skipped(String),
}

/// Write one approved proposal inside the caller's transaction.
/// `replace` = the user explicitly confirmed replacing the existing record.
pub async fn apply_one(
    tx: &mut Transaction<'_, Postgres>,
    user_id: Uuid,
    profile_id: Option<Uuid>,
    p: &Proposal,
    replace: bool,
) -> Result<Outcome, sqlx::Error> {
    let Some((table, cols)) = columns(&p.kind) else {
        return Ok(Outcome::Skipped(format!("Unknown record type for {}.", p.label)));
    };
    let data = fit_to_columns(&p.kind, &p.data).to_string();
    // Table and column names are fixed above; values go through
    // jsonb_populate_record (same approach as the career API).
    let column_list = cols.join(", ");
    let select_list = cols.iter().map(|c| format!("r.{c}")).collect::<Vec<_>>().join(", ");

    if p.kind == "profile" {
        return match profile_id {
            None => {
                if s(&p.data, "full_name").trim().is_empty() {
                    return Ok(Outcome::Skipped("Add your name to the personal details before creating your profile.".into()));
                }
                let id = sqlx::query_scalar::<_, Uuid>(&format!(
                    "INSERT INTO user_profiles (id, user_id, {column_list})
                     SELECT gen_random_uuid(), $1, {select_list} FROM jsonb_populate_record(NULL::user_profiles, $2::jsonb) AS r
                     ON CONFLICT DO NOTHING RETURNING id"
                ))
                .bind(user_id)
                .bind(&data)
                .fetch_optional(&mut **tx)
                .await?;
                Ok(id.map_or_else(|| Outcome::Skipped("Your profile was created meanwhile; review again.".into()), Outcome::Added))
            }
            Some(pid) => {
                // Without `replace`, only empty fields are filled.
                let set = cols
                    .iter()
                    .map(|c| {
                        if replace {
                            format!("{c} = COALESCE(NULLIF(r.{c}, ''), t.{c})")
                        } else {
                            format!("{c} = CASE WHEN t.{c} IS NULL OR t.{c} = '' THEN COALESCE(NULLIF(r.{c}, ''), t.{c}) ELSE t.{c} END")
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                sqlx::query(&format!(
                    "UPDATE user_profiles t SET {set}, updated_at = NOW()
                     FROM jsonb_populate_record(NULL::user_profiles, $2::jsonb) AS r
                     WHERE t.id = $1 AND t.user_id = $3"
                ))
                .bind(pid)
                .bind(&data)
                .bind(user_id)
                .execute(&mut **tx)
                .await?;
                Ok(Outcome::Updated(pid))
            }
        };
    }

    let Some(profile_id) = profile_id else {
        return Ok(Outcome::Skipped(format!("{}: create your profile first (approve the personal details).", p.label)));
    };
    if let Some(existing) = p.duplicate_of.as_deref().and_then(|d| Uuid::parse_str(d).ok()) {
        if !replace {
            return Ok(Outcome::Skipped(format!("{} is already in your profile (choose Replace to update it).", p.label)));
        }
        let set = cols
            .iter()
            .map(|c| {
                if ARRAY_COLUMNS.contains(c) {
                    // Append only: existing lines (and the Career Library
                    // contributions, tags and variants behind them) are kept.
                    format!("{c} = t.{c} || ARRAY(SELECT x FROM unnest(r.{c}) AS x WHERE NOT (x = ANY (t.{c})))")
                } else {
                    format!("{c} = COALESCE(r.{c}, t.{c})")
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        let id = sqlx::query_scalar::<_, Uuid>(&format!(
            "UPDATE {table} t SET {set}, updated_at = NOW()
             FROM jsonb_populate_record(NULL::{table}, $2::jsonb) AS r
             WHERE t.id = $1 AND t.profile_id = $3 RETURNING t.id"
        ))
        .bind(existing)
        .bind(&data)
        .bind(profile_id)
        .fetch_optional(&mut **tx)
        .await?;
        return Ok(id.map_or_else(|| Outcome::Skipped(format!("{}: the existing record no longer exists.", p.label)), Outcome::Updated));
    }
    let id = sqlx::query_scalar::<_, Uuid>(&format!(
        "INSERT INTO {table} (profile_id, {column_list})
         SELECT $1, {select_list} FROM jsonb_populate_record(NULL::{table}, $2::jsonb) AS r
         ON CONFLICT DO NOTHING
         RETURNING id"
    ))
    .bind(profile_id)
    .bind(&data)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(id.map_or_else(|| Outcome::Skipped(format!("{} already exists in your profile.", p.label)), Outcome::Added))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resume::{export, profile::fixtures::sample_profile};

    #[test]
    fn decodes_base64() {
        assert_eq!(decode_base64("aGVsbG8gd29ybGQ=").unwrap(), b"hello world");
        assert_eq!(decode_base64("data:text/plain;base64,aGk=").unwrap(), b"hi");
        assert!(decode_base64("@@@").is_err());
    }

    #[tokio::test]
    async fn extracts_docx_text_and_validates_formats() {
        let p = sample_profile();
        let jd = crate::resume::jd::JdProfile::default();
        let content = crate::resume::generate::base_content(&p, &jd, &crate::resume::story::rules_story(&jd, &p));
        let docx = export::to_docx(&content);
        let format = detect_format("resume.docx", "", &docx).unwrap();
        assert_eq!(format, Format::Docx);
        let text = extract_text(format, &docx).await.unwrap();
        assert!(text.contains("Asha Rao"));
        assert!(text.contains("Reduced p99 latency of the ledger service by 40%"));
        // Name and content must agree.
        assert!(detect_format("cv.pdf", "application/pdf", b"PK\x03\x04junk").is_err());
        assert!(detect_format("cv.docx", "", b"%PDF-1.7").is_ok_and(|f| f == Format::Pdf));
        assert!(detect_format("cv.pdf", "application/pdf", b"hello").is_err());
        assert!(detect_format("cv.doc", "", b"\xD0\xCF\x11\xE0").is_err());
        assert!(detect_format("cv.bin", "", &[0, 159, 146, 150]).is_err());
        assert_eq!(detect_format("cv.txt", "text/plain", b"Line 1").unwrap(), Format::Text);
        assert_eq!(extract_text(Format::Text, b"Line 1\r\n\r\n\r\nLine 2").await.unwrap(), "Line 1\n\nLine 2");
        // A "PDF" that is not one is rejected, not a crash.
        assert!(pdf_text(b"%PDF-1.4 garbage".to_vec()).await.is_err());
    }

    #[test]
    fn safe_names() {
        assert_eq!(safe_file_name("../../My CV (final).pdf", Format::Pdf), "_.._My CV _final_.pdf");
        assert_eq!(safe_file_name("", Format::Docx), "resume.docx");
        assert_eq!(safe_file_name("cv", Format::Text), "cv.txt");
    }

    #[test]
    fn parses_dates() {
        assert_eq!(parse_date("2021-04"), NaiveDate::from_ymd_opt(2021, 4, 1));
        assert_eq!(parse_date("2019"), NaiveDate::from_ymd_opt(2019, 1, 1));
        assert_eq!(parse_date("Apr 2021"), NaiveDate::from_ymd_opt(2021, 4, 1));
        assert_eq!(parse_date("Sept 2021"), NaiveDate::from_ymd_opt(2021, 9, 1));
        assert_eq!(parse_date("04/2021"), NaiveDate::from_ymd_opt(2021, 4, 1));
        assert_eq!(parse_date("Present"), None);
    }

    #[test]
    fn proposals_flag_duplicates_uncertainty_and_sources() {
        let p = sample_profile();
        let value = json!({
            "experiences": [
                { "company_name": "PayCo", "job_title": "Senior Software Engineer", "start": "2021-04", "is_current": true },
                { "company_name": "NewCo", "job_title": "Intern", "start": "2017-06", "end": "2017-08", "achievements": ["Wrote tests"] },
                { "company_name": "InventedCo", "job_title": "Intern", "start": "2015", "achievements": ["Cut costs by 75%"] },
                { "company_name": "", "job_title": "Ghost" }
            ],
            "projects": [], "skills": [{ "name": "rust" }, { "name": "Terraform" }],
            "education": [], "certifications": []
        });
        let text = "PayCo — Senior Software Engineer 2021 - Present\nNewCo Intern 2017\n• Wrote tests\nSkills: Rust, Terraform";
        let props = proposals(&value, &p, text);
        assert_eq!(props.iter().filter(|x| x.kind == "experience").count(), 3);
        let payco = props.iter().find(|x| x.label.contains("PayCo")).unwrap();
        assert!(payco.duplicate_of.is_some());
        assert!(payco.source_excerpt.as_deref().unwrap().contains("PayCo"));
        let newco = props.iter().find(|x| x.label.contains("NewCo")).unwrap();
        assert!(newco.duplicate_of.is_none());
        assert!(newco.found_in_text && !newco.uncertain, "{:?}", newco.notes);
        assert_eq!(newco.data["start_date"], "2017-06-01");
        assert_eq!(newco.data["achievements"][0], "Wrote tests");
        let invented = props.iter().find(|x| x.label.contains("InventedCo")).unwrap();
        assert!(invented.uncertain);
        assert!(invented.notes.iter().any(|n| n.contains("75%")), "{:?}", invented.notes);
        assert!(props.iter().find(|x| x.label == "Skill: rust").unwrap().duplicate_of.is_some());
        assert!(props.iter().find(|x| x.label == "Skill: Terraform").unwrap().duplicate_of.is_none());
        assert!(props.iter().all(|x| x.status == "pending"));
    }

    #[test]
    fn basic_extraction_reads_common_layouts() {
        let text = "Ravi Kumar\nBackend Engineer\nravi.kumar@example.com | +91 98765 43210 | linkedin.com/in/ravikumar\n\n\
Summary\nBackend engineer with 6 years building payment systems.\n\n\
Experience\nSenior Software Engineer at PayCo, Bengaluru   Apr 2021 – Present\n• Reduced p99 latency by 40%\n• Led a team of 4\n\
DataSoft\nSoftware Engineer | Jan 2018 - Mar 2021\n- Built ETL pipelines\n\n\
Education\nB.Tech in Computer Science\nNational Institute of Technology, Trichy 2013 - 2017\n\n\
Skills\nLanguages: Rust, Go, Python\nCloud: AWS; Kubernetes\n\n\
Certifications\nAWS Certified Solutions Architect – Associate (2022)\n";
        let v = basic_extract(text);
        assert_eq!(v["profile"]["full_name"], "Ravi Kumar");
        assert_eq!(v["profile"]["headline"], "Backend Engineer");
        assert!(v["profile"]["professional_summary"].as_str().unwrap().contains("payment systems"));
        let exps = v["experiences"].as_array().unwrap();
        assert_eq!(exps.len(), 2, "{exps:?}");
        assert_eq!(exps[0]["job_title"], "Senior Software Engineer");
        assert_eq!(exps[0]["company_name"], "PayCo");
        assert_eq!(exps[0]["is_current"], true);
        assert_eq!(exps[0]["achievements"].as_array().unwrap().len(), 2);
        assert_eq!(exps[1]["company_name"], "DataSoft");
        assert_eq!(exps[1]["job_title"], "Software Engineer");
        let skills: Vec<&str> = v["skills"].as_array().unwrap().iter().filter_map(|s| s["name"].as_str()).collect();
        assert!(skills.contains(&"Rust") && skills.contains(&"Kubernetes"), "{skills:?}");
        assert_eq!(v["education"][0]["start"], "2013");
        assert!(v["education"][0]["institution"].as_str().unwrap().contains("National Institute of Technology"));
        assert!(v["certifications"][0]["name"].as_str().unwrap().starts_with("AWS Certified"));

        let props = basic(text, &MasterProfile::default());
        assert!(props.iter().all(|p| p.uncertain));
        let profile = props.iter().find(|p| p.kind == "profile").unwrap();
        assert_eq!(profile.data["email"], "ravi.kumar@example.com");
        assert_eq!(profile.data["linkedin_url"], "https://linkedin.com/in/ravikumar");
        assert!(profile.data["phone"].as_str().unwrap().contains("98765"));
    }

    #[test]
    fn values_are_clipped_to_column_limits() {
        let long = "x".repeat(260);
        let fitted = fit_to_columns("experience", &json!({ "company_name": long, "employment_type": long, "description": long }));
        assert_eq!(fitted["company_name"].as_str().unwrap().chars().count(), 200);
        assert_eq!(fitted["employment_type"].as_str().unwrap().chars().count(), 50);
        assert_eq!(fitted["description"].as_str().unwrap().chars().count(), 260);
        assert_eq!(fit_to_columns("profile", &json!({ "phone": "+91 98765 43210 ext 1234567890123" }))["phone"].as_str().unwrap().chars().count(), 30);
    }

    #[test]
    fn edits_are_validated() {
        let data = json!({ "company_name": "PayCo", "job_title": "Engineer", "start_date": null, "is_current": false });
        let merged = merge_edit("experience", &data, &json!({ "start_date": "2020-02", "achievements": [" Did X ", ""] })).unwrap();
        assert_eq!(merged["start_date"], "2020-02-01");
        assert_eq!(merged["achievements"], json!(["Did X"]));
        assert!(merge_edit("experience", &data, &json!({ "profile_id": "x" })).is_err());
        assert!(merge_edit("experience", &data, &json!({ "start_date": "someday" })).is_err());
        assert!(merge_edit("experience", &data, &json!({ "company_name": "" })).is_err());
        let current = merge_edit("experience", &json!({ "company_name": "A", "job_title": "B", "end_date": "2020-01-01" }), &json!({ "is_current": true })).unwrap();
        assert!(current["end_date"].is_null());
    }
}
