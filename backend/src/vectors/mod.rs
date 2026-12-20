//! Vector intelligence (docs/ai/VECTOR_INTELLIGENCE.md).
//!
//! Embeddings are **derived data** for retrieval only. They never establish
//! that a user has a skill, never merge jobs, and never override exclusions,
//! approved wording or user selections. PostgreSQL rows remain the source of
//! truth; every vector can be rebuilt from them.
//!
//! Independent controls (environment, restart to change):
//! - `EMBEDDING_EXECUTION`  disabled (default) | local | hybrid | online.
//!   Independent of `AI_EXECUTION_ENABLED` and `INTELLIGENCE_MODE`: a
//!   laptop can embed locally while conversational AI is off. `online` and
//!   the online half of `hybrid` are not implemented (no paid embedding API
//!   is ever called); both behave as `local`.
//! - `EMBEDDING_PROVIDER`   ollama (only provider implemented)
//! - `EMBEDDING_MODEL`, `EMBEDDING_DIMENSIONS` (required; responses with
//!   another length are rejected), `EMBEDDING_VERSION` (bump to re-index)
//! - `EMBEDDING_OLLAMA_URL` (default `OLLAMA_BASE_URL`, then localhost)
//! - `EMBEDDING_BATCH_SIZE` (default 16; 0 = no background indexing)
//! - `VECTOR_STORAGE`       postgres (default: REAL[] + exact search in
//!   SQL) | pgvector (same table, distance via pgvector when the extension
//!   is installed) | disabled
//! - `SEMANTIC_SEARCH_ENABLED` (default true)
//! - thresholds per use: `SEMANTIC_EVIDENCE_MIN_SIMILARITY` (0.55),
//!   `SEMANTIC_DUPLICATE_MIN_SIMILARITY` (0.92), `SEMANTIC_SEARCH_MIN_SIMILARITY` (0.30)
//!
//! Nothing here loads every vector into memory: similarity is computed in
//! the database, filtered by owner, model and entity type, with a LIMIT.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{FromRow, PgPool};
use std::{sync::OnceLock, time::Duration};
use uuid::Uuid;

fn setting(key: &str) -> Option<String> {
    crate::config::settings::get(key).map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}
fn number<T: std::str::FromStr>(key: &str, default: T) -> T {
    setting(key).and_then(|v| v.parse::<T>().ok()).unwrap_or(default)
}

// ---------------------------------------------------------------------------
// Configuration
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EmbeddingConfig {
    pub execution: String,
    pub provider: String,
    pub model: String,
    pub dimensions: usize,
    pub version: i32,
    #[serde(skip)]
    pub base_url: String,
    pub batch_size: usize,
}

/// `None` when embedding generation is not available on this server
/// (disabled, provider unsupported, model or dimensions missing).
pub fn embedding_config() -> Option<EmbeddingConfig> {
    embedding_config_from(&|k| setting(k))
}

pub fn embedding_config_from(get: &dyn Fn(&str) -> Option<String>) -> Option<EmbeddingConfig> {
    let execution = get("EMBEDDING_EXECUTION").unwrap_or_else(|| "disabled".into()).to_ascii_lowercase();
    if !["local", "hybrid", "online"].contains(&execution.as_str()) {
        return None;
    }
    let provider = get("EMBEDDING_PROVIDER").unwrap_or_else(|| "ollama".into()).to_ascii_lowercase();
    if provider != "ollama" {
        return None;
    }
    let model = get("EMBEDDING_MODEL")?;
    let dimensions = get("EMBEDDING_DIMENSIONS")?.parse::<usize>().ok().filter(|d| (8..=8192).contains(d))?;
    let base_url = get("EMBEDDING_OLLAMA_URL")
        .or_else(|| get("OLLAMA_BASE_URL"))
        .unwrap_or_else(|| "http://localhost:11434".into())
        .trim_end_matches('/')
        .to_string();
    Some(EmbeddingConfig {
        execution,
        provider,
        model,
        dimensions,
        version: get("EMBEDDING_VERSION").and_then(|v| v.parse().ok()).unwrap_or(1),
        base_url,
        batch_size: get("EMBEDDING_BATCH_SIZE").and_then(|v| v.parse().ok()).unwrap_or(16).min(256),
    })
}

/// postgres | pgvector | disabled
pub fn storage_mode() -> String {
    match setting("VECTOR_STORAGE").map(|v| v.to_ascii_lowercase()).as_deref() {
        Some("disabled") => "disabled".into(),
        Some("pgvector") => "pgvector".into(),
        _ => "postgres".into(),
    }
}

pub fn semantic_search_enabled() -> bool {
    storage_mode() != "disabled" && crate::config::settings::get_bool("SEMANTIC_SEARCH_ENABLED", true)
}

pub fn threshold(key: &str, default: f32) -> f32 {
    number::<f32>(key, default).clamp(0.0, 1.0)
}

// ---------------------------------------------------------------------------
// Embedding (local Ollama). Private data goes only to the configured local
// endpoint; no online embedding provider exists in this build.
// ---------------------------------------------------------------------------

fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(120))
            .connect_timeout(Duration::from_secs(5))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("Failed to build embedding client")
    })
}

/// Normalise to unit length (so similarity = dot product).
pub fn normalize(v: &mut [f32]) {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        for x in v.iter_mut() {
            *x /= norm;
        }
    }
}

/// Validate a provider response: one vector per input, each of the
/// configured dimension and finite.
pub fn validate_embeddings(raw: &Value, inputs: usize, dimensions: usize) -> Result<Vec<Vec<f32>>, String> {
    let list = raw.get("embeddings").and_then(Value::as_array).ok_or("No embeddings in the response")?;
    if list.len() != inputs {
        return Err(format!("Expected {inputs} embeddings, got {}", list.len()));
    }
    list.iter()
        .map(|e| {
            let v: Vec<f32> = e.as_array().ok_or("Embedding is not an array")?.iter().filter_map(Value::as_f64).map(|x| x as f32).collect();
            if v.len() != dimensions {
                return Err(format!("Embedding has {} dimensions; EMBEDDING_DIMENSIONS is {dimensions}", v.len()));
            }
            if v.iter().any(|x| !x.is_finite()) {
                return Err("Embedding contains non-finite values".into());
            }
            let mut v = v;
            normalize(&mut v);
            Ok(v)
        })
        .collect()
}

pub async fn embed(cfg: &EmbeddingConfig, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
    if texts.is_empty() {
        return Ok(Vec::new());
    }
    let response = client()
        .post(format!("{}/api/embed", cfg.base_url))
        .json(&json!({ "model": cfg.model, "input": texts }))
        .send()
        .await
        .map_err(|e| if e.is_timeout() { "Embedding request timed out".to_string() } else { "Embedding service not reachable".to_string() })?;
    if response.status().as_u16() == 404 {
        return Err(format!("Embedding model {} is not available (pull it first)", cfg.model));
    }
    if !response.status().is_success() {
        return Err(format!("Embedding service answered HTTP {}", response.status()));
    }
    let raw: Value = response.json().await.map_err(|_| "Invalid embedding response".to_string())?;
    validate_embeddings(&raw, texts.len(), cfg.dimensions)
}

pub fn content_hash(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

// ---------------------------------------------------------------------------
// Store (PostgreSQL)
// ---------------------------------------------------------------------------

/// The registered model row for the current configuration.
pub async fn model_id(pool: &PgPool, cfg: &EmbeddingConfig) -> Result<Uuid, sqlx::Error> {
    sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO embedding_models (provider, model, dimensions, version) VALUES ($1, $2, $3, $4)
         ON CONFLICT (provider, model, dimensions, version) DO UPDATE SET provider = EXCLUDED.provider
         RETURNING id",
    )
    .bind(&cfg.provider)
    .bind(&cfg.model)
    .bind(cfg.dimensions as i32)
    .bind(cfg.version)
    .fetch_one(pool)
    .await
}

/// The newest registered model with indexed vectors (used when this server
/// cannot embed but may still search existing vectors, e.g. the cloud).
pub async fn active_model(pool: &PgPool) -> Result<Option<(Uuid, i32)>, sqlx::Error> {
    if let Some(cfg) = embedding_config() {
        return Ok(Some((model_id(pool, &cfg).await?, cfg.dimensions as i32)));
    }
    sqlx::query_as::<_, (Uuid, i32)>(
        "SELECT m.id, m.dimensions FROM embedding_models m
         WHERE EXISTS (SELECT 1 FROM vector_entries v WHERE v.model_id = m.id AND v.status = 'indexed')
         ORDER BY m.created_at DESC LIMIT 1",
    )
    .fetch_optional(pool)
    .await
}

pub async fn upsert(
    pool: &PgPool,
    user: Uuid,
    entity_type: &str,
    entity_key: &str,
    model: Uuid,
    hash: &str,
    vector: Result<&[f32], &str>,
) -> Result<(), sqlx::Error> {
    let (embedding, status, error): (Option<Vec<f32>>, &str, Option<&str>) = match vector {
        Ok(v) => (Some(v.to_vec()), "indexed", None),
        Err(e) => (None, "failed", Some(e)),
    };
    let dims = embedding.as_ref().map_or(0, |v| v.len() as i32);
    sqlx::query(
        "INSERT INTO vector_entries (user_id, entity_type, entity_key, model_id, content_hash, dimensions, embedding, status, error, attempts, indexed_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, CASE WHEN $8 = 'failed' THEN 1 ELSE 0 END, CASE WHEN $8 = 'indexed' THEN NOW() END)
         ON CONFLICT (user_id, entity_type, entity_key, model_id) DO UPDATE SET
            content_hash = EXCLUDED.content_hash, dimensions = EXCLUDED.dimensions, embedding = EXCLUDED.embedding,
            status = EXCLUDED.status, error = EXCLUDED.error, updated_at = NOW(),
            attempts = CASE WHEN EXCLUDED.status = 'failed' THEN vector_entries.attempts + 1 ELSE 0 END,
            indexed_at = COALESCE(EXCLUDED.indexed_at, vector_entries.indexed_at)",
    )
    .bind(user)
    .bind(entity_type)
    .bind(entity_key)
    .bind(model)
    .bind(hash)
    .bind(dims)
    .bind(embedding)
    .bind(status)
    .bind(error)
    .execute(pool)
    .await?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Hit {
    pub entity_type: String,
    pub entity_key: String,
    pub similarity: f32,
}

/// Nearest entries of one owner, type and model. Similarity is computed in
/// SQL (dot product of unit vectors); with `VECTOR_STORAGE=pgvector` and the
/// extension installed, pgvector computes it instead.
pub async fn search(
    pool: &PgPool,
    user: Uuid,
    model: Uuid,
    entity_type: &str,
    query: &[f32],
    k: i64,
    min_similarity: f32,
    exclude_key: Option<&str>,
) -> Result<Vec<Hit>, sqlx::Error> {
    let use_pgvector = storage_mode() == "pgvector" && pgvector_installed(pool).await;
    let similarity = if use_pgvector {
        "(-(v.embedding::vector <#> $4::real[]::vector))::real"
    } else {
        "(SELECT SUM(a * b) FROM unnest(v.embedding, $4::real[]) AS t(a, b))::real"
    };
    sqlx::query_as::<_, Hit>(&format!(
        "SELECT * FROM (
            SELECT v.entity_type, v.entity_key, {similarity} AS similarity
            FROM vector_entries v
            WHERE v.user_id = $1 AND v.model_id = $2 AND v.entity_type = $3 AND v.status = 'indexed'
              AND v.dimensions = cardinality($4::real[]) AND ($7::text IS NULL OR v.entity_key <> $7)
         ) s WHERE s.similarity >= $6 ORDER BY s.similarity DESC LIMIT $5"
    ))
    .bind(user)
    .bind(model)
    .bind(entity_type)
    .bind(query)
    .bind(k.clamp(1, 100))
    .bind(min_similarity)
    .bind(exclude_key)
    .fetch_all(pool)
    .await
}

pub async fn pgvector_installed(pool: &PgPool) -> bool {
    sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM pg_extension WHERE extname = 'vector')")
        .fetch_one(pool)
        .await
        .unwrap_or(false)
}

/// Stored vector of one entity (owner-checked).
pub async fn vector_of(pool: &PgPool, user: Uuid, model: Uuid, entity_type: &str, key: &str) -> Result<Option<Vec<f32>>, sqlx::Error> {
    Ok(sqlx::query_scalar::<_, Option<Vec<f32>>>(
        "SELECT embedding FROM vector_entries WHERE user_id = $1 AND model_id = $2 AND entity_type = $3 AND entity_key = $4 AND status = 'indexed'",
    )
    .bind(user)
    .bind(model)
    .bind(entity_type)
    .bind(key)
    .fetch_optional(pool)
    .await?
    .flatten())
}

// ---------------------------------------------------------------------------
// Incremental indexing
// ---------------------------------------------------------------------------

/// Texts to embed per entity type. Hashes are computed in SQL so unchanged
/// rows are skipped without loading them. Jobs embed the title and the
/// first 2000 characters only.
const SOURCES: &[(&str, &str)] = &[
    ("contribution", "SELECT c.id::text AS key, c.user_id, c.text AS body
       FROM career_contributions c WHERE c.archived_at IS NULL"),
    ("project", "SELECT p.id::text AS key, u.user_id, p.name || E'\\n' || COALESCE(p.description, '') AS body
       FROM projects p JOIN user_profiles u ON u.id = p.profile_id WHERE u.user_id IS NOT NULL"),
    ("job", "SELECT j.id::text AS key, j.user_id, j.title || E'\\n' || LEFT(j.description, 2000) AS body
       FROM jobs j WHERE j.user_id IS NOT NULL AND j.duplicate_of IS NULL"),
];

#[derive(Debug, FromRow)]
struct Pending {
    key: String,
    user_id: Uuid,
    body: String,
    hash: String,
}

#[derive(Debug, Default, Serialize)]
pub struct IndexReport {
    pub indexed: usize,
    pub failed: usize,
    pub new_job_keys: Vec<(Uuid, String)>,
    pub error: Option<String>,
}

/// One bounded batch: rows without an entry for this model, with a changed
/// content hash, or failed (≤ 3 attempts, retried after 30 min).
pub async fn index_batch(pool: &PgPool, cfg: &EmbeddingConfig) -> Result<IndexReport, sqlx::Error> {
    let mut report = IndexReport::default();
    if cfg.batch_size == 0 || storage_mode() == "disabled" {
        return Ok(report);
    }
    let model = model_id(pool, cfg).await?;
    for (entity_type, source) in SOURCES {
        let left = cfg.batch_size.saturating_sub(report.indexed + report.failed);
        if left == 0 {
            break;
        }
        let pending = sqlx::query_as::<_, Pending>(&format!(
            "SELECT s.key, s.user_id, s.body, encode(sha256(convert_to(s.body, 'UTF8')), 'hex') AS hash
             FROM ({source}) s
             LEFT JOIN vector_entries v ON v.user_id = s.user_id AND v.entity_type = $1 AND v.entity_key = s.key AND v.model_id = $2
             WHERE length(trim(s.body)) > 0 AND (
                 v.id IS NULL
                 OR v.content_hash <> encode(sha256(convert_to(s.body, 'UTF8')), 'hex')
                 OR (v.status = 'failed' AND v.attempts < 3 AND v.updated_at < NOW() - INTERVAL '30 minutes'))
             LIMIT $3"
        ))
        .bind(*entity_type)
        .bind(model)
        .bind(left as i64)
        .fetch_all(pool)
        .await?;
        if pending.is_empty() {
            continue;
        }
        let texts: Vec<String> = pending.iter().map(|p| p.body.clone()).collect();
        match embed(cfg, &texts).await {
            Ok(vectors) => {
                for (p, v) in pending.iter().zip(vectors.iter()) {
                    upsert(pool, p.user_id, entity_type, &p.key, model, &p.hash, Ok(v.as_slice())).await?;
                    report.indexed += 1;
                    if *entity_type == "job" {
                        report.new_job_keys.push((p.user_id, p.key.clone()));
                    }
                }
            }
            Err(e) => {
                for p in &pending {
                    upsert(pool, p.user_id, entity_type, &p.key, model, &p.hash, Err(e.as_str())).await?;
                    report.failed += 1;
                }
                report.error = Some(e);
                break;
            }
        }
    }
    Ok(report)
}

/// Background indexer (leader only). Never blocks discovery or requests;
/// idle when embeddings are disabled.
pub fn spawn_indexer(pool: PgPool) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(60));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            if !crate::infrastructure::leader::is_leader() {
                continue;
            }
            let Some(cfg) = embedding_config() else { continue };
            match index_batch(&pool, &cfg).await {
                Ok(report) => {
                    if let Some(e) = &report.error {
                        tracing::warn!(error = %e, "Embedding batch failed; will retry later");
                    }
                    for (user, key) in &report.new_job_keys {
                        if let Err(error) = suggest_job_duplicates(&pool, *user, key).await {
                            tracing::warn!(%error, "Semantic duplicate check failed");
                        }
                    }
                }
                Err(error) => tracing::warn!(%error, "Indexing batch failed"),
            }
        }
    });
}

/// Same-employer jobs whose descriptions are semantically very close are
/// recorded as *possible duplicates* for review — never merged. Different
/// employers are never suggested as duplicates.
pub async fn suggest_job_duplicates(pool: &PgPool, user: Uuid, job_key: &str) -> Result<usize, sqlx::Error> {
    let Some((model, _)) = active_model(pool).await? else { return Ok(0) };
    let Some(vector) = vector_of(pool, user, model, "job", job_key).await? else { return Ok(0) };
    let min = threshold("SEMANTIC_DUPLICATE_MIN_SIMILARITY", 0.92);
    let hits = search(pool, user, model, "job", &vector, 5, min, Some(job_key)).await?;
    let Ok(job) = job_key.parse::<Uuid>() else { return Ok(0) };
    let mut recorded = 0;
    for hit in hits {
        let Ok(other) = hit.entity_key.parse::<Uuid>() else { continue };
        let same_employer = sqlx::query_scalar::<_, bool>(
            "SELECT split_part(a.fingerprint, '|', 1) = split_part(b.fingerprint, '|', 1) AND split_part(a.fingerprint, '|', 1) <> ''
             FROM jobs a, jobs b WHERE a.id = $1 AND b.id = $2 AND a.user_id = $3 AND b.user_id = $3",
        )
        .bind(job)
        .bind(other)
        .bind(user)
        .fetch_optional(pool)
        .await?
        .unwrap_or(false);
        if same_employer {
            crate::jobs::search::record_duplicate_candidate(pool, user, job, other, hit.similarity.clamp(0.0, 1.0), &["same employer", "semantically similar description"]).await?;
            recorded += 1;
        }
    }
    Ok(recorded)
}

// ---------------------------------------------------------------------------
// Semantic evidence suggestions for a job's requirements
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvidenceSuggestion {
    pub requirement_key: String,
    /// contribution | project
    pub entity_type: String,
    pub entity_id: String,
    pub similarity: f32,
    /// Always: related wording, not proof of the skill.
    pub note: String,
}

/// For requirements without strong support, find career contributions and
/// projects whose wording is semantically close. Requirement vectors are
/// cached per user by text hash. Returns nothing (never an error) when
/// embeddings or vectors are unavailable.
pub async fn suggest_evidence(pool: &PgPool, user: Uuid, requirements: &[(String, String)]) -> Vec<EvidenceSuggestion> {
    let Some(cfg) = embedding_config() else { return Vec::new() };
    if !semantic_search_enabled() {
        return Vec::new();
    }
    let Ok(model) = model_id(pool, &cfg).await else { return Vec::new() };
    let min = threshold("SEMANTIC_EVIDENCE_MIN_SIMILARITY", 0.55);
    let reqs: Vec<&(String, String)> = requirements.iter().take(12).collect();
    let mut missing: Vec<(usize, String)> = Vec::new();
    let mut vectors: Vec<Option<Vec<f32>>> = Vec::with_capacity(reqs.len());
    for (i, (_, text)) in reqs.iter().enumerate() {
        let hash = content_hash(text);
        let v = vector_of(pool, user, model, "requirement", &hash).await.ok().flatten();
        if v.is_none() {
            missing.push((i, text.clone()));
        }
        vectors.push(v);
    }
    if !missing.is_empty() {
        let texts: Vec<String> = missing.iter().map(|(_, t)| t.clone()).collect();
        if let Ok(embedded) = embed(&cfg, &texts).await {
            for ((i, text), v) in missing.iter().zip(embedded) {
                let hash = content_hash(text);
                let _ = upsert(pool, user, "requirement", &hash, model, &hash, Ok(v.as_slice())).await;
                vectors[*i] = Some(v);
            }
        }
    }
    let mut out = Vec::new();
    for ((key, _), v) in reqs.iter().zip(vectors) {
        let Some(v) = v else { continue };
        for entity_type in ["contribution", "project"] {
            if let Ok(hits) = search(pool, user, model, entity_type, &v, 2, min, None).await {
                out.extend(hits.into_iter().map(|h| EvidenceSuggestion {
                    requirement_key: key.clone(),
                    entity_type: entity_type.into(),
                    entity_id: h.entity_key,
                    similarity: h.similarity,
                    note: "Related wording found by meaning. Not proof: include it only if it really shows this requirement.".into(),
                }));
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Status (System configuration)
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct VectorStatus {
    /// semantic | deterministic | waiting_for_indexing | missing_model |
    /// storage_unavailable | embeddings_disabled
    pub state: &'static str,
    pub explanation: String,
    pub storage: String,
    pub pgvector_installed: bool,
    pub embedding_execution: String,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub dimensions: Option<usize>,
    pub indexed: i64,
    pub pending_or_failed: i64,
    pub failed: i64,
    pub last_indexed_at: Option<DateTime<Utc>>,
    pub semantic_search_available: bool,
}

pub async fn status(pool: &PgPool, user: Option<Uuid>) -> VectorStatus {
    let storage = storage_mode();
    let cfg = embedding_config();
    let pgvector = pgvector_installed(pool).await;
    let model = active_model(pool).await.ok().flatten();
    let counts = match model {
        Some((m, _)) => sqlx::query_as::<_, (i64, i64, i64, Option<DateTime<Utc>>)>(
            "SELECT COUNT(*) FILTER (WHERE status = 'indexed'), COUNT(*) FILTER (WHERE status <> 'indexed'),
                    COUNT(*) FILTER (WHERE status = 'failed'), MAX(indexed_at)
             FROM vector_entries WHERE model_id = $1 AND ($2::uuid IS NULL OR user_id = $2)",
        )
        .bind(m)
        .bind(user)
        .fetch_one(pool)
        .await
        .unwrap_or((0, 0, 0, None)),
        None => (0, 0, 0, None),
    };
    let execution = setting("EMBEDDING_EXECUTION").unwrap_or_else(|| "disabled".into());
    let (state, explanation) = if storage == "disabled" {
        ("storage_unavailable", "Vector storage is disabled (VECTOR_STORAGE=disabled); deterministic search is used.".to_string())
    } else if storage == "pgvector" && !pgvector {
        ("storage_unavailable", "VECTOR_STORAGE=pgvector but the extension is not installed; exact PostgreSQL search would be used once it is set to postgres.".to_string())
    } else if cfg.is_none() && counts.0 == 0 {
        if execution.eq_ignore_ascii_case("disabled") {
            ("embeddings_disabled", "Embedding generation is disabled on this server; deterministic search is used.".to_string())
        } else {
            ("missing_model", "Embeddings are enabled but EMBEDDING_MODEL / EMBEDDING_DIMENSIONS are not set or the provider is unsupported.".to_string())
        }
    } else if counts.0 == 0 {
        ("waiting_for_indexing", "No records are indexed yet; deterministic search is used until indexing completes.".to_string())
    } else if cfg.is_none() {
        ("deterministic", "Existing vectors can be compared, but this server cannot embed new text (queries use deterministic search).".to_string())
    } else {
        ("semantic", "Semantic retrieval is available alongside deterministic rules.".to_string())
    };
    VectorStatus {
        semantic_search_available: state == "semantic" && semantic_search_enabled(),
        state,
        explanation,
        storage,
        pgvector_installed: pgvector,
        embedding_execution: execution,
        provider: cfg.as_ref().map(|c| c.provider.clone()),
        model: cfg.as_ref().map(|c| c.model.clone()),
        dimensions: cfg.as_ref().map(|c| c.dimensions),
        indexed: counts.0,
        pending_or_failed: counts.1,
        failed: counts.2,
        last_indexed_at: counts.3,
    }
}

pub mod search_api;

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn with(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        move |k| map.get(k).cloned()
    }

    #[test]
    fn embeddings_are_off_by_default_and_need_model_and_dimensions() {
        assert!(embedding_config_from(&with(&[])).is_none());
        assert!(embedding_config_from(&with(&[("EMBEDDING_EXECUTION", "local")])).is_none(), "model required");
        assert!(embedding_config_from(&with(&[("EMBEDDING_EXECUTION", "local"), ("EMBEDDING_MODEL", "nomic-embed-text")])).is_none(), "dimensions required");
        let cfg = embedding_config_from(&with(&[("EMBEDDING_EXECUTION", "local"), ("EMBEDDING_MODEL", "m"), ("EMBEDDING_DIMENSIONS", "768")])).unwrap();
        assert_eq!((cfg.dimensions, cfg.version, cfg.batch_size), (768, 1, 16));
        assert!(embedding_config_from(&with(&[("EMBEDDING_EXECUTION", "local"), ("EMBEDDING_PROVIDER", "openai"), ("EMBEDDING_MODEL", "m"), ("EMBEDDING_DIMENSIONS", "8")])).is_none(), "no online provider");
    }

    #[test]
    fn embedding_independent_of_language_model_settings() {
        // AI_EXECUTION_ENABLED / INTELLIGENCE_MODE are not inputs here.
        let cfg = embedding_config_from(&with(&[
            ("AI_EXECUTION_ENABLED", "false"), ("INTELLIGENCE_MODE", "rules_only"),
            ("EMBEDDING_EXECUTION", "local"), ("EMBEDDING_MODEL", "m"), ("EMBEDDING_DIMENSIONS", "8"),
        ]));
        assert!(cfg.is_some());
    }

    #[test]
    fn dimensions_are_validated() {
        let raw = json!({"embeddings": [[1.0, 0.0, 0.0], [0.0, 2.0, 0.0]]});
        let v = validate_embeddings(&raw, 2, 3).unwrap();
        assert!((v[1][1] - 1.0).abs() < 1e-6, "normalised");
        assert!(validate_embeddings(&raw, 2, 4).is_err());
        assert!(validate_embeddings(&raw, 3, 3).is_err());
        assert!(validate_embeddings(&json!({"embeddings": [[null, 1.0, 0.0]]}), 1, 3).is_err(), "non-numeric values rejected");
        assert!(validate_embeddings(&json!({}), 1, 3).is_err());
    }

    #[test]
    fn hashes_change_with_content() {
        assert_eq!(content_hash("a"), content_hash("a"));
        assert_ne!(content_hash("a"), content_hash("b"));
        assert_eq!(content_hash("a").len(), 64);
    }
}
