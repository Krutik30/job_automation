# Project Overview

## What it is

**Personal Job Search OS** is a local-first, AI-assisted job search and
career management application for one person. It finds jobs from free public
sources, scores them against the user's real career evidence, and helps
prepare truthful, job-specific resumes. It runs entirely on the user's
computer (PostgreSQL, Rust backend, React frontend, optional Ollama).

## Why it exists (from the code and project docs)

- Job searching across many boards is repetitive; the app centralises
  discovery, deduplication and triage in one inbox.
- Generic AI resume tools invent achievements; this project's central rule
  is that **every resume claim must be grounded in saved evidence** (enforced
  by `backend/src/resume/validate.rs`).
- Career data is personal; the project avoids paid/cloud AI (the former
  Anthropic fallback was removed) and runs AI locally through Ollama.
- The user stays in control: the app never applies or sends anything on the
  user's behalf.

## Objectives

1. Discover relevant jobs automatically (feeds, company boards, scheduled
   search profiles).
2. Keep one canonical, deduplicated, freshness-aware record per job.
3. Explain job fit transparently with a deterministic score.
4. Produce tailored resumes that contain only verifiable claims.
5. Later: track applications and prepare for interviews
   ([roadmap.md](../engineering/roadmap.md)).

## Target audience

A single job seeker (the README describes it as a *personal* system),
comfortable running PostgreSQL and Rust locally. There are no multi-user,
team or recruiter features, and no user roles.

## Business requirements (as implemented)

| ID | Requirement | Where enforced |
|---|---|---|
| BR-1 | One user profile; career records belong to it | `user_profiles_singleton_idx`, `api/career.rs` |
| BR-2 | Jobs from any source share one canonical table | `jobs`, `job_source_links` |
| BR-3 | Only one search runs at a time | `uq_job_search_runs_running` |
| BR-4 | AI output is validated; scores are computed in code | `jd_extract::merge`, `fit.rs`, `resume/validate.rs` |
| BR-5 | Unsupported resume claims can't be approved or exported | `validate::approval_blockers`, `Claim::is_exportable` |
| BR-6 | One approved resume per job; approved versions are read-only | `uq_resume_versions_one_approved`, `store::editable` |
| BR-7 | Every external action is manual | No apply/email code exists |
| BR-8 | Works without AI | Rules fallbacks everywhere |

## Core functionality

Profile and career records · Job Inbox · URL extraction · Quick search ·
Search profiles with scheduling · Company board preview/import · Queued fit
analysis · Freshness/repost/dedup · Resume Studio (generate, validate, edit,
approve, export) · Resume import.

## Main use cases

1. **Set up:** create the profile, add experience/projects/skills (or import
   an existing resume).
2. **Discover:** define search profiles ("Senior Rust, remote, India") and
   run them now or on a schedule.
3. **Triage:** review the inbox, read the fit analysis, shortlist or reject.
4. **Tailor:** open a shortlisted job in Resume Studio, generate, fix
   flagged claims, approve, export DOCX/PDF.
5. **Apply manually** using the job's apply URL.

## Scope

| In scope (implemented) | Out of scope / planned |
|---|---|
| Single local user, localhost | Multi-user, authentication, hosting |
| Free public feeds + Greenhouse/Lever/Ashby | Scraping sites that forbid it; LinkedIn/Indeed |
| Local Ollama | Paid cloud AI |
| Resume generation/export | Application tracking, interviews, analytics (Milestones 3–6) |

## Current state (2026-12-09)

Milestones: Foundation → Career profile → Jobs → Discovery → Resume Studio →
Search profiles (M1) → Job Intelligence (M2, backend). The M2 backend
exists; its UI does not. See [FEATURE_TRACKER.md](../engineering/FEATURE_TRACKER.md) and
[PROJECT_AUDIT_REPORT.md](../engineering/PROJECT_AUDIT_REPORT.md).
