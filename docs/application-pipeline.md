# Job-to-Application Pipeline (Milestone 4)

```mermaid
flowchart LR
    D[Discovery cycle<br/>show-all] --> Q[Analysis queue<br/>AI, rules pre-score, AI backfill]
    Q --> C[Career comparison<br/>demonstrated · partial · missing · learning]
    I[☆ Interested / Prepare application] --> A[(applications<br/>1 per job)]
    A --> R[Resume Studio draft<br/>existing generation + validation]
    A --> L[Cover letter draft<br/>verified data only]
    C --> P[Review package]
    R --> P
    L --> P
    P -->|you approve| AP[Resume approved<br/>unsupported claims block]
    AP -->|you click| O[Original application page]
    O -->|you confirm| S[Submitted<br/>self-reported]
```

## Stages

| Stage | Implementation |
|---|---|
| Show all | Discovery runs (`ProfileCriteria.show_all`) never exclude on title, keyword, experience or score. Only your explicit excluded companies/keywords, the India location scope (remote/worldwide always pass) and the posting-age limit apply, and the per-source cap is ignored. Relevance is stored as `matched_terms.relevant` / `mismatches` for ranking. |
| JD analysis | Discovery always queues analysis. Up to `OLLAMA_MAX_ANALYSES_PER_RUN` jobs per pass use Ollama; the rest get an immediate rules pre-score. When the queue is idle the watchdog re-queues 10 rules-only jobs at a time for AI (`ANALYSIS_AI_BACKFILL`), each job upgraded once; unchanged JDs reuse stored AI extractions. Retries and restart recovery use the existing worker. |
| Career comparison | Existing Job Fit (`job-fit-v2`): demonstrated (used in experience/projects, with evidence), partial (listed only), missing evidence, learning/interested (never counted). Shown in the workspace and the review. |
| Resume | `prepare` reuses the job's newest approved/draft/generating Resume Studio version or starts a new generation. The master Career Profile is never modified by this. |
| Application | `applications` table (migration `202612130001`): one row per job (unique), status, linked resume version, cover letter, timestamps. Job, analysis and resume data are referenced, not copied. Activity goes to `job_events` (`application_*`). |
| Cover letter | Deterministic draft: profile name/contact/headline plus required skills you have **demonstrated**, with the saved records showing them. No AI, no partial/learning/missing skills. Editable. |
| Review | One review screen: progress, blockers, job, skill comparison with evidence, resume (status, blockers, PDF/DOCX, edit in Resume Studio), cover letter, details the form may ask for (from your profile and the JD), approve. |
| Approval | Approve calls the existing resume approval, which refuses unsupported claims; then the application is `approved`. |
| Apply | "Go to application page" records `applying` and opens the original apply URL. **Nothing is submitted by the app.** |
| Tracking | "I submitted it" (with confirmation) sets `submitted` (labelled self-reported) and the job status `applied`. Withdraw is available. |

Triggers: ☆ **Interested** (job status `shortlisted`) starts preparation in the
background (`AUTO_PREPARE_ON_INTEREST`, default true). **Prepare application**
in the job workspace does the same and opens the review. Every step is
idempotent, so "Retry preparation" never duplicates completed work.

## API

| Method | Path | Purpose |
|---|---|---|
| GET | `/api/v1/applications` | List (statuses refreshed) |
| POST | `/api/v1/applications` `{job_id}` | Prepare / resume (202) |
| GET | `/api/v1/applications/{id}` | Review package |
| PUT | `/api/v1/applications/{id}` `{cover_letter, notes?}` | Edit |
| POST | `/api/v1/applications/{id}/approve` | Approve resume + package |
| POST | `/api/v1/applications/{id}/open` | Record + return the apply URL |
| POST | `/api/v1/applications/{id}/submitted` | Your confirmation (self-reported) |
| POST | `/api/v1/applications/{id}/withdraw` | Withdraw |

Statuses: `preparing → ready_for_review → approved → applying → submitted`
(or `withdrawn`). A regenerated resume after approval returns the
application to review.

## Not included

Contacts, follow-up reminders, application-form autofill and any automated
submission.
