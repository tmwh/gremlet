//! Tenant-scoped, content-addressed object storage, sealed under the organization's
//! data key (architecture sections 6 and 10.5).

mod envelope;
mod s3;

use std::fs::DirBuilder;
#[cfg(unix)]
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

use bytes::Bytes;
use futures_util::stream::{BoxStream, StreamExt};
use gremlet_core::blob::BlobHash;
use gremlet_core::id::OrganizationId;
use object_store::local::LocalFileSystem;
use object_store::path::Path as ObjectPath;
use object_store::{ObjectStore, ObjectStoreExt, PutMode};

pub use envelope::{
    EnvelopeError, FIRST_KEY_VERSION, KEY_BYTES, MasterKey, MasterKeyId, NONCE_BYTES,
    OrganizationKey, OrganizationKeys, SealedInstanceSecret, SealedValue, WrappedKey,
};
pub use s3::S3Config;

/// The key version of objects stored as plaintext, before envelope encryption. They stay
/// readable; nothing writes this version any more.
pub const PLAINTEXT_KEY_VERSION: i32 = 0;

#[derive(Debug, thiserror::Error)]
pub enum BlobError {
    #[error("blob bytes do not match the requested SHA-256")]
    HashMismatch,
    #[error("stored blob does not match its content address")]
    IntegrityMismatch,
    #[error("the keys given are for another organization")]
    WrongOrganization,
    #[error("a sealed blob needs the organization's keys to read")]
    KeysRequired,
    #[error("blob encryption failed: {0}")]
    Envelope(#[source] EnvelopeError),
    #[error("could not initialize the local blob directory: {0}")]
    LocalRoot(#[source] std::io::Error),
    #[error("invalid S3 blob configuration: {0}")]
    S3Config(&'static str),
    #[error("blob storage {operation} failed: {reason}")]
    Backend {
        operation: &'static str,
        reason: &'static str,
    },
}

impl BlobError {
    fn backend(operation: &'static str, error: object_store::Error) -> Self {
        let reason = match error {
            object_store::Error::PermissionDenied { .. } => "permission denied",
            object_store::Error::Unauthenticated { .. } => "authentication failed",
            object_store::Error::NotSupported { .. }
            | object_store::Error::NotImplemented { .. } => {
                "operation is not supported by the backend"
            }
            _ => "backend I/O error",
        };
        Self::Backend { operation, reason }
    }
}

/// Stores immutable objects under the organization and SHA-256 of their plaintext.
#[derive(Clone)]
pub struct BlobStore {
    objects: Arc<dyn ObjectStore>,
}

impl BlobStore {
    /// Open or create a local storage directory.
    ///
    /// Newly created Unix directories are private (mode 0700). Operators are responsible
    /// for restricting access to any preexisting directory.
    pub fn local(root: impl AsRef<Path>) -> Result<Self, BlobError> {
        let root = root.as_ref();
        let mut builder = DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        builder.mode(0o700);
        builder.create(root).map_err(BlobError::LocalRoot)?;
        let objects = LocalFileSystem::new_with_prefix(root)
            .map_err(|error| BlobError::backend("initialize local storage", error))?
            .with_fsync(true);
        Ok(Self {
            objects: Arc::new(objects),
        })
    }

    /// Validate configuration and build a client for an existing S3-compatible bucket.
    pub fn s3(config: S3Config) -> Result<Self, BlobError> {
        Ok(Self {
            objects: Arc::new(config.build()?),
        })
    }

    /// Insert a blob if absent: verify the plaintext's SHA-256, seal it under the
    /// organization's current key, and create the object. Returns the key version the
    /// stored object is under, which the index records. A duplicate succeeds only if the
    /// stored object opens and verifies; it keeps the version it was written with.
    pub async fn put(
        &self,
        org: OrganizationId,
        expected: BlobHash,
        bytes: Bytes,
        keys: &OrganizationKeys,
    ) -> Result<i32, BlobError> {
        if keys.organization() != org {
            return Err(BlobError::WrongOrganization);
        }
        if BlobHash::digest(&bytes) != expected {
            return Err(BlobError::HashMismatch);
        }
        let sealed = keys
            .seal_object(expected, &bytes)
            .map_err(BlobError::Envelope)?;

        let path = Self::path(org, expected);
        match self
            .objects
            .put_opts(&path, sealed.into(), PutMode::Create.into())
            .await
        {
            Ok(_) => Ok(keys.current_version()),
            Err(object_store::Error::AlreadyExists { .. }) => {
                let Some(stored) = self.read_object(&path).await? else {
                    return Err(BlobError::Backend {
                        operation: "verify existing object",
                        reason: "object disappeared after conditional creation failed",
                    });
                };
                Self::existing_version(expected, &stored, keys)
            }
            Err(error) => Err(BlobError::backend("create object", error)),
        }
    }

    /// The version of an object found at the address: sealed under one of the keys and
    /// opening to the expected plaintext, or plaintext from before encryption.
    fn existing_version(
        expected: BlobHash,
        stored: &[u8],
        keys: &OrganizationKeys,
    ) -> Result<i32, BlobError> {
        if let Some(version) = OrganizationKeys::object_version(stored)
            && keys
                .open_object(expected, stored)
                .is_ok_and(|plaintext| BlobHash::digest(&plaintext) == expected)
        {
            return Ok(version);
        }
        if BlobHash::digest(stored) == expected {
            return Ok(PLAINTEXT_KEY_VERSION);
        }
        Err(BlobError::IntegrityMismatch)
    }

    /// Read, open, and verify a blob stored under `key_version`, the version its index row
    /// records, returning `None` only when the object is missing. Version zero is a
    /// plaintext object and needs no keys.
    pub async fn get(
        &self,
        org: OrganizationId,
        hash: BlobHash,
        key_version: i32,
        keys: Option<&OrganizationKeys>,
    ) -> Result<Option<Bytes>, BlobError> {
        let Some(stored) = self.read_object(&Self::path(org, hash)).await? else {
            return Ok(None);
        };
        let plaintext = if key_version == PLAINTEXT_KEY_VERSION {
            stored
        } else {
            let keys = keys.ok_or(BlobError::KeysRequired)?;
            if keys.organization() != org {
                return Err(BlobError::WrongOrganization);
            }
            if OrganizationKeys::object_version(&stored) != Some(key_version) {
                return Err(BlobError::IntegrityMismatch);
            }
            match keys.open_object(hash, &stored) {
                Ok(plaintext) => Bytes::from(plaintext),
                Err(EnvelopeError::UnknownKeyVersion(version)) => {
                    return Err(BlobError::Envelope(EnvelopeError::UnknownKeyVersion(
                        version,
                    )));
                }
                Err(_) => return Err(BlobError::IntegrityMismatch),
            }
        };
        if BlobHash::digest(&plaintext) != hash {
            return Err(BlobError::IntegrityMismatch);
        }
        Ok(Some(plaintext))
    }

    /// Check for an object's presence without downloading or verifying its contents.
    pub async fn exists(&self, org: OrganizationId, hash: BlobHash) -> Result<bool, BlobError> {
        match self.objects.head(&Self::path(org, hash)).await {
            Ok(_) => Ok(true),
            Err(object_store::Error::NotFound { .. }) => Ok(false),
            Err(error) => Err(BlobError::backend("check object", error)),
        }
    }

    /// Delete an object whose index row retention removed. A missing object is not an error.
    pub async fn delete(&self, org: OrganizationId, hash: BlobHash) -> Result<(), BlobError> {
        match self.objects.delete(&Self::path(org, hash)).await {
            Ok(()) | Err(object_store::Error::NotFound { .. }) => Ok(()),
            Err(error) => Err(BlobError::backend("delete object", error)),
        }
    }

    /// The hashes of `org`'s objects last written before `before`, page by page as the stream is
    /// read, in whatever order the store lists them, which it does not guarantee. A name that is
    /// not a hash is skipped.
    pub fn stored_before(
        &self,
        org: OrganizationId,
        before: SystemTime,
    ) -> BoxStream<'static, Result<BlobHash, BlobError>> {
        self.objects
            .list(Some(&ObjectPath::from(org.to_string())))
            .filter_map(move |meta| {
                std::future::ready(match meta {
                    Ok(meta) => (SystemTime::from(meta.last_modified) < before)
                        .then(|| meta.location.filename()?.parse().ok())
                        .flatten()
                        .map(Ok),
                    Err(error) => Some(Err(BlobError::backend("list objects", error))),
                })
            })
            .boxed()
    }

    async fn read_object(&self, path: &ObjectPath) -> Result<Option<Bytes>, BlobError> {
        match self.objects.get(path).await {
            Ok(object) => object
                .bytes()
                .await
                .map(Some)
                .map_err(|error| BlobError::backend("read object body", error)),
            Err(object_store::Error::NotFound { .. }) => Ok(None),
            Err(error) => Err(BlobError::backend("read object", error)),
        }
    }

    fn path(org: OrganizationId, hash: BlobHash) -> ObjectPath {
        ObjectPath::from(format!("{org}/{hash}"))
    }
}

#[cfg(test)]
mod tests;
