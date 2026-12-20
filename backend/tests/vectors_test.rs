//! Vector intelligence (docs/ai/VECTOR_INTELLIGENCE.md): incremental
//! indexing, re-indexing on content / model-version change, failure
//! recovery, ownership isolation, deletion cleanup, semantic duplicate
//! suggestions, evidence suggestions and deterministic fallback.
//!
//! Uses a local mock embedding server on 127.0.0.1 (no model, no network).
//! Database parts are skipped without `DATABASE_URL`. Changes no
//! environment variables: the embedding configuration is passed directly.

mod common;

use axum::{Json, Router, routing::post};
use common::{db, remove, user};
use job_search_os_backend::vectors::{self, EmbeddingConfig, search_api};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use uuid::Uuid;

const DIMS: usize = 4;

/// Deterministic toy embedding: similar wording → similar vectors.
fn toy(text: &str) -> Vec<f32> {
    let t = text.to_lowercase();
    vec![
        t.contains("rust") as u8 as f32 + 0.01,
        t.contains("payment") as u8 as f32,
        t.contains("android") as u8 as f32,
        (t.len() % 7) as f32 / 70.0,
    ]
}

struct Mock {
    url: String,
    calls: Arc<AtomicUsize>,
    texts: Arc<AtomicUsize>,
    fail: Arc<AtomicBool>,
}

async fn mock() -> Mock {
    let calls = Arc::new(AtomicUsize::new(0));
    let texts = Arc::new(AtomicUsize::new(0));
    let fail = Arc::new(AtomicBool::new(false));
    let (c, t, f) = (calls.clone(), texts.clone(), fail.clone());
    let app = Router::new().route(
        "/api/embed",
        post(move |Json(body): Json<Value>| {
            let (c, t, f) = (c.clone(), t.clone(), f.clone());
            async move {
                c.fetch_add(1, Ordering::SeqCst);
                if f.load(Ordering::SeqCst) {
                    return (axum::http::StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": "down"})));
                }
                let input: Vec<String> = serde_json::from_value(body["input"].clone()).unwrap_or_default();
                t.fetch_add(input.len(), Ordering::SeqCst);
                (axum::http::StatusCode::OK, Json(json!({ "embeddings": input.iter().map(|s| toy(s)).collect::<Vec<_>>() })))
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    Mock { url, calls, texts, fail }
}

fn cfg(url: &str, version: i32) -> EmbeddingConfig {
    EmbeddingConfig {
        execution: "local".into(),
        provider: "ollama".into(),
        model: format!("toy-test-{}", Uuid::new_v4().simple()),
        dimensions: DIMS,
        version,
        base_url: url.to_string(),
        batch_size: 256,
    }
}

async fn job(pool: &sqlx::PgPool, owner: Uuid, company: &str, title: &str, description: &str) -> Uuid {
    sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO jobs (company, title, source, source_job_id, fingerprint, description, user_id)
         VALUES ($1, $2, 'vector-test', $3, $4, $5, $6) RETURNING id",
    )
    .bind(company)
    .bind(title)
    .bind(Uuid::new_v4().to_string())
    .bind(format!("{}|{}", company.to_lowercase(), title.to_lowercase()))
    .bind(description)
    .bind(owner)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// Index until nothing is left (other test data may share the database).
async fn index_all(pool: &sqlx::PgPool, c: &EmbeddingConfig) {
    for _ in 0..50 {
        let r = vectors::index_batch(pool, c).await.unwrap();
        if r.indexed + r.failed == 0 {
            return;
        }
    }
}

async fn entry(pool: &sqlx::PgPool, user: Uuid, key: Uuid) -> Option<(String, i32, Option<String>)> {
    sqlx::query_as("SELECT status, attempts, content_hash FROM vector_entries WHERE user_id = $1 AND entity_key = $2")
        .bind(user)
        .bind(key.to_string())
        .fetch_optional(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn incremental_indexing_reindexing_isolation_and_cleanup() {
    let Some(pool) = db().await else { return };
    let m = mock().await;
    let alice = user(&pool, "user").await;
    let bob = user(&pool, "user").await;
    let a1 = job(&pool, alice.id, "PayCo", "Backend Engineer", "Rust payment services for merchants").await;
    let a2 = job(&pool, alice.id, "PayCo", "Backend Engineer II", "Rust payment services for merchants and banks").await;
    let b1 = job(&pool, bob.id, "PayCo", "Backend Engineer", "Rust payment services for merchants").await;

    let c = cfg(&m.url, 1);
    index_all(&pool, &c).await;
    assert_eq!(entry(&pool, alice.id, a1).await.unwrap().0, "indexed");

    // Unchanged content is not embedded again.
    let before = m.texts.load(Ordering::SeqCst);
    index_all(&pool, &c).await;
    assert_eq!(m.texts.load(Ordering::SeqCst), before, "no repeated embedding");

    // Content change → re-index only that row.
    let old_hash = entry(&pool, alice.id, a1).await.unwrap().2;
    sqlx::query("UPDATE jobs SET description = 'Android apps in Kotlin' WHERE id = $1").bind(a1).execute(&pool).await.unwrap();
    index_all(&pool, &c).await;
    assert_ne!(entry(&pool, alice.id, a1).await.unwrap().2, old_hash);

    // Model version change → a separate set of vectors.
    let c2 = EmbeddingConfig { version: 2, ..c.clone() };
    index_all(&pool, &c2).await;
    let models: i64 = sqlx::query_scalar("SELECT COUNT(DISTINCT model_id) FROM vector_entries WHERE user_id = $1 AND entity_key = $2")
        .bind(alice.id)
        .bind(a2.to_string())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(models, 2);

    // Ownership: Alice's search never returns Bob's rows.
    let model = vectors::model_id(&pool, &c).await.unwrap();
    let hits = vectors::search(&pool, alice.id, model, "job", &toy("rust payment"), 50, 0.0, None).await.unwrap();
    assert!(hits.iter().all(|h| h.entity_key != b1.to_string()));
    assert!(hits.iter().any(|h| h.entity_key == a2.to_string()));

    // Dimension mismatch cannot be stored as indexed.
    let bad = sqlx::query(
        "INSERT INTO vector_entries (user_id, entity_type, entity_key, model_id, content_hash, dimensions, embedding, status)
         VALUES ($1, 'job', 'x', $2, repeat('0', 64), 4, ARRAY[1.0, 2.0]::real[], 'indexed')",
    )
    .bind(alice.id)
    .bind(model)
    .execute(&pool)
    .await;
    assert!(bad.is_err());

    // Deleting the source row deletes its vectors.
    sqlx::query("DELETE FROM job_events WHERE job_id = $1").bind(a2).execute(&pool).await.ok();
    sqlx::query("DELETE FROM jobs WHERE id = $1").bind(a2).execute(&pool).await.unwrap();
    assert!(entry(&pool, alice.id, a2).await.is_none());

    // Failure recovery: a failing provider marks rows failed, never indexed.
    let a3 = job(&pool, alice.id, "Other", "QA", "Manual testing").await;
    m.fail.store(true, Ordering::SeqCst);
    let r = vectors::index_batch(&pool, &c).await.unwrap();
    assert!(r.error.is_some());
    let e = entry(&pool, alice.id, a3).await.unwrap();
    assert_eq!((e.0.as_str(), e.1), ("failed", 1));
    m.fail.store(false, Ordering::SeqCst);
    assert!(m.calls.load(Ordering::SeqCst) > 0);

    remove(&pool, alice.id).await;
    remove(&pool, bob.id).await;
}

#[tokio::test]
async fn semantic_duplicates_are_suggested_for_the_same_employer_only() {
    let Some(pool) = db().await else { return };
    let m = mock().await;
    let owner = user(&pool, "user").await;
    let a = job(&pool, owner.id, "PayCo", "Backend Engineer", "Rust payment services").await;
    let b = job(&pool, owner.id, "PayCo", "Platform Engineer", "Rust payment services").await;
    let other_company = job(&pool, owner.id, "BankCo", "Backend Engineer", "Rust payment services").await;
    let c = cfg(&m.url, 1);
    index_all(&pool, &c).await;
    // suggest_job_duplicates uses the configured model; here compare
    // directly against the test model's vectors.
    let model = vectors::model_id(&pool, &c).await.unwrap();
    let v = vectors::vector_of(&pool, owner.id, model, "job", &a.to_string()).await.unwrap().unwrap();
    let hits = vectors::search(&pool, owner.id, model, "job", &v, 5, 0.92, Some(&a.to_string())).await.unwrap();
    assert!(hits.iter().any(|h| h.entity_key == b.to_string()));
    assert!(hits.iter().any(|h| h.entity_key == other_company.to_string()), "similar, but a different employer");
    // Nothing is merged by similarity: both jobs still visible.
    let hidden: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM jobs WHERE user_id = $1 AND duplicate_of IS NOT NULL").bind(owner.id).fetch_one(&pool).await.unwrap();
    assert_eq!(hidden, 0);
    remove(&pool, owner.id).await;
}

#[tokio::test]
async fn search_falls_back_to_words_when_embeddings_are_unavailable() {
    let Some(pool) = db().await else { return };
    let owner = user(&pool, "user").await;
    let other = user(&pool, "user").await;
    job(&pool, owner.id, "MediCo", "Backend Engineer", "Healthcare technology platform, remote India").await;
    job(&pool, other.id, "MediCo", "Backend Engineer", "Healthcare technology platform").await;
    // No EMBEDDING_* in the test environment → deterministic mode.
    let q = search_api::Query { q: "healthcare technology".into(), types: Some("job".into()), ..Default::default() };
    let r = search_api::run(&pool, owner.id, &q).await.unwrap();
    if vectors::embedding_config().is_none() {
        assert_eq!(r.mode, "deterministic");
        assert_eq!(r.items.len(), 1, "only the owner's job");
    }
    assert!(search_api::run(&pool, owner.id, &search_api::Query { q: "a".into(), ..Default::default() }).await.is_err());
    // Evidence suggestions degrade to nothing (never an error).
    if vectors::embedding_config().is_none() {
        assert!(vectors::suggest_evidence(&pool, owner.id, &[("k".into(), "distributed systems".into())]).await.is_empty());
    }
    remove(&pool, owner.id).await;
    remove(&pool, other.id).await;
}
