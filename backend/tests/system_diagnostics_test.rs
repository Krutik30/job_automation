//! System diagnostics: administrators only, measured vs configured values,
//! no secrets (docs/deployment/CLOUD_LIGHTWEIGHT.md). Skipped without
//! `DATABASE_URL`. Changes no environment variables.

mod common;

use axum::http::StatusCode;
use common::{app, db, json, remove, request, send, user};
use serde_json::json;

#[tokio::test]
async fn diagnostics_are_admin_only_and_contain_no_secrets() {
    let Some(pool) = db().await else { return };
    let router = app(&pool);
    let admin = user(&pool, "admin").await;
    let member = user(&pool, "user").await;

    // 5. Visibility and permissions.
    let anonymous = send(&router, request(None, "GET", "/api/v1/system/diagnostics", None, false)).await;
    assert_eq!(anonymous.status(), StatusCode::UNAUTHORIZED);
    let forbidden = send(&router, request(Some(&member), "GET", "/api/v1/system/diagnostics", None, false)).await;
    assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);
    let ok = send(&router, request(Some(&admin), "GET", "/api/v1/system/diagnostics", None, false)).await;
    assert_eq!(ok.status(), StatusCode::OK);
    let body = json(ok).await;

    // Live checks are labelled as measurements; configuration is not.
    assert_eq!(body["database"]["connected"]["value"], true);
    assert_eq!(body["database"]["connected"]["source"], "measured");
    assert_eq!(body["ai"]["available_now"]["source"], "measured");
    assert!(body["ai"]["execution_enabled"].is_boolean(), "configured values are plain");
    for key in ["process_rss_bytes", "host_total_bytes", "host_available_bytes"] {
        let v = &body["memory"][key];
        assert!(v.is_null() || v["source"] == "measured", "memory is either measured or absent: {key}");
    }

    // 6. Secrecy: no connection string, database host or credential.
    let text = body.to_string();
    let url = std::env::var("DATABASE_URL").unwrap_or_default();
    assert!(!text.contains("postgres://") && !text.contains("postgresql://"));
    if let Some(host) = url.split('@').nth(1).and_then(|r| r.split(['/', ':', '?']).next()).filter(|h| h.len() > 3) {
        assert!(!text.contains(host), "database host must not be returned");
    }
    if let Some(password) = url.split("://").nth(1).and_then(|r| r.split('@').next()).and_then(|c| c.split(':').nth(1)).filter(|p| !p.is_empty()) {
        assert!(!text.contains(password), "database password must not be returned");
    }
    for name in ["GEMINI_API_KEY", "OPENAI_API_KEY", "ANTHROPIC_API_KEY", "AI_CREDENTIALS_KEY", "SETUP_TOKEN"] {
        if let Ok(v) = std::env::var(name).map(|v| v.trim().to_string()) {
            if v.len() >= 8 {
                assert!(!text.contains(&v), "{name} must never be returned");
            }
        }
    }

    // The ordinary /system view has no diagnostics.
    let info = json(send(&router, request(Some(&member), "GET", "/api/v1/system", None, false)).await).await;
    assert!(info.get("memory").is_none() && info.get("scheduler").is_none());

    // New settings are visible to admins as read-only, non-secret entries.
    let config = json(send(&router, request(Some(&admin), "GET", "/api/v1/config", None, false)).await).await;
    let text = config.to_string();
    for key in ["DEPLOYMENT_PROFILE", "AI_EXECUTION_ENABLED", "DATABASE_MAX_CONNECTIONS", "DISCOVERY_MAX_CONCURRENT_SOURCES"] {
        assert!(text.contains(key), "{key} listed in configuration");
    }
    // ...and cannot be changed from the browser.
    let put = send(
        &router,
        request(Some(&admin), "PUT", "/api/v1/config/AI_EXECUTION_ENABLED", Some(json!({"value": "true"})), true),
    )
    .await;
    assert!(put.status().is_client_error(), "AI_EXECUTION_ENABLED is environment-only");

    remove(&pool, admin.id).await;
    remove(&pool, member.id).await;
}
