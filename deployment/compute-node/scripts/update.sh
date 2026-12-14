#!/usr/bin/env sh
# After updating the project files: rebuild the worker, refresh Ollama, restart.
. "$(dirname "$0")/common.sh"
$COMPOSE pull ollama
$COMPOSE build --pull worker
$COMPOSE up -d
