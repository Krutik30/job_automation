# Career Intelligence & Dynamic Resume Composition (Phase 2)

Status: **Implemented — needs local verification.** Code, migration, tests
and documentation are written; nothing has been compiled, migrated or run.

Phase 2 turns the Career Library ([CAREER_LIBRARY.md](CAREER_LIBRARY.md))
into job-specific resumes: for each job, the relevant parts of the user's
real career are selected (with an explanation for each), the user reviews and
changes the selection, and Resume Studio composes the resume from that
selection only. The Master Career Profile stays the single source of truth;
nothing is copied into new master records.

User-facing guide: [user-guide/04-resumes-and-applications.md](../user-guide/04-resumes-and-applications.md).
Decision record: [0007](../decisions/0007-dynamic-resume-composition.md).

## 1. Workflow

```mermaid
flowchart TD
    L[Master Career Library<br/>records, contributions, tracks, tags, evidence, approved variants] --> B[Resume Blueprints<br/>defaults per kind of resume]
    J[Job from Job Inbox] --> A[Analyse job description<br/>AI via gateway, rules fallback]
    A --> M[Matching engine<br/>requirements × career assets]
    L --> M
    B --> M
    M --> S[Job-specific selection<br/>recommended + reasons]
    S -->|include / exclude / reorder / wording / sections| S
    S --> R[Resolve → Composition snapshot]
    R --> G[Resume Studio generation<br/>composed profile only]
    G --> V[Draft version → edit → approve]
    V --> AP[Application package]
```

1. Maintain the Career Library (Career Profile page).
2. Organise assets into tracks and tags.
3. Create Resume Blueprints (Career Profile page).
4. Open a job in Resume Studio → **1. Career selection** → *Analyse*.
5. Review the requirements and the recommended evidence (with reasons).
6. Change the selection; **Save selection**.
7. **2. Generate tailored resume** (composes from the saved selection).
8. Edit and approve the version.
9. The application package links the approved version (unchanged pipeline).

## 2. Phase 1 review: findings and fixes

| Finding | Fix (migration `202612220001` unless noted) |
|---|---|
| Rewording a line in the employment form archived the contribution and created a new one, losing its tags, tracks, evidence links and variants | `career_contributions_from_achievements()` pairs a removed line with the new line at the same position and **updates the text of the same contribution**; true removals are still archived |
| Two concurrent Career Library writes could leave `achievements` without one of the lines (the rebuild used a statement snapshot taken before the other transaction committed) | `career_achievements_from_contributions()` locks the employment row first (`FOR UPDATE`), then rebuilds from a fresh snapshot; writes only when the array changes |
| Approved variants returned to draft only when the text changed through the Library API | `trg_contribution_text_changed` (database) does it for every path; the duplicate Rust code was removed (`library.rs`) |
| Restoring a line could un-archive several identical contributions; a rewording could duplicate a sibling's text | Restore picks one archived contribution and only when no active one has the text; `update_contribution` rejects a text or restore that would duplicate an active sibling (409); `uq_career_contributions_active_text` (created only when existing data allows) |
| Ownership of polymorphic references was enforced only in the API | `career_asset_owner()` + BEFORE triggers on tag links, track items, evidence links (both ends), blueprint items and selection items; composite `(id, user_id)` foreign keys (NOT VALID, enforced for new rows) for track items, tag links and variants; `career_contribution_integrity` (parent belongs to the user's profile; a contribution never moves to another record) |
| Unique-violation messages always said "track or tag" | Message chosen by constraint name (`library.rs`) |
| Imported projects had no contributions | Approved imported project outcome lines become project contributions (`source = import`, `source_import_id`), never altering existing ones (`api/resume.rs`) |

### Final review fixes (migration `202612230001`)

| Defect | Fix |
|---|---|
| Deleting a contribution (or its employment/project) failed when a job selection used one of its approved wordings: the variant's `SET NULL` re-ran the item ownership check against the row being deleted | Ownership triggers re-check only when the reference changes; a wording is checked only when set or changed |
| Unselected evidence notes reached the AI: the composed profile kept all evidence and the story / rewrite prompts include up to 15–20 notes | The composed profile keeps only evidence linked (`career_evidence_links`) to a selected record, line, skill, education or certification |
| Deselecting older roles reduced the stated years of experience (prompts) and marked true "N years" statements unsupported (validator) | `MasterProfile.total_years_override` (not serialized) carries the whole dated history into the composed profile |
| A tag alone made a requirement *partial*; a tag or a learning skill could appear as weak support | Tag-only matches are **missing** (listed as evidence gaps); learning/interested skills get no support of any kind |
| Approved wording text earned requirement points | Points and requirement links come from the original fact only |
| A skill fallback matched dictionary terms loosely ("Go" in "go live"); two-word responsibilities matched on one word | Dictionary terms use only their aliases and case rules; other terms need ≥3 characters; two-word phrases need both words |
| A learning/interested skill could be ticked into the resume | `PUT /selection` rejects it (400); the plan drops it with a note (also for selections saved earlier); the checkbox is disabled |
| A re-analysis could overwrite a save made while it ran | The analysis upsert requires the revision it read (409 otherwise) |
| JD coverage, Readiness and the length estimate counted sections the export does not render | `validate::resume_text` and `estimate_pages` follow `section_order`; the preview uses the export's fallback rule |
| A re-import that replaced an employment re-added a line the user had reworded | Contributions keep `source_text` (first recorded text); replace imports skip a line that is the original of an active, reworded contribution. A line the user **archived** is restored as the same contribution (same id and associations); project outcome imports likewise |
| Snapshot immutability and the version's selection/blueprint owner were enforced only in code | `trg_resume_versions_selection` |

Unchanged and verified by reading: link cleanup on deletion, partial `PUT`
updates of career records, append-only import replacement, per-user scoping
of every Library query, variant number check before approval.

## 3. Data model added

```text
resume_blueprints (user) ─┬─ resume_blueprint_items (prefer | exclude → asset or tag)
                          └─ track_id → career_tracks
jobs ── job_resume_selections (one per user × job; revision; settings; jd_analysis; requirements)
            └─ job_resume_selection_items (every candidate asset: included, recommended,
               origin, user_override, variant_id, position, score, reasons, requirement_keys, options)
resume_versions + selection_id, selection_revision, blueprint_id, selection_snapshot
```

| Table | Key rules |
|---|---|
| `resume_blueprints` | Unique `(user_id, lower(name))`; one default per user; default cannot be archived; `section_order ⊆ {summary, skills, experience, projects, education, certifications}`; limits checked (roles 1–20, bullets 1–15, projects 0–10, skills 0–60, pages 1–3) |
| `resume_blueprint_items` | Composite FK `(blueprint_id, user_id)` CASCADE; asset ∈ experience, project, skill, education, certification, contribution, **tag**; owner checked by trigger; removed when the asset is deleted |
| `job_resume_selections` | Unique `(user_id, job_id)`; composite FK `(job_id, user_id) → jobs` CASCADE; blueprint/track SET NULL and owner-checked; `revision` increases on every save/analysis |
| `job_resume_selection_items` | PK `(selection_id, asset_type, asset_id)`; composite FK to the selection; `variant_id` only for contributions and only that contribution's variant (trigger); owner checked by trigger; removed when the asset is deleted |
| `resume_versions` (new columns) | `selection_id` / `blueprint_id` SET NULL; `selection_revision`; `selection_snapshot` written once at generation |

## 4. Matching engine (`composition/matching.rs`)

Pure, deterministic, unit-tested. Input: the JD analysis (`JdProfile`), the
user's **Inventory** (profile records, active contributions, approved
variants, tags, track items, evidence links, learning/interested skills) and
**Preferences** (track, blueprint prefer/exclude, settings).

### 4.1 Requirements

Built from the JD: required skills, preferred skills, technologies (tools),
responsibilities (≤10), domain knowledge, mandatory/desirable qualifications
and minimum years. Each is classified:

| Support | Meaning |
|---|---|
| **strong** | Stated in an employment, contribution, project, certification, education record or a saved evidence note |
| **partial** | Only listed in the skills table (no work record describes it) |
| **missing** | Not found, only matched by a **tag**, or only a *learning/interested* skill. Listed as an evidence gap under *Will not be claimed* |

Years: dated work history (overlaps merged) ≥ minimum → strong; ≥ 75 % →
partial; otherwise missing. A JD keyword is never treated as something the
user has.

Matching: skills and tools use the existing skill dictionary and aliases
(`jobs::skills::mentions`); other requirements match on skills named in the
requirement or on significant-word stems (≥1 of 1–2 words, ≥2 of 3–5, ≥3
otherwise).

### 4.2 Ranking (relevance points 0–100, every point explained)

Points and requirement links come from the **original** contribution text;
approved wordings are chosen for presentation but are not extra evidence.

| Signal | Points | Applies to |
|---|---|---|
| Required skill/tool shown | 20 (preferred 10) | contributions, projects, descriptions |
| Responsibility / domain / qualification | 12 / 8 / 6 | same |
| Tag matching a requirement (hint, max 8) | 4 | contribution and its parent |
| Track membership primary / secondary | 10 / 5 (parent: 6 / 3) | all |
| Blueprint preference | 10–20 | all; *exclude* removes from the default selection |
| Recency: current / ≤2 y / ≤5 y | 8 / 6 / 3 | contributions, employment (projects half) |
| Linked evidence | 4 | contributions |
| Achievement stating a number | 2 | contributions |
| Title similarity | 8 per shared word (max 16) | employment |

Default selection: the `max_experiences` most recent roles (employment
history) plus older relevant ones; per role the best matching lines up to
`max_bullets_per_experience` (fewer for older roles), or the first two lines
when none matches; projects with requirement matches up to `max_projects`;
matching, track and preferred skills first, then other listed skills up to
`max_skills`; learning skills never; education and non-expired
certifications by default. Approved variants are chosen by preferred angle,
track or better requirement coverage. Points order the list; they are not a
probability.

### 4.3 Job Fit vs Resume Readiness

- **Job Fit** (existing, `job_analyses.fit_score`): how well the career
  evidence matches the role. The selection screen shows it next to the
  requirement support summary.
- **Resume Readiness** (`composition/readiness.rs`, computed for versions
  composed from a selection): requirements shown (40 — only requirements the
  records support), verified statements (30), results communicated (10),
  length vs target pages (20), measured on the text the export renders.
  Missing evidence lowers Job Fit, never Readiness.
- **Evidence gaps** (requirements with support *missing*): shown in the
  selection as *will not be claimed*; they are about the career records, not
  about the resume.

| Question | Indicator | Changes when you… |
|---|---|---|
| Does my career match this role? | Job Fit + requirement support | add true evidence to the Career Library |
| What must the resume not claim? | Evidence gaps | add evidence (only if true) |
| Does this resume present the selected evidence well? | Resume Readiness | change the selection, wording, sections or length |

### 4.4 Where semantic matching would help (not implemented)

Lexical matching misses paraphrases ("built data pipelines" vs "ETL
development"). An embedding or AI similarity step would be safe **only for
ranking and suggestions**: it may propose that a contribution is relevant to
a requirement, shown as "possibly related — confirm", but must never change a
requirement's support level, which stays tied to text stated in a record or
confirmed evidence. Running it through the AI gateway would also send
contribution text to the provider, so it would need the same per-user
consent and routing as other AI tasks, ideally a local model.

## 5. Job-specific selection (`composition/selection.rs`)

- `analyze`: loads the job (scoped), reuses the stored JD analysis unless
  asked to re-read it (AI through the gateway with `CallContext.purpose =
  "resume"`, rules fallback), resolves blueprint (explicit → current →
  matching name/track → default), track (explicit → current → blueprint →
  default track) and settings, runs the engine, **keeps items the user
  changed** (`user_override`), and replaces the items in one transaction
  (upsert + `jsonb_to_recordset` bulk insert).
- `save`: optimistic concurrency on `revision` (409 when stale); validates
  types, ownership of added assets and that a chosen variant is an approved
  variant of the same contribution; marks changed items `user_override`.
- `restore`: re-analysis without the user's choices.
- `resolve` / `compose`: included, available items in the user's order →
  `Composition` (experiences with ordered lines and chosen wordings, projects,
  skills, education, certifications, settings, requirements, JD analysis).
  A job without a selection gets the recommended one first (with a note).

A view (`SelectionView`) adds labels, approved variant options, evidence
titles, tags, availability (archived/deleted assets), the requirement
summary, the job's Job Fit and a blueprint suggestion. Bounded: a fixed
number of queries per request, no per-item queries.

## 6. Dynamic Resume Studio

`store::start_generation` is unchanged for callers (API and application
preparation). In the background task, `prepare_plan` resolves the selection,
writes `selection_id`, `selection_revision`, `blueprint_id` and the
**immutable `selection_snapshot`** on the version, and builds a `Plan`:

- `Composition::plan(master, live)` → a composed `MasterProfile` containing
  only the selected records in the selected order; employment
  `achievements` = the selected lines (current wording), descriptions only
  when chosen; project outcomes = selected project contributions. Lines
  removed/archived since the selection was saved are left out; wordings no
  longer approved fall back to the original (with notes).
- `generate::generate_composed` builds the resume from the composed profile:
  the stored JD analysis is reused (no second AI call), the story and summary
  see only selected records (minimum data to the AI), AI rewording respects
  `ai_tailoring`, at most one bullet per selected line, uncited selected
  lines are kept with their saved wording, records using approved variants
  are never reworded, approved variants replace their original line and are
  validated like any bullet (`origin = "variant"`). Section order and skill
  limits follow the settings. Questions and JD coverage still use the whole
  profile, so gaps are reported, not invented.
- `regenerate_section` on a composed version re-plans from its snapshot with
  the current wording.
- `ResumeContent.section_order` drives DOCX/PDF/TXT export and the preview.

Existing versions without a snapshot keep working exactly as before.
Approved versions stay read-only; applications keep pointing at their exact
version.

## 7. Resume import

Unchanged review/approval flow ([resume-studio.md §11](../backend/resume-studio.md)).
Approved employment lines become contributions (`source = import`), approved
project outcome lines become project contributions, both traced to the
import; replacing a record is append-only for list fields and never changes
existing contributions or their associations.

## 8. AI and privacy

Data paths into the gateway (traced in code):

| Step | What is sent | Scope |
|---|---|---|
| Selection: JD analysis (`jd::analyze`) | Job title, company, location, type, description | No career data (skill names only feed the local rules baseline) |
| Matching, gaps, Readiness | — | Deterministic, no AI |
| Generation: career story, experience/project rewrites, headline/summary | Composed profile: profile headline/summary, selected records and lines, selected skills, education, certifications, evidence linked to them, total years | Never unselected records or unlinked evidence |
| Section regeneration | Same, rebuilt from the version's snapshot | Same |
| Variant draft (Career Library) | One contribution and its record | One record |
| Resume import extraction | The uploaded resume text | The user's own document |

Versions generated before Phase 2 (no snapshot) still regenerate from the
whole profile, as they did when they were created.

- Only the existing gateway is used (`jobs::ollama` → `ai::gateway`): per-user
  route, consent, budget, local-only/cloud-only policies and credential
  protections apply unchanged.
- Prompts contain only the caller's data and, during generation, only the
  **selected** records.
- AI never approves anything: variants stay drafts, selections are the
  user's, resume versions need explicit approval; the engine itself is
  deterministic and never calls AI.

## 9. API

See [API_DOCUMENTATION.md §8b](../backend/API_DOCUMENTATION.md).

## 10. Known limitations

- Matching is lexical (dictionary skills + word stems); synonyms outside the
  skill dictionary are not recognised. The AI JD analysis improves the
  requirement list, not the matching.
- Experience descriptions are used or skipped as a whole (no per-sentence
  selection); per-line control is through contributions.
- A blueprint change does not update selections already saved for jobs until
  the user re-analyses them (by design: a job's selection is the user's).
- Readiness length is an estimate (characters per line, lines per page).
- Composite ownership foreign keys are `NOT VALID` for pre-existing rows; the
  triggers and API checks cover new writes.
- Still enforced only in application code: that a resume version's
  `selection_snapshot` matches its `selection_id` revision; JSONB contents of
  `settings`, `requirements` and `reasons`; the 30/2000-item request limits.
- A re-import restores archived lines (by your choice). A line that was
  reworded *and then* archived is not matched to that contribution, so a
  re-import adds it again as a new contribution.
- Concurrent analyses of the same job are serialised by the revision check
  (the second gets 409), not merged.
- Everything above is implemented but has not been compiled, migrated or run.
