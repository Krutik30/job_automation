#!/usr/bin/env bash
# Switch back to a previous release.
#   sudo /opt/job-search-os/scripts/rollback.sh            # previous release
#   sudo /opt/job-search-os/scripts/rollback.sh <release>  # a specific one
# Migrations are forward-only and embedded in each binary. If the current
# release applied migrations the target does not know, the target refuses
# to start until the database is restored from that deploy's backup; this
# script detects that and stops before switching.
source "$(dirname "$0")/common.sh"
need_root
CUR="$(current_release)"
[ -n "$CUR" ] || die "no current release"
if [ -n "${1:-}" ]; then
  TARGET="$RELEASES/$1"
else
  TARGET="$(ls -1d "$RELEASES"/*/ | sed 's:/$::' | sort | grep -B1 -x "$CUR" | head -n 1)"
fi
[ -d "$TARGET" ] && [ "$TARGET" != "$CUR" ] || die "no earlier release to roll back to"

NEWER="$(comm -13 "$TARGET/MIGRATIONS" "$CUR/MIGRATIONS" || true)"
if [ -n "$NEWER" ]; then
  log "The current release applied migrations unknown to $(basename "$TARGET"):"
  echo "$NEWER" | sed 's/^/  + /'
  log "Restore the database first (data written since the backup is lost):"
  log "  sudo $APP_ROOT/scripts/restore.sh $(cat "$CUR/PRE_DEPLOY_BACKUP" 2>/dev/null || echo '<pre-deploy dump>')"
  log "then run this script again with FORCE=1."
  [ "${FORCE:-0}" = 1 ] || exit 2
fi

log "Rolling back to $(basename "$TARGET")"
activate "$TARGET"
restart_services
wait_ready 60 && log "Rollback complete" || die "rolled-back release is not ready; check journalctl -u $BACKEND_UNIT"
