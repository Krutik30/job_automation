# Project Rules

Binding rules for anyone — human or AI — changing this project.

## Understand before changing
1. Read [AI_CONTEXT.md](../AI_CONTEXT.md) and the feature document for the area
   before editing code.
2. Check every caller before changing shared code: `jobs/mod.rs` (`Job`,
   `JobInput`), `jobs/search.rs` (`upsert_posting`, `spawn_analysis`),
   `jobs/ollama.rs`, `jobs/freshness.rs` SQL fragments, `errors/app_error.rs`,
   and `frontend/src/api/*.ts` types.
3. Do not rewrite working functionality without a stated reason and a test
   that proves equivalence.

## Consistency
4. Follow the conventions in [DEVELOPMENT_GUIDELINES.md](DEVELOPMENT_GUIDELINES.md).
5. Do not create duplicate implementations: one canonical `jobs` table, one
   set of career tables, one Ollama client, one skill dictionary
   (`jobs/skills.rs`), one fetch helper per frontend (consolidate, don't add).
6. Keep the API backward compatible; if a response shape must change, update
   `frontend/src/api` in the same change.

## Data and schema
7. Schema changes only through new migration files. Never edit an applied
   migration. Keep migrations additive.
8. Career tables are the single source of truth for career facts. Search
   profile skills, resume content and imports must not silently create career
   records — only explicit user actions (import "apply", claim confirmation)
   may.

## Correctness and safety
9. Validate all user input at the API boundary (required, length, enum, URL
   scheme, numeric range).
10. Map every error through `AppError`; never `unwrap()`/`expect()` on data
    from users, files, feeds or the model.
11. Bind all SQL values. Only interpolate compile-time constants into SQL.
12. Treat job descriptions, feed data, imported resumes and model output as
    untrusted.
13. Never hardcode secrets; configuration comes from environment variables
    (document new ones in [ENVIRONMENT_VARIABLES.md](../deployment/ENVIRONMENT_VARIABLES.md)).
14. Never send personal data to a third-party service. AI is local Ollama only.
15. Never perform external actions (apply, email, submit) automatically.
16. Never bind the backend to a non-localhost address while it has no
    authentication.

## Dependencies
17. Do not add a dependency when the standard library or an existing
    dependency suffices; justify each new crate/package in the change.

## Verification and documentation
18. Add or update tests for changed behaviour (`#[cfg(test)]` unit tests,
    `backend/tests/` integration tests).
19. Do not claim a feature works without running it (build + test, or manual
    run). Mark unverified work as "needs verification" in
    [FEATURE_TRACKER.md](FEATURE_TRACKER.md).
20. Update documentation after significant changes: API, database, features,
    `AI_CONTEXT.md`, `FEATURE_TRACKER.md`, `CHANGELOG.md`.
