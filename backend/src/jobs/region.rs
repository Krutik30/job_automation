//! Regional classification of a posting (docs/discovery/INDIA_AND_GLOBAL.md).
//!
//! Rules (versioned; `RULES_VERSION` is stored with each classification so
//! jobs classified by older rules can be re-classified):
//! - India is named (country or a known Indian city, `locations.rs`):
//!   `remote_india` when remote, `hybrid_india` when hybrid, else `india`.
//! - Remote without India: `global_remote` only when the posting says it is
//!   open worldwide (or names no geography at all, with eligibility marked
//!   "not stated"); remote limited to another country or region is
//!   `country` with that eligibility. **Remote is never assumed to include
//!   India.**
//! - Another country named: `country` with its ISO code when known.
//! - Nothing recognisable (including no location): `unknown`. A missing
//!   location is never treated as India.
//!
//! The source's own eligibility text (e.g. Remotive's "candidate required
//! location", Adzuna's country) is part of the input and is kept in
//! `eligibility`.

use serde::Serialize;

use super::{locations::location_matches, text::contains_term};

/// 2: India eligibility separated from region.
pub const RULES_VERSION: i16 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Region {
    India,
    RemoteIndia,
    HybridIndia,
    GlobalRemote,
    Country,
    Unknown,
}

impl Region {
    pub fn id(self) -> &'static str {
        match self {
            Region::India => "india",
            Region::RemoteIndia => "remote_india",
            Region::HybridIndia => "hybrid_india",
            Region::GlobalRemote => "global_remote",
            Region::Country => "country",
            Region::Unknown => "unknown",
        }
    }

    /// The discovery scope a region belongs to (`unknown` belongs to none:
    /// it is shown under "All jobs" only).
    pub fn scope(self) -> Option<&'static str> {
        match self {
            Region::India | Region::RemoteIndia | Region::HybridIndia => Some("india"),
            Region::GlobalRemote | Region::Country => Some("global"),
            Region::Unknown => None,
        }
    }
}

pub const REGION_IDS: &[&str] = &["india", "remote_india", "hybrid_india", "global_remote", "country", "unknown"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Classification {
    pub region: Region,
    pub country_code: Option<&'static str>,
    /// Human-readable eligibility ("Remote — US only", "Not stated by the source").
    pub eligibility: Option<String>,
    /// Can someone based in India apply? `Some(true)` India or open
    /// worldwide; `Some(false)` limited to another country/area; `None`
    /// unknown (kept as uncertainty, never guessed).
    pub india_eligible: Option<bool>,
}

/// Country names and common city names → ISO 3166-1 alpha-2. Only used on
/// short location/eligibility text, never on descriptions.
const COUNTRIES: &[(&str, &[&str])] = &[
    ("US", &["united states", "usa", "u.s.", "us", "new york", "san francisco", "seattle", "austin", "boston", "chicago", "california", "texas"]),
    ("GB", &["united kingdom", "uk", "england", "london", "manchester", "scotland"]),
    ("CA", &["canada", "toronto", "vancouver", "montreal"]),
    ("DE", &["germany", "berlin", "munich", "hamburg"]),
    ("NL", &["netherlands", "amsterdam"]),
    ("FR", &["france", "paris"]),
    ("IE", &["ireland", "dublin"]),
    ("ES", &["spain", "madrid", "barcelona"]),
    ("PL", &["poland", "warsaw", "krakow"]),
    ("PT", &["portugal", "lisbon"]),
    ("AU", &["australia", "sydney", "melbourne"]),
    ("SG", &["singapore"]),
    ("AE", &["united arab emirates", "uae", "dubai", "abu dhabi"]),
    ("JP", &["japan", "tokyo"]),
    ("BR", &["brazil", "sao paulo"]),
    ("MX", &["mexico"]),
    ("PH", &["philippines", "manila"]),
    ("PK", &["pakistan"]),
    ("BD", &["bangladesh"]),
    ("LK", &["sri lanka"]),
    ("NP", &["nepal"]),
];

/// Multi-country areas: not India, not worldwide.
const AREAS: &[(&str, &str)] = &[
    ("europe", "Europe"), ("emea", "EMEA"), ("eu", "EU"), ("north america", "North America"),
    ("latam", "Latin America"), ("latin america", "Latin America"), ("americas", "Americas"),
    ("apac", "APAC"), ("asia pacific", "APAC"), ("africa", "Africa"), ("cet", "Central European time zones"),
];

const WORLDWIDE: &[&str] = &["worldwide", "anywhere", "global", "globally", "any location", "all countries"];

fn country_of(text: &str) -> Option<&'static str> {
    COUNTRIES.iter().find(|(_, names)| names.iter().any(|n| contains_term(text, n))).map(|(code, _)| *code)
}

/// Classify a posting from its location text, work arrangement
/// (`remote` | `hybrid` | `onsite` | `unknown`) and an optional source
/// eligibility hint (free text or a two-letter country code).
pub fn classify(location: Option<&str>, work_arrangement: &str, hint: Option<&str>) -> Classification {
    let hint = hint.map(str::trim).filter(|h| !h.is_empty());
    // A bare two-letter code from the source (Adzuna's country).
    let hint_code = hint.filter(|h| h.len() == 2 && h.chars().all(|c| c.is_ascii_alphabetic())).map(|h| h.to_ascii_lowercase());
    let text = format!("{} {}", location.unwrap_or(""), hint.filter(|_| hint_code.is_none()).unwrap_or("")).to_lowercase();
    let text = text.trim();
    let arrangement = work_arrangement.to_ascii_lowercase();
    let remote = arrangement == "remote" || contains_term(text, "remote") || contains_term(text, "work from home");
    let hybrid = arrangement == "hybrid" || contains_term(text, "hybrid");

    let india = hint_code.as_deref() == Some("in") || (!text.is_empty() && location_matches("india", text));
    if india {
        let (region, eligibility) = if remote {
            (Region::RemoteIndia, Some("Remote within India".to_string()))
        } else if hybrid {
            (Region::HybridIndia, None)
        } else {
            (Region::India, None)
        };
        return Classification { region, country_code: Some("IN"), eligibility, india_eligible: Some(true) };
    }

    let code = hint_code
        .as_deref()
        .and_then(|c| COUNTRIES.iter().find(|(iso, _)| iso.eq_ignore_ascii_case(c)).map(|(iso, _)| *iso))
        .or_else(|| country_of(text));
    let area = AREAS.iter().find(|(k, _)| contains_term(text, k)).map(|(_, label)| *label);

    if remote {
        if let Some(code) = code {
            return Classification { region: Region::Country, country_code: Some(code), eligibility: Some(format!("Remote — {code} only")), india_eligible: Some(false) };
        }
        if let Some(area) = area {
            return Classification { region: Region::Country, country_code: None, eligibility: Some(format!("Remote — {area} only")), india_eligible: Some(false) };
        }
        let stated = WORLDWIDE.iter().any(|w| contains_term(text, w));
        return Classification {
            region: Region::GlobalRemote,
            country_code: None,
            eligibility: Some(if stated { "Remote, open worldwide".into() } else { "Remote; eligible countries not stated by the source".into() }),
            india_eligible: if stated { Some(true) } else { None },
        };
    }
    if let Some(code) = code {
        return Classification { region: Region::Country, country_code: Some(code), eligibility: None, india_eligible: Some(false) };
    }
    if let Some(area) = area {
        return Classification { region: Region::Country, country_code: None, eligibility: Some(area.to_string()), india_eligible: Some(false) };
    }
    Classification { region: Region::Unknown, country_code: None, eligibility: None, india_eligible: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(loc: Option<&str>, arr: &str, hint: Option<&str>) -> Region {
        classify(loc, arr, hint).region
    }

    #[test]
    fn india_variants() {
        assert_eq!(r(Some("Bengaluru, Karnataka"), "onsite", None), Region::India);
        assert_eq!(r(Some("Remote - India"), "remote", None), Region::RemoteIndia);
        assert_eq!(r(Some("Pune"), "hybrid", None), Region::HybridIndia);
        assert_eq!(r(Some("Gurgaon"), "unknown", None), Region::India);
        assert_eq!(classify(Some("Mumbai"), "onsite", None).country_code, Some("IN"));
        // Adzuna India: the source's country code.
        assert_eq!(r(Some("Karnataka"), "unknown", Some("in")), Region::India);
    }

    #[test]
    fn remote_is_never_assumed_to_include_india() {
        assert_eq!(r(Some("Remote - US"), "remote", None), Region::Country);
        assert_eq!(classify(Some("Remote (USA only)"), "remote", None).country_code, Some("US"));
        assert_eq!(r(Some("Remote, Europe"), "remote", None), Region::Country);
        assert_eq!(classify(Some("Remote"), "remote", Some("EMEA")).eligibility.as_deref(), Some("Remote — EMEA only"));
        let open = classify(Some("Remote - Worldwide"), "remote", None);
        assert_eq!(open.region, Region::GlobalRemote);
        assert_eq!(open.eligibility.as_deref(), Some("Remote, open worldwide"));
        let unstated = classify(Some("Remote"), "remote", None);
        assert_eq!(unstated.region, Region::GlobalRemote);
        assert_eq!(unstated.india_eligible, None, "uncertainty preserved");
        assert_eq!(open.india_eligible, Some(true), "worldwide remote is open to India");
        assert!(unstated.eligibility.unwrap().contains("not stated"));
        assert_eq!(classify(Some("Remote - US"), "remote", None).india_eligible, Some(false));
    }

    #[test]
    fn missing_location_is_unknown_not_india() {
        assert_eq!(r(None, "unknown", None), Region::Unknown);
        assert_eq!(r(Some(""), "onsite", None), Region::Unknown);
        assert_eq!(r(Some("Head office"), "onsite", None), Region::Unknown);
        assert_eq!(Region::Unknown.scope(), None);
    }

    #[test]
    fn other_countries() {
        assert_eq!(classify(Some("Berlin, Germany"), "onsite", None).country_code, Some("DE"));
        assert_eq!(classify(Some("London"), "hybrid", None).country_code, Some("GB"));
        assert_eq!(Region::Country.scope(), Some("global"));
        // Whole terms only: "Lincroft" does not contain the term "us" etc.
        assert_eq!(r(Some("Lincroft"), "onsite", None), Region::Unknown);
    }
}
