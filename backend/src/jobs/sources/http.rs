//! HTTP access for source adapters: typed errors, bounded retries with
//! backoff, `Retry-After` handling and configurable base URLs (so tests can
//! point adapters at a local mock server instead of real job boards).

use reqwest::{
    StatusCode,
    header::{ACCEPT, HeaderMap, RETRY_AFTER},
};
use serde::Serialize;
use serde_json::Value;
use std::{collections::HashMap, fmt, sync::OnceLock, time::Duration};

/// Honest, generic identification for public API calls. Contains no
/// personal details.
const USER_AGENT: &str = concat!(
    "PersonalJobSearchOS/",
    env!("CARGO_PKG_VERSION"),
    " (personal job search tool; public job board APIs)"
);

const MAX_BODY_BYTES: usize = 25 * 1024 * 1024;

fn api_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .connect_timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::limited(5))
            .user_agent(USER_AGENT)
            .build()
            .expect("Failed to build source HTTP client")
    })
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceErrorKind {
    /// Board identifier / URL is not valid for the source.
    InvalidBoard,
    /// Source is not supported.
    Unsupported,
    /// Board or posting does not exist (HTTP 404).
    NotFound,
    /// Source refused access (HTTP 401/403). Never bypassed.
    AccessDenied,
    /// Source is rate limiting (HTTP 429).
    RateLimited,
    /// Other non-success HTTP status.
    Http,
    /// Connection / timeout / body read failure.
    Network,
    /// Response was not the JSON shape the adapter expects.
    InvalidResponse,
}

#[derive(Debug, Clone, Serialize)]
pub struct SourceError {
    pub kind: SourceErrorKind,
    pub message: String,
    pub status: Option<u16>,
    pub retryable: bool,
}

impl SourceError {
    pub fn new(kind: SourceErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            status: None,
            retryable: matches!(kind, SourceErrorKind::RateLimited | SourceErrorKind::Network),
        }
    }

    pub fn invalid_board(message: impl Into<String>) -> Self {
        Self::new(SourceErrorKind::InvalidBoard, message)
    }

    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::new(SourceErrorKind::Unsupported, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(SourceErrorKind::NotFound, message)
    }

    pub fn invalid_response(message: impl Into<String>) -> Self {
        Self::new(SourceErrorKind::InvalidResponse, message)
    }

    fn with_status(mut self, status: u16) -> Self {
        self.status = Some(status);
        self
    }

    fn with_retryable(mut self, retryable: bool) -> Self {
        self.retryable = retryable;
        self
    }
}

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SourceError {}

// ---------------------------------------------------------------------------
// Context
// ---------------------------------------------------------------------------

/// Settings shared by all adapters for one collection run.
#[derive(Debug, Clone)]
pub struct SourceContext {
    client: reqwest::Client,
    base_urls: HashMap<String, String>,
    /// Retries after the first attempt for retryable failures.
    pub max_retries: u32,
    /// First backoff delay; doubles on each retry.
    pub retry_base_delay: Duration,
    /// Upper bound for any single wait (including `Retry-After`).
    pub max_retry_delay: Duration,
    /// Page size for sources that paginate.
    pub page_size: usize,
    /// Safety cap on pages fetched per board.
    pub max_pages: u32,
    /// Pause between page requests to stay polite.
    pub page_delay: Duration,
}

impl Default for SourceContext {
    fn default() -> Self {
        Self {
            client: api_client().clone(),
            base_urls: HashMap::new(),
            max_retries: 3,
            retry_base_delay: Duration::from_secs(1),
            max_retry_delay: Duration::from_secs(30),
            page_size: 100,
            max_pages: 50,
            page_delay: Duration::from_millis(300),
        }
    }
}

impl SourceContext {
    /// Override the API base URL for one source (used by tests).
    pub fn with_base_url(mut self, source: &str, base_url: impl Into<String>) -> Self {
        let base = base_url.into().trim_end_matches('/').to_string();
        self.base_urls.insert(source.to_string(), base);
        self
    }

    pub fn with_retry_policy(mut self, max_retries: u32, base_delay: Duration, max_delay: Duration) -> Self {
        self.max_retries = max_retries;
        self.retry_base_delay = base_delay;
        self.max_retry_delay = max_delay;
        self
    }

    pub fn with_paging(mut self, page_size: usize, max_pages: u32, page_delay: Duration) -> Self {
        self.page_size = page_size.max(1);
        self.max_pages = max_pages.max(1);
        self.page_delay = page_delay;
        self
    }

    pub fn base_url(&self, source: &str, default: &str) -> String {
        self.base_urls
            .get(source)
            .cloned()
            .unwrap_or_else(|| default.to_string())
    }

    /// GET a JSON document, retrying rate limits, server errors and network
    /// failures with exponential backoff.
    pub async fn get_json(&self, url: &str) -> Result<Value, SourceError> {
        self.request_json(url, None).await
    }

    /// POST a JSON body and parse a JSON response (same retry rules).
    pub async fn post_json(&self, url: &str, body: &Value) -> Result<Value, SourceError> {
        self.request_json(url, Some(body)).await
    }

    async fn request_json(&self, url: &str, body: Option<&Value>) -> Result<Value, SourceError> {
        let mut attempt: u32 = 0;
        loop {
            let (error, retry_after) = match self.try_json(url, body).await {
                Ok(value) => return Ok(value),
                Err(failure) => failure,
            };
            if !error.retryable || attempt >= self.max_retries {
                if attempt > 0 {
                    let mut error = error;
                    error.message = format!("{} (after {} attempts)", error.message, attempt + 1);
                    return Err(error);
                }
                return Err(error);
            }
            let backoff = self
                .retry_base_delay
                .saturating_mul(2u32.saturating_pow(attempt));
            let delay = retry_after.unwrap_or(backoff).min(self.max_retry_delay);
            // Only the host is logged: some providers put API keys in the URL.
            tracing::warn!(
                host = %host_of(url),
                attempt = attempt + 1,
                delay_ms = delay.as_millis() as u64,
                error = %error,
                "Job source request failed; retrying"
            );
            tokio::time::sleep(delay).await;
            attempt += 1;
        }
    }

    async fn try_json(&self, url: &str, body: Option<&Value>) -> Result<Value, (SourceError, Option<Duration>)> {
        let request = match body {
            Some(body) => self.client.post(url).json(body),
            None => self.client.get(url),
        };
        let response = request
            .header(ACCEPT, "application/json")
            .send()
            .await
            .map_err(|e| {
                // `without_url`: never echo URLs that may contain API keys.
                (
                    SourceError::new(SourceErrorKind::Network, format!("Request to job source failed: {}", e.without_url())),
                    None,
                )
            })?;

        let status = response.status();
        if status.is_success() {
            if response
                .content_length()
                .is_some_and(|len| len as usize > MAX_BODY_BYTES)
            {
                return Err((SourceError::invalid_response("Job source response is too large"), None));
            }
            let bytes = response.bytes().await.map_err(|e| {
                (
                    SourceError::new(SourceErrorKind::Network, format!("Could not read job source response: {}", e.without_url())),
                    None,
                )
            })?;
            if bytes.len() > MAX_BODY_BYTES {
                return Err((SourceError::invalid_response("Job source response is too large"), None));
            }
            return serde_json::from_slice::<Value>(&bytes).map_err(|e| {
                (
                    SourceError::invalid_response(format!("Job source returned invalid JSON: {e}")),
                    None,
                )
            });
        }

        let retry_after = parse_retry_after(response.headers());
        let code = status.as_u16();
        let error = match status {
            StatusCode::NOT_FOUND => SourceError::not_found(
                "Job board or posting not found. Check the board name or URL.",
            ),
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => SourceError::new(
                SourceErrorKind::AccessDenied,
                format!(
                    "The job source denied access (HTTP {code}). The board may be private or disabled; access controls are not bypassed."
                ),
            ),
            StatusCode::TOO_MANY_REQUESTS => SourceError::new(
                SourceErrorKind::RateLimited,
                "The job source is rate limiting requests (HTTP 429).",
            ),
            s if s.is_server_error() => {
                SourceError::new(SourceErrorKind::Http, format!("Job source responded with HTTP {status}"))
                    .with_retryable(true)
            }
            _ => SourceError::new(SourceErrorKind::Http, format!("Job source responded with HTTP {status}")),
        };
        Err((error.with_status(code), retry_after))
    }
}

/// Scheme and host of a URL, for logs (drops paths and query strings that
/// may carry credentials).
pub fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.split(['/', '?']).next().unwrap_or("")
}

/// Parse `Retry-After` in delta-seconds form. HTTP-date form falls back to
/// the normal backoff.
fn parse_retry_after(headers: &HeaderMap) -> Option<Duration> {
    headers
        .get(RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()
        .map(Duration::from_secs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::HeaderValue;

    #[test]
    fn retry_after_seconds_are_parsed() {
        let mut headers = HeaderMap::new();
        headers.insert(RETRY_AFTER, HeaderValue::from_static("7"));
        assert_eq!(parse_retry_after(&headers), Some(Duration::from_secs(7)));

        headers.insert(RETRY_AFTER, HeaderValue::from_static("Wed, 21 Oct 2026 07:28:00 GMT"));
        assert_eq!(parse_retry_after(&headers), None);
    }

    #[test]
    fn error_kinds_set_retryability() {
        assert!(SourceError::new(SourceErrorKind::RateLimited, "x").retryable);
        assert!(SourceError::new(SourceErrorKind::Network, "x").retryable);
        assert!(!SourceError::not_found("x").retryable);
        assert!(!SourceError::new(SourceErrorKind::AccessDenied, "x").retryable);
    }

    #[test]
    fn base_url_override() {
        let ctx = SourceContext::default().with_base_url("lever", "http://127.0.0.1:9/lever/");
        assert_eq!(ctx.base_url("lever", "https://api.lever.co"), "http://127.0.0.1:9/lever");
        assert_eq!(ctx.base_url("ashby", "https://api.ashbyhq.com"), "https://api.ashbyhq.com");
    }
}
