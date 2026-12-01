//! Envelope encryption (architecture section 10.5, ADR-0020).
//!
//! The operator's master key wraps one data key per organization and key version. A
//! data key encrypts secret values and derives one key per stored object. Every
//! ciphertext is XChaCha20-Poly1305 with associated data that names the organization,
//! the item, and the key version, so a ciphertext moved to another row, object, or
//! tenant fails to decrypt. Key material is zeroized when dropped and never printed.

use std::collections::BTreeMap;
use std::fmt;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use gremlet_core::blob::BlobHash;
use gremlet_core::id::OrganizationId;
use hkdf::Hkdf;
use sha2::Sha256;
use zeroize::Zeroizing;

/// Bytes in the master key and in every data key.
pub const KEY_BYTES: usize = 32;
/// Bytes in an XChaCha20-Poly1305 nonce.
pub const NONCE_BYTES: usize = 24;
/// Bytes in a Poly1305 tag.
pub const TAG_BYTES: usize = 16;
/// The first data key version of an organization. Version 0 means plaintext.
pub const FIRST_KEY_VERSION: i32 = 1;

const WRAP_INFO: &[u8] = b"gremlet master key wrapping v1";
const ID_INFO: &[u8] = b"gremlet master key id v1";
const VALUE_INFO: &[u8] = b"gremlet secret value key v1";
const OBJECT_INFO: &[u8] = b"gremlet object key v1";
const INSTANCE_INFO: &[u8] = b"gremlet instance secret key v1";
const WRAP_AAD: &[u8] = b"gremlet organization key v1";
const VALUE_AAD: &[u8] = b"gremlet secret value v1";
const OBJECT_AAD: &[u8] = b"gremlet object v1";
const INSTANCE_AAD: &[u8] = b"gremlet instance secret v1";
/// The first bytes of every sealed object.
const OBJECT_MAGIC: &[u8; 4] = b"GRE1";
const OBJECT_HEADER_BYTES: usize = OBJECT_MAGIC.len() + 4 + NONCE_BYTES;

/// Why a key could not be used. No variant carries key material or plaintext.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EnvelopeError {
    #[error(
        "the master key must be {KEY_BYTES} random bytes in base64, for example the output of \
         openssl rand -base64 32"
    )]
    MalformedMasterKey,
    #[error(
        "a ciphertext did not authenticate under its key: it was changed, moved, or sealed with another key"
    )]
    Authentication,
    #[error("no data key of version {0} is available for this organization")]
    UnknownKeyVersion(i32),
    #[error("the stored object is not in the sealed object format")]
    MalformedObject,
    #[error("the system random number generator failed")]
    Random,
}

fn random<const N: usize>() -> Result<[u8; N], EnvelopeError> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).map_err(|_| EnvelopeError::Random)?;
    Ok(bytes)
}

fn derive(ikm: &[u8], info: &[&[u8]]) -> Zeroizing<[u8; KEY_BYTES]> {
    let mut okm = Zeroizing::new([0u8; KEY_BYTES]);
    Hkdf::<Sha256>::new(None, ikm)
        .expand_multi_info(info, okm.as_mut())
        .unwrap_or_else(|_| unreachable!("32 bytes is a valid HKDF-SHA256 output length"));
    okm
}

fn cipher(key: &[u8; KEY_BYTES]) -> XChaCha20Poly1305 {
    XChaCha20Poly1305::new_from_slice(key)
        .unwrap_or_else(|_| unreachable!("XChaCha20-Poly1305 takes a 32-byte key"))
}

fn seal(
    key: &[u8; KEY_BYTES],
    nonce: &[u8; NONCE_BYTES],
    aad: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>, EnvelopeError> {
    cipher(key)
        .encrypt(
            &XNonce::from(*nonce),
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| EnvelopeError::Authentication)
}

fn open(
    key: &[u8; KEY_BYTES],
    nonce: &[u8; NONCE_BYTES],
    aad: &[u8],
    ciphertext: &[u8],
) -> Result<Zeroizing<Vec<u8>>, EnvelopeError> {
    cipher(key)
        .decrypt(
            &XNonce::from(*nonce),
            Payload {
                msg: ciphertext,
                aad,
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| EnvelopeError::Authentication)
}

/// A length-prefixed concatenation, so that no two different field lists give the
/// same associated data.
fn associated_data(fields: &[&[u8]]) -> Vec<u8> {
    let mut aad = Vec::new();
    for field in fields {
        let length = u32::try_from(field.len())
            .unwrap_or_else(|_| unreachable!("associated data fields are short"));
        aad.extend_from_slice(&length.to_be_bytes());
        aad.extend_from_slice(field);
    }
    aad
}

/// Identifies a master key without revealing it: HKDF-SHA256 of the key with its own
/// label. Stored beside what the key wraps, so a different key is recognized at once.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct MasterKeyId(pub [u8; KEY_BYTES]);

impl fmt::Debug for MasterKeyId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "MasterKeyId(")?;
        for byte in &self.0[..4] {
            write!(f, "{byte:02x}")?;
        }
        write!(f, "...)")
    }
}

/// The operator's 256-bit master key. Only keys derived from it are kept in memory.
pub struct MasterKey {
    wrapping: Zeroizing<[u8; KEY_BYTES]>,
    instance: Zeroizing<[u8; KEY_BYTES]>,
    id: MasterKeyId,
}

impl fmt::Debug for MasterKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MasterKey")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl MasterKey {
    pub fn from_bytes(bytes: &[u8; KEY_BYTES]) -> Self {
        Self {
            wrapping: derive(bytes, &[WRAP_INFO]),
            instance: derive(bytes, &[INSTANCE_INFO]),
            id: MasterKeyId(*derive(bytes, &[ID_INFO])),
        }
    }

    /// Parses 32 bytes in standard base64, padded or not, ignoring surrounding
    /// whitespace. The error never repeats any part of the text.
    pub fn parse(text: &str) -> Result<Self, EnvelopeError> {
        let text = text.trim();
        let decoded = Zeroizing::new(
            STANDARD
                .decode(text)
                .or_else(|_| STANDARD_NO_PAD.decode(text))
                .map_err(|_| EnvelopeError::MalformedMasterKey)?,
        );
        let bytes: Zeroizing<[u8; KEY_BYTES]> = Zeroizing::new(
            decoded
                .as_slice()
                .try_into()
                .map_err(|_| EnvelopeError::MalformedMasterKey)?,
        );
        Ok(Self::from_bytes(&bytes))
    }

    pub fn id(&self) -> MasterKeyId {
        self.id
    }

    /// A new random data key for an organization, and its wrapped form for storage.
    pub fn generate(
        &self,
        org: OrganizationId,
        version: i32,
    ) -> Result<(OrganizationKey, WrappedKey), EnvelopeError> {
        let key = OrganizationKey {
            version,
            key: Zeroizing::new(random::<KEY_BYTES>()?),
        };
        let nonce = random::<NONCE_BYTES>()?;
        let ciphertext = seal(
            &self.wrapping,
            &nonce,
            &self.wrap_aad(org, version),
            key.key.as_ref(),
        )?;
        Ok((
            key,
            WrappedKey {
                nonce,
                ciphertext,
                master_key_id: self.id,
            },
        ))
    }

    /// Unwraps a stored data key. Fails when the key was wrapped for another
    /// organization or version, or under another master key.
    pub fn unwrap(
        &self,
        org: OrganizationId,
        version: i32,
        wrapped: &WrappedKey,
    ) -> Result<OrganizationKey, EnvelopeError> {
        if wrapped.master_key_id != self.id {
            return Err(EnvelopeError::Authentication);
        }
        let plaintext = open(
            &self.wrapping,
            &wrapped.nonce,
            &self.wrap_aad(org, version),
            &wrapped.ciphertext,
        )?;
        let key: [u8; KEY_BYTES] = plaintext
            .as_slice()
            .try_into()
            .map_err(|_| EnvelopeError::Authentication)?;
        Ok(OrganizationKey {
            version,
            key: Zeroizing::new(key),
        })
    }

    /// Seals one of the instance's own secrets, such as the GitHub App's private key, under
    /// a key derived from the master key. The name is bound as associated data, so a
    /// ciphertext stored under another name fails to open.
    pub fn seal_instance_secret(
        &self,
        name: &str,
        plaintext: &[u8],
    ) -> Result<SealedInstanceSecret, EnvelopeError> {
        let nonce = random::<NONCE_BYTES>()?;
        let ciphertext = seal(&self.instance, &nonce, &self.instance_aad(name), plaintext)?;
        Ok(SealedInstanceSecret {
            nonce,
            ciphertext,
            master_key_id: self.id,
        })
    }

    /// Opens an instance secret sealed under this master key for the same name.
    pub fn open_instance_secret(
        &self,
        name: &str,
        sealed: &SealedInstanceSecret,
    ) -> Result<Zeroizing<Vec<u8>>, EnvelopeError> {
        if sealed.master_key_id != self.id {
            return Err(EnvelopeError::Authentication);
        }
        open(
            &self.instance,
            &sealed.nonce,
            &self.instance_aad(name),
            &sealed.ciphertext,
        )
    }

    fn instance_aad(&self, name: &str) -> Vec<u8> {
        associated_data(&[INSTANCE_AAD, name.as_bytes(), &self.id.0])
    }

    fn wrap_aad(&self, org: OrganizationId, version: i32) -> Vec<u8> {
        associated_data(&[
            WRAP_AAD,
            org.uuid().as_bytes(),
            &version.to_be_bytes(),
            &self.id.0,
        ])
    }
}

/// A data key as stored: sealed under the master key it names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WrappedKey {
    pub nonce: [u8; NONCE_BYTES],
    pub ciphertext: Vec<u8>,
    pub master_key_id: MasterKeyId,
}

/// One version of an organization's data key, unwrapped.
pub struct OrganizationKey {
    version: i32,
    key: Zeroizing<[u8; KEY_BYTES]>,
}

impl fmt::Debug for OrganizationKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OrganizationKey")
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

impl OrganizationKey {
    pub fn version(&self) -> i32 {
        self.version
    }
}

/// An instance secret as stored: sealed under the master key it names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SealedInstanceSecret {
    pub nonce: [u8; NONCE_BYTES],
    pub ciphertext: Vec<u8>,
    pub master_key_id: MasterKeyId,
}

/// A sealed secret value with the key version that opens it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SealedValue {
    pub key_version: i32,
    pub nonce: [u8; NONCE_BYTES],
    pub ciphertext: Vec<u8>,
}

/// Every data key version of one organization: the newest seals, all of them open.
#[derive(Debug)]
pub struct OrganizationKeys {
    org: OrganizationId,
    versions: BTreeMap<i32, OrganizationKey>,
}

impl OrganizationKeys {
    /// None when there are no keys.
    pub fn new(
        org: OrganizationId,
        keys: impl IntoIterator<Item = OrganizationKey>,
    ) -> Option<Self> {
        let versions: BTreeMap<_, _> = keys.into_iter().map(|key| (key.version, key)).collect();
        (!versions.is_empty()).then_some(Self { org, versions })
    }

    pub fn organization(&self) -> OrganizationId {
        self.org
    }

    /// The version new ciphertexts are sealed under.
    pub fn current_version(&self) -> i32 {
        self.current().version
    }

    fn current(&self) -> &OrganizationKey {
        self.versions
            .last_key_value()
            .map(|(_, key)| key)
            .unwrap_or_else(|| unreachable!("OrganizationKeys is never empty"))
    }

    fn version(&self, version: i32) -> Result<&OrganizationKey, EnvelopeError> {
        self.versions
            .get(&version)
            .ok_or(EnvelopeError::UnknownKeyVersion(version))
    }

    /// Seals a secret value under the current key. The identity names the row the
    /// value belongs to; opening needs the same identity.
    pub fn seal_value(
        &self,
        identity: &[&[u8]],
        plaintext: &[u8],
    ) -> Result<SealedValue, EnvelopeError> {
        let key = self.current();
        let nonce = random::<NONCE_BYTES>()?;
        let ciphertext = seal(
            &derive(key.key.as_ref(), &[VALUE_INFO]),
            &nonce,
            &self.value_aad(key.version, identity),
            plaintext,
        )?;
        Ok(SealedValue {
            key_version: key.version,
            nonce,
            ciphertext,
        })
    }

    pub fn open_value(
        &self,
        identity: &[&[u8]],
        sealed: &SealedValue,
    ) -> Result<Zeroizing<Vec<u8>>, EnvelopeError> {
        let key = self.version(sealed.key_version)?;
        open(
            &derive(key.key.as_ref(), &[VALUE_INFO]),
            &sealed.nonce,
            &self.value_aad(sealed.key_version, identity),
            &sealed.ciphertext,
        )
    }

    fn value_aad(&self, version: i32, identity: &[&[u8]]) -> Vec<u8> {
        let version = version.to_be_bytes();
        let org = self.org.uuid();
        let mut fields: Vec<&[u8]> = vec![VALUE_AAD, org.as_bytes(), &version];
        fields.extend_from_slice(identity);
        associated_data(&fields)
    }

    /// Seals an object's plaintext under the current key, with a key derived from it
    /// and the object's hash. Layout: magic, key version (big-endian), nonce, then the
    /// ciphertext and its tag.
    pub fn seal_object(&self, hash: BlobHash, plaintext: &[u8]) -> Result<Vec<u8>, EnvelopeError> {
        let key = self.current();
        let nonce = random::<NONCE_BYTES>()?;
        let ciphertext = seal(
            &derive(key.key.as_ref(), &[OBJECT_INFO, hash.as_bytes()]),
            &nonce,
            &self.object_aad(key.version, hash),
            plaintext,
        )?;
        let mut sealed = Vec::with_capacity(OBJECT_HEADER_BYTES + ciphertext.len());
        sealed.extend_from_slice(OBJECT_MAGIC);
        sealed.extend_from_slice(&key.version.to_be_bytes());
        sealed.extend_from_slice(&nonce);
        sealed.extend_from_slice(&ciphertext);
        Ok(sealed)
    }

    /// The key version a sealed object names, or None when it is not a sealed object.
    pub fn object_version(sealed: &[u8]) -> Option<i32> {
        if sealed.len() < OBJECT_HEADER_BYTES + TAG_BYTES {
            return None;
        }
        let rest = sealed.strip_prefix(OBJECT_MAGIC.as_slice())?;
        let (version, _) = rest.split_first_chunk::<4>()?;
        let version = i32::from_be_bytes(*version);
        (version >= FIRST_KEY_VERSION).then_some(version)
    }

    pub fn open_object(&self, hash: BlobHash, sealed: &[u8]) -> Result<Vec<u8>, EnvelopeError> {
        let version = Self::object_version(sealed).ok_or(EnvelopeError::MalformedObject)?;
        let key = self.version(version)?;
        let (_, rest) = sealed
            .split_at_checked(OBJECT_MAGIC.len() + 4)
            .ok_or(EnvelopeError::MalformedObject)?;
        let (nonce, ciphertext) = rest
            .split_first_chunk::<NONCE_BYTES>()
            .ok_or(EnvelopeError::MalformedObject)?;
        let plaintext = open(
            &derive(key.key.as_ref(), &[OBJECT_INFO, hash.as_bytes()]),
            nonce,
            &self.object_aad(version, hash),
            ciphertext,
        )?;
        Ok(plaintext.to_vec())
    }

    fn object_aad(&self, version: i32, hash: BlobHash) -> Vec<u8> {
        associated_data(&[
            OBJECT_AAD,
            self.org.uuid().as_bytes(),
            hash.as_bytes(),
            &version.to_be_bytes(),
        ])
    }
}

#[cfg(test)]
mod tests;
