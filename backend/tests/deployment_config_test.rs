//! Deployment profile, AI execution switch and System diagnostics
//! (docs/deployment/CLOUD_LIGHTWEIGHT.md).
//!
//! The AI switch is read from the process environment, so this binary has
//! exactly ONE test function: tests in a binary share the environment and
//! run in parallel. Diagnostics tests live in system_diagnostics_test.rs.
//!
//! Database-backed parts are skipped when `DATABASE_URL` is not set.

mod common;

use axum::http::StatusCode;
use common::{app, db, json, remove, request, send, user};
use job_search_os_backend::{
    ai,
    config::deployment::{self, AI_DISABLED_MESSAGE},
    jobs::ollama::{self, OllamaConfig, OllamaError},
};
use serde_json::json;

const SWITCH_VARS: &[&str] = &["DEPLOYMENT_PROFILE", "AI_EXECUTION_ENABLED", "OLLAMA_MODEL", "OLLAMA_BASE_URL", "INTELLIGENCE_MODE", "EMBEDDING_EXECUTION", "EMBEDDING_MODEL", "EMBEDDING_DIMENSIONS"];

/// Restores the variables this test changes, even when an assertion fails.
struct EnvGuard(Vec<(&'static str, Option<String>)>);

impl EnvGuard {
    fn capture() -> Self {
        EnvGuard(SWITCH_VARS.iter().map(|k| (*k, std::env::var(k).ok())).collect())
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (k, v) in &self.0 {
            // SAFETY: only this test function in this binary changes the
            // environment (see the module comment).
            unsafe {
                match v {
                    Some(v) => std::env::set_var(k, v),
                    None => std::env::remove_var(k),
                }
            }
        }
    }
}

fn set(key: &str, value: Option<&str>) {
    // SAFETY: see EnvGuard.
    unsafe {
        match value {
            Some(v) => std::env::set_var(key, v),
            None => std::env::remove_var(key),
        }
    }
}

#[tokio::test]
async fn ai_execution_switch_and_cloud_profile() {
    dotenvy::dotenv().ok();
    let _guard = EnvGuard::capture();

    // --- 9. Local development compatibility: nothing set = previous behaviour.
    set("DEPLOYMENT_PROFILE", None);
    set("AI_EXECUTION_ENABLED", None);
    set("OLLAMA_MODEL", Some("test-model"));
    assert!(deployment::ai_execution_enabled(), "AI execution defaults to enabled without a profile");
    assert!(ollama::config().is_some(), "OLLAMA_MODEL alone still enables direct Ollama as before");
    set("DEPLOYMENT_PROFILE", Some("local_development"));
    assert!(ollama::config().is_some(), "the local development profile keeps local AI");

    // --- Intelligence modes: rules_only never configures a model; hybrid
    // keeps it available for justified calls.
    set("INTELLIGENCE_MODE", Some("rules_only"));
    assert!(ollama::config().is_none(), "rules_only never invokes AI");
    set("INTELLIGENCE_MODE", Some("hybrid"));
    assert!(ollama::config().is_some());
    set("INTELLIGENCE_MODE", None);

    // --- Embeddings are independent of conversational AI.
    set("AI_EXECUTION_ENABLED", Some("false"));
    set("EMBEDDING_EXECUTION", Some("local"));
    set("EMBEDDING_MODEL", Some("nomic-embed-text"));
    set("EMBEDDING_DIMENSIONS", Some("768"));
    assert!(job_search_os_backend::vectors::embedding_config().is_some(), "local embedding works with AI execution off");
    set("EMBEDDING_EXECUTION", None);
    assert!(job_search_os_backend::vectors::embedding_config().is_none(), "embeddings are off by default");
    set("AI_EXECUTION_ENABLED", None);

    // --- 2. AI disabled: no configuration, no availability, no calls.
    set("DEPLOYMENT_PROFILE", None);
    set("AI_EXECUTION_ENABLED", Some("false"));
    assert!(ollama::config().is_none(), "the hard switch overrides OLLAMA_MODEL");
    assert!(!ai::ai_available().await);
    assert!(!ai::gateway::online_configured(), "online providers are not configured while AI execution is off");

    // --- 4. Unavailable provider handling: a direct call with a hand-made
    // configuration is refused before any target is contacted. The
    // address is a closed port: reaching it would give a different error.
    let cfg = OllamaConfig::new("http://127.0.0.1:9", "test-model");
    let err = ollama::chat_json(&cfg, "system", "user", &json!({"type": "object"})).await.unwrap_err();
    assert_eq!(err, OllamaError::Unavailable(AI_DISABLED_MESSAGE.into()));
    match ai::dispatch(json!({"model": "test-model"})).await {
        Err(ai::DispatchError::Unavailable(m)) => assert_eq!(m, AI_DISABLED_MESSAGE),
        other => panic!("worker dispatch must be refused, got {other:?}"),
    }

    // --- 3. Cloud profile without Ollama: the profile alone disables AI, and
    // the status probe does not try to reach OLLAMA_BASE_URL.
    set("AI_EXECUTION_ENABLED", None);
    set("DEPLOYMENT_PROFILE", Some("cloud_lightweight"));
    set("OLLAMA_BASE_URL", Some("http://127.0.0.1:9"));
    assert!(!deployment::ai_execution_enabled());
    assert!(ollama::config().is_none(), "cloud_lightweight never initialises Ollama, even with OLLAMA_MODEL set");
    let started = std::time::Instant::now();
    let status = ollama::status(None).await;
    assert!(started.elapsed() < std::time::Duration::from_millis(500), "no connection attempt");
    assert!(!status.reachable);
    assert_eq!(status.error.as_deref(), Some(AI_DISABLED_MESSAGE));
    // An explicit variable wins over the profile default.
    set("AI_EXECUTION_ENABLED", Some("true"));
    assert!(deployment::ai_execution_enabled());
    set("AI_EXECUTION_ENABLED", None);

    // --- HTTP behaviour (database needed).
    let Some(pool) = db().await else {
        eprintln!("DATABASE_URL not set: HTTP part skipped");
        return;
    };
    let router = app(&pool);
    let member = user(&pool, "user").await;

    // Readiness does not depend on AI (1. backend independent of AI).
    let ready = send(&router, request(None, "GET", "/api/v1/ready", None, false)).await;
    assert_eq!(ready.status(), StatusCode::OK);
    let ready = json(ready).await;
    assert_eq!(ready["database"], "connected");
    assert_eq!(ready["ai_execution_enabled"], false);

    // /ai/status answers without contacting Ollama.
    let status = json(send(&router, request(Some(&member), "GET", "/api/v1/ai/status", None, false)).await).await;
    assert_eq!(status["reachable"], false);
    assert_eq!(status["error"], AI_DISABLED_MESSAGE);

    // /system reports the switch and the profile to every signed-in user.
    let info = json(send(&router, request(Some(&member), "GET", "/api/v1/system", None, false)).await).await;
    assert_eq!(info["ai_execution_enabled"], false);
    assert_eq!(info["ai_available"], false);
    assert_eq!(info["deployment_profile"]["id"], "cloud_lightweight");
    assert_eq!(info["deployment_profile"]["label"], "Cloud Lightweight");

    // AI-only operations fail with an understandable message (400, not 500).
    let missing = uuid::Uuid::new_v4();
    let draft = send(
        &router,
        request(Some(&member), "POST", &format!("/api/v1/library/contributions/{missing}/variants/draft"), Some(json!({"angle": "Backend"})), true),
    )
    .await;
    assert_eq!(draft.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json(draft).await["message"], AI_DISABLED_MESSAGE);

    remove(&pool, member.id).await;
}
