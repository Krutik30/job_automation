# File Storage

Uploaded resumes (and, later, other user documents) must outlive any
computer that processes AI work. The authoritative copy is always on the
Oracle side; compute nodes never store files.

## What is stored where

| Data | Where | Notes |
|---|---|---|
| Uploaded original resumes | `resume_imports` row + storage backend | Owner, original name, detected content type, size, SHA-256, storage location |
| Extracted resume text | `resume_imports.original_text` | Always in PostgreSQL |
| Generated resumes (PDF/DOCX/TXT) | Not stored | Rendered on demand from the saved, approved `resume_versions.content`, so exports always match what was approved |
| Cover letters, applications | PostgreSQL rows | No files |
| Career evidence links | `career_evidence` (URL/text) | `storage_key` column reserved; no upload endpoint yet |

## Backends (`backend/src/storage.rs`)

| `FILE_STORAGE` | Bytes live in | Backup | Use when |
|---|---|---|---|
| `database` (default) | `resume_imports.original_file` (BYTEA) | Included in every `pg_dump` | Default; simplest, transactional |
| `filesystem` | `FILE_STORAGE_DIR` on the Oracle VM's persistent block volume (e.g. `/var/lib/job-search-os/files`) | Nightly `job-search-os-files-backup.service` archive + `pg_dump` of the same night | Large volumes of files; keeps the database small |

Never point `FILE_STORAGE_DIR` at a container's writable layer, a temporary
directory or a compute node. On Oracle, systemd's `StateDirectory` makes
`/var/lib/job-search-os` the only writable path of the backend.

**OCI Object Storage (`FILE_STORAGE=object`, implemented Dec 2026).**
`storage/object.rs` talks to OCI Object Storage's S3-compatible API with
AWS Signature V4 (no new dependency): a **private** bucket, customer secret
keys held only in the backend environment (`OBJECT_STORAGE_*`), and every
download streamed through the backend after the ownership check (no public
or pre-authenticated URLs). Enable server-side encryption on the bucket in
OCI. Rows carry `storage_backend`, so database, filesystem and object rows
coexist; switching affects new files only. Used for uploaded resumes and for
saved resume artifacts ([RESUME_STORE](RESUME_STORE.md)). Not verified
against a live bucket in this change — test a round trip after configuring.

## Rules enforced in code

- **Ownership on every access.** Every read, download and delete selects the
  row with `id = $1 AND user_id = $2`; another user's id answers 404.
- **Server-generated keys** `users/<user>/<area>/<uuid>.<ext>`; client file
  names are never used in paths. `valid_key` rejects `..`, absolute paths and
  unexpected characters.
- **Validation:** 8 MB limit; type detected from the content (magic bytes:
  `%PDF-`, ZIP for DOCX, UTF-8 text) and must agree with the name; the stored
  and served content type is the detected one, never the client's.
- **Safe downloads:** `Content-Disposition: attachment` with a sanitised
  name, `X-Content-Type-Options: nosniff`, `Cache-Control: no-store`.
- **Atomic writes** (temporary file + fsync + rename), owner-only permissions
  on Unix. A failed database insert removes the just-written file.
- **Deletion:** deleting an import deletes its row, then its file (a failure
  is logged as an orphan, never shown as success for a missing row). *Delete
  original file* clears the bytes but keeps the text and traceability.
- **Compute nodes** receive only the extracted text inside an AI task's
  prompt for the task they claimed, never files or storage keys.

## Retention

- Originals are kept until the user deletes the file or the import.
- AI task payloads (which may contain resume text) are purged after
  `AI_TASK_RETENTION_DAYS` (7) by the existing recovery job.
- Imports reference their owner with `ON DELETE RESTRICT` (users
  migration): an account's data must be removed before the account itself,
  so files are never orphaned silently by an account deletion.

## Migrating existing files without losing references

Nothing moves automatically, and this implementation moved no data.

- **Database → filesystem:** set `FILE_STORAGE=filesystem` and restart. New
  uploads go to the volume; existing rows keep `storage_backend = 'database'`
  and keep working. To move old files as well (optional), take a backup, then
  for each row: write `original_file` to a new key, set `storage_backend =
  'filesystem'`, `storage_key = <key>`, `original_file = NULL` in one
  transaction per row, verifying `file_sha256` after the write. Never delete
  the database copy before the file is verified.
- **Local development files → production:** local and production databases
  are independent; there is no file migration between them. Re-upload the
  resume in the production app (the import keeps its own original).
- **Filesystem → another VM:** stop the backend, copy `FILE_STORAGE_DIR`
  (e.g. `rsync -a`) together with a `pg_dump` taken at the same time, restore
  both, start the backend. Keys are relative, so the directory can move.

## Restore

Restore the database dump and, with `filesystem` storage, the file archive of
the same night (`tar -xzf files-<ts>.tar.gz -C $FILE_STORAGE_DIR`) before
starting the backend. A row whose file is missing answers *No original file
is stored for this import*; the text and records are unaffected.
