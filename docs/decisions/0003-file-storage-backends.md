# 0003 — User files: database by default, filesystem volume optional

**Context.** Uploaded resumes were stored only as `BYTEA`. That is durable
and backed up with the database, but has no metadata and no path to larger
volumes.

**Decision.** Introduce `backend/src/storage.rs` with two backends:
`database` (default, unchanged behaviour) and `filesystem` (a persistent
volume on the Oracle VM). Rows record `storage_backend`, `storage_key`, size
and SHA-256. Object storage (OCI, S3-compatible) is designed but not built.

**Consequences.** No behaviour change by default. Filesystem storage needs
its own backup (provided) and a restore that pairs it with the database.
Files never live on compute nodes. See
[FILE_STORAGE.md](../architecture/FILE_STORAGE.md).
