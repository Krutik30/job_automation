# Full Local Development Environment (optional)

Runs the whole application on one machine for development: PostgreSQL,
backend, frontend (Vite dev server), and optionally Ollama and a worker.
For everyday AI capacity against production, use
[../compute-node](../compute-node/README.md) instead.

```powershell
Copy-Item .env.example .env
docker compose up -d --build
```
Open http://127.0.0.1:5173 and create the first administrator with
`DEV_SETUP_TOKEN`. Add local AI with `docker compose --profile ai up -d --build`,
then `docker compose exec ollama ollama pull <model>` and set
`DEV_OLLAMA_MODEL`.

## It cannot become a second production database

- The database is a disposable container volume (`jsos-dev-postgres`). There
  is no synchronisation with Oracle in either direction, and none should be
  added: two independent databases would create conflicting records.
- The backend runs with `REQUIRE_LOCAL_DATABASE=true`: it refuses to start
  unless `DATABASE_URL` points at this stack's `postgres` service or
  localhost.
- To work with real data, use the production app; to test with realistic
  data, create it in the local app (or import your own resume there).
- `docker compose down -v` deletes the local data (never production data).

Ports are bound to `127.0.0.1` only. Uploaded files are kept in the
`jsos-dev-files` volume (`FILE_STORAGE=filesystem`), which also exercises the
filesystem storage backend.
