//! Location matching with Indian city aliases.
//!
//! Job sources spell Indian locations inconsistently ("Bangalore" /
//! "Bengaluru", "Gurgaon" / "Gurugram", "Delhi NCR" / "Noida"). Filters
//! match a configured location against a posting's free-text location using
//! these alias groups and whole-term matching (so "ncr" never matches inside
//! another word). "India" matches any posting that names India or a known
//! Indian city.

use super::text::contains_term;

/// Canonical filter value → aliases that count as that location.
const GROUPS: &[(&str, &[&str])] = &[
    ("bengaluru", &["bengaluru", "bangalore"]),
    ("chennai", &["chennai", "madras"]),
    ("hyderabad", &["hyderabad", "secunderabad"]),
    ("pune", &["pune"]),
    ("mumbai", &["mumbai", "bombay", "navi mumbai", "thane"]),
    ("delhi ncr", &["delhi ncr", "delhi", "new delhi", "ncr", "noida", "greater noida", "gurugram", "gurgaon", "ghaziabad", "faridabad"]),
    ("delhi", &["delhi", "new delhi", "delhi ncr"]),
    ("noida", &["noida", "greater noida"]),
    ("gurugram", &["gurugram", "gurgaon"]),
    ("ahmedabad", &["ahmedabad", "gandhinagar"]),
    ("kolkata", &["kolkata", "calcutta"]),
    ("kochi", &["kochi", "cochin"]),
];

/// Cities offered as presets in the UI (also accepted as filter values).
pub const INDIA_CITY_PRESETS: &[&str] = &[
    "Bengaluru", "Chennai", "Hyderabad", "Pune", "Mumbai", "Delhi NCR", "Noida", "Gurugram", "Ahmedabad",
];

fn aliases(filter: &str) -> Option<&'static [&'static str]> {
    GROUPS.iter().find(|(key, alts)| *key == filter || alts.contains(&filter)).map(|(_, alts)| *alts)
}

/// Does `location` (free text from a posting) satisfy the configured
/// location `filter`? Both are compared case-insensitively.
pub fn location_matches(filter: &str, location: &str) -> bool {
    let filter = filter.trim().to_lowercase();
    if filter.is_empty() {
        return true;
    }
    let location = location.to_lowercase();
    if filter == "india" {
        return contains_term(&location, "india")
            || GROUPS.iter().flat_map(|(_, alts)| alts.iter()).any(|a| contains_term(&location, a));
    }
    match aliases(&filter) {
        Some(alts) => alts.iter().any(|a| contains_term(&location, a)),
        None => location.contains(&filter),
    }
}

#[cfg(test)]
mod tests {
    use super::location_matches;

    #[test]
    fn indian_aliases_and_india_wide() {
        assert!(location_matches("Bengaluru", "Bangalore, Karnataka"));
        assert!(location_matches("bangalore", "Bengaluru"));
        assert!(location_matches("Gurugram", "Gurgaon, Haryana"));
        assert!(location_matches("Delhi NCR", "Noida, Uttar Pradesh"));
        assert!(location_matches("India", "Pune"));
        assert!(location_matches("India", "Remote - India"));
        assert!(!location_matches("India", "Berlin, Germany"));
        assert!(!location_matches("Delhi NCR", "Lincroft, NJ")); // "ncr" only as a whole term
        assert!(!location_matches("Pune", "Bengaluru"));
        assert!(location_matches("Berlin", "Berlin, Germany")); // non-Indian: substring as before
    }
}
