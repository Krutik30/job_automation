//! Job source adapters for public job board APIs: Greenhouse, Lever, Ashby,
//! Recruitee, Workable, SmartRecruiters (company boards) and Remotive, Jobicy, Remote OK (feeds).
//! Source metadata for the UI (integration status, filters, limitations,
//! unavailable sites) lives in `jobs/catalog.rs`.
//!
//! Every source implements [`SourceAdapter`]. Callers (board import, board
//! preview, and the collection engine) only use the trait and [`registry`],
//! so adding a source means adding one module and one registry entry.
//!
//! Adapters return [`SourcePosting`]s: the canonical [`JobInput`] fields plus
//! source metadata (native id, application URL, department, raw metadata,
//! content hash). Malformed records are reported as [`RejectedRecord`]s
//! instead of failing the whole board.

pub mod adzuna;
pub mod ashby;
pub mod greenhouse;
pub mod http;
pub mod jobicy;
pub mod jooble;
pub mod lever;
pub mod recruitee;
pub mod remoteok;
pub mod remotive;
pub mod smartrecruiters;
pub mod workable;

use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;
use serde_json::Value;
use std::{collections::HashSet, future::Future, pin::Pin};

use super::{JobInput, clean_opt};

pub use self::http::{SourceContext, SourceError, SourceErrorKind};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Company job-board sources (need a configured board identifier).
pub const SUPPORTED_SOURCES: &[&str] = &[greenhouse::ID, lever::ID, ashby::ID, recruitee::ID, workable::ID, smartrecruiters::ID];

/// Free public aggregator feeds (keyword search, no board needed).
pub const FEED_SOURCES: &[&str] = &[remotive::ID, jobicy::ID, remoteok::ID, adzuna::ID, jooble::ID];

/// Environment variables a feed needs (names only; empty = no credentials).
pub fn feed_credentials(id: &str) -> &'static [&'static str] {
    match id {
        adzuna::ID => adzuna::CREDENTIALS,
        jooble::ID => jooble::CREDENTIALS,
        _ => &[],
    }
}

/// A feed can be queried now (credentials present when required).
pub fn feed_ready(id: &str) -> bool {
    match id {
        adzuna::ID => adzuna::configured(),
        jooble::ID => jooble::configured(),
        _ => FEED_SOURCES.contains(&id),
    }
}

/// Human-readable source name, used for attribution in the UI.
pub fn source_name(id: &str) -> &'static str {
    match id {
        remotive::ID => remotive::NAME,
        jobicy::ID => jobicy::NAME,
        remoteok::ID => remoteok::NAME,
        adzuna::ID => adzuna::NAME,
        jooble::ID => jooble::NAME,
        greenhouse::ID => "Greenhouse",
        lever::ID => "Lever",
        ashby::ID => "Ashby",
        recruitee::ID => "Recruitee",
        workable::ID => "Workable",
        smartrecruiters::ID => "SmartRecruiters",
        "manual" => "Manual",
        "web" => "Employer site (web discovery)",
        "web_search" => "Web search discovery",
        "ats_boards" => "Company ATS boards",
        "career_pages" => "Career page crawl",
        _ => "Other",
    }
}

/// Query passed to aggregator feeds.
#[derive(Debug, Clone, Default)]
pub struct FeedQuery {
    pub keywords: Vec<String>,
    /// Requested number of results (sources clamp to their own limits).
    pub limit: usize,
    /// Location for sources that require one (Jooble); India-wide when None.
    pub location: Option<String>,
}

impl FeedQuery {
    /// Server-side search term, only when exactly one keyword is configured.
    pub fn single_keyword(&self) -> Option<String> {
        match self.keywords.as_slice() {
            [one] if !one.trim().is_empty() => Some(one.trim().to_string()),
            _ => None,
        }
    }
}

/// Fetch one aggregator feed.
pub async fn fetch_feed(
    ctx: &SourceContext,
    source: &str,
    query: &FeedQuery,
) -> Result<BoardFetch, SourceError> {
    match source {
        remotive::ID => remotive::fetch(ctx, query).await,
        jobicy::ID => jobicy::fetch(ctx, query).await,
        remoteok::ID => remoteok::fetch(ctx, query).await,
        adzuna::ID => adzuna::fetch(ctx, query).await,
        jooble::ID => jooble::fetch(ctx, query).await,
        other => Err(SourceError::unsupported(format!(
            "Unsupported feed '{other}'. Supported: {}",
            FEED_SOURCES.join(", ")
        ))),
    }
}

/// Percent-encode a query-string value.
pub fn encode_query(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Adapter contract
// ---------------------------------------------------------------------------

/// What a source can provide. Not every source supports the same fields.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct SourceCapabilities {
    /// Listing endpoint is paginated.
    pub pagination: bool,
    /// Dedicated single-posting endpoint exists.
    pub posting_detail: bool,
    /// Source provides an application URL distinct from the posting URL.
    pub separate_apply_url: bool,
    /// Structured compensation data may be present.
    pub compensation: bool,
    /// Structured employment type may be present.
    pub employment_type: bool,
    /// Structured remote/hybrid/on-site field may be present.
    pub workplace_type: bool,
}

pub trait SourceAdapter: Send + Sync {
    /// Stable identifier stored in `jobs.source` (e.g. "greenhouse").
    fn id(&self) -> &'static str;
    fn display_name(&self) -> &'static str;
    fn capabilities(&self) -> SourceCapabilities;
    /// Example of an accepted board identifier, for UI hints.
    fn board_hint(&self) -> &'static str;
    /// Extract the board identifier from one of this source's URLs.
    fn board_from_url(&self, url: &ParsedUrl) -> Option<String>;
    /// Fetch all public postings on a board.
    fn fetch_board<'a>(
        &'a self,
        ctx: &'a SourceContext,
        board: &'a str,
    ) -> BoxFuture<'a, Result<BoardFetch, SourceError>>;
    /// Fetch a single posting by its source-native id.
    fn fetch_posting<'a>(
        &'a self,
        ctx: &'a SourceContext,
        board: &'a str,
        posting_id: &'a str,
    ) -> BoxFuture<'a, Result<SourcePosting, SourceError>>;
}

static ADAPTERS: [&dyn SourceAdapter; 6] = [
    &greenhouse::Greenhouse,
    &lever::Lever,
    &ashby::Ashby,
    &recruitee::Recruitee,
    &workable::Workable,
    &smartrecruiters::SmartRecruiters,
];

/// All registered adapters.
pub fn registry() -> &'static [&'static dyn SourceAdapter] {
    &ADAPTERS
}

pub fn adapter(source: &str) -> Option<&'static dyn SourceAdapter> {
    let source = source.trim().to_ascii_lowercase();
    registry().iter().copied().find(|a| a.id() == source)
}

fn unsupported(source: &str) -> SourceError {
    SourceError::unsupported(format!(
        "Unsupported source '{source}'. Supported: {}",
        SUPPORTED_SOURCES.join(", ")
    ))
}

/// Resolve user input (board slug or board/posting URL) to an adapter and a
/// board identifier. `source` may be omitted when `input` is a URL.
pub fn resolve_board(
    source: Option<&str>,
    input: &str,
) -> Result<(&'static dyn SourceAdapter, String), SourceError> {
    let input = input.trim();
    if input.is_empty() {
        return Err(SourceError::invalid_board("Board name or URL is required"));
    }
    let source = source.map(str::trim).filter(|s| !s.is_empty());

    if let Some(url) = parse_http_url(input) {
        return match source {
            Some(source) => {
                let adapter = adapter(source).ok_or_else(|| unsupported(source))?;
                let board = adapter.board_from_url(&url).ok_or_else(|| {
                    SourceError::invalid_board(format!(
                        "This URL is not a recognised {} board URL (example: {}).",
                        adapter.display_name(),
                        adapter.board_hint()
                    ))
                })?;
                Ok((adapter, board))
            }
            None => registry()
                .iter()
                .find_map(|a| a.board_from_url(&url).map(|board| (*a, board)))
                .ok_or_else(|| {
                    SourceError::invalid_board(format!(
                        "Could not recognise a supported job board in this URL. Supported: {}",
                        SUPPORTED_SOURCES.join(", ")
                    ))
                }),
        };
    }

    let source = source.ok_or_else(|| {
        SourceError::invalid_board("Choose a source, or paste the full job board URL")
    })?;
    let adapter = adapter(source).ok_or_else(|| unsupported(source))?;
    ensure_slug(input)?;
    Ok((adapter, input.to_string()))
}

pub fn valid_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= 100
        && slug
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
}

pub(crate) fn ensure_slug(board: &str) -> Result<(), SourceError> {
    if valid_slug(board) {
        Ok(())
    } else {
        Err(SourceError::invalid_board(
            "Board name may only contain letters, numbers, '-', '_' and '.'",
        ))
    }
}

// ---------------------------------------------------------------------------
// URL parsing
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct ParsedUrl {
    /// Lowercased host without a leading "www.".
    pub host: String,
    pub segments: Vec<String>,
    pub query: String,
}

impl ParsedUrl {
    pub fn segment(&self, index: usize) -> Option<&str> {
        self.segments.get(index).map(String::as_str)
    }

    pub fn query_param(&self, key: &str) -> Option<String> {
        self.query.split('&').find_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            k.eq_ignore_ascii_case(key).then(|| v.to_string())
        })
    }
}

pub fn parse_http_url(input: &str) -> Option<ParsedUrl> {
    let lower = input.to_ascii_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        return None;
    }
    let (_, rest) = input.split_once("://")?;
    let rest = rest.split('#').next().unwrap_or(rest);
    let (host_path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (host, path) = match host_path.find('/') {
        Some(i) => (&host_path[..i], &host_path[i..]),
        None => (host_path, ""),
    };
    let host = host.to_ascii_lowercase();
    let host = host.split(':').next().unwrap_or(&host).to_string();
    let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
    Some(ParsedUrl {
        host,
        segments: path
            .split('/')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect(),
        query: query.to_string(),
    })
}

// ---------------------------------------------------------------------------
// Results
// ---------------------------------------------------------------------------

/// One posting from a source, normalized into canonical job fields while
/// keeping source-specific metadata.
#[derive(Debug, Clone, Serialize)]
pub struct SourcePosting {
    pub source: String,
    pub board: String,
    /// Source-native posting id (unprefixed).
    pub external_id: String,
    /// Canonical fields. `job.source_job_id` keeps the existing stored format
    /// (Greenhouse: "board:id", Lever/Ashby: id) so existing rows still match.
    pub job: JobInput,
    /// Employer application URL when the source provides one.
    pub apply_url: Option<String>,
    pub department: Option<String>,
    pub team: Option<String>,
    pub source_updated_at: Option<DateTime<Utc>>,
    /// Source-specific fields worth keeping (ids, offices, raw types…).
    pub metadata: Value,
    /// Stable hash of the normalized content, for change detection.
    pub content_hash: String,
    /// Non-fatal data quality notes.
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RejectedRecord {
    pub external_id: Option<String>,
    pub title: Option<String>,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SkippedRecord {
    pub external_id: Option<String>,
    pub title: Option<String>,
    pub reason: String,
}

pub enum ParseOutcome {
    Accepted(Box<SourcePosting>),
    Skipped(SkippedRecord),
    Rejected(RejectedRecord),
}

impl From<Result<SourcePosting, RejectedRecord>> for ParseOutcome {
    fn from(result: Result<SourcePosting, RejectedRecord>) -> Self {
        match result {
            Ok(posting) => ParseOutcome::Accepted(Box::new(posting)),
            Err(rejected) => ParseOutcome::Rejected(rejected),
        }
    }
}

impl ParseOutcome {
    /// Convert a single-posting parse into an adapter result.
    pub fn into_posting(self) -> Result<SourcePosting, SourceError> {
        match self {
            ParseOutcome::Accepted(posting) => Ok(*posting),
            ParseOutcome::Skipped(skipped) => Err(SourceError::not_found(skipped.reason)),
            ParseOutcome::Rejected(rejected) => Err(SourceError::invalid_response(format!(
                "The posting could not be used: {}",
                rejected.reason
            ))),
        }
    }
}

/// Result of fetching one board.
#[derive(Debug, Clone, Serialize)]
pub struct BoardFetch {
    pub source: String,
    pub board: String,
    pub company_name: Option<String>,
    pub pages: u32,
    /// Records returned by the source before validation.
    pub raw_count: usize,
    pub postings: Vec<SourcePosting>,
    pub rejected: Vec<RejectedRecord>,
    pub skipped: Vec<SkippedRecord>,
    pub warnings: Vec<String>,
    #[serde(skip)]
    seen: HashSet<String>,
}

impl BoardFetch {
    pub fn new(source: &str, board: &str) -> Self {
        Self {
            source: source.to_string(),
            board: board.to_string(),
            company_name: None,
            pages: 0,
            raw_count: 0,
            postings: Vec::new(),
            rejected: Vec::new(),
            skipped: Vec::new(),
            warnings: Vec::new(),
            seen: HashSet::new(),
        }
    }

    /// Number of distinct posting ids seen so far.
    pub fn distinct_ids(&self) -> usize {
        self.seen.len()
    }

    pub fn push(&mut self, outcome: ParseOutcome) {
        match outcome {
            ParseOutcome::Accepted(posting) => {
                if self.seen.insert(posting.external_id.clone()) {
                    self.postings.push(*posting);
                } else {
                    self.skipped.push(SkippedRecord {
                        external_id: Some(posting.external_id.clone()),
                        title: Some(posting.job.title.clone()),
                        reason: "Duplicate posting id in the source response".into(),
                    });
                }
            }
            ParseOutcome::Skipped(skipped) => {
                if let Some(id) = &skipped.external_id {
                    self.seen.insert(id.clone());
                }
                self.skipped.push(skipped);
            }
            ParseOutcome::Rejected(rejected) => self.rejected.push(rejected),
        }
    }
}

// ---------------------------------------------------------------------------
// Validation / normalization shared by adapters
// ---------------------------------------------------------------------------

/// Adapter output before validation.
#[derive(Debug, Default)]
pub struct Draft {
    pub external_id: Option<String>,
    pub job: JobInput,
    pub apply_url: Option<String>,
    pub department: Option<String>,
    pub team: Option<String>,
    pub source_updated_at: Option<DateTime<Utc>>,
    pub metadata: Value,
    pub warnings: Vec<String>,
}

pub(crate) fn rejected_not_object() -> RejectedRecord {
    RejectedRecord {
        external_id: None,
        title: None,
        reason: "Record is not a JSON object".into(),
    }
}

fn truncate_chars(value: &str, max: usize) -> String {
    value.chars().take(max).collect()
}

fn checked_url(value: Option<String>, label: &str, warnings: &mut Vec<String>) -> Option<String> {
    let value = clean_opt(value)?;
    let lower = value.to_ascii_lowercase();
    let valid = (lower.starts_with("http://") || lower.starts_with("https://"))
        && value.len() <= 2048
        && !value.chars().any(char::is_whitespace);
    if valid {
        Some(value)
    } else {
        warnings.push(format!("Ignored an invalid {label} supplied by the source."));
        None
    }
}

/// Validate and normalize a draft. Guarantees the resulting `job` passes
/// [`JobInput::clean`], so it can always be persisted.
pub fn finalize(source: &str, board: &str, mut d: Draft) -> Result<SourcePosting, RejectedRecord> {
    let title = d.job.title.trim().to_string();
    let Some(external_id) = clean_opt(d.external_id.take()) else {
        return Err(RejectedRecord {
            external_id: None,
            title: (!title.is_empty()).then(|| title.clone()),
            reason: "Posting has no source id".into(),
        });
    };
    if title.is_empty() {
        return Err(RejectedRecord {
            external_id: Some(external_id),
            title: None,
            reason: "Posting has no title".into(),
        });
    }
    if title.chars().count() > 250 {
        d.warnings.push("Title was longer than 250 characters and was shortened.".into());
    }
    d.job.title = truncate_chars(&title, 250);

    let company = d.job.company.trim().to_string();
    let company = if company.is_empty() { prettify_slug(board) } else { company };
    d.job.company = truncate_chars(&company, 200);
    d.job.source = Some(source.to_string());

    d.job.job_url = checked_url(d.job.job_url.take(), "posting URL", &mut d.warnings);
    d.apply_url = checked_url(d.apply_url.take(), "application URL", &mut d.warnings);
    if d.job.job_url.is_none() {
        d.job.job_url = d.apply_url.clone();
    }
    if d.job.job_url.is_none() {
        d.warnings.push("The source did not provide a posting or application URL.".into());
    }

    if d.job.salary_min.is_some_and(|v| v < 0) || d.job.salary_max.is_some_and(|v| v < 0) {
        d.job.salary_min = None;
        d.job.salary_max = None;
        d.warnings.push("Ignored negative salary values.".into());
    }
    if let (Some(min), Some(max)) = (d.job.salary_min, d.job.salary_max) {
        if max < min {
            d.job.salary_min = None;
            d.job.salary_max = None;
            d.warnings.push("Ignored a salary range whose maximum is below its minimum.".into());
        }
    }

    if d.job.description.as_deref().is_none_or(|v| v.trim().is_empty()) {
        d.warnings.push("The source did not provide a job description.".into());
    }

    if let Err(reason) = d.job.clone().clean() {
        return Err(RejectedRecord {
            external_id: Some(external_id),
            title: Some(d.job.title.clone()),
            reason,
        });
    }

    let content_hash = content_hash(&d.job, d.apply_url.as_deref());
    Ok(SourcePosting {
        source: source.to_string(),
        board: board.to_string(),
        external_id,
        job: d.job,
        apply_url: d.apply_url,
        department: clean_opt(d.department),
        team: clean_opt(d.team),
        source_updated_at: d.source_updated_at,
        metadata: d.metadata,
        content_hash,
        warnings: d.warnings,
    })
}

/// FNV-1a 64-bit: stable across Rust versions (unlike `DefaultHasher`), so
/// the value can be persisted and compared between runs.
pub fn fnv1a64(parts: &[&str]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for byte in part.as_bytes().iter().chain(std::iter::once(&0x1f_u8)) {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    format!("{hash:016x}")
}

fn content_hash(job: &JobInput, apply_url: Option<&str>) -> String {
    let posted = job.posted_at.map(|d| d.to_string()).unwrap_or_default();
    let salary_min = job.salary_min.map(|v| v.to_string()).unwrap_or_default();
    let salary_max = job.salary_max.map(|v| v.to_string()).unwrap_or_default();
    fnv1a64(&[
        job.title.trim(),
        job.company.trim(),
        job.location.as_deref().unwrap_or(""),
        job.work_arrangement.as_deref().unwrap_or(""),
        job.employment_type.as_deref().unwrap_or(""),
        job.salary_text.as_deref().unwrap_or(""),
        &salary_min,
        &salary_max,
        job.salary_currency.as_deref().unwrap_or(""),
        job.description.as_deref().unwrap_or("").trim(),
        job.job_url.as_deref().unwrap_or(""),
        apply_url.unwrap_or(""),
        &posted,
    ])
}

// ---------------------------------------------------------------------------
// Field helpers
// ---------------------------------------------------------------------------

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

/// Non-empty trimmed string (numbers are stringified).
pub(crate) fn str_field(v: &Value, key: &str) -> Option<String> {
    v.get(key)
        .and_then(|x| match x {
            Value::String(s) => Some(s.trim().to_string()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        })
        .filter(|s| !s.is_empty())
}

/// Strings from an array of strings or a single string.
pub(crate) fn strings_of(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::String(s)) if !s.trim().is_empty() => vec![s.trim().to_string()],
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

/// "full_time" / "full-time" / "FULL_TIME" → "Full-time".
pub(crate) fn pretty_job_type(value: &str) -> String {
    let lower = value.trim().to_lowercase().replace(['_', ' '], "-");
    let mut chars = lower.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

pub(crate) fn int_field(v: &Value, key: &str) -> Option<i64> {
    match v.get(key)? {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f.round() as i64)),
        Value::String(s) => s.replace(',', "").trim().parse::<f64>().ok().map(|f| f.round() as i64),
        _ => None,
    }
}

pub(crate) fn date_from_iso(value: Option<String>) -> Option<NaiveDate> {
    let value = value?;
    NaiveDate::parse_from_str(value.get(..10)?, "%Y-%m-%d").ok()
}

pub(crate) fn datetime_from_iso(value: Option<String>) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value?.trim())
        .ok()
        .map(|d| d.with_timezone(&Utc))
}

pub(crate) fn date_from_millis(value: Option<&Value>) -> Option<NaiveDate> {
    let ms = value?.as_i64()?;
    DateTime::from_timestamp_millis(ms).map(|d| d.date_naive())
}

/// Infer remote / hybrid from free-text location.
pub(crate) fn arrangement_from_text(location: Option<&str>) -> Option<String> {
    let l = location?.to_lowercase();
    if l.contains("hybrid") {
        Some("hybrid".into())
    } else if l.contains("remote") {
        Some("remote".into())
    } else {
        None
    }
}

/// Map structured workplace values ("Remote", "OnSite", "on-site",
/// "hybrid", "unspecified") to the canonical arrangement.
pub(crate) fn normalize_workplace(value: Option<String>) -> Option<String> {
    let v = value?
        .to_ascii_lowercase()
        .replace(['-', '_', ' '], "");
    match v.as_str() {
        "remote" => Some("remote".into()),
        "hybrid" => Some("hybrid".into()),
        "onsite" | "inoffice" | "office" | "inperson" => Some("onsite".into()),
        _ => None,
    }
}

/// Join a primary and secondary locations: "A | B | C (+2 more)".
pub(crate) fn join_locations(primary: Option<String>, secondary: Vec<String>) -> Option<String> {
    let mut all: Vec<String> = Vec::new();
    for loc in primary.into_iter().chain(secondary) {
        let loc = loc.trim().to_string();
        if !loc.is_empty() && !all.iter().any(|a| a.eq_ignore_ascii_case(&loc)) {
            all.push(loc);
        }
    }
    if all.is_empty() {
        return None;
    }
    let total = all.len();
    all.truncate(3);
    let mut joined = all.join(" | ");
    if total > 3 {
        joined.push_str(&format!(" (+{} more)", total - 3));
    }
    Some(joined)
}

// ---------------------------------------------------------------------------
// Compatibility wrappers used by URL extraction and board import
// ---------------------------------------------------------------------------

async fn posting_input(source: &str, board: &str, id: &str) -> Result<JobInput, String> {
    let adapter = adapter(source).ok_or_else(|| unsupported(source).message)?;
    adapter
        .fetch_posting(&SourceContext::default(), board, id)
        .await
        .map(|posting| posting.job)
        .map_err(|e| e.message)
}

pub async fn greenhouse_job(board: &str, id: &str) -> Result<JobInput, String> {
    posting_input(greenhouse::ID, board, id).await
}

pub async fn lever_job(company: &str, id: &str) -> Result<JobInput, String> {
    posting_input(lever::ID, company, id).await
}

pub async fn ashby_job(org: &str, id: &str) -> Result<JobInput, String> {
    posting_input(ashby::ID, org, id).await
}

/// Fetch a board and return only the valid postings as job inputs.
pub async fn fetch_board(source: &str, board: &str) -> Result<Vec<JobInput>, String> {
    let (adapter, board) = resolve_board(Some(source), board).map_err(|e| e.message)?;
    adapter
        .fetch_board(&SourceContext::default(), &board)
        .await
        .map(|fetch| fetch.postings.into_iter().map(|p| p.job).collect())
        .map_err(|e| e.message)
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
            let loc = j.location.clone().unwrap_or_default();
            super::locations::location_matches(&location, &loc)
                || (location == "remote" && j.work_arrangement.as_deref() == Some("remote"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_matches_supported_sources() {
        let ids: Vec<&str> = registry().iter().map(|a| a.id()).collect();
        assert_eq!(ids, SUPPORTED_SOURCES);
        assert!(adapter("Greenhouse").is_some());
        assert!(adapter("workday").is_none());
    }

    #[test]
    fn resolves_board_urls_and_slugs() {
        let cases = [
            (None, "https://boards.greenhouse.io/acme", "greenhouse", "acme"),
            (None, "https://job-boards.greenhouse.io/acme/jobs/123", "greenhouse", "acme"),
            (None, "https://boards.greenhouse.io/embed/job_board?for=acme", "greenhouse", "acme"),
            (None, "https://boards-api.greenhouse.io/v1/boards/acme/jobs", "greenhouse", "acme"),
            (None, "https://jobs.lever.co/acme/abc-123", "lever", "acme"),
            (None, "https://api.lever.co/v0/postings/acme?mode=json", "lever", "acme"),
            (None, "https://jobs.ashbyhq.com/acme", "ashby", "acme"),
            (None, "https://api.ashbyhq.com/posting-api/job-board/acme", "ashby", "acme"),
            (None, "https://acme.recruitee.com/o/backend-engineer", "recruitee", "acme"),
            (None, "https://apply.workable.com/acme/j/AB12CD34/", "workable", "acme"),
            (Some("lever"), "acme", "lever", "acme"),
        ];
        for (source, input, want_source, want_board) in cases {
            let (adapter, board) = resolve_board(source, input).unwrap_or_else(|e| panic!("{input}: {e}"));
            assert_eq!(adapter.id(), want_source, "{input}");
            assert_eq!(board, want_board, "{input}");
        }
    }

    fn error_kind(source: Option<&str>, input: &str) -> SourceErrorKind {
        match resolve_board(source, input) {
            Ok((adapter, board)) => panic!("{input} unexpectedly resolved to {}:{board}", adapter.id()),
            Err(e) => e.kind,
        }
    }

    #[test]
    fn rejects_bad_board_input() {
        assert_eq!(error_kind(None, "acme"), SourceErrorKind::InvalidBoard);
        assert_eq!(error_kind(Some("lever"), "ac me"), SourceErrorKind::InvalidBoard);
        assert_eq!(error_kind(Some("lever"), "  "), SourceErrorKind::InvalidBoard);
        assert_eq!(error_kind(Some("workday"), "acme"), SourceErrorKind::Unsupported);
        assert_eq!(error_kind(Some("lever"), "https://boards.greenhouse.io/acme"), SourceErrorKind::InvalidBoard);
        assert_eq!(error_kind(None, "https://example.com/careers"), SourceErrorKind::InvalidBoard);
    }

    #[test]
    fn finalize_validates_and_falls_back() {
        let draft = Draft {
            external_id: Some("42".into()),
            job: JobInput {
                title: "  Engineer ".into(),
                job_url: Some("javascript:alert(1)".into()),
                salary_min: Some(10),
                salary_max: Some(5),
                description: Some(String::new()),
                ..Default::default()
            },
            apply_url: Some("https://example.com/apply".into()),
            ..Default::default()
        };
        let posting = finalize("lever", "acme-corp", draft).expect("valid");
        assert_eq!(posting.job.title, "Engineer");
        assert_eq!(posting.job.company, "Acme Corp");
        assert_eq!(posting.job.source.as_deref(), Some("lever"));
        assert_eq!(posting.job.job_url.as_deref(), Some("https://example.com/apply"));
        assert_eq!(posting.job.salary_min, None);
        assert_eq!(posting.warnings.len(), 3);

        let missing_id = finalize("lever", "acme", Draft { job: JobInput { title: "X".into(), ..Default::default() }, ..Default::default() });
        assert_eq!(missing_id.unwrap_err().reason, "Posting has no source id");
        let missing_title = finalize("lever", "acme", Draft { external_id: Some("1".into()), ..Default::default() });
        assert_eq!(missing_title.unwrap_err().reason, "Posting has no title");
    }

    #[test]
    fn content_hash_is_stable_and_sensitive() {
        assert_eq!(fnv1a64(&["a", "b"]), fnv1a64(&["a", "b"]));
        assert_ne!(fnv1a64(&["ab", ""]), fnv1a64(&["a", "b"]));
        // No input bytes: the FNV-1a 64-bit offset basis.
        assert_eq!(fnv1a64(&[]), "cbf29ce484222325");
    }

    #[test]
    fn feed_helpers() {
        assert_eq!(pretty_job_type("full_time"), "Full-time");
        assert_eq!(pretty_job_type("CONTRACT"), "Contract");
        assert_eq!(encode_query("c++ dev"), "c%2B%2B%20dev");
        assert_eq!(strings_of(Some(&serde_json::json!("x"))), vec!["x"]);
        assert_eq!(strings_of(Some(&serde_json::json!(["a", 1, " b "]))), vec!["a", "b"]);
        let q = FeedQuery { keywords: vec!["rust".into()], limit: 10, ..Default::default() };
        assert_eq!(q.single_keyword().as_deref(), Some("rust"));
        let q = FeedQuery { keywords: vec!["rust".into(), "go".into()], limit: 10, ..Default::default() };
        assert_eq!(q.single_keyword(), None);
        assert_eq!(source_name("remoteok"), "Remote OK");
    }

    #[test]
    fn workplace_and_locations() {
        assert_eq!(normalize_workplace(Some("OnSite".into())).as_deref(), Some("onsite"));
        assert_eq!(normalize_workplace(Some("on-site".into())).as_deref(), Some("onsite"));
        assert_eq!(normalize_workplace(Some("unspecified".into())), None);
        assert_eq!(
            join_locations(Some("Pune".into()), vec!["pune".into(), "Remote".into(), "A".into(), "B".into()]).as_deref(),
            Some("Pune | Remote | A (+1 more)")
        );
    }
}
