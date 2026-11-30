use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

/// A new session token: the value given to the client once, and the hash stored.
pub struct SessionToken {
    pub token: String,
    pub hash: Vec<u8>,
}

/// 256 random bits, base64url-encoded (section 10.1).
pub fn new_session_token() -> SessionToken {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("the operating system provides randomness");
    let token = URL_SAFE_NO_PAD.encode(bytes);
    SessionToken {
        hash: token_hash(&token),
        token,
    }
}

pub(crate) fn token_hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}
