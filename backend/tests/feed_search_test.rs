//! Search engine fetch-layer tests: all free feeds fetched concurrently from a
//! local mock server serving fixture files. No external websites and no
//! database are required.
//!
//! NOTE: the fixtures are hand-written in the shape the adapters expect; they
//! are not captured live responses, so these tests do not prove that the real
//! provider formats are unchanged. Use the live search (see docs) for that.

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Json, Router,
    extract::{RawQuery, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use job_search_os_backend::jobs::{
    search::{self, SearchPreferences},
    sources::{SourceContext, SourceErrorKind},
};
use serde_json::Value;

const REMOTIVE: &str = include_str!("fixtures/remotive.json");
const JOBICY: &str = include_str!("fixtures/jobicy.json");
const REMOTEOK: &str = include_str!("fixtures/remoteok.json");

#[derive(Clone, Default)]
struct Calls(Arc<Mutex<Vec<String>>>);

impl Calls {
    fn record(&self, path: &str, query: Option<String>) {
        self.0
            .lock()
            .unwrap()
            .push(format!("{path}?{}", query.unwrap_or_default()));
    }

    fn for_path(&self, path: &str) -> Vec<String> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter(|c| c.starts_with(&format!("{path}?")))
            .cloned()
            .collect()
    }
}

fn fixture(text: &str) -> Json<Value> {
    Json(serde_json::from_str(text).expect("valid fixture"))
}

async fn remotive(State(calls): State<Calls>, RawQuery(q): RawQuery) -> Response {
    calls.record("/remotive", q);
    fixture(REMOTIVE).into_response()
}

async fn jobicy(State(calls): State<Calls>, RawQuery(q): RawQuery) -> Response {
    calls.record("/jobicy", q);
    fixture(JOBICY).into_response()
}

async fn remoteok(State(calls): State<Calls>, RawQuery(q): RawQuery) -> Response {
    calls.record("/remoteok", q);
    fixture(REMOTEOK).into_response()
}

async fn broken(State(calls): State<Calls>) -> Response {
    calls.record("/broken", None);
    (StatusCode::SERVICE_UNAVAILABLE, "down").into_response()
}

async fn spawn_mock() -> (String, Calls) {
    let calls = Calls::default();
    let app = Router::new()
        .route("/remotive", get(remotive))
        .route("/jobicy", get(jobicy))
        .route("/remoteok", get(remoteok))
        .route("/broken", get(broken))
        .with_state(calls.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (format!("http://{address}"), calls)
}

fn context(base: &str, remoteok_path: &str) -> SourceContext {
    SourceContext::default()
        .with_base_url("remotive", format!("{base}/remotive"))
        .with_base_url("jobicy", format!("{base}/jobicy"))
        .with_base_url("remoteok", format!("{base}{remoteok_path}"))
        .with_retry_policy(0, Duration::from_millis(10), Duration::from_millis(20))
}

fn prefs(keywords: &[&str]) -> SearchPreferences {
    SearchPreferences {
        keywords: keywords.iter().map(|k| k.to_string()).collect(),
        ..Default::default()
    }
}

#[tokio::test]
async fn all_feeds_are_fetched_with_server_side_keyword_search() {
    let (base, calls) = spawn_mock().await;
    let results = search::fetch_sources(&context(&base, "/remoteok"), &prefs(&["rust"])).await;

    let ids: Vec<&str> = results.iter().map(|r| r.source.as_str()).collect();
    assert_eq!(ids, vec!["remotive", "jobicy", "remoteok"]);

    let remotive = results[0].result.as_ref().expect("remotive ok");
    assert_eq!(remotive.fetch.postings.len(), 2);
    assert_eq!(remotive.fetch.rejected.len(), 1);
    assert!(remotive.server_filtered);

    let jobicy = results[1].result.as_ref().expect("jobicy ok");
    assert_eq!(jobicy.fetch.postings.len(), 2);
    assert!(jobicy.server_filtered);

    let remoteok = results[2].result.as_ref().expect("remoteok ok");
    assert_eq!(remoteok.fetch.postings.len(), 2);
    assert!(!remoteok.server_filtered, "Remote OK is filtered locally");

    assert_eq!(calls.for_path("/remotive"), vec!["/remotive?limit=50&search=rust"]);
    assert_eq!(calls.for_path("/jobicy"), vec!["/jobicy?count=50&tag=rust"]);

    // Every accepted posting keeps its original URL and source attribution.
    for item in &results {
        for posting in &item.result.as_ref().unwrap().fetch.postings {
            assert!(posting.job.job_url.as_deref().is_some_and(|u| u.starts_with("https://")));
            assert_eq!(posting.job.source.as_deref(), Some(item.source.as_str()));
            assert!(posting.metadata.get("attribution").is_some());
            assert!(posting.job.clone().clean().is_ok());
        }
    }
}

#[tokio::test]
async fn one_failing_feed_does_not_stop_the_others() {
    let (base, _) = spawn_mock().await;
    let results = search::fetch_sources(&context(&base, "/broken"), &prefs(&[])).await;

    assert_eq!(results.len(), 3);
    assert!(results[0].result.is_ok());
    assert!(results[1].result.is_ok());
    let error = results[2].result.as_ref().expect_err("remoteok should fail");
    assert_eq!(error.kind, SourceErrorKind::Http);
    assert_eq!(error.status, Some(503));
}

#[tokio::test]
async fn several_keywords_issue_one_request_each_and_merge() {
    let (base, calls) = spawn_mock().await;
    let results = search::fetch_sources(&context(&base, "/remoteok"), &prefs(&["Rust", "go"])).await;

    let remotive = results[0].result.as_ref().unwrap();
    assert_eq!(remotive.requests, 2);
    // The mock returns the same jobs for both keywords: merged without repeats.
    assert_eq!(remotive.fetch.postings.len(), 2);
    assert_eq!(remotive.fetch.raw_count, 6);
    assert_eq!(
        calls.for_path("/remotive"),
        vec!["/remotive?limit=50&search=rust", "/remotive?limit=50&search=go"]
    );
}

#[tokio::test]
async fn many_keywords_fall_back_to_one_unfiltered_request() {
    let (base, calls) = spawn_mock().await;
    let results =
        search::fetch_sources(&context(&base, "/remoteok"), &prefs(&["rust", "go", "java", "python"])).await;

    let remotive = results[0].result.as_ref().unwrap();
    assert_eq!(remotive.requests, 1);
    assert!(!remotive.server_filtered);
    assert_eq!(calls.for_path("/remotive"), vec!["/remotive?limit=50"]);
}

#[tokio::test]
async fn disabled_sources_are_not_called() {
    let (base, calls) = spawn_mock().await;
    let prefs = SearchPreferences {
        enabled_sources: vec!["jobicy".into()],
        ..Default::default()
    };
    let results = search::fetch_sources(&context(&base, "/remoteok"), &prefs).await;
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].source, "jobicy");
    assert!(calls.for_path("/remotive").is_empty());
    assert!(calls.for_path("/remoteok").is_empty());
}
