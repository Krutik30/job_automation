use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use job_search_os_backend::{config::AppConfig, create_router, state::AppState};
use tower::ServiceExt;

#[tokio::test]
async fn health_endpoint_returns_success() {
    dotenvy::dotenv().ok();

    let config = AppConfig {
        app_name: "Test Application".to_string(),
        host: "127.0.0.1".to_string(),
        port: 3000,
        environment: "test".to_string(),
    };

    let database_url = std::env::var("DATABASE_URL")
        .expect("DATABASE_URL must be configured to run this integration test");

    let db = sqlx::PgPool::connect(&database_url)
        .await
        .expect("Database connection failed");

    let state = AppState::new(config, db);
    let app = create_router(state);

    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/v1/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
}
