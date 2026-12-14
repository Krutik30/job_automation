#!/usr/bin/env sh
# Container health, GPU visibility and the last worker log lines.
. "$(dirname "$0")/common.sh"
$COMPOSE ps
echo "--- models installed in Ollama"
$COMPOSE exec -T ollama ollama list || true
if [ "$(env_value COMPUTE_GPU)" = "nvidia" ]; then
  echo "--- GPU seen by the Ollama container"
  $COMPOSE exec -T ollama nvidia-smi --query-gpu=name,memory.total,memory.used --format=csv || echo "nvidia-smi failed: the GPU is not visible to Docker (see TROUBLESHOOTING.md)."
fi
echo "--- worker log (last 30 lines)"
$COMPOSE logs --tail 30 worker
