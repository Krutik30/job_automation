# Resume Studio

Job-specific, evidence-backed resumes generated from the career profile.

Code: `backend/src/resume/` (`mod.rs`, `profile.rs`, `jd.rs`, `story.rs`,
`generate.rs`, `validate.rs`, `store.rs`, `export.rs`, `zip.rs`, `import.rs`),
API `backend/src/api/resume.rs`, UI `frontend/src/components/ResumeStudio.tsx`
(+ `.css`), client `frontend/src/api/resume.ts`. Migrations
`202612080001_resume_studio.sql`, `202612080002_resume_studio_constraints.sql`.
Tests: unit tests in each module, `backend/tests/resume_test.rs` (mock Ollama;
database tests skipped without `DATABASE_URL`).

Status: **Implemented — needs local verification** (the code has not yet been
compiled and run by the developer after the last review pass).

## 1. Principles

- The **career profile** (`user_profiles`, `work_experiences`, `projects`,
  `skills`, `education`, `certifications`, `career_evidence`) is the single
  source of truth. Resume Studio reads it; it never copies it into new tables
  and never edits it, except through explicit user actions that **add**
  evidence (§6, §9).
- Employers, titles, dates, education, certifications and skills are copied
  from records, never generated. Ollama only rewrites wording and must cite
  record ids.
- Every statement ("claim") carries its evidence links and a status.
  Unsupported or unconfirmed statements never reach an approved resume or an
  export.
- Imported resumes and job descriptions are untrusted input: they are passed to
  the model inside delimited blocks, and every model output is validated
  deterministically before it is stored.

## 2. Workflow

```mermaid
flowchart TD
    J[Job from Job Inbox] --> A[Analyze job description<br/>optional preview]
    J --> G[Generate tailored resume]
    G --> JD[JD analysis<br/>Ollama → rules fallback]
    JD --> ST[Career story<br/>Ollama → rules fallback]
    ST --> BASE[Base content from records<br/>all claims verified]
    BASE --> TW[AI rewrites experience, projects,<br/>headline, summary]
    TW --> V[Validator: evidence, numbers,<br/>technologies, scope verbs]
    V --> D[Draft version]
    D -->|edit / regenerate section / confirm| D
    D -->|approve, no blockers| AP[Approved — read-only]
    AP -->|create editable copy| D2[New draft version]
    AP --> X[Export DOCX / PDF / TXT]
```

UI: Job Inbox → open a job → **Open in Resume Studio**, or pick the job in the
Resume Studio dropdown. Then **1. Career selection** (analyse the job, review
and save which parts of the career to use) and **2. Generate tailored
resume**.

**Phase 2 — composition from a job-specific selection.** Generation no longer
uses every record: it composes from the job's saved career selection (created
with the recommendations when missing) through a filtered profile containing
only the selected records and lines, in the selected order, with the chosen
approved wordings. The selection is stored on the version as an immutable
snapshot (`selection_snapshot`, `selection_revision`). Details:
[CAREER_INTELLIGENCE.md](../architecture/CAREER_INTELLIGENCE.md). The
`POST /resume/jd-analysis` preview endpoint remains for API compatibility; the
UI shows the analysis inside the career selection instead.

## 3. JD analysis (`jd.rs`)

The rules analyzer (`jobs/analysis.rs`) always runs and is the baseline. With
Ollama configured, the model returns a structured profile (target role,
seniority, role family, required vs preferred skills, responsibilities,
minimum years, technologies, domain knowledge, keywords, expected
achievements, mandatory/desirable qualifications). Empty model fields keep the
baseline; bad output falls back to the rules result. `source` is `ai` or
`rules`.

`POST /api/v1/resume/jd-analysis` returns this analysis for a job without
storing it.

## 4. Career story (`story.rs`)

Ollama ranks real experiences and projects for the role, writes a positioning
label, narrative, progression and specialization, links records, and lists
questions where the job needs something the records do not show. References to
unknown record ids are dropped. Without Ollama, a rules story ranks records by
keyword overlap and positions with the most recent real title.

## 5. Generation (`generate.rs`)

With a selection (`generate_composed`, the API path since Phase 2), the steps
below run on the **composed** profile: only selected employment lines,
projects, skills, education and certifications; the stored JD analysis is
reused; at most one AI bullet per selected line and uncited selected lines
are kept with their saved wording; records using approved variants are not
reworded; `ai_tailoring = false` skips AI rewording; the summary is skipped
when the selection leaves it out; skills follow `max_skills`; the section
order is stored in `content.section_order` and used by preview and export.
Questions and coverage still use the whole profile. The numbers below
(5 experiences, 3 projects, 40 skills) apply to the legacy whole-profile path.

1. Base content from records: header, headline (saved headline or latest
   title), summary (saved summary sentences), skills (career skills + project
   technologies, JD matches first, up to 40 included), experience (all,
   bullets = description sentences + achievements), projects (story/relevance
   ordered, up to 3 included), education, certifications. All claims are
   `verified`.
2. With Ollama: the 5 most relevant experiences are rewritten (5 bullets for the
   top 2, 3 for the rest), included projects (1–3 bullets each), then headline
   and summary. Each output is validated (§6). If none of an entry's AI bullets
   is usable, the saved wording is kept and a warning is added.
3. An unreachable Ollama, missing model or timeout stops further AI calls for
   that generation; the remaining sections keep saved wording. Without
   `OLLAMA_MODEL`, the resume is assembled from records only.
4. Questions for the user (required skills not found in the profile, missing
   years, experiences without details) and JD keyword coverage are computed.

Generation runs in the background; the version is `generating` until done
(poll `GET /resume/versions/{id}`). One generation per job at a time (`409`).
A crash marks the version `failed`; a backend restart marks interrupted
generations `failed`.

## 6. Evidence validation (`validate.rs`)

Each statement must cite at least one real record id (a bullet always cites
its own experience/project). Then:

| Check | Result when it fails |
|---|---|
| Every number/metric appears in the cited records | `unsupported` |
| "N years" not more than the dated work history | `unsupported` |
| Technology not anywhere in the profile | `unsupported` |
| Technology in the profile but not in the cited record | `needs_confirmation` |
| Leadership/ownership verb (led, owned, managed, architected, mentored…) not supported by the cited record | `needs_confirmation` |
| Model flagged "adds new information" | `needs_confirmation` |

Otherwise the claim is `verified` (same wording as a record) or `rewritten`.
`user_confirmed` is set only by the user (§9). Exportable statuses:
`verified`, `rewritten`, `user_confirmed`. Unsupported statements are
excluded and cannot be re-included without editing.

## 7. Editing (`store.rs`)

`PUT /resume/versions/{id}` accepts the edited content of a **draft**. The
server keeps facts from the stored version (header, titles, companies, dates,
project names/technologies, education, certifications) and only accepts the
user's text, include/exclude choices and accept/reject decisions. Changed or
new statements are re-validated; client-supplied statuses are ignored.
Limits: ≤ 600 characters per statement, ≤ 30 bullets per entry, ≤ 12 summary
sentences. Saves only apply while the version is still `draft`.

`POST /resume/versions/{id}/regenerate` `{ "section": "headline|summary|skills|experience|projects|education|certifications", "record_id": null }`
regenerates one section (or one experience/project with `record_id`). Skills,
education and certifications re-sync from the profile without AI; the other
sections need Ollama (`502` when unavailable).

## 8. Versioning and approval

`resume_versions` rows are per job (`version_number` unique per job). Each
version stores: `job_id`, `job_title`/`job_company` snapshot, `profile_id`,
`profile_snapshot` (career data used) and `profile_hash`,
`source_import_id`, `jd_analysis`, `story`, `content`, `coverage`, `questions`,
`warnings`, `model`, `status`, timestamps, `approved_at`,
`parent_version_id`. Responses add `profile_changed` (the profile changed
after generation) and `approval_blockers`.

Status: `generating` → `draft` → `approved` → `superseded`, or `failed`.

- Approval is blocked while any included statement is `needs_confirmation` or
  `unsupported`, or no experience/project is included.
- Approving supersedes the previously approved version of the same job in one
  transaction; at most one approved version per job (unique index).
- Approved and superseded versions are read-only. **Create editable copy**
  (`POST /resume/versions/{id}/duplicate`) makes a new draft with the next
  version number and `parent_version_id`.

## 9. Confirming statements and answering questions

- **I confirm this is true** (`POST /resume/versions/{id}/claims/{claim_id}/confirm`, optional `{ "note": "…" }`):
  allowed for `needs_confirmation` statements and for `unsupported`
  statements the user wrote/edited (AI-written unsupported statements must be
  reworded first). Adds a `career_evidence` note to the profile and marks the
  statement `user_confirmed`, in one transaction.
- **Save to my profile** on a question creates a `career_evidence` note
  through the existing career API. Regenerate to use it.

## 10. Export (`export.rs`, `zip.rs`)

`GET /resume/versions/{id}/export?format=docx|pdf|txt[&disposition=inline]`.
Single-column ATS-friendly layout with standard headings (Professional
Summary, Technical Skills, Professional Experience, Selected Projects,
Education, Certifications); no tables, images or text boxes. Only exportable
statements are rendered. DOCX is a minimal Office Open XML package written
with an in-house ZIP writer (deflate via `flate2`); PDF 1.4 uses the standard
Helvetica fonts with WinAnsi encoding (characters outside it become `?`).
File names are sanitized to ASCII. Export works for drafts too (only final
statements are included); export history is not recorded yet.

## 11. Resume import (`import.rs`, `import/rules.rs`)

Upload (`POST /resume/imports`): PDF, DOCX or UTF-8 text, validated by
content (magic bytes) and name; `.doc` and scanned PDFs are rejected with a
reason. The original and its text are stored unchanged (`FILE_STORAGE`
decides where the bytes live) with size and SHA-256.

Extraction (`POST /resume/imports/{id}/extract?mode=auto|ai|basic`):

- **AI** through the gateway (`CallContext.purpose = "resume_import"`), so the
  task route, user consent and budgets apply. The prompt forbids inventing
  anything and asks for verbatim bullets; contact details are never asked of
  the model (rules extract them).
- **Basic** rules (no AI): section headings, contact details, date ranges,
  bullets, "Label: a, b" skill lists. Every basic proposal is `uncertain`.
- `auto` uses AI when configured and falls back to basic on failure, with a
  notice. Earlier decisions (added/updated/rejected) survive re-extraction.

Review: each proposal has `kind` (profile, experience, project, skill,
education, certification), `data` named like the target columns,
`duplicate_of` (re-checked at apply time), `notes` (employer/title/dates/
achievements/numbers not found verbatim), `uncertain`, `source_excerpt` and
`status`.

Apply (`POST /resume/imports/{id}/apply`): one transaction with the import
row locked. Edits are validated per field (`merge_edit`), values are clipped
to their column limits, duplicates are skipped unless explicitly replaced
with `confirm_replace`, personal details fill only empty fields unless
replaced, and every write is recorded in `resume_import_records`. Only
approved proposals ever reach the profile.

Career Library (Phase 1): approved employment achievement lines become
`career_contributions` (`source = import`, `source_import_id`). Replacing an
existing record is append-only for list fields (`achievements`,
`technologies`), so existing contributions with their tags, tracks and
variants are never overwritten. See
[CAREER_LIBRARY.md](../architecture/CAREER_LIBRARY.md).

## 12. Coverage and Resume Readiness

Versions composed from a selection also return `readiness` (Resume
Readiness: supported requirements shown, verified statements, results
communicated, length vs target pages). It is separate from Job Fit and is
not a hiring probability. See
[CAREER_INTELLIGENCE.md §4.3](../architecture/CAREER_INTELLIGENCE.md).

### Coverage (keyword view)

Coverage compares JD required/preferred skills and keywords with the
exportable resume text and the whole profile: score 0–100 (required terms count
double), terms in the profile but not in the resume, and required terms with
no evidence anywhere. It is a keyword-coverage indicator, not an employer ATS
simulation. The multi-dimension **Resume Readiness Score** is planned
(Milestone 3).

## 13. API summary

| Method & path | Purpose |
|---|---|
| `POST /resume/jd-analysis` | `{ job_id }` → `{ job_id, analysis, warnings }` (not stored) |
| `GET /resume/versions?job_id=` | Version summaries (newest first) |
| `POST /resume/versions` | `{ job_id }` → `202` generating version |
| `GET /resume/versions/{id}` | Full version |
| `PUT /resume/versions/{id}` | `{ content }` save draft edits |
| `POST /resume/versions/{id}/regenerate` | `{ section, record_id? }` |
| `POST /resume/versions/{id}/claims/{claim_id}/confirm` | `{ note? }` |
| `POST /resume/versions/{id}/approve` | Approve (`409` with blockers) |
| `POST /resume/versions/{id}/duplicate` | Editable copy → `201` |
| `GET /resume/versions/{id}/export?format=` | DOCX / PDF / TXT download |
| `GET /resume/imports`, `POST /resume/imports` | List / create import |
| `GET /resume/imports/{id}` | Import with proposals |
| `POST /resume/imports/{id}/extract`, `/apply` | Extract records / add selected records |

## 14. Known limitations

- Not yet compiled and run by the developer after the last review — see
  `docs/engineering/development.md` for the local verification steps.
- Resume Readiness exists only for versions composed from a selection; no
  export history yet.
- PDF uses standard fonts: non-Latin characters are replaced.
- Generation quality and duration depend on the local model; large profiles
  are truncated in prompts (`OLLAMA_NUM_CTX`).
