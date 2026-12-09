//! Import an existing resume: the original file and its text are stored
//! as-is (never modified), Ollama extracts candidate profile records, and the
//! user chooses which ones to add to the existing profile tables. Records
//! that already exist are flagged and never duplicated.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;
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

/// Extract text from an uploaded file. PDF is not supported (paste text).
pub fn extract_text(file_name: &str, content_type: &str, bytes: &[u8]) -> Result<String, String> {
    let lower = file_name.to_lowercase();
    let ct = content_type.to_lowercase();
    if lower.ends_with(".docx") || ct.contains("wordprocessingml") {
        return docx_text(bytes);
    }
    if lower.ends_with(".pdf") || ct.contains("pdf") {
        return Err("PDF text extraction is not supported. Open the PDF, copy all of its text and paste it instead.".into());
    }
    if lower.ends_with(".doc") {
        return Err("Legacy .doc files are not supported. Save the resume as .docx or paste its text.".into());
    }
    let text = String::from_utf8(bytes.to_vec())
        .map_err(|_| "The file is not UTF-8 text. Upload .docx or .txt, or paste the text.".to_string())?;
    Ok(normalize_whitespace(&text))
}

// ---------------------------------------------------------------------------
// AI extraction
// ---------------------------------------------------------------------------

/// One extracted record awaiting the user's review.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Proposal {
    pub key: String,
    /// experience | project | skill | education | certification
    pub kind: String,
    pub label: String,
    /// Fields named exactly like the target table's columns.
    pub data: Value,
    /// Existing profile record with the same identity, if any.
    pub duplicate_of: Option<String>,
    /// Key text (company, title, name...) was found in the original resume.
    pub found_in_text: bool,
}

fn extraction_schema() -> Value {
    let s = json!({ "type": "string" });
    let strings = json!({ "type": "array", "items": { "type": "string" } });
    json!({
        "type": "object",
        "properties": {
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
3. achievements: the resume's bullet points for that job, verbatim.\n\
4. Leave a field empty when the resume does not state it.";

/// "2021-04" / "2021" / "Apr 2021" → first day of that month.
pub fn parse_date(value: &str) -> Option<NaiveDate> {
    let v = value.trim();
    if v.is_empty() {
        return None;
    }
    if let Ok(d) = NaiveDate::parse_from_str(&format!("{v}-01"), "%Y-%m-%d") {
        return Some(d);
    }
    if let Ok(d) = NaiveDate::parse_from_str(v, "%Y-%m-%d") {
        return Some(d);
    }
    if let Ok(d) = NaiveDate::parse_from_str(&format!("01 {v}"), "%d %b %Y") {
        return Some(d);
    }
    if let Ok(d) = NaiveDate::parse_from_str(&format!("01 {v}"), "%d %B %Y") {
        return Some(d);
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

fn date_value(v: &Value, key: &str) -> Value {
    parse_date(&string_field(v, key)).map_or(Value::Null, |d| Value::String(d.to_string()))
}

fn same(a: &str, b: &str) -> bool {
    !a.trim().is_empty() && a.trim().eq_ignore_ascii_case(b.trim())
}

/// Turn model output into reviewable proposals (pure; tested).
pub fn proposals(value: &Value, profile: &MasterProfile, original_text: &str) -> Vec<Proposal> {
    let text_lower = original_text.to_lowercase();
    let found = |s: &str| !s.trim().is_empty() && text_lower.contains(&s.trim().to_lowercase());
    let mut out: Vec<Proposal> = Vec::new();
    let mut push = |kind: &str, label: String, data: Value, duplicate_of: Option<Uuid>, found_in_text: bool| {
        let key = format!("{kind}-{}", fnv1a64(&[kind, &label.to_lowercase()]));
        if out.iter().any(|p| p.key == key) {
            return;
        }
        out.push(Proposal { key, kind: kind.into(), label, data, duplicate_of: duplicate_of.map(|d| d.to_string()), found_in_text });
    };
    let items = |key: &str| value.get(key).and_then(Value::as_array).cloned().unwrap_or_default();

    for e in items("experiences") {
        let company = string_field(&e, "company_name");
        let title = string_field(&e, "job_title");
        if company.is_empty() || title.is_empty() {
            continue;
        }
        let current = e.get("is_current").and_then(Value::as_bool).unwrap_or(false);
        let dup = profile
            .experiences
            .iter()
            .find(|x| same(&x.company_name, &company) && same(&x.job_title, &title))
            .map(|x| x.id);
        let data = json!({
            "company_name": truncate(&company, 200), "job_title": truncate(&title, 200),
            "location": opt(&e, "location"), "employment_type": opt(&e, "employment_type"),
            "start_date": date_value(&e, "start"),
            "end_date": if current { Value::Null } else { date_value(&e, "end") },
            "is_current": current, "description": opt(&e, "description"),
            "achievements": strings_field(&e, "achievements", 20),
        });
        push("experience", format!("{title} @ {company}"), data, dup, found(&company) && found(&title));
    }
    for p in items("projects") {
        let name = string_field(&p, "name");
        if name.is_empty() {
            continue;
        }
        let dup = profile.projects.iter().find(|x| same(&x.name, &name)).map(|x| x.id);
        let data = json!({
            "name": truncate(&name, 200), "role": opt(&p, "role"), "description": opt(&p, "description"),
            "technologies": strings_field(&p, "technologies", 20), "outcomes": opt(&p, "outcomes"),
            "project_url": opt(&p, "url"),
        });
        push("project", format!("Project: {name}"), data, dup, found(&name));
    }
    for s in items("skills") {
        let name = string_field(&s, "name");
        if name.is_empty() || name.chars().count() > 150 {
            continue;
        }
        let dup = profile.skills.iter().find(|x| same(&x.name, &name)).map(|x| x.id);
        let data = json!({ "name": name, "category": opt(&s, "category") });
        push("skill", format!("Skill: {name}"), data, dup, found(&name));
    }
    for ed in items("education") {
        let institution = string_field(&ed, "institution");
        if institution.is_empty() {
            continue;
        }
        let degree = string_field(&ed, "degree");
        let dup = profile
            .education
            .iter()
            .find(|x| same(&x.institution, &institution) && (degree.is_empty() || x.degree.as_deref().is_some_and(|d| same(d, &degree))))
            .map(|x| x.id);
        let data = json!({
            "institution": truncate(&institution, 200), "degree": opt(&ed, "degree"),
            "field_of_study": opt(&ed, "field_of_study"), "grade": opt(&ed, "grade"),
            "start_date": date_value(&ed, "start"), "end_date": date_value(&ed, "end"),
        });
        push("education", format!("{} {institution}", degree).trim().to_string(), data, dup, found(&institution));
    }
    for c in items("certifications") {
        let name = string_field(&c, "name");
        if name.is_empty() {
            continue;
        }
        let dup = profile.certifications.iter().find(|x| same(&x.name, &name)).map(|x| x.id);
        let data = json!({
            "name": truncate(&name, 200), "issuing_organization": opt(&c, "issuing_organization"),
            "issue_date": date_value(&c, "issue_date"),
        });
        push("certification", format!("Certification: {name}"), data, dup, found(&name));
    }
    out
}

pub async fn extract(cfg: &OllamaConfig, text: &str, profile: &MasterProfile) -> Result<Vec<Proposal>, OllamaError> {
    let user = format!("<resume>\n{}\n</resume>\n\nExtract the records as JSON.", truncate(text, 14_000));
    let content = ollama::chat_json(cfg, EXTRACT_PROMPT, &user, &extraction_schema()).await?;
    let value = extract_json(&content).map_err(OllamaError::BadResponse)?;
    Ok(proposals(&value, profile, text))
}

/// Insert accepted proposals into the existing profile tables. Duplicates are
/// skipped. Returns (kind, label, new id) per inserted record.
pub async fn apply(
    pool: &PgPool,
    profile_id: Uuid,
    accepted: &[Proposal],
) -> Result<(Vec<(String, String, Uuid)>, Vec<String>), sqlx::Error> {
    let mut inserted = Vec::new();
    let mut skipped = Vec::new();
    for p in accepted {
        if p.duplicate_of.is_some() {
            skipped.push(format!("{} already exists in your profile.", p.label));
            continue;
        }
        let (table, columns): (&str, &[&str]) = match p.kind.as_str() {
            "experience" => ("work_experiences", &["company_name", "job_title", "location", "employment_type", "start_date", "end_date", "is_current", "description", "achievements"]),
            "project" => ("projects", &["name", "role", "description", "technologies", "outcomes", "project_url"]),
            "skill" => ("skills", &["name", "category"]),
            "education" => ("education", &["institution", "degree", "field_of_study", "grade", "start_date", "end_date"]),
            "certification" => ("certifications", &["name", "issuing_organization", "issue_date"]),
            _ => {
                skipped.push(format!("Unknown record type for {}.", p.label));
                continue;
            }
        };
        let column_list = columns.join(", ");
        let select_list = columns.iter().map(|c| format!("r.{c}")).collect::<Vec<_>>().join(", ");
        // Table and column names are fixed above; values go through
        // jsonb_populate_record (same approach as the career API).
        let sql = format!(
            "INSERT INTO {table} (profile_id, {column_list})
             SELECT $1, {select_list} FROM jsonb_populate_record(NULL::{table}, $2::jsonb) AS r
             ON CONFLICT DO NOTHING
             RETURNING id"
        );
        let id = sqlx::query_scalar::<_, Uuid>(&sql)
            .bind(profile_id)
            .bind(p.data.to_string())
            .fetch_optional(pool)
            .await?;
        match id {
            Some(id) => inserted.push((p.kind.clone(), p.label.clone(), id)),
            None => skipped.push(format!("{} already exists in your profile.", p.label)),
        }
    }
    Ok((inserted, skipped))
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

    #[test]
    fn extracts_docx_text_from_exported_resume() {
        let p = sample_profile();
        let jd = crate::resume::jd::JdProfile::default();
        let content = crate::resume::generate::base_content(&p, &jd, &crate::resume::story::rules_story(&jd, &p));
        let docx = export::to_docx(&content);
        let text = extract_text("resume.docx", "", &docx).unwrap();
        assert!(text.contains("Asha Rao"));
        assert!(text.contains("Reduced p99 latency of the ledger service by 40%"));
        assert!(extract_text("cv.pdf", "application/pdf", b"%PDF").is_err());
        assert_eq!(extract_text("cv.txt", "text/plain", b"Line 1\r\n\r\n\r\nLine 2").unwrap(), "Line 1\n\nLine 2");
    }

    #[test]
    fn parses_dates() {
        assert_eq!(parse_date("2021-04"), NaiveDate::from_ymd_opt(2021, 4, 1));
        assert_eq!(parse_date("2019"), NaiveDate::from_ymd_opt(2019, 1, 1));
        assert_eq!(parse_date("Apr 2021"), NaiveDate::from_ymd_opt(2021, 4, 1));
        assert_eq!(parse_date("Present"), None);
    }

    #[test]
    fn proposals_flag_duplicates_and_text_presence() {
        let p = sample_profile();
        let value = json!({
            "experiences": [
                { "company_name": "PayCo", "job_title": "Senior Software Engineer", "start": "2021-04", "is_current": true },
                { "company_name": "NewCo", "job_title": "Intern", "start": "2017-06", "end": "2017-08", "achievements": ["Wrote tests"] },
                { "company_name": "", "job_title": "Ghost" }
            ],
            "projects": [], "skills": [{ "name": "rust" }, { "name": "Terraform" }],
            "education": [], "certifications": []
        });
        let text = "PayCo — Senior Software Engineer\nNewCo Intern\nSkills: Rust, Terraform";
        let props = proposals(&value, &p, text);
        assert_eq!(props.len(), 4);
        let payco = props.iter().find(|x| x.label.contains("PayCo")).unwrap();
        assert!(payco.duplicate_of.is_some());
        let newco = props.iter().find(|x| x.label.contains("NewCo")).unwrap();
        assert!(newco.duplicate_of.is_none());
        assert!(newco.found_in_text);
        assert_eq!(newco.data["start_date"], "2017-06-01");
        assert_eq!(newco.data["achievements"][0], "Wrote tests");
        assert!(props.iter().find(|x| x.label == "Skill: rust").unwrap().duplicate_of.is_some());
        assert!(props.iter().find(|x| x.label == "Skill: Terraform").unwrap().duplicate_of.is_none());
    }
}
