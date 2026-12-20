//! Resume Store (docs/architecture/RESUME_STORE.md): persistence, exact
//! artifact retrieval, immutability, ownership, application deletion,
//! checksum verification and missing artifacts. Skipped without
//! `DATABASE_URL`. Uses the configured FILE_STORAGE backend (database by
//! default). No AI, no network.

mod common;

use axum::http::StatusCode;
use common::{app, db, json, remove, request, send, user};
use job_search_os_backend::{
    resume::library,
    storage::{self, object},
};
use serde_json::{Value, json};
use uuid::Uuid;

fn content(name: &str) -> Value {
    json!({
        "header": {"name": name, "email": null, "phone": null, "location": "Pune", "links": []},
        "headline": {"id": "h", "text": "Backend Engineer", "status": "verified"},
        "summary": [{"id": "s1", "text": "Builds payment services in Rust.", "status": "verified"}],
        "skills": [], "experience": [], "projects": [], "education": [], "certifications": []
    })
}

async fn version(pool: &sqlx::PgPool, owner: Uuid, job: Option<Uuid>, status: &str) -> Uuid {
    sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO resume_versions (job_id, job_title, job_company, version_number, content, status, user_id, approved_at)
         VALUES ($1, 'Backend Engineer', 'Store Co', 1, $2, $3, $4, CASE WHEN $3 = 'approved' THEN NOW() END) RETURNING id",
    )
    .bind(job)
    .bind(content("Asha Rao"))
    .bind(status)
    .bind(owner)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn job(pool: &sqlx::PgPool, owner: Uuid) -> Uuid {
    sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO jobs (company, title, source, source_job_id, fingerprint, description, user_id)
         VALUES ('Store Co', 'Backend Engineer', 'store-test', $1, 'store co|backend engineer', 'Rust services', $2) RETURNING id",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(owner)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn bytes(app: &axum::Router, who: &common::TestUser, uri: &str) -> (StatusCode, Vec<u8>, Option<String>) {
    let response = send(app, request(Some(who), "GET", uri, None, false)).await;
    let status = response.status();
    let id = response.headers().get("x-resume-artifact-id").and_then(|v| v.to_str().ok()).map(str::to_string);
    let body = axum::body::to_bytes(response.into_body(), 20 * 1024 * 1024).await.unwrap().to_vec();
    (status, body, id)
}

#[tokio::test]
async fn exports_are_saved_once_and_served_exactly() {
    let Some(pool) = db().await else { return };
    let router = app(&pool);
    let owner = user(&pool, "user").await;
    let other = user(&pool, "user").await;
    let j = job(&pool, owner.id).await;
    let v = version(&pool, owner.id, Some(j), "draft").await;

    // First export saves an artifact; the second returns the same bytes and id.
    let (s1, b1, id1) = bytes(&router, &owner, &format!("/api/v1/resume/versions/{v}/export?format=pdf")).await;
    assert_eq!(s1, StatusCode::OK);
    let (_, b2, id2) = bytes(&router, &owner, &format!("/api/v1/resume/versions/{v}/export?format=pdf")).await;
    assert_eq!(b1, b2, "exact bytes");
    assert_eq!(id1, id2, "same artifact, not a new rendering");
    let count = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM resume_artifacts WHERE resume_version_id = $1 AND format = 'pdf'")
        .bind(v)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
    let artifact: Uuid = id1.unwrap().parse().unwrap();

    // Checksum matches the stored bytes.
    let sha: String = sqlx::query_scalar("SELECT sha256 FROM resume_artifacts WHERE id = $1").bind(artifact).fetch_one(&pool).await.unwrap();
    assert_eq!(sha, storage::sha256_hex(&b1));

    // Direct artifact download returns the same bytes; other users get 404.
    let (s, b3, _) = bytes(&router, &owner, &format!("/api/v1/resume/artifacts/{artifact}")).await;
    assert_eq!((s, b3 == b1), (StatusCode::OK, true));
    let (s, _, _) = bytes(&router, &other, &format!("/api/v1/resume/artifacts/{artifact}")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, _) = bytes(&router, &other, &format!("/api/v1/resume/versions/{v}/export?format=pdf")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let lib = json(send(&router, request(Some(&other), "GET", &format!("/api/v1/resume/library/{v}"), None, false)).await).await;
    assert_ne!(lib["entry"]["id"], json!(v), "no cross-user access");

    // Editing the draft creates a new artifact; the old one stays.
    sqlx::query("UPDATE resume_versions SET content = $2 WHERE id = $1").bind(v).bind(content("Asha R.")).execute(&pool).await.unwrap();
    let (_, b4, id4) = bytes(&router, &owner, &format!("/api/v1/resume/versions/{v}/export?format=pdf")).await;
    assert_ne!(id4.as_deref(), Some(artifact.to_string().as_str()));
    assert_ne!(b4, b1);
    let (_, old, _) = bytes(&router, &owner, &format!("/api/v1/resume/artifacts/{artifact}")).await;
    assert_eq!(old, b1, "history kept byte for byte");

    // Artifacts are immutable.
    assert!(sqlx::query("UPDATE resume_artifacts SET file_name = 'x.pdf' WHERE id = $1").bind(artifact).execute(&pool).await.is_err());

    // Tampered bytes (database backend) are reported, never re-rendered.
    if sqlx::query_scalar::<_, String>("SELECT storage_backend FROM resume_artifacts WHERE id = $1").bind(artifact).fetch_one(&pool).await.unwrap() == "database" {
        sqlx::query("ALTER TABLE resume_artifacts DISABLE TRIGGER trg_resume_artifact_guard").execute(&pool).await.unwrap();
        sqlx::query("UPDATE resume_artifacts SET data = $2 WHERE id = $1").bind(artifact).bind(b"tampered".to_vec()).execute(&pool).await.unwrap();
        sqlx::query("ALTER TABLE resume_artifacts ENABLE TRIGGER trg_resume_artifact_guard").execute(&pool).await.unwrap();
        let (s, _, _) = bytes(&router, &owner, &format!("/api/v1/resume/artifacts/{artifact}")).await;
        assert_eq!(s, StatusCode::CONFLICT, "checksum mismatch is an error, not a fresh file");
        let report = library::integrity(&pool, 1000).await.unwrap();
        assert!(report.checksum_mismatch.contains(&artifact));
    }

    remove(&pool, owner.id).await;
    remove(&pool, other.id).await;
}

#[tokio::test]
async fn approved_versions_are_immutable_and_survive_deletions() {
    let Some(pool) = db().await else { return };
    let router = app(&pool);
    let owner = user(&pool, "user").await;
    let j = job(&pool, owner.id).await;
    let v = version(&pool, owner.id, Some(j), "approved").await;

    // Content of an approved version cannot change (database rule).
    assert!(sqlx::query("UPDATE resume_versions SET content = $2 WHERE id = $1").bind(v).bind(content("Changed")).execute(&pool).await.is_err());
    // A name is metadata and can change.
    let r = send(&router, request(Some(&owner), "PUT", &format!("/api/v1/resume/library/{v}/label"), Some(json!({"label": "Store Co – Rust"})), true)).await;
    assert_eq!(r.status(), StatusCode::NO_CONTENT);

    // Snapshot of the standard formats.
    let ids = library::snapshot(&pool, owner.id, v).await.unwrap();
    assert_eq!(ids.len(), 3);

    // An application submitted with this version.
    let app_id = sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO applications (job_id, job_title, job_company, status, resume_version_id, submitted_resume_version_id,
                                   submitted_artifact_ids, approved_at, submitted_at, user_id)
         VALUES ($1, 'Backend Engineer', 'Store Co', 'submitted', $2, $2, $3, NOW(), NOW(), $4) RETURNING id",
    )
    .bind(j)
    .bind(v)
    .bind(&ids)
    .bind(owner.id)
    .fetch_one(&pool)
    .await
    .unwrap();

    // Library shows it as submitted, searchable by name.
    let list = json(send(&router, request(Some(&owner), "GET", "/api/v1/resume/library?q=Rust&submitted=true", None, false)).await).await;
    assert_eq!(list[0]["id"], json!(v));
    assert_eq!(list[0]["submitted_with_this"], true);
    assert_eq!(list[0]["formats"].as_array().unwrap().len(), 3);

    // The version cannot be deleted while artifacts / a submission reference it.
    assert!(sqlx::query("DELETE FROM resume_versions WHERE id = $1").bind(v).execute(&pool).await.is_err());

    // Deleting the job keeps the resume and its files.
    sqlx::query("DELETE FROM applications WHERE id = $1").bind(app_id).execute(&pool).await.unwrap();
    sqlx::query("DELETE FROM job_events WHERE job_id = $1").bind(j).execute(&pool).await.ok();
    sqlx::query("DELETE FROM jobs WHERE id = $1").bind(j).execute(&pool).await.unwrap();
    let detail = json(send(&router, request(Some(&owner), "GET", &format!("/api/v1/resume/library/{v}"), None, false)).await).await;
    assert_eq!(detail["entry"]["job_exists"], false);
    assert_eq!(detail["artifacts"].as_array().unwrap().len(), 3);

    remove(&pool, owner.id).await;
}

#[tokio::test]
async fn missing_artifacts_are_reported_not_regenerated() {
    let Some(pool) = db().await else { return };
    let owner = user(&pool, "user").await;
    let v = version(&pool, owner.id, None, "draft").await;
    // A row whose filesystem object does not exist.
    let id = sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO resume_artifacts (user_id, resume_version_id, format, content_sha256, template_id, template_version,
             renderer_version, file_name, content_type, byte_size, sha256, storage_backend, storage_key)
         VALUES ($1, $2, 'pdf', repeat('0', 64), 'ats-classic', 1, 1, 'x.pdf', 'application/pdf', 1, repeat('0', 64),
                 'filesystem', 'users/' || $1::text || '/resume-artifacts/missing.pdf') RETURNING id",
    )
    .bind(owner.id)
    .bind(v)
    .fetch_one(&pool)
    .await
    .unwrap();
    match library::read(&pool, owner.id, id).await {
        Err(library::LibraryError::Missing(_) | library::LibraryError::Integrity(_) | library::LibraryError::Storage(_)) => {}
        other => panic!("a missing file must be an error, got {:?}", other.map(|(a, _)| a.id)),
    }
    let count = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM resume_artifacts WHERE resume_version_id = $1").bind(v).fetch_one(&pool).await.unwrap();
    assert_eq!(count, 1, "nothing re-created");
    remove(&pool, owner.id).await;
}

#[test]
fn storage_abstraction_rejects_unsafe_keys_and_hides_credentials() {
    assert!(!storage::valid_key("../etc/passwd"));
    assert!(!storage::valid_key("users/a/../../b"));
    let key = storage::new_key(Uuid::new_v4(), library::AREA, "../../Resume v2.html");
    assert!(storage::valid_key(&key) && key.ends_with(".html"));
    let cfg = object::ObjectConfig::new("https://ns.compat.objectstorage.ap-mumbai-1.oraclecloud.com", "b", "ap-mumbai-1", "AKID", "SECRET123").unwrap();
    assert!(!format!("{cfg:?}").contains("SECRET123"));
}

#[tokio::test]
async fn manifest_submission_guard_history_and_storage_migration() {
    let Some(pool) = db().await else { return };
    let router = app(&pool);
    let owner = user(&pool, "user").await;
    let other = user(&pool, "user").await;
    let j = job(&pool, owner.id).await;
    let v = version(&pool, owner.id, Some(j), "approved").await;
    let ids = library::snapshot(&pool, owner.id, v).await.unwrap();
    let app_id = sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO applications (job_id, job_title, job_company, status, resume_version_id, submitted_resume_version_id,
                                   submitted_artifact_ids, approved_at, submitted_at, user_id, cover_letter)
         VALUES ($1, 'Backend Engineer', 'Store Co', 'submitted', $2, $2, $3, NOW(), NOW(), $4, 'First draft') RETURNING id",
    )
    .bind(j)
    .bind(v)
    .bind(&ids)
    .bind(owner.id)
    .fetch_one(&pool)
    .await
    .unwrap();

    // Manifest: consistent with the artifact row and the submission.
    let m = json(send(&router, request(Some(&owner), "GET", &format!("/api/v1/resume/artifacts/{}/manifest", ids[0]), None, false)).await).await;
    assert_eq!(m["resume_version_id"], json!(v));
    assert_eq!(m["submitted_in_applications"], json!([app_id]));
    let sha: String = sqlx::query_scalar("SELECT sha256 FROM resume_artifacts WHERE id = $1").bind(ids[0]).fetch_one(&pool).await.unwrap();
    assert_eq!(m["artifact_sha256"], json!(sha));
    let foreign = send(&router, request(Some(&other), "GET", &format!("/api/v1/resume/artifacts/{}/manifest", ids[0]), None, false)).await;
    assert_eq!(foreign.status(), StatusCode::NOT_FOUND);

    // The submitted version cannot be changed afterwards.
    let v2 = version(&pool, owner.id, None, "draft").await;
    assert!(sqlx::query("UPDATE applications SET submitted_resume_version_id = $2 WHERE id = $1").bind(app_id).bind(v2).execute(&pool).await.is_err());
    assert!(sqlx::query("UPDATE applications SET submitted_artifact_ids = '{}' WHERE id = $1").bind(app_id).execute(&pool).await.is_err());

    // Cover-letter history keeps replaced drafts.
    sqlx::query("UPDATE applications SET cover_letter = 'Second draft' WHERE id = $1").bind(app_id).execute(&pool).await.unwrap();
    let kept: Vec<String> = sqlx::query_scalar("SELECT cover_letter FROM application_cover_letter_history WHERE application_id = $1").bind(app_id).fetch_all(&pool).await.unwrap();
    assert_eq!(kept, vec!["First draft".to_string()]);

    // Storage migration: artifacts already in the configured backend are
    // not touched; the report says how many remain elsewhere.
    let report = library::migrate_storage(&pool, 50).await.unwrap();
    assert!(report.failed.is_empty());
    let (_, b, _) = bytes(&router, &owner, &format!("/api/v1/resume/artifacts/{}", ids[0])).await;
    assert_eq!(storage::sha256_hex(&b), sha, "bytes unchanged after migration");
    // Only the storage location of an artifact may ever change.
    assert!(sqlx::query("UPDATE resume_artifacts SET sha256 = repeat('1', 64) WHERE id = $1").bind(ids[0]).execute(&pool).await.is_err());

    sqlx::query("DELETE FROM application_cover_letter_history WHERE application_id = $1").bind(app_id).execute(&pool).await.ok();
    remove(&pool, owner.id).await;
    remove(&pool, other.id).await;
}
