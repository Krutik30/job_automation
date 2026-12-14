# 0002 — AI compute nodes are stateless workers on the existing queue

**Context.** The Oracle VM and the Windows PC have limited hardware; a more
powerful computer is available only sometimes.

**Decision.** Package the existing `ai_worker` and Ollama as a Docker
Compose stack (`deployment/compute-node/`). Nodes authenticate with worker
credentials, connect outbound over HTTPS, advertise models, task types and
hardware in heartbeats, and claim leased tasks from `ai_tasks`. No second
queue, no direct database access, no inbound ports.

**Consequences.** Any machine with Docker can add capacity in minutes and be
removed without data loss. Task-type and model filters let nodes specialise.
Leases and retries handle disappearance. A shared secret per node must be
managed (re-key/revoke in Operations).
