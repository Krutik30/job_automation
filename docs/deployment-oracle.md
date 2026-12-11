# Deployment: Oracle Cloud backend · Vercel frontend · Windows AI worker (Milestone 5)

```mermaid
flowchart LR
    B[Browser / phone] -->|HTTPS| V[Vercel<br/>static React app]
    B -->|HTTPS + session cookie| C[Caddy :443<br/>Oracle VM]
    C --> API[Backend 127.0.0.1:3000<br/>leader: schedulers + analysis]
    API --> PG[(PostgreSQL<br/>localhost only)]
    W1[AI worker on Oracle] -->|API over loopback/HTTPS| API
    W1 --> O1[Ollama 127.0.0.1:11434]
    W2[AI worker on Windows PC] -->|outbound HTTPS| C
    W2 --> O2[Ollama 127.0.0.1:11434]
```

Only ports **80/443** are public. PostgreSQL, Ollama and the backend port stay
on localhost. The Windows PC has no public IP or open port.

**Assumptions (no existing doc fixes these; adjust as needed):**
- An Oracle Cloud compute instance running **Ubuntu 22.04/24.04**. An Ampere
  A1 (arm64) or AMD shape both work; build on the VM to avoid
  cross-compiling. Model size decides RAM: a 7B model needs about 8 GB.
- A domain (or subdomain) pointed at the VM's public IP, for example
  `api.your-domain.example`.
- systemd and Caddy for the service and TLS. Files are in `deploy/oracle/`.

## 1. Oracle VM

1. **Networking.**
   - VCN security list / NSG: allow ingress TCP 22 (your IP only), 80 and
     443. Nothing else.
   - On Ubuntu images, also open 80/443 in the host firewall. Oracle images
     ship iptables rules that drop them:
     ```bash
     sudo iptables -I INPUT -p tcp -m multiport --dports 80,443 -j ACCEPT
     sudo netfilter-persistent save
     ```
2. **Packages.**
   ```bash
   sudo apt update
   sudo apt install -y postgresql caddy build-essential pkg-config
   ```
   Then install Rust (rustup, ≥ 1.88) and Node is **not** needed on the VM.
3. **PostgreSQL** (local only; Ubuntu's default `listen_addresses` is
   localhost, so keep it):
   ```bash
   sudo -u postgres createuser jsos -P
   sudo -u postgres createdb -O jsos job_search_os
   ```
4. **Ollama (optional cloud worker).** Install it and pull your model
   (`ollama pull <OLLAMA_MODEL>`). It listens on `127.0.0.1:11434`; never set
   `OLLAMA_HOST=0.0.0.0`.
5. **Build.**
   ```bash
   git clone <your repo> ~/job-search-os
   cd ~/job-search-os/backend
   cargo build --release
   ```
   Then create the service user and install the binaries:
   ```bash
   sudo useradd --system --home /opt/job-search-os jsos
   sudo mkdir -p /opt/job-search-os /etc/job-search-os
   sudo cp target/release/job-search-os-backend target/release/ai_worker /opt/job-search-os/
   ```
   Migrations are embedded in the binary and applied at startup.
6. **Configuration.** Create `/etc/job-search-os/backend.env` from
   `backend/.env.example` (`chmod 600`, `chown jsos`). Set at least:
   ```dotenv
   APP_ENV=production
   APP_HOST=127.0.0.1
   APP_PORT=3000
   DATABASE_URL=postgres://jsos:<password>@127.0.0.1:5432/job_search_os
   SETUP_TOKEN=<openssl rand -hex 32>        # first start only, then remove
   CORS_ALLOWED_ORIGINS=https://<your-app>.vercel.app
   SESSION_COOKIE_SAMESITE=lax               # none only without the Vercel /api rewrite
   OLLAMA_MODEL=<model name>
   AI_EXECUTION=workers
   AI_WORKERS=oracle-1:cloud:<secret-1>,windows-pc:local:<secret-2>
   AI_ROUTING_POLICY=any_available
   RUST_LOG=info
   ```
   Keep `DISCOVERY_*` and provider keys (Adzuna, Jooble) here too.
   `APP_API_TOKEN` is no longer used; remove it if present. Worker secrets
   can also be created later in Operations → Configuration instead of
   `AI_WORKERS`.
7. **Services.**
   ```bash
   sudo cp deploy/oracle/job-search-os.service deploy/oracle/job-search-os-worker.service /etc/systemd/system/
   sudo systemctl daemon-reload
   sudo systemctl enable --now job-search-os
   ```
   For the cloud worker, create `/etc/job-search-os/worker.env` from
   `backend/worker.env.example`:
   ```dotenv
   WORKER_API_URL=http://127.0.0.1:3000
   WORKER_ID=oracle-1
   WORKER_SECRET=<secret-1>
   ```
   Then `sudo systemctl enable --now job-search-os-worker`.
8. **TLS / reverse proxy.**
   ```bash
   sudo cp deploy/oracle/Caddyfile /etc/caddy/Caddyfile
   ```
   Edit the domain, then `sudo systemctl reload caddy`. Caddy obtains and
   renews the certificate automatically.
9. **Check.**
   ```bash
   curl https://api.your-domain.example/api/v1/health
   curl https://api.your-domain.example/api/v1/ready
   ```
   `/ready` reports the database, AI mode, workers online and the leader flag.
   Every other route answers 401 without the token.

**Restart behaviour:**
- systemd restarts the services on failure.
- On stop (SIGTERM), in-flight requests finish.
- Worker task leases expire, and the leader re-queues them.
- Interrupted analyses, searches, discovery cycles and resume generations are
  recovered at the next start.

**Logs:**
- `journalctl -u job-search-os -f`. Every request line carries `request_id`,
  echoed in the `X-Request-Id` response header.
- Caddy logs to `/var/log/caddy/`.

**Safe updates.**
1. Back up the database:
   ```bash
   pg_dump -Fc job_search_os > backup-$(date +%F).dump
   ```
2. `git pull`, then `cargo build --release`.
3. Stop the service, copy the new binaries, start the service, then check
   `/ready`.

There are no down-migrations: roll back by restoring the dump and the
previous binary. More than one backend instance is safe: a PostgreSQL
advisory lock elects one leader for schedulers and analysis.

## 2. Vercel (frontend)

1. Import the repository and set **Root Directory** to `frontend`.
   `frontend/vercel.json` sets the build (`npm run build`), the output
   (`dist`) and headers that make the service worker update reliably.
2. Environment variables (Production, and Preview if wanted). These are
   public:
   - One backend: `VITE_API_BASE_URL=https://api.your-domain.example`.
   - Switchable backends: `VITE_BACKENDS` and `VITE_DEFAULT_BACKEND`, as
     described in [environments.md](environments.md). **Never** put the
   setup token, database URLs or worker secrets in Vercel.
   - Recommended for cookies: add a rewrite of `/api/:path*` to the backend
     in `vercel.json` and leave `VITE_API_BASE_URL` empty, so the API is
     same-site (see [environments.md](environments.md#cookies-cors-and-vercel-milestone-51)).
3. Deploy, then add the Vercel URL to `CORS_ALLOWED_ORIGINS` on the backend
   and restart it.
4. Open the site. The first visit shows **Create the administrator**:
   enter `SETUP_TOKEN`, your email and a password (12+ characters). All
   data already in this database is assigned to you. Then remove
   `SETUP_TOKEN` from the backend environment and restart.
5. Add other people in **Users** (admin only). Each user starts with an
   empty private workspace and changes the temporary password at first
   sign-in. There is no public sign-up.

Local development is unchanged. With `VITE_API_BASE_URL` empty, `npm run dev`
proxies `/api` to `127.0.0.1:3000`.

## 3. Windows PC worker (optional)

1. Install Ollama, pull the same model (`ollama pull <OLLAMA_MODEL>`), and
   keep Ollama bound to `127.0.0.1` (the default).
2. Copy `backend/worker.env.example` to `backend/worker.env`:
   ```dotenv
   WORKER_API_URL=https://api.your-domain.example
   WORKER_ID=windows-pc
   WORKER_SECRET=<secret-2 from AI_WORKERS, or shown once by Operations → Configuration → Add worker>
   WORKER_MAX_CONCURRENT=1
   ```
3. Run:
   ```powershell
   cd backend; cargo run --release --bin ai_worker
   ```
   It connects outbound over HTTPS only. Stop it with Ctrl+C: unfinished
   tasks are handed back.
4. Optional: run it at logon with Task Scheduler.
   - Program: `target\release\ai_worker.exe`
   - Start in: `backend`

The worker shows up on **Operations** after its first heartbeat, with its
models. Use the Operations page to enable/disable it, set concurrency, pause
AI or choose the routing mode.

## 4. Local development (unchanged)

`backend/.env` with local `DATABASE_URL`, `OLLAMA_MODEL`, a `SETUP_TOKEN`
for the first start, and no `AI_EXECUTION` or `CORS_*`. The backend binds
`127.0.0.1` and calls local Ollama directly. Since Milestone 5.1 the local
backend also has accounts: create its administrator once (the local
database's existing data is assigned to that administrator). Local and
Oracle accounts are independent. To try workers locally, set
`AI_EXECUTION=workers` and `AI_WORKERS=dev:local:<32+ chars>`, then run the
worker with `WORKER_API_URL=http://127.0.0.1:3000`.

## 5. Security checklist

- [ ] Only 80/443 (and SSH from your IP) open in the VCN **and** iptables.
- [ ] PostgreSQL and Ollama bound to localhost.
- [ ] `SETUP_TOKEN` removed after setup; worker secrets and DB password are long and random,
      and live only in `/etc/job-search-os/*.env` (mode 600) and your local
      `worker.env`.
- [ ] `CORS_ALLOWED_ORIGINS` lists only your Vercel URL(s).
- [ ] Rotate a worker secret in Operations → Configuration (provisioned
      workers) or by changing `AI_WORKERS` and restarting (env workers).
- [ ] `APP_ENV=production` (Secure cookies). If you use
      `SESSION_COOKIE_SAMESITE=none`, CORS lists exact origins only.
- [ ] At least two administrators, or a tested way to reach the database:
      the last enabled admin cannot be disabled, but a lost password needs
      another admin to issue a reset.
- [ ] Regular `pg_dump` backups, stored encrypted (they contain personal
      data).
