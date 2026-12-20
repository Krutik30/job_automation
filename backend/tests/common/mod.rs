//! Shared helpers for database-backed integration tests (Milestone 5.1).
//! Tests that use them are skipped when `DATABASE_URL` is not set.
//! Every test user is `zz-test-…@example.test` and is removed afterwards
//! together with everything it owns.

#![allow(dead_code)]

use axum::{
    Router,
    body::Body,
    http::{Request, Response},
};
use job_search_os_backend::{auth, config::AppConfig, create_router, state::AppState};
use serde_json::Value;
use tower::ServiceExt;
use uuid::Uuid;

pub const PASSWORD: &str = "correct horse battery staple 42";

pub async fn db() -> Option<sqlx::PgPool> {
    dotenvy::dotenv().ok();
    let url = std::env::var("DATABASE_URL").ok()?;
    let pool = sqlx::PgPool::connect(&url).await.expect("Database connection failed");
    job_search_os_backend::infrastructure::database::run_migrations(&pool).await.expect("migrations");
    Some(pool)
}

pub fn app(pool: &sqlx::PgPool) -> Router {
    let config = AppConfig { app_name: "test".into(), host: "127.0.0.1".into(), port: 3000, environment: "test".into() };
    create_router(AppState::new(config, pool.clone()))
}

/// A signed-in test user: id, `Cookie` header value and CSRF token.
pub struct TestUser {
    pub id: Uuid,
    pub email: String,
    pub cookie: String,
    pub csrf: String,
}

pub async fn user(pool: &sqlx::PgPool, role: &str) -> TestUser {
    let email = format!("zz-test-{}@example.test", Uuid::new_v4().simple());
    let created = auth::create_user(pool, &email, None, PASSWORD, role, false).await.ok().expect("create test user");
    let session = auth::create_session(pool, created.id, Some("integration-test")).await.ok().expect("session");
    TestUser { id: created.id, email, cookie: format!("{}={}", auth::COOKIE, session.token), csrf: session.csrf }
}

/// Request as `who` (None = anonymous). State-changing methods carry the
/// CSRF header unless `csrf` is false.
pub fn request(who: Option<&TestUser>, method: &str, uri: &str, body: Option<Value>, csrf: bool) -> Request<Body> {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(u) = who {
        builder = builder.header("cookie", &u.cookie);
        if csrf && method != "GET" {
            builder = builder.header("x-csrf-token", &u.csrf);
        }
    }
    if body.is_some() {
        builder = builder.header("content-type", "application/json");
    }
    builder.body(body.map_or_else(Body::empty, |b| Body::from(b.to_string()))).unwrap()
}

pub async fn send(app: &Router, req: Request<Body>) -> Response<Body> {
    app.clone().oneshot(req).await.unwrap()
}

pub async fn json(response: Response<Body>) -> Value {
    let bytes = axum::body::to_bytes(response.into_body(), 10 * 1024 * 1024).await.unwrap();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

/// Remove a test user and everything it owns (children first).
pub async fn remove(pool: &sqlx::PgPool, user: Uuid) {
    for sql in [
        "DELETE FROM applications WHERE user_id = $1",
        // Test cleanup only: the Resume Store keeps artifacts (RESTRICT).
        "DELETE FROM resume_artifacts WHERE user_id = $1",
        "DELETE FROM resume_versions WHERE user_id = $1",
        "DELETE FROM resume_imports WHERE user_id = $1",
        "UPDATE job_search_profiles SET last_run_id = NULL WHERE user_id = $1",
        "DELETE FROM job_search_runs WHERE user_id = $1",
        "DELETE FROM job_search_profiles WHERE user_id = $1",
        "DELETE FROM job_source_links WHERE user_id = $1",
        "DELETE FROM jobs WHERE user_id = $1",
        "DELETE FROM job_search_preferences WHERE user_id = $1",
        "DELETE FROM user_profiles WHERE user_id = $1",
        "DELETE FROM users WHERE id = $1",
    ] {
        sqlx::query(sql).bind(user).execute(pool).await.unwrap_or_else(|e| panic!("{sql}: {e}"));
    }
}
