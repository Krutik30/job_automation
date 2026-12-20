//! India / Global discovery scopes (docs/discovery/INDIA_AND_GLOBAL.md).
//!
//! A search profile has a scope (`india` default for new profiles,
//! `global`, or `all`). The scope decides:
//! 1. which sources and discovery layers run (`source_regions`, then the
//!    user's own per-scope source preferences);
//! 2. which web-search phrasing is used (`web::provider::queries`);
//! 3. which postings are kept: a posting clearly classified into the
//!    *other* scope is skipped (`outside_scope`); postings whose region is
//!    `unknown` are kept and shown under "All jobs" only — a missing
//!    location is never treated as India.
//!
//! Profiles created before scopes existed were migrated to `india` only
//! when all their locations are Indian, otherwise to `all` (unchanged
//! behaviour).

use serde::Serialize;
use sqlx::PgPool;
use uuid::Uuid;

use super::{region::Region, sources, web};

pub const SCOPES: &[&str] = &["india", "global", "all"];
/// Scopes with their own source preferences.
pub const CONFIGURABLE: &[&str] = &["india", "global"];

pub fn valid(scope: &str) -> bool {
    SCOPES.contains(&scope)
}

/// Normalised scope of a run ("" from runs before scopes = `all`).
pub fn of(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "india" => "india",
        "global" => "global",
        _ => "all",
    }
}

/// (serves India, serves Global) for a feed source or discovery layer.
pub fn source_regions(source: &str) -> (bool, bool) {
    match source {
        // International remote boards: global. India-eligible remote jobs
        // they list are still found in Global/All and classified by region.
        "remotive" | "jobicy" | "remoteok" => (false, true),
        // Adzuna serves one country (ADZUNA_COUNTRY, default India).
        "adzuna" => {
            let india = crate::config::settings::get("ADZUNA_COUNTRY").is_none_or(|c| c.trim().eq_ignore_ascii_case("in"));
            (india, !india)
        }
        // Location-driven (defaults to India); employer boards and career
        // pages exist in both markets; web search phrases queries per scope.
        "jooble" | web::WEB_SEARCH | web::ATS_BOARDS | web::CAREER_PAGES => (true, true),
        _ => (true, true),
    }
}

/// Is `source` used by a run in `scope`, given the user's own preferences
/// for that scope (`user_sources`, empty = every source that serves it)?
pub fn allowed(scope: &str, source: &str, user_sources: &[String]) -> bool {
    if !user_sources.is_empty() && !user_sources.iter().any(|s| s == source) {
        return false;
    }
    let (india, global) = source_regions(source);
    match of(scope) {
        "india" => india,
        "global" => global,
        _ => true,
    }
}

/// Keep a posting in a run of `scope`? Only a posting clearly outside it is
/// dropped:
/// - India runs drop postings closed to India (`india_eligible = false`);
///   worldwide remote jobs are open to India and are kept, and unknown or
///   not-stated eligibility is kept as uncertainty.
/// - Global runs drop jobs located in India.
pub fn region_allowed(scope: &str, region: Region, india_eligible: Option<bool>) -> bool {
    match of(scope) {
        "india" => india_eligible != Some(false),
        "global" => region.scope() != Some("india"),
        _ => true,
    }
}

/// SQL condition on `j.region` for a list scope (`india` | `global` | `all`).
pub fn region_sql(scope: &str) -> &'static str {
    match of(scope) {
        "india" => "(j.region IN ('india', 'remote_india', 'hybrid_india') OR j.india_eligible IS TRUE)",
        "global" => "j.region IN ('global_remote', 'country')",
        _ => "TRUE",
    }
}

#[derive(Debug, Serialize)]
pub struct SourceInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub india: bool,
    pub global: bool,
    /// How the source is accessed.
    pub access: &'static str,
    /// Configured and usable now.
    pub ready: bool,
}

/// Every source and layer a scope can use, with readiness.
pub fn catalog() -> Vec<SourceInfo> {
    let mut out: Vec<SourceInfo> = sources::FEED_SOURCES
        .iter()
        .map(|id| {
            let (india, global) = source_regions(id);
            SourceInfo {
                id: *id,
                name: sources::source_name(id),
                india,
                global,
                access: match *id {
                    "adzuna" | "jooble" => "Official API (server-side key)",
                    _ => "Official public feed/API",
                },
                ready: sources::feed_ready(id),
            }
        })
        .collect();
    let layers = web::layer_status();
    for (id, name, access) in [
        (web::WEB_SEARCH, "Web search (SearXNG / Brave)", "Configured search providers; result pages fetched only where robots.txt allows"),
        (web::ATS_BOARDS, "Company ATS boards", "Official public board APIs (Greenhouse, Lever, Ashby, Recruitee, Workable, SmartRecruiters)"),
        (web::CAREER_PAGES, "Employer career pages", "robots.txt-respecting crawl: JSON-LD JobPosting, sitemaps, RSS/Atom"),
    ] {
        let (india, global) = source_regions(id);
        out.push(SourceInfo { id, name, india, global, access, ready: layers.iter().any(|(l, on, _)| *l == id && *on) });
    }
    out
}

#[derive(Debug, Serialize)]
pub struct ScopeSettings {
    pub scope: &'static str,
    /// The user's chosen sources; `null` = every source that serves the scope.
    pub enabled_sources: Option<Vec<String>>,
}

pub async fn user_sources(pool: &PgPool, user: Uuid, scope: &str) -> Result<Vec<String>, sqlx::Error> {
    let row = sqlx::query_scalar::<_, Option<Vec<String>>>(
        "SELECT enabled_sources FROM discovery_scope_settings WHERE user_id = $1 AND scope = $2",
    )
    .bind(user)
    .bind(of(scope))
    .fetch_optional(pool)
    .await?;
    Ok(row.flatten().unwrap_or_default())
}

pub async fn settings(pool: &PgPool, user: Uuid) -> Result<Vec<ScopeSettings>, sqlx::Error> {
    let mut out = Vec::new();
    for scope in CONFIGURABLE {
        let row = sqlx::query_scalar::<_, Option<Vec<String>>>(
            "SELECT enabled_sources FROM discovery_scope_settings WHERE user_id = $1 AND scope = $2",
        )
        .bind(user)
        .bind(*scope)
        .fetch_optional(pool)
        .await?;
        out.push(ScopeSettings { scope: *scope, enabled_sources: row.flatten() });
    }
    Ok(out)
}

/// Save the user's sources for a scope (`None` = back to every source).
/// Unknown ids are rejected; an empty list is refused (it would make every
/// run of that scope empty — disable the profile instead).
pub async fn save(pool: &PgPool, user: Uuid, scope: &str, sources_in: Option<Vec<String>>) -> Result<(), String> {
    if !CONFIGURABLE.contains(&scope) {
        return Err("scope must be india or global".into());
    }
    let known: Vec<&str> = catalog().iter().map(|s| s.id).collect();
    let list = match sources_in {
        None => None,
        Some(list) => {
            let mut clean: Vec<String> = Vec::new();
            for s in list {
                let s = s.trim().to_ascii_lowercase();
                if !known.contains(&s.as_str()) {
                    return Err(format!("Unknown source {s}"));
                }
                if !clean.contains(&s) {
                    clean.push(s);
                }
            }
            if clean.is_empty() {
                return Err("Choose at least one source, or reset to all sources".into());
            }
            Some(clean)
        }
    };
    sqlx::query(
        "INSERT INTO discovery_scope_settings (user_id, scope, enabled_sources) VALUES ($1, $2, $3)
         ON CONFLICT (user_id, scope) DO UPDATE SET enabled_sources = EXCLUDED.enabled_sources, updated_at = NOW()",
    )
    .bind(user)
    .bind(scope)
    .bind(list)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_selects_sources() {
        assert!(!allowed("india", "remotive", &[]));
        assert!(allowed("global", "remotive", &[]));
        assert!(allowed("all", "remotive", &[]));
        assert!(allowed("india", web::CAREER_PAGES, &[]));
        // The user's own list narrows further.
        assert!(!allowed("india", "jooble", &["career_pages".into()]));
        // Runs from before scopes behave like `all`.
        assert_eq!(of(""), "all");
    }

    #[test]
    fn only_clearly_other_scope_postings_are_dropped() {
        assert!(region_allowed("india", Region::GlobalRemote, Some(true)), "worldwide remote is open to India");
        assert!(region_allowed("india", Region::GlobalRemote, None), "not stated: kept as uncertainty");
        assert!(!region_allowed("india", Region::Country, Some(false)));
        assert!(region_allowed("india", Region::RemoteIndia, Some(true)));
        assert!(region_allowed("india", Region::Unknown, None), "unknown is kept (labelled), not called India");
        assert!(!region_allowed("global", Region::India, Some(true)));
        assert!(region_allowed("global", Region::GlobalRemote, Some(true)));
        assert!(region_allowed("all", Region::India, Some(true)) && region_allowed("all", Region::Country, Some(false)));
    }

    #[test]
    fn list_conditions() {
        assert!(region_sql("india").contains("remote_india"));
        assert!(!region_sql("global").contains("unknown"));
        assert_eq!(region_sql("all"), "TRUE");
    }
}
