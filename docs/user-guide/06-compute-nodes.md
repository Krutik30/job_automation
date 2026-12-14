<!-- audience: admin -->
# Compute nodes (administrators)

## Connecting a local or remote compute node

A compute node is any computer that lends its processor or graphics card to
Job Search OS for private AI. It runs two containers — Ollama and the AI
worker — and connects out to your Job Search OS over HTTPS. It stores no
users, jobs, resumes or files, so you can add, swap or switch off computers
at any time without losing anything.

1. **Operations → Configuration → Worker credentials**: add a worker id (for
   example `studio-pc`), kind **local**, and copy the secret shown once.
2. On the computer, follow the installation guide in the project folder
   `deployment/compute-node/README.md` (Windows with Docker Desktop, or
   Linux with Docker). Pick settings for the machine with
   `deployment/compute-node/HARDWARE.md`.
3. Start it and download the models. Within a minute it appears as
   **Online** on the Operations page.
4. Make sure the routing policy sends work to local workers (`local_only`,
   `local_preferred` or `any_available`) and that the model the backend asks
   for is installed on the node.

Keep the secret private. If a computer is lost or retired, revoke its
credential on the Operations page; its unfinished tasks go back to the queue.

## Understanding worker status

Each worker card on **Operations** shows:

| Field | Meaning |
|---|---|
| Online / Offline / Disabled | Online = a heartbeat arrived in the last 45 s. Disabled = you switched it off. |
| Label and hardware | What the node advertised: name, hardware profile, GPU or CPU only, CPU threads, operating system. |
| Models | Models installed and offered by the node. Tasks for other models are not sent to it. |
| Accepts | Task types the node takes (job analysis, resume writing, resume import, general) — *all AI tasks* if not limited. |
| Running x/y | Tasks running now / most it may run at once (*Max at once*). |
| Last 24 h | Completed and failed tasks and the average time per task. |
| Message | Problems reported by the node, such as Ollama not reachable or models missing. |

The queue panel shows tasks waiting, running and recently failed. If no
worker can take a task, it waits (up to the backend's limit) and the feature
uses its rules-only result. **Pause** stops all AI processing; work resumes
when you continue.
