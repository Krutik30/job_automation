//! AI gateway: write-only keys, admin-only configuration, per-user consent,
//! strict routing without silent fallback. Needs `DATABASE_URL`; skipped
//! when it is not set. Makes no network calls and no paid API calls: every
//! online request in these tests is blocked before it is sent.
//! Written with the feature; not executed as part of it.

mod common;

use axum::http::StatusCode;
use common::{json, remove, request, send, user};
use job_search_os_backend::{
    ai::{self, CallContext, gateway},
    jobs::ollama::OllamaConfig,
};
use serde_json::json;

const FAKE_KEY: &str = "test-key-not-real-0123456789abcdefghijkl";

#[tokio::test]
async fn keys_are_write_only_and_admin_only() {
    let Some(pool) = common::db().await else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    // SAFETY: set before any other thread of this test reads it.
    unsafe { std::env::set_var("AI_CREDENTIALS_KEY", "11".repeat(32)) };
    let app = common::app(&pool);
    let admin = user(&pool, "admin").await;
    let member = user(&pool, "user").await;

    assert_eq!(send(&app, request(Some(&member), "GET", "/api/v1/ai/providers", None, false)).await.status(), StatusCode::FORBIDDEN);
    let put = request(Some(&member), "PUT", "/api/v1/ai/providers/gemini/key", Some(json!({ "api_key": FAKE_KEY })), true);
    assert_eq!(send(&app, put).await.status(), StatusCode::FORBIDDEN);

    let put = request(Some(&admin), "PUT", "/api/v1/ai/providers/gemini/key", Some(json!({ "api_key": FAKE_KEY })), true);
    assert_eq!(send(&app, put).await.status(), StatusCode::NO_CONTENT);
    let stored = sqlx::query_scalar::<_, Vec<u8>>("SELECT api_key_ciphertext FROM ai_providers WHERE id = 'gemini'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(!stored.windows(8).any(|w| w == &FAKE_KEY.as_bytes()[..8]), "stored encrypted");

    let response = send(&app, request(Some(&admin), "GET", "/api/v1/ai/providers", None, false)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = json(response).await;
    assert!(!body.to_string().contains(FAKE_KEY), "the key is never returned");
    let gemini = body["providers"].as_array().unwrap().iter().find(|p| p["id"] == "gemini").unwrap().clone();
    assert_eq!(gemini["key_configured"], true);
    assert_eq!(gemini["key_source"], "stored");

    let del = request(Some(&admin), "DELETE", "/api/v1/ai/providers/gemini/key", None, true);
    assert_eq!(send(&app, del).await.status(), StatusCode::NO_CONTENT);
    remove(&pool, admin.id).await;
    remove(&pool, member.id).await;
}

#[tokio::test]
async fn strict_online_routes_without_consent_are_blocked_not_rerouted() {
    let Some(pool) = common::db().await else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let app = common::app(&pool);
    let u = user(&pool, "user").await;

    // Consent is off by default and turning it off clears provider choices.
    let ai_settings = json(send(&app, request(Some(&u), "GET", "/api/v1/account/ai", None, false)).await).await;
    assert_eq!(ai_settings["consent"], false);
    let update = json!({ "consent": false, "allowed_providers": ["anthropic"], "preferred_target": null });
    let saved = json(send(&app, request(Some(&u), "PUT", "/api/v1/account/ai", Some(update), true)).await).await;
    assert_eq!(saved["allowed_providers"], json!([]));

    // Route the default task strictly to Anthropic, then call the gateway as
    // this user. The kill switch is off and there is no consent: blocked,
    // and no Ollama fallback happens (strict).
    ai::init(pool.clone());
    sqlx::query("UPDATE ai_task_routes SET mode = 'anthropic_only' WHERE task = 'default'").execute(&pool).await.unwrap();
    gateway::refresh(&pool).await.unwrap();
    let cfg = OllamaConfig::new("http://127.0.0.1:9", "unused-model");
    let body = json!({ "model": "unused-model", "messages": [{ "role": "user", "content": "x" }], "format": {"type": "object"} });
    let ctx = CallContext { purpose: "general", priority: 5, job_id: None, user_id: Some(u.id) };
    let result = ai::with_context(ctx, gateway::execute(&cfg, body)).await;
    sqlx::query("UPDATE ai_task_routes SET mode = 'ollama_default' WHERE task = 'default'").execute(&pool).await.unwrap();
    gateway::refresh(&pool).await.unwrap();

    assert!(result.is_err(), "strict online route without consent must fail");
    let rows = sqlx::query_as::<_, (String, String)>("SELECT provider, status FROM ai_usage WHERE user_id = $1")
        .bind(u.id)
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(rows, vec![("anthropic".to_string(), "blocked".to_string())], "blocked attempt recorded, nothing else tried");

    sqlx::query("DELETE FROM ai_usage WHERE user_id = $1").bind(u.id).execute(&pool).await.unwrap();
    remove(&pool, u.id).await;
}
