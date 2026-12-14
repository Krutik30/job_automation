#!/usr/bin/env bash
# Consistent logical backup (pg_dump custom format), verified and pruned.
# Runs as the postgres OS user (systemd timer, or deploy.sh). Prints the
# dump path as the last line.
#   sudo -u postgres /opt/job-search-os/scripts/backup.sh
set -euo pipefail
BACKUP_DIR="${BACKUP_DIR:-/var/backups/job-search-os}"
DB_NAME="${DB_NAME:-job_search_os}"
RETENTION_DAYS="${RETENTION_DAYS:-14}"
umask 077
TS="$(date -u +%Y%m%dT%H%M%SZ)"
OUT="$BACKUP_DIR/${DB_NAME}-${TS}.dump"

pg_dump --format=custom --compress=6 --no-password --dbname="$DB_NAME" --file="$OUT.partial"
# Verify the archive is readable before keeping it.
pg_restore --list "$OUT.partial" >/dev/null
mv "$OUT.partial" "$OUT"
sha256sum "$OUT" > "$OUT.sha256"

# Retention: delete dumps older than RETENTION_DAYS (never the newest).
find "$BACKUP_DIR" -maxdepth 1 -name "${DB_NAME}-*.dump" -mtime +"$RETENTION_DAYS" ! -newer "$OUT" ! -path "$OUT" -print -delete
find "$BACKUP_DIR" -maxdepth 1 -name "${DB_NAME}-*.dump.sha256" -mtime +"$RETENTION_DAYS" -delete

# Optional off-VM copy (e.g. OCI Object Storage). The dump contains personal
# data: the target bucket must be private and encrypted.
if [ -n "${BACKUP_UPLOAD_CMD:-}" ]; then "$BACKUP_UPLOAD_CMD" "$OUT"; fi
echo "$OUT"
