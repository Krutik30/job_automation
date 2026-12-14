#!/usr/bin/env sh
# Graceful stop: the worker hands running tasks back to the queue. Models stay.
. "$(dirname "$0")/common.sh"
$COMPOSE stop -t 45 worker
$COMPOSE down
