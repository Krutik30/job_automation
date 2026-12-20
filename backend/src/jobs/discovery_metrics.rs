//! Discovery Intelligence (docs/discovery/DISCOVERY_INTELLIGENCE.md).
//!
//! Every figure is read from stored runtime records:
//! - `job_search_runs` (counts, `source_results`, and — from
//!   `metrics_version` 1 — rejected reasons, regions, duplicate candidates,
//!   expiries, outside-scope);
//! - `jobs` (current regions and fit, a live snapshot, not history);
//! - `search_provider_usage` (requests per provider and day);
//! - `discovery_targets` (shared registry of employer boards and sites).
//!
//! Runs recorded before `metrics_version` existed report the new measures as
//! `null` with the number of measured runs, never an estimate. Users see
//! their own runs; provider usage and the shared registry are
//! administrator-only.

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{FromRow, PgPool};
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Debug, Default, Deserialize)]
pub struct MetricsQuery {
    /// Inclusive dates (default: the last 30 days).
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    /// india | global | all | any (default any = every run).
    pub scope: Option<String>,
    /// One source id (feeds and layers), optional.
    pub source: Option<String>,
    pub limit: Option<i64>,
}

struct Range {
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    scope: String,
    source: String,
}

fn range(q: &MetricsQuery) -> Result<Range, String> {
    let today = Utc::now().date_naive();
    let to = q.to.unwrap_or(today);
    let from = q.from.unwrap_or(to - chrono::Duration::days(30));
    if from > to || (to - from).num_days() > 366 {
        return Err("Choose a date range of at most one year (from ≤ to)".into());
    }
    let scope = q.scope.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("any").to_string();
    if !["any", "india", "global", "all"].contains(&scope.as_str()) {
        return Err("scope must be any, india, global or all".into());
    }
    let source = q.source.as_deref().unwrap_or("").trim().to_ascii_lowercase();
    if source.len() > 40 || !source.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err("Unknown source".into());
    }
    Ok(Range {
        from: from.and_hms_opt(0, 0, 0).map(|d| d.and_utc()).unwrap_or_else(Utc::now),
        to: (to + chrono::Duration::days(1)).and_hms_opt(0, 0, 0).map(|d| d.and_utc()).unwrap_or_else(Utc::now),
        scope,
        source,
    })
}

const RUN_FILTER: &str = "r.user_id = $1 AND r.started_at >= $2 AND r.started_at < $3 AND r.status <> 'running'
    AND ($4 = 'any' OR COALESCE(r.scope, 'all') = $4)";

#[derive(Debug, Serialize, FromRow)]
pub struct RunMetrics {
    pub id: Uuid,
    pub started_at: DateTime<Utc>,
    pub completed_at: Option<DateTime<Utc>>,
    pub duration_seconds: Option<f64>,
    /// `null` = quick search or a run from before scopes.
    pub scope: Option<String>,
    pub trigger: String,
    pub profile_name: Option<String>,
    pub status: String,
    /// Listings returned by all sources.
    pub discovered: i32,
    /// New unique jobs.
    pub inserted: i32,
    /// Previously known, unchanged.
    pub unchanged: i32,
    pub updated: i32,
    /// Automatically linked to an existing job (same URL / same content).
    pub duplicates: i32,
    /// Records that failed validation.
    pub rejected: i32,
    /// Filtered out (profile, exclusions, age, limits, scope).
    pub skipped: i32,
    pub failed: i32,
    pub error: Option<String>,
    // --- metrics_version ≥ 1 (null before) ---
    pub metrics_version: Option<i16>,
    pub duplicate_candidates: Option<i32>,
    pub expired: Option<i32>,
    pub outside_scope: Option<i32>,
    pub rejected_reasons: Option<Value>,
    pub region_counts: Option<Value>,
    /// metrics_version ≥ 2: sources selected / attempted / succeeded /
    /// failed / zero results, unique employers, retained, low confidence.
    pub metrics: Option<Value>,
    /// [{source, error}] of failed sources.
    pub failed_sources: Value,
}

#[derive(Debug, Serialize, FromRow)]
pub struct SourceMetrics {
    pub source: String,
    pub runs: i64,
    pub ok_runs: i64,
    pub failed_runs: i64,
    /// Runs where the source answered but returned nothing.
    pub zero_result_runs: i64,
    pub last_success_at: Option<DateTime<Utc>>,
    pub last_failure_at: Option<DateTime<Utc>>,
    pub fetched: Option<i64>,
    pub valid: Option<i64>,
    pub rejected: Option<i64>,
    pub inserted: Option<i64>,
    pub updated: Option<i64>,
    pub unchanged: Option<i64>,
    pub duplicates: Option<i64>,
    pub avg_duration_ms: Option<f64>,
    /// Only from runs with metrics_version ≥ 1.
    pub measured_runs: i64,
    pub missing_description: Option<i64>,
    #[sqlx(skip)]
    pub last_error: Option<String>,
    /// valid / (valid + rejected); null when nothing was returned.
    #[sqlx(skip)]
    pub extraction_success_rate: Option<f64>,
    /// duplicates / (inserted + updated + unchanged + duplicates).
    #[sqlx(skip)]
    pub duplicate_rate: Option<f64>,
    /// Saved postings by region (measured runs only).
    #[sqlx(skip)]
    pub regions: BTreeMap<String, i64>,
    /// ok / healthy | degraded | failing | idle
    #[sqlx(skip)]
    pub health: &'static str,
}

#[derive(Debug, Serialize)]
pub struct RegionMetrics {
    pub region: String,
    /// New + updated + unchanged + linked postings saved by measured runs.
    pub saved_in_range: Option<i64>,
    /// Your jobs in this region now (live snapshot, all time).
    pub jobs_now: i64,
    /// … of which scored Strong or Good fit.
    pub strong_or_good_fit: i64,
    pub applications: i64,
}

#[derive(Debug, Serialize)]
pub struct Overview {
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub scope: String,
    pub runs: Vec<RunMetrics>,
    pub totals: Totals,
    pub sources: Vec<SourceMetrics>,
    pub regions: Vec<RegionMetrics>,
    /// Runs in range that carry the newer measures / all runs in range.
    pub measured_runs: i64,
    pub total_runs: i64,
}

#[derive(Debug, Default, Serialize)]
pub struct Totals {
    pub discovered: i64,
    pub inserted: i64,
    pub unchanged: i64,
    pub updated: i64,
    pub duplicates: i64,
    pub rejected: i64,
    pub skipped: i64,
    pub duplicate_candidates: Option<i64>,
    pub expired: Option<i64>,
    pub outside_scope: Option<i64>,
    pub rejected_reasons: BTreeMap<String, i64>,
    pub avg_duration_seconds: Option<f64>,
    /// Sums of `metrics` over runs with metrics_version ≥ 2 (null when none).
    pub unique_employers_max: Option<i64>,
    pub sources_zero_results: Option<i64>,
    pub low_confidence: Option<i64>,
    pub retained: Option<i64>,
    pub v2_runs: i64,
}

fn health(s: &SourceMetrics) -> &'static str {
    if s.runs == 0 {
        "idle"
    } else if s.failed_runs == 0 {
        "healthy"
    } else if s.ok_runs == 0 || s.last_failure_at > s.last_success_at {
        "failing"
    } else {
        "degraded"
    }
}

pub async fn overview(pool: &PgPool, user: Uuid, q: &MetricsQuery) -> Result<Overview, String> {
    let r = range(q)?;
    let db = |e: sqlx::Error| e.to_string();
    let runs = sqlx::query_as::<_, RunMetrics>(&format!(
        "SELECT r.id, r.started_at, r.completed_at,
                EXTRACT(EPOCH FROM (r.completed_at - r.started_at))::float8 AS duration_seconds,
                r.scope, r.\"trigger\" AS trigger, r.profile_name, r.status, r.discovered, r.inserted, r.unchanged,
                r.updated, r.duplicates, r.rejected, r.skipped, r.failed, r.error, r.metrics_version,
                r.duplicate_candidates, r.expired, r.outside_scope, r.rejected_reasons, r.region_counts, r.metrics,
                COALESCE((SELECT jsonb_agg(jsonb_build_object('source', e->>'source', 'error', e->>'error'))
                          FROM jsonb_array_elements(r.source_results) e WHERE e->>'status' = 'failed'), '[]'::jsonb) AS failed_sources
         FROM job_search_runs r
         WHERE {RUN_FILTER}
           AND ($5 = '' OR EXISTS (SELECT 1 FROM jsonb_array_elements(r.source_results) e WHERE e->>'source' = $5))
         ORDER BY r.started_at DESC LIMIT $6"
    ))
    .bind(user)
    .bind(r.from)
    .bind(r.to)
    .bind(&r.scope)
    .bind(&r.source)
    .bind(q.limit.unwrap_or(50).clamp(1, 500))
    .fetch_all(pool)
    .await
    .map_err(db)?;

    // Totals over every run in range (not only the listed page).
    let (total_runs, measured_runs, discovered, inserted, unchanged, updated, duplicates, rejected, skipped, candidates, expired, outside, avg_secs) =
        sqlx::query_as::<_, (i64, i64, i64, i64, i64, i64, i64, i64, i64, Option<i64>, Option<i64>, Option<i64>, Option<f64>)>(&format!(
            "SELECT COUNT(*), COUNT(*) FILTER (WHERE r.metrics_version IS NOT NULL),
                    COALESCE(SUM(r.discovered), 0)::bigint, COALESCE(SUM(r.inserted), 0)::bigint,
                    COALESCE(SUM(r.unchanged), 0)::bigint, COALESCE(SUM(r.updated), 0)::bigint,
                    COALESCE(SUM(r.duplicates), 0)::bigint, COALESCE(SUM(r.rejected), 0)::bigint,
                    COALESCE(SUM(r.skipped), 0)::bigint,
                    SUM(r.duplicate_candidates)::bigint, SUM(r.expired)::bigint, SUM(r.outside_scope)::bigint,
                    AVG(EXTRACT(EPOCH FROM (r.completed_at - r.started_at)))::float8
             FROM job_search_runs r WHERE {RUN_FILTER}"
        ))
        .bind(user)
        .bind(r.from)
        .bind(r.to)
        .bind(&r.scope)
        .fetch_one(pool)
        .await
        .map_err(db)?;
    let reasons: Vec<(String, i64)> = sqlx::query_as(&format!(
        "SELECT x.key, SUM(x.value::text::bigint)::bigint
         FROM job_search_runs r, jsonb_each(COALESCE(r.rejected_reasons, '{{}}'::jsonb)) x
         WHERE {RUN_FILTER} GROUP BY x.key ORDER BY 2 DESC"
    ))
    .bind(user)
    .bind(r.from)
    .bind(r.to)
    .bind(&r.scope)
    .fetch_all(pool)
    .await
    .map_err(db)?;

    let (v2_runs, employers_max, zero, low, retained) = sqlx::query_as::<_, (i64, Option<i64>, Option<i64>, Option<i64>, Option<i64>)>(&format!(
        "SELECT COUNT(*) FILTER (WHERE r.metrics IS NOT NULL),
                MAX((r.metrics->>'unique_employers')::bigint),
                SUM((r.metrics->>'sources_zero_results')::bigint)::bigint,
                SUM((r.metrics->>'low_confidence')::bigint)::bigint,
                SUM((r.metrics->>'retained')::bigint)::bigint
         FROM job_search_runs r WHERE {RUN_FILTER}"
    ))
    .bind(user)
    .bind(r.from)
    .bind(r.to)
    .bind(&r.scope)
    .fetch_one(pool)
    .await
    .map_err(db)?;

    // Per source, from each run's stored `source_results`.
    let mut sources = sqlx::query_as::<_, SourceMetrics>(&format!(
        "SELECT e->>'source' AS source, COUNT(*) AS runs,
                COUNT(*) FILTER (WHERE e->>'status' = 'ok') AS ok_runs,
                COUNT(*) FILTER (WHERE e->>'status' = 'failed') AS failed_runs,
                COUNT(*) FILTER (WHERE e->>'status' = 'ok' AND COALESCE((e->>'fetched')::bigint, 0) = 0) AS zero_result_runs,
                MAX(r.started_at) FILTER (WHERE e->>'status' = 'ok') AS last_success_at,
                MAX(r.started_at) FILTER (WHERE e->>'status' = 'failed') AS last_failure_at,
                SUM((e->>'fetched')::bigint)::bigint AS fetched, SUM((e->>'valid')::bigint)::bigint AS valid,
                SUM((e->>'rejected')::bigint)::bigint AS rejected, SUM((e->>'inserted')::bigint)::bigint AS inserted,
                SUM((e->>'updated')::bigint)::bigint AS updated, SUM((e->>'unchanged')::bigint)::bigint AS unchanged,
                SUM((e->>'duplicates')::bigint)::bigint AS duplicates,
                AVG((e->>'duration_ms')::float8) AS avg_duration_ms,
                COUNT(*) FILTER (WHERE r.metrics_version IS NOT NULL) AS measured_runs,
                (SUM((e->>'missing_description')::bigint) FILTER (WHERE r.metrics_version IS NOT NULL))::bigint AS missing_description
         FROM job_search_runs r, jsonb_array_elements(r.source_results) e
         WHERE {RUN_FILTER} AND ($5 = '' OR e->>'source' = $5)
         GROUP BY e->>'source' ORDER BY e->>'source'"
    ))
    .bind(user)
    .bind(r.from)
    .bind(r.to)
    .bind(&r.scope)
    .bind(&r.source)
    .fetch_all(pool)
    .await
    .map_err(db)?;
    let last_errors: Vec<(String, Option<String>)> = sqlx::query_as(&format!(
        "SELECT DISTINCT ON (e->>'source') e->>'source', e->>'error'
         FROM job_search_runs r, jsonb_array_elements(r.source_results) e
         WHERE {RUN_FILTER} AND e->>'status' = 'failed'
         ORDER BY e->>'source', r.started_at DESC"
    ))
    .bind(user)
    .bind(r.from)
    .bind(r.to)
    .bind(&r.scope)
    .fetch_all(pool)
    .await
    .map_err(db)?;
    let source_regions: Vec<(String, String, i64)> = sqlx::query_as(&format!(
        "SELECT e->>'source', x.key, SUM(x.value::text::bigint)::bigint
         FROM job_search_runs r, jsonb_array_elements(r.source_results) e,
              jsonb_each(COALESCE(e->'regions', '{{}}'::jsonb)) x
         WHERE {RUN_FILTER} AND r.metrics_version IS NOT NULL
         GROUP BY 1, 2"
    ))
    .bind(user)
    .bind(r.from)
    .bind(r.to)
    .bind(&r.scope)
    .fetch_all(pool)
    .await
    .map_err(db)?;
    for s in &mut sources {
        s.last_error = last_errors.iter().find(|(src, _)| *src == s.source).and_then(|(_, e)| e.clone());
        s.extraction_success_rate = match (s.valid, s.rejected) {
            (Some(v), Some(rj)) if v + rj > 0 => Some(v as f64 / (v + rj) as f64),
            _ => None,
        };
        let saved = s.inserted.unwrap_or(0) + s.updated.unwrap_or(0) + s.unchanged.unwrap_or(0) + s.duplicates.unwrap_or(0);
        s.duplicate_rate = (saved > 0).then(|| s.duplicates.unwrap_or(0) as f64 / saved as f64);
        s.regions = source_regions.iter().filter(|(src, _, _)| *src == s.source).map(|(_, k, v)| (k.clone(), *v)).collect();
        s.health = health(s);
    }

    // Regions: saved postings by measured runs, plus the live job snapshot.
    let saved_by_region: Vec<(String, i64)> = sqlx::query_as(&format!(
        "SELECT x.key, SUM(x.value::text::bigint)::bigint
         FROM job_search_runs r, jsonb_each(COALESCE(r.region_counts, '{{}}'::jsonb)) x
         WHERE {RUN_FILTER} AND r.metrics_version IS NOT NULL GROUP BY x.key"
    ))
    .bind(user)
    .bind(r.from)
    .bind(r.to)
    .bind(&r.scope)
    .fetch_all(pool)
    .await
    .map_err(db)?;
    let live: Vec<(String, i64, i64, i64)> = sqlx::query_as(
        "SELECT COALESCE(j.region, 'not_classified'), COUNT(*),
                COUNT(*) FILTER (WHERE a.fit_label IN ('strong_fit', 'good_fit')),
                COUNT(DISTINCT ap.id)
         FROM jobs j
         LEFT JOIN job_analyses a ON a.job_id = j.id
         LEFT JOIN applications ap ON ap.job_id = j.id AND ap.user_id = j.user_id
         WHERE j.user_id = $1 AND j.duplicate_of IS NULL
         GROUP BY 1",
    )
    .bind(user)
    .fetch_all(pool)
    .await
    .map_err(db)?;
    let mut keys: Vec<String> = crate::jobs::region::REGION_IDS.iter().map(|s| s.to_string()).collect();
    keys.push("not_classified".into());
    let regions = keys
        .into_iter()
        .map(|k| {
            let l = live.iter().find(|(region, ..)| *region == k);
            RegionMetrics {
                saved_in_range: (measured_runs > 0 && k != "not_classified")
                    .then(|| saved_by_region.iter().find(|(region, _)| *region == k).map_or(0, |(_, v)| *v)),
                jobs_now: l.map_or(0, |x| x.1),
                strong_or_good_fit: l.map_or(0, |x| x.2),
                applications: l.map_or(0, |x| x.3),
                region: k,
            }
        })
        .collect();

    let measured = measured_runs > 0;
    Ok(Overview {
        from: r.from.date_naive(),
        to: (r.to - chrono::Duration::days(1)).date_naive(),
        scope: r.scope,
        runs,
        totals: Totals {
            discovered,
            inserted,
            unchanged,
            updated,
            duplicates,
            rejected,
            skipped,
            duplicate_candidates: candidates.filter(|_| measured),
            expired: expired.filter(|_| measured),
            outside_scope: outside.filter(|_| measured),
            rejected_reasons: reasons.into_iter().collect(),
            avg_duration_seconds: avg_secs,
            unique_employers_max: employers_max.filter(|_| v2_runs > 0),
            sources_zero_results: zero.filter(|_| v2_runs > 0),
            low_confidence: low.filter(|_| v2_runs > 0),
            retained: retained.filter(|_| v2_runs > 0),
            v2_runs,
        },
        sources,
        regions,
        measured_runs,
        total_runs,
    })
}

// ---------------------------------------------------------------------------
// Administrators: metered providers and the shared registry
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize, FromRow)]
pub struct ProviderMonth {
    pub provider: String,
    pub month: NaiveDate,
    pub requests: i64,
    pub results: i64,
    pub rate_limited: i64,
    pub errors: i64,
    pub last_success_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize)]
pub struct ProviderStatus {
    pub provider: &'static str,
    /// Usable now (enabled and configured).
    pub available: bool,
    pub enabled_setting: Option<bool>,
    pub daily_limit: i64,
    pub monthly_limit: Option<i64>,
    pub per_run_limit: Option<u32>,
    pub requests_today: i64,
    pub requests_this_month: i64,
    pub budget_exhausted: bool,
    /// Configured price (USD per 1000 requests), when entered.
    pub configured_price_per_1000_usd: Option<f64>,
    /// requests_this_month × configured price; null without a price.
    pub estimated_cost_this_month_usd: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct AdminView {
    pub providers: Vec<ProviderStatus>,
    pub history: Vec<ProviderMonth>,
    /// discovery_targets by kind and status.
    pub registry: Vec<RegistryCount>,
    /// Most recently failing registry entries (public employer hosts/boards).
    pub failing_targets: Vec<FailingTarget>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct RegistryCount {
    pub kind: String,
    pub status: String,
    pub count: i64,
}

#[derive(Debug, Serialize, FromRow)]
pub struct FailingTarget {
    pub kind: String,
    pub source: String,
    pub identifier: String,
    pub status: String,
    pub consecutive_failures: i32,
    pub last_attempt_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
}

pub async fn admin_view(pool: &PgPool) -> Result<AdminView, sqlx::Error> {
    use crate::jobs::web::provider;
    let today = |p: &'static str| async move {
        sqlx::query_scalar::<_, i64>("SELECT COALESCE(SUM(requests), 0)::bigint FROM search_provider_usage WHERE provider = $1 AND day = CURRENT_DATE")
            .bind(p)
            .fetch_one(pool)
            .await
    };
    let price = crate::config::settings::get("BRAVE_PRICE_PER_1000_USD")
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|p| p.is_finite() && *p >= 0.0);
    let brave_month = provider::month_requests(pool, provider::BRAVE).await?;
    let brave_today = today(provider::BRAVE).await?;
    let brave_daily = provider::limit_for(provider::BRAVE);
    let brave_monthly = provider::brave_monthly_limit();
    let searx_today = today(provider::SEARXNG).await?;
    let providers = vec![
        ProviderStatus {
            provider: provider::SEARXNG,
            available: provider::configured().contains(&provider::SEARXNG),
            enabled_setting: None,
            daily_limit: provider::limit_for(provider::SEARXNG),
            monthly_limit: None,
            per_run_limit: None,
            requests_today: searx_today,
            requests_this_month: provider::month_requests(pool, provider::SEARXNG).await?,
            budget_exhausted: searx_today >= provider::limit_for(provider::SEARXNG),
            configured_price_per_1000_usd: None,
            estimated_cost_this_month_usd: None,
        },
        ProviderStatus {
            provider: provider::BRAVE,
            available: provider::brave_enabled(),
            enabled_setting: Some(crate::config::settings::get_bool("BRAVE_SEARCH_ENABLED", false)),
            daily_limit: brave_daily,
            monthly_limit: Some(brave_monthly),
            per_run_limit: Some(provider::brave_per_run_limit()),
            requests_today: brave_today,
            requests_this_month: brave_month,
            budget_exhausted: brave_today >= brave_daily || brave_month >= brave_monthly,
            configured_price_per_1000_usd: price,
            estimated_cost_this_month_usd: price.map(|p| brave_month as f64 / 1000.0 * p),
        },
    ];
    let history = sqlx::query_as::<_, ProviderMonth>(
        "SELECT provider, month, requests, results, rate_limited, errors, last_success_at
         FROM search_provider_usage_monthly ORDER BY month DESC, provider LIMIT 48",
    )
    .fetch_all(pool)
    .await?;
    let registry = sqlx::query_as::<_, RegistryCount>(
        "SELECT kind, status, COUNT(*) AS count FROM discovery_targets GROUP BY kind, status ORDER BY kind, status",
    )
    .fetch_all(pool)
    .await?;
    let failing_targets = sqlx::query_as::<_, FailingTarget>(
        "SELECT kind, source, identifier, status, consecutive_failures, last_attempt_at, last_error
         FROM discovery_targets WHERE status IN ('failing', 'blocked') OR consecutive_failures > 0
         ORDER BY last_attempt_at DESC NULLS LAST LIMIT 25",
    )
    .fetch_all(pool)
    .await?;
    Ok(AdminView { providers, history, registry, failing_targets })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(runs: i64, ok: i64, failed: i64) -> SourceMetrics {
        SourceMetrics {
            source: "x".into(), runs, ok_runs: ok, failed_runs: failed, zero_result_runs: 0, last_success_at: None, last_failure_at: None,
            fetched: None, valid: None, rejected: None, inserted: None, updated: None, unchanged: None, duplicates: None,
            avg_duration_ms: None, measured_runs: 0, missing_description: None, last_error: None,
            extraction_success_rate: None, duplicate_rate: None, regions: BTreeMap::new(), health: "",
        }
    }

    #[test]
    fn health_levels() {
        assert_eq!(health(&src(0, 0, 0)), "idle");
        assert_eq!(health(&src(3, 3, 0)), "healthy");
        assert_eq!(health(&src(3, 0, 3)), "failing");
        let mut s = src(3, 2, 1);
        s.last_success_at = Some(Utc::now());
        s.last_failure_at = Some(Utc::now() - chrono::Duration::hours(1));
        assert_eq!(health(&s), "degraded");
    }

    #[test]
    fn ranges_are_validated() {
        assert!(range(&MetricsQuery::default()).is_ok());
        let bad = MetricsQuery { scope: Some("mars".into()), ..Default::default() };
        assert!(range(&bad).is_err());
        let wide = MetricsQuery { from: NaiveDate::from_ymd_opt(2020, 1, 1), to: NaiveDate::from_ymd_opt(2026, 1, 1), ..Default::default() };
        assert!(range(&wide).is_err());
        let inj = MetricsQuery { source: Some("x' OR 1=1".into()), ..Default::default() };
        assert!(range(&inj).is_err());
    }
}
