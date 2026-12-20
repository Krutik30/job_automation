# Resume Store

Every generated resume version is kept, with the exact files that were
saved. Code: `backend/src/resume/library.rs`, `backend/src/api/resume_library.rs`,
`backend/src/storage.rs` (+ `storage/object.rs`). Migration
`202612240001_resume_store.sql`. UI: **Resume Library** (`#/library`).

## 1. What existed and what was missing

| Concern | Before | Now |
|---|---|---|
| Version record (content, job title/company copy, selection snapshot, blueprint, selection revision) | `resume_versions`, kept | unchanged (reused) |
| Job deleted | `job_id` SET NULL, version kept | unchanged; library shows *Job removed* |
| PDF / DOCX / text | **rendered on every download**, never kept | saved once as `resume_artifacts`, served byte for byte |
| HTML | none | `export::to_html`, saved like other formats |
| Approved content immutable | application code only | + trigger `trg_resume_version_content_guard` |
| Which version was submitted | `applications.resume_version_id` (current) | + `submitted_resume_version_id` and `submitted_artifact_ids`, RESTRICT |

## 2. Model

`resume_artifacts` (one row per saved file):

| Column | Meaning |
|---|---|
| `resume_version_id`, `user_id` | owner and version (trigger checks they match) |
| `format` | pdf · docx · html · txt |
| `content_sha256` | SHA-256 of the structured content that was rendered |
| `template_id`, `template_version`, `renderer_version` | `ats-classic` v1, renderer v1 (`export::RENDERER_VERSION`) |
| `file_name`, `content_type`, `byte_size`, `sha256` | file metadata; `sha256` of the bytes |
| `storage_backend`, `storage_key`, `data` | where the bytes are (`data` only for the database backend) |
| `provenance` | version status and number, blueprint id, selection id and revision at render time |

Unique per (version, format, content hash, renderer, template). Rows are
immutable (UPDATE raises). Version rows referenced by artifacts or by a
submitted application cannot be deleted (RESTRICT).

## 3. Rules

1. **First export saves, later exports read.** `ensure()` looks for the
   newest artifact of the version's *current* content in that format; only
   if none exists is the file rendered, stored and recorded.
2. **Never silently re-render.** Downloads verify the SHA-256. A missing or
   altered file returns an explanatory error (409) and is reported by the
   integrity check; it is not replaced.
3. **Edits create new artifacts.** Drafts are working copies: editing changes
   the content hash, so the next export is a new artifact; earlier files stay.
   Approved content cannot change (trigger), so its files are final.
4. **Explicit re-render.** `POST /resume/versions/{id}/artifacts
   {format, rerender: true}` renders with the current renderer and stores a
   new artifact (or returns the one already made by this renderer).
5. **Snapshots.** Approval and *I submitted it* save PDF, DOCX and HTML.
   A storage failure there is logged and does not undo the approval or
   submission; the files are saved on the next download (approved content
   is read-only and the renderers are deterministic per version).
6. **New version from an old one** uses the existing *Duplicate*.

## 4. Storage

`FILE_STORAGE` (backend environment, shared with uploaded resumes):

| Backend | Where | Use |
|---|---|---|
| `database` (default) | `resume_artifacts.data` (BYTEA) | Development and small single-VM setups. Justification: resume files are small (tens of KB), and keeping them in PostgreSQL means one `pg_dump` covers everything (ADR [0003](../decisions/0003-file-storage-backends.md)). Not recommended once artifacts accumulate on a small VM. |
| `filesystem` | `FILE_STORAGE_DIR/users/<user>/resume-artifacts/<uuid>.<ext>` | Local development or a persistent volume; back it up with the database. |
| `object` | private bucket via the S3-compatible API (OCI Object Storage) | **Recommended for production.** Configure `OBJECT_STORAGE_*`. |

Safety (all backends): keys are generated (`users/<user>/<area>/<uuid>.<ext>`),
never derived from user input; `valid_key` rejects traversal; users are
separated by key prefix and by the owner check on every row; the storage
directory and bucket are never served directly. The object backend signs
requests (AWS SigV4, implemented without new dependencies), keeps
credentials in the backend only, and the browser only ever downloads through
the authenticated API (no bucket URL, no pre-authenticated request).
Changing `FILE_STORAGE` affects new files only; existing rows keep their
backend and remain readable while that backend stays configured.

## 5. Retention and deletion

- No automatic deletion of resumes or artifacts exists.
- Deleting an application does not delete its resume (and a submitted
  version cannot be deleted while referenced).
- Deleting a job keeps its resumes and files.
- Removing a user (administrative, manual) must delete artifacts first; the
  RESTRICT keys prevent silent cascades.
- Consistency: if storing the row fails after the bytes were written, the
  bytes are removed; `GET /admin/resume-artifacts/integrity` (read-only)
  verifies checksums of recent artifacts and, for filesystem storage, lists
  files no row references. Nothing is deleted automatically; an operator
  decides.
- A future retention policy (e.g. drafts older than N months that were never
  approved or submitted) must be documented here before any deletion code is
  added.

## 6. API

| Method | Path | |
|---|---|---|
| GET | `/resume/library` | search: `q`, `company`, `title`, `from`, `to`, `application_status` (or `none`), `format`, `submitted` |
| GET | `/resume/library/{id}` | entry, saved artifacts, version history |
| PUT | `/resume/library/{id}/label` | `{label}` (metadata) |
| GET | `/resume/versions/{id}/export?format=` | saved file for current content (creates on first use) |
| POST | `/resume/versions/{id}/artifacts` | `{format, rerender}` |
| GET | `/resume/artifacts/{id}` | exact saved bytes; HTML with `CSP: sandbox` |
| GET | `/admin/resume-artifacts/integrity` | admin; ids and counts only |

## 7. Integrity audit (December 2026)

| Check | Result |
|---|---|
| DOCX archive timestamps | fixed 1980-01-01 DOS date; `core.xml` has no dates → deterministic |
| PDF metadata | Producer only, no CreationDate / document ID → deterministic |
| HTML | self-contained (inline CSS, no scripts, fonts or remote resources); served with `CSP: sandbox` |
| Renderer versioning | `RENDERER_VERSION`, `TEMPLATE_ID`/`VERSION` stored per artifact |
| Row before bytes? | never: bytes are written (and, for object storage, read back and compared) before the row is inserted; a failed insert removes the bytes |
| Missing / corrupted bytes | `Missing` (409) and checksum mismatch (409); reported by the integrity check; never re-rendered |
| Submitted documents | `submitted_resume_version_id` and `submitted_artifact_ids` cannot be changed once set (trigger `trg_application_submission_guard`) |
| Location moves | the artifact guard allows only `storage_backend` / `storage_key` / `data` to change, with all other columns (including `sha256`) identical |

**Generation manifest:** `GET /resume/artifacts/{id}/manifest` derives it from
immutable data — version, blueprint, selection id and revision, format,
content and file checksums, template/renderer versions, timestamp, storage
backend and key, and the applications submitted with that file. No second
copy is stored, so it cannot drift.

**Storage migration:** `POST /admin/resume-artifacts/migrate?batch=20` moves
artifacts that are not in the configured `FILE_STORAGE` backend: read +
verify → write → read back + verify → switch the row's location → delete the
old copy. Resumable and idempotent; stop and re-run at any time. Nothing runs
automatically. Uploaded resumes (`resume_imports`) are not migrated by it.

**Object storage (OCI) — verified statically, not against a live bucket:**
SigV4 with path-style URLs (`/<bucket>/<key>`), `x-amz-date` /
`x-amz-content-sha256` signed, region from `OBJECT_STORAGE_REGION`, keys
restricted to `[A-Za-z0-9-_./]` (no encoding needed), 30 s timeout, three
attempts with backoff for network errors / 429 / 5xx, upload verified by
read-back, 404 → missing, 401/403 → configuration error. Before production:
confirm the OCI *Amazon S3 Compatibility API* endpoint for your namespace and
region, a customer secret key limited to the bucket, and one manual round
trip (upload, download, checksum). Files are small (≤ 20 MB by constraint);
multipart upload is not implemented.

**Orphans:** if a row insert fails after upload the object is deleted; if
the process stops in between, an orphan may remain. Filesystem orphans are
listed by the integrity check; for object storage compare the bucket listing
with `resume_artifacts.storage_key` and delete unmatched keys by hand.

## 8. Limitations

- Object-storage orphan listing is not implemented (use the bucket's own
  listing); filesystem orphan listing scans at most 2000 files.
- Moving existing files between backends is a manual operation.
- One template exists (`ats-classic`).
