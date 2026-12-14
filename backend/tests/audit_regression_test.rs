//! Regression tests for the project audit (docs/engineering/PROJECT_AUDIT_REPORT.md).
//! Needs `DATABASE_URL`; skipped when it is not set. No external network
//! access: every URL used here is refused before any connection is made.
//!
//! Written with the audit fixes; not executed as part of the audit.

mod common;

use axum::http::StatusCode;
use common::{json, remove, request, send, user};
use job_search_os_backend::auth;
use serde_json::json;
use uuid::Uuid;

/// A-01: URL extraction never reaches loopback, private or metadata addresses.
#[tokio::test]
async fn extract_refuses_internal_addresses() {
    let Some(pool) = common::db().await else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let app = common::app(&pool);
    let u = user(&pool, "user").await;
    for url in [
        "http://127.0.0.1:11434/api/tags",
        "http://169.254.169.254/opc/v2/instance/",
        "http://[::1]/",
        "http://localhost/",
        "http://10.0.0.2/",
        "http://2130706433/",
        "file:///etc/passwd",
        "https://user:secret@example.com/job",
    ] {
        let response = send(&app, request(Some(&u), "POST", "/api/v1/jobs/extract", Some(json!({ "url": url })), true)).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{url}");
    }
    remove(&pool, u.id).await;
}

/// A-05: a temporary password restricts the session to account endpoints.
#[tokio::test]
async fn temporary_password_must_be_changed_first() {
    let Some(pool) = common::db().await else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let app = common::app(&pool);
    let email = format!("zz-test-{}@example.test", Uuid::new_v4().simple());
    let created = auth::create_user(&pool, &email, None, common::PASSWORD, "user", true).await.ok().expect("user");
    let session = auth::create_session(&pool, created.id, None).await.ok().expect("session");
    let u = common::TestUser { id: created.id, email, cookie: format!("{}={}", auth::COOKIE, session.token), csrf: session.csrf };

    let response = send(&app, request(Some(&u), "GET", "/api/v1/jobs", None, false)).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(json(response).await["error"], "PASSWORD_CHANGE_REQUIRED");
    // Account endpoints stay usable.
    assert_eq!(send(&app, request(Some(&u), "GET", "/api/v1/auth/me", None, false)).await.status(), StatusCode::OK);
    let body = json!({ "current_password": common::PASSWORD, "new_password": "a brand new passphrase 2026" });
    assert_eq!(send(&app, request(Some(&u), "POST", "/api/v1/auth/password", Some(body), true)).await.status(), StatusCode::NO_CONTENT);
    // Then everything works.
    assert_eq!(send(&app, request(Some(&u), "GET", "/api/v1/jobs", None, false)).await.status(), StatusCode::OK);

    remove(&pool, u.id).await;
}

/// A-12: API responses carry nosniff and are not cacheable.
#[tokio::test]
async fn api_responses_have_security_headers() {
    let Some(pool) = common::db().await else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let app = common::app(&pool);
    let u = user(&pool, "user").await;
    let response = send(&app, request(Some(&u), "GET", "/api/v1/jobs", None, false)).await;
    assert_eq!(response.headers().get("x-content-type-options").unwrap(), "nosniff");
    assert_eq!(response.headers().get("cache-control").unwrap(), "no-store");
    remove(&pool, u.id).await;
}

/// A-03: an application package never offers a non-http link, even for rows
/// stored before the fix.
#[tokio::test]
async fn unsafe_apply_links_are_never_returned() {
    let Some(pool) = common::db().await else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let app = common::app(&pool);
    let u = user(&pool, "user").await;
    let job = sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO jobs (company, title, source, source_job_id, fingerprint, apply_url, user_id, analysis_status)
         VALUES ('XSS Co', 'Engineer', 'audit-test', $1, 'xss co|engineer', 'javascript:alert(1)', $2, 'completed') RETURNING id",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(u.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    let app_id = sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO applications (job_id, job_title, job_company, origin, user_id) VALUES ($1, 'Engineer', 'XSS Co', 'prepare', $2) RETURNING id",
    )
    .bind(job)
    .bind(u.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    let pkg = json(send(&app, request(Some(&u), "GET", &format!("/api/v1/applications/{app_id}"), None, false)).await).await;
    assert!(pkg["apply_url"].is_null(), "javascript: link must not be offered");
    let response = send(&app, request(Some(&u), "POST", &format!("/api/v1/applications/{app_id}/open"), None, true)).await;
    assert_ne!(response.status(), StatusCode::OK);
    remove(&pool, u.id).await;
}

/// A-31: users can delete their own uploaded resumes, never someone else's.
#[tokio::test]
async fn resume_imports_can_be_deleted_by_their_owner_only() {
    let Some(pool) = common::db().await else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let app = common::app(&pool);
    let a = user(&pool, "user").await;
    let b = user(&pool, "user").await;
    let text = "Experienced engineer with Rust, PostgreSQL and distributed systems background. ".repeat(2);
    let created = json(send(&app, request(Some(&a), "POST", "/api/v1/resume/imports", Some(json!({ "text": text })), true)).await).await;
    let id = created["id"].as_str().unwrap().to_string();
    let uri = format!("/api/v1/resume/imports/{id}");
    assert_eq!(send(&app, request(Some(&b), "DELETE", &uri, None, true)).await.status(), StatusCode::NOT_FOUND);
    assert_eq!(send(&app, request(Some(&a), "DELETE", &uri, None, true)).await.status(), StatusCode::NO_CONTENT);
    assert_eq!(send(&app, request(Some(&a), "GET", &uri, None, false)).await.status(), StatusCode::NOT_FOUND);
    remove(&pool, a.id).await;
    remove(&pool, b.id).await;
}
