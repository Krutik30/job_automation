//! HTTP middleware: request correlation IDs, CORS (with credentials) for
//! the Vercel frontend, session/CSRF/role authentication (Milestone 5.1)
//! and simple in-memory rate limiting. No extra crates: plain axum
//! middleware.

use axum::{
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde_json::json;
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
use tracing::Instrument;
use uuid::Uuid;

use crate::state::AppState;

fn env(key: &str) -> Option<String> {
    std::env::var(key).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

/// `CORS_ALLOWED_ORIGINS`: comma-separated exact origins, e.g.
/// `https://job-search-os.vercel.app,http://localhost:5173`.
fn allowed_origins() -> &'static [String] {
    static ORIGINS: OnceLock<Vec<String>> = OnceLock::new();
    ORIGINS.get_or_init(|| {
        env("CORS_ALLOWED_ORIGINS")
            .map(|v| v.split(',').map(|o| o.trim().trim_end_matches('/').to_string()).filter(|o| !o.is_empty()).collect())
            .unwrap_or_default()
    })
}

fn json_error(status: StatusCode, code: &str, message: &str) -> Response {
    (status, axum::Json(json!({ "error": code, "message": message }))).into_response()
}

/// Request correlation ID: reuses a sane incoming `X-Request-Id` (e.g. from
/// the reverse proxy) or generates one; logged on every line of the request
/// and echoed in the response.
pub async fn request_id(mut request: Request, next: Next) -> Response {
    let id = request
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .filter(|v| !v.is_empty() && v.len() <= 64 && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        .map(str::to_string)
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    if let Ok(value) = HeaderValue::from_str(&id) {
        request.headers_mut().insert("x-request-id", value);
    }
    let span = tracing::info_span!("request", request_id = %id, method = %request.method(), path = %request.uri().path());
    let mut response = next.run(request).instrument(span).await;
    if let Ok(value) = HeaderValue::from_str(&id) {
        response.headers_mut().insert("x-request-id", value);
    }
    // Defence in depth (audit A-12): no MIME sniffing of exports, and API
    // responses (personal data) are never stored by browsers or proxies.
    let h = response.headers_mut();
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.entry(header::CACHE_CONTROL).or_insert(HeaderValue::from_static("no-store"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    response
}

/// CORS for allowed origins only, with credentials (session cookie).
/// Preflight requests are answered here. Never a wildcard origin.
pub async fn cors(request: Request, next: Next) -> Response {
    let origin = request
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let allowed = origin.as_deref().filter(|o| allowed_origins().iter().any(|a| a == o)).map(str::to_string);
    if request.method() == Method::OPTIONS && origin.is_some() {
        let mut response = if allowed.is_some() {
            StatusCode::NO_CONTENT.into_response()
        } else {
            json_error(StatusCode::FORBIDDEN, "FORBIDDEN", "Origin not allowed")
        };
        if let Some(o) = &allowed {
            add_cors(response.headers_mut(), o);
            let h = response.headers_mut();
            h.insert(header::ACCESS_CONTROL_ALLOW_METHODS, HeaderValue::from_static("GET, POST, PUT, PATCH, DELETE, OPTIONS"));
            h.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, HeaderValue::from_static("content-type, x-csrf-token, x-request-id"));
            h.insert(header::ACCESS_CONTROL_MAX_AGE, HeaderValue::from_static("600"));
            // Private Network Access: lets an allowed HTTPS page (e.g. the
            // Vercel app opened on THIS computer) call a backend on
            // 127.0.0.1. Only for origins in CORS_ALLOWED_ORIGINS.
            h.insert("access-control-allow-private-network", HeaderValue::from_static("true"));
        }
        return response;
    }
    let mut response = next.run(request).await;
    if let Some(o) = &allowed {
        add_cors(response.headers_mut(), o);
    }
    response
}

fn add_cors(headers: &mut HeaderMap, origin: &str) {
    if let Ok(value) = HeaderValue::from_str(origin) {
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, value);
        headers.insert(header::VARY, HeaderValue::from_static("Origin"));
        // Session cookies are sent cross-origin only to allowed origins.
        headers.insert(header::ACCESS_CONTROL_ALLOW_CREDENTIALS, HeaderValue::from_static("true"));
        headers.insert(header::ACCESS_CONTROL_EXPOSE_HEADERS, HeaderValue::from_static("x-request-id, content-disposition"));
    }
}

/// Paths that need no session.
fn public_path(path: &str) -> bool {
    matches!(
        path,
        "/api/v1/health" | "/api/v1/ready" | "/api/v1/auth/login" | "/api/v1/auth/setup" | "/api/v1/auth/setup-status" | "/api/v1/auth/reset"
    ) || path.starts_with("/api/v1/worker/")
}

/// Admin-only areas. Admin never grants access to another user's data:
/// workspace queries always filter by the caller's own id.
pub fn admin_path(path: &str, method: &Method) -> bool {
    path.starts_with("/api/v1/admin/")
        || (path.starts_with("/api/v1/ai/") && path != "/api/v1/ai/status")
        || path.starts_with("/api/v1/config")
        || (path.starts_with("/api/v1/sources/") && path.ends_with("/settings") && method != Method::GET)
}

/// Worker credential: `Authorization: Bearer <secret>` (machines only).
pub fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
}

fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v.trim())
        .filter(|v| !v.is_empty())
}

/// Session authentication for people (Milestone 5.1). Resolves the session
/// cookie to a `CurrentUser` (request extension), enforces CSRF on
/// state-changing requests and admin-only areas. Worker routes use worker
/// credentials instead (see api/workers.rs).
pub async fn authenticate(State(state): State<AppState>, mut request: Request, next: Next) -> Response {
    let path = request.uri().path().to_string();
    let method = request.method().clone();
    if !path.starts_with("/api/") || public_path(&path) || method == Method::OPTIONS {
        return next.run(request).await;
    }
    let token = cookie(request.headers(), crate::auth::COOKIE).map(str::to_string);
    let user = match token {
        Some(t) => match crate::auth::resolve(&state.db, &t).await {
            Ok(u) => u,
            Err(error) => {
                tracing::error!(%error, "Session lookup failed");
                return json_error(StatusCode::SERVICE_UNAVAILABLE, "SERVICE_UNAVAILABLE", "Please try again");
            }
        },
        None => None,
    };
    let Some(user) = user else {
        return json_error(StatusCode::UNAUTHORIZED, "UNAUTHORIZED", "Please sign in");
    };
    let safe = matches!(method, Method::GET | Method::HEAD);
    if !safe {
        let sent = request.headers().get("x-csrf-token").and_then(|v| v.to_str().ok()).unwrap_or("");
        if !crate::ai::ct_eq(sent, &user.csrf) {
            tracing::warn!(%path, "Rejected request with a missing or invalid CSRF token");
            return json_error(StatusCode::FORBIDDEN, "CSRF", "Your session token is missing or stale; reload the page");
        }
    }
    // Temporary password (audit A-05): only account endpoints until it is
    // changed.
    if user.must_change_password && !(path.starts_with("/api/v1/auth/") || path.starts_with("/api/v1/account/")) {
        return json_error(StatusCode::FORBIDDEN, "PASSWORD_CHANGE_REQUIRED", "Change your temporary password in Account first");
    }
    if admin_path(&path, &method) && !user.is_admin() {
        return json_error(StatusCode::FORBIDDEN, "FORBIDDEN", "Administrator access required");
    }
    request.extensions_mut().insert(user);
    next.run(request).await
}

/// Client identity for rate limiting (audit A-04). The TCP peer address
/// (`ConnectInfo`, set in `main.rs`). `X-Forwarded-For` is trusted only when
/// the peer is the local reverse proxy (loopback, i.e. Caddy on the same
/// VM); then its LAST hop is used: the address Caddy itself saw.
pub fn client_key(headers: &HeaderMap, peer: Option<std::net::SocketAddr>) -> String {
    let forwarded = || {
        headers
            .get_all("x-forwarded-for")
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(','))
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .last()
            .map(|v| v.chars().take(64).collect::<String>())
    };
    match peer {
        Some(addr) if addr.ip().is_loopback() => forwarded().unwrap_or_else(|| addr.ip().to_string()),
        Some(addr) => addr.ip().to_string(),
        // No peer information (in-process tests): fall back to the header.
        None => forwarded().unwrap_or_else(|| "direct".into()),
    }
}

/// Extractor for [`client_key`] (never fails).
pub struct ClientKey(pub String);

impl<S: Send + Sync> axum::extract::FromRequestParts<S> for ClientKey {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut axum::http::request::Parts, _state: &S) -> Result<Self, Self::Rejection> {
        let peer = parts.extensions.get::<axum::extract::ConnectInfo<std::net::SocketAddr>>().map(|c| c.0);
        Ok(ClientKey(client_key(&parts.headers, peer)))
    }
}

/// Fixed-window limiter: at most `limit` hits per `window` for `key`.
pub fn allow(key: &str, limit: u32, window: Duration) -> bool {
    static BUCKETS: OnceLock<Mutex<HashMap<String, (Instant, u32)>>> = OnceLock::new();
    let Ok(mut buckets) = BUCKETS.get_or_init(|| Mutex::new(HashMap::new())).lock() else { return true };
    let now = Instant::now();
    if buckets.len() > 10_000 {
        buckets.retain(|_, (start, _)| now.duration_since(*start) < window);
    }
    let entry = buckets.entry(key.to_string()).or_insert((now, 0));
    if now.duration_since(entry.0) >= window {
        *entry = (now, 0);
    }
    entry.1 += 1;
    entry.1 <= limit
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_paths() {
        assert!(public_path("/api/v1/health"));
        assert!(public_path("/api/v1/worker/claim"));
        assert!(public_path("/api/v1/auth/login"));
        assert!(!public_path("/api/v1/auth/me"));
        assert!(!public_path("/api/v1/jobs"));
        assert!(admin_path("/api/v1/admin/users", &Method::GET));
        assert!(admin_path("/api/v1/config", &Method::PUT));
        assert!(admin_path("/api/v1/ai/overview", &Method::GET));
        assert!(!admin_path("/api/v1/jobs", &Method::GET));
        assert!(!admin_path("/api/v1/sources/catalog", &Method::GET));
        assert!(!admin_path("/api/v1/ai/status", &Method::GET));
        assert!(admin_path("/api/v1/ai/workers", &Method::POST));
    }

    #[test]
    fn rate_limit_key_trusts_forwarded_for_only_from_the_local_proxy() {
        let mut h = HeaderMap::new();
        h.insert("x-forwarded-for", HeaderValue::from_static("6.6.6.6, 203.0.113.9"));
        let proxy: std::net::SocketAddr = "127.0.0.1:50000".parse().unwrap();
        let direct: std::net::SocketAddr = "198.51.100.7:50000".parse().unwrap();
        // Behind Caddy: the last hop (what Caddy saw), not the client's claim.
        assert_eq!(client_key(&h, Some(proxy)), "203.0.113.9");
        // Direct client: the header is ignored.
        assert_eq!(client_key(&h, Some(direct)), "198.51.100.7");
        assert_eq!(client_key(&HeaderMap::new(), Some(direct)), "198.51.100.7");
    }

    #[test]
    fn reads_session_cookie() {
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, HeaderValue::from_static("a=1; jsos_session=abc ; b=2"));
        assert_eq!(cookie(&h, "jsos_session"), Some("abc"));
        assert_eq!(cookie(&h, "missing"), None);
    }

    #[test]
    fn rate_limit_window() {
        let key = format!("test-{}", Uuid::new_v4());
        assert!((0..3).all(|_| allow(&key, 3, Duration::from_secs(60))));
        assert!(!allow(&key, 3, Duration::from_secs(60)));
    }
}
