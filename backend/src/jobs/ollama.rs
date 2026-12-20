//! Local AI through Ollama (http://localhost:11434 by default). This is the
//! only AI provider: job descriptions and career data are never sent to an
//! external service.
//!
//! Configuration (environment):
//! - `OLLAMA_MODEL`            required to enable AI steps (no default model)
//! - `OLLAMA_BASE_URL`         default `http://localhost:11434`
//! - `OLLAMA_TIMEOUT_SECONDS`  per-request timeout, default 300 (10-3600)
//! - `OLLAMA_NUM_CTX`          context window in tokens, default 8192
//! - `OLLAMA_NUM_PREDICT`      max output tokens for job-description
//!                             extraction, default 768 (128-8192)
//! - `OLLAMA_KEEP_ALIVE`       optional, e.g. `30m`; how long Ollama keeps
//!                             the model loaded after a request
//!
//! Uses `POST /api/chat` with `stream: false` and a JSON schema in `format`
//! (structured outputs). Callers validate the reply before storing anything.

use serde::Serialize;
use serde_json::{Value, json};
use std::{fmt, sync::OnceLock, time::Duration};

use super::text::truncate;

pub const DEFAULT_BASE_URL: &str = "http://localhost:11434";
pub const DEFAULT_TIMEOUT_SECONDS: u64 = 300;
pub const DEFAULT_NUM_CTX: u32 = 8192;
pub const DEFAULT_NUM_PREDICT: u32 = 768;

#[derive(Debug, Clone)]
pub struct OllamaConfig {
    pub base_url: String,
    pub model: String,
    pub timeout: Duration,
    pub num_ctx: u32,
    /// Output-token cap for bounded requests ([`chat_json_bounded`]).
    pub num_predict: u32,
    pub keep_alive: Option<String>,
}

impl OllamaConfig {
    pub fn new(base_url: &str, model: &str) -> Self {
        Self {
            base_url: base_url.trim().trim_end_matches('/').to_string(),
            model: model.trim().to_string(),
            timeout: Duration::from_secs(DEFAULT_TIMEOUT_SECONDS),
            num_ctx: DEFAULT_NUM_CTX,
            num_predict: DEFAULT_NUM_PREDICT,
            keep_alive: None,
        }
    }
}

/// Runtime setting (Operations → Configuration override, else environment).
fn env_trimmed(key: &str) -> Option<String> {
    crate::config::settings::get(key)
}

/// `None` when `OLLAMA_MODEL` is not set: AI analysis is then disabled and
/// jobs stay `pending`.
pub fn config() -> Option<OllamaConfig> {
    // Hard switch (environment / deployment profile): no AI on this server.
    if !crate::config::deployment::ai_execution_enabled() {
        return None;
    }
    // INTELLIGENCE_MODE=rules_only: no model use at all (embeddings are
    // governed separately).
    if crate::ai::policy::mode() == crate::ai::policy::Mode::RulesOnly {
        return None;
    }
    if !crate::config::settings::get_bool("AI_ENABLED", true) {
        return None;
    }
    // Without OLLAMA_MODEL, AI features still work when an online provider
    // is configured (the gateway routes there); Ollama targets then report
    // that no model is set.
    let model = match env_trimmed("OLLAMA_MODEL") {
        Some(m) => m,
        None if crate::ai::gateway::online_configured() => String::new(),
        None => return None,
    };
    let base = env_trimmed("OLLAMA_BASE_URL").unwrap_or_else(|| DEFAULT_BASE_URL.to_string());
    let mut cfg = OllamaConfig::new(&base, &model);
    if let Some(secs) = env_trimmed("OLLAMA_TIMEOUT_SECONDS").and_then(|v| v.parse::<u64>().ok()) {
        cfg.timeout = Duration::from_secs(secs.clamp(10, 3600));
    }
    if let Some(ctx) = env_trimmed("OLLAMA_NUM_CTX").and_then(|v| v.parse::<u32>().ok()) {
        cfg.num_ctx = ctx.clamp(2048, 131_072);
    }
    if let Some(n) = env_trimmed("OLLAMA_NUM_PREDICT").and_then(|v| v.parse::<u32>().ok()) {
        cfg.num_predict = n.clamp(128, 8192);
    }
    cfg.keep_alive = env_trimmed("OLLAMA_KEEP_ALIVE").filter(|v| v.len() <= 20);
    Some(cfg)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OllamaError {
    /// Ollama is not running / not reachable.
    Unavailable(String),
    /// The configured model is not pulled.
    ModelMissing(String),
    /// The request exceeded `OLLAMA_TIMEOUT_SECONDS`.
    Timeout(String),
    /// Ollama answered, but not with usable analysis.
    BadResponse(String),
}

impl OllamaError {
    /// Transient errors leave the job pending for a later attempt.
    pub fn is_transient(&self) -> bool {
        matches!(self, OllamaError::Unavailable(_) | OllamaError::ModelMissing(_))
    }

    pub fn message(&self) -> &str {
        match self {
            OllamaError::Unavailable(m)
            | OllamaError::ModelMissing(m)
            | OllamaError::Timeout(m)
            | OllamaError::BadResponse(m) => m,
        }
    }
}

impl fmt::Display for OllamaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .build()
            .expect("Failed to build Ollama HTTP client")
    })
}

fn request_error(cfg: &OllamaConfig, error: &reqwest::Error) -> OllamaError {
    if error.is_timeout() {
        OllamaError::Timeout(format!(
            "Ollama did not answer within {} seconds. Increase OLLAMA_TIMEOUT_SECONDS or use a smaller model.",
            cfg.timeout.as_secs()
        ))
    } else {
        OllamaError::Unavailable(format!(
            "Ollama is not reachable at {} ({error}). Start it with `ollama serve`.",
            cfg.base_url
        ))
    }
}

/// Send a chat request constrained to `schema`; returns the message content.
/// Output length is not capped (used by Resume Studio).
pub async fn chat_json(
    cfg: &OllamaConfig,
    system: &str,
    user: &str,
    schema: &Value,
) -> Result<String, OllamaError> {
    chat(cfg, system, user, schema, None).await
}

/// Like [`chat_json`], but caps the output at `cfg.num_predict` tokens and
/// reports a cut-off answer as an error instead of returning partial JSON.
pub async fn chat_json_bounded(
    cfg: &OllamaConfig,
    system: &str,
    user: &str,
    schema: &Value,
) -> Result<String, OllamaError> {
    chat(cfg, system, user, schema, Some(cfg.num_predict)).await
}

/// Request body for `/api/chat` (separate for testing).
pub fn chat_body(cfg: &OllamaConfig, system: &str, user: &str, schema: &Value, num_predict: Option<u32>) -> Value {
    let mut options = json!({ "temperature": 0, "num_ctx": cfg.num_ctx });
    if let Some(n) = num_predict {
        options["num_predict"] = json!(n);
    }
    let mut body = json!({
        "model": cfg.model,
        "messages": [
            { "role": "system", "content": system },
            { "role": "user", "content": user }
        ],
        "stream": false,
        "format": schema,
        "options": options
    });
    if let Some(keep_alive) = &cfg.keep_alive {
        body["keep_alive"] = json!(keep_alive);
    }
    body
}

async fn chat(
    cfg: &OllamaConfig,
    system: &str,
    user: &str,
    schema: &Value,
    num_predict: Option<u32>,
) -> Result<String, OllamaError> {
    let body = chat_body(cfg, system, user, schema, num_predict);
    // Every AI feature passes through here: the AI gateway routes the call
    // to Ollama (direct or workers, as before) or to an online provider,
    // per the task's route, and returns an Ollama-shaped answer handled
    // identically below.
    let (status, payload) = crate::ai::gateway::execute(cfg, body).await?;
    finish(cfg, status, payload, num_predict)
}

/// Direct call to this backend's Ollama (`AI_EXECUTION=direct`).
pub(crate) async fn direct(cfg: &OllamaConfig, body: &Value) -> Result<(u16, Value), OllamaError> {
    let (status, payload) = {
        let response = client()
            .post(format!("{}/api/chat", cfg.base_url))
            .timeout(cfg.timeout)
            .json(body)
            .send()
            .await
            .map_err(|e| request_error(cfg, &e))?;
        let status = response.status().as_u16();
        let text = response.text().await.map_err(|e| request_error(cfg, &e))?;
        let payload: Value = serde_json::from_str(&text).map_err(|_| {
            OllamaError::BadResponse(format!(
                "Ollama returned HTTP {status} with a non-JSON body: {}",
                truncate(&text, 200)
            ))
        })?;
        (status, payload)
    };
    Ok((status, payload))
}

fn finish(cfg: &OllamaConfig, status: u16, payload: Value, num_predict: Option<u32>) -> Result<String, OllamaError> {
    if !(200..300).contains(&status) {
        let message = payload
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("unknown error")
            .to_string();
        if status == 404 || message.to_lowercase().contains("not found") {
            return Err(OllamaError::ModelMissing(format!(
                "Model '{}' is not available in Ollama ({message}). Run: ollama pull {}",
                cfg.model, cfg.model
            )));
        }
        return Err(OllamaError::BadResponse(format!("Ollama returned HTTP {status}: {message}")));
    }

    let content = payload
        .pointer("/message/content")
        .and_then(Value::as_str)
        .ok_or_else(|| OllamaError::BadResponse("Ollama response had no message content".into()))?;
    if payload.get("done_reason").and_then(Value::as_str) == Some("length") {
        tracing::warn!(model = %cfg.model, "Ollama output hit the length limit");
        if let Some(limit) = num_predict {
            return Err(OllamaError::BadResponse(format!(
                "Ollama stopped at the output limit ({limit} tokens) before finishing the JSON answer. \
                 Raise OLLAMA_NUM_PREDICT if this repeats."
            )));
        }
    }
    Ok(content.to_string())
}

// ---------------------------------------------------------------------------
// Status
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct OllamaStatus {
    pub provider: &'static str,
    pub configured: bool,
    pub base_url: String,
    pub model: Option<String>,
    pub reachable: bool,
    pub version: Option<String>,
    pub model_available: Option<bool>,
    pub available_models: Vec<String>,
    pub timeout_seconds: Option<u64>,
    pub num_ctx: Option<u32>,
    pub num_predict: Option<u32>,
    pub error: Option<String>,
}

fn model_matches(available: &str, wanted: &str) -> bool {
    available == wanted || (!wanted.contains(':') && available == format!("{wanted}:latest"))
}

/// Check reachability and whether the configured model is pulled.
pub async fn status(cfg: Option<&OllamaConfig>) -> OllamaStatus {
    let base_url = cfg
        .map(|c| c.base_url.clone())
        .or_else(|| env_trimmed("OLLAMA_BASE_URL"))
        .unwrap_or_else(|| DEFAULT_BASE_URL.to_string());
    let mut out = OllamaStatus {
        provider: "ollama",
        configured: cfg.is_some(),
        base_url: base_url.clone(),
        model: cfg.map(|c| c.model.clone()),
        reachable: false,
        version: None,
        model_available: None,
        available_models: Vec::new(),
        timeout_seconds: cfg.map(|c| c.timeout.as_secs()),
        num_ctx: cfg.map(|c| c.num_ctx),
        num_predict: cfg.map(|c| c.num_predict),
        error: None,
    };
    // No connection attempt at all when this server must not run AI.
    if !crate::config::deployment::ai_execution_enabled() {
        out.error = Some(crate::config::deployment::AI_DISABLED_MESSAGE.into());
        return out;
    }
    if crate::ai::policy::mode() == crate::ai::policy::Mode::RulesOnly {
        out.error = Some(crate::config::deployment::RULES_ONLY_MESSAGE.into());
        return out;
    }

    let tags = client()
        .get(format!("{base_url}/api/tags"))
        .timeout(Duration::from_secs(5))
        .send()
        .await;
    let tags = match tags {
        Ok(response) if response.status().is_success() => response.json::<Value>().await.ok(),
        Ok(response) => {
            out.error = Some(format!("Ollama responded with HTTP {}", response.status()));
            None
        }
        Err(e) => {
            out.error = Some(format!(
                "Ollama is not reachable at {base_url} ({e}). Start it with `ollama serve`."
            ));
            None
        }
    };
    let Some(tags) = tags else {
        if cfg.is_none() && out.error.is_none() {
            out.error = Some("OLLAMA_MODEL is not set.".into());
        }
        return out;
    };
    out.reachable = true;
    out.available_models = tags
        .get("models")
        .and_then(Value::as_array)
        .map(|models| {
            models
                .iter()
                .filter_map(|m| m.get("name").or_else(|| m.get("model")).and_then(Value::as_str))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();

    let version = match client()
        .get(format!("{base_url}/api/version"))
        .timeout(Duration::from_secs(5))
        .send()
        .await
    {
        Ok(response) => response.json::<Value>().await.ok(),
        Err(_) => None,
    };
    out.version = version
        .as_ref()
        .and_then(|v| v.get("version"))
        .and_then(Value::as_str)
        .map(str::to_string);

    match cfg {
        Some(cfg) => {
            let available = out.available_models.iter().any(|m| model_matches(m, &cfg.model));
            out.model_available = Some(available);
            if !available {
                out.error = Some(format!(
                    "Model '{}' is not pulled. Run: ollama pull {}",
                    cfg.model, cfg.model
                ));
            }
        }
        None => out.error = Some("OLLAMA_MODEL is not set. Set it in backend/.env and restart the backend.".into()),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_body_caps_output_and_keeps_temperature_zero() {
        let mut cfg = OllamaConfig::new("http://localhost:11434/", "qwen2.5:7b");
        cfg.keep_alive = Some("30m".into());
        let body = chat_body(&cfg, "sys", "user", &json!({"type": "object"}), Some(512));
        assert_eq!(body["options"]["num_predict"], 512);
        assert_eq!(body["options"]["temperature"], 0);
        assert_eq!(body["options"]["num_ctx"], DEFAULT_NUM_CTX);
        assert_eq!(body["stream"], false);
        assert_eq!(body["keep_alive"], "30m");
        assert_eq!(cfg.base_url, "http://localhost:11434");

        let unbounded = chat_body(&OllamaConfig::new("http://x", "m"), "s", "u", &json!({}), None);
        assert!(unbounded["options"].get("num_predict").is_none());
        assert!(unbounded.get("keep_alive").is_none());
    }

    #[test]
    fn model_name_matching() {
        assert!(model_matches("llama3.1:8b", "llama3.1:8b"));
        assert!(model_matches("qwen2.5:latest", "qwen2.5"));
        assert!(!model_matches("qwen2.5:7b", "qwen2.5"));
    }

    #[test]
    fn transient_errors() {
        assert!(OllamaError::Unavailable("x".into()).is_transient());
        assert!(OllamaError::ModelMissing("x".into()).is_transient());
        assert!(!OllamaError::Timeout("x".into()).is_transient());
        assert!(!OllamaError::BadResponse("x".into()).is_transient());
    }
}
