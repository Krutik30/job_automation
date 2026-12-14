#!/usr/bin/env sh
# Shared helpers for the compute-node scripts (Linux/macOS/WSL).
set -eu
NODE_DIR="$(cd "$(dirname "$0")/.." && pwd)"
cd "$NODE_DIR"

if [ ! -f .env ]; then
  echo "Missing .env: copy .env.example to .env and edit it first." >&2
  exit 1
fi
# Read COMPUTE_GPU and WORKER_MODELS from .env without executing it.
env_value() { sed -n "s/^$1=//p" .env | tail -n 1 | tr -d '\r' | sed 's/^"//;s/"$//'; }

COMPOSE="docker compose -f docker-compose.yml"
if [ "$(env_value COMPUTE_GPU)" = "nvidia" ]; then
  COMPOSE="$COMPOSE -f docker-compose.gpu.yml"
fi
