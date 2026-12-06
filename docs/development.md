
# Development Setup

## Requirements

- Rust and Cargo
- Node.js and npm
- PostgreSQL
- Git

Docker is not required.

## Backend setup

Open PowerShell:

```powershell
cd backend
Copy-Item .env.example .env
```

Configure `DATABASE_URL` in `.env` with your local PostgreSQL credentials.

Run:

```powershell
cargo run
```

Backend address:

http://127.0.0.1:3000

Health endpoint:

http://127.0.0.1:3000/api/v1/health

Readiness endpoint:

http://127.0.0.1:3000/api/v1/ready

Pending SQL migrations are applied automatically during startup.

## Backend quality checks

From the backend directory:

```powershell
cargo fmt --check
cargo check
cargo clippy -- -D warnings
cargo test
```

## Frontend setup

Open another PowerShell terminal:

```powershell
cd frontend
npm install
npm run dev
```

Frontend address:

http://localhost:5173

## Frontend production build

```powershell
npm run build
```

## Database migrations

Create new SQL migration files inside:

`backend/migrations/`

Use timestamped, descriptive filenames.

Example:

`202612050001_create_user_profiles.sql`

Applied migrations must not be edited. Add a new migration for subsequent schema changes.
