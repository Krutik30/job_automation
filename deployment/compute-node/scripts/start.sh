#!/usr/bin/env sh
# Build (first run / after updates) and start the compute node in the background.
. "$(dirname "$0")/common.sh"
if [ ! -s secrets/worker_secret ]; then
  echo "Missing secrets/worker_secret: paste the worker secret from Operations into it (one line)." >&2
  exit 1
fi
$COMPOSE up -d --build
echo "Started. Check with: ./scripts/status.sh   Pull models with: ./scripts/pull-models.sh"
