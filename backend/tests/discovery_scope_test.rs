//! India / Global discovery, provenance, duplicate candidates and
//! Discovery Intelligence (docs/discovery/*). Pure tests run everywhere;
//! database tests are skipped without `DATABASE_URL`. No AI and no network:
//! discovery and deduplication work with AI switched off.

mod common;

use axum::http::StatusCode;
use common::{app, db, json, remove, request, send, user};
use job_search_os_backend::jobs::{
    self, dedup,
    region::{self, Region},
    scope,
    search::{self, Upsert},
    sources::{ParseOutcome, SourcePosting, remotive},
    synonyms,
    web::provider,
};
use serde_json::{Value, json};
use uuid::Uuid;

fn posting(id: i64, url: &str, title: &str, location: &str, description: &str) -> SourcePosting {
    match remotive::parse_job(&json!({
        "id": id, "url": url, "title": title, "company_name": "Scope Co",
        "candidate_required_location": location,
        "publication_date": chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S").to_string(),
        "tags": ["rust"], "description": description
    })) {
        ParseOutcome::Accepted(p) => *p,
        _ => panic!("fixture posting must be valid"),
    }
}

// --- pure ------------------------------------------------------------------

#[test]
fn source_specific_regional_classification() {
    // Remotive puts eligibility in its location field.
    assert_eq!(region::classify(Some("USA Only"), "remote", None).region, Region::Country);
    assert_eq!(region::classify(Some("India"), "remote", None).region, Region::RemoteIndia);
    assert_eq!(region::classify(Some("Worldwide"), "remote", None).region, Region::GlobalRemote);
    // Adzuna India passes the country code as a hint.
    assert_eq!(region::classify(Some("Karnataka"), "unknown", Some("in")).region, Region::India);
    // A missing location is never India.
    assert_eq!(region::classify(None, "unknown", None).region, Region::Unknown);
}

#[test]
fn scope_filtering_and_existing_runs() {
    assert!(scope::region_allowed("india", Region::HybridIndia, Some(true)));
    // Remote India eligibility: worldwide remote is open to India, a
    // country-limited remote job is not, unknown is kept (not guessed).
    assert!(scope::region_allowed("india", Region::GlobalRemote, Some(true)));
    assert!(!scope::region_allowed("india", Region::Country, Some(false)));
    assert!(scope::region_allowed("india", Region::GlobalRemote, None));
    assert!(!scope::region_allowed("global", Region::India, Some(true)));
    assert!(scope::region_allowed("india", Region::Unknown, None));
    assert_eq!(region::classify(Some("Remote - Worldwide"), "remote", None).india_eligible, Some(true));
    assert_eq!(region::classify(None, "unknown", None).india_eligible, None);
    // Quick searches and runs from before scopes behave as `all`.
    assert_eq!(scope::of(""), "all");
    assert!(scope::allowed("", "remotive", &[]));
}

#[test]
fn url_normalization_for_exact_identity() {
    assert_eq!(jobs::normalize_url("https://WWW.Example.com/jobs/1/?utm_source=x#apply"), jobs::normalize_url("https://example.com/jobs/1"));
    assert_ne!(jobs::normalize_url("https://example.com/jobs/1"), jobs::normalize_url("https://example.com/jobs/2"));
}

#[test]
fn genuine_separate_vacancies_are_not_candidates() {
    let a = "Build payment services in Rust for merchants. ".repeat(20);
    let b = "Own the Android app and mentor two mobile engineers. ".repeat(20);
    let pa = dedup::Posting { fingerprint: "acme|engineer", url_normalized: None, location: Some("Pune"), description: &a, requisition: None };
    let pb = dedup::Posting { fingerprint: "acme|engineer", url_normalized: None, location: Some("Pune"), description: &b, requisition: None };
    assert_eq!(dedup::classify(&pa, &pb), None);
    assert!(dedup::probable(&pa, &pb).is_none());
}

#[test]
fn title_synonyms_rank_but_never_merge() {
    assert!(synonyms::title_matches("SDE-2", "Software Engineer"));
    assert!(jobs::profiles::title_matches("Server-side Developer", "Backend Engineer"));
    // Fingerprints (dedup identity) are not synonym-normalised.
    let a = dedup::Posting { fingerprint: "acme|sde", url_normalized: None, location: None, description: "", requisition: None };
    let b = dedup::Posting { fingerprint: "acme|software engineer", url_normalized: None, location: None, description: "", requisition: None };
    assert!(dedup::probable(&a, &b).is_none());
}

#[test]
fn brave_is_never_used_unless_enabled() {
    // Without explicit configuration Brave is not a provider, and SearXNG
    // (when configured) always comes first.
    if !provider::brave_enabled() {
        assert!(!provider::configured().contains(&provider::BRAVE));
    }
    assert!(provider::brave_per_run_limit() <= 50);
    assert!(provider::brave_monthly_limit() >= 0);
}

// --- database ------------------------------------------------------------

#[tokio::test]
async fn provenance_duplicates_and_regions_are_recorded() {
    let Some(pool) = db().await else { return };
    let owner = user(&pool, "user").await;
    let long = "We build payment services in Rust and PostgreSQL for merchants across India. ".repeat(10);

    // Insert, then the same posting again → unchanged.
    let p1 = posting(910001, "https://remotive.com/remote-jobs/x/910001", "Backend Engineer", "India", &long);
    let c1 = p1.job.clone().clean().unwrap();
    let first = search::upsert_posting(&pool, owner.id, &p1, &c1, false).await.unwrap();
    let Upsert::Inserted(job1) = first else { panic!("expected insert, got {first:?}") };
    assert!(matches!(search::upsert_posting(&pool, owner.id, &p1, &c1, false).await.unwrap(), Upsert::Unchanged(Some(id)) if id == job1));

    // Provenance on the link.
    let (method, parser, canonical): (Option<String>, Option<i16>, Option<String>) =
        sqlx::query_as("SELECT extraction_method, parser_version, canonical_url FROM job_source_links WHERE job_id = $1")
            .bind(job1)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(method.as_deref(), Some("source_api"));
    assert_eq!(parser, Some(search::PARSER_VERSION));
    assert!(canonical.is_some());

    // Region stored after classification.
    let class = region::classify(c1.location.as_deref(), &c1.work_arrangement, None);
    search::set_region(&pool, job1, &class).await.unwrap();
    let r: Option<String> = sqlx::query_scalar("SELECT region FROM jobs WHERE id = $1").bind(job1).fetch_one(&pool).await.unwrap();
    assert_eq!(r.as_deref(), Some("remote_india"));

    // Same company + title, lightly edited description, new id → separate
    // job with a pending candidate (never merged automatically).
    let edited = format!("{long} Also: on-call rotation, hiring, mentoring, quarterly planning and incident reviews.");
    let p2 = posting(910002, "https://remotive.com/remote-jobs/x/910002", "Backend Engineer", "India", &edited);
    let c2 = p2.job.clone().clean().unwrap();
    let second = search::upsert_posting(&pool, owner.id, &p2, &c2, false).await.unwrap();
    // Remotive → Remotive with a new id: a repost when near-identical,
    // otherwise a separate job with a candidate.
    if let Upsert::Inserted(job2) = second {
        let reposted: Option<Uuid> = sqlx::query_scalar("SELECT repost_of FROM jobs WHERE id = $1").bind(job2).fetch_one(&pool).await.unwrap();
        if reposted.is_none() {
            let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM job_duplicate_candidates WHERE user_id = $1 AND status = 'pending'")
                .bind(owner.id)
                .fetch_one(&pool)
                .await
                .unwrap();
            assert_eq!(n, 1, "a possible duplicate is suggested");
        }
        let jobs: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM jobs WHERE user_id = $1").bind(owner.id).fetch_one(&pool).await.unwrap();
        assert_eq!(jobs, 2, "both listings kept");
    }

    // A genuinely different vacancy with the same title: no candidate added.
    let other = "Own the Android app, mentor mobile engineers and ship weekly releases. ".repeat(10);
    let before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM job_duplicate_candidates WHERE user_id = $1").bind(owner.id).fetch_one(&pool).await.unwrap();
    let p3 = posting(910003, "https://remotive.com/remote-jobs/x/910003", "Backend Engineer", "India", &other);
    let c3 = p3.job.clone().clean().unwrap();
    assert!(matches!(search::upsert_posting(&pool, owner.id, &p3, &c3, false).await.unwrap(), Upsert::Inserted(_)));
    let after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM job_duplicate_candidates WHERE user_id = $1").bind(owner.id).fetch_one(&pool).await.unwrap();
    assert_eq!(before, after);

    remove(&pool, owner.id).await;
}

async fn insert_job(pool: &sqlx::PgPool, owner: Uuid, title: &str, region: Option<&str>) -> Uuid {
    sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO jobs (company, title, source, source_job_id, fingerprint, description, user_id, region, first_seen_at)
         VALUES ('Scope Co', $1, 'scope-test', $2, $3, 'x', $4, $5, NOW()) RETURNING id",
    )
    .bind(title)
    .bind(Uuid::new_v4().to_string())
    .bind(format!("scope co|{}", title.to_lowercase()))
    .bind(owner)
    .bind(region)
    .fetch_one(pool)
    .await
    .unwrap()
}

fn ids(list: &Value) -> Vec<String> {
    list.as_array().unwrap().iter().map(|j| j["id"].as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn scope_lists_profiles_and_duplicate_review() {
    let Some(pool) = db().await else { return };
    let router = app(&pool);
    let owner = user(&pool, "user").await;
    let other = user(&pool, "user").await;
    let india = insert_job(&pool, owner.id, "India Role", Some("india")).await;
    let global = insert_job(&pool, owner.id, "Global Role", Some("global_remote")).await;
    let unknown = insert_job(&pool, owner.id, "Unknown Role", Some("unknown")).await;

    let get = |uri: String| {
        let router = router.clone();
        let req = request(Some(&owner), "GET", &uri, None, false);
        async move { json(send(&router, req).await).await }
    };
    let in_india = ids(&get("/api/v1/jobs?scope=india".into()).await);
    assert!(in_india.contains(&india.to_string()) && !in_india.contains(&global.to_string()) && !in_india.contains(&unknown.to_string()));
    let in_global = ids(&get("/api/v1/jobs?scope=global".into()).await);
    assert!(in_global.contains(&global.to_string()) && !in_global.contains(&unknown.to_string()));
    let all = ids(&get("/api/v1/jobs".into()).await);
    assert!(all.contains(&unknown.to_string()), "unknown locations appear under All jobs");
    let bad = send(&router, request(Some(&owner), "GET", "/api/v1/jobs?scope=mars", None, false)).await;
    assert_eq!(bad.status(), StatusCode::BAD_REQUEST);

    // Existing search-profile API: scope defaults to india, can be changed,
    // and is validated; other fields are unaffected.
    let created = json(send(&router, request(Some(&owner), "POST", "/api/v1/jobs/search/profiles",
        Some(json!({"name": "Scope test", "job_titles": ["Backend Engineer"], "enabled_sources": ["remotive"]})), true)).await).await;
    assert_eq!(created["discovery_scope"], "india");
    assert_eq!(created["enabled_sources"], json!(["remotive"]));
    let id = created["id"].as_str().unwrap().to_string();
    let mut body = created.clone();
    body["discovery_scope"] = json!("global");
    let updated = json(send(&router, request(Some(&owner), "PUT", &format!("/api/v1/jobs/search/profiles/{id}"), Some(body.clone()), true)).await).await;
    assert_eq!(updated["discovery_scope"], "global");
    body["discovery_scope"] = json!("moon");
    let invalid = send(&router, request(Some(&owner), "PUT", &format!("/api/v1/jobs/search/profiles/{id}"), Some(body), true)).await;
    assert_eq!(invalid.status(), StatusCode::BAD_REQUEST);

    // Per-scope source preferences.
    let r = send(&router, request(Some(&owner), "PUT", "/api/v1/discovery/scopes/india", Some(json!({"enabled_sources": ["nope"]})), true)).await;
    assert_eq!(r.status(), StatusCode::BAD_REQUEST);
    let r = send(&router, request(Some(&owner), "PUT", "/api/v1/discovery/scopes/india", Some(json!({"enabled_sources": []})), true)).await;
    assert_eq!(r.status(), StatusCode::BAD_REQUEST);
    let r = json(send(&router, request(Some(&owner), "PUT", "/api/v1/discovery/scopes/india", Some(json!({"enabled_sources": ["career_pages"]})), true)).await).await;
    assert_eq!(r["settings"][0]["enabled_sources"], json!(["career_pages"]));

    // Duplicate review: confirm hides one job (kept, reversible).
    let a = insert_job(&pool, owner.id, "Dup Role", Some("india")).await;
    let b = insert_job(&pool, owner.id, "Dup Role", Some("india")).await;
    search::record_duplicate_candidate(&pool, owner.id, b, a, 0.7, &["same company and title"]).await.unwrap();
    let pending = json(send(&router, request(Some(&owner), "GET", "/api/v1/jobs/duplicates", None, false)).await).await;
    let cid = pending[0]["id"].as_str().unwrap().to_string();
    // Other users cannot see or decide it.
    let foreign = send(&router, request(Some(&other), "POST", &format!("/api/v1/jobs/duplicates/{cid}"), Some(json!({"decision": "dismiss"})), true)).await;
    assert_eq!(foreign.status(), StatusCode::NOT_FOUND);
    let ok = send(&router, request(Some(&owner), "POST", &format!("/api/v1/jobs/duplicates/{cid}"), Some(json!({"decision": "confirm", "keep": a})), true)).await;
    assert_eq!(ok.status(), StatusCode::NO_CONTENT);
    let listed = ids(&get("/api/v1/jobs".into()).await);
    assert!(listed.contains(&a.to_string()) && !listed.contains(&b.to_string()), "confirmed duplicate hidden by default");
    let with = ids(&get("/api/v1/jobs?include_duplicates=true".into()).await);
    assert!(with.contains(&b.to_string()), "kept, not deleted");
    let undo = send(&router, request(Some(&owner), "POST", &format!("/api/v1/jobs/duplicates/{cid}"), Some(json!({"decision": "reopen"})), true)).await;
    assert_eq!(undo.status(), StatusCode::NO_CONTENT);
    assert!(ids(&get("/api/v1/jobs".into()).await).contains(&b.to_string()));

    sqlx::query("DELETE FROM job_search_profiles WHERE user_id = $1").bind(owner.id).execute(&pool).await.ok();
    remove(&pool, owner.id).await;
    remove(&pool, other.id).await;
}

#[tokio::test]
async fn discovery_intelligence_uses_recorded_runs_only() {
    let Some(pool) = db().await else { return };
    let router = app(&pool);
    let owner = user(&pool, "user").await;
    let admin = user(&pool, "admin").await;
    // A run from before metrics (metrics_version NULL) and a measured run.
    for (version, candidates) in [(None::<i16>, None::<i32>), (Some(2), Some(2))] {
        sqlx::query(
            "INSERT INTO job_search_runs (status, \"trigger\", started_at, completed_at, discovered, inserted, unchanged,
                 duplicates, source_results, user_id, scope, metrics_version, duplicate_candidates, region_counts, rejected_reasons, metrics)
             VALUES ('completed', 'manual', NOW() - INTERVAL '1 hour', NOW(), 10, 4, 3, 1,
                     $1, $2, 'india', $3, $4, $5, $6, $7)",
        )
        .bind(json!([{"source": "remotive", "name": "Remotive", "status": "ok", "fetched": 10, "valid": 9, "rejected": 1,
                      "inserted": 4, "updated": 0, "unchanged": 3, "duplicates": 1, "duration_ms": 1200,
                      "missing_description": 2, "regions": {"india": 5}}]))
        .bind(owner.id)
        .bind(version)
        .bind(candidates)
        .bind(version.map(|_| json!({"india": 5})))
        .bind(version.map(|_| json!({"outside_scope": 3})))
        .bind(version.map(|_| json!({"unique_employers": 6, "sources_zero_results": 1, "low_confidence": 0, "retained": 8})))
        .execute(&pool)
        .await
        .unwrap();
    }
    let body = json(send(&router, request(Some(&owner), "GET", "/api/v1/discovery/intelligence?scope=india", None, false)).await).await;
    assert_eq!(body["total_runs"], 2);
    assert_eq!(body["measured_runs"], 1);
    assert_eq!(body["totals"]["discovered"], 20);
    assert_eq!(body["totals"]["duplicate_candidates"], 2, "sum over measured runs only");
    assert_eq!(body["totals"]["rejected_reasons"]["outside_scope"], 3);
    assert_eq!(body["totals"]["v2_runs"], 1);
    assert_eq!(body["totals"]["unique_employers_max"], 6);
    assert_eq!(body["totals"]["sources_zero_results"], 1, "not recorded for the older run, not zero");
    let src = &body["sources"][0];
    assert_eq!(src["source"], "remotive");
    assert_eq!(src["health"], "healthy");
    assert_eq!(src["missing_description"], 2, "only the measured run counts");
    assert!((src["extraction_success_rate"].as_f64().unwrap() - 0.9).abs() < 1e-9);
    // Other scopes see nothing; the user never sees other users' runs.
    let global = json(send(&router, request(Some(&owner), "GET", "/api/v1/discovery/intelligence?scope=global", None, false)).await).await;
    assert_eq!(global["total_runs"], 0);
    let admin_own = json(send(&router, request(Some(&admin), "GET", "/api/v1/discovery/intelligence", None, false)).await).await;
    assert_eq!(admin_own["total_runs"], 0, "administrators see their own runs here, not other users'");
    // Provider usage: administrators only.
    let forbidden = send(&router, request(Some(&owner), "GET", "/api/v1/discovery/intelligence/admin", None, false)).await;
    assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);
    let admin_view = json(send(&router, request(Some(&admin), "GET", "/api/v1/discovery/intelligence/admin", None, false)).await).await;
    let brave = admin_view["providers"].as_array().unwrap().iter().find(|p| p["provider"] == "brave").unwrap().clone();
    if brave["configured_price_per_1000_usd"].is_null() {
        assert!(brave["estimated_cost_this_month_usd"].is_null(), "no invented cost without a configured price");
    }
    assert!(!admin_view.to_string().contains("SEARXNG_URL") && !admin_view.to_string().contains("api_key"));

    remove(&pool, owner.id).await;
    remove(&pool, admin.id).await;
}
