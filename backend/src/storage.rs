//! Durable storage for user files (uploaded resumes today; other documents
//! later). The database row always owns the file: it holds the owner, the
//! original name, the content type, the size, the SHA-256 and where the
//! bytes are. Callers check ownership on the row before calling anything
//! here; this module never decides who may read a file.
//!
//! Backends (backend environment, restart to change):
//! - `FILE_STORAGE=database` (default): bytes in the row (`BYTEA`). Covered
//!   by `pg_dump`, nothing else to back up.
//! - `FILE_STORAGE=filesystem`: bytes under `FILE_STORAGE_DIR`, a persistent
//!   volume on the Oracle backend (never a container's writable layer and
//!   never a compute node). Back it up with the database.
//!
//! - `FILE_STORAGE=object`: a private bucket through the S3-compatible API
//!   (OCI Object Storage; [`object`]). Recommended for production artifacts
//!   on a small VM (keeps the database and its backups small).
//!
//! See docs/architecture/FILE_STORAGE.md and docs/architecture/RESUME_STORE.md.
//!
//! Keys are generated here (`users/<user>/<area>/<uuid>.<ext>`), never taken
//! from a file name, so a client cannot choose or traverse a path.

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub mod object;

#[derive(Debug, Clone, PartialEq)]
pub enum Backend {
    Database,
    Filesystem(PathBuf),
    Object(object::ObjectConfig),
}

impl Backend {
    pub fn name(&self) -> &'static str {
        match self {
            Backend::Database => "database",
            Backend::Filesystem(_) => "filesystem",
            Backend::Object(_) => "object",
        }
    }
}

#[derive(Debug)]
pub enum StorageError {
    /// Misconfiguration (e.g. FILE_STORAGE_DIR missing or not absolute).
    Config(String),
    Io(String),
    NotFound,
}

impl std::fmt::Display for StorageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StorageError::Config(m) => write!(f, "File storage is misconfigured: {m}"),
            StorageError::Io(m) => write!(f, "File storage error: {m}"),
            StorageError::NotFound => write!(f, "The stored file is missing"),
        }
    }
}

/// Configured backend (`FILE_STORAGE`, `FILE_STORAGE_DIR`).
pub fn backend() -> Result<Backend, StorageError> {
    let kind = crate::config::settings::get("FILE_STORAGE").unwrap_or_else(|| "database".into());
    match kind.trim().to_ascii_lowercase().as_str() {
        "" | "database" => Ok(Backend::Database),
        "filesystem" => {
            let dir = crate::config::settings::get("FILE_STORAGE_DIR")
                .ok_or_else(|| StorageError::Config("FILE_STORAGE=filesystem needs FILE_STORAGE_DIR".into()))?;
            let path = PathBuf::from(dir.trim());
            if !path.is_absolute() {
                return Err(StorageError::Config("FILE_STORAGE_DIR must be an absolute path".into()));
            }
            Ok(Backend::Filesystem(path))
        }
        "object" => Ok(Backend::Object(object::ObjectConfig::from_settings()?)),
        other => Err(StorageError::Config(format!("unknown FILE_STORAGE '{other}' (database | filesystem | object)"))),
    }
}

/// Lowercase extension from an allow-list, else "bin".
pub fn safe_extension(file_name: &str) -> &'static str {
    let lower = file_name.to_ascii_lowercase();
    for ext in ["pdf", "docx", "txt", "html"] {
        if lower.ends_with(&format!(".{ext}")) {
            return ext;
        }
    }
    "bin"
}

/// `users/<user>/<area>/<uuid>.<ext>`; `area` is a fixed identifier.
pub fn new_key(user: Uuid, area: &'static str, file_name: &str) -> String {
    format!("users/{user}/{area}/{}.{}", Uuid::new_v4(), safe_extension(file_name))
}

/// Keys this module generated: ASCII letters, digits, '-', '_', '.', '/',
/// no empty, '.' or '..' segments, no leading '/'.
pub fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 300
        && !key.starts_with('/')
        && key.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'))
        && key.split('/').all(|s| !s.is_empty() && s != "." && s != "..")
}

fn path_for(dir: &Path, key: &str) -> Result<PathBuf, StorageError> {
    if !valid_key(key) {
        return Err(StorageError::Io("invalid storage key".into()));
    }
    Ok(dir.join(key))
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Write atomically (temporary file, fsync, rename). Owner-only permissions
/// on Unix.
pub async fn write(dir: &Path, key: &str, bytes: &[u8]) -> Result<(), StorageError> {
    let path = path_for(dir, key)?;
    let io = |e: std::io::Error| StorageError::Io(e.kind().to_string());
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await.map_err(io)?;
    }
    let tmp = path.with_extension(format!("partial-{}", Uuid::new_v4()));
    let bytes = bytes.to_vec();
    let tmp_clone = tmp.clone();
    tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        use std::io::Write;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp_clone)?;
        file.write_all(&bytes)?;
        file.sync_all()
    })
    .await
    .map_err(|e| StorageError::Io(e.to_string()))?
    .map_err(io)?;
    if let Err(e) = tokio::fs::rename(&tmp, &path).await {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(io(e));
    }
    Ok(())
}

pub async fn read(dir: &Path, key: &str) -> Result<Vec<u8>, StorageError> {
    let path = path_for(dir, key)?;
    match tokio::fs::read(&path).await {
        Ok(b) => Ok(b),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(StorageError::NotFound),
        Err(e) => Err(StorageError::Io(e.kind().to_string())),
    }
}

/// Remove a file; a missing file is not an error (idempotent).
pub async fn remove(dir: &Path, key: &str) -> Result<(), StorageError> {
    let path = path_for(dir, key)?;
    match tokio::fs::remove_file(&path).await {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(StorageError::Io(e.kind().to_string())),
    }
}

/// Where a row's bytes live, as stored in its `storage_backend` /
/// `storage_key` columns. Rows written before these columns existed have
/// `storage_backend = 'database'`.
pub async fn load(backend_name: &str, key: Option<&str>, inline: Option<Vec<u8>>) -> Result<Vec<u8>, StorageError> {
    match backend_name {
        "filesystem" => {
            let Backend::Filesystem(dir) = backend()? else {
                return Err(StorageError::Config(
                    "this file is on the filesystem volume but FILE_STORAGE is not filesystem".into(),
                ));
            };
            read(&dir, key.ok_or(StorageError::NotFound)?).await
        }
        "object" => {
            let Backend::Object(cfg) = backend()? else {
                return Err(StorageError::Config("this file is in object storage but FILE_STORAGE is not object".into()));
            };
            object::get(&cfg, key.ok_or(StorageError::NotFound)?).await
        }
        _ => inline.ok_or(StorageError::NotFound),
    }
}

/// Where new bytes went: the row stores `backend` and `key` (and `inline`
/// in its BYTEA column for the database backend).
#[derive(Debug)]
pub struct Stored {
    pub backend: &'static str,
    pub key: Option<String>,
    pub inline: Option<Vec<u8>>,
}

/// Store new bytes for `user` with the configured backend under a fresh,
/// generated key (`users/<user>/<area>/<uuid>.<ext>`). Nothing is ever
/// overwritten: every call creates a new object.
pub async fn put(user: Uuid, area: &'static str, file_name: &str, bytes: Vec<u8>) -> Result<Stored, StorageError> {
    match backend()? {
        Backend::Database => Ok(Stored { backend: "database", key: None, inline: Some(bytes) }),
        Backend::Filesystem(dir) => {
            let key = new_key(user, area, file_name);
            write(&dir, &key, &bytes).await?;
            Ok(Stored { backend: "filesystem", key: Some(key), inline: None })
        }
        Backend::Object(cfg) => {
            let key = new_key(user, area, file_name);
            object::put(&cfg, &key, &bytes).await?;
            Ok(Stored { backend: "object", key: Some(key), inline: None })
        }
    }
}

/// Delete the bytes of a row (after the row was deleted or cleared).
/// Database-stored bytes go with the row, so there is nothing to do.
pub async fn discard(backend_name: &str, key: Option<&str>) {
    if backend_name == "object" {
        match (backend(), key) {
            (Ok(Backend::Object(cfg)), Some(key)) => {
                if let Err(error) = object::delete(&cfg, key).await {
                    tracing::warn!(%error, "A stored object could not be removed; it is orphaned and can be deleted manually");
                }
            }
            _ => tracing::warn!("A stored object could not be removed: object storage is not configured; remove it manually"),
        }
        return;
    }
    if backend_name != "filesystem" {
        return;
    }
    let (Ok(Backend::Filesystem(dir)), Some(key)) = (backend(), key) else {
        tracing::warn!("A stored file could not be removed: storage is not configured; remove it manually");
        return;
    };
    if let Err(error) = remove(&dir, key).await {
        tracing::warn!(%error, "A stored file could not be removed; it is orphaned and can be deleted manually");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_generated_and_validated() {
        let user = Uuid::new_v4();
        let key = new_key(user, "resume-imports", "../../etc/My CV.PDF");
        assert!(key.starts_with(&format!("users/{user}/resume-imports/")));
        assert!(key.ends_with(".pdf"));
        assert!(valid_key(&key));
        assert!(!valid_key("../x"));
        assert!(!valid_key("/etc/passwd"));
        assert!(!valid_key("users//x"));
        assert!(!valid_key("users/a b"));
        assert!(!valid_key("users\\x"));
        assert_eq!(safe_extension("cv.exe"), "bin");
    }

    #[tokio::test]
    async fn filesystem_round_trip() {
        let dir = std::env::temp_dir().join(format!("jsos-storage-{}", Uuid::new_v4()));
        let key = new_key(Uuid::new_v4(), "resume-imports", "cv.docx");
        write(&dir, &key, b"hello").await.unwrap();
        assert_eq!(read(&dir, &key).await.unwrap(), b"hello");
        remove(&dir, &key).await.unwrap();
        remove(&dir, &key).await.unwrap(); // idempotent
        assert!(matches!(read(&dir, &key).await, Err(StorageError::NotFound)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hashes() {
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
