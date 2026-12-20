# Oracle Cloud Deployment (production backend)

This runbook installs the production backend on one Oracle Cloud VM: the
Rust/Axum API, PostgreSQL, Caddy (HTTPS) and, optionally, Ollama with an AI
worker. The frontend runs on Vercel ([VERCEL_CONFIGURATION.md](VERCEL_CONFIGURATION.md)).
For the architecture see [DEPLOYMENT_ARCHITECTURE.md](DEPLOYMENT_ARCHITECTURE.md);
for AI placement see [OLLAMA_WORKER_SETUP.md](OLLAMA_WORKER_SETUP.md).

All files referenced here are in [`deployment/oracle/`](../../deployment/oracle/):

| Path | Installed to | Purpose |
|---|---|---|
| `caddy/Caddyfile` | `/etc/caddy/Caddyfile` | TLS (Let's Encrypt), reverse proxy to `127.0.0.1:3000`, security headers, log redaction |
| `systemd/job-search-os.service` | `/etc/systemd/system/` | Backend service (hardened, graceful stop) |
| `systemd/job-search-os-worker.service` | `/etc/systemd/system/` | Oracle AI worker (Option B/C) |
| `systemd/job-search-os-backup.{service,timer}` | `/etc/systemd/system/` | Nightly `pg_dump` with retention |
| `postgres/10-job-search-os.conf` | `/etc/postgresql/<v>/main/conf.d/` | Loopback-only, SCRAM, sizing |
| `postgres/pg_hba.conf.example` | merge into `pg_hba.conf` | App role over loopback only |
| `postgres/create-database.sql` | run once | Least-privilege role and database |
| `env/backend.env.example` | `/etc/job-search-os/backend.env` (root, 0600) | Backend configuration and secrets |
| `env/worker.env.example` | `/etc/job-search-os/worker.env` (root:jsos-worker, 0640) | Oracle worker configuration |
| `ollama/override.conf` | `/etc/systemd/system/ollama.service.d/` | Keeps Ollama on 127.0.0.1 |
| `scripts/*.sh` | `/opt/job-search-os/scripts/` | install, deploy, rollback, backup, restore, healthcheck |

Nothing in this repository has been deployed or executed. Every command
below is for you to run.


> **Small VM without AI?** For a ~2 GB VM with no Ollama or models, follow
> this guide with the differences in [CLOUD_LIGHTWEIGHT](CLOUD_LIGHTWEIGHT.md)
> (`DEPLOYMENT_PROFILE=cloud_lightweight`, `AI_EXECUTION_ENABLED=false`).

## 1. Prerequisites and defaults

- **OS:** Ubuntu 22.04 or 24.04 (this was already the assumption in the
  existing docs; it remains the recommended default). An Ampere A1 (arm64)
  or AMD shape works. Build on the VM to avoid cross-compiling.
- **Size:** 2 OCPU / 12 GB RAM is comfortable for the backend, PostgreSQL
  and a 7B model (Option B). Without Ollama on the VM (Option A), 1 OCPU /
  4 GB is enough.
- **Storage:** the boot volume is persistent. For production, attach a
  separate **block volume** for PostgreSQL (§3.1), so the database survives
  instance rebuilds and can be backed up and resized on its own.
- **DNS:** an `A` record for the API host (e.g. `api.your-domain.example`)
  pointing at the VM's reserved public IP. Use a **reserved** public IP, so
  the address survives a stop/start.
- **One backend instance** is the supported production setup. Several
  instances sharing the database are safe for scheduling (a PostgreSQL
  advisory-lock leader runs discovery, schedules, analysis and recovery),
  with the caveat in the audit (A-08).

## 2. Network and firewall

| Layer | Allow | Deny |
|---|---|---|
| VCN security list / NSG (ingress) | TCP 22 from **your IP only**; TCP 80 and 443 from anywhere | Everything else, including 3000, 5432 and 11434 |
| Host firewall (iptables, Oracle Ubuntu images) | 22, 80, 443 | Everything else (image default) |
| Egress | HTTPS to job APIs, Let's Encrypt, Vercel edge (inbound via 443 only) | — |

Oracle's Ubuntu images ship iptables rules that drop 80/443. Open them,
keeping the image's REJECT rule last:

```bash
sudo iptables -I INPUT 6 -m state --state NEW -p tcp --dport 80 -j ACCEPT
sudo iptables -I INPUT 6 -m state --state NEW -p tcp --dport 443 -j ACCEPT
sudo netfilter-persistent save
```

Never open 3000 (backend), 5432 (PostgreSQL) or 11434 (Ollama). The
healthcheck script (§9) verifies that all three listen on loopback only.

SSH: key-only (`PasswordAuthentication no`). Consider the OCI Bastion
service instead of a public port 22.

## 3. First-time installation

```bash
sudo apt update
sudo apt install -y postgresql caddy build-essential pkg-config git curl
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh   # as your normal user; Rust ≥ 1.88
git clone <your repository> ~/job-search-os
sudo ~/job-search-os/deployment/oracle/scripts/install.sh            # add --with-worker for Option B/C
```

`install.sh` is idempotent and never overwrites secrets or data. It:

- creates the service users `jsos` (backend) and `jsos-worker` (worker),
  with no shell and no home;
- creates `/opt/job-search-os/{releases,scripts}`, `/etc/job-search-os`
  (0750) and `/var/backups/job-search-os` (postgres, 0700);
- copies the env templates (only if they are missing), the PostgreSQL
  conf.d file and the systemd units;
- enables the backup timer.

### 3.1 PostgreSQL on a block volume (recommended)

Attach a block volume in the OCI console, then:

```bash
sudo systemctl stop postgresql
sudo mkfs.ext4 -L pgdata /dev/oracleoci/oraclevdb        # new, EMPTY volume only
sudo mkdir -p /mnt/pgdata && echo 'LABEL=pgdata /mnt/pgdata ext4 defaults,noatime,_netdev,nofail 0 2' | sudo tee -a /etc/fstab
sudo mount /mnt/pgdata
sudo rsync -a /var/lib/postgresql/ /mnt/pgdata/
sudo mount --bind /mnt/pgdata /var/lib/postgresql   # or set data_directory; add the bind mount to fstab
sudo systemctl start postgresql
```

Enable block-volume backups (a backup policy) in OCI. They complement,
not replace, the logical dumps in §7.

### 3.2 Role and database

1. Merge `postgres/pg_hba.conf.example` into
   `/etc/postgresql/<v>/main/pg_hba.conf`. There must be no `0.0.0.0/0` line.
2. Restart PostgreSQL:
   ```bash
   sudo systemctl restart postgresql
   ```
3. Create the role and database:
   ```bash
   sudo -u postgres psql -v ON_ERROR_STOP=1 -v app_password="'$(openssl rand -hex 24)'" \
        -f ~/job-search-os/deployment/oracle/postgres/create-database.sql
   ```
   Note the password you generated: it goes into `DATABASE_URL`.

**Database roles.** `jsos_app` is not a superuser and cannot create roles or
databases. It owns only `job_search_os`, because the backend applies its
embedded migrations at startup (the existing migration strategy, kept
unchanged). A stricter optional split puts a migration owner role in
`DATABASE_URL` only during deploys and gives the runtime role DML only.
That needs the migrations run separately, so it is documented here but not
the default.

### 3.3 Configuration

```bash
sudoedit /etc/job-search-os/backend.env     # from env/backend.env.example
```

- `DATABASE_URL` uses `127.0.0.1` and the `jsos_app` password.
- `SETUP_TOKEN`: generate with `openssl rand -hex 32`; delete it after the
  first administrator exists.
- `CORS_ALLOWED_ORIGINS`: your Vercel URL(s).
- `AI_*`: see [OLLAMA_WORKER_SETUP.md](OLLAMA_WORKER_SETUP.md).

Secrets live only in `/etc/job-search-os/*.env`. Never put them in the
repository, in Vercel, or in shell history (use `sudoedit`).

### 3.4 HTTPS

```bash
sudo install -m 644 ~/job-search-os/deployment/oracle/caddy/Caddyfile /etc/caddy/Caddyfile
sudoedit /etc/caddy/Caddyfile      # replace api.your-domain.example
sudo systemctl reload caddy
```

Caddy obtains and renews the certificate automatically (ports 80/443 must
be open). It serves only `/api/*`, adds HSTS and the security headers,
removes cookies, `Authorization` and `X-CSRF-Token` from its logs, and
replaces any client-supplied `X-Forwarded-For`.

### 3.5 First release and administrator

```bash
cd ~/job-search-os && sudo deployment/oracle/scripts/deploy.sh
```

Then open the frontend. "Create the administrator" asks for `SETUP_TOKEN`.
Afterwards, remove `SETUP_TOKEN` from `backend.env` and restart:

```bash
sudo systemctl restart job-search-os
```

## 4. Services

| Unit | User | Runs | Restart | Stop |
|---|---|---|---|---|
| `job-search-os.service` | `jsos` | `/opt/job-search-os/current/job-search-os-backend` on 127.0.0.1:3000. Migrations at start. Leader-only schedulers. | `on-failure`, 5 s; gives up after 5 failures in 2 min | SIGTERM → in-flight requests finish (30 s) |
| `job-search-os-worker.service` | `jsos-worker` | `ai_worker` → backend API over loopback, Ollama on 127.0.0.1 | `always`, 10 s | SIGTERM → unfinished tasks released to the queue |
| `job-search-os-backup.timer` | `postgres` | nightly `backup.sh` (02:30) | — | — |
| `postgresql`, `caddy`, `ollama` | distro defaults | — | distro | — |

The units are hardened: `NoNewPrivileges`, `ProtectSystem=strict`, no
capabilities, private `/tmp` and devices, and restricted address families.
The backend writes no files.

**Logs:** `journalctl -u job-search-os -f`. Every line carries the
`request_id`, which is echoed in the `X-Request-Id` header. Caddy logs to
`/var/log/caddy/job-search-os.log`.

## 5. Health and readiness

| Endpoint | Meaning |
|---|---|
| `GET /api/v1/health` (public) | The process is up. Caddy polls it every 30 s. |
| `GET /api/v1/ready` (public) | The database is reachable. It also reports the AI mode, workers online and whether this instance is the leader. AI never makes the backend "not ready". |

Run the health checks:

```bash
/opt/job-search-os/scripts/healthcheck.sh https://api.your-domain.example
```

They check the services, local and public health, that the API requires
sign-in, that the backend, PostgreSQL and Ollama are bound to loopback only,
the backup timer, and that a recent backup exists.

## 6. Updates and rollback

```bash
cd ~/job-search-os && git pull
sudo deployment/oracle/scripts/deploy.sh
```

`deploy.sh` does the following:

1. Refreshes the operational scripts.
2. Builds with `cargo build --release --locked` as your user, never root.
3. Creates `/opt/job-search-os/releases/<UTC time>-<git sha>/` with both
   binaries, the list of embedded migrations (`MIGRATIONS`) and `REVISION`.
4. Takes a **pre-deploy database backup**, recorded in `PRE_DEPLOY_BACKUP`.
5. Lists any new migrations, which the new binary applies at startup.
6. Switches the `current` symlink atomically and restarts the backend, and
   the worker if it is enabled.
7. Waits for `/ready`. If the release does not become ready, it switches
   back to the previous release's binaries automatically.
8. Keeps the last 5 releases.

**Rollback** to the previous release or a named one:

```bash
sudo /opt/job-search-os/scripts/rollback.sh
sudo /opt/job-search-os/scripts/rollback.sh <release-dir-name>
```

Migrations are forward-only. A binary refuses to start against a database
that has migrations it does not contain (sqlx `VersionMissing`). So if the
newer release applied migrations:

1. `rollback.sh` detects this and stops.
2. Restore the pre-deploy dump with `restore.sh`. Data written since that
   dump is lost; that is why every deploy takes one.
3. Run `FORCE=1 rollback.sh`.

The Milestone 5.1 ownership migration also has a manual SQL rollback in
`backend/migrations_rollback/`.

## 7. Backups and restore

- **Nightly:** `job-search-os-backup.timer` runs `backup.sh` as `postgres`.
  It writes `pg_dump -Fc` to `/var/backups/job-search-os/`, verifies the
  archive with `pg_restore --list`, writes a SHA-256 file and keeps 14 days.
- **Before every deploy:** `deploy.sh`.
- **Manual:**
  ```bash
  sudo -u postgres /opt/job-search-os/scripts/backup.sh
  ```
- **Off-VM copy (recommended):** set `BACKUP_UPLOAD_CMD` in the backup unit
  to a script that uploads the file to a **private, encrypted** OCI Object
  Storage bucket, for example with the OCI CLI and an instance principal:
  `oci os object put --bucket-name jsos-backups --file "$1"`. Dumps contain
  personal data: never make the bucket public.
- **Restore:**
  ```bash
  sudo /opt/job-search-os/scripts/restore.sh /var/backups/job-search-os/<file>.dump
  ```
  The script asks you to type the database name. It verifies the checksum,
  takes a safety dump of the current database, stops the services, runs
  `pg_restore --clean --if-exists --single-transaction` (all or nothing),
  restarts and waits for `/ready`.
- **Test restores** regularly on a scratch database:
  ```bash
  sudo -u postgres createdb jsos_restore_test
  sudo -u postgres pg_restore -d jsos_restore_test <file>.dump
  ```

## 8. Single scheduler guarantee

Only the instance holding the PostgreSQL advisory lock (`leader.rs`) runs
discovery cycles, scheduled profiles, the analysis worker and watchdog, AI
lease recovery and startup recovery. The lock lives on one dedicated
connection. If that process dies, PostgreSQL releases the lock and another
instance takes over within 15 s. `/api/v1/ready` shows `"leader": true` on
the active instance.

## 9. Operations checklist

- [ ] Only 22 (your IP), 80 and 443 are open in the VCN **and** iptables.
- [ ] `healthcheck.sh` passes: backend, PostgreSQL and Ollama on loopback;
      a backup newer than 2 days.
- [ ] `/etc/job-search-os/backend.env` is `root:root 0600`; `worker.env` is
      `root:jsos-worker 0640`.
- [ ] `SETUP_TOKEN` removed after setup; at least two administrators.
- [ ] `APP_ENV=production` (Secure cookies). `CORS_ALLOWED_ORIGINS` lists
      exact origins only.
- [ ] Off-VM backup copy configured and a test restore done.
- [ ] Worker secrets rotated when a machine is lost (Operations →
      Configuration → Worker credentials → Rotate / Revoke).
- [ ] `cargo audit` / `npm audit` checked before each release.
- [ ] OS security updates (`unattended-upgrades`) enabled.

## 10. What needs a restart

| Change | How |
|---|---|
| `backend.env` (database, CORS, cookies, setup token, Ollama URL, `AI_WORKERS`, source keys) | `sudo systemctl restart job-search-os` |
| `worker.env` | `sudo systemctl restart job-search-os-worker` |
| AI on/off, `AI_EXECUTION`, model, timeouts, routing policy, preferred worker/model, discovery schedule, worker credentials | Operations → Configuration, no restart (all instances within 30 s) |
| Caddyfile | `sudo systemctl reload caddy` |
| PostgreSQL conf | `sudo systemctl restart postgresql` (the backend reconnects) |
