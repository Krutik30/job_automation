# 0006 — Career Library on top of the existing profile

**Context.** Resumes need different parts of the same career for different
jobs. Duplicating employment per job category would create conflicting facts.

**Decision.** Keep the profile tables as the only source of truth and add:
contributions (pieces of employment/projects), user-owned tracks and
categorised tags that reference assets, evidence links, and presentation
variants that reword a contribution without replacing it. Contributions are
synchronised with the existing `achievements` array by triggers so current
consumers keep working.

**Consequences.** No migration of consumers was needed. Polymorphic
references are enforced in the API and cleaned up by triggers rather than by
foreign keys. Variant safety relies on deterministic checks plus explicit
user approval.
