#!/usr/bin/env bash
# Build and activate a new release with a pre-deploy backup and automatic
# binary rollback if the new release does not become ready.
#   cd ~/job-search-os && git pull && sudo deployment/oracle/scripts/deploy.sh
# Options: --skip-build (use existing backend/target/release binaries)
#          --no-backup  (not recommended)
# Building runs as the invoking (non-root) user via SUDO_USER.
source "$(dirname "$0")/common.sh"
need_root
REPO="$(cd "$(dirname "$0")/../../.." && pwd)"
SKIP_BUILD=false; BACKUP=true
for arg in "$@"; do
  case "$arg" in
    --skip-build) SKIP_BUILD=true ;;
    --no-backup) BACKUP=false ;;
    *) die "unknown option $arg" ;;
  esac
done
BUILD_USER="${SUDO_USER:-}"
[ -n "$BUILD_USER" ] && [ "$BUILD_USER" != root ] || die "run via sudo from your normal user (builds must not run as root)"

log "Refreshing operational scripts"
install -m 755 -o root -g root "$REPO"/deployment/oracle/scripts/*.sh "$APP_ROOT/scripts/"

if ! $SKIP_BUILD; then
  log "Building release binaries as $BUILD_USER"
  sudo -u "$BUILD_USER" -H bash -lc "cd '$REPO/backend' && cargo build --release --locked --bins"
fi
BIN="$REPO/backend/target/release"
[ -x "$BIN/job-search-os-backend" ] && [ -x "$BIN/ai_worker" ] || die "release binaries missing in $BIN"

REV="$(sudo -u "$BUILD_USER" git -C "$REPO" rev-parse --short HEAD 2>/dev/null || echo nogit)"
ID="$(date -u +%Y%m%dT%H%M%SZ)-$REV"
NEW="$RELEASES/$ID"
PREV="$(current_release)"

log "Creating release $ID"
install -d -m 755 "$NEW"
install -m 755 "$BIN/job-search-os-backend" "$BIN/ai_worker" "$NEW/"
# Migration set embedded in this build (rollback needs it, see rollback.sh).
ls "$REPO/backend/migrations" | grep -E '^[0-9]+_.*\.sql$' | sort > "$NEW/MIGRATIONS"
echo "$REV" > "$NEW/REVISION"

if $BACKUP; then
  log "Pre-deploy database backup"
  DUMP="$(sudo -u postgres env BACKUP_DIR="$BACKUP_DIR" DB_NAME="$DB_NAME" RETENTION_DAYS=14 "$APP_ROOT/scripts/backup.sh" | tail -n 1)"
  echo "$DUMP" > "$NEW/PRE_DEPLOY_BACKUP"
  log "Backup: $DUMP"
fi

if [ -n "$PREV" ] && ! diff -q "$PREV/MIGRATIONS" "$NEW/MIGRATIONS" >/dev/null 2>&1; then
  log "This release adds migrations (applied automatically at startup):"
  comm -13 "$PREV/MIGRATIONS" "$NEW/MIGRATIONS" | sed 's/^/  + /'
fi

log "Activating $ID"
activate "$NEW"
restart_services

if wait_ready 90; then
  log "Release $ID is ready"
else
  log "Release $ID did not become ready; rolling back binaries"
  journalctl -u "$BACKEND_UNIT" -n 40 --no-pager || true
  if [ -n "$PREV" ]; then
    activate "$PREV"
    restart_services
    if wait_ready 60; then
      log "Rolled back to $(basename "$PREV")"
    else
      log "Previous release is not ready either. If the new release applied migrations,"
      log "the old binary refuses the newer schema: restore the pre-deploy backup with"
      log "  sudo $APP_ROOT/scripts/restore.sh $(cat "$NEW/PRE_DEPLOY_BACKUP" 2>/dev/null || echo '<dump>')"
    fi
  fi
  exit 1
fi

log "Pruning old releases (keeping $KEEP_RELEASES)"
ls -1d "$RELEASES"/*/ 2>/dev/null | sort | head -n -"$KEEP_RELEASES" | while read -r old; do
  [ "$(readlink -f "$old")" = "$(current_release)" ] || rm -rf -- "$old"
done
