#!/usr/bin/env bash
# First-time VM preparation (idempotent; never overwrites secrets or data).
#   sudo deployment/oracle/scripts/install.sh [--with-worker]
# Prerequisites: Ubuntu 22.04/24.04, packages installed per
# docs/deployment/ORACLE_DEPLOYMENT.md §2 (postgresql, caddy, build tools, rustup).
source "$(dirname "$0")/common.sh"
need_root
HERE="$(cd "$(dirname "$0")/.." && pwd)"
WITH_WORKER=false
[ "${1:-}" = "--with-worker" ] && WITH_WORKER=true

log "Service accounts (no login shell, no home)"
id jsos >/dev/null 2>&1 || useradd --system --no-create-home --shell /usr/sbin/nologin jsos
id jsos-worker >/dev/null 2>&1 || useradd --system --no-create-home --shell /usr/sbin/nologin jsos-worker

log "Directories"
install -d -m 755 -o root -g root "$APP_ROOT" "$RELEASES" "$APP_ROOT/scripts"
install -d -m 750 -o root -g jsos-worker "$ETC_DIR"
install -d -m 700 -o postgres -g postgres "$BACKUP_DIR"
# Uploaded-file archives (only used with FILE_STORAGE=filesystem).
install -d -m 700 -o jsos -g jsos /var/backups/job-search-os-files

log "Scripts (root-owned, used by systemd and operators)"
install -m 755 -o root -g root "$HERE"/scripts/*.sh "$APP_ROOT/scripts/"

log "Configuration templates (existing files are kept)"
[ -f "$ETC_DIR/backend.env" ] || install -m 600 -o root -g root "$HERE/env/backend.env.example" "$ETC_DIR/backend.env"
if $WITH_WORKER; then
  [ -f "$ETC_DIR/worker.env" ] || install -m 640 -o root -g jsos-worker "$HERE/env/worker.env.example" "$ETC_DIR/worker.env"
fi

log "PostgreSQL hardening (loopback only, SCRAM)"
for dir in /etc/postgresql/*/main; do
  install -d -m 755 -o postgres -g postgres "$dir/conf.d"
  install -m 644 -o postgres -g postgres "$HERE/postgres/10-job-search-os.conf" "$dir/conf.d/10-job-search-os.conf"
done

log "systemd units"
install -m 644 "$HERE"/systemd/job-search-os.service "$HERE"/systemd/job-search-os-backup.service \
  "$HERE"/systemd/job-search-os-backup.timer "$HERE"/systemd/job-search-os-files-backup.service /etc/systemd/system/
if $WITH_WORKER; then
  install -m 644 "$HERE/systemd/job-search-os-worker.service" /etc/systemd/system/
  if [ -d /etc/systemd/system/ollama.service.d ] || systemctl list-unit-files ollama.service >/dev/null 2>&1; then
    install -d /etc/systemd/system/ollama.service.d
    install -m 644 "$HERE/ollama/override.conf" /etc/systemd/system/ollama.service.d/override.conf
  fi
fi
systemctl daemon-reload
systemctl enable job-search-os-backup.timer

cat <<'NEXT'

Next steps (docs/deployment/ORACLE_DEPLOYMENT.md):
  1. Edit pg_hba.conf (postgres/pg_hba.conf.example) and restart postgresql.
  2. Create the role and database (postgres/create-database.sql).
  3. Fill in /etc/job-search-os/backend.env (and worker.env).
  4. Install the Caddyfile, set your domain, reload caddy.
  5. Run scripts/deploy.sh to build and start the first release.
NEXT
