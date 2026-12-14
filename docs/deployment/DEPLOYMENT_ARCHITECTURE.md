# Deployment Architecture

Two independent environments run the **same** backend code; nothing is
duplicated. Each has its own database and its own accounts.

| Environment | Frontend | Backend | Database | AI |
|---|---|---|---|---|
| Production | Vercel | Oracle VM (systemd, behind Caddy) | PostgreSQL on the Oracle VM (block volume, loopback only) | Windows PC worker, Oracle worker, or both |
| Local development | `npm run dev` on the PC | `cargo run` on the PC | Local PostgreSQL | Local Ollama, called directly |

```mermaid
flowchart LR
    subgraph Browser["Browser / phone"]
      SPA[React PWA]
    end
    subgraph Vercel
      STATIC[Static build]
      RW["Rewrite /api/* → Oracle"]
    end
    subgraph Oracle["Oracle Cloud VM (public: 80/443 only)"]
      CADDY[Caddy :443<br/>TLS, headers]
      API[Backend 127.0.0.1:3000<br/>leader: schedulers, analysis]
      PG[(PostgreSQL 127.0.0.1:5432<br/>block volume)]
      OW[AI worker oracle-1]
      OO[Ollama 127.0.0.1:11434]
      BK[backup timer → /var/backups]
    end
    subgraph PC["Windows PC (no inbound ports)"]
      LW[AI worker windows-pc]
      LO[Ollama 127.0.0.1:11434]
    end
    SPA -->|HTTPS, same-origin /api, session cookie| RW
    SPA --> STATIC
    RW -->|HTTPS| CADDY --> API --> PG
    OW -->|HTTP loopback| API
    OW --> OO
    LW -->|outbound HTTPS, worker secret| CADDY
    LW --> LO
    BK --> PG
```

## Responsibilities

| Component | Responsibility | Never |
|---|---|---|
| Vercel | Serves the static app. Proxies `/api/*` to Oracle, so the session cookie is first-party. | Holds secrets (all `VITE_*` values are public) |
| Caddy | TLS, HSTS and security headers. Proxies `/api/*` to loopback. Replaces `X-Forwarded-For`. Strips credentials from logs. | Proxies PostgreSQL or Ollama |
| Backend | Auth (sessions, CSRF, roles), per-user ownership, discovery, analysis, Resume Studio, applications. Queues AI tasks. Leader election. | Listens publicly; trusts client-supplied IP headers from non-loopback peers |
| PostgreSQL | System of record, persistent block volume | Accepts network connections |
| AI workers | Claim AI tasks over the API, run them on their local Ollama, post results | Access the database; accept inbound connections |
| Ollama | Model inference on loopback | Is reachable from any network |

## Data flows and trust boundaries

1. **People → backend:**
   - HttpOnly session cookie (SameSite=Lax) plus the `X-CSRF-Token` header
     ([architecture.md §7](../architecture/architecture.md)).
   - Every user-data query is filtered by the caller's `user_id`.
2. **Workers → backend:**
   - `X-Worker-Id` plus a Bearer secret. Env secrets are compared in
     constant time; provisioned secrets are stored only as SHA-256.
   - A worker identity is not a user and cannot call user APIs.
   - Tasks carry their owner's `user_id`. Prompts contain only that user's
     data.
3. **Backend → internet:**
   - Fixed public job APIs.
   - User-supplied URLs (`/jobs/extract`) go only through the guarded client
     (`jobs/netguard.rs`), which never reaches loopback, private ranges or
     the metadata service.
   - Internet discovery (web search results, ATS boards, career pages; see
     [SOURCE_COVERAGE.md](../discovery/SOURCE_COVERAGE.md)) uses the same guarded client.
     It respects robots.txt and paces requests per host. Search providers
     are called only with server-side keys.
4. **Backend ↔ database:** loopback, SCRAM, the non-superuser role
   `jsos_app`.

## Independence of choices

| Choice | Decided by | Changed in |
|---|---|---|
| Which backend a browser uses | The browser (`VITE_BACKENDS`, or backends added in Operations) | Operations → Environment |
| Where AI runs (direct vs workers) | Each backend: `AI_EXECUTION` | Operations → Configuration (admin) |
| Which worker runs a task | Each backend: `AI_ROUTING_POLICY`, preferred worker/model | Operations (admin) |
| Which machines are workers | Worker credentials on that backend | Operations → Configuration → Worker credentials |

Moving the backend does not move AI, and changing AI placement does not
move the backend. Local and production databases are never synchronized,
merged or migrated into each other.

## Failure behaviour

| Failure | Effect |
|---|---|
| Windows PC off (Option A) | AI tasks wait in the queue. Discovery and rules-based scoring continue. With a strict `local_only` policy, tasks are never sent to the cloud worker. Tasks nobody waits for any more are cancelled; the job analysis can be retried, and AI backfill upgrades rules-only scores later. |
| Oracle worker or Ollama down | Same as above for cloud tasks. `/ready` stays ready. |
| Backend restart | In-flight requests finish (graceful stop). Interrupted searches, cycles and generations are recovered at start. Worker leases expire and tasks are re-queued. |
| Leader instance dies | The advisory lock is released and another instance becomes leader within 15 s. |
| Database lost | Restore from the nightly or pre-deploy dump, or the block-volume backup ([ORACLE_DEPLOYMENT.md §7](ORACLE_DEPLOYMENT.md)). |
