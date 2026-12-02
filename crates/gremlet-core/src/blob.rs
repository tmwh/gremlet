//! Content addresses used by the platform and worker.

use std::fmt;
use std::str::FromStr;

use sha2::{Digest, Sha256};

/// Each worker HTTP request carries one chunk, not a whole bundle.
pub const MAX_WORKER_BLOB_BYTES: usize = 8 * 1024 * 1024;

/// The most bytes of Drive files one run's workspace is prepared with (section 8.8): the
/// platform puts no more into an assignment, and the worker copies no more.
pub const DRIVE_SYNC_MAX_BYTES: u64 = 100 * 1024 * 1024;

/// The most Drive files one run's workspace is prepared with (section 8.8), counted like
/// [`DRIVE_SYNC_MAX_BYTES`].
pub const DRIVE_SYNC_MAX_FILES: usize = 10_000;

/// SHA-256 of the plaintext, encoded as 64 lowercase hexadecimal digits on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlobHash([u8; 32]);

impl BlobHash {
    /// Compute a content address.
    pub fn digest(bytes: &[u8]) -> Self {
        Self(Sha256::digest(bytes).into())
    }

    /// The database representation of the hash.
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// A hash from its 32 raw bytes, as stored and as protobuf messages carry it.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        bytes.try_into().ok().map(Self)
    }
}

impl fmt::Display for BlobHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

/// A noncanonical or malformed content address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("expected a SHA-256 hash of 64 lowercase hexadecimal digits")]
pub struct ParseBlobHashError;

impl FromStr for BlobHash {
    type Err = ParseBlobHashError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        fn nibble(byte: u8) -> Result<u8, ParseBlobHashError> {
            match byte {
                b'0'..=b'9' => Ok(byte - b'0'),
                b'a'..=b'f' => Ok(byte - b'a' + 10),
                _ => Err(ParseBlobHashError),
            }
        }

        if text.len() != 64 {
            return Err(ParseBlobHashError);
        }
        let mut hash = [0; 32];
        let (pairs, _) = text.as_bytes().as_chunks::<2>();
        for (byte, pair) in hash.iter_mut().zip(pairs) {
            *byte = (nibble(pair[0])? << 4) | nibble(pair[1])?;
        }
        Ok(Self(hash))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_addresses_have_one_wire_spelling() {
        let text = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let hash = BlobHash::digest(b"abc");
        assert_eq!(hash.to_string(), text);
        assert_eq!(text.parse(), Ok(hash));
        for invalid in [
            &text[..63],
            &text.to_uppercase(),
            "../storage",
            &"é".repeat(32),
        ] {
            assert_eq!(invalid.parse::<BlobHash>(), Err(ParseBlobHashError));
        }
    }
}
