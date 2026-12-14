#!/usr/bin/env sh
# Download the models listed in WORKER_MODELS into this node's Ollama.
# (Models are large: several GB each. Run this yourself when ready.)
. "$(dirname "$0")/common.sh"
MODELS="$(env_value WORKER_MODELS)"
[ -n "$MODELS" ] || { echo "WORKER_MODELS is empty in .env" >&2; exit 1; }
$COMPOSE up -d ollama
echo "$MODELS" | tr ',' '\n' | while read -r m; do
  m="$(echo "$m" | tr -d ' ')"
  [ -n "$m" ] || continue
  echo "Pulling $m"
  $COMPOSE exec -T ollama ollama pull "$m"
done
