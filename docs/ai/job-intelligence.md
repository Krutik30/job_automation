# Job Intelligence: Freshness, Deduplication and Job Fit

Milestone 2. Backend: `backend/src/jobs/{freshness,dedup,search,intelligence,jd_extract,analysis,fit,worker}.rs`,
migration `202612100001_job_intelligence.sql`. UI: Job Opportunity Workspace
(`frontend/src/components/JobWorkspace.tsx`).

## Freshness

Tracked per canonical job: `first_seen_at`, `last_seen_at` (any linked
source), `last_verified_at` (its own source), `posted_at` (as reported by the
source, never inferred), `missed_checks`, `source_closed_at`, `reposted_at`,
`repost_count`, `lifecycle_override`.

The state is **derived at read time** (`freshness::STATE_SQL`), not stored:

Evaluated in this order (first match wins):

| State | Rule |
|---|---|
| (override) | `lifecycle_override` set manually: active / expired / closed |
| Closed | The source explicitly reported closure (no adapter reports this today) |
| Expired | Missing from ≥ 3 consecutive successful full company-board fetches (inferred) |
| Possibly expired | Missing from 1–2 full-board fetches |
| Reposted | Reposted by the source within the last 30 days |
| New | First seen within 3 days |
| Possibly expired | Source posting date older than 60 days, or a discovered job not seen in any search for 21 days (and first seen > 30 days ago) |
| Active | No expiry signal |

Rules: aggregator feeds never count as a missed check (their results are
filtered and capped, so absence proves nothing); disappearing from a feed is
never a confirmed closure. Manual override (`PUT /jobs/{id}/lifecycle`)
wins; `null` restores automatic.

## Deduplication

One canonical `jobs` row per posting; every source posting that resolves to
it is kept in `job_source_links` (`origin`, `same_url`, `same_content`) with
its own ids, URLs and dates. Profile matches are kept per profile in
`job_search_profile_matches`.

Order (`search::upsert_posting`, `dedup::classify`):

1. Same source + source id → refresh (user status/notes kept); a moved
   posting date (≥ 7 days) marks a repost.
2. Already linked source posting → duplicate.
3. Same normalized posting/apply URL → link.
4. Same company + title fingerprint **and** compatible location **and** both
   descriptions ≥ 300 chars **and** word-bigram similarity ≥ 0.85 → link.
5. Otherwise a new job. Similar titles alone never merge; uncertain matches
   stay separate and appear as "related postings" in the workspace.

Manual jobs are never merged into or overwritten by discovered postings.

## Structured JD analysis

Rules extraction (`analysis::analyze_jd`) plus optional local Ollama
extraction (`jd_extract`, JSON schema, temperature 0). AI claims are checked
against the posting text (skills must be mentioned, salary must appear
verbatim, years must appear as text); rejected claims are listed. Fields:
title, seniority, required/preferred skills, responsibilities, experience
(min/max years + statements), location, work mode, employment type, salary,
domains, education, certifications, ambiguities. Missing facts stay empty
and the UI shows "Not stated".

## Job Fit Score (`job-fit-v2`, deterministic)

| Component | Weight |
|---|---|
| Required skills | 35 |
| Preferred skills | 10 |
| Relevant experience (years) | 15 |
| Title alignment | 10 |
| Responsibilities | 15 |
| Domain | 10 |
| Seniority | 5 |

- Skill credit: demonstrated in a saved experience/project = 1.0; listed only
  (skills, certification, education, evidence) = 0.5; **learning /
  interested = 0** (never counts as experience); not evidenced = 0.
- Component status distinguishes **`not_evidenced`** (no saved record
  mentions it — missing evidence, not a confirmed gap) from
  **`does_not_match`** (a confirmed mismatch, e.g. dated experience below the
  stated minimum).
- Components that cannot be assessed (not stated in the job, no data) are
  excluded and the remaining weights are renormalised; `assessed_weight`
  gives confidence (≥ 70 high, 40–69 medium, otherwise low).
- Labels: ≥ 75 strong fit, 55–74 good fit, 35–54 stretch, otherwise weak fit;
  `insufficient_profile` without career data.
- The model never produces the score. Job Fit is separate from the future
  Resume Readiness Score (Milestone 3).

## Workspace

`GET /jobs/{id}/workspace` feeds the six sections: Overview (facts,
freshness, fit summary, profile matches, notes, related postings),
Description, JD analysis, Job fit, Discovery sources, Activity timeline. Tabs
for Resume (links to Resume Studio), Application and Interview are reserved
for later milestones. Status and notes use `PATCH /jobs/{id}`.
