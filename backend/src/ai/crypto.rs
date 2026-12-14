//! Encryption at rest for online AI provider API keys.
//!
//! AES-256-GCM with a 32-byte key from `AI_CREDENTIALS_KEY` (64 hex
//! characters, backend environment only; generate with
//! `openssl rand -hex 32`). The provider id is bound as associated data, so
//! a ciphertext copied to another provider's row does not decrypt. Without
//! the key, keys cannot be saved from the UI (environment keys such as
//! `GEMINI_API_KEY` still work). Plaintext keys are never logged or returned.

use aes_gcm::{
    Aes256Gcm, Key, Nonce,
    aead::{Aead, KeyInit, Payload},
};

fn master_key() -> Result<[u8; 32], String> {
    let hex = std::env::var("AI_CREDENTIALS_KEY")
        .map_err(|_| "AI_CREDENTIALS_KEY is not set on the backend; provider keys cannot be stored".to_string())?;
    let hex = hex.trim();
    if hex.len() != 64 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("AI_CREDENTIALS_KEY must be 64 hex characters (openssl rand -hex 32)".into());
    }
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).map_err(|_| "Invalid AI_CREDENTIALS_KEY".to_string())?;
    }
    Ok(out)
}

/// True when keys can be stored from the UI.
pub fn available() -> bool {
    master_key().is_ok()
}

/// Encrypt `secret` for `provider`; returns (ciphertext, nonce).
pub fn encrypt(provider: &str, secret: &str) -> Result<(Vec<u8>, Vec<u8>), String> {
    encrypt_with(&master_key()?, provider, secret)
}

/// Decrypt a stored key for `provider`.
pub fn decrypt(provider: &str, ciphertext: &[u8], nonce: &[u8]) -> Result<String, String> {
    decrypt_with(&master_key()?, provider, ciphertext, nonce)
}

fn encrypt_with(key: &[u8; 32], provider: &str, secret: &str) -> Result<(Vec<u8>, Vec<u8>), String> {
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key));
    // 96-bit random nonce (UUIDv4 bytes come from the OS CSPRNG).
    let nonce_bytes: Vec<u8> = uuid::Uuid::new_v4().as_bytes()[..12].to_vec();
    let ciphertext = cipher
        .encrypt(Nonce::from_slice(&nonce_bytes), Payload { msg: secret.as_bytes(), aad: provider.as_bytes() })
        .map_err(|_| "Encryption failed".to_string())?;
    Ok((ciphertext, nonce_bytes))
}

fn decrypt_with(key: &[u8; 32], provider: &str, ciphertext: &[u8], nonce: &[u8]) -> Result<String, String> {
    if nonce.len() != 12 {
        return Err("Stored key is corrupt".into());
    }
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key));
    let plain = cipher
        .decrypt(Nonce::from_slice(nonce), Payload { msg: ciphertext, aad: provider.as_bytes() })
        .map_err(|_| "Stored key cannot be decrypted (AI_CREDENTIALS_KEY changed?) — enter the key again".to_string())?;
    String::from_utf8(plain).map_err(|_| "Stored key is corrupt".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_binding_to_the_provider() {
        let key = [7u8; 32];
        let (ct, nonce) = encrypt_with(&key, "gemini", "secret-api-key").unwrap();
        assert!(!ct.windows(6).any(|w| w == b"secret"), "ciphertext must not contain the key");
        assert_eq!(decrypt_with(&key, "gemini", &ct, &nonce).unwrap(), "secret-api-key");
        assert!(decrypt_with(&key, "openai", &ct, &nonce).is_err(), "bound to its provider");
        assert!(decrypt_with(&[8u8; 32], "gemini", &ct, &nonce).is_err(), "wrong master key");
        let (_, nonce2) = encrypt_with(&key, "gemini", "secret-api-key").unwrap();
        assert_ne!(nonce, nonce2, "fresh nonce per encryption");
    }
}
