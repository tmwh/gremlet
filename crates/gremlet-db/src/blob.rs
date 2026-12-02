use time::OffsetDateTime;
use uuid::Uuid;

use gremlet_core::blob::BlobHash;

use crate::{Error, Tenant};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlobRow {
    pub size: i64,
    pub key_version: i32,
    pub created_at: OffsetDateTime,
    pub last_referenced_at: Option<OffsetDateTime>,
}

impl Tenant {
    /// Index an immutable object after storage succeeds.
    pub async fn index_blob(
        &mut self,
        hash: BlobHash,
        size: i64,
        key_version: i32,
    ) -> Result<(), Error> {
        let org = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO blob (org_id, hash, size, key_version)
            VALUES ($1, $2, $3, $4)
            ON CONFLICT (org_id, hash) DO UPDATE SET last_referenced_at = now()
            "#,
            org,
            hash.as_bytes().as_slice(),
            size,
            key_version,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Holds the organization's lock on `hash` until the transaction ends. Storing an object and
    /// indexing it, and deleting an object retention unindexed, each hold it, so neither happens
    /// in the middle of the other.
    pub async fn lock_blob_hash(&mut self, hash: BlobHash) -> Result<(), Error> {
        let org = self.org_id;
        sqlx::query!(
            "SELECT pg_advisory_xact_lock(hashtextextended($1::text || encode($2, 'hex'), 0))",
            org.to_string(),
            hash.as_bytes().as_slice(),
        )
        .fetch_one(self.conn())
        .await?;
        Ok(())
    }

    /// Bounds how long this transaction waits for any lock: past `wait`, the waiting statement
    /// fails with a lock timeout (see [`crate::lock_not_available`]).
    pub async fn set_lock_timeout(&mut self, wait: std::time::Duration) -> Result<(), Error> {
        let millis = format!("{}ms", wait.as_millis());
        sqlx::query!("SELECT set_config('lock_timeout', $1, true)", millis)
            .fetch_one(self.conn())
            .await?;
        Ok(())
    }

    /// Hands content to the retention pass, which deletes it once nothing references it.
    pub async fn release_blob(&mut self, hash: BlobHash) -> Result<(), Error> {
        let org = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO drive_upload_released (org_id, hash)
            SELECT org_id, hash FROM blob WHERE org_id = $1 AND hash = $2
            ON CONFLICT DO NOTHING
            "#,
            org,
            hash.as_bytes().as_slice(),
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Look up the content address within this organization.
    pub async fn blob(&mut self, hash: BlobHash) -> Result<Option<BlobRow>, Error> {
        let org = self.org_id;
        sqlx::query_as!(
            BlobRow,
            "SELECT size, key_version, created_at, last_referenced_at FROM blob WHERE org_id = $1 AND hash = $2",
            org,
            hash.as_bytes().as_slice(),
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Those of `hashes` that no index row of the organization names.
    pub async fn unindexed_blobs(&mut self, hashes: &[BlobHash]) -> Result<Vec<BlobHash>, Error> {
        let org = self.org_id;
        let hashes: Vec<Vec<u8>> = hashes.iter().map(|hash| hash.as_bytes().to_vec()).collect();
        let rows = sqlx::query_scalar!(
            r#"
            SELECT h.hash AS "hash!"
            FROM unnest($2::bytea[]) AS h(hash)
            WHERE NOT EXISTS (SELECT 1 FROM blob b WHERE b.org_id = $1 AND b.hash = h.hash)
            "#,
            org,
            &hashes,
        )
        .fetch_all(self.conn())
        .await?;
        Ok(rows
            .iter()
            .filter_map(|row| BlobHash::from_bytes(row))
            .collect())
    }

    /// Record that a worker supplied these bytes, without granting download rights.
    pub async fn record_blob_upload(
        &mut self,
        hash: BlobHash,
        worker_id: Uuid,
    ) -> Result<(), Error> {
        let org = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO blob_upload (org_id, hash, worker_id)
            VALUES ($1, $2, $3)
            ON CONFLICT (org_id, hash, worker_id) DO NOTHING
            "#,
            org,
            hash.as_bytes().as_slice(),
            worker_id,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Whether this worker has already supplied this hash.
    pub async fn uploaded_blob(&mut self, hash: BlobHash, worker_id: Uuid) -> Result<bool, Error> {
        let org = self.org_id;
        sqlx::query_scalar!(
            r#"
            SELECT EXISTS (
                SELECT 1 FROM blob_upload WHERE org_id = $1 AND hash = $2 AND worker_id = $3
            ) AS "exists!"
            "#,
            org,
            hash.as_bytes().as_slice(),
            worker_id,
        )
        .fetch_one(self.conn())
        .await
    }
}
