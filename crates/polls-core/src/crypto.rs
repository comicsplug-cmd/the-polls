//! Cryptographic helpers. All comparisons of secrets use constant-time equality.

use argon2::password_hash::SaltString;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use chacha20poly1305::aead::Aead;
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256, Sha512};
use subtle::ConstantTimeEq;

type HmacSha256 = Hmac<Sha256>;
type HmacSha512 = Hmac<Sha512>;

/// Random bytes from the operating system CSPRNG.
pub fn random_bytes<const N: usize>() -> [u8; N] {
    rand::random()
}

/// Random lowercase hex string of `N` bytes (2N characters).
pub fn random_hex<const N: usize>() -> String {
    hex::encode(random_bytes::<N>())
}

pub fn hmac256_hex(key: &str, value: &str) -> String {
    let mut mac =
        HmacSha256::new_from_slice(key.as_bytes()).expect("HMAC accepts keys of any length");
    mac.update(value.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

/// Constant-time equality for byte slices. Length mismatch is not secret here
/// (all compared values are fixed-size hashes or tokens).
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && bool::from(a.ct_eq(b))
}

/// HMAC-SHA512 hex digest, used for Paystack webhook signatures.
pub fn hmac512_hex(key: &str, body: &[u8]) -> String {
    let mut mac =
        HmacSha512::new_from_slice(key.as_bytes()).expect("HMAC accepts keys of any length");
    mac.update(body);
    hex::encode(mac.finalize().into_bytes())
}

/// Verify a Paystack webhook signature: HMAC-SHA512 over the raw request body,
/// hex encoded (case-insensitive), compared in constant time.
pub fn verify_hmac512(key: &str, body: &[u8], signature_hex: &str) -> bool {
    let expected = hmac512_hex(key, body);
    ct_eq(
        expected.as_bytes(),
        signature_hex.trim().to_ascii_lowercase().as_bytes(),
    )
}

/// Argon2id PHC hash for an admin password (16+ characters enforced by callers).
pub fn hash_password(password: &str) -> Result<String, String> {
    let salt = SaltString::encode_b64(&random_bytes::<16>()).map_err(|e| format!("salt: {e}"))?;
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|e| format!("hash: {e}"))
}

/// Verify a password against an Argon2 PHC string. Returns false on any parse error.
pub fn verify_password(password: &str, phc: &str) -> bool {
    match PasswordHash::new(phc) {
        Ok(parsed) => Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok(),
        Err(_) => false,
    }
}

/// Derive the 32-byte key used for secrets stored at rest from the configured
/// key material (the dedicated secrets key, or the admin session key).
fn secret_storage_key(key_material: &str) -> [u8; 32] {
    Sha256::digest(format!("the-polls:admin-secret:v1:{key_material}").as_bytes()).into()
}

/// Encrypt a secret for storage in the database. Output is
/// `v1:<hex(nonce || ciphertext || tag)>`; the random 96-bit nonce makes two
/// encryptions of the same value different.
pub fn encrypt_secret(key_material: &str, plaintext: &str) -> Result<String, String> {
    let cipher = <ChaCha20Poly1305 as chacha20poly1305::KeyInit>::new_from_slice(
        &secret_storage_key(key_material),
    )
    .map_err(|_| "invalid secret storage key".to_owned())?;
    let nonce_bytes = random_bytes::<12>();
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(nonce, plaintext.as_bytes())
        .map_err(|_| "could not encrypt secret".to_owned())?;
    let mut out = Vec::with_capacity(12 + ciphertext.len());
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ciphertext);
    Ok(format!("v1:{}", hex::encode(out)))
}

/// Decrypt a value produced by `encrypt_secret`. Returns `None` for any
/// malformed, tampered or wrong-key value.
pub fn decrypt_secret(key_material: &str, stored: &str) -> Option<String> {
    let raw = hex::decode(stored.strip_prefix("v1:")?).ok()?;
    if raw.len() < 12 + 16 {
        return None;
    }
    let (nonce_bytes, ciphertext) = raw.split_at(12);
    let cipher = <ChaCha20Poly1305 as chacha20poly1305::KeyInit>::new_from_slice(
        &secret_storage_key(key_material),
    )
    .ok()?;
    let plaintext = cipher
        .decrypt(Nonce::from_slice(nonce_bytes), ciphertext)
        .ok()?;
    String::from_utf8(plaintext).ok()
}

/// SHA-256 hex digest, used for webhook event idempotency keys.
pub fn sha256_hex(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hmac_is_stable_and_key_dependent() {
        let a = hmac256_hex("key-one", "message");
        assert_eq!(a, hmac256_hex("key-one", "message"));
        assert_ne!(a, hmac256_hex("key-two", "message"));
        assert_eq!(a.len(), 64);
    }

    #[test]
    fn webhook_signature_verifies_case_insensitively() {
        let body = br#"{"event":"charge.success"}"#;
        let mut mac = HmacSha512::new_from_slice(b"sk_test_secret").unwrap();
        mac.update(body);
        let sig = hex::encode(mac.finalize().into_bytes());
        assert!(verify_hmac512("sk_test_secret", body, &sig));
        assert!(verify_hmac512("sk_test_secret", body, &sig.to_uppercase()));
        assert!(!verify_hmac512("sk_test_secret", body, "00"));
        assert!(!verify_hmac512("wrong", body, &sig));
    }

    #[test]
    fn password_hash_round_trips() {
        let hash = hash_password("a-very-strong-password").unwrap();
        assert!(hash.starts_with("$argon2"));
        assert!(verify_password("a-very-strong-password", &hash));
        assert!(!verify_password("wrong-password", &hash));
        assert!(!verify_password("anything", "not-a-hash"));
    }

    #[test]
    fn stored_secrets_round_trip_and_reject_wrong_keys() {
        let encrypted = encrypt_secret("master-key", "sk_live_example_secret").unwrap();
        assert!(encrypted.starts_with("v1:"));
        assert!(!encrypted.contains("sk_live"));
        assert_eq!(
            decrypt_secret("master-key", &encrypted).as_deref(),
            Some("sk_live_example_secret")
        );
        assert_eq!(decrypt_secret("other-key", &encrypted), None);
        let mut tampered = encrypted.clone();
        tampered.push('0');
        assert_eq!(decrypt_secret("master-key", &tampered), None);
        let again = encrypt_secret("master-key", "sk_live_example_secret").unwrap();
        assert_ne!(encrypted, again, "nonce must make ciphertexts unique");
    }

    #[test]
    fn constant_time_equality() {
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"ab"));
    }
}
