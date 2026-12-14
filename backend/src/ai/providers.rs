//! Online AI providers behind the gateway: Google Gemini, OpenAI and
//! Anthropic Claude.
//!
//! Every feature already builds one canonical request: an Ollama `/api/chat`
//! body with a system prompt, a user prompt and a JSON schema. This module
//! translates that body for each provider and translates the answer back,
//! so no feature has provider-specific code. Raw HTTP is used because the
//! backend is Rust (no official Rust SDKs).
//!
//! - Gemini: `POST /v1beta/models/{model}:generateContent`
//!   (`x-goog-api-key`, `responseMimeType: application/json` + `responseJsonSchema`).
//! - OpenAI: `POST /v1/chat/completions` (Bearer, `response_format: json_schema`).
//! - Anthropic: `POST /v1/messages` (`x-api-key`, `anthropic-version: 2026-10-21`,
//!   `output_config.format` json_schema; no sampling parameters, which that
//!   API version rejects). For models that support it, server-side refusal
//!   fallback (`fallbacks: "default"`) is requested.

use regex::Regex;
use serde_json::{Map, Value, json};
use std::{sync::OnceLock, time::Duration};

pub const GEMINI: &str = "gemini";
pub const OPENAI: &str = "openai";
pub const ANTHROPIC: &str = "anthropic";
pub const IDS: &[&str] = &[GEMINI, OPENAI, ANTHROPIC];

pub fn display_name(id: &str) -> &'static str {
    match id {
        GEMINI => "Google Gemini API",
        OPENAI => "OpenAI API",
        ANTHROPIC => "Anthropic Claude API",
        _ => "Unknown provider",
    }
}

/// Environment variable that can hold a key instead of the encrypted store.
pub fn env_key_name(id: &str) -> &'static str {
    match id {
        GEMINI => "GEMINI_API_KEY",
        OPENAI => "OPENAI_API_KEY",
        _ => "ANTHROPIC_API_KEY",
    }
}

/// Provider-neutral request extracted from the canonical Ollama body.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatRequest {
    pub system: String,
    pub user: String,
    pub schema: Option<Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub content: String,
    pub input_tokens: i64,
    pub output_tokens: i64,
    /// The answer hit the output limit.
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ProviderError {
    RateLimited(String, Option<Duration>),
    Auth(String),
    /// Network error or 5xx/overloaded: worth a retry or a fallback.
    Unavailable(String),
    Timeout(String),
    /// The provider's safety system declined the request.
    Refused(String),
    /// Invalid request / model / response: not retried.
    Bad(String),
}

impl ProviderError {
    pub fn message(&self) -> &str {
        match self {
            ProviderError::RateLimited(m, _)
            | ProviderError::Auth(m)
            | ProviderError::Unavailable(m)
            | ProviderError::Timeout(m)
            | ProviderError::Refused(m)
            | ProviderError::Bad(m) => m,
        }
    }
    pub fn kind(&self) -> &'static str {
        match self {
            ProviderError::RateLimited(..) => "rate_limited",
            ProviderError::Auth(_) => "auth",
            ProviderError::Unavailable(_) => "unavailable",
            ProviderError::Timeout(_) => "timeout",
            ProviderError::Refused(_) => "refused",
            ProviderError::Bad(_) => "bad_request",
        }
    }
    pub fn retryable(&self) -> bool {
        matches!(self, ProviderError::RateLimited(..) | ProviderError::Unavailable(_) | ProviderError::Timeout(_))
    }
}

/// Extract system/user text and the JSON schema from an Ollama chat body.
pub fn from_ollama_body(body: &Value) -> ChatRequest {
    let mut system = Vec::new();
    let mut user = Vec::new();
    for m in body.get("messages").and_then(Value::as_array).into_iter().flatten() {
        let text = m.get("content").and_then(Value::as_str).unwrap_or("").to_string();
        match m.get("role").and_then(Value::as_str) {
            Some("system") => system.push(text),
            _ => user.push(text),
        }
    }
    ChatRequest {
        system: system.join("\n\n"),
        user: user.join("\n\n"),
        schema: body.get("format").filter(|f| f.is_object()).cloned(),
    }
}

// ---------------------------------------------------------------------------
// Privacy: minimum data for online providers
// ---------------------------------------------------------------------------

fn email_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)\b[a-z0-9._%+-]+@[a-z0-9.-]+\.[a-z]{2,}\b").expect("email regex"))
}
fn phone_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // International numbers (+91 98765 43210, +1 415-555-0100) and Indian
    // mobile numbers (98765 43210 / 9876543210). Plain long numbers such as
    // salary ranges (1800000-2400000) are left alone.
    RE.get_or_init(|| Regex::new(r"\+\d{1,3}[\s.-]?\d[\d\s.-]{6,14}\d|\b[6-9]\d{4}[\s-]?\d{5}\b").expect("phone regex"))
}

/// Contact details are never needed by AI tasks (resume headers come from
/// the profile, not the model), so emails and phone numbers are removed
/// before text leaves the application.
pub fn redact(text: &str) -> String {
    let no_email = email_re().replace_all(text, "[email removed]");
    phone_re().replace_all(&no_email, "[phone removed]").into_owned()
}

/// JSON Schema accepted by all three structured-output implementations:
/// every object closed (`additionalProperties: false`), numeric and length
/// constraints removed (the answer is still validated by the feature).
pub fn sanitize_schema(schema: &Value) -> Value {
    match schema {
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, v) in map {
                // Property names are data, not keywords: keep every one.
                if k == "properties" || k == "$defs" || k == "definitions" {
                    if let Value::Object(props) = v {
                        out.insert(k.clone(), Value::Object(props.iter().map(|(n, s)| (n.clone(), sanitize_schema(s))).collect()));
                    }
                    continue;
                }
                if matches!(
                    k.as_str(),
                    "minimum" | "maximum" | "exclusiveMinimum" | "exclusiveMaximum" | "multipleOf" | "minLength"
                        | "maxLength" | "pattern" | "format" | "minItems" | "maxItems" | "$schema" | "additionalProperties"
                ) {
                    continue;
                }
                out.insert(k.clone(), sanitize_schema(v));
            }
            let is_object = out.get("type").and_then(Value::as_str) == Some("object") || out.contains_key("properties");
            if is_object {
                out.insert("additionalProperties".into(), Value::Bool(false));
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(sanitize_schema).collect()),
        other => other.clone(),
    }
}

const JSON_INSTRUCTION: &str = "Respond with one JSON object that matches the requested schema. No prose, no code fences.";

/// Anthropic models that accept server-side refusal fallback
/// (`fallbacks: "default"`, beta `server-side-fallback-2026-07-01`).
const ANTHROPIC_FALLBACK_MODELS: &[&str] = &["claude-fable-5-2", "claude-fable-5-1", "claude-opus-5-5", "claude-opus-5", "claude-sonnet-5-5"];

fn valid_model(model: &str) -> bool {
    !model.is_empty() && model.len() <= 120 && model.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | ':'))
}

/// URL, headers and JSON body for one provider call.
pub fn build_request(provider: &str, key: &str, model: &str, req: &ChatRequest, max_tokens: u32) -> Result<(String, Vec<(String, String)>, Value), ProviderError> {
    if !valid_model(model) {
        return Err(ProviderError::Bad(format!("Invalid model name '{model}'")));
    }
    let schema = req.schema.as_ref().map(sanitize_schema);
    let system = if req.system.is_empty() { JSON_INSTRUCTION.to_string() } else { format!("{}\n\n{JSON_INSTRUCTION}", req.system) };
    match provider {
        GEMINI => {
            let mut config = json!({ "maxOutputTokens": max_tokens, "responseMimeType": "application/json" });
            if let Some(s) = schema {
                config["responseJsonSchema"] = s;
            }
            Ok((
                format!("https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent"),
                vec![("x-goog-api-key".into(), key.into())],
                json!({
                    "systemInstruction": { "parts": [{ "text": system }] },
                    "contents": [{ "role": "user", "parts": [{ "text": req.user }] }],
                    "generationConfig": config
                }),
            ))
        }
        OPENAI => {
            let mut body = json!({
                "model": model,
                "messages": [{ "role": "system", "content": system }, { "role": "user", "content": req.user }],
                "max_completion_tokens": max_tokens
            });
            body["response_format"] = match schema {
                Some(s) => json!({ "type": "json_schema", "json_schema": { "name": "result", "schema": s, "strict": false } }),
                None => json!({ "type": "json_object" }),
            };
            Ok(("https://api.openai.com/v1/chat/completions".into(), vec![("authorization".into(), format!("Bearer {key}"))], body))
        }
        ANTHROPIC => {
            let mut headers = vec![("x-api-key".to_string(), key.to_string()), ("anthropic-version".to_string(), "2026-10-21".to_string())];
            let mut body = json!({
                "model": model,
                "max_tokens": max_tokens,
                "system": system,
                "messages": [{ "role": "user", "content": req.user }]
            });
            if let Some(s) = schema {
                body["output_config"] = json!({ "format": { "type": "json_schema", "schema": s } });
            }
            if ANTHROPIC_FALLBACK_MODELS.contains(&model) {
                headers.push(("anthropic-beta".into(), "server-side-fallback-2026-07-01".into()));
                body["fallbacks"] = json!("default");
            }
            Ok(("https://api.anthropic.com/v1/messages".into(), headers, body))
        }
        other => Err(ProviderError::Bad(format!("Unknown provider '{other}'"))),
    }
}

fn int_at(v: &Value, ptr: &str) -> i64 {
    v.pointer(ptr).and_then(Value::as_i64).unwrap_or(0)
}

/// Parse a successful (HTTP 2xx) provider response.
pub fn parse_response(provider: &str, body: &Value) -> Result<Reply, ProviderError> {
    match provider {
        GEMINI => {
            if let Some(reason) = body.pointer("/promptFeedback/blockReason").and_then(Value::as_str) {
                return Err(ProviderError::Refused(format!("Gemini blocked the request ({reason})")));
            }
            let candidate = body.pointer("/candidates/0").ok_or_else(|| ProviderError::Bad("Gemini returned no candidate".into()))?;
            let finish = candidate.get("finishReason").and_then(Value::as_str).unwrap_or("");
            if matches!(finish, "SAFETY" | "PROHIBITED_CONTENT" | "BLOCKLIST" | "SPII" | "RECITATION") {
                return Err(ProviderError::Refused(format!("Gemini stopped the answer ({finish})")));
            }
            let content: String = candidate
                .pointer("/content/parts")
                .and_then(Value::as_array)
                .map(|parts| parts.iter().filter(|p| p.get("thought").and_then(Value::as_bool) != Some(true)).filter_map(|p| p.get("text").and_then(Value::as_str)).collect())
                .unwrap_or_default();
            Ok(Reply {
                content,
                input_tokens: int_at(body, "/usageMetadata/promptTokenCount"),
                output_tokens: int_at(body, "/usageMetadata/candidatesTokenCount") + int_at(body, "/usageMetadata/thoughtsTokenCount"),
                truncated: finish == "MAX_TOKENS",
            })
        }
        OPENAI => {
            let message = body.pointer("/choices/0/message").ok_or_else(|| ProviderError::Bad("OpenAI returned no choice".into()))?;
            if let Some(refusal) = message.get("refusal").and_then(Value::as_str).filter(|r| !r.is_empty()) {
                return Err(ProviderError::Refused(format!("OpenAI declined: {}", refusal.chars().take(200).collect::<String>())));
            }
            Ok(Reply {
                content: message.get("content").and_then(Value::as_str).unwrap_or("").to_string(),
                input_tokens: int_at(body, "/usage/prompt_tokens"),
                output_tokens: int_at(body, "/usage/completion_tokens"),
                truncated: body.pointer("/choices/0/finish_reason").and_then(Value::as_str) == Some("length"),
            })
        }
        ANTHROPIC => {
            let stop = body.get("stop_reason").and_then(Value::as_str).unwrap_or("");
            if stop == "refusal" {
                let category = body.pointer("/stop_details/category").and_then(Value::as_str).unwrap_or("unspecified");
                return Err(ProviderError::Refused(format!("Claude declined the request ({category})")));
            }
            let content: String = body
                .get("content")
                .and_then(Value::as_array)
                .map(|blocks| blocks.iter().filter(|b| b.get("type").and_then(Value::as_str) == Some("text")).filter_map(|b| b.get("text").and_then(Value::as_str)).collect())
                .unwrap_or_default();
            Ok(Reply {
                content,
                input_tokens: int_at(body, "/usage/input_tokens") + int_at(body, "/usage/cache_read_input_tokens") + int_at(body, "/usage/cache_creation_input_tokens"),
                output_tokens: int_at(body, "/usage/output_tokens"),
                truncated: stop == "max_tokens",
            })
        }
        other => Err(ProviderError::Bad(format!("Unknown provider '{other}'"))),
    }
}

fn error_message(provider: &str, body: &str) -> String {
    let parsed: Option<Value> = serde_json::from_str(body).ok();
    let msg = parsed
        .as_ref()
        .and_then(|v| v.pointer("/error/message").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_else(|| body.chars().take(200).collect());
    format!("{}: {}", display_name(provider), msg.chars().take(300).collect::<String>())
}

/// Map an HTTP error status to a gateway error (no key or prompt in it).
pub fn status_error(provider: &str, status: u16, body: &str, retry_after: Option<Duration>) -> ProviderError {
    let msg = error_message(provider, body);
    match status {
        429 => ProviderError::RateLimited(msg, retry_after),
        401 | 403 => ProviderError::Auth(msg),
        408 => ProviderError::Timeout(msg),
        500..=599 => ProviderError::Unavailable(msg),
        _ => ProviderError::Bad(msg),
    }
}

fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("PersonalJobSearchOS/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("Failed to build AI provider client")
    })
}

/// One HTTP call (no retries; the gateway retries).
pub async fn call(provider: &str, key: &str, model: &str, req: &ChatRequest, max_tokens: u32, timeout: Duration) -> Result<Reply, ProviderError> {
    let (url, headers, body) = build_request(provider, key, model, req, max_tokens)?;
    let mut request = client().post(url).timeout(timeout).json(&body);
    for (k, v) in headers {
        request = request.header(k, v);
    }
    let response = request.send().await.map_err(|e| {
        if e.is_timeout() {
            ProviderError::Timeout(format!("{} did not answer within {} s", display_name(provider), timeout.as_secs()))
        } else {
            ProviderError::Unavailable(format!("{} is not reachable", display_name(provider)))
        }
    })?;
    let status = response.status().as_u16();
    let retry_after = response
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(|s| Duration::from_secs(s.min(60)));
    let text = response.text().await.map_err(|_| ProviderError::Unavailable(format!("{} response could not be read", display_name(provider))))?;
    if !(200..300).contains(&status) {
        return Err(status_error(provider, status, &text, retry_after));
    }
    let value: Value = serde_json::from_str(&text).map_err(|_| ProviderError::Bad(format!("{} returned invalid JSON", display_name(provider))))?;
    parse_response(provider, &value)
}

/// Connectivity test without generating anything (list-models endpoints are
/// free). Returns the model ids the key can use.
pub async fn list_models(provider: &str, key: &str) -> Result<Vec<String>, ProviderError> {
    let (url, headers): (&str, Vec<(&str, String)>) = match provider {
        GEMINI => ("https://generativelanguage.googleapis.com/v1beta/models?pageSize=1000", vec![("x-goog-api-key", key.to_string())]),
        OPENAI => ("https://api.openai.com/v1/models", vec![("authorization", format!("Bearer {key}"))]),
        ANTHROPIC => (
            "https://api.anthropic.com/v1/models?limit=1000",
            vec![("x-api-key", key.to_string()), ("anthropic-version", "2026-10-21".to_string())],
        ),
        other => return Err(ProviderError::Bad(format!("Unknown provider '{other}'"))),
    };
    let mut request = client().get(url).timeout(Duration::from_secs(20));
    for (k, v) in headers {
        request = request.header(k, v);
    }
    let response = request.send().await.map_err(|_| ProviderError::Unavailable(format!("{} is not reachable", display_name(provider))))?;
    let status = response.status().as_u16();
    let text = response.text().await.unwrap_or_default();
    if !(200..300).contains(&status) {
        return Err(status_error(provider, status, &text, None));
    }
    let value: Value = serde_json::from_str(&text).map_err(|_| ProviderError::Bad("Invalid JSON from the provider".into()))?;
    let mut ids: Vec<String> = match provider {
        GEMINI => value
            .get("models")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|m| m.get("supportedGenerationMethods").and_then(Value::as_array).is_none_or(|a| a.iter().any(|x| x == "generateContent")))
            .filter_map(|m| m.get("name").and_then(Value::as_str).map(|n| n.trim_start_matches("models/").to_string()))
            .collect(),
        _ => value.get("data").and_then(Value::as_array).into_iter().flatten().filter_map(|m| m.get("id").and_then(Value::as_str).map(str::to_string)).collect(),
    };
    ids.sort();
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body() -> Value {
        json!({
            "model": "qwen2.5:7b",
            "messages": [
                {"role": "system", "content": "Extract the job."},
                {"role": "user", "content": "Rust engineer in Pune. Contact hr@acme.example or +91 98765 43210."}
            ],
            "format": {"type": "object", "properties": {"title": {"type": "string", "maxLength": 80}, "years": {"type": "integer", "minimum": 0}}},
            "stream": false
        })
    }

    #[test]
    fn extracts_and_redacts_the_canonical_request() {
        let req = from_ollama_body(&body());
        assert_eq!(req.system, "Extract the job.");
        assert!(req.user.starts_with("Rust engineer"));
        let r = redact(&req.user);
        assert!(!r.contains("hr@acme.example") && r.contains("[email removed]"), "{r}");
        assert!(!r.contains("98765") && r.contains("[phone removed]"), "{r}");
        assert_eq!(redact("Founded 2019, 120 people"), "Founded 2019, 120 people", "short numbers stay");
        assert_eq!(redact("CTC 1800000-2400000 INR"), "CTC 1800000-2400000 INR", "salary ranges stay");
        assert_eq!(redact("Call 9876543210"), "Call [phone removed]");
    }

    #[test]
    fn schemas_are_closed_and_unconstrained() {
        let s = sanitize_schema(&from_ollama_body(&body()).schema.unwrap());
        assert_eq!(s["additionalProperties"], false);
        assert!(s.pointer("/properties/title/maxLength").is_none());
        assert!(s.pointer("/properties/years/minimum").is_none());
        let named = sanitize_schema(&json!({"type": "object", "properties": {"format": {"type": "string"}, "pattern": {"type": "string"}}}));
        assert!(named.pointer("/properties/format").is_some() && named.pointer("/properties/pattern").is_some(), "property names survive");
    }

    #[test]
    fn builds_provider_requests() {
        let req = from_ollama_body(&body());
        let (url, h, b) = build_request(GEMINI, "k", "gemini-2.5-flash", &req, 2048).unwrap();
        assert!(url.ends_with("/models/gemini-2.5-flash:generateContent"));
        assert_eq!(h[0].0, "x-goog-api-key");
        assert_eq!(b["generationConfig"]["responseMimeType"], "application/json");
        assert_eq!(b["generationConfig"]["responseJsonSchema"]["additionalProperties"], false);

        let (_, h, b) = build_request(OPENAI, "k", "some-model", &req, 2048).unwrap();
        assert_eq!(h[0].1, "Bearer k");
        assert_eq!(b["response_format"]["type"], "json_schema");
        assert_eq!(b["max_completion_tokens"], 2048);

        let (url, h, b) = build_request(ANTHROPIC, "k", "claude-opus-5-5", &req, 16000).unwrap();
        assert_eq!(url, "https://api.anthropic.com/v1/messages");
        assert!(h.iter().any(|(k, v)| k == "anthropic-version" && v == "2026-10-21"));
        assert!(h.iter().any(|(k, v)| k == "anthropic-beta" && v == "server-side-fallback-2026-07-01"));
        assert_eq!(b["fallbacks"], "default");
        assert_eq!(b["output_config"]["format"]["type"], "json_schema");
        assert!(b.get("temperature").is_none(), "API version 2026-10-21 rejects sampling parameters");

        assert!(build_request(GEMINI, "k", "../evil", &req, 10).is_err(), "model names cannot alter the URL");
    }

    #[test]
    fn parses_provider_responses() {
        let g = json!({"candidates": [{"content": {"parts": [{"text": "{\"a\":1}"}]}, "finishReason": "STOP"}],
                       "usageMetadata": {"promptTokenCount": 10, "candidatesTokenCount": 5, "thoughtsTokenCount": 2}});
        assert_eq!(parse_response(GEMINI, &g).unwrap(), Reply { content: "{\"a\":1}".into(), input_tokens: 10, output_tokens: 7, truncated: false });
        let blocked = json!({"promptFeedback": {"blockReason": "SAFETY"}});
        assert!(matches!(parse_response(GEMINI, &blocked), Err(ProviderError::Refused(_))));

        let o = json!({"choices": [{"message": {"content": "{}"}, "finish_reason": "length"}], "usage": {"prompt_tokens": 3, "completion_tokens": 4}});
        let r = parse_response(OPENAI, &o).unwrap();
        assert!(r.truncated && r.output_tokens == 4);

        let a = json!({"content": [{"type": "thinking", "thinking": ""}, {"type": "text", "text": "{\"x\":true}"}],
                       "stop_reason": "end_turn", "usage": {"input_tokens": 20, "output_tokens": 9}});
        assert_eq!(parse_response(ANTHROPIC, &a).unwrap().content, "{\"x\":true}");
        let refused = json!({"content": [], "stop_reason": "refusal", "stop_details": {"type": "refusal", "category": "cyber"}});
        assert!(matches!(parse_response(ANTHROPIC, &refused), Err(ProviderError::Refused(m)) if m.contains("cyber")));
    }

    #[test]
    fn maps_http_errors_without_leaking_secrets() {
        let e = status_error(OPENAI, 429, r#"{"error":{"message":"Rate limit reached"}}"#, Some(Duration::from_secs(3)));
        assert!(matches!(e, ProviderError::RateLimited(_, Some(_))) && e.retryable());
        assert!(matches!(status_error(ANTHROPIC, 529, "overloaded", None), ProviderError::Unavailable(_)));
        assert!(matches!(status_error(GEMINI, 403, "{}", None), ProviderError::Auth(_)));
        assert!(!status_error(GEMINI, 400, "{}", None).retryable());
    }
}
