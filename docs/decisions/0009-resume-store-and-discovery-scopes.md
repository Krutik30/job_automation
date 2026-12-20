# 0009 — Saved resume artifacts; India / Global discovery scopes

**Context.** Resume exports were rendered on every download, so a file sent
to an employer could not be reproduced exactly after a renderer change.
Discovery treated India mostly as a location filter, and possible duplicates
were either merged (when certain) or silently kept apart.

**Decision.**
- Every exported file is saved once as an immutable `resume_artifacts` row
  (checksum, renderer and template versions, provenance) in the existing
  storage abstraction, extended with a private S3-compatible object backend.
  Downloads return saved bytes and never re-render silently; re-rendering is
  explicit and creates a new artifact. Approval and submission snapshot PDF,
  DOCX and HTML. No automatic deletion.
- Search profiles get a discovery scope (india · global · all) that selects
  sources, query phrasing and kept regions. Jobs get a rule-based region;
  remote is never assumed to include India and unknown locations are never
  India.
- Probable duplicates are recorded for the user's decision, never merged;
  confirmation hides a job reversibly and keeps its provenance.
- Run metrics are versioned; older runs report new measures as missing.
- Brave Search is opt-in with daily, monthly and per-run caps; SearXNG first.
- Browser rendering is deferred; if added, Playwright in an isolated worker.

**Consequences.** Two additive migrations; no existing row is rewritten except
backfills that preserve behaviour (submitted version, profile scope). A key
alone no longer enables Brave.
