
# System Architecture

## Architecture style

Personal Job Search OS uses a modular monolith architecture.

The backend is a Rust application built with Axum.
The frontend is a React application built with TypeScript and Vite.
PostgreSQL is the primary relational database.

## Components

### Frontend
- React
- TypeScript
- Vite
- API communication through the `/api` proxy

### Backend
- Rust
- Axum
- Tokio
- SQLx
- Tracing

### Database
- PostgreSQL
- SQL migration files
- SQLx migration runner

## Request flow

1. User interacts with the React frontend.
2. Frontend sends an HTTP request to the backend.
3. Axum routes the request to the appropriate module.
4. Backend accesses PostgreSQL through SQLx when needed.
5. Backend returns a JSON response.
6. Frontend displays the result.

## Design principles

- Modular backend structure.
- Clear separation between API, business logic and infrastructure.
- SQL migrations are the source of truth for database schema.
- Secrets are stored in local environment configuration.
- Imported external content must be treated as untrusted.
- User approval is required before external actions.
- Career claims must be traceable to user-provided evidence.
