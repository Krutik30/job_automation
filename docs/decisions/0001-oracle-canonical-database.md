# 0001 — Oracle PostgreSQL is the single canonical production database

**Context.** Work happens on several computers (Windows PC, Oracle VM, more
powerful machines when available). Data tied to one of them would be lost or
diverge when it is switched off.

**Decision.** All users, profiles, jobs, resumes, applications, interview
data, preferences, AI task metadata and history live only in the Oracle
PostgreSQL database behind the Oracle backend. Other computers never connect
to it. Local development databases are separate and disposable; there is no
synchronisation between databases.

**Consequences.** Compute is replaceable; backups are one place. The local
stack guards against pointing at production (`REQUIRE_LOCAL_DATABASE`).
Offline use of the production data is not supported.
