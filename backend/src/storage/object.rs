//! Private object storage through the S3-compatible API (OCI Object
//! Storage "Amazon S3 Compatibility API", MinIO, …), signed with AWS
//! Signature Version 4. No new dependency: SHA-256 comes from `sha2`
//! and HMAC is implemented here (RFC 2104).
//!
//! Configuration (backend environment, restart to change; never sent to the
//! browser):
//! - `OBJECT_STORAGE_ENDPOINT`  https origin, e.g.
//!   `https://<namespace>.compat.objectstorage.<region>.oraclecloud.com`
//! - `OBJECT_STORAGE_BUCKET`    private bucket (no public access, no PAR)
//! - `OBJECT_STORAGE_REGION`    e.g. `ap-mumbai-1`
//! - `OBJECT_STORAGE_ACCESS_KEY_ID` / `OBJECT_STORAGE_SECRET_ACCESS_KEY`
//!   (an OCI "Customer Secret Key" of a user allowed only on that bucket)
//!
//! Path-style URLs (`/<bucket>/<key>`). Objects are only ever read by the
//! backend after its own ownership check; the browser never gets a bucket
//! URL or credential.

use sha2::{Digest, Sha256};
use std::{sync::OnceLock, time::Duration};

use super::StorageError;

#[derive(Clone)]
pub struct ObjectConfig {
    endpoint: String,
    host: String,
    bucket: String,
    region: String,
    access_key: String,
    secret_key: String,
}

impl std::fmt::Debug for ObjectConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never print credentials.
        f.debug_struct("ObjectConfig").field("host", &self.host).field("bucket", &self.bucket).field("region", &self.region).finish()
    }
}

impl PartialEq for ObjectConfig {
    fn eq(&self, other: &Self) -> bool {
        self.endpoint == other.endpoint && self.bucket == other.bucket && self.region == other.region
    }
}

fn setting(key: &str) -> Option<String> {
    crate::config::settings::get(key).map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

impl ObjectConfig {
    pub fn from_settings() -> Result<Self, StorageError> {
        let need = |k: &str| setting(k).ok_or_else(|| StorageError::Config(format!("FILE_STORAGE=object needs {k}")));
        Self::new(
            &need("OBJECT_STORAGE_ENDPOINT")?,
            &need("OBJECT_STORAGE_BUCKET")?,
            &need("OBJECT_STORAGE_REGION")?,
            &need("OBJECT_STORAGE_ACCESS_KEY_ID")?,
            &need("OBJECT_STORAGE_SECRET_ACCESS_KEY")?,
        )
    }

    pub fn new(endpoint: &str, bucket: &str, region: &str, access_key: &str, secret_key: &str) -> Result<Self, StorageError> {
        let endpoint = endpoint.trim_end_matches('/').to_string();
        let host = endpoint
            .strip_prefix("https://")
            .filter(|h| !h.is_empty() && !h.contains('/') && !h.contains('@'))
            .ok_or_else(|| StorageError::Config("OBJECT_STORAGE_ENDPOINT must be an https origin without a path".into()))?
            .to_string();
        let ok_name = |s: &str| !s.is_empty() && s.len() <= 63 && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
        if !ok_name(bucket) || !ok_name(region) {
            return Err(StorageError::Config("OBJECT_STORAGE_BUCKET / OBJECT_STORAGE_REGION contain invalid characters".into()));
        }
        Ok(Self {
            endpoint,
            host,
            bucket: bucket.into(),
            region: region.into(),
            access_key: access_key.into(),
            secret_key: secret_key.into(),
        })
    }

    pub fn bucket(&self) -> &str {
        &self.bucket
    }
}

// ---------------------------------------------------------------------------
// Signature V4 (pure, unit-tested)
// ---------------------------------------------------------------------------

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// HMAC-SHA256 (RFC 2104).
pub fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut k = [0u8; BLOCK];
    if key.len() > BLOCK {
        k[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    inner.update(k.iter().map(|b| b ^ 0x36).collect::<Vec<u8>>());
    inner.update(data);
    let inner = inner.finalize();
    let mut outer = Sha256::new();
    outer.update(k.iter().map(|b| b ^ 0x5c).collect::<Vec<u8>>());
    outer.update(inner);
    outer.finalize().into()
}

/// `Authorization` header value for a request whose headers to sign are
/// `headers` (lowercase names; `host`, `x-amz-content-sha256` and
/// `x-amz-date` must be among them). `canonical_uri` is already encoded.
#[allow(clippy::too_many_arguments)]
pub fn authorization(
    method: &str,
    canonical_uri: &str,
    headers: &[(&str, &str)],
    payload_sha256: &str,
    amz_date: &str,
    region: &str,
    access_key: &str,
    secret_key: &str,
) -> String {
    let mut sorted: Vec<(String, String)> = headers.iter().map(|(k, v)| (k.to_ascii_lowercase(), v.trim().to_string())).collect();
    sorted.sort();
    let canonical_headers: String = sorted.iter().map(|(k, v)| format!("{k}:{v}\n")).collect();
    let signed_headers = sorted.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>().join(";");
    let canonical_request = format!("{method}\n{canonical_uri}\n\n{canonical_headers}\n{signed_headers}\n{payload_sha256}");
    let date = &amz_date[..8];
    let scope = format!("{date}/{region}/s3/aws4_request");
    let string_to_sign = format!("AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}", hex(&Sha256::digest(canonical_request.as_bytes())));
    let k_date = hmac_sha256(format!("AWS4{secret_key}").as_bytes(), date.as_bytes());
    let k_region = hmac_sha256(&k_date, region.as_bytes());
    let k_service = hmac_sha256(&k_region, b"s3");
    let k_signing = hmac_sha256(&k_service, b"aws4_request");
    let signature = hex(&hmac_sha256(&k_signing, string_to_sign.as_bytes()));
    format!("AWS4-HMAC-SHA256 Credential={access_key}/{scope}, SignedHeaders={signed_headers}, Signature={signature}")
}

// ---------------------------------------------------------------------------
// Requests
// ---------------------------------------------------------------------------

fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .connect_timeout(Duration::from_secs(8))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("Failed to build object storage client")
    })
}

async fn send(cfg: &ObjectConfig, method: reqwest::Method, key: &str, body: Option<&[u8]>) -> Result<reqwest::Response, StorageError> {
    if !super::valid_key(key) {
        return Err(StorageError::Io("invalid storage key".into()));
    }
    // Keys are limited to [A-Za-z0-9-_./]: no percent-encoding needed.
    let canonical_uri = format!("/{}/{key}", cfg.bucket);
    let payload = hex(&Sha256::digest(body.unwrap_or_default()));
    let amz_date = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let auth = authorization(
        method.as_str(),
        &canonical_uri,
        &[("host", &cfg.host), ("x-amz-content-sha256", &payload), ("x-amz-date", &amz_date)],
        &payload,
        &amz_date,
        &cfg.region,
        &cfg.access_key,
        &cfg.secret_key,
    );
    let mut request = client()
        .request(method, format!("{}{canonical_uri}", cfg.endpoint))
        .header("x-amz-content-sha256", &payload)
        .header("x-amz-date", &amz_date)
        .header("authorization", auth);
    if let Some(b) = body {
        request = request.header("content-type", "application/octet-stream").body(b.to_vec());
    }
    // The error text never includes the request (no credentials in logs).
    request.send().await.map_err(|e| StorageError::Io(format!("object storage unreachable ({})", if e.is_timeout() { "timeout" } else { "connection" })))
}

fn status_error(status: reqwest::StatusCode) -> StorageError {
    match status.as_u16() {
        404 => StorageError::NotFound,
        401 | 403 => StorageError::Config("object storage rejected the credentials or bucket policy".into()),
        s => StorageError::Io(format!("object storage answered HTTP {s}")),
    }
}

/// Transient failures (network, timeouts, HTTP 429 / 5xx) are retried with
/// a short backoff; every operation here is idempotent (same key).
const ATTEMPTS: u32 = 3;

fn transient(status: reqwest::StatusCode) -> bool {
    status.as_u16() == 429 || status.is_server_error()
}

async fn send_retrying(cfg: &ObjectConfig, method: reqwest::Method, key: &str, body: Option<&[u8]>) -> Result<reqwest::Response, StorageError> {
    let mut last = StorageError::Io("object storage not attempted".into());
    for attempt in 0..ATTEMPTS {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(400 * 2u64.pow(attempt))).await;
        }
        match send(cfg, method.clone(), key, body).await {
            Ok(r) if transient(r.status()) => last = status_error(r.status()),
            Ok(r) => return Ok(r),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Upload, then read the object back and compare SHA-256: an artifact row
/// is only written after this succeeds, so a file is never shown as
/// available before storage holds the exact bytes.
pub async fn put(cfg: &ObjectConfig, key: &str, bytes: &[u8]) -> Result<(), StorageError> {
    let response = send_retrying(cfg, reqwest::Method::PUT, key, Some(bytes)).await?;
    if !response.status().is_success() {
        return Err(status_error(response.status()));
    }
    let back = get(cfg, key).await?;
    if Sha256::digest(&back) != Sha256::digest(bytes) {
        let _ = delete(cfg, key).await;
        return Err(StorageError::Io("object storage returned different bytes after upload".into()));
    }
    Ok(())
}

pub async fn get(cfg: &ObjectConfig, key: &str) -> Result<Vec<u8>, StorageError> {
    let response = send_retrying(cfg, reqwest::Method::GET, key, None).await?;
    if !response.status().is_success() {
        return Err(status_error(response.status()));
    }
    response.bytes().await.map(|b| b.to_vec()).map_err(|_| StorageError::Io("object storage read interrupted".into()))
}

/// Idempotent: a missing object is not an error.
pub async fn delete(cfg: &ObjectConfig, key: &str) -> Result<(), StorageError> {
    let response = send_retrying(cfg, reqwest::Method::DELETE, key, None).await?;
    match response.status().as_u16() {
        200..=299 | 404 => Ok(()),
        _ => Err(status_error(response.status())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hmac_matches_rfc_4231_case_2() {
        assert_eq!(
            hex(&hmac_sha256(b"Jefe", b"what do ya want for nothing?")),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    /// AWS documentation example "GET Object" (Signature V4, header auth).
    #[test]
    fn signature_matches_aws_example() {
        let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        let auth = authorization(
            "GET",
            "/test.txt",
            &[("host", "examplebucket.s3.amazonaws.com"), ("range", "bytes=0-9"), ("x-amz-content-sha256", empty), ("x-amz-date", "20130524T000000Z")],
            empty,
            "20130524T000000Z",
            "us-east-1",
            "AKIAIOSFODNN7EXAMPLE",
            "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
        );
        assert!(auth.ends_with("Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"), "{auth}");
        assert!(auth.contains("SignedHeaders=host;range;x-amz-content-sha256;x-amz-date"));
    }

    #[test]
    fn configuration_is_validated_and_never_printed() {
        assert!(ObjectConfig::new("http://x.example", "b", "r", "a", "s").is_err(), "https only");
        assert!(ObjectConfig::new("https://x.example/path", "b", "r", "a", "s").is_err());
        assert!(ObjectConfig::new("https://x.example", "../b", "r", "a", "s").is_err());
        let cfg = ObjectConfig::new("https://ns.compat.objectstorage.ap-mumbai-1.oraclecloud.com/", "resumes", "ap-mumbai-1", "AKID", "TOPSECRET").unwrap();
        assert!(!format!("{cfg:?}").contains("TOPSECRET"));
        assert_eq!(cfg.bucket(), "resumes");
    }
}
