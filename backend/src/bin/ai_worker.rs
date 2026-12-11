//! Personal Job Search OS — AI worker (Milestone 5).
//!
//! Runs next to an Ollama instance (your Windows PC or the Oracle VM),
//! connects OUTBOUND to the backend API over HTTPS, claims leased Ollama
//! tasks, runs them against the local Ollama and submits the results.
//! It never opens a port and never talks to PostgreSQL.
//!
//! Configuration (environment, or a `worker.env` file next to where you
//! start it; see `backend/worker.env.example`):
//!   WORKER_API_URL      https://api.example.com   (http only for localhost)
//!   WORKER_ID           windows-pc                (must exist in the backend's AI_WORKERS)
//!   WORKER_SECRET       <secret from AI_WORKERS>
//!   WORKER_OLLAMA_URL   http://127.0.0.1:11434
//!   WORKER_MAX_CONCURRENT 1                       (tasks at once on this machine)
//!
//! Start: `cargo run --release --bin ai_worker`

use reqwest::Client;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::task::AbortHandle;
use uuid::Uuid;

const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone)]
struct Config {
    api: String,
    id: String,
    secret: String,
    ollama: String,
    max_concurrent: usize,
    poll: Duration,
    heartbeat: Duration,
}

fn env(key: &str) -> Option<String> {
    std::env::var(key).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

fn load_config() -> Result<Config, String> {
    let file = env("WORKER_ENV_FILE").unwrap_or_else(|| "worker.env".into());
    if dotenvy::from_filename(&file).is_err() {
        dotenvy::dotenv().ok();
    }
    let api = env("WORKER_API_URL").ok_or("WORKER_API_URL is required")?.trim_end_matches('/').to_string();
    let local = ["http://127.0.0.1", "http://localhost", "http://[::1]"].iter().any(|p| api.starts_with(p));
    if !api.starts_with("https://") && !local {
        return Err("WORKER_API_URL must use https:// (plain http is allowed only for localhost)".into());
    }
    Ok(Config {
        api,
        id: env("WORKER_ID").ok_or("WORKER_ID is required")?,
        secret: env("WORKER_SECRET").filter(|s| s.len() >= 32).ok_or("WORKER_SECRET (32+ characters) is required")?,
        ollama: env("WORKER_OLLAMA_URL").unwrap_or_else(|| "http://127.0.0.1:11434".into()).trim_end_matches('/').to_string(),
        max_concurrent: env("WORKER_MAX_CONCURRENT").and_then(|v| v.parse().ok()).unwrap_or(1usize).clamp(1, 16),
        poll: Duration::from_secs(env("WORKER_POLL_SECONDS").and_then(|v| v.parse().ok()).unwrap_or(3u64).clamp(1, 60)),
        heartbeat: Duration::from_secs(15),
    })
}

#[derive(Debug, Deserialize)]
struct Claimed {
    id: Uuid,
    lease_token: Uuid,
    payload: Value,
    timeout_secs: u64,
}

#[derive(Debug, Deserialize, Default)]
struct HeartbeatReply {
    enabled: bool,
    paused: bool,
    #[serde(default)]
    revoked: Vec<Uuid>,
}

struct Shared {
    cfg: Config,
    http: Client,
    ollama: Client,
    running: Mutex<HashMap<Uuid, (Uuid, AbortHandle)>>,
    active: AtomicUsize,
    accepting: AtomicBool,
    allowed: AtomicBool,
}

impl Shared {
    fn api(&self, path: &str) -> reqwest::RequestBuilder {
        self.http
            .post(format!("{}/api/v1/worker{path}", self.cfg.api))
            .bearer_auth(&self.cfg.secret)
            .header("x-worker-id", &self.cfg.id)
    }
}

/// Model names and version from the local Ollama (empty when it is down).
async fn ollama_info(s: &Shared) -> (Vec<String>, Option<String>, Option<String>) {
    let models = match s.ollama.get(format!("{}/api/tags", s.cfg.ollama)).timeout(Duration::from_secs(5)).send().await {
        Ok(r) => r.json::<Value>().await.ok().and_then(|v| {
            v.get("models").and_then(Value::as_array).map(|m| {
                m.iter().filter_map(|x| x.get("name").and_then(Value::as_str).map(str::to_string)).collect::<Vec<_>>()
            })
        }),
        Err(_) => None,
    };
    let version = match s.ollama.get(format!("{}/api/version", s.cfg.ollama)).timeout(Duration::from_secs(5)).send().await {
        Ok(r) => r.json::<Value>().await.ok().and_then(|v| v.get("version").and_then(Value::as_str).map(str::to_string)),
        Err(_) => None,
    };
    match models {
        Some(m) => (m, version, None),
        None => (Vec::new(), None, Some(format!("Local Ollama is not reachable at {}", s.cfg.ollama))),
    }
}

async fn heartbeat_loop(s: Arc<Shared>) {
    loop {
        let (models, ollama_version, problem) = ollama_info(&s).await;
        let running: Vec<Uuid> = s.running.lock().map(|r| r.keys().copied().collect()).unwrap_or_default();
        let body = json!({
            "models": models, "ollama_version": ollama_version, "worker_version": VERSION,
            "status_message": problem, "running": running,
        });
        match s.api("/heartbeat").json(&body).timeout(Duration::from_secs(20)).send().await {
            Ok(r) if r.status().is_success() => {
                let reply: HeartbeatReply = r.json().await.unwrap_or_default();
                s.allowed.store(reply.enabled && !reply.paused && problem.is_none(), Ordering::SeqCst);
                // Leases the backend no longer grants us: stop that work.
                if let Ok(mut map) = s.running.lock() {
                    for id in reply.revoked {
                        if let Some((_, handle)) = map.remove(&id) {
                            handle.abort();
                            s.active.fetch_sub(1, Ordering::SeqCst);
                            eprintln!("Task {id}: lease revoked, stopped");
                        }
                    }
                }
            }
            Ok(r) => {
                s.allowed.store(false, Ordering::SeqCst);
                eprintln!("Heartbeat rejected: HTTP {}", r.status());
            }
            Err(e) => {
                s.allowed.store(false, Ordering::SeqCst);
                eprintln!("Heartbeat failed: {}", e.without_url());
            }
        }
        tokio::time::sleep(s.cfg.heartbeat).await;
    }
}

/// Run one task against the local Ollama and submit the outcome.
async fn execute(s: Arc<Shared>, task: Claimed) {
    let outcome = match s
        .ollama
        .post(format!("{}/api/chat", s.cfg.ollama))
        .timeout(Duration::from_secs(task.timeout_secs))
        .json(&task.payload)
        .send()
        .await
    {
        Ok(response) => {
            let code = response.status().as_u16();
            match response.json::<Value>().await {
                Ok(body) => json!({ "lease_token": task.lease_token, "ok": true, "status_code": code, "response": body }),
                Err(e) => json!({ "lease_token": task.lease_token, "ok": false, "retryable": false,
                                  "error": format!("Ollama returned HTTP {code} with an unreadable body: {}", e.without_url()) }),
            }
        }
        Err(e) => {
            let error = if e.is_timeout() {
                format!("Ollama did not answer within {} s", task.timeout_secs)
            } else {
                format!("Local Ollama request failed: {}", e.without_url())
            };
            json!({ "lease_token": task.lease_token, "ok": false, "retryable": true, "error": error })
        }
    };
    // Idempotent submission: retry transient network failures.
    for attempt in 0..5u32 {
        match s.api(&format!("/tasks/{}/result", task.id)).json(&outcome).timeout(Duration::from_secs(30)).send().await {
            Ok(r) if r.status().is_success() || r.status().as_u16() == 409 => break,
            Ok(r) => eprintln!("Task {}: result rejected (HTTP {})", task.id, r.status()),
            Err(e) => eprintln!("Task {}: submit failed: {}", task.id, e.without_url()),
        }
        tokio::time::sleep(Duration::from_secs(2u64.pow(attempt))).await;
    }
    if let Ok(mut map) = s.running.lock()
        && map.remove(&task.id).is_some()
    {
        s.active.fetch_sub(1, Ordering::SeqCst);
    }
}

async fn claim_loop(s: Arc<Shared>) {
    loop {
        tokio::time::sleep(s.cfg.poll).await;
        if !s.accepting.load(Ordering::SeqCst) || !s.allowed.load(Ordering::SeqCst) {
            continue;
        }
        let free = s.cfg.max_concurrent.saturating_sub(s.active.load(Ordering::SeqCst));
        if free == 0 {
            continue;
        }
        let tasks: Vec<Claimed> = match s.api("/claim").json(&json!({ "max": free })).timeout(Duration::from_secs(20)).send().await {
            Ok(r) if r.status().is_success() => r.json().await.unwrap_or_default(),
            Ok(r) => {
                eprintln!("Claim rejected: HTTP {}", r.status());
                continue;
            }
            Err(e) => {
                eprintln!("Claim failed: {}", e.without_url());
                continue;
            }
        };
        for task in tasks {
            let (id, token) = (task.id, task.lease_token);
            println!("Task {id}: running");
            s.active.fetch_add(1, Ordering::SeqCst);
            let handle = tokio::spawn(execute(s.clone(), task));
            if let Ok(mut map) = s.running.lock() {
                map.insert(id, (token, handle.abort_handle()));
            }
        }
    }
}

#[tokio::main]
async fn main() {
    let cfg = match load_config() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("Configuration error: {e}");
            std::process::exit(2);
        }
    };
    let http = Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .user_agent(format!("job-search-os-ai-worker/{VERSION}"))
        .build()
        .expect("HTTP client");
    let ollama = Client::builder().connect_timeout(Duration::from_secs(5)).build().expect("Ollama client");
    println!("AI worker '{}' → {} (Ollama {}, up to {} task(s) at once)", cfg.id, cfg.api, cfg.ollama, cfg.max_concurrent);
    let shared = Arc::new(Shared {
        cfg,
        http,
        ollama,
        running: Mutex::new(HashMap::new()),
        active: AtomicUsize::new(0),
        accepting: AtomicBool::new(true),
        allowed: AtomicBool::new(false),
    });
    tokio::spawn(heartbeat_loop(shared.clone()));
    tokio::spawn(claim_loop(shared.clone()));

    wait_for_shutdown().await;
    println!("Stopping: no new tasks; waiting up to 30 s for running ones…");
    shared.accepting.store(false, Ordering::SeqCst);
    for _ in 0..30 {
        if shared.active.load(Ordering::SeqCst) == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    // Hand unfinished tasks back so another worker can run them now
    // instead of waiting for the lease to expire.
    let leftover: Vec<(Uuid, Uuid, AbortHandle)> = shared
        .running
        .lock()
        .map(|mut m| m.drain().map(|(id, (token, h))| (id, token, h)).collect())
        .unwrap_or_default();
    for (id, token, handle) in leftover {
        handle.abort();
        let _ = shared.api(&format!("/tasks/{id}/release")).json(&json!({ "lease_token": token })).timeout(Duration::from_secs(10)).send().await;
        println!("Task {id}: released");
    }
}

/// Ctrl+C (Windows/terminal) or SIGTERM (systemd on Oracle).
async fn wait_for_shutdown() {
    #[cfg(unix)]
    {
        if let Ok(mut term) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {},
                _ = term.recv() => {},
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}
