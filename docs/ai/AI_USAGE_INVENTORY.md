# AI usage inventory

Every place the application can invoke a language model or an embedding
model, from a full static inspection of the backend (December 2026). All
language-model calls go through one function, `jobs::ollama::chat`, which
hands the request to the AI gateway (`ai::gateway::execute`) — Ollama
direct, Ollama compute nodes (`ai_tasks` queue) or Gemini / OpenAI /
Anthropic. Provider SDKs are not used (plain HTTPS). The frontend never
calls a provider. Embeddings use a separate path (`vectors::embed`).

Classes: **DETERMINISTIC** (no model) · **HYBRID** (rules first, model only
for justified gaps) · **AI_OPTIONAL** (explicit user action; rules/manual
alternative exists) · **AI_ONLY** (no equivalent without a model) ·
**REMOVE** (unnecessary call removed).

## Language-model call sites (8)

| # | Feature | File / function | Input sent | Output | Mandatory? | Deterministic replacement | Class |
|---|---|---|---|---|---|---|---|
| 1 | Job Inbox JD analysis | `jobs/jd_extract.rs::extract`, via `jobs/intelligence.rs::analyze_and_store` | job posting only (no career data) | skills, years, seniority, responsibilities (validated against the text) | No | `analysis::analyze_jd` rules | **HYBRID** — called only for unresolved dimensions (`ai::policy::jd_uncertainty`) or a manual *Analyze*; stored result reused while the input hash is unchanged |
| 2 | Resume JD profile | `resume/jd.rs::analyze` (Resume Studio, career selection) | job posting | `JdProfile` | No | `jd::from_rules` | **HYBRID** — skipped when the rules resolved the posting; the selection's stored analysis is reused by generation (no second call) |
| 3 | Career story | `resume/story.rs::synthesize` | JD profile + selected career records | positioning narrative | No | `story::rules_story` | **REMOVE** in rules-only/hybrid (one call fewer per resume); kept in ai_enhanced |
| 4 | Experience bullet rewording | `resume/generate.rs` (per selected role) | JD profile + selected contributions | reworded bullets, each validated against evidence | No | your own approved wording | **AI_OPTIONAL** — only when the selection allows AI rewording |
| 5 | Project rewording | `resume/generate.rs` | selected projects | bullets | No | own wording | **AI_OPTIONAL** |
| 6 | Summary / headline | `resume/generate.rs` | selected records | summary text (validated) | No | rules summary from records | **AI_OPTIONAL** |
| 7 | Resume import extraction | `resume/import.rs` | uploaded resume text | proposed records for review | No | `import::basic` | **AI_OPTIONAL** (user picks *Extract with AI* or *Basic*) |
| 8 | Wording drafts | `library.rs::draft_variant` | one contribution + angle | draft wording (never auto-approved) | No | write it yourself | **AI_OPTIONAL** (explicit button) |

Support paths that touch models but are not generation: `api/search.rs::ai_status`
and `jobs/ollama::status` (reachability probe; skipped in rules-only and with
AI execution off), the worker pre-flight in `jobs/worker.rs::ai_mode`, the
compute-node worker binary (`bin/ai_worker.rs`, executes queued calls).

## Embedding call sites (3, separate controls)

| Feature | File | Input | Class |
|---|---|---|---|
| Background indexing | `vectors::index_batch` | job title + first 2000 chars; contribution text; project name + description | optional, local only |
| Evidence suggestions | `vectors::suggest_evidence` | requirement texts (cached by hash per user) | optional |
| Natural-language search | `vectors::search_api::run` | the query (not stored) | optional, word-search fallback |

## Never AI (verified deterministic)

Discovery, region classification, deduplication (all levels), ranking and the
Job Fit Score (`job-fit-v2`), evidence classes and coverage, career-selection
matching (`composition/matching.rs`), Resume Readiness, claim validation,
cover-letter drafts (`applications`), exports, the Resume Store, Discovery
Intelligence, CRUD, filtering, sorting, scheduling, status changes,
diagnostics. Interview preparation has no AI feature (Interview Studio is
planned). Career tagging and track suggestions are rule-based.

## Privacy notes

- Job postings (1, 2) contain no user data.
- 3–8 send career data: only selected records and linked evidence; email
  and phone are removed for online providers; consent per provider and
  budgets apply; strict routes never fall back to another provider.
- Embeddings are sent only to the configured local endpoint; no online
  embedding provider exists in this build.
- Caches are per user: the gateway's in-flight key includes the user; stored
  analyses are per job (owned); requirement vectors are per user.

## Avoided repetition

- JD analysis reused while `input_hash` (prompt version + model + posting
  text) is unchanged.
- Generation reuses the selection's stored JD analysis.
- Hybrid skips clear postings entirely; the career-story call is gone outside
  ai_enhanced.
- Background backfill only upgrades rules-only analyses once per job.
- Embeddings are re-computed only when the content hash, model or
  `EMBEDDING_VERSION` changes.
