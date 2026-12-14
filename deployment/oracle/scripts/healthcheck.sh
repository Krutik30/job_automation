#!/usr/bin/env bash
# Operational checks (read-only). Exit code 0 = healthy.
#   /opt/job-search-os/scripts/healthcheck.sh [https://api.your-domain.example]
source "$(dirname "$0")/common.sh"
PUBLIC="${1:-}"
fail=0
check() { if eval "$2" >/dev/null 2>&1; then log "OK   $1"; else log "FAIL $1"; fail=1; fi; }

check "backend service active" "systemctl is-active --quiet $BACKEND_UNIT"
check "postgresql active" "systemctl is-active --quiet postgresql"
check "caddy active" "systemctl is-active --quiet caddy"
check "local /health" "curl -fsS --max-time 5 $LOCAL_API/api/v1/health"
check "local /ready (database)" "curl -fsS --max-time 5 $LOCAL_API/api/v1/ready"
check "backend bound to loopback only" "! ss -ltnH 'sport = :3000' | grep -vqE '127\.0\.0\.1:3000|\[::1\]:3000'"
check "PostgreSQL bound to loopback only" "! ss -ltnH 'sport = :5432' | grep -vqE '127\.0\.0\.1:5432|\[::1\]:5432'"
if ss -ltnH 'sport = :11434' | grep -q .; then
  check "Ollama bound to loopback only" "! ss -ltnH 'sport = :11434' | grep -vqE '127\.0\.0\.1:11434|\[::1\]:11434'"
fi
if unit_enabled "$WORKER_UNIT"; then check "AI worker active" "systemctl is-active --quiet $WORKER_UNIT"; fi
check "backup timer enabled" "systemctl is-enabled --quiet job-search-os-backup.timer"
check "a backup newer than 2 days" "find $BACKUP_DIR -maxdepth 1 -name '*.dump' -mtime -2 | grep -q ."
if [ -n "$PUBLIC" ]; then
  check "public HTTPS /health" "curl -fsS --max-time 10 $PUBLIC/api/v1/health"
  check "public API requires sign-in (401)" "[ \"\$(curl -s -o /dev/null -w '%{http_code}' $PUBLIC/api/v1/jobs)\" = 401 ]"
fi
log "Live release: $(basename "$(current_release)")"
exit "$fail"
