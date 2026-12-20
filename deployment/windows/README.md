# deployment/windows

Windows kit, separate from the Linux kit in [`../oracle/`](../oracle/). Written,
never run. It uses only built-in Windows features (Scheduled Tasks, folder links,
PowerShell 5.1).

## You install first
- PostgreSQL for Windows. In `postgresql.conf` set `listen_addresses = 'localhost'`,
  then create the database and role with [`../oracle/postgres/create-database.sql`](../oracle/postgres/create-database.sql).
  Its `bin` folder must be on PATH (`pg_dump`, `pg_restore`).
- Rust and Node (to build). Optional: Ollama (keep it on 127.0.0.1) and Caddy
  for HTTPS (proxy `/api/*` to `127.0.0.1:3000`, as in [`../oracle/caddy/Caddyfile`](../oracle/caddy/Caddyfile)).

## Steps (administrator PowerShell, repository root)
1. `powershell -ExecutionPolicy Bypass -File deployment\windows\scripts\install.ps1`
   creates `C:\JobSearchOS`, the backend task (starts at boot as LOCAL SERVICE,
   restarts on failure) and a nightly backup task (02:30).
2. Fill in `C:\JobSearchOS\config\.env`. For a no-AI server set `AI_EXECUTION_ENABLED=false`.
3. `powershell -ExecutionPolicy Bypass -File deployment\windows\scripts\deploy.ps1`
   builds, backs up the database, switches to the new release and switches back
   automatically if it is not ready within 90 seconds.

## Not yet in this kit
Rollback, restore and health-check scripts (the Linux kit has them). Until then:
switch back by re-pointing `C:\JobSearchOS\current` to an older folder in
`releases` and restarting the task; restore with `pg_restore --clean`.
Remove everything with `Unregister-ScheduledTask 'JobSearchOS backend','JobSearchOS backup'`.
