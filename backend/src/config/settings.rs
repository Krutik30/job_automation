//! Runtime configuration (Milestone 5.1).
//!
//! `get(key)` = value saved from Operations → Configuration (`app_settings`,
//! admin only, whitelisted keys) if any, otherwise the environment. Readers
//! call it on every use, so edits apply without a restart unless the
//! definition says `restart_required`. Infrastructure values (database,
//! hosts, secrets, worker credentials) are read-only here and are never
//! returned in clear.

use serde::Serialize;
use sqlx::PgPool;
use std::{
    collections::HashMap,
    sync::{OnceLock, RwLock},
};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum Kind {
    Bool,
    Int { min: i64, max: i64 },
    Choice { options: &'static [&'static str] },
    /// "HH:MM,HH:MM" (IST)
    Times,
    Text { max: usize },
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Def {
    pub key: &'static str,
    /// ai | discovery | applications | security | infrastructure | sources
    pub group: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub kind: Kind,
    /// Editable from the UI (otherwise infrastructure: env + restart).
    pub editable: bool,
    /// A change only applies after a backend restart / redeploy.
    pub restart_required: bool,
    /// Value is secret: only "configured / not set" is ever shown.
    pub secret: bool,
    pub default: Option<&'static str>,
}

const fn editable(group: &'static str, key: &'static str, label: &'static str, description: &'static str, kind: Kind, default: Option<&'static str>) -> Def {
    Def { key, group, label, description, kind, editable: true, restart_required: false, secret: false, default }
}
const fn infra(group: &'static str, key: &'static str, label: &'static str, description: &'static str, secret: bool) -> Def {
    Def { key, group, label, description, kind: Kind::Text { max: 0 }, editable: false, restart_required: true, secret, default: None }
}

pub static DEFS: &[Def] = &[
    // --- AI ---------------------------------------------------------------
    infra("ai", "EMBEDDING_EXECUTION", "Embedding generation", "disabled (default) | local | hybrid | online. Independent of conversational AI. online/hybrid online fallback are not implemented and behave as local; no paid embedding API is ever called.", false),
    infra("ai", "EMBEDDING_PROVIDER", "Embedding provider", "ollama (the only provider implemented).", false),
    infra("ai", "EMBEDDING_MODEL", "Embedding model", "Model name as installed in the embedding Ollama (never downloaded by the app).", false),
    infra("ai", "EMBEDDING_DIMENSIONS", "Embedding dimensions", "Vector length of the model; responses of another length are rejected.", false),
    infra("ai", "EMBEDDING_VERSION", "Embedding version", "Bump to re-index everything with the same model.", false),
    infra("ai", "EMBEDDING_OLLAMA_URL", "Embedding Ollama URL", "Defaults to OLLAMA_BASE_URL, then http://localhost:11434.", false),
    infra("ai", "EMBEDDING_BATCH_SIZE", "Indexing batch size", "Records embedded per minute by the background indexer (0 = none). Default 16.", false),
    infra("ai", "VECTOR_STORAGE", "Vector storage", "postgres (default: REAL[] with exact in-database search) | pgvector (needs the extension installed by the DBA) | disabled.", false),
    editable("ai", "SEMANTIC_SEARCH_ENABLED", "Semantic search", "Use stored vectors for natural-language search and evidence suggestions when available.", Kind::Bool, Some("true")),
    editable("ai", "SEMANTIC_EVIDENCE_MIN_SIMILARITY", "Evidence suggestion similarity (0-1)", "Minimum similarity for 'possibly related' career evidence. Suggestions are never proof.", Kind::Text { max: 6 }, Some("0.55")),
    editable("ai", "SEMANTIC_DUPLICATE_MIN_SIMILARITY", "Duplicate suggestion similarity (0-1)", "Minimum similarity for same-employer possible-duplicate suggestions. Never merges.", Kind::Text { max: 6 }, Some("0.92")),
    editable("ai", "SEMANTIC_SEARCH_MIN_SIMILARITY", "Search similarity (0-1)", "Minimum similarity for semantic search results.", Kind::Text { max: 6 }, Some("0.30")),
    editable("ai", "INTELLIGENCE_MODE", "Intelligence mode", "rules_only: Rust only, never a model call. hybrid (default): Rust first, AI only for dimensions the rules could not resolve or when a user explicitly asks. ai_enhanced: AI interpretation whenever available and permitted. AI_EXECUTION_ENABLED=false always means rules_only. Embeddings are configured separately.", Kind::Choice { options: &["rules_only", "hybrid", "ai_enhanced"] }, Some("hybrid")),
    editable("ai", "AI_ENABLED", "AI enabled", "Off = rules-only analysis everywhere; AI work is not queued.", Kind::Bool, Some("true")),
    editable("ai", "AI_EXECUTION", "AI execution (where Ollama calls run)", "direct: this backend calls OLLAMA_BASE_URL. workers: authenticated AI workers run the calls. Separate from the routing policy, which only applies in workers mode.", Kind::Choice { options: &["direct", "workers"] }, Some("direct")),
    editable("ai", "OLLAMA_MODEL", "Model", "Model name exactly as in `ollama list`. Empty = AI disabled.", Kind::Text { max: 100 }, None),
    editable("ai", "OLLAMA_TIMEOUT_SECONDS", "Ollama timeout (s)", "Per request in direct mode; default per-attempt timeout for worker tasks.", Kind::Int { min: 10, max: 3600 }, Some("300")),
    editable("ai", "AI_TASK_TIMEOUT_SECONDS", "Worker task timeout (s)", "Per attempt on a worker (defaults to the Ollama timeout).", Kind::Int { min: 10, max: 3600 }, None),
    editable("ai", "AI_TASK_MAX_ATTEMPTS", "Worker task retries", "Attempts per task before it fails.", Kind::Int { min: 1, max: 10 }, Some("3")),
    editable("ai", "OLLAMA_MAX_ANALYSES_PER_RUN", "AI analyses per pass", "Search jobs analysed with AI per worker pass; the rest get a rules pre-score.", Kind::Int { min: 1, max: 1000 }, Some("40")),
    editable("ai", "ANALYSIS_RULES_PRESCORE", "Rules pre-score", "Score jobs beyond the AI cap with rules immediately so every job can be ranked.", Kind::Bool, Some("true")),
    editable("ai", "ANALYSIS_AI_BACKFILL", "AI backfill", "When idle, upgrade rules-only scores with AI (10 at a time, once per job).", Kind::Bool, Some("true")),
    infra("ai", "OLLAMA_BASE_URL", "Ollama URL (direct mode)", "Local Ollama address used in direct mode.", false),
    infra("ai", "AI_WORKERS", "Environment worker credentials", "id:kind:secret entries. Prefer provisioning workers from the UI; only ids are shown.", true),
    // --- Discovery ----------------------------------------------------------
    editable("discovery", "DISCOVERY_ENABLED", "Automatic discovery", "Twice-daily discovery cycles over every user's enabled search profiles.", Kind::Bool, Some("true")),
    editable("discovery", "DISCOVERY_TIMES", "Discovery schedule (IST)", "Comma-separated HH:MM times in Asia/Kolkata (UTC+5:30).", Kind::Times, Some("08:00,20:00")),
    // --- AI gateway (online providers) -------------------------------------
    editable("ai", "ONLINE_AI_ENABLED", "Online AI providers (kill switch)", "Off = no request ever goes to Gemini, OpenAI or Anthropic, whatever the routes say. Ollama is unaffected.", Kind::Bool, Some("false")),
    editable("ai", "AI_MONTHLY_BUDGET_USD", "Monthly online AI budget (USD, whole backend)", "Online calls stop for everyone once this month's estimated spend reaches it. Estimates use the prices entered per provider.", Kind::Int { min: 0, max: 100000 }, Some("20")),
    editable("ai", "AI_USER_MONTHLY_BUDGET_USD", "Monthly online AI limit per user (USD)", "Default per-user limit; administrators can override it per user.", Kind::Int { min: 0, max: 10000 }, Some("5")),
    editable("ai", "OLLAMA_DIRECT_KIND", "Where direct-mode Ollama runs", "With AI_EXECUTION=direct: local (your PC) or cloud (Oracle VM). Strict local/Oracle routes use it.", Kind::Choice { options: &["local", "cloud"] }, Some("local")),
    infra("ai", "AI_CREDENTIALS_KEY", "Credential encryption key", "64 hex characters (openssl rand -hex 32). Required to store provider API keys from the UI; changing it makes stored keys unreadable.", true),
    infra("ai", "GEMINI_API_KEY", "Gemini API key (environment)", "Alternative to storing the key in Operations → AI Providers.", true),
    infra("ai", "OPENAI_API_KEY", "OpenAI API key (environment)", "Alternative to storing the key in Operations → AI Providers.", true),
    infra("ai", "ANTHROPIC_API_KEY", "Anthropic API key (environment)", "Alternative to storing the key in Operations → AI Providers.", true),
    // --- Internet discovery (web search, ATS registry, career pages) -------
    editable("discovery", "WEB_DISCOVERY_ENABLED", "Internet discovery", "Master switch for web search, company ATS boards and career-page crawling in every search run.", Kind::Bool, Some("true")),
    editable("discovery", "ATS_DISCOVERY_ENABLED", "Company ATS boards", "Sync registered Greenhouse/Lever/Ashby/Recruitee/Workable boards through their official APIs.", Kind::Bool, Some("true")),
    editable("discovery", "CAREER_CRAWL_ENABLED", "Career page crawling", "Crawl registered employer career pages (robots.txt respected, polite pacing).", Kind::Bool, Some("true")),
    editable("discovery", "WEB_SEARCH_MAX_QUERIES_PER_RUN", "Web search queries per run", "Search requests per search run (profile titles × locations, ATS site queries, skills).", Kind::Int { min: 0, max: 50 }, Some("8")),
    editable("discovery", "WEB_SEARCH_PAGES_PER_QUERY", "Result pages per query", "Pages of results requested per query (more pages = more requests).", Kind::Int { min: 1, max: 5 }, Some("2")),
    editable("discovery", "BRAVE_SEARCH_ENABLED", "Brave Search (paid API)", "Off by default. On = Brave is used as a fallback after SearXNG, within the daily, monthly and per-run caps. Needs BRAVE_SEARCH_API_KEY. The app never buys credit.", Kind::Bool, Some("false")),
    editable("discovery", "BRAVE_MONTHLY_QUERY_LIMIT", "Brave Search monthly request cap", "Hard cap per calendar month (all users). 0 = no Brave requests.", Kind::Int { min: 0, max: 1000000 }, Some("300")),
    editable("discovery", "BRAVE_MAX_REQUESTS_PER_RUN", "Brave Search requests per discovery run", "Hard cap per search run.", Kind::Int { min: 0, max: 50 }, Some("5")),
    editable("discovery", "BRAVE_PRICE_PER_1000_USD", "Brave price per 1000 requests (USD, your plan)", "Optional. Only used to show an estimate next to recorded usage. Prices are Brave's and can change; enter your current plan's price.", Kind::Text { max: 12 }, None),
    editable("discovery", "SEARXNG_DAILY_QUERY_LIMIT", "SearXNG daily request cap", "Protects your SearXNG instance and its upstream engines.", Kind::Int { min: 0, max: 100000 }, Some("500")),
    editable("discovery", "BRAVE_DAILY_QUERY_LIMIT", "Brave Search daily request cap", "Hard daily cap (all users). Brave bills per request after the monthly free credit.", Kind::Int { min: 0, max: 10000 }, Some("30")),
    editable("discovery", "WEB_PAGES_PER_RUN", "Job pages fetched per run", "Job-detail pages fetched from search results per run.", Kind::Int { min: 0, max: 200 }, Some("40")),
    editable("discovery", "ATS_BOARDS_PER_RUN", "Company boards per run", "Registered ATS boards synced per run (each user's runs rotate through the registry).", Kind::Int { min: 0, max: 100 }, Some("12")),
    editable("discovery", "CAREER_SITES_PER_RUN", "Career sites per run", "Registered career sites crawled per run.", Kind::Int { min: 0, max: 50 }, Some("5")),
    editable("discovery", "CAREER_PAGES_PER_SITE", "Pages per career site", "Job pages fetched per career site per run.", Kind::Int { min: 0, max: 50 }, Some("10")),
    infra("sources", "BRAVE_SEARCH_API_KEY", "Brave Search API key", "Enables web search discovery through the Brave Search API (paid per request after the monthly credit).", true),
    infra("sources", "SEARXNG_URL", "SearXNG URL", "Self-hosted SearXNG instance with format=json enabled. You are responsible for its upstream engines and their terms.", false),
    infra("sources", "ADZUNA_APP_ID", "Adzuna app id", "Server-side credential for the Adzuna India API.", true),
    infra("sources", "ADZUNA_APP_KEY", "Adzuna app key", "Server-side credential for the Adzuna India API.", true),
    infra("sources", "JOOBLE_API_KEY", "Jooble API key", "Server-side credential for the Jooble API.", true),
    // --- Applications -------------------------------------------------------
    editable("applications", "AUTO_PREPARE_ON_INTEREST", "Prepare applications on Interested (default)", "Default for users who have not chosen; each user can override it in Account.", Kind::Bool, Some("true")),
    // --- Security / infrastructure (read-only) ------------------------------
    infra("security", "SETUP_TOKEN", "Setup token", "One-time token for creating the first administrator. Remove after setup.", true),
    infra("security", "CORS_ALLOWED_ORIGINS", "Allowed browser origins", "Frontends allowed to call this backend with credentials.", false),
    infra("security", "SESSION_COOKIE_SECURE", "Secure cookies", "Send the session cookie over HTTPS only (default on in production).", false),
    infra("security", "SESSION_COOKIE_SAMESITE", "Cookie SameSite", "lax (default, same-site frontend or proxy) | strict | none (cross-site frontend; requires HTTPS).", false),
    infra("security", "SESSION_TTL_HOURS", "Session idle lifetime (hours)", "Sessions extend while used, up to SESSION_MAX_DAYS.", false),
    infra("security", "SESSION_MAX_DAYS", "Session absolute lifetime (days)", "Hard limit after login.", false),
    infra("infrastructure", "DATABASE_URL", "Database connection", "PostgreSQL connection string (never shown).", true),
    infra("infrastructure", "APP_ENV", "Environment", "production enables secure-cookie defaults.", false),
    infra("infrastructure", "APP_HOST", "Bind address", "Keep 127.0.0.1 behind the reverse proxy.", false),
    infra("infrastructure", "APP_PORT", "Port", "Backend port.", false),
    infra("infrastructure", "DEPLOYMENT_NAME", "Deployment name", "Label shown in the app.", false),
    infra("infrastructure", "DEPLOYMENT_PROFILE", "Deployment profile", "local_development | cloud_lightweight | cloud_external_ai | portable_compute. Supplies defaults for AI_EXECUTION_ENABLED, the database pool and discovery concurrency; explicit variables win. Unset = previous behaviour.", false),
    infra("ai", "AI_EXECUTION_ENABLED", "AI execution on this server (hard switch)", "false = this backend never calls Ollama, queues worker tasks or calls online providers, whatever AI_ENABLED or the routes say. Environment only. Default: false with cloud_lightweight, otherwise true.", false),
    infra("infrastructure", "DATABASE_MAX_CONNECTIONS", "Database pool size", "Maximum PostgreSQL connections held by this backend (1-100). Default 10, or 5 with the cloud profiles.", false),
    infra("discovery", "DISCOVERY_MAX_CONCURRENT_SOURCES", "Concurrent job sources", "Job feeds fetched at the same time in one search (0 = all enabled sources at once). Default 0, or 3 with the cloud profiles.", false),
    infra("infrastructure", "TOKIO_WORKER_THREADS", "API worker threads", "Read by the Tokio runtime at startup. Default = CPU cores; 2 is enough on a 2 GB server.", false),
    infra("infrastructure", "DATABASE_LABEL", "Database label", "Label shown in the app.", false),
    infra("infrastructure", "REQUIRE_LOCAL_DATABASE", "Require a local database", "true = refuse to start unless DATABASE_URL points at this machine or a local container (set by the local development stack so it can never write to production).", false),
    // --- File storage (uploaded resumes and other user files) --------------
    infra("infrastructure", "FILE_STORAGE", "File storage backend", "database (default: files inside PostgreSQL, covered by pg_dump) | filesystem (a persistent volume on the backend server, FILE_STORAGE_DIR) | object (private S3-compatible bucket, e.g. OCI Object Storage). Used for uploaded resumes and saved resume artifacts.", false),
    infra("infrastructure", "OBJECT_STORAGE_ENDPOINT", "Object storage endpoint", "https origin of the S3-compatible API, e.g. https://<namespace>.compat.objectstorage.<region>.oraclecloud.com (FILE_STORAGE=object).", false),
    infra("infrastructure", "OBJECT_STORAGE_BUCKET", "Object storage bucket", "Private bucket for user files. Never make it public.", false),
    infra("infrastructure", "OBJECT_STORAGE_REGION", "Object storage region", "Region used for request signing, e.g. ap-mumbai-1.", false),
    infra("infrastructure", "OBJECT_STORAGE_ACCESS_KEY_ID", "Object storage access key id", "Customer secret key id of a user limited to the bucket.", true),
    infra("infrastructure", "OBJECT_STORAGE_SECRET_ACCESS_KEY", "Object storage secret key", "Never shown; environment only.", true),
    infra("infrastructure", "FILE_STORAGE_DIR", "File storage directory", "Absolute path of the persistent volume used when FILE_STORAGE=filesystem (e.g. /var/lib/job-search-os/files). Back it up together with the database.", false),
    // --- AI queue protection ------------------------------------------------
    editable("ai", "AI_MAX_PENDING_TASKS", "Maximum queued AI tasks", "Workers mode: new AI work is refused (rules-only result) while this many tasks are already waiting, so an offline or slow compute node cannot build up a runaway queue.", Kind::Int { min: 10, max: 10000 }, Some("200")),
];

pub fn def(key: &str) -> Option<&'static Def> {
    DEFS.iter().find(|d| d.key == key)
}

fn overrides() -> &'static RwLock<HashMap<String, String>> {
    static MAP: OnceLock<RwLock<HashMap<String, String>>> = OnceLock::new();
    MAP.get_or_init(|| RwLock::new(HashMap::new()))
}

fn env(key: &str) -> Option<String> {
    std::env::var(key).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

/// Effective value: UI override (editable keys only) → environment.
pub fn get(key: &str) -> Option<String> {
    if def(key).is_some_and(|d| d.editable)
        && let Ok(map) = overrides().read()
        && let Some(v) = map.get(key)
    {
        return Some(v.clone()).filter(|v| !v.is_empty());
    }
    env(key)
}

/// Boolean setting with a default ("false", "0", "off" are false).
pub fn get_bool(key: &str, default: bool) -> bool {
    match get(key).map(|v| v.to_ascii_lowercase()) {
        Some(v) if v == "false" || v == "0" || v == "off" => false,
        Some(v) if v == "true" || v == "1" || v == "on" => true,
        _ => default,
    }
}

/// Load overrides from the database (startup and every 30 s, so all backend
/// instances converge after an edit).
pub async fn reload(pool: &PgPool) -> Result<(), sqlx::Error> {
    let rows = sqlx::query_as::<_, (String, String)>("SELECT key, value FROM app_settings").fetch_all(pool).await?;
    if let Ok(mut map) = overrides().write() {
        *map = rows.into_iter().filter(|(k, _)| def(k).is_some_and(|d| d.editable)).collect();
    }
    Ok(())
}

pub fn spawn_reload(pool: PgPool) {
    tokio::spawn(async move {
        loop {
            if let Err(error) = reload(&pool).await {
                tracing::warn!(%error, "Could not reload configuration overrides");
            }
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        }
    });
}

/// Validate and normalize a value for an editable key.
pub fn validate(key: &str, value: &str) -> Result<String, String> {
    let d = def(key).ok_or_else(|| format!("Unknown setting {key}"))?;
    if !d.editable {
        return Err(format!("{key} is infrastructure configuration: change it in the backend environment and restart"));
    }
    let v = value.trim();
    match d.kind {
        Kind::Bool => match v.to_ascii_lowercase().as_str() {
            "true" | "1" | "on" => Ok("true".into()),
            "false" | "0" | "off" => Ok("false".into()),
            _ => Err(format!("{key} must be true or false")),
        },
        Kind::Int { min, max } => v
            .parse::<i64>()
            .ok()
            .filter(|n| (min..=max).contains(n))
            .map(|n| n.to_string())
            .ok_or_else(|| format!("{key} must be a whole number from {min} to {max}")),
        Kind::Choice { options } => options
            .iter()
            .find(|o| o.eq_ignore_ascii_case(v))
            .map(|o| o.to_string())
            .ok_or_else(|| format!("{key} must be one of: {}", options.join(", "))),
        Kind::Times => crate::jobs::discovery::parse_times(v)
            .map(|t| t.iter().map(|t| t.format("%H:%M").to_string()).collect::<Vec<_>>().join(","))
            .ok_or_else(|| format!("{key} must be HH:MM times separated by commas")),
        Kind::Text { max } => {
            if v.chars().count() > max || v.chars().any(char::is_control) {
                Err(format!("{key} must be at most {max} characters"))
            } else {
                Ok(v.to_string())
            }
        }
    }
}

/// Save (Some) or clear (None → environment / default) an override.
pub async fn set(pool: &PgPool, key: &str, value: Option<&str>, by: Uuid) -> Result<(), String> {
    match value {
        Some(raw) => {
            let normalized = validate(key, raw)?;
            sqlx::query(
                "INSERT INTO app_settings (key, value, updated_by) VALUES ($1, $2, $3)
                 ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_by = EXCLUDED.updated_by, updated_at = NOW()",
            )
            .bind(key)
            .bind(normalized)
            .bind(by)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
        }
        None => {
            if def(key).is_none_or(|d| !d.editable) {
                return Err(format!("{key} is not editable"));
            }
            sqlx::query("DELETE FROM app_settings WHERE key = $1").bind(key).execute(pool).await.map_err(|e| e.to_string())?;
        }
    }
    reload(pool).await.map_err(|e| e.to_string())
}

#[derive(Debug, Serialize)]
pub struct View {
    #[serde(flatten)]
    pub def: &'static Def,
    /// Effective value; secrets are reported as "configured" / null.
    pub value: Option<String>,
    /// ui | environment | default | unset
    pub source: &'static str,
}

pub fn view() -> Vec<View> {
    let saved = overrides().read().map(|m| m.clone()).unwrap_or_default();
    DEFS.iter()
        .map(|d| {
            let (value, source) = if let Some(v) = saved.get(d.key).filter(|_| d.editable) {
                (Some(v.clone()), "ui")
            } else if let Some(v) = env(d.key) {
                (Some(v), "environment")
            } else if let Some(v) = d.default {
                (Some(v.to_string()), "default")
            } else {
                (None, "unset")
            };
            let value = if d.secret {
                match (d.key, &value) {
                    // Worker credentials: ids only.
                    ("AI_WORKERS", Some(_)) => Some(crate::ai::worker_creds().iter().map(|c| c.id.clone()).collect::<Vec<_>>().join(", ")),
                    (_, Some(_)) => Some("configured".into()),
                    _ => None,
                }
            } else {
                value
            };
            View { def: d, value, source }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation_normalizes_and_rejects() {
        assert_eq!(validate("DISCOVERY_ENABLED", "Off").unwrap(), "false");
        assert_eq!(validate("AI_EXECUTION", "Workers").unwrap(), "workers");
        assert_eq!(validate("DISCOVERY_TIMES", "20:00, 08:00").unwrap(), "08:00,20:00");
        assert!(validate("AI_TASK_MAX_ATTEMPTS", "11").is_err());
        assert!(validate("DATABASE_URL", "postgres://x").is_err(), "infrastructure is read-only");
        assert!(validate("NOT_A_SETTING", "1").is_err());
    }

    #[test]
    fn secrets_are_never_shown() {
        for v in view() {
            if v.def.secret && v.def.key != "AI_WORKERS" {
                assert!(v.value.is_none() || v.value.as_deref() == Some("configured"), "{}", v.def.key);
            }
        }
    }
}
