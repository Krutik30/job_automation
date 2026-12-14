//! Outbound fetches of user-supplied URLs (audit A-01/A-02).
//!
//! `POST /jobs/extract` fetches a URL the user typed. On a shared server that
//! must never reach the server's own loopback (Ollama, the API itself), the
//! private network or the cloud metadata service (169.254.169.254).
//!
//! Guarantees:
//! - http/https only, default ports only (80/443), no `user:pass@` part.
//! - Every connection, including each redirect, resolves through
//!   [`PublicOnlyResolver`]: when any address of a host is non-public the
//!   fetch fails. This also defeats DNS rebinding, because the address
//!   checked is the address connected to.
//! - IP-literal hosts (which skip DNS) are checked in the URL check and in
//!   the redirect policy.
//! - The body is streamed with a byte cap.

use reqwest::{
    Url,
    dns::{Addrs, Name, Resolve, Resolving},
    redirect,
};
use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::{Arc, OnceLock},
    time::Duration,
};

pub const MAX_PAGE_BYTES: usize = 4 * 1024 * 1024;
const MAX_REDIRECTS: usize = 5;

/// True for addresses on the public internet. Everything else is refused:
/// loopback, private (RFC 1918), CGNAT, link-local (incl. cloud metadata),
/// unspecified, broadcast, documentation, benchmarking, multicast, reserved,
/// IPv6 unique-local / link-local / site-local, and IPv4-mapped/-compatible
/// forms of the above.
pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_public_v4(v4);
            }
            let seg = v6.segments();
            // ::a.b.c.d (deprecated IPv4-compatible) and NAT64 64:ff9b::/96.
            if seg[..6] == [0, 0, 0, 0, 0, 0] || (seg[0] == 0x64 && seg[1] == 0xff9b && seg[2..6] == [0, 0, 0, 0]) {
                let v4 = Ipv4Addr::new((seg[6] >> 8) as u8, seg[6] as u8, (seg[7] >> 8) as u8, seg[7] as u8);
                return !v6.is_unspecified() && !v6.is_loopback() && is_public_v4(v4);
            }
            !(v6.is_unspecified()
                || v6.is_loopback()
                || v6.is_multicast()
                || (seg[0] & 0xfe00) == 0xfc00 // unique local fc00::/7
                || (seg[0] & 0xffc0) == 0xfe80 // link-local fe80::/10
                || (seg[0] & 0xffc0) == 0xfec0 // site-local (deprecated)
                || (seg[0] == 0x2001 && seg[1] == 0x0db8) // documentation
                || seg[0] == 0x0100 && seg[1..4] == [0, 0, 0]) // discard-only 100::/64
        }
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    !(ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local() // 169.254/16, incl. 169.254.169.254 metadata
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_multicast()
        || o[0] == 0 // "this network"
        || (o[0] == 100 && (o[1] & 0xc0) == 64) // CGNAT 100.64/10
        || (o[0] == 192 && o[1] == 0 && o[2] == 0) // IETF protocol assignments
        || (o[0] == 198 && (o[1] & 0xfe) == 18) // benchmarking 198.18/15
        || o[0] >= 240) // reserved
}

/// Static checks on a URL before any network access.
pub fn check_url(raw: &str) -> Result<Url, String> {
    let url = Url::parse(raw.trim()).map_err(|_| "Invalid URL".to_string())?;
    check_parsed(&url)?;
    Ok(url)
}

fn check_parsed(url: &Url) -> Result<(), String> {
    match url.scheme() {
        "http" | "https" => {}
        _ => return Err("URL must start with http:// or https://".into()),
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("URLs with a user name or password are not allowed".into());
    }
    // Only the default port of the scheme (no probing of internal services
    // on other ports).
    if url.port().is_some() {
        return Err("Only standard web addresses (ports 80/443) can be fetched".into());
    }
    // The URL parser already normalized numeric hosts ("2130706433",
    // "0x7f.1") to dotted IPv4; IPv6 literals come back in brackets.
    let host = url.host_str().ok_or_else(|| "Invalid URL".to_string())?;
    match host.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>() {
        Ok(ip) if !is_public_ip(ip) => Err(blocked()),
        Ok(_) => Ok(()),
        Err(_) if is_local_name(host) => Err(blocked()),
        Err(_) => Ok(()),
    }
}

fn blocked() -> String {
    "This address points to a private or local network and cannot be fetched".into()
}

fn is_local_name(host: &str) -> bool {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    h == "localhost" || h.ends_with(".localhost") || h.ends_with(".local") || h.ends_with(".internal") || !h.contains('.')
}

/// DNS resolution that refuses non-public addresses.
#[derive(Debug, Default, Clone)]
pub struct PublicOnlyResolver;

impl Resolve for PublicOnlyResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_string();
        Box::pin(async move {
            if is_local_name(&host) {
                return Err(blocked().into());
            }
            let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0)).await?.collect();
            if addrs.is_empty() {
                return Err("The host name did not resolve".into());
            }
            // All addresses must be public: a mixed answer could otherwise
            // be used to reach an internal address on a retry.
            if addrs.iter().any(|a| !is_public_ip(a.ip())) {
                tracing::warn!("Refused a URL fetch to a non-public address");
                return Err(blocked().into());
            }
            Ok(Box::new(addrs.into_iter()) as Addrs)
        })
    }
}

/// Client for user-supplied URLs: guarded DNS, checked redirects, no
/// proxies from the environment (a proxy would resolve names itself).
pub fn guarded_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(25))
            .connect_timeout(Duration::from_secs(10))
            .no_proxy()
            .dns_resolver(Arc::new(PublicOnlyResolver))
            .redirect(redirect::Policy::custom(|attempt| {
                if attempt.previous().len() >= MAX_REDIRECTS {
                    return attempt.error("Too many redirects");
                }
                match check_parsed(attempt.url()) {
                    Ok(()) => attempt.follow(),
                    Err(message) => attempt.error(message),
                }
            }))
            .user_agent(concat!(
                "PersonalJobSearchOS/",
                env!("CARGO_PKG_VERSION"),
                " (personal job search tool; fetching a job posting the user asked for)"
            ))
            .build()
            .expect("Failed to build guarded HTTP client")
    })
}

/// Response of a guarded fetch (any status), body capped at `max_bytes`.
pub struct Fetched {
    pub status: u16,
    /// URL after redirects.
    pub final_url: String,
    pub content_type: String,
    pub body: String,
}

/// GET through the guarded client and return the status and (capped) body
/// whatever the status. Used by robots.txt, sitemaps and page crawling.
/// Errors are short user-facing messages (no internal details).
pub async fn fetch(raw: &str, accept: &str, max_bytes: usize) -> Result<Fetched, String> {
    let url = check_url(raw)?;
    let mut response = guarded_client()
        .get(url)
        .header("accept", accept)
        .header("accept-language", "en-IN,en;q=0.9")
        .send()
        .await
        .map_err(|e| {
            if e.is_timeout() {
                "The site did not respond in time".to_string()
            } else if e.is_redirect() || e.is_connect() {
                "Could not fetch the page (blocked, unreachable or too many redirects)".to_string()
            } else {
                "Could not fetch the page".to_string()
            }
        })?;
    let status = response.status().as_u16();
    let final_url = response.url().to_string();
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mut body: Vec<u8> = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "Could not read the page".to_string())? {
        let room = max_bytes.saturating_sub(body.len());
        body.extend_from_slice(&chunk[..chunk.len().min(room)]);
        if body.len() >= max_bytes {
            break;
        }
    }
    Ok(Fetched { status, final_url, content_type, body: String::from_utf8_lossy(&body).into_owned() })
}

/// GET a user-supplied URL and return at most `MAX_PAGE_BYTES` of its body
/// as text (lossy UTF-8). Errors are user-facing messages.
pub async fn fetch_page(raw: &str) -> Result<String, String> {
    let page = fetch(raw, "text/html,application/xhtml+xml", MAX_PAGE_BYTES).await?;
    if !(200..300).contains(&page.status) {
        return Err(format!(
            "The page responded with HTTP {}. The site may block automated access — paste the job description manually.",
            page.status
        ));
    }
    Ok(page.body)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn private_and_special_addresses_are_not_public() {
        for s in [
            "127.0.0.1", "10.0.0.5", "172.16.3.4", "192.168.1.1", "169.254.169.254", "100.64.0.1", "0.0.0.0",
            "255.255.255.255", "224.0.0.1", "198.18.0.1", "240.0.0.1", "::1", "::", "fc00::1", "fd12::1",
            "fe80::1", "::ffff:127.0.0.1", "::ffff:169.254.169.254", "::ffff:10.0.0.1", "64:ff9b::a00:1",
        ] {
            assert!(!is_public_ip(ip(s)), "{s} must be blocked");
        }
        for s in ["93.184.216.34", "8.8.8.8", "2606:4700:4700::1111", "::ffff:8.8.8.8"] {
            assert!(is_public_ip(ip(s)), "{s} is public");
        }
    }

    #[test]
    fn urls_are_checked_before_fetching() {
        assert!(check_url("https://jobs.example.com/123").is_ok());
        for bad in [
            "file:///etc/passwd",
            "ftp://example.com/",
            "http://127.0.0.1/",
            "http://169.254.169.254/latest/meta-data/",
            "http://[::1]/",
            "http://localhost/",
            "http://api.localhost/",
            "http://intranet/",
            "http://metadata.google.internal/",
            "https://example.com:11434/",
            "https://user:pass@example.com/",
            "http://2130706433/", // 127.0.0.1 as an integer
            "http://0x7f.1/",
        ] {
            assert!(check_url(bad).is_err(), "{bad} must be refused");
        }
    }
}
