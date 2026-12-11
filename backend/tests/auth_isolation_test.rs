//! Milestone 5.1: authentication, CSRF, roles and per-user data isolation,
//! exercised through the real router. Needs `DATABASE_URL`; skipped when it
//! is not set. Creates `zz-test-…@example.test` users and removes them.
//!
//! Written for the milestone; not executed as part of it.

mod common;

use axum::http::StatusCode;
use common::{json, remove, request, send, user};
use serde_json::json;
use uuid::Uuid;

/// A job owned by `owner`, inserted directly.
async fn job_for(pool: &sqlx::PgPool, owner: Uuid, tag: &str) -> Uuid {
    sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO jobs (company, title, source, source_job_id, fingerprint, description, user_id)
         VALUES ('Isolation Co', $1, 'isolation-test', $2, $3, 'A test description long enough to be meaningful for analysis.', $4)
         RETURNING id",
    )
    .bind(format!("Role {tag}"))
    .bind(format!("{tag}-{}", Uuid::new_v4()))
    .bind(format!("isolation co|role {tag}"))
    .bind(owner)
    .fetch_one(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn requests_without_a_session_are_rejected() {
    let Some(pool) = common::db().await else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let app = common::app(&pool);
    for uri in ["/api/v1/jobs", "/api/v1/profile", "/api/v1/resume/versions", "/api/v1/applications", "/api/v1/auth/me"] {
        let response = send(&app, request(None, "GET", uri, None, false)).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{uri}");
    }
    // Public endpoints stay public.
    assert_eq!(send(&app, request(None, "GET", "/api/v1/health", None, false)).await.status(), StatusCode::OK);
    assert_eq!(send(&app, request(None, "GET", "/api/v1/auth/setup-status", None, false)).await.status(), StatusCode::OK);
    // A forged cookie is not a session.
    let mut forged = request(None, "GET", "/api/v1/jobs", None, false);
    forged.headers_mut().insert("cookie", "jsos_session=0000".parse().unwrap());
    assert_eq!(send(&app, forged).await.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn login_sets_an_httponly_cookie_and_wrong_passwords_get_a_generic_error() {
    let Some(pool) = common::db().await else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let app = common::app(&pool);
    let u = user(&pool, "user").await;

    let response = send(&app, request(None, "POST", "/api/v1/auth/login", Some(json!({ "email": u.email, "password": "wrong password here" })), false)).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let wrong = json(response).await;
    let response = send(&app, request(None, "POST", "/api/v1/auth/login", Some(json!({ "email": "nobody-zz@example.test", "password": "wrong password here" })), false)).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(json(response).await, wrong, "unknown email and wrong password look the same");

    let response = send(&app, request(None, "POST", "/api/v1/auth/login", Some(json!({ "email": u.email.to_uppercase(), "password": common::PASSWORD })), false)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let cookie = response.headers().get("set-cookie").unwrap().to_str().unwrap().to_string();
    assert!(cookie.starts_with("jsos_session="));
    assert!(cookie.contains("HttpOnly"));
    assert!(cookie.contains("SameSite="));
    let body = json(response).await;
    assert!(body["csrf_token"].as_str().is_some_and(|t| t.len() >= 32));
    assert!(body["user"].get("password_hash").is_none(), "hash never returned");

    remove(&pool, u.id).await;
}

#[tokio::test]
async fn state_changing_requests_need_the_csrf_token() {
    let Some(pool) = common::db().await else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let app = common::app(&pool);
    let u = user(&pool, "user").await;
    let body = json!({ "company": "CSRF Co", "title": "Engineer", "job_url": format!("https://example.test/{}", Uuid::new_v4()) });

    let response = send(&app, request(Some(&u), "POST", "/api/v1/jobs", Some(body.clone()), false)).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let mut wrong = request(Some(&u), "POST", "/api/v1/jobs", Some(body.clone()), false);
    wrong.headers_mut().insert("x-csrf-token", "not-the-token".parse().unwrap());
    assert_eq!(send(&app, wrong).await.status(), StatusCode::FORBIDDEN);

    let response = send(&app, request(Some(&u), "POST", "/api/v1/jobs", Some(body), true)).await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let created = json(response).await;
    // New rows are owned by the caller.
    let owner = sqlx::query_scalar::<_, Option<Uuid>>("SELECT user_id FROM jobs WHERE id = $1::uuid")
        .bind(created["id"].as_str().unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(owner, Some(u.id));

    remove(&pool, u.id).await;
}

#[tokio::test]
async fn users_cannot_read_or_change_each_others_data() {
    let Some(pool) = common::db().await else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let app = common::app(&pool);
    let a = user(&pool, "user").await;
    let b = user(&pool, "user").await;
    let a_job = job_for(&pool, a.id, "a").await;

    // B's job list does not contain A's job.
    let list = json(send(&app, request(Some(&b), "GET", "/api/v1/jobs?limit=500", None, false)).await).await;
    assert!(list.as_array().unwrap().iter().all(|j| j["id"] != a_job.to_string()));
    // A sees it.
    let list = json(send(&app, request(Some(&a), "GET", "/api/v1/jobs?limit=500", None, false)).await).await;
    assert!(list.as_array().unwrap().iter().any(|j| j["id"] == a_job.to_string()));

    // Direct object access by id answers 404 for B (no IDOR, no existence leak).
    for (method, uri, body) in [
        ("GET", format!("/api/v1/jobs/{a_job}"), None),
        ("GET", format!("/api/v1/jobs/{a_job}/workspace"), None),
        ("GET", format!("/api/v1/jobs/{a_job}/events"), None),
        ("GET", format!("/api/v1/jobs/{a_job}/analysis/status"), None),
        ("POST", format!("/api/v1/jobs/{a_job}/analyze"), None),
        ("PATCH", format!("/api/v1/jobs/{a_job}"), Some(json!({ "status": "rejected" }))),
        ("PUT", format!("/api/v1/jobs/{a_job}/lifecycle"), Some(json!({ "state": "expired" }))),
        ("DELETE", format!("/api/v1/jobs/{a_job}"), None),
        ("POST", "/api/v1/applications".to_string(), Some(json!({ "job_id": a_job }))),
        ("POST", "/api/v1/resume/versions".to_string(), Some(json!({ "job_id": a_job }))),
        ("POST", "/api/v1/resume/jd-analysis".to_string(), Some(json!({ "job_id": a_job }))),
    ] {
        let response = send(&app, request(Some(&b), method, &uri, body, true)).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{method} {uri}");
    }
    // A's job is untouched.
    let status = sqlx::query_scalar::<_, String>("SELECT status FROM jobs WHERE id = $1").bind(a_job).fetch_one(&pool).await.unwrap();
    assert_ne!(status, "rejected");

    // Career profiles are per user: A creates one, B still has none.
    let response = send(&app, request(Some(&a), "POST", "/api/v1/profile", Some(json!({ "full_name": "Isolation A", "email": a.email })), true)).await;
    assert!(response.status().is_success(), "create profile: {}", response.status());
    let response = send(&app, request(Some(&b), "GET", "/api/v1/profile", None, false)).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(json(response).await.is_null(), "B has no profile of its own and never sees A's");

    // Search profiles: same name allowed for different users; B cannot see A's.
    let name = format!("zz-test-{}", Uuid::new_v4().simple());
    let profile = json!({ "name": name, "job_titles": ["Data Engineer"] });
    let response = send(&app, request(Some(&a), "POST", "/api/v1/jobs/search/profiles", Some(profile.clone()), true)).await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let a_profile = json(response).await["id"].as_str().unwrap().to_string();
    let response = send(&app, request(Some(&b), "POST", "/api/v1/jobs/search/profiles", Some(profile), true)).await;
    assert_eq!(response.status(), StatusCode::CREATED, "names are unique per user only");
    let response = send(&app, request(Some(&b), "GET", &format!("/api/v1/jobs/search/profiles/{a_profile}"), None, false)).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = send(&app, request(Some(&b), "POST", &format!("/api/v1/jobs/search/profiles/{a_profile}/run"), None, true)).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // Resume imports are per user.
    let text = "Experienced engineer with Rust, PostgreSQL and distributed systems background. ".repeat(2);
    let response = send(&app, request(Some(&a), "POST", "/api/v1/resume/imports", Some(json!({ "text": text })), true)).await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let import_id = json(response).await["id"].as_str().unwrap().to_string();
    let response = send(&app, request(Some(&b), "GET", &format!("/api/v1/resume/imports/{import_id}"), None, false)).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let list = json(send(&app, request(Some(&b), "GET", "/api/v1/resume/imports", None, false)).await).await;
    assert!(list.as_array().unwrap().iter().all(|i| i["id"] != import_id.as_str()));

    remove(&pool, a.id).await;
    remove(&pool, b.id).await;
}

#[tokio::test]
async fn admins_manage_accounts_but_cannot_read_other_users_data() {
    let Some(pool) = common::db().await else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let app = common::app(&pool);
    let admin = user(&pool, "admin").await;
    let u = user(&pool, "user").await;
    let job = job_for(&pool, u.id, "private").await;

    // Admin sees accounts (never hashes)…
    let users = json(send(&app, request(Some(&admin), "GET", "/api/v1/admin/users", None, false)).await).await;
    let row = users.as_array().unwrap().iter().find(|x| x["id"] == u.id.to_string()).expect("listed");
    assert!(row.get("password_hash").is_none());
    // …but not the user's jobs.
    let response = send(&app, request(Some(&admin), "GET", &format!("/api/v1/jobs/{job}"), None, false)).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let list = json(send(&app, request(Some(&admin), "GET", "/api/v1/jobs?limit=500", None, false)).await).await;
    assert!(list.as_array().unwrap().iter().all(|j| j["id"] != job.to_string()));

    // A regular user cannot reach admin or configuration endpoints.
    for (method, uri) in [
        ("GET", "/api/v1/admin/users"),
        ("GET", "/api/v1/config"),
        ("GET", "/api/v1/ai/overview"),
        ("POST", "/api/v1/ai/workers"),
        ("GET", "/api/v1/discovery/cycles"),
    ] {
        let response = send(&app, request(Some(&u), method, uri, Some(json!({})), true)).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{method} {uri}");
    }
    // …while the AI status chip stays available to everyone.
    assert_eq!(send(&app, request(Some(&u), "GET", "/api/v1/ai/status", None, false)).await.status(), StatusCode::OK);

    // Admin config: infrastructure keys are read-only, secrets are masked.
    let config = json(send(&app, request(Some(&admin), "GET", "/api/v1/config", None, false)).await).await;
    let db_url = config["settings"].as_array().unwrap().iter().find(|s| s["key"] == "DATABASE_URL").unwrap();
    assert!(db_url["value"].is_null() || db_url["value"] == "configured");
    let response = send(&app, request(Some(&admin), "PUT", "/api/v1/config/DATABASE_URL", Some(json!({ "value": "postgres://x" })), true)).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let response = send(&app, request(Some(&admin), "PUT", "/api/v1/config/OLLAMA_MAX_ANALYSES_PER_RUN", Some(json!({ "value": "not a number" })), true)).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST, "validated on the backend");

    // Disabling a user ends their sessions; their data stays.
    let response = send(&app, request(Some(&admin), "PUT", &format!("/api/v1/admin/users/{}", u.id), Some(json!({ "enabled": false })), true)).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(send(&app, request(Some(&u), "GET", "/api/v1/jobs", None, false)).await.status(), StatusCode::UNAUTHORIZED);
    let kept = sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM jobs WHERE id = $1)").bind(job).fetch_one(&pool).await.unwrap();
    assert!(kept);

    // Reset links are single use.
    let reset = json(send(&app, request(Some(&admin), "POST", &format!("/api/v1/admin/users/{}/reset", u.id), None, true)).await).await;
    let token = reset["token"].as_str().unwrap().to_string();
    let body = json!({ "token": token, "new_password": "another long passphrase 77" });
    assert_eq!(send(&app, request(None, "POST", "/api/v1/auth/reset", Some(body.clone()), false)).await.status(), StatusCode::NO_CONTENT);
    assert_eq!(send(&app, request(None, "POST", "/api/v1/auth/reset", Some(body), false)).await.status(), StatusCode::BAD_REQUEST);

    remove(&pool, u.id).await;
    remove(&pool, admin.id).await;
}

#[tokio::test]
async fn logout_and_logout_all_revoke_sessions() {
    let Some(pool) = common::db().await else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let app = common::app(&pool);
    let u = user(&pool, "user").await;
    let second = job_search_os_backend::auth::create_session(&pool, u.id, None).await.ok().unwrap();
    let other = common::TestUser {
        id: u.id,
        email: u.email.clone(),
        cookie: format!("jsos_session={}", second.token),
        csrf: second.csrf,
    };

    let sessions = json(send(&app, request(Some(&u), "GET", "/api/v1/auth/sessions", None, false)).await).await;
    assert_eq!(sessions.as_array().unwrap().len(), 2);
    assert_eq!(sessions.as_array().unwrap().iter().filter(|s| s["current"] == true).count(), 1);

    assert_eq!(send(&app, request(Some(&u), "POST", "/api/v1/auth/logout", None, true)).await.status(), StatusCode::NO_CONTENT);
    assert_eq!(send(&app, request(Some(&u), "GET", "/api/v1/auth/me", None, false)).await.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(send(&app, request(Some(&other), "GET", "/api/v1/auth/me", None, false)).await.status(), StatusCode::OK);

    assert_eq!(send(&app, request(Some(&other), "POST", "/api/v1/auth/logout-all", None, true)).await.status(), StatusCode::OK);
    assert_eq!(send(&app, request(Some(&other), "GET", "/api/v1/auth/me", None, false)).await.status(), StatusCode::UNAUTHORIZED);

    remove(&pool, u.id).await;
}

/// The one-time setup assigns every unowned row to the new admin. It only
/// works while no user exists, so it needs a dedicated EMPTY database:
/// `JSOS_SETUP_TEST_DATABASE_URL=postgres://…/jsos_setup_test cargo test -- --ignored setup_`
#[tokio::test]
#[ignore = "needs an empty dedicated database (JSOS_SETUP_TEST_DATABASE_URL)"]
async fn setup_creates_the_admin_and_assigns_existing_data() {
    let Ok(url) = std::env::var("JSOS_SETUP_TEST_DATABASE_URL") else {
        eprintln!("JSOS_SETUP_TEST_DATABASE_URL not set; skipping");
        return;
    };
    let pool = sqlx::PgPool::connect(&url).await.expect("setup test database");
    job_search_os_backend::infrastructure::database::run_migrations(&pool).await.expect("migrations");
    let users = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM users").fetch_one(&pool).await.unwrap();
    assert_eq!(users, 0, "this test needs a database without users");

    let legacy = sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO jobs (company, title, source, source_job_id, fingerprint) VALUES ('Legacy', 'Old job', 'manual', $1, 'legacy|old') RETURNING id",
    )
    .bind(Uuid::new_v4().to_string())
    .fetch_one(&pool)
    .await
    .unwrap();

    // SAFETY: single-threaded section of this test; the variable is read by auth::setup.
    unsafe { std::env::set_var("SETUP_TOKEN", "a-setup-token-that-is-long-enough-0123456789") };
    let wrong = job_search_os_backend::auth::setup(&pool, "wrong-token-wrong-token-wrong-token", "admin@example.test", None, common::PASSWORD).await;
    assert!(wrong.is_err());
    let admin = job_search_os_backend::auth::setup(&pool, "a-setup-token-that-is-long-enough-0123456789", "admin@example.test", None, common::PASSWORD)
        .await
        .ok()
        .expect("setup");
    assert_eq!(admin.role, "admin");
    let owner = sqlx::query_scalar::<_, Option<Uuid>>("SELECT user_id FROM jobs WHERE id = $1").bind(legacy).fetch_one(&pool).await.unwrap();
    assert_eq!(owner, Some(admin.id), "legacy rows belong to the first admin");
    // Setup works only once.
    let again = job_search_os_backend::auth::setup(&pool, "a-setup-token-that-is-long-enough-0123456789", "second@example.test", None, common::PASSWORD).await;
    assert!(again.is_err());
}
