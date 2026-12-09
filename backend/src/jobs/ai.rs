// REMOVED in Milestone 2.
//
// This file held an optional Anthropic API fallback for job analysis, which
// could send job descriptions and career-profile data to an external paid
// service. It is no longer declared in `jobs/mod.rs` and is not compiled.
// All AI steps now use the local Ollama instance only (`jobs/ollama.rs`).
//
// You can delete this file: `git rm backend/src/jobs/ai.rs`
