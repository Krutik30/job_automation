#!/usr/bin/env bash
# Archive the uploaded-file volume (FILE_STORAGE=filesystem), verified and
# pruned. Restore the archive together with the database dump taken the same
# night: rows reference files by storage key.
#   sudo -u jsos FILE_STORAGE_DIR=/var/lib/job-search-os/files /opt/job-search-os/scripts/backup-files.sh
set -euo pipefail
if [ "${FILE_STORAGE:-database}" != "filesystem" ] || [ -z "${FILE_STORAGE_DIR:-}" ]; then
  echo "FILE_STORAGE is not filesystem: uploaded files are inside the database backup."
  exit 0
fi
[ -d "$FILE_STORAGE_DIR" ] || { echo "FILE_STORAGE_DIR $FILE_STORAGE_DIR does not exist yet; nothing to back up."; exit 0; }
OUT_DIR="${FILES_BACKUP_DIR:-/var/backups/job-search-os-files}"
RETENTION_DAYS="${RETENTION_DAYS:-14}"
umask 077
TS="$(date -u +%Y%m%dT%H%M%SZ)"
OUT="$OUT_DIR/files-${TS}.tar.gz"
tar --create --gzip --file "$OUT.partial" --directory "$FILE_STORAGE_DIR" .
tar --list --gzip --file "$OUT.partial" >/dev/null
mv "$OUT.partial" "$OUT"
sha256sum "$OUT" > "$OUT.sha256"
find "$OUT_DIR" -maxdepth 1 -name "files-*.tar.gz" -mtime +"$RETENTION_DAYS" ! -path "$OUT" -print -delete
find "$OUT_DIR" -maxdepth 1 -name "files-*.tar.gz.sha256" -mtime +"$RETENTION_DAYS" -delete
if [ -n "${BACKUP_UPLOAD_CMD:-}" ]; then "$BACKUP_UPLOAD_CMD" "$OUT"; fi
echo "$OUT"
