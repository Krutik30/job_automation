# Discovery Intelligence

Operations → **Discovery intelligence** (administrators: a tab; other users:
the same panel on their Operations page). Code:
`backend/src/jobs/discovery_metrics.rs`, `api/discovery_intel.rs`,
`frontend/src/components/DiscoveryIntelligence.tsx`.

## Data sources (all stored runtime records)

| Figure | Source |
|---|---|
| Run totals, per-source counts, durations, failures | `job_search_runs` (+ `source_results`) |
| Possible duplicates, inferred expiries, outside-scope, rejection reasons, regions | `job_search_runs` columns written from `metrics_version` 1 |
| Jobs per region now, good fits, applications | live `jobs` / `job_analyses` / `applications` (snapshot, labelled *now*) |
| Provider usage | `search_provider_usage` (daily) and its monthly view |
| Registry health | `discovery_targets` |

**Metrics version 2** (`job_search_runs.metrics`): sources selected,
attempted, succeeded, failed and returning zero results; unique employers;
retained postings; low-confidence extractions. Per source: zero-result runs.
Runs before v2 report these as "not recorded".

**Historical gaps:** runs recorded before `metrics_version` existed have
`NULL` for the newer measures. The dashboard counts measured runs and shows
"not recorded" — it never estimates or back-fills.

## Measures

- **Run:** listings found, new unique jobs, previously known, updated, linked
  duplicates, possible duplicates, inferred expiries, extraction failures
  (validation rejects), skipped by reason, out of scope, duration, failed
  sources with errors.
- **Source:** health (healthy / degraded / failing / idle from ok vs failed
  runs), last success / failure and error, found, new, duplicate rate
  (linked ÷ saved), extraction success (valid ÷ valid+rejected), average
  response time (source task duration), missing descriptions, saved postings
  per region.
- **Region:** India, Remote India, Hybrid India, Global remote, Other
  country, Unknown, Not classified yet.
- **Providers (admin):** SearXNG and Brave requests today / this month,
  caps, budget exhausted, availability; a cost estimate only when a price is
  configured (`BRAVE_PRICE_PER_1000_USD`).

Filters: date range (≤ 1 year), scope, source. Action: *Retry failed
sources* (existing safe retry of the last cycle's failed sources).

## Access

- `GET /discovery/intelligence` — the signed-in user's own runs only
  (administrators included: no access to other users' runs).
- `GET /discovery/intelligence/admin` — administrators: provider usage,
  registry counts, failing targets (public employer boards and hosts). No
  secrets, URLs of private services or user data.
- `POST /discovery/providers/searxng/health` — administrators, on demand.

## Notes on accuracy

- Possible duplicates and expiries per run are counted from rows written
  after the run started; this is exact because one search runs per user at a
  time.
- "Average response time" is the time each source task took, including
  pagination, not a single HTTP round trip.
