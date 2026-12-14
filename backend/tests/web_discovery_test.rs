//! Internet discovery: shared registry semantics and the dashboard API.
//! Needs `DATABASE_URL`; skipped when it is not set. No network access.
//! Written with the feature; not executed as part of it.

mod common;

use axum::http::StatusCode;
use common::{json, remove, request, send, user};
use job_search_os_backend::jobs::web::registry;
use uuid::Uuid;

#[tokio::test]
async fn registry_is_shared_but_synced_per_user() {
    let Some(pool) = common::db().await else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let a = user(&pool, "user").await;
    let b = user(&pool, "user").await;
    let board = format!("zz-test-{}", Uuid::new_v4().simple());

    assert!(registry::register(&pool, "ats_board", "greenhouse", &board, None, "web_search").await.unwrap());
    assert!(!registry::register(&pool, "ats_board", "greenhouse", &board.to_uppercase(), None, "web_search").await.unwrap(), "case-insensitive, idempotent");

    // Named boards come first.
    let first = vec![("greenhouse".to_string(), board.clone())];
    let due_a = registry::due(&pool, a.id, "ats_board", &first, 1).await.unwrap();
    assert_eq!(due_a[0].identifier, board);

    // After A's run synced it, it is not due for A (6 h) but still due for B.
    registry::mark_synced(&pool, a.id, due_a[0].id).await;
    let again_a = registry::due(&pool, a.id, "ats_board", &first, 500).await.unwrap();
    assert!(again_a.iter().all(|t| t.identifier != board));
    let due_b = registry::due(&pool, b.id, "ats_board", &first, 1).await.unwrap();
    assert_eq!(due_b[0].identifier, board);

    // A blocked board (404/403) is never due again automatically.
    registry::record(&pool, due_b[0].id, Err("HTTP 404"), true).await;
    let blocked = registry::due(&pool, b.id, "ats_board", &first, 500).await.unwrap();
    assert!(blocked.iter().all(|t| t.identifier != board));

    sqlx::query("DELETE FROM discovery_targets WHERE identifier = $1").bind(&board).execute(&pool).await.unwrap();
    remove(&pool, a.id).await;
    remove(&pool, b.id).await;
}

#[tokio::test]
async fn dashboard_reports_active_methods_for_the_caller() {
    let Some(pool) = common::db().await else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let app = common::app(&pool);
    let u = user(&pool, "user").await;
    let response = send(&app, request(Some(&u), "GET", "/api/v1/discovery/dashboard", None, false)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = json(response).await;
    let layers: Vec<&str> = body["layers"].as_array().unwrap().iter().filter_map(|l| l["id"].as_str()).collect();
    assert_eq!(layers, vec!["web_search", "ats_boards", "career_pages"]);
    assert_eq!(body["runs_considered"], 0, "a new user sees only their own (empty) history");
    assert_eq!(send(&app, request(None, "GET", "/api/v1/discovery/dashboard", None, false)).await.status(), StatusCode::UNAUTHORIZED);
    remove(&pool, u.id).await;
}
