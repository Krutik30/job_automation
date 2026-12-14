#!/usr/bin/env bash
# Restore the production database from a pg_dump archive. DESTRUCTIVE:
# replaces the current contents. A safety dump of the current database is
# taken first. Services are stopped during the restore.
#   sudo /opt/job-search-os/scripts/restore.sh /var/backups/job-search-os/<file>.dump
source "$(dirname "$0")/common.sh"
need_root
DUMP="${1:-}"
[ -f "$DUMP" ] || die "usage: restore.sh <dump file>"
if [ -f "$DUMP.sha256" ]; then (cd "$(dirname "$DUMP")" && sha256sum -c "$(basename "$DUMP").sha256") || die "checksum mismatch"; fi
sudo -u postgres pg_restore --list "$DUMP" >/dev/null || die "not a readable pg_dump archive"

echo "This replaces database '$DB_NAME' with $DUMP. Type the database name to continue:"
read -r answer
[ "$answer" = "$DB_NAME" ] || die "aborted"

log "Safety backup of the current database"
SAFETY="$(sudo -u postgres env BACKUP_DIR="$BACKUP_DIR" DB_NAME="$DB_NAME" RETENTION_DAYS=3650 "$APP_ROOT/scripts/backup.sh" | tail -n 1)"
log "Safety dump: $SAFETY"

log "Stopping services"
systemctl stop "$WORKER_UNIT" 2>/dev/null || true
systemctl stop "$BACKEND_UNIT"

log "Restoring"
# --clean --if-exists drops objects first; single transaction: all or nothing.
sudo -u postgres pg_restore --clean --if-exists --single-transaction --exit-on-error --dbname="$DB_NAME" "$DUMP"

log "Starting services"
restart_services
wait_ready 90 && log "Restore complete" || die "backend not ready after restore; check journalctl -u $BACKEND_UNIT (safety dump: $SAFETY)"
