# Vector intelligence and embedding providers

Code: `backend/src/vectors/` (`mod.rs`, `search_api.rs`), migration
`202612240003_intelligence_vectors_integrity.sql`, API
`/search/semantic`, `/system/vectors`. UI: search-by-meaning boxes (Discover,
Career profile), *Possibly related* hints in Career selection, System
configuration → Intelligence and vectors.

**Principle:** embeddings are derived data for retrieval. They never prove a
skill, never merge jobs, never override exclusions, approved wording or user
selections. PostgreSQL rows remain the source of truth; vectors are rebuilt
from them.

## Storage decision

| Option | Decision |
|---|---|
| Separate vector database | Rejected for now: no demonstrated need; adds infrastructure (ADR 0004). |
| pgvector column + index in the migration | Rejected as mandatory: `CREATE EXTENSION` would break every deployment without the extension. |
| **`REAL[]` in PostgreSQL + exact similarity in SQL** (default `VECTOR_STORAGE=postgres`) | **Chosen baseline.** Portable, no extension. Search is per user, per model, per type, with a LIMIT; vectors are unit-normalised so similarity = dot product. Suits personal-scale data (hundreds to low thousands of rows per user). |
| pgvector at query time (`VECTOR_STORAGE=pgvector`) | Optional: when the DBA installed the extension, distance is computed with `real[]::vector`. ANN indexes (HNSW/IVFFlat) need a typed column per dimension — **planned only after benchmarking** shows the exact scan is too slow. |

## Tables

- `embedding_models` (provider, model, dimensions, version).
- `vector_entries` (user_id, entity_type job/contribution/project/requirement,
  entity_key, model_id, content_hash, dimensions, embedding, status
  pending/indexed/failed, attempts, error, indexed_at). Unique per
  (user, type, key, model). Indexed rows must have the declared dimension.
- Deletion triggers on `jobs`, `career_contributions`, `projects` delete their
  vectors; deleting a user cascades.

## Embedding execution (independent of conversational AI)

`EMBEDDING_EXECUTION`: `disabled` (default) · `local` · `hybrid` · `online`.
Only **Ollama** is implemented (`/api/embed`). `online`, and the online half
of `hybrid`, are **not implemented**: no paid embedding API is ever called and
private data is only sent to the configured local endpoint. The app never
downloads models; `EMBEDDING_MODEL` and `EMBEDDING_DIMENSIONS` must match a
model the operator installed (responses of another length are rejected). An
Ollama configured for chat does not imply an embedding model.

## Incremental indexing

Leader-only background task every 60 s, `EMBEDDING_BATCH_SIZE` rows per run
(default 16; 0 = off). Candidates are found in SQL: no entry for the current
model, a changed SHA-256 of the text, or a failed entry (< 3 attempts, retried
after 30 min). Jobs embed the title plus the first 2000 characters only.
Changing the model or `EMBEDDING_VERSION` creates a new model row, so
everything is re-indexed without touching the old vectors. Indexing never
blocks discovery or requests.

## Uses

| Use | Signal | Threshold (own setting) | Safeguard |
|---|---|---|---|
| Natural-language search | query ↔ jobs / contributions / projects | `SEMANTIC_SEARCH_MIN_SIMILARITY` 0.30 | owner + scope filters in SQL; word-search fallback; results say "hint, not proof" |
| Evidence suggestions in Career selection | requirement ↔ contributions / projects | `SEMANTIC_EVIDENCE_MIN_SIMILARITY` 0.55 | only for requirements without strong support; never changes support, selection or wording |
| Duplicate suggestions | job ↔ job | `SEMANTIC_DUPLICATE_MIN_SIMILARITY` 0.92 | same employer only; recorded as *possible duplicate* for review; never merged |

## Local vs cloud

- **Cloud (lightweight):** `EMBEDDING_EXECUTION=disabled`; no model initialised,
  nothing downloaded; search uses words. Vectors created elsewhere against the
  same database could be compared (entity-to-entity) but queries cannot be
  embedded.
- **Local:** Ollama embedding model, larger `EMBEDDING_BATCH_SIZE`, optional
  GPU via Ollama, optional pgvector.
- A phone using the cloud backend never triggers embedding.

## Ownership and privacy

Every query filters `user_id`; there is no cross-user search. Vectors are
private derived data, deleted with their source rows or user, never used to
train shared models.

## Limitations

- Exact search cost grows linearly with a user's indexed rows.
- Only Ollama is supported for embeddings.
- Applications and resumes are not yet indexed (planned).
- Related opportunities across employers are visible through search only, not
  recorded as relationships.
