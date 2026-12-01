use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use gremlet_core::blob::{BlobHash, MAX_WORKER_BLOB_BYTES};
use gremlet_core::id::OrganizationId;
use gremlet_core::worker::WorkerCredential;
use gremlet_db::{BlobRow, Db};
use gremlet_store::{BlobError, BlobStore, PLAINTEXT_KEY_VERSION};

/// A failed blob-store operation. API boundaries return a static public error.
#[derive(Debug, thiserror::Error)]
pub enum BlobServiceError {
    #[error("blob storage failed")]
    Objects(#[source] BlobError),
    #[error("the blob bytes do not match the hash")]
    HashMismatch,
    #[error("blob index failed")]
    Index(#[from] gremlet_db::Error),
    #[error("the blob is too large")]
    Size,
}

impl From<BlobError> for BlobServiceError {
    fn from(error: BlobError) -> Self {
        match error {
            BlobError::HashMismatch => Self::HashMismatch,
            error => Self::Objects(error),
        }
    }
}

/// The manifest/attempt layer decides which worker may download each chunk.
#[async_trait]
pub trait BlobReadAuthorization: Send + Sync {
    async fn may_read(
        &self,
        worker: &WorkerCredential,
        hash: BlobHash,
    ) -> Result<bool, BlobServiceError>;
}

/// Tenant-scoped object bytes and their durable index.
#[derive(Clone)]
pub struct BlobService {
    db: Db,
    objects: BlobStore,
    read_authorization: Option<Arc<dyn BlobReadAuthorization>>,
}

impl BlobService {
    pub(crate) fn new(db: Db, objects: BlobStore) -> Self {
        Self {
            db,
            objects,
            read_authorization: None,
        }
    }

    /// Wire the manifest/attempt read check. Worker downloads are denied until wired.
    pub fn with_read_authorization(
        mut self,
        authorization: Arc<dyn BlobReadAuthorization>,
    ) -> Self {
        self.read_authorization = Some(authorization);
        self
    }

    /// Persist and index an object from an already authorized platform operation.
    pub async fn put(
        &self,
        org: OrganizationId,
        hash: BlobHash,
        bytes: Bytes,
    ) -> Result<(), BlobServiceError> {
        self.store(org, hash, bytes, None).await
    }

    /// Read an indexed object from an already authorized platform operation.
    pub async fn get(
        &self,
        org: OrganizationId,
        hash: BlobHash,
    ) -> Result<Option<Bytes>, BlobServiceError> {
        if self.indexed(org, hash).await?.is_none() {
            return Ok(None);
        }
        Ok(self.objects.get(org, hash).await?)
    }

    /// Persist a chunk authenticated by a worker access token.
    pub async fn upload(
        &self,
        worker: &WorkerCredential,
        hash: BlobHash,
        bytes: Bytes,
    ) -> Result<(), BlobServiceError> {
        if bytes.len() > MAX_WORKER_BLOB_BYTES {
            return Err(BlobServiceError::Size);
        }
        self.store(worker.organization_id, hash, bytes, Some(worker))
            .await
    }

    /// A worker can probe its own uploads or chunks it is authorized to download.
    pub async fn has_for_worker(
        &self,
        worker: &WorkerCredential,
        hash: BlobHash,
    ) -> Result<bool, BlobServiceError> {
        let org = worker.organization_id;
        let mut tenant = self.db.begin_tenant(org.uuid()).await?;
        let uploaded = tenant.uploaded_blob(hash, worker.worker_id.uuid()).await?;
        tenant.commit().await?;
        if !uploaded {
            if !self.may_read(worker, hash).await? {
                return Ok(false);
            }
            if !self.is_downloadable_chunk(org, hash).await? {
                return Ok(false);
            }
        }
        Ok(self.objects.exists(org, hash).await?)
    }

    /// Read an assigned manifest's chunk. An upload receipt does not grant this.
    pub async fn download(
        &self,
        worker: &WorkerCredential,
        hash: BlobHash,
    ) -> Result<Option<Bytes>, BlobServiceError> {
        let org = worker.organization_id;
        if !self.may_read(worker, hash).await? || !self.is_downloadable_chunk(org, hash).await? {
            return Ok(None);
        }
        Ok(self.objects.get(org, hash).await?)
    }

    async fn indexed(
        &self,
        org: OrganizationId,
        hash: BlobHash,
    ) -> Result<Option<BlobRow>, BlobServiceError> {
        let mut tenant = self.db.begin_tenant(org.uuid()).await?;
        let row = tenant.blob(hash).await?;
        tenant.commit().await?;
        Ok(row)
    }

    async fn is_downloadable_chunk(
        &self,
        org: OrganizationId,
        hash: BlobHash,
    ) -> Result<bool, BlobServiceError> {
        Ok(self.indexed(org, hash).await?.is_some_and(|row| {
            usize::try_from(row.size).is_ok_and(|size| size <= MAX_WORKER_BLOB_BYTES)
        }))
    }

    async fn may_read(
        &self,
        worker: &WorkerCredential,
        hash: BlobHash,
    ) -> Result<bool, BlobServiceError> {
        match &self.read_authorization {
            Some(authorization) => authorization.may_read(worker, hash).await,
            None => Ok(false),
        }
    }

    async fn store(
        &self,
        org: OrganizationId,
        hash: BlobHash,
        bytes: Bytes,
        uploader: Option<&WorkerCredential>,
    ) -> Result<(), BlobServiceError> {
        let size = i64::try_from(bytes.len()).map_err(|_| BlobServiceError::Size)?;
        self.objects.put(org, hash, bytes).await?;
        let mut tenant = self.db.begin_tenant(org.uuid()).await?;
        tenant.index_blob(hash, size, PLAINTEXT_KEY_VERSION).await?;
        if let Some(worker) = uploader {
            tenant
                .record_blob_upload(hash, worker.worker_id.uuid())
                .await?;
        }
        tenant.commit().await?;
        Ok(())
    }
}
