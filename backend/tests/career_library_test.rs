//! Career Library: achievements ⇄ contributions sync, tracks and tags as
//! references (never copies), duplicate-free tags, variant approval checks
//! and isolation between users. Needs `DATABASE_URL`; skipped when unset.
//! No AI or network calls. Written with the feature; not executed as part of it.

mod common;

use axum::http::StatusCode;
use common::{TestUser, json, remove, request, send, user};
use serde_json::{Value, json};

async fn call(app: &axum::Router, who: &TestUser, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let response = send(app, request(Some(who), method, uri, body, method != "GET")).await;
    let status = response.status();
    (status, json(response).await)
}

fn contributions_of(lib: &Value, experience: &str) -> Vec<Value> {
    lib["contributions"].as_array().unwrap().iter().filter(|c| c["experience_id"] == experience).cloned().collect()
}

#[tokio::test]
async fn library_references_records_and_stays_private() {
    let Some(pool) = common::db().await else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let app = common::app(&pool);
    let a = user(&pool, "user").await;
    let b = user(&pool, "user").await;
    assert!(call(&app, &a, "POST", "/api/v1/profile", Some(json!({ "full_name": "Asha Test" }))).await.0.is_success());

    // Achievement lines become contributions of the employment.
    let (status, exp) = call(&app, &a, "POST", "/api/v1/experiences", Some(json!({
        "company_name": "MedCo", "job_title": "Engineer", "achievements": ["Built REST APIs for EMR data", "Migrated 2 databases to PostgreSQL"]
    }))).await;
    assert!(status.is_success(), "{exp}");
    let exp_id = exp["id"].as_str().unwrap().to_string();
    let (_, lib) = call(&app, &a, "GET", "/api/v1/library", None).await;
    let cs = contributions_of(&lib, &exp_id);
    assert_eq!(cs.len(), 2);
    let migrate = cs.iter().find(|c| c["text"].as_str().unwrap().starts_with("Migrated")).unwrap()["id"].as_str().unwrap().to_string();

    // An update without `achievements` keeps them (partial update).
    let (status, _) = call(&app, &a, "PUT", &format!("/api/v1/experiences/{exp_id}"), Some(json!({ "company_name": "MedCo", "job_title": "Senior Engineer" }))).await;
    assert!(status.is_success());
    let (_, lib) = call(&app, &a, "GET", "/api/v1/library", None).await;
    assert_eq!(contributions_of(&lib, &exp_id).len(), 2);

    // A contribution added in the library appears in achievements.
    let (status, _) = call(&app, &a, "POST", "/api/v1/library/contributions", Some(json!({ "experience_id": exp_id, "text": "Automated nightly ETL jobs" }))).await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, exps) = call(&app, &a, "GET", "/api/v1/experiences", None).await;
    assert_eq!(exps[0]["achievements"].as_array().unwrap().len(), 3);
    let (status, _) = call(&app, &a, "POST", "/api/v1/library/contributions", Some(json!({ "experience_id": exp_id, "text": "Automated nightly ETL jobs" }))).await;
    assert_eq!(status, StatusCode::CONFLICT, "no duplicate contribution");

    // Tracks and tags reference the contribution; tags are not duplicated.
    let (_, track) = call(&app, &a, "POST", "/api/v1/library/tracks", Some(json!({ "name": "Data Engineering", "is_default": true }))).await;
    let track_id = track["id"].as_str().unwrap().to_string();
    let item = format!("/api/v1/library/tracks/{track_id}/items/contribution/{migrate}");
    assert_eq!(call(&app, &a, "PUT", &item, Some(json!({ "relevance": "secondary" }))).await.0, StatusCode::NO_CONTENT);
    let (_, t1) = call(&app, &a, "POST", "/api/v1/library/tags", Some(json!({ "category": "technical_skill", "name": "PostgreSQL" }))).await;
    let (_, t2) = call(&app, &a, "POST", "/api/v1/library/tags", Some(json!({ "category": "technical_skill", "name": "postgresql" }))).await;
    assert_eq!(t1["id"], t2["id"]);
    let tag_link = format!("/api/v1/library/tags/{}/links/contribution/{migrate}", t1["id"].as_str().unwrap());
    assert_eq!(call(&app, &a, "PUT", &tag_link, None).await.0, StatusCode::NO_CONTENT);

    // Another user cannot see or reference A's records.
    let (_, lib_b) = call(&app, &b, "GET", "/api/v1/library", None).await;
    assert!(lib_b["contributions"].as_array().unwrap().is_empty());
    let (_, track_b) = call(&app, &b, "POST", "/api/v1/library/tracks", Some(json!({ "name": "Data Engineering" }))).await;
    let foreign = format!("/api/v1/library/tracks/{}/items/contribution/{migrate}", track_b["id"].as_str().unwrap());
    assert_eq!(call(&app, &b, "PUT", &foreign, Some(json!({}))).await.0, StatusCode::NOT_FOUND);
    assert_eq!(call(&app, &b, "PUT", &format!("/api/v1/library/contributions/{migrate}"), Some(json!({ "text": "x" }))).await.0, StatusCode::NOT_FOUND);

    // Variants: new numbers cannot be approved; a faithful wording can.
    let variants = format!("/api/v1/library/contributions/{migrate}/variants");
    let (status, _) = call(&app, &a, "POST", &variants, Some(json!({ "angle": "Data", "text": "Migrated 5 databases to PostgreSQL", "approve": true }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, v) = call(&app, &a, "POST", &variants, Some(json!({ "angle": "Data", "text": "Moved 2 production databases to PostgreSQL" }))).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(v["status"], "draft");
    let (_, v) = call(&app, &a, "POST", &format!("/api/v1/library/variants/{}/approve", v["id"].as_str().unwrap()), None).await;
    assert_eq!(v["status"], "approved");
    // Changing the original sends approved wordings back to draft.
    call(&app, &a, "PUT", &format!("/api/v1/library/contributions/{migrate}"), Some(json!({ "text": "Migrated 2 databases to PostgreSQL 16" }))).await;
    let (_, lib) = call(&app, &a, "GET", "/api/v1/library", None).await;
    assert_eq!(lib["variants"][0]["status"], "draft");

    // Removing a line in the profile form archives (keeps) the contribution.
    call(&app, &a, "PUT", &format!("/api/v1/experiences/{exp_id}"), Some(json!({
        "company_name": "MedCo", "job_title": "Senior Engineer", "achievements": ["Built REST APIs for EMR data"]
    }))).await;
    let (_, lib) = call(&app, &a, "GET", "/api/v1/library", None).await;
    let archived = contributions_of(&lib, &exp_id).into_iter().filter(|c| !c["archived_at"].is_null()).count();
    assert_eq!(archived, 2);

    // Deleting the track removes only the grouping.
    assert_eq!(call(&app, &a, "DELETE", &format!("/api/v1/library/tracks/{track_id}"), None).await.0, StatusCode::NO_CONTENT);
    let (_, lib) = call(&app, &a, "GET", "/api/v1/library", None).await;
    assert_eq!(contributions_of(&lib, &exp_id).len(), 3);
    assert!(lib["track_items"].as_array().unwrap().is_empty());

    remove(&pool, a.id).await;
    remove(&pool, b.id).await;
}
