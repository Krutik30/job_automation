# Source Adapter Contract

All sources write into the one canonical `jobs` table; there are no
per-source tables. The engine (`jobs/search.rs`, `api/jobs.rs` import) only
talks to the contract below.

## Pieces

| Piece | File | Role |
|---|---|---|
| `SourceAdapter` trait | `backend/src/jobs/sources.rs` | Company boards: `id`, `display_name`, `capabilities`, `board_hint`, `board_from_url`, `fetch_board`, `fetch_posting` |
| `fetch_feed(ctx, source, query)` | `backend/src/jobs/sources.rs` | Keyword feeds: `FeedQuery { keywords, limit }` |
| `SourceContext` | `backend/src/jobs/sources/http.rs` | HTTP: 30 s timeout, 3 retries with exponential backoff, `Retry-After` on 429, 100/page × 50 pages, 25 MB body cap, honest user agent, typed `SourceError` (`access_denied`, `rate_limited`, `not_found`, `invalid_response`, …) |
| Normalization | `Draft` → `finalize()` → `SourcePosting` | Canonical `JobInput` + `apply_url`, department, `source_updated_at`, `metadata` (must include `board` for boards), `content_hash` |
| Catalog | `backend/src/jobs/catalog.rs` | Name, kind, integration status, region, source-side filters, fields, limitations, access note, docs URL — shown in Source Management |
| Settings / health | `job_source_settings` (migration `202612110001`) | Enabled flag, last attempt/success, record count, last error, consecutive failures |

A fetch returns `BoardFetch { raw_count, pages, postings, rejected, skipped, warnings }`.
One malformed record is `rejected`, never a failed source.

## Adding a source

1. **Check access first**: official API, permitted feed or documented partner
   route; read the terms. Record the verdict in
   [indian-sources.md](indian-sources.md).
2. Add `backend/src/jobs/sources/<name>.rs` (copy `recruitee.rs` for a
   company board, `remotive.rs` for a feed): `ID`, parse function → `Draft`,
   `fetch_board` / `fetch`, unit tests with a fixture.
3. Register it: `pub mod` + `SUPPORTED_SOURCES` + `ADAPTERS` (board) or
   `FEED_SOURCES` + `fetch_feed` match (feed), and `source_name`.
4. Add a `CatalogEntry` with `Integration::Integrated`. The catalog unit test
   fails if an integrated entry has no adapter or an adapter has no entry.
5. Add the name to `sourceName` in `frontend/src/api/jobs.ts`.

Nothing else changes: search, dedup, freshness, analysis, the Job Inbox and
Source Management pick it up.

## Rules

- Never mark a source integrated without a working, permitted adapter.
- Never infer data a source does not provide (salary, city, dates stay empty).
- Honour 401/403/429; never bypass login, CAPTCHA, anti-bot or rate limits.
- Disabled sources are skipped by searches, preview and import.
