//! Resume Studio tests.
//!
//! - Generation / regeneration / export run against a local mock Ollama
//!   server (`/api/chat`) with canned model answers, including fabricated
//!   statements that must be rejected. No network or database needed.
//! - Versioning and Job Inbox regression tests need `DATABASE_URL` (same as
//!   `health_test.rs`); they are skipped when it is not set. They create a
//!   temporary job (source `resume-test`) and remove everything afterwards.

mod common;

use std::{sync::Arc, time::Duration};

use axum::{Json, Router, extract::State, routing::post};
use chrono::{NaiveDate, Utc};
use job_search_os_backend::{
    jobs::{Job, ollama::OllamaConfig},
    resume::{
        ClaimStatus, ResumeContent, export,
        generate::{self, Section},
        profile::{
            CertificationRecord, EducationRecord, ExperienceRecord, MasterProfile, ProfileRecord, ProjectRecord,
            SkillRecord,
        },
        store, validate,
    },
};
use serde_json::{Value, json};
use uuid::Uuid;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn profile() -> MasterProfile {
    MasterProfile {
        profile: Some(ProfileRecord {
            id: id(1),
            full_name: "Asha Rao".into(),
            email: Some("asha@example.com".into()),
            headline: Some("Software Engineer".into()),
            professional_summary: Some("Backend engineer building payment services in Rust and PostgreSQL.".into()),
            phone: None,
            location: Some("Pune, India".into()),
            linkedin_url: None,
            github_url: None,
            portfolio_url: None,
        }),
        experiences: vec![
            ExperienceRecord {
                id: id(10),
                company_name: "PayCo".into(),
                job_title: "Senior Software Engineer".into(),
                employment_type: Some("Full-time".into()),
                location: Some("Pune".into()),
                start_date: NaiveDate::from_ymd_opt(2021, 4, 1),
                end_date: None,
                is_current: true,
                description: Some("Build payment APIs in Rust and PostgreSQL.".into()),
                achievements: vec![
                    "Reduced p99 latency of the ledger service by 40%".into(),
                    "Migrated batch jobs from cron to Kafka consumers".into(),
                ],
            },
            ExperienceRecord {
                id: id(11),
                company_name: "WebWorks".into(),
                job_title: "Software Engineer".into(),
                employment_type: None,
                location: None,
                start_date: NaiveDate::from_ymd_opt(2018, 6, 1),
                end_date: NaiveDate::from_ymd_opt(2021, 3, 31),
                is_current: false,
                description: Some("Developed internal tools with Python and Django.".into()),
                achievements: vec![],
            },
        ],
        projects: vec![ProjectRecord {
            id: id(20),
            name: "Ledger CLI".into(),
            role: Some("Author".into()),
            description: Some("Open-source CLI for double-entry bookkeeping.".into()),
            technologies: vec!["Rust".into(), "SQLite".into()],
            project_url: None,
            repository_url: Some("https://github.com/asha/ledger".into()),
            start_date: None,
            end_date: None,
            outcomes: Some("Used by 200 developers.".into()),
        }],
        skills: vec![
            SkillRecord { id: id(30), name: "Rust".into(), category: Some("Languages".into()), proficiency: Some("advanced".into()), years: Some(4.0) },
            SkillRecord { id: id(31), name: "PostgreSQL".into(), category: Some("Databases".into()), proficiency: None, years: None },
            SkillRecord { id: id(32), name: "Kafka".into(), category: None, proficiency: None, years: None },
            SkillRecord { id: id(33), name: "Python".into(), category: Some("Languages".into()), proficiency: None, years: None },
        ],
        education: vec![EducationRecord {
            id: id(40),
            institution: "Pune University".into(),
            degree: Some("B.E.".into()),
            field_of_study: Some("Computer Engineering".into()),
            location: None,
            start_date: NaiveDate::from_ymd_opt(2014, 6, 1),
            end_date: NaiveDate::from_ymd_opt(2018, 5, 31),
            grade: None,
            description: None,
        }],
        certifications: vec![CertificationRecord {
            id: id(50),
            name: "AWS Certified Developer".into(),
            issuing_organization: Some("Amazon".into()),
            issue_date: NaiveDate::from_ymd_opt(2022, 1, 1),
            expiry_date: None,
            credential_id: None,
            credential_url: None,
        }],
        evidence: vec![],
        total_years_override: None,
    }
}

const JD_TEXT: &str = "We are hiring a Senior Backend Engineer to build our payments platform.\n\
What you'll do:\n- Design and build payment APIs\n- Improve reliability and latency\n\
Requirements:\n- 5+ years of professional experience\n- Strong experience with Rust and PostgreSQL\n- Kubernetes in production\n\
Nice to have:\n- Kafka";

fn job() -> Job {
    Job {
        id: id(900),
        company: "FinTech Ltd".into(),
        title: "Senior Backend Engineer".into(),
        location: Some("Remote".into()),
        work_arrangement: "remote".into(),
        employment_type: Some("Full-time".into()),
        salary_text: None,
        salary_min: None,
        salary_max: None,
        salary_currency: None,
        source: "manual".into(),
        source_job_id: None,
        job_url: None,
        description: JD_TEXT.into(),
        status: "new".into(),
        decision_notes: None,
        notes: None,
        posted_at: None,
        reviewed_at: None,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    }
}

// ---------------------------------------------------------------------------
// Mock Ollama
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Mock {
    calls: std::sync::Mutex<Vec<String>>,
}

fn answer(user: &str) -> (String, Value) {
    let a = id(10).to_string();
    let b = id(11).to_string();
    let p = id(20).to_string();
    if user.contains(&format!("<experience id=\"{a}\"")) {
        return ("experience-a".into(), json!({ "bullets": [
            { "text": "Cut ledger service p99 latency by 40% by optimizing Rust services", "source_lines": ["L2"], "evidence_ids": [a], "adds_new_information": false },
            { "text": "Scaled the payments platform to 5 million daily users", "source_lines": [], "evidence_ids": [a], "adds_new_information": false },
            { "text": "Deployed payment services on Kubernetes", "source_lines": ["L1"], "evidence_ids": [a], "adds_new_information": false }
        ]}));
    }
    if user.contains(&format!("<experience id=\"{b}\"")) {
        return ("experience-b".into(), json!({ "bullets": [
            { "text": "Developed internal tools using Python and Django", "source_lines": ["L1"], "evidence_ids": [b], "adds_new_information": false }
        ]}));
    }
    if user.contains("<projects>") {
        return ("projects".into(), json!({ "projects": [{ "id": p, "bullets": [
            { "text": "Built an open-source Rust CLI for double-entry bookkeeping used by 200 developers", "source_lines": ["L1", "L2"], "evidence_ids": [p], "adds_new_information": false }
        ]}]}));
    }
    if user.contains("<career_story>") {
        return ("summary".into(), json!({
            "headline": { "text": "Backend Engineer | Rust, PostgreSQL, Kafka", "evidence_ids": [a] },
            "summary": [
                { "text": "Backend engineer building payment services in Rust and PostgreSQL.", "evidence_ids": [id(1).to_string()] },
                { "text": "Reduced ledger p99 latency by 40% at PayCo.", "evidence_ids": [a] },
                { "text": "Won the 2023 Engineering Excellence award.", "evidence_ids": [] }
            ]
        }));
    }
    if user.contains("<target_job>") && user.contains("<candidate_records>") {
        return ("story".into(), json!({
            "positioning": "Backend Engineer",
            "narrative": "Backend engineer who moved from internal tooling to payment systems in Rust.",
            "progression": "Software Engineer → Senior Software Engineer",
            "specialization": "Payment backends",
            "strongest_experiences": [{ "id": a, "why": "Rust payments" }, { "id": "made-up", "why": "x" }],
            "relevant_projects": [{ "id": p, "why": "Rust" }],
            "connections": [{ "text": "Ledger CLI mirrors ledger work at PayCo", "evidence_ids": [p, a] }],
            "missing_information": [{ "question": "Have you run services on Kubernetes?", "reason": "Required", "requirement": "Kubernetes" }]
        }));
    }
    if user.contains("<job>") {
        return ("jd".into(), json!({
            "target_role": "Senior Backend Engineer", "seniority": "senior", "role_family": "backend",
            "summary": "Build payment APIs.",
            "required_skills": ["Rust", "PostgreSQL", "Kubernetes"], "preferred_skills": ["Kafka"],
            "responsibilities": ["Design and build payment APIs"], "required_experience": "5+ years",
            "min_years": 5, "technologies": ["Rust", "PostgreSQL", "Kubernetes", "Kafka"],
            "domain_knowledge": ["Payments"], "keywords": ["payments", "latency"],
            "expected_achievements": ["Improve reliability and latency"],
            "mandatory_qualifications": [], "desirable_qualifications": []
        }));
    }
    ("unknown".into(), json!({}))
}

async fn chat(State(mock): State<Arc<Mock>>, Json(body): Json<Value>) -> Json<Value> {
    let user = body["messages"][1]["content"].as_str().unwrap_or("").to_string();
    let (kind, content) = answer(&user);
    mock.calls.lock().unwrap().push(kind);
    Json(json!({ "model": "mock", "message": { "role": "assistant", "content": content.to_string() }, "done": true, "done_reason": "stop" }))
}

async fn spawn_mock() -> (OllamaConfig, Arc<Mock>) {
    let mock = Arc::new(Mock::default());
    let app = Router::new().route("/api/chat", post(chat)).with_state(mock.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut cfg = OllamaConfig::new(&format!("http://{addr}"), "mock");
    cfg.timeout = Duration::from_secs(10);
    (cfg, mock)
}

fn assert_traceable(content: &ResumeContent, profile: &MasterProfile) {
    let index = profile.index();
    for claim in content.claims().into_iter().filter(|c| c.is_exportable()) {
        assert!(!claim.evidence.is_empty(), "claim without evidence: {}", claim.text);
        for e in &claim.evidence {
            assert!(index.get(&e.id).is_some(), "evidence {} is not a saved record", e.id);
        }
    }
}

// ---------------------------------------------------------------------------
// Generation
// ---------------------------------------------------------------------------

#[tokio::test]
async fn generates_tailored_evidence_backed_resume() {
    let (cfg, mock) = spawn_mock().await;
    let p = profile();
    let g = generate::generate(Some(&cfg), &job(), &p, &|_| {}).await;

    // JD extraction (AI) with mandatory vs desirable separation.
    assert_eq!(g.jd.source, "ai");
    assert_eq!(g.jd.required_skills, vec!["Rust", "PostgreSQL", "Kubernetes"]);
    assert_eq!(g.jd.preferred_skills, vec!["Kafka"]);
    assert_eq!(g.jd.min_years, Some(5.0));

    // Career story: invented references dropped, real records kept.
    assert_eq!(g.story.source, "ai");
    assert_eq!(g.story.positioning, "Backend Engineer");
    assert!(g.story.strongest_experiences.iter().all(|r| r.id != "made-up"));
    assert_eq!(g.story.connections.len(), 1);
    assert_eq!(g.model.as_deref(), Some("mock"));

    let c = &g.content;
    // Facts copied from records, not generated.
    assert_eq!(c.experience[0].company, "PayCo");
    assert_eq!(c.experience[0].title, "Senior Software Engineer");

    // Bullets: faithful rewrite kept; invented metric and technology rejected.
    let a = &c.experience[0].bullets;
    assert_eq!(a.len(), 3);
    assert_eq!(a[0].status, ClaimStatus::Rewritten, "{:?}", a[0].issues);
    assert_eq!(a[0].original_text.as_deref(), Some("Reduced p99 latency of the ledger service by 40%"));
    assert_eq!(a[1].status, ClaimStatus::Unsupported);
    assert!(!a[1].included);
    assert_eq!(a[2].status, ClaimStatus::Unsupported);
    assert!(a[2].issues.iter().any(|i| i.contains("Kubernetes")));

    // Headline and summary.
    assert!(c.headline.is_exportable(), "{:?}", c.headline.issues);
    assert_eq!(c.headline.text, "Backend Engineer | Rust, PostgreSQL, Kafka");
    assert_eq!(c.headline.original_text.as_deref(), Some("Software Engineer"));
    assert_eq!(c.summary.len(), 3);
    assert!(c.summary[0].is_exportable());
    assert!(c.summary[1].is_exportable(), "{:?}", c.summary[1].issues);
    assert_eq!(c.summary[2].status, ClaimStatus::Unsupported);

    // Projects rewritten from the project record.
    assert_eq!(c.projects[0].bullets[0].status, ClaimStatus::Rewritten, "{:?}", c.projects[0].bullets[0].issues);

    assert_traceable(c, &p);

    // Coverage and questions: Kubernetes is required but not in the profile.
    assert!(g.coverage.unsupported_requirements.contains(&"Kubernetes".to_string()));
    assert!(g.coverage.required_covered >= 2);
    assert!(g.questions.iter().any(|q| q.requirement.as_deref() == Some("Kubernetes")));

    // Exports never contain unsupported statements.
    let text = export::to_text(c);
    assert!(text.contains("Cut ledger service p99 latency by 40%"));
    assert!(!text.contains("5 million"));
    assert!(!text.contains("Kubernetes"));
    assert!(!text.contains("award"));
    assert!(export::to_pdf(c).starts_with(b"%PDF"));
    assert_eq!(&export::to_docx(c)[0..2], b"PK");

    let calls = mock.calls.lock().unwrap().clone();
    for kind in ["jd", "story", "experience-a", "experience-b", "projects", "summary"] {
        assert!(calls.contains(&kind.to_string()), "missing call {kind}: {calls:?}");
    }
}

#[tokio::test]
async fn regenerates_individual_sections() {
    let (cfg, mock) = spawn_mock().await;
    let p = profile();
    let g = generate::generate(Some(&cfg), &job(), &p, &|_| {}).await;
    let mut content = g.content.clone();
    content.experience[1].bullets.clear();
    let before = mock.calls.lock().unwrap().len();

    let warnings = generate::regenerate(Some(&cfg), &p, &g.jd, &g.story, &mut content, Section::Experience, Some(id(11)))
        .await
        .unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(content.experience[1].bullets[0].text, "Developed internal tools using Python and Django");
    // Only the requested experience was regenerated.
    assert_eq!(mock.calls.lock().unwrap()[before..], ["experience-b".to_string()]);
    assert_eq!(content.experience[0].bullets.len(), g.content.experience[0].bullets.len());

    content.summary.clear();
    generate::regenerate(Some(&cfg), &p, &g.jd, &g.story, &mut content, Section::Summary, None).await.unwrap();
    assert_eq!(content.summary.len(), 3);
    assert!(content.summary.iter().filter(|c| c.included).all(|c| c.status != ClaimStatus::Unsupported));
}

#[tokio::test]
async fn falls_back_to_verified_records_when_ollama_is_down() {
    let mut cfg = OllamaConfig::new("http://127.0.0.1:9", "missing-model");
    cfg.timeout = Duration::from_secs(5);
    let p = profile();
    let g = generate::generate(Some(&cfg), &job(), &p, &|_| {}).await;
    assert_eq!(g.jd.source, "rules");
    assert_eq!(g.story.source, "rules");
    assert!(g.model.is_none());
    assert!(!g.warnings.is_empty());
    assert!(g.content.claims().iter().all(|c| c.status == ClaimStatus::Verified));
    assert_traceable(&g.content, &p);
    assert!(validate::approval_blockers(&g.content).is_empty());
}

#[tokio::test]
async fn without_ollama_config_resume_is_built_from_records() {
    let p = profile();
    let g = generate::generate(None, &job(), &p, &|_| {}).await;
    assert!(g.warnings.iter().any(|w| w.contains("OLLAMA_MODEL")));
    assert_eq!(g.content.experience.len(), 2);
    assert!(export::to_text(&g.content).contains("Reduced p99 latency of the ledger service by 40%"));
}

// ---------------------------------------------------------------------------
// Database-backed: versioning + Job Inbox regression (skipped without DB)
// ---------------------------------------------------------------------------

use common::db;

async fn temp_job(pool: &sqlx::PgPool, owner: Uuid, tag: &str) -> Uuid {
    sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO jobs (company, title, source, source_job_id, fingerprint, description, user_id)
         VALUES ('Resume Test Co', $1, 'resume-test', $2, $3, $4, $5) RETURNING id",
    )
    .bind(format!("Test Role {tag}"))
    .bind(format!("{tag}-{}", Uuid::new_v4()))
    .bind(format!("resume test co|test role {tag}"))
    .bind(JD_TEXT)
    .bind(owner)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn insert_version(pool: &sqlx::PgPool, owner: Uuid, job_id: Uuid, number: i32, content: &ResumeContent) -> Uuid {
    let jd = json!({ "target_role": "Test", "required_skills": ["Rust"] });
    sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO resume_versions (job_id, job_title, job_company, version_number, jd_analysis, story, content, status, user_id)
         VALUES ($1, 'Test Role', 'Resume Test Co', $2, $3, '{}'::jsonb, $4, 'draft', $5) RETURNING id",
    )
    .bind(job_id)
    .bind(number)
    .bind(jd)
    .bind(json!(content))
    .bind(owner)
    .fetch_one(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn resume_versions_are_per_job_and_approved_versions_are_read_only() {
    let Some(pool) = db().await else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let p = profile();
    let content = generate::generate(None, &job(), &p, &|_| {}).await.content;
    let owner = common::user(&pool, "user").await;
    let stranger = common::user(&pool, "user").await;
    let u = owner.id;
    let job_a = temp_job(&pool, u, "a").await;
    let job_b = temp_job(&pool, u, "b").await;

    let v1 = insert_version(&pool, u, job_a, 1, &content).await;
    let v2 = insert_version(&pool, u, job_a, 2, &content).await;
    let other = insert_version(&pool, u, job_b, 1, &content).await;

    // Another user can neither read nor change these versions (no IDOR).
    assert!(matches!(store::get(&pool, stranger.id, v1).await, Err(store::StoreError::NotFound(_))));
    assert!(matches!(store::approve(&pool, stranger.id, v1).await, Err(store::StoreError::NotFound(_))));
    assert!(store::list(&pool, stranger.id, Some(job_a)).await.ok().unwrap().is_empty());

    let approved = store::approve(&pool, u, v1).await.ok().unwrap();
    assert_eq!(approved.status, "approved");
    assert!(approved.approved_at.is_some());
    // Approved versions are read-only.
    let err = store::save_content(&pool, u, v1, content.clone()).await.err().unwrap();
    assert!(matches!(err, store::StoreError::ReadOnly));

    // Editable copy gets the next version number for the same job.
    let copy = store::duplicate(&pool, u, v1).await.ok().unwrap();
    assert_eq!(copy.version_number, 3);
    assert_eq!(copy.parent_version_id, Some(v1));
    assert_eq!(copy.status, "draft");

    // Approving another version supersedes v1 only for this job.
    store::approve(&pool, u, v2).await.ok().unwrap();
    assert_eq!(store::get(&pool, u, v1).await.ok().unwrap().status, "superseded");
    assert_eq!(store::get(&pool, u, other).await.ok().unwrap().status, "draft");

    let a_versions = store::list(&pool, u, Some(job_a)).await.ok().unwrap();
    assert_eq!(a_versions.len(), 3);
    assert!(a_versions.iter().all(|v| v.job_id == Some(job_a)));
    assert_eq!(store::list(&pool, u, Some(job_b)).await.ok().unwrap().len(), 1);

    common::remove(&pool, owner.id).await;
    common::remove(&pool, stranger.id).await;
}

#[tokio::test]
async fn job_inbox_still_lists_jobs() {
    use axum::http::StatusCode;

    let Some(pool) = db().await else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let owner = common::user(&pool, "user").await;
    let job_id = temp_job(&pool, owner.id, "inbox").await;
    let app = common::app(&pool);
    let response = common::send(&app, common::request(Some(&owner), "GET", "/api/v1/jobs?limit=500", None, false)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(response.into_body(), 10 * 1024 * 1024).await.unwrap();
    let jobs: Value = serde_json::from_slice(&bytes).unwrap();
    let row = jobs.as_array().unwrap().iter().find(|j| j["id"] == job_id.to_string()).expect("temp job listed");
    assert!(row.get("analysis_status").is_some());
    assert!(row.get("fit_score").is_some());

    let uri = format!("/api/v1/resume/versions?job_id={job_id}");
    let response = common::send(&app, common::request(Some(&owner), "GET", &uri, None, false)).await;
    assert_eq!(response.status(), StatusCode::OK);
    common::remove(&pool, owner.id).await;
}
