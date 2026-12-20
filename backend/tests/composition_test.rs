//! Career Intelligence & Dynamic Resume Composition (Phase 2):
//! - Phase 1 fixes: an edited employment line keeps its contribution;
//!   approved wordings return to draft when the original changes;
//! - Resume Blueprints (create, duplicate, archive, default, isolation);
//! - job-specific selections (analyse, user choices kept on re-analysis,
//!   restore, wording choice, optimistic concurrency, isolation);
//! - composition: only selected records and lines reach the composed
//!   profile, different jobs keep independent selections.
//!
//! Needs `DATABASE_URL`; skipped when unset. The job analysis is called with
//! no AI configuration (rules-based), so no AI or network call is made.
//! Written with the feature; not executed as part of it.

mod common;

use axum::http::StatusCode;
use common::{TestUser, json, remove, request, send, user};
use job_search_os_backend::composition::selection::{self, AnalyzeInput};
use serde_json::{Value, json};
use uuid::Uuid;

async fn call(app: &axum::Router, who: &TestUser, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let response = send(app, request(Some(who), method, uri, body, method != "GET")).await;
    let status = response.status();
    (status, json(response).await)
}

async fn job_for(pool: &sqlx::PgPool, owner: Uuid, title: &str, description: &str) -> Uuid {
    sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO jobs (company, title, source, source_job_id, fingerprint, description, user_id)
         VALUES ('Compose Co', $1, 'composition-test', $2, $3, $4, $5) RETURNING id",
    )
    .bind(title)
    .bind(Uuid::new_v4().to_string())
    .bind(format!("compose co|{}", title.to_lowercase()))
    .bind(description)
    .bind(owner)
    .fetch_one(pool)
    .await
    .unwrap()
}

fn item<'a>(sel: &'a Value, asset_type: &str, id: &str) -> &'a Value {
    sel["items"].as_array().unwrap().iter().find(|i| i["asset_type"] == asset_type && i["asset_id"] == id).unwrap()
}

fn contribution_id(lib: &Value, text_start: &str) -> String {
    lib["contributions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["text"].as_str().unwrap().starts_with(text_start) && c["archived_at"].is_null())
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string()
}

#[tokio::test]
async fn edited_form_line_keeps_its_contribution() {
    let Some(pool) = common::db().await else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let app = common::app(&pool);
    let a = user(&pool, "user").await;
    call(&app, &a, "POST", "/api/v1/profile", Some(json!({ "full_name": "Edit Test" }))).await;
    let (_, exp) = call(&app, &a, "POST", "/api/v1/experiences", Some(json!({
        "company_name": "MedCo", "job_title": "Engineer", "achievements": ["Built REST APIs for EMR data", "Automated nightly ETL jobs"]
    }))).await;
    let exp_id = exp["id"].as_str().unwrap().to_string();
    let (_, lib) = call(&app, &a, "GET", "/api/v1/library", None).await;
    let etl = contribution_id(&lib, "Automated nightly");
    let (_, v) = call(&app, &a, "POST", &format!("/api/v1/library/contributions/{etl}/variants"), Some(json!({
        "angle": "Automation", "text": "Automated the nightly ETL jobs", "approve": true
    }))).await;
    assert_eq!(v["status"], "approved");

    // Reword line 2 in the employment form: same contribution, new text.
    let (status, _) = call(&app, &a, "PUT", &format!("/api/v1/experiences/{exp_id}"), Some(json!({
        "company_name": "MedCo", "job_title": "Engineer",
        "achievements": ["Built REST APIs for EMR data", "Automated nightly ETL jobs for claims data"]
    }))).await;
    assert!(status.is_success());
    let (_, lib) = call(&app, &a, "GET", "/api/v1/library", None).await;
    let same = lib["contributions"].as_array().unwrap().iter().find(|c| c["id"] == etl.as_str()).unwrap();
    assert_eq!(same["text"], "Automated nightly ETL jobs for claims data");
    assert!(same["archived_at"].is_null());
    assert_eq!(lib["contributions"].as_array().unwrap().len(), 2, "no new contribution for a rewording");
    assert_eq!(lib["variants"][0]["status"], "draft", "approved wording must be reviewed again");

    // Restoring an archived line does not duplicate an active one.
    call(&app, &a, "PUT", &format!("/api/v1/experiences/{exp_id}"), Some(json!({ "company_name": "MedCo", "job_title": "Engineer", "achievements": ["Built REST APIs for EMR data"] }))).await;
    let (status, _) = call(&app, &a, "PUT", &format!("/api/v1/library/contributions/{etl}"), Some(json!({ "archived": false }))).await;
    assert!(status.is_success());
    let (_, exps) = call(&app, &a, "GET", "/api/v1/experiences", None).await;
    assert_eq!(exps[0]["achievements"].as_array().unwrap().len(), 2);
    remove(&pool, a.id).await;
}

#[tokio::test]
async fn blueprints_selections_and_composition() {
    let Some(pool) = common::db().await else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let app = common::app(&pool);
    let a = user(&pool, "user").await;
    let b = user(&pool, "user").await;
    call(&app, &a, "POST", "/api/v1/profile", Some(json!({ "full_name": "Compose Test" }))).await;
    let (_, exp) = call(&app, &a, "POST", "/api/v1/experiences", Some(json!({
        "company_name": "PayCo", "job_title": "Senior Software Engineer", "start_date": "2021-04-01", "is_current": true,
        "description": "Payments platform team.",
        "achievements": ["Built ledger APIs in Rust and PostgreSQL", "Migrated batch jobs from cron to Kafka consumers", "Organised the office book club"]
    }))).await;
    let exp_id = exp["id"].as_str().unwrap().to_string();
    let (_, rust) = call(&app, &a, "POST", "/api/v1/skills", Some(json!({ "name": "Rust" }))).await;
    let (_, react) = call(&app, &a, "POST", "/api/v1/skills", Some(json!({ "name": "React" }))).await;
    let rust_id = rust["id"].as_str().unwrap().to_string();
    let react_id = react["id"].as_str().unwrap().to_string();
    let (_, lib) = call(&app, &a, "GET", "/api/v1/library", None).await;
    let kafka_line = contribution_id(&lib, "Migrated batch");
    let club_line = contribution_id(&lib, "Organised");

    // Blueprints: create, duplicate, default, isolation.
    let (status, bp) = call(&app, &a, "POST", "/api/v1/blueprints", Some(json!({
        "name": "Backend Engineer Resume", "is_default": true, "max_projects": 2, "max_skills": 10,
        "section_order": ["summary", "experience", "skills", "education"],
        "items": [{ "asset_type": "skill", "asset_id": react_id, "preference": "exclude" }]
    }))).await;
    assert_eq!(status, StatusCode::CREATED, "{bp}");
    let bp_id = bp["id"].as_str().unwrap().to_string();
    assert_eq!(bp["items"].as_array().unwrap().len(), 1);
    let (status, copy) = call(&app, &a, "POST", &format!("/api/v1/blueprints/{bp_id}/duplicate"), None).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(copy["name"], "Backend Engineer Resume (copy)");
    assert_eq!(copy["is_default"], false);
    let (status, _) = call(&app, &a, "POST", "/api/v1/blueprints", Some(json!({ "name": "backend engineer resume" }))).await;
    assert_eq!(status, StatusCode::CONFLICT, "names are unique per user");
    let (status, _) = call(&app, &a, "POST", "/api/v1/blueprints", Some(json!({ "name": "Bad", "section_order": ["summary"] }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(call(&app, &b, "GET", &format!("/api/v1/blueprints/{bp_id}"), None).await.0, StatusCode::NOT_FOUND);
    let (status, _) = call(&app, &b, "POST", "/api/v1/blueprints", Some(json!({
        "name": "Steal", "items": [{ "asset_type": "skill", "asset_id": rust_id, "preference": "prefer" }]
    }))).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "another user's skill cannot be referenced");

    // Selection: analyse (rules only, no AI), recommendations with reasons.
    let backend_job = job_for(&pool, a.id, "Backend Engineer", "We need a backend engineer with Rust, Kafka and PostgreSQL to build payment services. Kubernetes required.").await;
    let frontend_job = job_for(&pool, a.id, "Frontend Engineer", "We need a frontend engineer with React and TypeScript to build dashboards for our customers.").await;
    let sel_uri = format!("/api/v1/jobs/{backend_job}/selection");
    assert_eq!(call(&app, &a, "GET", &sel_uri, None).await.0, StatusCode::NOT_FOUND, "not analysed yet");
    let sel = selection::analyze(&pool, None, a.id, backend_job, AnalyzeInput::default()).await.unwrap();
    let sel = serde_json::to_value(&sel).unwrap();
    assert_eq!(sel["blueprint_id"], bp_id.as_str(), "the default / matching blueprint is used");
    assert_eq!(item(&sel, "contribution", &kafka_line)["included"], true);
    assert_eq!(item(&sel, "contribution", &club_line)["included"], false);
    assert!(!item(&sel, "contribution", &kafka_line)["reasons"].as_array().unwrap().is_empty());
    assert_eq!(item(&sel, "skill", &react_id)["included"], false, "excluded by the blueprint");
    let is_kube = |v: &Value| v.as_str().is_some_and(|t| t.eq_ignore_ascii_case("kubernetes"));
    let kube = sel["requirements"].as_array().unwrap().iter().find(|r| is_kube(&r["text"])).unwrap();
    assert_eq!(kube["support"], "missing", "not in any record: never claimed");
    assert!(sel["summary"]["do_not_claim"].as_array().unwrap().iter().any(is_kube));

    // The user includes the unrelated line; the choice survives re-analysis.
    let revision = sel["revision"].as_i64().unwrap();
    let (status, saved) = call(&app, &a, "PUT", &sel_uri, Some(json!({
        "revision": revision,
        "items": [{ "asset_type": "contribution", "asset_id": club_line, "included": true, "position": 9 }]
    }))).await;
    assert!(status.is_success(), "{saved}");
    assert_eq!(item(&saved, "contribution", &club_line)["user_override"], true);
    let (status, _) = call(&app, &a, "PUT", &sel_uri, Some(json!({ "revision": revision, "items": [] }))).await;
    assert_eq!(status, StatusCode::CONFLICT, "stale revision");
    let again = selection::analyze(&pool, None, a.id, backend_job, AnalyzeInput::default()).await.unwrap();
    let again = serde_json::to_value(&again).unwrap();
    assert_eq!(item(&again, "contribution", &club_line)["included"], true, "user choice kept");

    // Only an approved wording of the same contribution can be chosen.
    let (_, draft) = call(&app, &a, "POST", &format!("/api/v1/library/contributions/{kafka_line}/variants"), Some(json!({
        "angle": "Data", "text": "Moved cron batch jobs to Kafka consumers"
    }))).await;
    let draft_id = draft["id"].as_str().unwrap().to_string();
    let rev = again["revision"].as_i64().unwrap();
    let (status, _) = call(&app, &a, "PUT", &sel_uri, Some(json!({
        "revision": rev, "items": [{ "asset_type": "contribution", "asset_id": kafka_line, "included": true, "position": 0, "variant_id": draft_id }]
    }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "draft wordings are not usable");
    call(&app, &a, "POST", &format!("/api/v1/library/variants/{draft_id}/approve"), None).await;
    let (status, with_variant) = call(&app, &a, "PUT", &sel_uri, Some(json!({
        "revision": rev, "items": [{ "asset_type": "contribution", "asset_id": kafka_line, "included": true, "position": 0, "variant_id": draft_id }]
    }))).await;
    assert!(status.is_success(), "{with_variant}");
    assert_eq!(item(&with_variant, "contribution", &kafka_line)["wording"], "approved_variant");

    // Restore drops the user's choices.
    let (_, restored) = call(&app, &a, "POST", &format!("{sel_uri}/restore"), None).await;
    assert_eq!(item(&restored, "contribution", &club_line)["included"], false);

    // Composition: only selected records and lines; independent per job.
    let (composition, _) = selection::resolve(&pool, None, a.id, backend_job).await.unwrap();
    assert_eq!(composition.experiences.len(), 1);
    let lines: Vec<&str> = composition.experiences[0].lines.iter().map(|l| l.text.as_str()).collect();
    assert!(lines.contains(&"Migrated batch jobs from cron to Kafka consumers"));
    assert!(!lines.contains(&"Organised the office book club"));
    assert_eq!(composition.settings.section_order, vec!["summary", "experience", "skills", "education"]);
    let (front, notes) = selection::resolve(&pool, None, a.id, frontend_job).await.unwrap();
    assert!(!notes.is_empty(), "a recommended selection was created for the second job");
    assert_ne!(front.selection_id, composition.selection_id);
    let live = selection::load_live(&pool, a.id).await.unwrap();
    let master = job_search_os_backend::resume::profile::load(&pool, a.id).await.unwrap();
    let plan = composition.plan(&master, &live);
    assert_eq!(plan.profile.experiences[0].id.to_string(), exp_id);
    assert!(!plan.profile.experiences[0].achievements.iter().any(|l| l.contains("book club")));

    // Isolation: B cannot read or change A's selection.
    assert_eq!(call(&app, &b, "GET", &sel_uri, None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(call(&app, &b, "PUT", &sel_uri, Some(json!({ "items": [] }))).await.0, StatusCode::NOT_FOUND);
    assert_eq!(call(&app, &b, "POST", &format!("{sel_uri}/restore"), None).await.0, StatusCode::NOT_FOUND);

    remove(&pool, a.id).await;
    remove(&pool, b.id).await;
}

// ---------------------------------------------------------------------------
// Review regressions (migration 202612230001)
// ---------------------------------------------------------------------------

/// Deleting a contribution (or its employment) whose approved wording is
/// used by a job selection used to fail in the item ownership trigger.
/// A learning skill cannot be included; snapshots are immutable.
#[tokio::test]
async fn review_regressions_deletion_learning_and_snapshots() {
    let Some(pool) = common::db().await else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let app = common::app(&pool);
    let a = user(&pool, "user").await;
    let b = user(&pool, "user").await;
    call(&app, &a, "POST", "/api/v1/profile", Some(json!({ "full_name": "Review Test" }))).await;
    let (_, exp) = call(&app, &a, "POST", "/api/v1/experiences", Some(json!({
        "company_name": "PayCo", "job_title": "Backend Engineer", "is_current": true, "start_date": "2022-01-01",
        "achievements": ["Migrated batch jobs from cron to Kafka consumers"]
    }))).await;
    let exp_id = exp["id"].as_str().unwrap().to_string();
    let (_, react) = call(&app, &a, "POST", "/api/v1/skills", Some(json!({ "name": "React" }))).await;
    let react_id = react["id"].as_str().unwrap().to_string();
    sqlx::query("INSERT INTO job_search_profiles (name, user_id, skills) VALUES ('Learning', $1, '[{\"name\":\"React\",\"classification\":\"learning\"}]'::jsonb)")
        .bind(a.id)
        .execute(&pool)
        .await
        .unwrap();
    let (_, lib) = call(&app, &a, "GET", "/api/v1/library", None).await;
    let line = contribution_id(&lib, "Migrated batch");
    let (_, v) = call(&app, &a, "POST", &format!("/api/v1/library/contributions/{line}/variants"), Some(json!({
        "angle": "Data", "text": "Moved cron batch jobs to Kafka consumers", "approve": true
    }))).await;
    let variant = v["id"].as_str().unwrap().to_string();
    let job = job_for(&pool, a.id, "Backend Engineer", "Backend engineer with Kafka and React experience for payment services and internal dashboards.").await;
    let sel = serde_json::to_value(selection::analyze(&pool, None, a.id, job, AnalyzeInput::default()).await.unwrap()).unwrap();
    let uri = format!("/api/v1/jobs/{job}/selection");

    // Learning skills: not recommended, cannot be included.
    assert_eq!(item(&sel, "skill", &react_id)["included"], false);
    let react_req = sel["requirements"].as_array().unwrap().iter().find(|r| r["text"].as_str().is_some_and(|t| t.eq_ignore_ascii_case("react")));
    if let Some(r) = react_req {
        assert_eq!(r["support"], "missing", "a learning skill is never support");
    }
    let (status, _) = call(&app, &a, "PUT", &uri, Some(json!({
        "revision": sel["revision"], "items": [{ "asset_type": "skill", "asset_id": react_id, "included": true, "position": 0 }]
    }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Use the approved wording, then delete the contribution: must succeed.
    let (status, saved) = call(&app, &a, "PUT", &uri, Some(json!({
        "revision": sel["revision"], "items": [{ "asset_type": "contribution", "asset_id": line, "included": true, "position": 0, "variant_id": variant }]
    }))).await;
    assert!(status.is_success(), "{saved}");
    let (status, _) = call(&app, &a, "DELETE", &format!("/api/v1/library/contributions/{line}"), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "deleting a contribution used by a selection works");
    let (status, _) = call(&app, &a, "DELETE", &format!("/api/v1/experiences/{exp_id}"), None).await;
    assert!(status.is_success(), "deleting the employment works too");

    // Snapshots are immutable and selections belong to the version's user.
    let selection_id = sqlx::query_scalar::<_, Uuid>("SELECT id FROM job_resume_selections WHERE job_id = $1").bind(job).fetch_one(&pool).await.unwrap();
    let version = sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO resume_versions (job_id, job_title, job_company, version_number, status, user_id, selection_id, selection_snapshot)
         VALUES ($1, 'Backend Engineer', 'Compose Co', 99, 'draft', $2, $3, '{\"revision\": 1}'::jsonb) RETURNING id",
    )
    .bind(job)
    .bind(a.id)
    .bind(selection_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(sqlx::query("UPDATE resume_versions SET selection_snapshot = '{\"revision\": 2}'::jsonb WHERE id = $1")
        .bind(version).execute(&pool).await.is_err(), "the snapshot cannot change");
    let foreign = sqlx::query(
        "INSERT INTO resume_versions (job_title, job_company, version_number, status, user_id, selection_id)
         VALUES ('x', 'y', 1, 'draft', $1, $2)",
    )
    .bind(b.id)
    .bind(selection_id)
    .execute(&pool)
    .await;
    assert!(foreign.is_err(), "another user's selection cannot be referenced");

    remove(&pool, a.id).await;
    remove(&pool, b.id).await;
}

/// Upload a text resume and run the basic (no-AI) extraction.
async fn import_text(app: &axum::Router, who: &TestUser, text: &str) -> (String, Value) {
    let (_, v) = call(app, who, "POST", "/api/v1/resume/imports", Some(json!({ "text": text }))).await;
    let id = v["id"].as_str().unwrap().to_string();
    let (_, v) = call(app, who, "POST", &format!("/api/v1/resume/imports/{id}/extract?mode=basic"), None).await;
    (id, v)
}

/// A repeated import that replaces an employment must not re-add a line the
/// user reworded after the first import.
#[tokio::test]
async fn reimport_does_not_readd_reworded_lines() {
    let Some(pool) = common::db().await else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    const RESUME: &str = "Ravi Kumar\nBackend Engineer\nravi.kumar@example.com | +91 98765 43210\n\n\
Experience\nSenior Software Engineer at PayCo, Bengaluru   Apr 2021 – Present\n• Reduced p99 latency by 40%\n\n\
Skills\nLanguages: Rust, Go\n";
    let app = common::app(&pool);
    let a = user(&pool, "user").await;
    let keys = |view: &Value, kind: &str| -> Vec<String> {
        view["proposals"].as_array().unwrap().iter().filter(|p| p["kind"] == kind).map(|p| p["key"].as_str().unwrap().to_string()).collect()
    };
    let (first, view) = import_text(&app, &a, RESUME).await;
    let (status, applied) = call(&app, &a, "POST", &format!("/api/v1/resume/imports/{first}/apply"), Some(json!({
        "keys": [keys(&view, "profile")[0], keys(&view, "experience")[0]]
    }))).await;
    assert!(status.is_success(), "{applied}");
    let (_, lib) = call(&app, &a, "GET", "/api/v1/library", None).await;
    let original = lib["contributions"][0]["text"].as_str().unwrap().to_string();
    let cid = lib["contributions"][0]["id"].as_str().unwrap().to_string();
    let (status, _) = call(&app, &a, "PUT", &format!("/api/v1/library/contributions/{cid}"), Some(json!({ "text": "Cut p99 latency of the ledger by 40%" }))).await;
    assert!(status.is_success());

    let (second, view) = import_text(&app, &a, RESUME).await;
    let exp_key = keys(&view, "experience")[0].clone();
    let (status, applied) = call(&app, &a, "POST", &format!("/api/v1/resume/imports/{second}/apply"), Some(json!({
        "keys": [exp_key], "replace": [exp_key], "confirm_replace": true
    }))).await;
    assert!(status.is_success(), "{applied}");
    let (_, lib) = call(&app, &a, "GET", "/api/v1/library", None).await;
    let active: Vec<&str> = lib["contributions"].as_array().unwrap().iter()
        .filter(|c| c["archived_at"].is_null()).map(|c| c["text"].as_str().unwrap()).collect();
    assert_eq!(active, vec!["Cut p99 latency of the ledger by 40%"], "the reworded line is kept and the original is not re-added ({original})");
    let source = sqlx::query_scalar::<_, Option<String>>("SELECT source_text FROM career_contributions WHERE id = $1::uuid")
        .bind(&cid).fetch_one(&pool).await.unwrap();
    assert_eq!(source.as_deref(), Some(original.as_str()));

    // An archived line is restored by a re-import: the same contribution
    // (same id, so its tags, tracks, evidence and wordings) comes back.
    let put = format!("/api/v1/library/contributions/{cid}");
    assert!(call(&app, &a, "PUT", &put, Some(json!({ "text": original }))).await.0.is_success());
    assert!(call(&app, &a, "PUT", &put, Some(json!({ "archived": true }))).await.0.is_success());
    let (third, view) = import_text(&app, &a, RESUME).await;
    let exp_key = keys(&view, "experience")[0].clone();
    let (status, applied) = call(&app, &a, "POST", &format!("/api/v1/resume/imports/{third}/apply"), Some(json!({
        "keys": [exp_key], "replace": [exp_key], "confirm_replace": true
    }))).await;
    assert!(status.is_success(), "{applied}");
    let (_, lib) = call(&app, &a, "GET", "/api/v1/library", None).await;
    let all = lib["contributions"].as_array().unwrap();
    assert_eq!(all.len(), 1, "restored, not duplicated");
    assert_eq!(all[0]["id"], cid.as_str());
    assert!(all[0]["archived_at"].is_null());
    assert_eq!(all[0]["text"], original.as_str());
    remove(&pool, a.id).await;
}
