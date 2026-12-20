# Deduplication and job lifecycle

Code: `backend/src/jobs/dedup.rs` (rules), `search::upsert_posting`
(application), `jobs/duplicates.rs` (review). Rules version:
`search::DEDUP_RULES_VERSION` = 1, stored on each candidate.

## Levels

| Level | Rule | Action |
|---|---|---|
| 1 Exact identity | same source + source id; same normalised URL; or same employer + same requisition id | one canonical job; extra source linked (`same_url` / `same_requisition`) |
| 2 Strong identity | same company + title fingerprint, compatible location | prerequisite for 3 and 4 (never merges on its own) |
| 3 Content fingerprint | level 2 + both descriptions ≥ 300 chars + word-bigram similarity ≥ 0.85 | linked automatically (`same_content`); same source with a new id = **repost**, both kept |
| 4 Probable | level 2 + similarity ≥ 0.5, or descriptions too short to compare | **suggested only** (`job_duplicate_candidates`), both jobs kept |

Different requisition ids at the same employer are always separate
vacancies (no merge, no suggestion). Requisition ids come from source
metadata (`requisition_id` from Greenhouse; other adapters when they
provide one).

**Semantic signal (optional):** when embeddings are enabled, jobs from the
*same employer* whose descriptions reach `SEMANTIC_DUPLICATE_MIN_SIMILARITY`
(0.92) are recorded as possible duplicates for review — never merged.
Similar roles at other employers are only found through search.

Clearly different descriptions with the same title return no suggestion: a
company can have several genuine openings with the same title. The same title
in another city is a separate vacancy. Title synonyms are never used for
deduplication.

## Review

`GET /jobs/duplicates?status=`, `POST /jobs/duplicates/{id}`:

- `confirm {keep}` — the other job gets `duplicate_of` and is hidden from the
  default list (`include_duplicates=true` shows it). Rows, links and history
  stay. Chains are refused.
- `dismiss` — separate vacancies.
- `reopen` — undo either decision.

## Provenance

Each `job_source_links` row keeps source, source id, URLs, posting date,
match reason, first/last seen, and (new) canonical URL, content hash,
extraction method, parser version, last fetched, listing status. Merging
never discards a link.

## Lifecycle

| State | How it is known |
|---|---|
| Newly discovered | `created` event, `first_seen_at` |
| Previously discovered | upsert returns *unchanged*; `last_seen_at` moves |
| Updated | content hash changed (`source_updated` event) |
| Possibly duplicate | pending candidate |
| Confirmed duplicate | `duplicate_of` |
| Expired / no longer available | missing from its board in consecutive checks, source closing date, or manual override (`freshness.rs`); the link's `listing_status` becomes `not_seen` |

Nothing is deleted automatically.
