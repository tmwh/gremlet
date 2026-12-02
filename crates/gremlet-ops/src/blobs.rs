use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use futures_util::StreamExt as _;
use gremlet_core::blob::{BlobHash, MAX_WORKER_BLOB_BYTES};
use gremlet_core::id::OrganizationId;
use gremlet_core::worker::WorkerCredential;
use gremlet_db::{BlobRow, Db};
use gremlet_store::{BlobError, BlobStore, PLAINTEXT_KEY_VERSION};
use time::OffsetDateTime;

use crate::keys::{Keyring, KeyringError};
use crate::platform::ended;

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
    #[error("blob keys failed")]
    Keys(#[source] KeyringError),
    #[error("busy: another upload of the same content is in progress; try again")]
    Busy,
}

/// How many listed objects a sweep looks up in the index at once.
const SWEEP_BATCH: usize = 1000;

/// The longest an upload waits for another upload or deletion of the same content.
pub const UPLOAD_LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// `Busy` when `error` is a lock wait past [`UPLOAD_LOCK_WAIT`], the index failure otherwise.
fn busy(error: gremlet_db::Error) -> BlobServiceError {
    if gremlet_db::lock_not_available(&error) {
        BlobServiceError::Busy
    } else {
        BlobServiceError::Index(error)
    }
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
    keys: Keyring,
    read_authorization: Option<Arc<dyn BlobReadAuthorization>>,
    /// How many objects each organization's sweep skipped at the start of its last pass, so the
    /// next one goes on from there instead of examining the same objects again.
    sweep_skips: Arc<std::sync::Mutex<HashMap<OrganizationId, usize>>>,
}

impl BlobService {
    pub(crate) fn new(db: Db, objects: BlobStore, keys: Keyring) -> Self {
        Self {
            db,
            objects,
            keys,
            read_authorization: None,
            sweep_skips: Arc::default(),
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
        let Some(row) = self.indexed(org, hash).await? else {
            return Ok(None);
        };
        self.read(org, hash, &row).await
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
            if self.downloadable_chunk(org, hash).await?.is_none() {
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
        if !self.may_read(worker, hash).await? {
            return Ok(None);
        }
        let Some(row) = self.downloadable_chunk(org, hash).await? else {
            return Ok(None);
        };
        self.read(org, hash, &row).await
    }

    /// Deletes the object of an index row retention removed, unless an upload indexed the hash
    /// again in the meantime. It holds the hash's lock from that check until the object is
    /// gone, and an upload holds it while it stores the object and indexes it, so an upload
    /// either finishes first and the object stays, or starts after and stores it again. Returns
    /// whether the object was deleted.
    pub async fn delete_unindexed_object(
        &self,
        org: OrganizationId,
        hash: BlobHash,
    ) -> Result<bool, BlobServiceError> {
        let mut tenant = self.db.begin_tenant(org.uuid()).await?;
        let deleted: Result<bool, BlobServiceError> = async {
            tenant.lock_blob_hash(hash).await?;
            if tenant.blob(hash).await?.is_some() {
                return Ok(false);
            }
            self.objects.delete(org, hash).await?;
            Ok(true)
        }
        .await;
        ended(tenant, deleted, BlobServiceError::Index).await
    }

    /// Deletes `org`'s objects written before `before` that no index row names: what an upload
    /// left when it stored its object and then failed to index it, and what a retention pass
    /// unindexed and then could not delete. Each goes through [`Self::delete_unindexed_object`],
    /// so an upload that indexes the same bytes meanwhile keeps its object.
    ///
    /// A sweep examines at most `listed` objects of the organization and then leaves the rest to
    /// the next pass, which goes on from where this one stopped and starts over once it reaches
    /// the end of the listing. A store guarantees no order in a listing, so the sweep remembers
    /// how many objects it skipped rather than the last name it saw: an organization's objects
    /// are looked at a rolling window at a time instead of all in one pass or the same few
    /// every time. Returns how many objects it deleted; one that cannot be is logged and left
    /// for the next sweep.
    pub async fn sweep_unindexed_objects(
        &self,
        org: OrganizationId,
        before: OffsetDateTime,
        listed: usize,
    ) -> Result<usize, BlobServiceError> {
        let skip = self.position(org);
        let mut stored = self.objects.stored_before(org, before.into());
        let mut batch = Vec::with_capacity(SWEEP_BATCH);
        let (mut skipped, mut seen, mut deleted) = (0, 0, 0);
        while seen < listed {
            let Some(next) = stored.next().await else {
                break;
            };
            let hash = next?;
            if skipped < skip {
                skipped += 1;
                continue;
            }
            seen += 1;
            batch.push(hash);
            if batch.len() == SWEEP_BATCH {
                deleted += self.delete_unindexed(org, &mut batch).await?;
            }
        }
        deleted += self.delete_unindexed(org, &mut batch).await?;
        let reached_the_end = seen < listed;
        let position = if reached_the_end { 0 } else { skip + seen };
        if position > 0 {
            tracing::info!(%org, seen, deleted, position, "swept a window of an organization's objects; the next pass goes on from here");
        }
        self.sweep_skips
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(org, position);
        Ok(deleted)
    }

    /// How many of an organization's objects its next sweep skips.
    fn position(&self, org: OrganizationId) -> usize {
        self.sweep_skips
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&org)
            .copied()
            .unwrap_or(0)
    }

    /// Deletes those of `batch` that no index row names, and empties it.
    async fn delete_unindexed(
        &self,
        org: OrganizationId,
        batch: &mut Vec<BlobHash>,
    ) -> Result<usize, BlobServiceError> {
        let hashes = std::mem::take(batch);
        let mut tenant = self.db.begin_tenant(org.uuid()).await?;
        let unindexed = tenant.unindexed_blobs(&hashes).await.map_err(Into::into);
        let mut deleted = 0;
        for hash in ended(tenant, unindexed, BlobServiceError::Index).await? {
            match self.delete_unindexed_object(org, hash).await {
                Ok(true) => {
                    deleted += 1;
                    tracing::info!(%org, %hash, "deleted an object no index row names");
                }
                Ok(false) => {}
                Err(error) => {
                    tracing::warn!(%error, %org, %hash, "could not delete an object no index row names");
                }
            }
        }
        Ok(deleted)
    }

    /// Opens an object under the key version its index row records. Plaintext objects
    /// from before encryption (version zero) need no keys.
    async fn read(
        &self,
        org: OrganizationId,
        hash: BlobHash,
        row: &BlobRow,
    ) -> Result<Option<Bytes>, BlobServiceError> {
        if row.key_version == PLAINTEXT_KEY_VERSION {
            return Ok(self.objects.get(org, hash, row.key_version, None).await?);
        }
        let mut tenant = self.db.begin_tenant(org.uuid()).await?;
        let keys = self
            .keys
            .existing_keys(&mut tenant)
            .await
            .map_err(BlobServiceError::Keys)?;
        tenant.commit().await?;
        Ok(self
            .objects
            .get(org, hash, row.key_version, keys.as_ref())
            .await?)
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

    async fn downloadable_chunk(
        &self,
        org: OrganizationId,
        hash: BlobHash,
    ) -> Result<Option<BlobRow>, BlobServiceError> {
        Ok(self.indexed(org, hash).await?.filter(|row| {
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
        let mut tenant = self.db.begin_tenant(org.uuid()).await?;
        let keys = self
            .keys
            .keys(&mut tenant)
            .await
            .map_err(BlobServiceError::Keys);
        let keys = ended(tenant, keys, BlobServiceError::Index).await?;
        let mut tenant = self.db.begin_tenant(org.uuid()).await?;
        let stored: Result<(), BlobServiceError> = async {
            tenant.set_lock_timeout(UPLOAD_LOCK_WAIT).await?;
            tenant.lock_blob_hash(hash).await.map_err(busy)?;
            let key_version = self.objects.put(org, hash, bytes, &keys).await?;
            tenant
                .index_blob(hash, size, key_version)
                .await
                .map_err(busy)?;
            if let Some(worker) = uploader {
                tenant
                    .record_blob_upload(hash, worker.worker_id.uuid())
                    .await
                    .map_err(busy)?;
            }
            Ok(())
        }
        .await;
        ended(tenant, stored, BlobServiceError::Index).await
    }
}
