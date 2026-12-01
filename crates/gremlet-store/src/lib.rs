//! Tenant-scoped, content-addressed object storage.

mod s3;

use std::fs::DirBuilder;
#[cfg(unix)]
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;
use std::sync::Arc;

use bytes::Bytes;
use gremlet_core::blob::BlobHash;
use gremlet_core::id::OrganizationId;
use object_store::local::LocalFileSystem;
use object_store::path::Path as ObjectPath;
use object_store::{ObjectStore, ObjectStoreExt, PutMode};

pub use s3::S3Config;

/// Index key version for the plaintext format, before WP-04 adds encryption.
pub const PLAINTEXT_KEY_VERSION: i32 = 0;

#[derive(Debug, thiserror::Error)]
pub enum BlobError {
    #[error("blob bytes do not match the requested SHA-256")]
    HashMismatch,
    #[error("stored blob does not match its content address")]
    IntegrityMismatch,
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

    /// Insert a blob if absent. A duplicate succeeds only if the stored plaintext verifies.
    pub async fn put(
        &self,
        org: OrganizationId,
        expected: BlobHash,
        bytes: Bytes,
    ) -> Result<(), BlobError> {
        if BlobHash::digest(&bytes) != expected {
            return Err(BlobError::HashMismatch);
        }

        let path = Self::path(org, expected);
        match self
            .objects
            .put_opts(&path, bytes.into(), PutMode::Create.into())
            .await
        {
            Ok(_) => Ok(()),
            Err(object_store::Error::AlreadyExists { .. }) => {
                match self.get(org, expected).await? {
                    Some(_) => Ok(()),
                    None => Err(BlobError::Backend {
                        operation: "verify existing object",
                        reason: "object disappeared after conditional creation failed",
                    }),
                }
            }
            Err(error) => Err(BlobError::backend("create object", error)),
        }
    }

    /// Read and verify a blob, returning `None` only when the object is missing.
    pub async fn get(
        &self,
        org: OrganizationId,
        hash: BlobHash,
    ) -> Result<Option<Bytes>, BlobError> {
        let Some(bytes) = self.read_object(&Self::path(org, hash)).await? else {
            return Ok(None);
        };
        if BlobHash::digest(&bytes) != hash {
            return Err(BlobError::IntegrityMismatch);
        }
        Ok(Some(bytes))
    }

    /// Check for an object's presence without downloading or verifying its contents.
    pub async fn exists(&self, org: OrganizationId, hash: BlobHash) -> Result<bool, BlobError> {
        match self.objects.head(&Self::path(org, hash)).await {
            Ok(_) => Ok(true),
            Err(object_store::Error::NotFound { .. }) => Ok(false),
            Err(error) => Err(BlobError::backend("check object", error)),
        }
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
