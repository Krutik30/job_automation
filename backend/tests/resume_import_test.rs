//! Resume import / career-profile onboarding: upload, basic (no-AI)
//! extraction, review, approval, explicit replace confirmation,
//! traceability, original-file download and ownership. Needs
//! `DATABASE_URL`; skipped when it is not set. Uses basic extraction only, so
//! no AI model and no network call is involved.
//! Written with the feature; not executed as part of it.

mod common;

use axum::http::StatusCode;
use common::{json, remove, request, send, user};
use serde_json::{Value, json};

const RESUME: &str = "Ravi Kumar\nBackend Engineer\nravi.kumar@example.com | +91 98765 43210\n\n\
Summary\nBackend engineer with 6 years building payment systems.\n\n\
Experience\nSenior Software Engineer at PayCo, Bengaluru   Apr 2021 – Present\n• Reduced p99 latency by 40%\n\n\
Skills\nLanguages: Rust, Go\n";

fn b64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |acc, (i, b)| acc | (u32::from(*b) << (16 - 8 * i)));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(T[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn keys(view: &Value, kind: &str) -> Vec<String> {
    view["proposals"].as_array().unwrap().iter().filter(|p| p["kind"] == kind).map(|p| p["key"].as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn onboarding_from_resume_is_reviewed_traced_and_private() {
    let Some(pool) = common::db().await else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let app = common::app(&pool);
    let owner = user(&pool, "user").await;
    let other = user(&pool, "user").await;

    // Upload a plain-text resume file; the stored type comes from the content.
    let body = json!({ "file_name": "cv.txt", "content_type": "application/pdf", "data_base64": b64(RESUME.as_bytes()) });
    let response = send(&app, request(Some(&owner), "POST", "/api/v1/resume/imports", Some(body), true)).await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let view = json(response).await;
    let id = view["id"].as_str().unwrap().to_string();
    assert_eq!(view["has_file"], true);
    assert_eq!(view["content_type"], "text/plain; charset=utf-8");

    // Nobody else can read, extract, download or delete it.
    for (method, uri) in [
        ("GET", format!("/api/v1/resume/imports/{id}")),
        ("GET", format!("/api/v1/resume/imports/{id}/file")),
        ("POST", format!("/api/v1/resume/imports/{id}/extract?mode=basic")),
        ("DELETE", format!("/api/v1/resume/imports/{id}/file")),
        ("DELETE", format!("/api/v1/resume/imports/{id}")),
    ] {
        let status = send(&app, request(Some(&other), method, &uri, None, method != "GET")).await.status();
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {uri}");
    }

    // Download: attachment, detected type, nosniff.
    let response = send(&app, request(Some(&owner), "GET", &format!("/api/v1/resume/imports/{id}/file"), None, false)).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["x-content-type-options"], "nosniff");
    assert!(response.headers()["content-disposition"].to_str().unwrap().starts_with("attachment;"));

    // Basic extraction (no AI): everything is marked for review.
    let response = send(&app, request(Some(&owner), "POST", &format!("/api/v1/resume/imports/{id}/extract?mode=basic"), None, true)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let view = json(response).await;
    assert_eq!(view["extraction_method"], "basic");
    assert!(view["proposals"].as_array().unwrap().iter().all(|p| p["uncertain"] == true && p["status"] == "pending"));
    let profile = keys(&view, "profile");
    let experience = keys(&view, "experience");
    let skills = keys(&view, "skill");
    assert_eq!(profile.len(), 1);
    assert_eq!(experience.len(), 1);
    assert!(skills.len() >= 2);

    // Approve personal details (creates the profile), the job (with an
    // edit) and one skill; reject another skill.
    let apply = json!({
        "keys": [profile[0], experience[0], skills[0]],
        "edits": { experience[0].clone(): { "employment_type": "Full-time" } },
        "reject": [skills[1]],
    });
    let response = send(&app, request(Some(&owner), "POST", &format!("/api/v1/resume/imports/{id}/apply"), Some(apply.clone()), true)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let result = json(response).await;
    assert_eq!(result["inserted"].as_array().unwrap().len(), 3, "{result}");
    let statuses: Vec<&str> = result["import"]["proposals"].as_array().unwrap().iter().filter_map(|p| p["status"].as_str()).collect();
    assert_eq!(statuses.iter().filter(|s| **s == "added").count(), 3);
    assert_eq!(statuses.iter().filter(|s| **s == "rejected").count(), 1);
    let employment_type = sqlx::query_scalar::<_, Option<String>>(
        "SELECT w.employment_type FROM work_experiences w JOIN user_profiles p ON p.id = w.profile_id WHERE p.user_id = $1",
    )
    .bind(owner.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(employment_type.as_deref(), Some("Full-time"));
    let traced = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM resume_import_records WHERE user_id = $1")
        .bind(owner.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(traced, 3);

    // A second submit of the same approval adds nothing (no duplicates).
    let response = send(&app, request(Some(&owner), "POST", &format!("/api/v1/resume/imports/{id}/apply"), Some(apply), true)).await;
    assert_eq!(json(response).await["inserted"].as_array().unwrap().len(), 0);

    // Re-extracting keeps decisions; the job is now a duplicate. Replacing it
    // requires explicit confirmation.
    let view = json(send(&app, request(Some(&owner), "POST", &format!("/api/v1/resume/imports/{id}/extract?mode=basic"), None, true)).await).await;
    assert!(view["proposals"].as_array().unwrap().iter().any(|p| p["status"] == "added"));
    let replace = json!({ "keys": [experience[0]], "replace": [experience[0]] });
    let status = send(&app, request(Some(&owner), "POST", &format!("/api/v1/resume/imports/{id}/apply"), Some(replace), true)).await.status();
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Delete only the original file: text and review stay.
    let response = send(&app, request(Some(&owner), "DELETE", &format!("/api/v1/resume/imports/{id}/file"), None, true)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let view = json(response).await;
    assert_eq!(view["has_file"], false);
    assert!(view["original_text"].as_str().unwrap().contains("PayCo"));
    let status = send(&app, request(Some(&owner), "GET", &format!("/api/v1/resume/imports/{id}/file"), None, false)).await.status();
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Delete the import: traceability goes with it, profile records stay.
    let status = send(&app, request(Some(&owner), "DELETE", &format!("/api/v1/resume/imports/{id}"), None, true)).await.status();
    assert_eq!(status, StatusCode::NO_CONTENT);
    let traced = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM resume_import_records WHERE user_id = $1")
        .bind(owner.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(traced, 0);
    let jobs = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM work_experiences w JOIN user_profiles p ON p.id = w.profile_id WHERE p.user_id = $1",
    )
    .bind(owner.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(jobs, 1);

    remove(&pool, owner.id).await;
    remove(&pool, other.id).await;
}

#[tokio::test]
async fn uploads_are_validated_by_content() {
    let Some(pool) = common::db().await else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let app = common::app(&pool);
    let owner = user(&pool, "user").await;
    for (name, bytes) in [("cv.pdf", b"this is not a pdf at all".as_slice()), ("cv.doc", b"\xD0\xCF\x11\xE0legacy".as_slice())] {
        let body = json!({ "file_name": name, "data_base64": b64(bytes) });
        let status = send(&app, request(Some(&owner), "POST", "/api/v1/resume/imports", Some(body), true)).await.status();
        assert_eq!(status, StatusCode::BAD_REQUEST, "{name}");
    }
    remove(&pool, owner.id).await;
}
