# 0007 — Job-specific career selections drive resume composition

**Context.** Resume Studio included every achievement of every employment
in each resume and relied on the AI to emphasise the relevant ones. Different
jobs need genuinely different resumes built from the same career, and the
user must control what is used and why.

**Decision.**
- A deterministic, explainable matching engine compares the job's
  requirements with the user's Career Library; support is *strong* only when
  a record or saved evidence states it, tags and tracks are hints, learning
  skills never count.
- Its result is stored per job as a reviewable selection
  (`job_resume_selections` + items, references only) that the user edits;
  user choices survive re-analysis.
- Resume Blueprints hold reusable defaults (track, sections, limits,
  preferences) that a job can override.
- Resume Studio composes from a filtered view of the profile built from the
  selection, and each version stores the resolved selection as an immutable
  snapshot.
- Phase 1 integrity rules move into the database (ownership triggers,
  composite keys, in-place rewording, locking).

**Consequences.** Different jobs get different resumes without copying
facts; approved versions remain reproducible. The legacy whole-profile
generation path remains for callers without a plan, but the API always
composes from a selection (creating the recommended one when missing).
Matching quality is bounded by lexical matching; the AI improves wording and
JD analysis only. Readiness and Job Fit are separate indicators, neither a
hiring probability.
