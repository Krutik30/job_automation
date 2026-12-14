# Product Roadmap

Status legend:

- **Implemented** — in the codebase and previously verified by the developer.
- **Needs local verification** — written and statically reviewed, not yet
  compiled/tested/run by the developer.
- **Partially implemented** — some of the capability exists.
- **Planned** — not implemented.

The earlier roadmap numbering (M0–M10) is replaced by the milestones below.
Its foundation, profile, job repository, job intelligence, Resume Studio and
discovery items are covered under "Completed capabilities".

## Completed capabilities

| Capability | Status |
|---|---|
| Foundation: Axum backend, React frontend, PostgreSQL, SQLx migrations, health/readiness, config, logging, error responses | Implemented |
| User profile and career records (experience, projects, skills, education, certifications, evidence) | Implemented |
| Job repository: manual jobs, URL extraction, status, events, Job Inbox | Implemented |
| Board adapters (Greenhouse, Lever, Ashby): preview and board import | Implemented (not used by searches) |
| Free feed search (Remotive, Jobicy, Remote OK), run history, quick-search preferences | Implemented |
| Ollama fit analysis with evidence validation and deterministic scoring; rules fallback | Implemented |
| Resume Studio: JD analysis, career story, evidence-validated generation, versions, approval, editing, section regeneration, DOCX/PDF/TXT export, resume import | Needs local verification |

## Milestone 1 — Search Profiles and Discovery Experience (implemented)

| Item | Status |
|---|---|
| Multiple search profiles (create, edit, duplicate, enable/disable, delete) | Needs local verification |
| Job titles, alternative titles, include/exclude keywords, exact phrases | Needs local verification |
| Skill classification (demonstrated, needs strengthening, learning, interested) with career-profile check | Needs local verification |
| Domain tags, locations (presets for India and cities), work modes | Needs local verification |
| Experience filter (any / from career profile / manual), employment types, minimum salary | Needs local verification |
| Preferred/excluded companies, sources, freshness (max age), limits | Needs local verification |
| Profile-aware discovery (profile criteria on top of the existing engine) and job ↔ profile links | Needs local verification |
| Run now, scheduled runs (in-process, while the backend runs), per-profile history | Needs local verification |
| Inbox filter "found by search profile" | Needs local verification |
| Existing quick search and preferences API unchanged | Needs local verification (regression) |

Not in Milestone 1 (moved to Milestone 2): job freshness states, improved
cross-source dedupe, discovery dashboard categories, new sources, profile-aware
AI preference note.

## Milestone 2 — Job Intelligence, Mobile and Indian Sources (implemented — needs local verification)

| Item | Status |
|---|---|
| Freshness states, repost detection, manual lifecycle override | Implemented ([job-intelligence.md](../ai/job-intelligence.md)) |
| Conservative cross-source dedup with source links | Implemented |
| Structured JD analysis + explainable Job Fit Score (`job-fit-v2`) | Implemented |
| Job Opportunity Workspace (overview, description, JD, fit, sources, activity) | Implemented (`JobWorkspace.tsx`) |
| Inbox views (new, recent, high fit, needs analysis, possibly expired…) | Implemented |
| Quick status/notes updates (`PATCH /jobs/{id}`) | Implemented |
| Source catalog, Source Management UI, enable/disable, sync health | Implemented ([source-adapters.md](../discovery/source-adapters.md)) |
| Recruitee and Workable company-board adapters | Implemented |
| Indian job sites evaluated | Done — none has permitted access; manual link only ([indian-sources.md](../discovery/indian-sources.md)) |
| Indian city location aliases | Implemented |
| Responsive mobile layout + PWA shell | Implemented ([mobile-pwa.md](../frontend/mobile-pwa.md)) |
| Profile-aware AI preference note | Not done (moved to later) |
| SmartRecruiters adapter, scheduled company-board sync | Not done (candidates for later) |

## Milestone 3 (current) — Automated India Discovery and Career Workspace (implemented — needs local verification)

Twice-daily discovery (08:00/20:00 IST), Adzuna + Jooble adapters
(credentials required), show-all matching with ranking and rules pre-scoring,
posting-freshness filters, `expires_at`, discovery status/history/retry API,
Source Management removed from the UI, redesigned frontend (Home, Discover,
Saved, Applications, Career Profile, Career Insights). See
[automated-discovery.md](../discovery/automated-discovery.md).

## Milestone 5 — Hybrid Cloud & Distributed AI Workers (implemented — needs local verification)

Oracle production backend/DB, Vercel frontend, API token + CORS, request IDs,
leader election, distributed Ollama workers (leases, routing, retries),
Operations page, execution independence. See
[deployment-oracle.md](../deployment/deployment-oracle.md), [distributed-ai.md](../ai/distributed-ai.md).

## Milestone 4 — Automated Job-to-Application Pipeline (implemented — needs local verification)

Show-all discovery, analysis queue with AI backfill, application packages
(resume draft, cover letter draft, required details), one review step,
approval, apply-page hand-off and self-reported submission. See
[application-pipeline.md](../backend/application-pipeline.md).

## Next — Resume and Application Connection (remaining: Resume Readiness Score, export history)

- Resume Readiness Score (keyword coverage, evidence-backed skill coverage,
  experience/project relevance, responsibility alignment, structure, parsing
  compatibility, unsupported claims) with per-dimension explanations.
- Export history on resume versions.
- **Prepare Application**: requires an approved resume version; creates an
  application linked to the job, JD analysis and exact resume version; timeline
  event; external application URL; manual "mark as submitted".
- `docs/application-tracking.md`.

## Milestone 4 — Application Tracking (planned)

Application list and filters, application workspace, status transitions,
follow-up reminders, activity timeline, analytics foundation.

## Milestone 5 — Interview Preparation (planned)

Interview rounds, question generation, Resume Defense Mode, STAR answer help
(asks for missing results instead of inventing them), mock interviews with
explainable feedback, round tracking. `docs/interview-studio.md`.

## Milestone 6 — Career Intelligence (planned)

Dashboard, application and interview conversion metrics, resume analytics,
skill demand analysis, learning recommendations (never added to professional
skills automatically).

## Later / under consideration

- Gmail integration with explicit OAuth consent and message-level control.
- Browser extension for capturing jobs from supported sites.

## Dependencies

```mermaid
flowchart LR
    M1[M1 Search profiles] --> M2[M2 Job intelligence + workspace]
    M2 --> M3[M3 Readiness + Prepare Application]
    RS[Resume Studio] --> M3
    M3 --> M4[M4 Application tracking]
    M4 --> M5[M5 Interview Studio]
    M4 --> M6[M6 Career intelligence]
    M5 --> M6
```

## Known limitations

- Resume Studio and Milestone 1 have not yet been compiled or run by the
  developer (see `docs/engineering/development.md` §7).
- Free feeds are remote-job feeds; India-based on-site coverage comes from company board imports.
- Feed field mappings were not re-verified against live source documentation.
- Scheduling runs only while the backend process is running.
- Single user, no authentication: run on localhost only.
- Indian job sites (Naukri, Foundit, LinkedIn, Indeed…) offer no permitted
  access; India coverage relies on company careers boards.
- Milestone 2 code has not been compiled or run by the developer yet.
