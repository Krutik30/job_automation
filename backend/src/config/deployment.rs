//! Deployment profile and AI execution switch (docs/deployment/CLOUD_LIGHTWEIGHT.md).
//!
//! Two independent questions:
//!
//! - **Which backend does a browser use?** Chosen in the frontend
//!   (`VITE_BACKENDS`, System → Backend connection). Never changes AI settings.
//! - **Where may this backend run AI?** Decided here and in the AI gateway.
//!
//! `DEPLOYMENT_PROFILE` is a label plus *defaults* for a few
//! resource-related values. An explicit environment variable always wins
//! over a profile default, and nothing here is editable from the UI.
//! Unset profile = behaviour exactly as before this module existed.
//!
//! | Profile | AI execution default | DB pool default | Feed concurrency default |
//! |---|---|---|---|
//! | (unset)            | enabled  | 10 | unbounded (one task per source) |
//! | `local_development`| enabled  | 10 | unbounded |
//! | `cloud_lightweight`| **disabled** | 5 | 3 |
//! | `cloud_external_ai`| enabled  | 5 | 3 |
//! | `portable_compute` | enabled  | 10 | unbounded |
//!
//! `AI_EXECUTION_ENABLED=false` is the hard off switch: no Ollama call, no
//! worker task, no online provider request is made by this backend, whatever
//! `AI_ENABLED`, routes or consents say. It is environment-only so it cannot
//! be switched on from the browser on a server that must not run AI.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Profile {
    LocalDevelopment,
    CloudLightweight,
    CloudExternalAi,
    PortableCompute,
}

pub const PROFILE_IDS: &[&str] = &["local_development", "cloud_lightweight", "cloud_external_ai", "portable_compute"];

impl Profile {
    pub fn parse(raw: &str) -> Option<Profile> {
        match raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "local_development" | "local" => Some(Profile::LocalDevelopment),
            "cloud_lightweight" | "cloud_light" => Some(Profile::CloudLightweight),
            "cloud_external_ai" => Some(Profile::CloudExternalAi),
            "portable_compute" => Some(Profile::PortableCompute),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Profile::LocalDevelopment => "local_development",
            Profile::CloudLightweight => "cloud_lightweight",
            Profile::CloudExternalAi => "cloud_external_ai",
            Profile::PortableCompute => "portable_compute",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Profile::LocalDevelopment => "Local Development",
            Profile::CloudLightweight => "Cloud Lightweight",
            Profile::CloudExternalAi => "Cloud with External AI",
            Profile::PortableCompute => "Portable Compute",
        }
    }

    pub fn summary(self) -> &'static str {
        match self {
            Profile::LocalDevelopment => "Backend, PostgreSQL and (optionally) Ollama on this computer.",
            Profile::CloudLightweight => {
                "API, PostgreSQL, discovery and scheduled tasks on a small server. No Ollama, no models, no AI calls; every AI feature uses its rules-only path."
            }
            Profile::CloudExternalAi => {
                "Small server without local models. AI runs only through online providers an administrator enabled, for users who consented, within budgets."
            }
            Profile::PortableCompute => {
                "The server runs no model. AI calls are queued for authenticated compute nodes (for example your laptop) that connect outbound to this backend."
            }
        }
    }

    fn ai_default(self) -> bool {
        !matches!(self, Profile::CloudLightweight)
    }

    fn pool_default(self) -> u32 {
        match self {
            Profile::CloudLightweight | Profile::CloudExternalAi => 5,
            _ => DEFAULT_POOL,
        }
    }

    fn feed_concurrency_default(self) -> usize {
        match self {
            Profile::CloudLightweight | Profile::CloudExternalAi => 3,
            _ => 0,
        }
    }
}

const DEFAULT_POOL: u32 = 10;

fn env_lookup(key: &str) -> Option<String> {
    std::env::var(key).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

fn parse_bool(v: &str) -> Option<bool> {
    match v.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "on" | "yes" => Some(true),
        "false" | "0" | "off" | "no" => Some(false),
        _ => None,
    }
}

/// Resolved values. `resolve` is pure (takes a lookup) so it can be tested
/// without touching the process environment.
#[derive(Debug, Clone, Serialize)]
pub struct Resolved {
    pub profile: Option<Profile>,
    /// Set but not recognised (reported, then treated as unset).
    pub invalid_profile: Option<String>,
    pub ai_execution_enabled: bool,
    /// environment | profile | default
    pub ai_execution_source: &'static str,
    pub database_max_connections: u32,
    /// 0 = one concurrent task per enabled source (previous behaviour).
    pub discovery_max_concurrent_sources: usize,
}

pub fn resolve(get: &dyn Fn(&str) -> Option<String>) -> Resolved {
    let raw = get("DEPLOYMENT_PROFILE");
    let profile = raw.as_deref().and_then(Profile::parse);
    let invalid_profile = raw.filter(|_| profile.is_none());

    let (ai_execution_enabled, ai_execution_source) = match get("AI_EXECUTION_ENABLED").as_deref().and_then(parse_bool) {
        Some(v) => (v, "environment"),
        None => match profile {
            Some(p) => (p.ai_default(), "profile"),
            None => (true, "default"),
        },
    };
    let database_max_connections = get("DATABASE_MAX_CONNECTIONS")
        .and_then(|v| v.parse::<u32>().ok())
        .map(|n| n.clamp(1, 100))
        .unwrap_or_else(|| profile.map_or(DEFAULT_POOL, Profile::pool_default));
    let discovery_max_concurrent_sources = get("DISCOVERY_MAX_CONCURRENT_SOURCES")
        .and_then(|v| v.parse::<usize>().ok())
        .map(|n| n.min(64))
        .unwrap_or_else(|| profile.map_or(0, Profile::feed_concurrency_default));

    Resolved { profile, invalid_profile, ai_execution_enabled, ai_execution_source, database_max_connections, discovery_max_concurrent_sources }
}

/// Current values from the process environment.
pub fn current() -> Resolved {
    resolve(&env_lookup)
}

/// Hard AI switch (environment / profile; never a UI override). Checked by
/// `jobs::ollama::config`, the AI gateway and the worker dispatcher.
pub fn ai_execution_enabled() -> bool {
    current().ai_execution_enabled
}

/// Message returned by AI-dependent operations when AI execution is off.
pub const AI_DISABLED_MESSAGE: &str =
    "AI is switched off on this server (AI_EXECUTION_ENABLED=false). Everything else works; use the manual or rules-based option instead.";

/// `fallback` when AI is merely not configured; the hard-switch message
/// when AI execution is off on this server.
pub fn ai_missing_message(fallback: &str) -> String {
    if !ai_execution_enabled() {
        AI_DISABLED_MESSAGE.to_string()
    } else if crate::ai::policy::configured_mode() == crate::ai::policy::Mode::RulesOnly {
        RULES_ONLY_MESSAGE.to_string()
    } else {
        fallback.to_string()
    }
}

/// Message for AI-only actions when an administrator chose rules-only mode.
pub const RULES_ONLY_MESSAGE: &str =
    "This server runs in rules-only mode (INTELLIGENCE_MODE=rules_only): no AI is used. Use the manual or rules-based option instead.";

/// Configuration problems worth a startup warning. Nothing is refused: the
/// existing `REQUIRE_LOCAL_DATABASE` guard is the only hard database check.
pub fn warnings(get: &dyn Fn(&str) -> Option<String>) -> Vec<String> {
    let r = resolve(get);
    let mut out = Vec::new();
    if let Some(raw) = &r.invalid_profile {
        out.push(format!("DEPLOYMENT_PROFILE='{raw}' is not one of {}; using no profile", PROFILE_IDS.join(", ")));
    }
    let direct = get("AI_EXECUTION").is_none_or(|v| !v.eq_ignore_ascii_case("workers"));
    match r.profile {
        Some(Profile::CloudLightweight) if r.ai_execution_enabled => out.push(
            "DEPLOYMENT_PROFILE=cloud_lightweight but AI_EXECUTION_ENABLED=true: this server may run AI work".into(),
        ),
        Some(Profile::CloudLightweight | Profile::CloudExternalAi | Profile::PortableCompute)
            if r.ai_execution_enabled && direct && get("OLLAMA_MODEL").is_some() =>
        {
            out.push(
                "A cloud profile with AI_EXECUTION=direct and OLLAMA_MODEL set calls Ollama on this server; \
                 use AI_EXECUTION=workers (portable compute) or online providers instead"
                    .into(),
            )
        }
        Some(Profile::PortableCompute) if !r.ai_execution_enabled || direct => out.push(
            "DEPLOYMENT_PROFILE=portable_compute expects AI_EXECUTION_ENABLED=true and AI_EXECUTION=workers".into(),
        ),
        _ => {}
    }
    if r.profile == Some(Profile::LocalDevelopment)
        && let Some(url) = get("DATABASE_URL")
        && !crate::infrastructure::database::is_local_url(&url)
    {
        out.push(
            "DEPLOYMENT_PROFILE=local_development but DATABASE_URL is not local: this backend writes to that remote database. \
             Set REQUIRE_LOCAL_DATABASE=true to refuse this"
                .into(),
        );
    }
    out
}

/// Capability description for the System Configuration page. Values are
/// *configured*, not measured.
#[derive(Debug, Serialize)]
pub struct ProfileView {
    pub id: Option<&'static str>,
    pub label: &'static str,
    pub summary: &'static str,
    pub invalid_value: Option<String>,
    pub ai_execution_enabled: bool,
    pub ai_execution_source: &'static str,
    pub database_max_connections: u32,
    pub discovery_max_concurrent_sources: usize,
}

pub fn view() -> ProfileView {
    let r = current();
    ProfileView {
        id: r.profile.map(Profile::id),
        label: r.profile.map_or("Not set", Profile::label),
        summary: r.profile.map_or(
            "DEPLOYMENT_PROFILE is not set: each setting uses its own value or built-in default (the behaviour before profiles existed).",
            Profile::summary,
        ),
        invalid_value: r.invalid_profile,
        ai_execution_enabled: r.ai_execution_enabled,
        ai_execution_source: r.ai_execution_source,
        database_max_connections: r.database_max_connections,
        discovery_max_concurrent_sources: r.discovery_max_concurrent_sources,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn with(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        move |k| map.get(k).cloned()
    }

    #[test]
    fn unset_profile_keeps_previous_behaviour() {
        let r = resolve(&with(&[]));
        assert_eq!(r.profile, None);
        assert!(r.ai_execution_enabled);
        assert_eq!(r.ai_execution_source, "default");
        assert_eq!(r.database_max_connections, 10);
        assert_eq!(r.discovery_max_concurrent_sources, 0);
    }

    #[test]
    fn cloud_lightweight_disables_ai_and_shrinks_pools() {
        let r = resolve(&with(&[("DEPLOYMENT_PROFILE", "cloud_lightweight")]));
        assert_eq!(r.profile, Some(Profile::CloudLightweight));
        assert!(!r.ai_execution_enabled);
        assert_eq!(r.ai_execution_source, "profile");
        assert_eq!(r.database_max_connections, 5);
        assert_eq!(r.discovery_max_concurrent_sources, 3);
    }

    #[test]
    fn explicit_environment_wins_over_profile() {
        let r = resolve(&with(&[
            ("DEPLOYMENT_PROFILE", "cloud-lightweight"),
            ("AI_EXECUTION_ENABLED", "true"),
            ("DATABASE_MAX_CONNECTIONS", "500"),
            ("DISCOVERY_MAX_CONCURRENT_SOURCES", "2"),
        ]));
        assert!(r.ai_execution_enabled);
        assert_eq!(r.ai_execution_source, "environment");
        assert_eq!(r.database_max_connections, 100, "clamped");
        assert_eq!(r.discovery_max_concurrent_sources, 2);

        let off = resolve(&with(&[("AI_EXECUTION_ENABLED", "false")]));
        assert!(!off.ai_execution_enabled, "works without a profile too");
    }

    #[test]
    fn invalid_profile_is_reported_and_ignored() {
        let r = resolve(&with(&[("DEPLOYMENT_PROFILE", "huge")]));
        assert_eq!(r.profile, None);
        assert_eq!(r.invalid_profile.as_deref(), Some("huge"));
        assert!(r.ai_execution_enabled);
        assert!(warnings(&with(&[("DEPLOYMENT_PROFILE", "huge")]))[0].contains("not one of"));
    }

    #[test]
    fn warnings_flag_risky_combinations() {
        let w = warnings(&with(&[("DEPLOYMENT_PROFILE", "cloud_lightweight"), ("AI_EXECUTION_ENABLED", "true")]));
        assert!(w.iter().any(|m| m.contains("may run AI")));
        let w = warnings(&with(&[("DEPLOYMENT_PROFILE", "cloud_external_ai"), ("OLLAMA_MODEL", "m")]));
        assert!(w.iter().any(|m| m.contains("calls Ollama on this server")));
        let w = warnings(&with(&[("DEPLOYMENT_PROFILE", "local_development"), ("DATABASE_URL", "postgres://u:p@db.example.com/x")]));
        assert!(w.iter().any(|m| m.contains("not local")));
        assert!(warnings(&with(&[("DEPLOYMENT_PROFILE", "cloud_lightweight")])).is_empty());
        assert!(warnings(&with(&[("DEPLOYMENT_PROFILE", "portable_compute"), ("AI_EXECUTION", "workers")])).is_empty());
    }
}
