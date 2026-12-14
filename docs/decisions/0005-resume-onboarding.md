# 0005 — Resume import feeds the existing profile after explicit approval

**Context.** Users want to start their Career Profile from an existing
resume, without a second profile system and without invented facts.

**Decision.** Extend the existing `resume_imports` flow: PDF/DOCX/TXT upload,
AI extraction through the gateway (or basic rules when AI is unavailable),
per-record review with notes for anything not found verbatim, edits, explicit
replace confirmation for duplicates, and traceability rows
(`resume_import_records`). Only approved records are written to the existing
profile tables.

**Consequences.** One profile, one source of truth. Some resumes extract
poorly with basic rules; the review screen makes that visible instead of
hiding it.
