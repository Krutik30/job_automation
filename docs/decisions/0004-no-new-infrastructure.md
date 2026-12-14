# 0004 — No new infrastructure without a demonstrated need

**Context.** A refinement review considered Redis (queues, rate limits,
caching), Kafka and splitting services.

**Decision.** Keep one backend process (with PostgreSQL leader election),
PostgreSQL as the queue (`SKIP LOCKED` leases), in-process rate limiting and
request coalescing. Revisit only with measurements showing a bottleneck, or
when running more than one backend instance makes per-instance limits
inaccurate.

**Consequences.** Fewer moving parts and secrets. Per-instance limits are
documented as approximate.
