# Compute Nodes — Architecture

Persistent application infrastructure and AI compute are separate:

| Concern | Where | Replaceable? |
|---|---|---|
| Frontend | Vercel | Yes (static) |
| API, scheduling, discovery, AI task queue | Oracle backend | Single canonical instance (leader election for background work) |
| Users, profiles, jobs, resumes, applications, AI task metadata | Oracle PostgreSQL | **No — the canonical database** |
| Uploaded files | Oracle (PostgreSQL or the VM's persistent volume) | No |
| Private AI execution | Compute nodes: the Oracle VM worker, the Windows PC worker, any Docker compute node | **Yes — add/remove at will** |
| Online AI | Gemini / OpenAI / Anthropic through the AI gateway | Per task, per consent |

## How a task reaches a compute node

1. A feature calls the AI gateway (`ai::gateway::execute`). Identical
   requests already in flight are coalesced (one model call, shared result).
2. The task route decides the target. For Ollama targets in
   `AI_EXECUTION=workers` mode the request becomes a row in `ai_tasks`
   (`purpose`, `policy`, `model`, `payload`, `user_id`). New work is refused
   (rules-only result) when `AI_MAX_PENDING_TASKS` tasks already wait.
3. A node's worker sends heartbeats (models, task types, hardware summary,
   running task ids) and claims tasks with `FOR UPDATE SKIP LOCKED`, so a
   task can never be claimed twice. A claim matches only tasks whose model the
   node advertises, whose purpose it accepts, whose policy allows its kind
   (local/cloud), and respects per-node and backend concurrency limits.
4. The node runs the request on its own Ollama and posts the result with the
   claim's lease token. A late result for a lost lease is rejected (409).
5. Leases (90 s) are extended by heartbeats. If a node disappears, the leader
   re-queues its tasks until the attempt limit, then marks them failed; the
   feature falls back to rules.

## Kinds and routing

A worker's **kind** (`local` or `cloud`) is fixed by its credential. Docker
compute nodes on your own hardware are `local`; the Oracle VM worker is
`cloud`. Policies: `local_only`, `cloud_only` (strict: never the other kind),
`local_preferred`, `cloud_preferred`, `any_available`. The gateway's
`local_only` / `oracle_only` task routes force these policies per task.

Within a kind, nodes are interchangeable: the backend never needs to know
which computer is online, only that some eligible node is.

## Security model

- Worker credentials are machine identities (SHA-256 of the secret stored,
  secret shown once), separate from user sessions; revocation is immediate.
- Nodes connect outbound over HTTPS; nothing on a node is reachable from the
  internet. They never receive database credentials.
- A node sees only the payloads of tasks it claimed. Each payload contains
  the data of the one user whose request created the task. Payloads for your
  own Ollama nodes are not redacted (they stay inside your infrastructure);
  requests to online providers go through the gateway's redaction instead.
- Capability data (label, hardware, task types) is display/routing metadata
  only and is length-limited and whitelisted by the backend.

## Operating

- Install: [deployment/compute-node/README.md](../../deployment/compute-node/README.md).
- Sizing: [deployment/compute-node/HARDWARE.md](../../deployment/compute-node/HARDWARE.md).
- Problems: [deployment/compute-node/TROUBLESHOOTING.md](../../deployment/compute-node/TROUBLESHOOTING.md).
- Native (non-Docker) Windows/Oracle workers: [OLLAMA_WORKER_SETUP.md](OLLAMA_WORKER_SETUP.md).
- Full local stack for development only: [deployment/local-dev/README.md](../../deployment/local-dev/README.md).
