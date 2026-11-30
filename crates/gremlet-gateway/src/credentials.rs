//! Codes, secrets, tokens, and signatures (section 4.2).

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD_NO_PAD, URL_SAFE_NO_PAD};
use ed25519_dalek::{Signature, VerifyingKey};
use sha2::{Digest, Sha256};

/// The alphabet of pairing codes: digits and capitals without 0, 1, I, and O,
/// which are easy to misread. 32 symbols, so every random byte maps evenly.
const CODE_ALPHABET: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";

/// The length of a pairing code without its separator.
pub const CODE_LEN: usize = 8;

/// Cryptographically random bytes.
pub fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    if let Err(error) = getrandom::fill(&mut bytes) {
        panic!("the operating system's random number generator failed: {error}");
    }
    bytes
}

/// A new pairing code, eight characters without a separator.
pub fn new_code() -> String {
    random::<CODE_LEN>()
        .iter()
        .map(|byte| char::from(CODE_ALPHABET[usize::from(byte % 32)]))
        .collect()
}

/// A code as a person typed it: separators and spaces removed, upper case.
pub fn normalize_code(input: &str) -> String {
    input
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

/// A code as it is shown: "XXXX-XXXX".
pub fn display_code(code: &str) -> String {
    let (left, right) = code.split_at(code.len() / 2);
    format!("{left}-{right}")
}

/// A new opaque secret: a prefix that names its kind, then 32 random bytes.
pub fn new_secret(prefix: &str) -> String {
    format!("{prefix}{}", URL_SAFE_NO_PAD.encode(random::<32>()))
}

/// SHA-256, the form in which secrets are stored.
pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// The fingerprint a member compares when confirming a pairing, in the format
/// OpenSSH uses for keys.
pub fn fingerprint(public_key: &[u8; 32]) -> String {
    format!("SHA256:{}", STANDARD_NO_PAD.encode(sha256(public_key)))
}

/// Whether `public_key` is a valid Ed25519 point.
pub fn is_valid_public_key(public_key: &[u8; 32]) -> bool {
    VerifyingKey::from_bytes(public_key).is_ok()
}

/// Whether `signature` is a strict Ed25519 signature of `message` by `public_key`.
pub fn verify(public_key: &[u8; 32], message: &[u8], signature: &[u8]) -> bool {
    let Ok(key) = VerifyingKey::from_bytes(public_key) else {
        return false;
    };
    let Ok(signature) = Signature::from_slice(signature) else {
        return false;
    };
    key.verify_strict(message, &signature).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_eight_unambiguous_characters() {
        for _ in 0..100 {
            let code = new_code();
            assert_eq!(code.len(), CODE_LEN);
            assert!(code.bytes().all(|c| CODE_ALPHABET.contains(&c)));
        }
    }

    #[test]
    fn a_typed_code_matches_the_issued_one() {
        assert_eq!(display_code("K7Q4MXAB"), "K7Q4-MXAB");
        assert_eq!(normalize_code(" k7q4-mxab\n"), "K7Q4MXAB");
    }
}
