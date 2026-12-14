//! Job freshness and lifecycle.
//!
//! The displayed state is *derived* from stored timestamps and counters, so
//! there is no second status column to keep in sync. One SQL expression is
//! the single source of truth (used by the inbox list, filters and the
//! workspace); the thresholds below are documented in
//! `docs/ai/job-intelligence.md`.
//!
//! States, first match wins:
//! 1. `lifecycle_override` (manual correction: active | expired | closed)
//! 2. closed            — the source explicitly reported closure
//! 3. expired           — absent from 3+ consecutive successful full
//!                        company-board fetches (inferred)
//! 4. possibly_expired  — absent from 1-2 such fetches
//! 5. reposted          — detected as a repost within the last 30 days
//! 6. new               — first seen within the last 3 days
//! 7. possibly_expired  — source posting date older than 60 days, or an
//!                        automated-source job not seen for 21+ days and
//!                        first seen 30+ days ago
//! 8. active            — no expiry signal (NOT a confirmation the job is open)
//!
//! Aggregator feeds never make a job `expired`: their results are filtered
//! and capped, so disappearing from them is not evidence of closure.

/// Manual corrections accepted by `PUT /jobs/{id}/lifecycle`.
pub const LIFECYCLE_OVERRIDES: &[&str] = &["active", "expired", "closed"];

/// Every derived state.
pub const STATES: &[&str] = &["new", "active", "possibly_expired", "expired", "reposted", "closed"];

pub const EXPIRED_MISSES: i32 = 3;
pub const NEW_DAYS: i64 = 3;
pub const REPOST_DAYS: i64 = 30;
pub const STALE_POSTED_DAYS: i64 = 60;
pub const UNSEEN_DAYS: i64 = 21;
pub const UNSEEN_MIN_AGE_DAYS: i64 = 30;
/// A same-id posting whose source date moves forward by at least this many
/// days is treated as reposted.
pub const REPOST_MIN_GAP_DAYS: i64 = 7;
/// "Recently posted" filter window (source posting date only).
pub const RECENT_POSTED_DAYS: i64 = 7;
/// "High fit" filter threshold (same as the "Strong fit" label).
pub const HIGH_FIT_SCORE: i16 = 75;

/// Derived state for a `jobs` row aliased `j`.
pub const STATE_SQL: &str = "(CASE
    WHEN j.lifecycle_override IS NOT NULL THEN j.lifecycle_override
    WHEN j.source_closed_at IS NOT NULL THEN 'closed'
    WHEN j.expires_at IS NOT NULL AND j.expires_at < NOW() THEN 'expired'
    WHEN j.missed_checks >= 3 THEN 'expired'
    WHEN j.missed_checks >= 1 THEN 'possibly_expired'
    WHEN j.reposted_at IS NOT NULL AND j.reposted_at > NOW() - INTERVAL '30 days' THEN 'reposted'
    WHEN j.first_seen_at > NOW() - INTERVAL '3 days' THEN 'new'
    WHEN j.posted_at IS NOT NULL AND j.posted_at < CURRENT_DATE - 60 THEN 'possibly_expired'
    WHEN j.source <> 'manual' AND j.last_seen_at IS NOT NULL
         AND j.last_seen_at < NOW() - INTERVAL '21 days'
         AND j.first_seen_at < NOW() - INTERVAL '30 days' THEN 'possibly_expired'
    ELSE 'active' END)";

/// Human-readable reason for [`STATE_SQL`] (same branch order).
pub const REASON_SQL: &str = "(CASE
    WHEN j.lifecycle_override IS NOT NULL THEN 'Set manually' || COALESCE(': ' || j.lifecycle_note, '')
    WHEN j.source_closed_at IS NOT NULL THEN 'The source reported this posting as closed'
    WHEN j.expires_at IS NOT NULL AND j.expires_at < NOW() THEN 'Closing date ' || TO_CHAR(j.expires_at, 'YYYY-MM-DD') || ' (from the source) has passed'
    WHEN j.missed_checks >= 3 THEN 'Not on the company job board in the last ' || j.missed_checks || ' successful checks (inferred)'
    WHEN j.missed_checks >= 1 THEN 'Not on the company job board in the last ' || j.missed_checks || ' successful check(s)'
    WHEN j.reposted_at IS NOT NULL AND j.reposted_at > NOW() - INTERVAL '30 days' THEN 'Reposted by the source on ' || TO_CHAR(j.reposted_at, 'YYYY-MM-DD')
    WHEN j.first_seen_at > NOW() - INTERVAL '3 days' THEN 'First seen ' || TO_CHAR(j.first_seen_at, 'YYYY-MM-DD')
    WHEN j.posted_at IS NOT NULL AND j.posted_at < CURRENT_DATE - 60 THEN 'Source posting date is ' || (CURRENT_DATE - j.posted_at) || ' days ago'
    WHEN j.source <> 'manual' AND j.last_seen_at IS NOT NULL
         AND j.last_seen_at < NOW() - INTERVAL '21 days'
         AND j.first_seen_at < NOW() - INTERVAL '30 days' THEN 'Not seen in any search since ' || TO_CHAR(j.last_seen_at, 'YYYY-MM-DD')
    ELSE 'No expiry signal' END)";

/// Inbox filter views (`GET /jobs?view=`).
pub const VIEWS: &[&str] = &[
    "new",
    "recent",
    "reposted",
    "possibly_expired",
    "expired",
    "high_fit",
    "needs_analysis",
    "analysis_failed",
    "shortlisted",
    "rejected",
];

/// SQL condition for a view over the list sub-select aliased `x` (columns
/// `freshness`, `posted_at`, `reposted_at`, `fit_score`, `analysis_status`,
/// `analysis_method`, `status`). `None` for unknown views. Only these fixed
/// strings are ever interpolated into SQL.
pub fn view_condition(view: &str) -> Option<&'static str> {
    Some(match view {
        "new" => "x.freshness = 'new'",
        "recent" => "x.posted_at IS NOT NULL AND x.posted_at >= CURRENT_DATE - 7",
        "reposted" => "x.reposted_at IS NOT NULL",
        "possibly_expired" => "x.freshness = 'possibly_expired'",
        "expired" => "x.freshness IN ('expired', 'closed')",
        "high_fit" => "x.fit_score IS NOT NULL AND x.fit_score >= 75",
        "needs_analysis" => {
            "(x.analysis_status = 'not_requested' OR (x.analysis_method IS NULL AND x.analysis_status = 'completed'))"
        }
        "analysis_failed" => "x.analysis_status = 'failed'",
        "shortlisted" => "x.status = 'shortlisted'",
        "rejected" => "x.status = 'rejected'",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_view_has_a_condition() {
        for view in VIEWS {
            assert!(view_condition(view).is_some(), "{view}");
        }
        assert!(view_condition("drop table jobs").is_none());
    }

    #[test]
    fn sql_thresholds_match_constants() {
        assert!(STATE_SQL.contains(&format!("missed_checks >= {EXPIRED_MISSES}")));
        assert!(STATE_SQL.contains(&format!("INTERVAL '{NEW_DAYS} days'")));
        assert!(STATE_SQL.contains(&format!("INTERVAL '{REPOST_DAYS} days'")));
        assert!(STATE_SQL.contains(&format!("CURRENT_DATE - {STALE_POSTED_DAYS}")));
        assert!(STATE_SQL.contains(&format!("INTERVAL '{UNSEEN_DAYS} days'")));
        assert!(STATE_SQL.contains(&format!("INTERVAL '{UNSEEN_MIN_AGE_DAYS} days'")));
        assert!(view_condition("recent").unwrap().contains(&format!("CURRENT_DATE - {RECENT_POSTED_DAYS}")));
        assert!(view_condition("high_fit").unwrap().contains(&format!(">= {HIGH_FIT_SCORE}")));
        for state in STATES {
            assert!(STATE_SQL.contains(&format!("'{state}'")), "{state}");
        }
        for o in LIFECYCLE_OVERRIDES {
            assert!(STATES.contains(o));
        }
    }
}
