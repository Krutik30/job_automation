//! Supported job sources with public posting APIs: Greenhouse, Lever, Ashby.

use chrono::{DateTime, NaiveDate};
use serde_json::Value;

use super::{JobInput, http_client, text::html_to_text};

pub const SUPPORTED_SOURCES: &[&str] = &["greenhouse", "lever", "ashby"];

pub fn prettify_slug(slug: &str) -> String {
    slug.split(['-', '_'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn valid_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= 100
        && slug.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
}

async fn get_json(url: &str) -> Result<Value, String> {
    let response = http_client()
        .get(url)
        .header("accept", "application/json")
        .send()
        .await
        .map_err(|e| format!("Request to job source failed: {e}"))?;

    let status = response.status();
    if status.as_u16() == 404 {
        return Err("Job board or posting not found. Check the board name / URL.".into());
    }
    if !status.is_success() {
        return Err(format!("Job source responded with HTTP {status}"));
    }
    response
        .json::<Value>()
        .await
        .map_err(|e| format!("Job source returned invalid JSON: {e}"))
}

fn s(v: &Value, key: &str) -> Option<String> {
    v.get(key)
        .and_then(|x| match x {
            Value::String(s) => Some(s.trim().to_string()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        })
        .filter(|s| !s.is_empty())
}

fn date_from_iso(value: Option<String>) -> Option<NaiveDate> {
    let value = value?;
    NaiveDate::parse_from_str(value.get(..10)?, "%Y-%m-%d").ok()
}

fn date_from_millis(value: Option<&Value>) -> Option<NaiveDate> {
    let ms = value?.as_i64()?;
    DateTime::from_timestamp_millis(ms).map(|d| d.date_naive())
}

fn arrangement_from_text(location: Option<&str>) -> Option<String> {
    let l = location?.to_lowercase();
    if l.contains("hybrid") {
        Some("hybrid".into())
    } else if l.contains("remote") {
        Some("remote".into())
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Greenhouse
// ---------------------------------------------------------------------------

fn greenhouse_to_input(job: &Value, board: &str, company: &str) -> JobInput {
    let location = job.get("location").and_then(|l| s(l, "name"));
    let description = s(job, "content").map(|c| html_to_text(&c)).unwrap_or_default();
    JobInput {
        company: s(job, "company_name").unwrap_or_else(|| company.to_string()),
        title: s(job, "title").unwrap_or_default(),
        work_arrangement: arrangement_from_text(location.as_deref()),
        location,
        source: Some("greenhouse".into()),
        source_job_id: s(job, "id").map(|id| format!("{board}:{id}")),
        job_url: s(job, "absolute_url"),
        description: Some(description),
        posted_at: date_from_iso(s(job, "first_published").or_else(|| s(job, "updated_at"))),
        ..Default::default()
    }
}

async fn greenhouse_company(board: &str) -> String {
    let url = format!("https://boards-api.greenhouse.io/v1/boards/{board}");
    get_json(&url)
        .await
        .ok()
        .and_then(|v| s(&v, "name"))
        .unwrap_or_else(|| prettify_slug(board))
}

pub async fn greenhouse_board(board: &str) -> Result<Vec<JobInput>, String> {
    let company = greenhouse_company(board).await;
    let url = format!("https://boards-api.greenhouse.io/v1/boards/{board}/jobs?content=true");
    let data = get_json(&url).await?;
    Ok(data
        .get("jobs")
        .and_then(Value::as_array)
        .map(|jobs| jobs.iter().map(|j| greenhouse_to_input(j, board, &company)).collect())
        .unwrap_or_default())
}

pub async fn greenhouse_job(board: &str, id: &str) -> Result<JobInput, String> {
    let company = greenhouse_company(board).await;
    let url = format!("https://boards-api.greenhouse.io/v1/boards/{board}/jobs/{id}");
    let data = get_json(&url).await?;
    Ok(greenhouse_to_input(&data, board, &company))
}

// ---------------------------------------------------------------------------
// Lever
// ---------------------------------------------------------------------------

fn lever_to_input(job: &Value, company_slug: &str) -> JobInput {
    let categories = job.get("categories").cloned().unwrap_or(Value::Null);
    let location = s(&categories, "location");

    let mut description = s(job, "descriptionPlain")
        .or_else(|| s(job, "description").map(|d| html_to_text(&d)))
        .unwrap_or_default();
    if let Some(lists) = job.get("lists").and_then(Value::as_array) {
        for list in lists {
            let heading = s(list, "text").unwrap_or_default();
            let content = s(list, "content").map(|c| html_to_text(&c)).unwrap_or_default();
            description.push_str(&format!("\n\n{heading}\n{content}"));
        }
    }
    if let Some(extra) = s(job, "additionalPlain").or_else(|| s(job, "additional").map(|a| html_to_text(&a))) {
        description.push_str(&format!("\n\n{extra}"));
    }

    let workplace = s(job, "workplaceType").map(|w| w.to_lowercase());
    let work_arrangement = match workplace.as_deref() {
        Some("remote") => Some("remote".to_string()),
        Some("hybrid") => Some("hybrid".to_string()),
        Some("onsite") | Some("on-site") => Some("onsite".to_string()),
        _ => arrangement_from_text(location.as_deref()),
    };

    let salary = job.get("salaryRange");
    let salary_min = salary.and_then(|r| r.get("min")).and_then(Value::as_i64);
    let salary_max = salary.and_then(|r| r.get("max")).and_then(Value::as_i64);
    let salary_currency = salary.and_then(|r| s(r, "currency"));
    let salary_text = s(job, "salaryDescriptionPlain").or_else(|| match (salary_min, salary_max) {
        (Some(min), Some(max)) => Some(format!(
            "{} {min} - {max}{}",
            salary_currency.clone().unwrap_or_default(),
            salary
                .and_then(|r| s(r, "interval"))
                .map(|i| format!(" ({i})"))
                .unwrap_or_default()
        ).trim().to_string()),
        _ => None,
    });

    JobInput {
        company: prettify_slug(company_slug),
        title: s(job, "text").unwrap_or_default(),
        location,
        work_arrangement,
        employment_type: s(&categories, "commitment"),
        salary_text,
        salary_min,
        salary_max,
        salary_currency,
        source: Some("lever".into()),
        source_job_id: s(job, "id"),
        job_url: s(job, "hostedUrl"),
        description: Some(description.trim().to_string()),
        posted_at: date_from_millis(job.get("createdAt")),
        ..Default::default()
    }
}

pub async fn lever_board(company: &str) -> Result<Vec<JobInput>, String> {
    let url = format!("https://api.lever.co/v0/postings/{company}?mode=json");
    let data = get_json(&url).await?;
    Ok(data
        .as_array()
        .map(|jobs| jobs.iter().map(|j| lever_to_input(j, company)).collect())
        .unwrap_or_default())
}

pub async fn lever_job(company: &str, id: &str) -> Result<JobInput, String> {
    let url = format!("https://api.lever.co/v0/postings/{company}/{id}?mode=json");
    let data = get_json(&url).await?;
    Ok(lever_to_input(&data, company))
}

// ---------------------------------------------------------------------------
// Ashby
// ---------------------------------------------------------------------------

fn ashby_to_input(job: &Value, org: &str) -> JobInput {
    let location = s(job, "location");
    let workplace = s(job, "workplaceType").map(|w| w.to_lowercase());
    let is_remote = job.get("isRemote").and_then(Value::as_bool).unwrap_or(false);
    let work_arrangement = match workplace.as_deref() {
        Some("remote") => Some("remote".into()),
        Some("hybrid") => Some("hybrid".into()),
        Some("onsite") | Some("on-site") => Some("onsite".into()),
        _ if is_remote => Some("remote".into()),
        _ => arrangement_from_text(location.as_deref()),
    };
    let description = s(job, "descriptionPlain")
        .or_else(|| s(job, "descriptionHtml").map(|d| html_to_text(&d)))
        .unwrap_or_default();
    let salary_text = job
        .get("compensation")
        .and_then(|c| s(c, "compensationTierSummary").or_else(|| s(c, "scrapeableCompensationSalarySummary")));
    let employment_type = s(job, "employmentType").map(|t| match t.as_str() {
        "FullTime" => "Full-time".to_string(),
        "PartTime" => "Part-time".to_string(),
        "Contract" => "Contract".to_string(),
        "Intern" => "Internship".to_string(),
        "Temporary" => "Temporary".to_string(),
        other => other.to_string(),
    });

    JobInput {
        company: prettify_slug(org),
        title: s(job, "title").unwrap_or_default(),
        location,
        work_arrangement,
        employment_type,
        salary_text,
        source: Some("ashby".into()),
        source_job_id: s(job, "id"),
        job_url: s(job, "jobUrl").or_else(|| s(job, "applyUrl")),
        description: Some(description),
        posted_at: date_from_iso(s(job, "publishedAt")),
        ..Default::default()
    }
}

pub async fn ashby_board(org: &str) -> Result<Vec<JobInput>, String> {
    let url = format!("https://api.ashbyhq.com/posting-api/job-board/{org}?includeCompensation=true");
    let data = get_json(&url).await?;
    Ok(data
        .get("jobs")
        .and_then(Value::as_array)
        .map(|jobs| jobs.iter().map(|j| ashby_to_input(j, org)).collect())
        .unwrap_or_default())
}

pub async fn ashby_job(org: &str, id: &str) -> Result<JobInput, String> {
    ashby_board(org)
        .await?
        .into_iter()
        .find(|j| j.source_job_id.as_deref() == Some(id))
        .ok_or_else(|| "Posting not found on the Ashby job board (it may have closed).".to_string())
}

// ---------------------------------------------------------------------------
// Board import
// ---------------------------------------------------------------------------

pub async fn fetch_board(source: &str, board: &str) -> Result<Vec<JobInput>, String> {
    if !valid_slug(board) {
        return Err("Board name may only contain letters, numbers, '-', '_' and '.'".into());
    }
    match source {
        "greenhouse" => greenhouse_board(board).await,
        "lever" => lever_board(board).await,
        "ashby" => ashby_board(board).await,
        _ => Err(format!(
            "Unsupported source '{source}'. Supported: {}",
            SUPPORTED_SOURCES.join(", ")
        )),
    }
}

/// Filter board results by title keywords and location text.
pub fn filter_jobs(jobs: Vec<JobInput>, keywords: &str, location: &str) -> Vec<JobInput> {
    let keywords: Vec<String> = keywords
        .split(',')
        .map(|k| k.trim().to_lowercase())
        .filter(|k| !k.is_empty())
        .collect();
    let location = location.trim().to_lowercase();

    jobs.into_iter()
        .filter(|j| !j.title.is_empty())
        .filter(|j| {
            let title = j.title.to_lowercase();
            keywords.is_empty() || keywords.iter().any(|k| title.contains(k.as_str()))
        })
        .filter(|j| {
            if location.is_empty() {
                return true;
            }
            let loc = j.location.clone().unwrap_or_default().to_lowercase();
            loc.contains(&location)
                || (location == "remote" && j.work_arrangement.as_deref() == Some("remote"))
        })
        .collect()
}
