//! Search profile CRUD, scheduling fields, per-profile run history and the
//! routes. Needs `DATABASE_URL` (same as `health_test.rs`); skipped when it
//! is not set. Creates profiles named `zz-test-*` and removes them.
//! No job source is contacted (runs are created, not executed).

mod common;

use axum::http::StatusCode;
use common::db;
use job_search_os_backend::jobs::{
    profiles::{self, ProfileError, ProfileInput, ProfileSkill},
    search,
};
use serde_json::{Value, json};
use uuid::Uuid;

fn input(name: &str) -> ProfileInput {
    ProfileInput {
        name: name.into(),
        job_titles: vec!["Backend Engineer".into()],
        include_keywords: vec!["rust".into()],
        skills: vec![ProfileSkill { name: "Kubernetes".into(), category: None, classification: "learning".into() }],
        locations: vec!["India".into()],
        ..Default::default()
    }
}

#[tokio::test]
async fn profile_crud_duplicate_and_schedule() {
    let Some(pool) = db().await else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let owner = common::user(&pool, "user").await;
    let other = common::user(&pool, "user").await;
    let u = owner.id;
    let suffix = Uuid::new_v4().simple().to_string();
    let name = format!("zz-test-{suffix}");

    let created = profiles::create(&pool, u, input(&name)).await.ok().unwrap();
    assert!(created.enabled);
    assert!(!created.schedule_enabled);
    assert!(created.next_run_at.is_none());
    assert_eq!(created.skills[0].classification, "learning");

    // Names are unique (case-insensitive).
    let err = profiles::create(&pool, u, input(&name.to_uppercase())).await.err().unwrap();
    assert!(matches!(err, ProfileError::Conflict(_)));
    // …per user: another user may use the same name, and cannot see this one.
    let theirs = profiles::create(&pool, other.id, input(&name)).await.ok().unwrap();
    assert!(matches!(profiles::get(&pool, other.id, created.id).await, Err(ProfileError::NotFound)));
    assert!(profiles::list(&pool, other.id).await.ok().unwrap().iter().all(|p| p.id != created.id));
    assert!(matches!(profiles::delete(&pool, other.id, created.id).await, Err(ProfileError::NotFound)));

    // Turning the schedule on sets the next run; turning it off clears it.
    let mut scheduled = created.to_input();
    scheduled.schedule_enabled = true;
    scheduled.schedule_interval_hours = 12;
    let updated = profiles::update(&pool, u, created.id, scheduled.clone()).await.ok().unwrap();
    let next = updated.next_run_at.expect("next run scheduled");
    // Unchanged schedule keeps the same next run.
    let again = profiles::update(&pool, u, created.id, scheduled).await.ok().unwrap();
    assert_eq!(again.next_run_at, Some(next));

    let copy = profiles::duplicate(&pool, u, created.id).await.ok().unwrap();
    assert_eq!(copy.name, format!("{name} (copy)"));
    assert!(!copy.schedule_enabled, "copies are not scheduled");
    assert_eq!(copy.job_titles, created.job_titles);

    // A run row is tagged with the profile; history can be filtered by it.
    let (run_id, prefs, criteria) = profiles::start_run(&pool, u, created.id, "manual").await.ok().unwrap();
    assert_eq!(criteria.profile_id, created.id);
    assert_eq!(prefs.keywords, vec!["Backend Engineer", "rust"]);
    sqlx::query("UPDATE job_search_runs SET status = 'completed', completed_at = NOW() WHERE id = $1")
        .bind(run_id)
        .execute(&pool)
        .await
        .unwrap();
    let runs = search::list_run_views_for(&pool, u, 10, Some(created.id)).await.unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].profile_name.as_deref(), Some(name.as_str()));
    let reloaded = profiles::get(&pool, u, created.id).await.ok().unwrap();
    assert_eq!(reloaded.last_run_id, Some(run_id));
    assert_eq!(reloaded.last_run_status.as_deref(), Some("completed"));

    // Deleting keeps the run history (profile id cleared, name kept).
    profiles::delete(&pool, u, created.id).await.ok().unwrap();
    assert!(search::run_view(&pool, run_id, Some(other.id)).await.unwrap().is_none(), "runs are private");
    let kept = search::run_view(&pool, run_id, Some(u)).await.unwrap().unwrap();
    assert_eq!(kept.profile_id, None);
    assert_eq!(kept.profile_name.as_deref(), Some(name.as_str()));
    let _ = (copy, theirs);
    common::remove(&pool, owner.id).await;
    common::remove(&pool, other.id).await;
}

#[tokio::test]
async fn profile_routes_validate_and_preserve_existing_search_api() {
    let Some(pool) = db().await else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let app = common::app(&pool);
    let me = common::user(&pool, "user").await;
    let call = |method: &str, uri: String, body: Option<Value>| common::request(Some(&me), method, &uri, body, true);

    // Validation error → 400 with the standard error body.
    let response = common::send(&app, call("POST", "/api/v1/jobs/search/profiles".into(), Some(json!({ "name": "zz-test-empty" }))))
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    let name = format!("zz-test-{}", Uuid::new_v4().simple());
    let response = common::send(&app, call(
            "POST",
            "/api/v1/jobs/search/profiles".into(),
            Some(json!({ "name": name, "job_titles": ["Data Engineer"], "employment_types": ["full_time"] })),
        ))
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    let created: Value = serde_json::from_slice(&bytes).unwrap();
    let id = created["id"].as_str().unwrap().to_string();

    for uri in [
        "/api/v1/jobs/search/profiles".to_string(),
        "/api/v1/jobs/search/profiles/career-defaults".to_string(),
        format!("/api/v1/jobs/search/profiles/{id}"),
        format!("/api/v1/jobs/search/runs?profile_id={id}"),
        format!("/api/v1/jobs?search_profile_id={id}"),
        // Existing endpoints keep working.
        "/api/v1/jobs/search/preferences".to_string(),
        "/api/v1/jobs/search/runs?limit=5".to_string(),
    ] {
        let response = common::send(&app, call("GET", uri.clone(), None)).await;
        assert_eq!(response.status(), StatusCode::OK, "{uri}");
    }

    let response = common::send(&app, call("DELETE", format!("/api/v1/jobs/search/profiles/{id}"), None))
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = common::send(&app, call("GET", format!("/api/v1/jobs/search/profiles/{id}"), None)).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    common::remove(&pool, me.id).await;
}
