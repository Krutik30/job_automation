# 0010 — Intelligence modes and optional vector retrieval

**Context.** AI was called whenever configured (e.g. every job analysis and a
career-story call per resume) although Rust already produced explainable
results. Semantic retrieval could improve evidence finding and duplicate
suggestions, but the 2 GB cloud server must not need a model or an extension.

**Decision.**
- `INTELLIGENCE_MODE` (rules_only · hybrid default · ai_enhanced) governs
  language-model use; `AI_EXECUTION_ENABLED=false` overrides it. Hybrid calls
  AI only for dimensions the rules could not resolve or explicit requests —
  never because of a low score. The career-story call runs only in
  ai_enhanced.
- Embeddings have their own controls (`EMBEDDING_EXECUTION`, default
  disabled), are local-only (Ollama) in this build, and are stored as
  `REAL[]` in PostgreSQL with exact in-database search. pgvector is used only
  when already installed; ANN indexes wait for a benchmark. No separate vector
  database.
- Vectors are derived, per-user, deleted with their sources, and only ever
  produce hints (search results, "possibly related" evidence, same-employer
  duplicate suggestions). They never prove skills or merge records.

**Consequences.** Fewer model calls by default, identical behaviour when AI
or vectors are unavailable, one additive migration with no extension
dependency.
