#!/usr/bin/env bash
# Shared settings for the deployment scripts. Sourced, not executed.
set -euo pipefail

APP_ROOT=/opt/job-search-os
RELEASES="$APP_ROOT/releases"
CURRENT="$APP_ROOT/current"
ETC_DIR=/etc/job-search-os
BACKUP_DIR=/var/backups/job-search-os
DB_NAME=job_search_os
BACKEND_UNIT=job-search-os.service
WORKER_UNIT=job-search-os-worker.service
LOCAL_API=http://127.0.0.1:3000
KEEP_RELEASES=5

log() { printf '%s %s\n' "$(date -u +%FT%TZ)" "$*"; }
die() { log "ERROR: $*" >&2; exit 1; }
need_root() { [ "$(id -u)" -eq 0 ] || die "run with sudo"; }
unit_enabled() { systemctl is-enabled --quiet "$1" 2>/dev/null; }

# Wait until /api/v1/ready answers 200 (database reachable), max $1 seconds.
wait_ready() {
  local limit="${1:-60}" i=0
  while [ "$i" -lt "$limit" ]; do
    if curl -fsS --max-time 3 "$LOCAL_API/api/v1/ready" >/dev/null 2>&1; then return 0; fi
    sleep 2; i=$((i + 2))
  done
  return 1
}

# Release whose binaries are live.
current_release() { readlink -f "$CURRENT" 2>/dev/null || true; }

# Atomically point `current` at a release directory.
activate() {
  local target="$1"
  ln -sfn "$target" "$APP_ROOT/.current.tmp"
  mv -T "$APP_ROOT/.current.tmp" "$CURRENT"
}

restart_services() {
  systemctl restart "$BACKEND_UNIT"
  if unit_enabled "$WORKER_UNIT"; then systemctl restart "$WORKER_UNIT"; fi
}
