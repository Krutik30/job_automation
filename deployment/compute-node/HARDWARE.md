# Hardware Profiles for Compute Nodes

Computers differ. Pick the profile closest to the machine, put its values in
`.env`, then adjust after watching a few real tasks (Operations shows the
average seconds per task over the last 24 hours).

Rules of thumb (Ollama, 4-bit quantised models):

- A model needs roughly **0.6 GB of memory per billion parameters** plus
  1–2 GB for the context. A 7–8B model needs ~6 GB; a 14B model ~10 GB.
- On a GPU the whole model should fit in **VRAM**; otherwise Ollama splits it
  between GPU and CPU and becomes much slower.
- Each extra concurrent task needs more memory for its context. Raise
  `WORKER_MAX_CONCURRENT` (and `OLLAMA_NUM_PARALLEL` to the same value) only
  when memory allows.
- Leave at least 4 GB of RAM and 1–2 CPU cores for the operating system.

| Profile | Typical machine | Suggested models | `WORKER_MAX_CONCURRENT` / `OLLAMA_NUM_PARALLEL` | `OLLAMA_CPU_LIMIT` | `OLLAMA_MEMORY_LIMIT` | `COMPUTE_GPU` |
|---|---|---|---|---|---|---|
| `cpu-small` | 4 cores, 16 GB RAM, no GPU | 3–4B (e.g. `qwen2.5:3b`, `llama3.2:3b`) | 1 | 3 | 8g | empty |
| `cpu-large` | 8–16 cores, 32 GB RAM, no GPU | 7–8B (e.g. `qwen2.5:7b`) | 1 | 6–12 | 16g | empty |
| `gpu-8gb` | RTX 3060 Ti / 4060 (8 GB VRAM), 16–32 GB RAM | 7–8B | 1 | 4 | 12g | `nvidia` |
| `gpu-12gb` | RTX 3060 12 GB / 4070 (12 GB), 32 GB RAM | 7–8B (2 at once) or 14B (1) | 2 with 7–8B, 1 with 14B | 6 | 16g | `nvidia` |
| `gpu-24gb` | RTX 3090 / 4090 (24 GB), 64 GB RAM | 14B (2 at once) or 32B (1) | 2–3 with 14B, 1 with 32B | 8 | 32g | `nvidia` |
| `custom` | anything else | measure | start at 1 | | | |

The model names above are examples; any model the backend is configured to
request works, as long as it is in `WORKER_MODELS` and installed on the node.
The backend sends the same prompts to every node, so quality depends on the
model, not on the machine. Speed depends on the machine.

## Disk

- Images: about 4 GB (Ollama) + 100 MB (worker), plus ~3 GB of build cache the
  first time the worker image is built.
- Models: 2–5 GB each for 3–8B models, 9 GB for 14B, ~20 GB for 32B.
- Put models on a large disk with `OLLAMA_MODELS_DIR` (absolute path).

## Task types

`WORKER_TASK_TYPES` lets a node take only some work, for example a laptop that
handles `resume,resume_import` (interactive, small) while a GPU desktop takes
`jd_analysis` (bulk job analysis). Empty accepts everything. Tasks no online
node accepts wait in the queue (up to the backend's `AI_MAX_PENDING_TASKS`)
and the feature falls back to its rules-only result.

## Windows specifics

- Docker Desktop → Settings → Resources (WSL2): the WSL2 VM's memory limit
  caps what containers can use. Set it in `%UserProfile%\.wslconfig`, for
  example `[wsl2]` / `memory=24GB` / `processors=8`, then `wsl --shutdown`.
- GPU: install the current NVIDIA Windows driver; do not install a Linux
  driver inside WSL. `.\scripts\status.ps1` shows whether the container sees
  the GPU.
