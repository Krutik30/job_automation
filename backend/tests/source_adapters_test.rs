//! Source adapter tests against a local mock HTTP server serving fixture
//! responses. No external job websites and no database are required.

use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header::RETRY_AFTER},
    response::{IntoResponse, Response},
    routing::get,
};
use job_search_os_backend::jobs::sources::{self, SourceContext, SourceErrorKind};
use serde_json::{Value, json};

const GREENHOUSE: &str = include_str!("fixtures/greenhouse_jobs.json");
const LEVER: &str = include_str!("fixtures/lever_postings.json");
const ASHBY: &str = include_str!("fixtures/ashby_board.json");

#[derive(Clone, Default)]
struct Mock {
    flaky_calls: Arc<AtomicUsize>,
    broken_calls: Arc<AtomicUsize>,
    lever_calls: Arc<AtomicUsize>,
}

fn fixture(text: &str) -> Value {
    serde_json::from_str(text).expect("valid fixture")
}

fn status(code: StatusCode) -> Response {
    (code, Json(json!({ "error": code.as_u16() }))).into_response()
}

async fn greenhouse_board(Path(board): Path<String>) -> Response {
    match board.as_str() {
        "acme" => Json(json!({ "name": "Acme Board" })).into_response(),
        _ => status(StatusCode::NOT_FOUND),
    }
}

async fn greenhouse_jobs(State(mock): State<Mock>, Path(board): Path<String>) -> Response {
    match board.as_str() {
        "acme" => Json(fixture(GREENHOUSE)).into_response(),
        "flaky" => {
            // First call is rate limited, second succeeds.
            if mock.flaky_calls.fetch_add(1, Ordering::SeqCst) == 0 {
                let mut headers = HeaderMap::new();
                headers.insert(RETRY_AFTER, HeaderValue::from_static("0"));
                (StatusCode::TOO_MANY_REQUESTS, headers, "slow down").into_response()
            } else {
                Json(fixture(GREENHOUSE)).into_response()
            }
        }
        "broken" => {
            mock.broken_calls.fetch_add(1, Ordering::SeqCst);
            status(StatusCode::INTERNAL_SERVER_ERROR)
        }
        "private" => status(StatusCode::FORBIDDEN),
        "garbage" => (StatusCode::OK, "<html>not json</html>").into_response(),
        "wrongshape" => Json(json!({ "postings": [] })).into_response(),
        _ => status(StatusCode::NOT_FOUND),
    }
}

async fn greenhouse_job(Path((board, id)): Path<(String, String)>) -> Response {
    let data = fixture(GREENHOUSE);
    let job = data["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|j| j.get("id").map(|v| v.to_string()) == Some(id.clone()))
        .cloned();
    match (board.as_str(), job) {
        ("acme", Some(job)) => Json(job).into_response(),
        _ => status(StatusCode::NOT_FOUND),
    }
}

async fn lever_postings(
    State(mock): State<Mock>,
    Path(company): Path<String>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    mock.lever_calls.fetch_add(1, Ordering::SeqCst);
    if company != "acme" {
        return status(StatusCode::NOT_FOUND);
    }
    let all = fixture(LEVER).as_array().unwrap().clone();
    let skip: usize = params.get("skip").and_then(|v| v.parse().ok()).unwrap_or(0);
    let limit: usize = params.get("limit").and_then(|v| v.parse().ok()).unwrap_or(all.len());
    let page: Vec<Value> = all.into_iter().skip(skip).take(limit).collect();
    Json(Value::Array(page)).into_response()
}

async fn lever_posting(Path((company, id)): Path<(String, String)>) -> Response {
    let found = fixture(LEVER)
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == id.as_str())
        .cloned();
    match (company.as_str(), found) {
        ("acme", Some(p)) => Json(p).into_response(),
        _ => status(StatusCode::NOT_FOUND),
    }
}

async fn ashby_board(Path(org): Path<String>) -> Response {
    match org.as_str() {
        "acme" => Json(fixture(ASHBY)).into_response(),
        _ => status(StatusCode::NOT_FOUND),
    }
}

async fn spawn_mock() -> (String, Mock) {
    let mock = Mock::default();
    let app = Router::new()
        .route("/greenhouse/{board}", get(greenhouse_board))
        .route("/greenhouse/{board}/jobs", get(greenhouse_jobs))
        .route("/greenhouse/{board}/jobs/{id}", get(greenhouse_job))
        .route("/lever/{company}", get(lever_postings))
        .route("/lever/{company}/{id}", get(lever_posting))
        .route("/ashby/{org}", get(ashby_board))
        .with_state(mock.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (format!("http://{address}"), mock)
}

fn context(base: &str) -> SourceContext {
    SourceContext::default()
        .with_base_url("greenhouse", format!("{base}/greenhouse"))
        .with_base_url("lever", format!("{base}/lever"))
        .with_base_url("ashby", format!("{base}/ashby"))
        .with_retry_policy(2, Duration::from_millis(10), Duration::from_millis(50))
        .with_paging(100, 50, Duration::ZERO)
}

fn adapter(id: &str) -> &'static dyn sources::SourceAdapter {
    sources::adapter(id).expect("registered adapter")
}

#[tokio::test]
async fn greenhouse_board_is_collected_and_normalized() {
    let (base, _) = spawn_mock().await;
    let fetch = adapter("greenhouse").fetch_board(&context(&base), "acme").await.unwrap();

    assert_eq!(fetch.company_name.as_deref(), Some("Acme Board"));
    assert_eq!(fetch.raw_count, 5);
    assert_eq!(fetch.postings.len(), 2);
    assert_eq!(fetch.rejected.len(), 3);
    assert_eq!(fetch.postings[0].job.company, "Acme Corp");
    assert_eq!(fetch.postings[1].job.company, "Acme Board");
    assert!(fetch.postings.iter().all(|p| p.job.clone().clean().is_ok()));
}

#[tokio::test]
async fn greenhouse_single_posting() {
    let (base, _) = spawn_mock().await;
    let posting = adapter("greenhouse")
        .fetch_posting(&context(&base), "acme", "4012345")
        .await
        .unwrap();
    assert_eq!(posting.job.source_job_id.as_deref(), Some("acme:4012345"));

    let invalid = adapter("greenhouse").fetch_posting(&context(&base), "acme", "abc").await;
    assert_eq!(invalid.unwrap_err().kind, SourceErrorKind::InvalidBoard);
}

#[tokio::test]
async fn lever_board_is_paginated() {
    let (base, mock) = spawn_mock().await;
    let ctx = context(&base).with_paging(2, 50, Duration::ZERO);
    let fetch = adapter("lever").fetch_board(&ctx, "acme").await.unwrap();

    assert_eq!(fetch.pages, 2);
    assert_eq!(mock.lever_calls.load(Ordering::SeqCst), 2);
    assert_eq!(fetch.raw_count, 3);
    assert_eq!(fetch.postings.len(), 3);
    assert!(fetch.skipped.is_empty());
    assert!(fetch.postings.iter().all(|p| p.apply_url.is_some()));
}

#[tokio::test]
async fn lever_page_cap_is_reported() {
    let (base, _) = spawn_mock().await;
    let ctx = context(&base).with_paging(1, 2, Duration::ZERO);
    let fetch = adapter("lever").fetch_board(&ctx, "acme").await.unwrap();
    assert_eq!(fetch.pages, 2);
    assert_eq!(fetch.postings.len(), 2);
    assert!(fetch.warnings.iter().any(|w| w.contains("Stopped after 2 pages")));
}

#[tokio::test]
async fn lever_single_posting() {
    let (base, _) = spawn_mock().await;
    let posting = adapter("lever")
        .fetch_posting(&context(&base), "acme", "a1b2c3d4-0002")
        .await
        .unwrap();
    assert_eq!(posting.job.title, "Support Engineer (Contract)");
    assert_eq!(posting.apply_url.as_deref(), Some("https://jobs.lever.co/acme/a1b2c3d4-0002/apply"));
}

#[tokio::test]
async fn ashby_board_skips_unlisted_and_rejects_malformed() {
    let (base, _) = spawn_mock().await;
    let ctx = context(&base);
    let fetch = adapter("ashby").fetch_board(&ctx, "acme").await.unwrap();
    assert_eq!(fetch.raw_count, 4);
    assert_eq!(fetch.postings.len(), 2);
    assert_eq!(fetch.skipped.len(), 1);
    assert_eq!(fetch.rejected.len(), 1);

    let posting = adapter("ashby")
        .fetch_posting(&ctx, "acme", "5f0e1c2a-aaaa-4bbb-8ccc-000000000003")
        .await
        .unwrap();
    assert_eq!(posting.job.title, "Remote QA Engineer");

    let unlisted = adapter("ashby")
        .fetch_posting(&ctx, "acme", "5f0e1c2a-aaaa-4bbb-8ccc-000000000002")
        .await;
    assert_eq!(unlisted.unwrap_err().kind, SourceErrorKind::NotFound);
}

#[tokio::test]
async fn http_failures_are_classified() {
    let (base, mock) = spawn_mock().await;
    let ctx = context(&base);
    let gh = adapter("greenhouse");

    let missing = gh.fetch_board(&ctx, "missing").await.unwrap_err();
    assert_eq!(missing.kind, SourceErrorKind::NotFound);
    assert_eq!(missing.status, Some(404));

    let private = gh.fetch_board(&ctx, "private").await.unwrap_err();
    assert_eq!(private.kind, SourceErrorKind::AccessDenied);

    let broken = gh.fetch_board(&ctx, "broken").await.unwrap_err();
    assert_eq!(broken.kind, SourceErrorKind::Http);
    assert_eq!(broken.status, Some(500));
    // First attempt + 2 retries.
    assert_eq!(mock.broken_calls.load(Ordering::SeqCst), 3);

    let garbage = gh.fetch_board(&ctx, "garbage").await.unwrap_err();
    assert_eq!(garbage.kind, SourceErrorKind::InvalidResponse);

    let wrong = gh.fetch_board(&ctx, "wrongshape").await.unwrap_err();
    assert_eq!(wrong.kind, SourceErrorKind::InvalidResponse);

    let bad_slug = gh.fetch_board(&ctx, "../etc").await.unwrap_err();
    assert_eq!(bad_slug.kind, SourceErrorKind::InvalidBoard);
}

#[tokio::test]
async fn rate_limit_is_retried() {
    let (base, mock) = spawn_mock().await;
    let fetch = adapter("greenhouse")
        .fetch_board(&context(&base), "flaky")
        .await
        .unwrap();
    assert_eq!(mock.flaky_calls.load(Ordering::SeqCst), 2);
    assert_eq!(fetch.postings.len(), 2);
}

#[tokio::test]
async fn one_failing_source_does_not_affect_others() {
    let (base, _) = spawn_mock().await;
    let ctx = context(&base);
    let (gh, lever, ashby) = tokio::join!(
        adapter("greenhouse").fetch_board(&ctx, "broken"),
        adapter("lever").fetch_board(&ctx, "acme"),
        adapter("ashby").fetch_board(&ctx, "acme"),
    );
    assert!(gh.is_err());
    assert_eq!(lever.unwrap().postings.len(), 3);
    assert_eq!(ashby.unwrap().postings.len(), 2);
}

#[tokio::test]
async fn repeated_fetch_is_deterministic() {
    let (base, _) = spawn_mock().await;
    let ctx = context(&base);
    let first = adapter("lever").fetch_board(&ctx, "acme").await.unwrap();
    let second = adapter("lever").fetch_board(&ctx, "acme").await.unwrap();
    let hashes = |f: &sources::BoardFetch| {
        f.postings
            .iter()
            .map(|p| (p.external_id.clone(), p.content_hash.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(hashes(&first), hashes(&second));
}
