//! robots.txt (RFC 9309) for permitted crawling.
//!
//! - Rules of the most specific matching group (`PersonalJobSearchOS`, else
//!   `*`). Longest match wins; `Allow` wins ties; `*` and `$` supported.
//! - robots.txt answering 4xx (except 401/403): no restrictions (RFC 9309).
//!   401/403, 5xx, network errors or a timeout: **everything disallowed**
//!   for this host until the next check (conservative).
//! - `Crawl-delay` is honoured (minimum 2 s between requests to one host;
//!   hosts asking for more than 30 s are skipped for the run).
//! - Cached in memory for 12 hours per host; `Sitemap:` lines are kept for
//!   sitemap discovery.

use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

use crate::jobs::netguard;

/// Product token matched against `User-agent:` lines.
pub const AGENT: &str = "personaljobsearchos";
const CACHE_FOR: Duration = Duration::from_secs(12 * 3600);
pub const MIN_DELAY: Duration = Duration::from_secs(2);
pub const MAX_DELAY: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq)]
pub enum Access {
    /// Parsed rules.
    Rules { rules: Vec<(bool, String)>, delay: Option<Duration> },
    /// No robots.txt (4xx): everything allowed.
    AllowAll,
    /// Unreachable / forbidden robots.txt: nothing allowed.
    DisallowAll(String),
}

#[derive(Debug, Clone)]
pub struct Robots {
    pub access: Access,
    pub sitemaps: Vec<String>,
}

impl Robots {
    pub fn allowed(&self, path: &str) -> bool {
        match &self.access {
            Access::AllowAll => true,
            Access::DisallowAll(_) => false,
            Access::Rules { rules, .. } => {
                let mut best: Option<(usize, bool)> = None;
                for (allow, pattern) in rules {
                    if pattern.is_empty() {
                        continue; // "Disallow:" (empty) allows everything
                    }
                    if matches(pattern, path) {
                        let len = pattern.len();
                        best = match best {
                            Some((l, a)) if l > len || (l == len && a) => Some((l, a)),
                            _ => Some((len, *allow)),
                        };
                    }
                }
                best.is_none_or(|(_, allow)| allow)
            }
        }
    }

    pub fn delay(&self) -> Duration {
        match &self.access {
            Access::Rules { delay: Some(d), .. } => (*d).max(MIN_DELAY),
            _ => MIN_DELAY,
        }
    }

    /// Short status for the registry / dashboard.
    pub fn status(&self) -> &'static str {
        match &self.access {
            Access::AllowAll => "no_robots",
            Access::DisallowAll(_) => "blocked",
            Access::Rules { .. } => "rules",
        }
    }
}

/// `*` matches any sequence, `$` anchors the end; otherwise prefix match.
fn matches(pattern: &str, path: &str) -> bool {
    let anchored = pattern.ends_with('$');
    let pattern = pattern.trim_end_matches('$');
    let parts: Vec<&str> = pattern.split('*').collect();
    let mut pos = 0usize;
    for (i, part) in parts.iter().enumerate() {
        if i == 0 {
            if !path.starts_with(part) {
                return false;
            }
            pos = part.len();
            continue;
        }
        match path[pos..].find(part) {
            Some(found) => pos += found + part.len(),
            None => return false,
        }
    }
    !anchored || pos == path.len() || (parts.last().is_some_and(|p| p.is_empty()))
}

/// Parse robots.txt for our agent.
pub fn parse(body: &str) -> Robots {
    #[derive(Default)]
    struct Group {
        agents: Vec<String>,
        rules: Vec<(bool, String)>,
        delay: Option<Duration>,
    }
    let mut groups: Vec<Group> = Vec::new();
    let mut sitemaps = Vec::new();
    let mut current = Group::default();
    let mut in_rules = false;
    for raw in body.lines().take(5000) {
        let line = raw.split('#').next().unwrap_or("").trim();
        let Some((key, value)) = line.split_once(':') else { continue };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim();
        match key.as_str() {
            "user-agent" => {
                if in_rules {
                    groups.push(std::mem::take(&mut current));
                    in_rules = false;
                }
                current.agents.push(value.to_ascii_lowercase());
            }
            "allow" | "disallow" => {
                in_rules = true;
                current.rules.push((key == "allow", value.to_string()));
            }
            "crawl-delay" => {
                in_rules = true;
                current.delay = value.parse::<f64>().ok().filter(|d| *d >= 0.0).map(Duration::from_secs_f64);
            }
            "sitemap" => {
                // A sitemap URL is absolute ("Sitemap: https://…").
                let url = line.split_once(':').map(|(_, v)| v.trim()).unwrap_or("");
                if url.starts_with("http") && sitemaps.len() < 20 {
                    sitemaps.push(url.to_string());
                }
            }
            _ => {}
        }
    }
    groups.push(current);
    let pick = groups
        .iter()
        .find(|g| g.agents.iter().any(|a| AGENT.starts_with(a.as_str()) && a != "*"))
        .or_else(|| groups.iter().find(|g| g.agents.iter().any(|a| a == "*")));
    let access = match pick {
        Some(g) => Access::Rules { rules: g.rules.clone(), delay: g.delay },
        None => Access::AllowAll,
    };
    Robots { access, sitemaps }
}

fn cache() -> &'static Mutex<HashMap<String, (Instant, Robots)>> {
    static CACHE: OnceLock<Mutex<HashMap<String, (Instant, Robots)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// robots.txt for `scheme://host` (cached).
pub async fn for_origin(origin: &str) -> Robots {
    if let Ok(map) = cache().lock()
        && let Some((at, robots)) = map.get(origin)
        && at.elapsed() < CACHE_FOR
    {
        return robots.clone();
    }
    let robots = match netguard::fetch(&format!("{origin}/robots.txt"), "text/plain", 512 * 1024).await {
        Ok(page) if (200..300).contains(&page.status) => parse(&page.body),
        Ok(page) if page.status == 401 || page.status == 403 => {
            Robots { access: Access::DisallowAll(format!("robots.txt answered HTTP {}", page.status)), sitemaps: vec![] }
        }
        Ok(page) if (400..500).contains(&page.status) => Robots { access: Access::AllowAll, sitemaps: vec![] },
        Ok(page) => Robots { access: Access::DisallowAll(format!("robots.txt answered HTTP {}", page.status)), sitemaps: vec![] },
        Err(error) => Robots { access: Access::DisallowAll(error), sitemaps: vec![] },
    };
    if let Ok(mut map) = cache().lock() {
        if map.len() > 5000 {
            map.clear();
        }
        map.insert(origin.to_string(), (Instant::now(), robots.clone()));
    }
    robots
}

/// Per-host politeness: waits until this host may be requested again.
pub async fn pace(host: &str, delay: Duration) {
    static NEXT: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();
    let wait = {
        let Ok(mut map) = NEXT.get_or_init(|| Mutex::new(HashMap::new())).lock() else { return };
        let now = Instant::now();
        let at = map.get(host).copied().filter(|t| *t > now).unwrap_or(now);
        map.insert(host.to_string(), at + delay);
        at.saturating_duration_since(now)
    };
    if !wait.is_zero() {
        tokio::time::sleep(wait).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applies_the_most_specific_group_and_longest_rule() {
        let r = parse(
            "User-agent: *\nDisallow: /private\nAllow: /private/jobs\nCrawl-delay: 5\n\
             Sitemap: https://example.com/sitemap.xml\n\nUser-agent: BadBot\nDisallow: /\n",
        );
        assert!(r.allowed("/careers/rust"));
        assert!(!r.allowed("/private/hr"));
        assert!(r.allowed("/private/jobs/1"));
        assert_eq!(r.delay(), Duration::from_secs(5));
        assert_eq!(r.sitemaps, vec!["https://example.com/sitemap.xml"]);

        let ours = parse("User-agent: *\nAllow: /\n\nUser-agent: PersonalJobSearchOS\nDisallow: /\n");
        assert!(!ours.allowed("/jobs/1"), "our own group wins over *");

        let wild = parse("User-agent: *\nDisallow: /*.pdf$\nDisallow: /search?\n");
        assert!(!wild.allowed("/files/a.pdf"));
        assert!(wild.allowed("/files/a.pdf.html"));
        assert!(!wild.allowed("/search?q=rust"));
        assert!(parse("").allowed("/anything"));
        assert!(parse("User-agent: *\nDisallow:\n").allowed("/x"));
    }

    #[test]
    fn unreachable_robots_blocks_everything() {
        let r = Robots { access: Access::DisallowAll("HTTP 503".into()), sitemaps: vec![] };
        assert!(!r.allowed("/"));
    }
}
