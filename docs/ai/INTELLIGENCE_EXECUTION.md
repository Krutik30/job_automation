# Intelligence execution policy

Code: `backend/src/ai/policy.rs`, enforced in `jobs::ollama::config`,
`jobs::intelligence::analyze_and_store`, `resume::jd::analyze`,
`resume::generate::generate_composed`. Inventory: [AI_USAGE_INVENTORY](AI_USAGE_INVENTORY.md).

## Independent controls

| Control | Where | Effect |
|---|---|---|
| Backend selection | browser | which server; never changes AI |
| `AI_EXECUTION_ENABLED` | server env | **false overrides every mode** (rules only) |
| `INTELLIGENCE_MODE` | admin setting | rules_only · hybrid (default) · ai_enhanced |
| Provider routes, consent, budgets | AI gateway | unchanged; checked on every call that happens |
| `EMBEDDING_EXECUTION` | server env | embeddings only; independent of the two above |
| `VECTOR_STORAGE`, `SEMANTIC_SEARCH_ENABLED` | env / admin | vector use only |
| Per-feature preferences | selection settings (AI rewording), explicit buttons | user-level opt-in |

The browser cannot override any server restriction. There is no
AI-versus-Rust comparison mode.

## Modes

- **rules_only** — `ollama::config()` returns `None`: no request is built, no
  Ollama probe, no worker task. AI-only buttons explain the mode.
- **hybrid** — orchestration below; AI only for unresolved dimensions or an
  explicit request.
- **ai_enhanced** — previous behaviour: AI interpretation whenever available
  and permitted.

## Orchestration (hybrid)

1. Run the Rust analysis.
2. Compute unresolved dimensions (`jd_uncertainty`):
   - *requirements*: fewer than two skills recognised in a description of 600+ characters;
   - *structure*: no responsibilities in a long description;
   - *experience*: experience mentioned without a number of years;
   - *seniority*: unclear in a long description;
   - *conflicts*: ambiguities found by the rules.
   A low relevance or fit score is **never** a dimension.
3. Decide (`policy::decide`): skip, or call for the listed dimensions;
   explicit user requests are honoured.
4. Global availability, consent, provider configuration and budgets are
   checked by `ollama::config` and the gateway.
5. Payload minimisation: postings only for JD analysis; selected records only
   for writing.
6. Output validation: JD claims must appear in the posting; resume claims
   must be supported by evidence.
7. Fallback: the deterministic result is always saved when AI is skipped or
   fails.
8. Record: the analysis warnings state why AI was used or skipped; the
   gateway records usage metadata (never prompts).

Bulk work is filtered and ranked by Rust first (discovery filters, fit,
selection ranking); jobs are never sent to a model to pick the best ones.

## Caching

| Cache | Key | Scope |
|---|---|---|
| Stored AI JD extraction | prompt version + model + posting fields | per job (owned) |
| Selection JD analysis | stored on the selection | per user and job |
| Gateway in-flight dedup | user + purpose + request body | per user, only while running |
| Requirement vectors | text hash + model | per user |

Nothing user-specific is shared across users.
