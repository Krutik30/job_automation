//! Search profile CRUD, scheduling fields, per-profile run history and the
//! routes. Needs `DATABASE_URL` (same as `health_test.rs`); skipped when it
//! is not set. Creates profiles named `zz-test-*` and removes them.
//! No job source is contacted (runs are created, not executed).

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use job_search_os_backend::{
    config::AppConfig,
    create_router,
    jobs::{
        profiles::{self, ProfileError, ProfileInput, ProfileSkill},
        search,
    },
    state::AppState,
};
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

async fn db() -> Option<sqlx::PgPool> {
    dotenvy::dotenv().ok();
    let url = std::env::var("DATABASE_URL").ok()?;
    let pool = sqlx::PgPool::connect(&url).await.expect("Database connection failed");
    job_search_os_backend::infrastructure::database::run_migrations(&pool).await.expect("migrations");
    Some(pool)
}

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

async fn cleanup(pool: &sqlx::PgPool, ids: &[Uuid]) {
    for id in ids {
        sqlx::query("DELETE FROM job_search_runs WHERE profile_id = $1").bind(id).execute(pool).await.unwrap();
        sqlx::query("DELETE FROM job_search_profiles WHERE id = $1").bind(id).execute(pool).await.unwrap();
    }
}

#[tokio::test]
async fn profile_crud_duplicate_and_schedule() {
    let Some(pool) = db().await else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let suffix = Uuid::new_v4().simple().to_string();
    let name = format!("zz-test-{suffix}");

    let created = profiles::create(&pool, input(&name)).await.unwrap();
    assert!(created.enabled);
    assert!(!created.schedule_enabled);
    assert!(created.next_run_at.is_none());
    assert_eq!(created.skills[0].classification, "learning");

    // Names are unique (case-insensitive).
    let err = profiles::create(&pool, input(&name.to_uppercase())).await.unwrap_err();
    assert!(matches!(err, ProfileError::Conflict(_)));

    // Turning the schedule on sets the next run; turning it off clears it.
    let mut scheduled = created.to_input();
    scheduled.schedule_enabled = true;
    scheduled.schedule_interval_hours = 12;
    let updated = profiles::update(&pool, created.id, scheduled.clone()).await.unwrap();
    let next = updated.next_run_at.expect("next run scheduled");
    // Unchanged schedule keeps the same next run.
    let again = profiles::update(&pool, created.id, scheduled).await.unwrap();
    assert_eq!(again.next_run_at, Some(next));

    let copy = profiles::duplicate(&pool, created.id).await.unwrap();
    assert_eq!(copy.name, format!("{name} (copy)"));
    assert!(!copy.schedule_enabled, "copies are not scheduled");
    assert_eq!(copy.job_titles, created.job_titles);

    // A run row is tagged with the profile; history can be filtered by it.
    let (run_id, prefs, criteria) = profiles::start_run(&pool, created.id, "manual").await.unwrap();
    assert_eq!(criteria.profile_id, created.id);
    assert_eq!(prefs.keywords, vec!["Backend Engineer", "rust"]);
    sqlx::query("UPDATE job_search_runs SET status = 'completed', completed_at = NOW() WHERE id = $1")
        .bind(run_id)
        .execute(&pool)
        .await
        .unwrap();
    let runs = search::list_run_views_for(&pool, 10, Some(created.id)).await.unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].profile_name.as_deref(), Some(name.as_str()));
    let reloaded = profiles::get(&pool, created.id).await.unwrap();
    assert_eq!(reloaded.last_run_id, Some(run_id));
    assert_eq!(reloaded.last_run_status.as_deref(), Some("completed"));

    // Deleting keeps the run history (profile id cleared, name kept).
    profiles::delete(&pool, created.id).await.unwrap();
    let kept = search::run_view(&pool, run_id).await.unwrap().unwrap();
    assert_eq!(kept.profile_id, None);
    assert_eq!(kept.profile_name.as_deref(), Some(name.as_str()));
    sqlx::query("DELETE FROM job_search_runs WHERE id = $1").bind(run_id).execute(&pool).await.unwrap();

    cleanup(&pool, &[created.id, copy.id]).await;
}

#[tokio::test]
async fn profile_routes_validate_and_preserve_existing_search_api() {
    let Some(pool) = db().await else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let config = AppConfig { app_name: "test".into(), host: "127.0.0.1".into(), port: 3000, environment: "test".into() };
    let app = create_router(AppState::new(config, pool.clone()));
    let call = |method: &str, uri: String, body: Option<Value>| {
        let mut builder = Request::builder().method(method).uri(uri);
        if body.is_some() {
            builder = builder.header("content-type", "application/json");
        }
        builder.body(body.map_or_else(Body::empty, |b| Body::from(b.to_string()))).unwrap()
    };

    // Validation error → 400 with the standard error body.
    let response = app
        .clone()
        .oneshot(call("POST", "/api/v1/jobs/search/profiles".into(), Some(json!({ "name": "zz-test-empty" }))))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    let name = format!("zz-test-{}", Uuid::new_v4().simple());
    let response = app
        .clone()
        .oneshot(call(
            "POST",
            "/api/v1/jobs/search/profiles".into(),
            Some(json!({ "name": name, "job_titles": ["Data Engineer"], "employment_types": ["full_time"] })),
        ))
        .await
        .unwrap();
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
        let response = app.clone().oneshot(call("GET", uri.clone(), None)).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{uri}");
    }

    let response = app
        .clone()
        .oneshot(call("DELETE", format!("/api/v1/jobs/search/profiles/{id}"), None))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = app
        .oneshot(call("GET", format!("/api/v1/jobs/search/profiles/{id}"), None))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}
