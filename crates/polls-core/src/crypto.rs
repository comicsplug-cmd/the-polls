//! Cryptographic helpers. All comparisons of secrets use constant-time equality.

use argon2::password_hash::SaltString;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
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
    fn constant_time_equality() {
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"ab"));
    }
}
