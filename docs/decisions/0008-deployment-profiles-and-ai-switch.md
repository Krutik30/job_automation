# 0008 — Deployment profiles and an environment-only AI switch

**Context.** The canonical backend must run on a ~2 GB Oracle VM that cannot
host a model, while laptops and phones use the same backend. Backend
selection (frontend) and AI execution (backend) were already separate, but
there was no way to guarantee a server makes no AI call at all, and resource
settings (pool, feed concurrency) were fixed.

**Decision.**
- `DEPLOYMENT_PROFILE` (`local_development`, `cloud_lightweight`,
  `cloud_external_ai`, `portable_compute`) labels a deployment and supplies
  defaults only; explicit variables win; unset keeps previous behaviour.
- `AI_EXECUTION_ENABLED` is an environment-only hard switch checked at every
  AI entry point (Ollama config, gateway, worker dispatch, status probe). It
  is not a UI setting, so a browser session cannot enable AI on a server
  that must not run it. `AI_ENABLED` stays the runtime switch.
- Laptop AI for a cloud backend uses only the existing outbound compute-node
  worker ([0002](0002-portable-compute-nodes.md)); nothing reaches a
  browser's localhost and Ollama is never exposed.
- Diagnostics are administrator-only and label live measurements separately
  from configuration; nothing is estimated.

**Consequences.** No migration. A lightweight server keeps every non-AI
feature; AI-only actions explain why they are unavailable. Profiles add one
small module (`config/deployment.rs`) instead of a configuration framework.
