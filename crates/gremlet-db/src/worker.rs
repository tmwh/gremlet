//! Workers (architecture sections 4.2 and 4.6): the Postgres
//! [`WorkerStore`] the gateway runs on, and the tenant queries behind the
//! worker operations.
//!
//! The store's instance-level queries run as `gremlet_app` with no
//! organization set, the way [`Db::session_user`] does; the liveness queries
//! run in a tenant transaction for the worker's organization.

use std::time::SystemTime;

use async_trait::async_trait;
use gremlet_core::id::{AccountId, MemberId, OrganizationId, TerminalId, WorkerId};
use gremlet_core::model::{PresenceState, WorkerAvailability};
use gremlet_core::worker::{
    AccountReport, Capabilities, ConfirmedPairing, Connection, Enrollment, NewPairing, Pairing,
    Presence, Registration, RepositoryHolding, SignInTerminal, StoreError, WorkerCredential,
    WorkerStore,
};
use sqlx::{Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Db, Error, Tenant};

/// A worker as its organization sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkerRow {
    pub id: Uuid,
    pub owner_member_id: Option<Uuid>,
    pub pool: Option<String>,
    pub labels: serde_json::Value,
    pub name: Option<String>,
    pub hostname: String,
    pub os: String,
    pub arch: String,
    pub public_key: Vec<u8>,
    pub created_by_member_id: Option<Uuid>,
    pub created_at: OffsetDateTime,
    pub revoked_at: Option<OffsetDateTime>,
    pub status: String,
    pub availability: String,
    pub worker_version: Option<String>,
    pub connected_at: Option<OffsetDateTime>,
    pub last_seen_at: Option<OffsetDateTime>,
    pub disconnected_at: Option<OffsetDateTime>,
    pub features: Vec<String>,
    pub max_attempts: Option<i32>,
}

/// One harness version a worker offers, from its last inventory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerHarnessRow {
    pub worker_id: Uuid,
    pub harness: String,
    pub version: String,
}

/// Where a confirmed worker goes, decided by the member who confirms it.
#[derive(Debug, Clone)]
pub struct WorkerPlacement<'a> {
    /// Set for a personal worker.
    pub owner_member_id: Option<Uuid>,
    /// The name the member gave it. None: it goes by its host name.
    pub name: Option<&'a str>,
    pub pool: Option<&'a str>,
    pub labels: &'a serde_json::Value,
    pub created_by_member_id: Option<Uuid>,
}

/// An unconfirmed pairing, as the machine showing its code reported itself.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingPairingRow {
    pub hostname: String,
    pub os: String,
    pub arch: String,
    pub public_key: Vec<u8>,
    pub expires_at: OffsetDateTime,
    /// Whether it has not expired yet.
    pub open: bool,
}

/// The outcome of confirming a pairing code.
#[derive(Debug, Clone, PartialEq)]
pub enum PairingConfirmation {
    Confirmed(Box<WorkerRow>),
    /// No unconfirmed pairing has this code.
    UnknownCode,
    /// The pairing expired before it was confirmed.
    Expired,
}

impl Tenant {
    /// The unconfirmed pairing with `code` (eight characters, no separator), which no
    /// organization owns yet.
    pub async fn pending_worker_pairing(
        &mut self,
        code: &str,
    ) -> Result<Option<PendingPairingRow>, Error> {
        sqlx::query_as!(
            PendingPairingRow,
            r#"
            SELECT hostname, os, arch, public_key, expires_at, expires_at > now() AS "open!"
            FROM worker_pairing
            WHERE code = $1 AND worker_id IS NULL
            "#,
            code,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Confirm the unconfirmed pairing with `code` (eight characters, no
    /// separator) and create the worker in this organization.
    pub async fn confirm_worker_pairing(
        &mut self,
        code: &str,
        worker_id: Uuid,
        placement: &WorkerPlacement<'_>,
    ) -> Result<PairingConfirmation, Error> {
        let org_id = self.org_id;
        let Some(pairing) = sqlx::query!(
            r#"
            SELECT id, public_key, hostname, os, arch, expires_at > now() AS "open!"
            FROM worker_pairing
            WHERE code = $1 AND worker_id IS NULL
            FOR UPDATE
            "#,
            code,
        )
        .fetch_optional(self.conn())
        .await?
        else {
            return Ok(PairingConfirmation::UnknownCode);
        };
        if !pairing.open {
            return Ok(PairingConfirmation::Expired);
        }
        sqlx::query!(
            "INSERT INTO worker_key (worker_id, org_id, public_key) VALUES ($1, $2, $3)",
            worker_id,
            org_id,
            pairing.public_key,
        )
        .execute(self.conn())
        .await?;
        sqlx::query!(
            r#"
            INSERT INTO worker (
                id, org_id, owner_member_id, pool, labels, name, hostname, os, arch,
                created_by_member_id
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
            "#,
            worker_id,
            org_id,
            placement.owner_member_id,
            placement.pool,
            placement.labels,
            placement.name,
            pairing.hostname,
            pairing.os,
            pairing.arch,
            placement.created_by_member_id,
        )
        .execute(self.conn())
        .await?;
        sqlx::query!(
            "UPDATE worker_pairing SET worker_id = $1, confirmed_at = now() WHERE id = $2",
            worker_id,
            pairing.id,
        )
        .execute(self.conn())
        .await?;
        let row = self
            .list_workers(None, i64::MAX)
            .await?
            .into_iter()
            .find(|row| row.id == worker_id)
            .ok_or(Error::RowNotFound)?;
        Ok(PairingConfirmation::Confirmed(Box::new(row)))
    }

    /// One worker of this organization.
    pub async fn worker(&mut self, id: Uuid) -> Result<Option<WorkerRow>, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            WorkerRow,
            r#"
            SELECT
                w.id, w.owner_member_id, w.pool, w.labels, w.name, w.hostname, w.os, w.arch,
                k.public_key, w.created_by_member_id, w.created_at, k.revoked_at, w.status,
                w.availability, w.worker_version, w.connected_at, w.last_seen_at, w.disconnected_at,
                w.features, w.max_attempts
            FROM worker w
            JOIN worker_key k ON k.worker_id = w.id
            WHERE w.org_id = $1 AND w.id = $2
            "#,
            org_id,
            id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Revokes a worker's key, keeping the time of an earlier revocation. Returns whether this
    /// organization has the worker. The key table has no row security, so the organization is
    /// matched here.
    pub async fn revoke_worker(&mut self, id: Uuid) -> Result<bool, Error> {
        let org_id = self.org_id;
        let revoked = sqlx::query!(
            r#"
            UPDATE worker_key SET revoked_at = coalesce(revoked_at, now())
            WHERE worker_id = $1 AND org_id = $2
              AND EXISTS (SELECT 1 FROM worker w WHERE w.id = $1)
            "#,
            id,
            org_id,
        )
        .execute(self.conn())
        .await?;
        Ok(revoked.rows_affected() == 1)
    }

    /// The minor of the protocol version the worker's connection negotiated; None before it
    /// first connected.
    pub async fn worker_protocol_minor(&mut self, id: Uuid) -> Result<Option<i32>, Error> {
        sqlx::query_scalar!("SELECT protocol_minor FROM worker WHERE id = $1", id)
            .fetch_optional(self.conn())
            .await
            .map(Option::flatten)
    }

    /// Whether a personal worker's owner is deactivated: it takes no runs and is never
    /// authenticated again until the owner is reactivated. A shared worker, and a worker this
    /// organization does not have, answer false.
    pub async fn worker_owner_deactivated(&mut self, id: Uuid) -> Result<bool, Error> {
        let org_id = self.org_id;
        let deactivated = sqlx::query_scalar!(
            r#"
            SELECT EXISTS (
                SELECT 1 FROM worker w
                JOIN member m ON m.org_id = w.org_id AND m.id = w.owner_member_id
                WHERE w.id = $1 AND w.org_id = $2 AND m.deactivated_at IS NOT NULL
            )
            "#,
            id,
            org_id,
        )
        .fetch_one(self.conn())
        .await?;
        Ok(deactivated.unwrap_or(false))
    }

    /// Whether a worker's key is revoked. A worker this organization does not have counts as
    /// revoked.
    pub async fn worker_revoked(&mut self, id: Uuid) -> Result<bool, Error> {
        let org_id = self.org_id;
        let live = sqlx::query_scalar!(
            "SELECT 1 FROM worker_key WHERE worker_id = $1 AND org_id = $2 AND revoked_at IS NULL",
            id,
            org_id,
        )
        .fetch_optional(self.conn())
        .await?;
        Ok(live.is_none())
    }

    /// This organization's workers, newest first, after a keyset cursor on the id.
    /// The harness versions these workers offer, by worker, harness, and version.
    pub async fn worker_harnesses(
        &mut self,
        worker_ids: &[Uuid],
    ) -> Result<Vec<WorkerHarnessRow>, Error> {
        sqlx::query_as!(
            WorkerHarnessRow,
            r#"
            SELECT worker_id, harness, version
            FROM worker_harness
            WHERE worker_id = ANY($1)
            ORDER BY worker_id, harness, version
            "#,
            worker_ids,
        )
        .fetch_all(self.conn())
        .await
    }

    pub async fn list_workers(
        &mut self,
        before_id: Option<Uuid>,
        limit: i64,
    ) -> Result<Vec<WorkerRow>, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            WorkerRow,
            r#"
            SELECT
                w.id, w.owner_member_id, w.pool, w.labels, w.name, w.hostname, w.os, w.arch,
                k.public_key, w.created_by_member_id, w.created_at, k.revoked_at, w.status,
                w.availability, w.worker_version, w.connected_at, w.last_seen_at, w.disconnected_at,
                w.features, w.max_attempts
            FROM worker w
            JOIN worker_key k ON k.worker_id = w.id
            WHERE w.org_id = $1
              AND ($2::uuid IS NULL OR w.id < $2)
            ORDER BY w.id DESC
            LIMIT $3
            "#,
            org_id,
            before_id,
            limit,
        )
        .fetch_all(self.conn())
        .await
    }
}

impl Db {
    /// This instance's id, bound into every worker authentication signature.
    pub async fn instance_id(&self) -> Result<Uuid, Error> {
        let mut tx = self.instance_tx().await?;
        let id = sqlx::query_scalar!("SELECT id FROM instance")
            .fetch_one(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(id)
    }

    /// A transaction as `gremlet_app` with no organization: instance-level
    /// tables only.
    pub(crate) async fn instance_tx(&self) -> Result<Transaction<'static, Postgres>, Error> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT set_config('role', 'gremlet_app', true)")
            .execute(&mut *tx)
            .await?;
        Ok(tx)
    }
}

fn backend(error: Error) -> StoreError {
    StoreError::Backend(error.to_string())
}

fn key(bytes: &[u8]) -> Result<[u8; 32], StoreError> {
    bytes
        .try_into()
        .map_err(|_| StoreError::Backend("a stored key is not 32 bytes".to_owned()))
}

fn at(time: SystemTime) -> OffsetDateTime {
    OffsetDateTime::from(time)
}

#[async_trait]
impl WorkerStore for Db {
    async fn create_pairing(&self, pairing: NewPairing) -> Result<(), StoreError> {
        let mut tx = self.instance_tx().await.map_err(backend)?;
        sqlx::query!("DELETE FROM worker_pairing WHERE expires_at <= now()")
            .execute(&mut *tx)
            .await
            .map_err(backend)?;
        let registration = &pairing.registration;
        let inserted = sqlx::query!(
            r#"
            INSERT INTO worker_pairing (
                id, code, poll_secret_hash, public_key, hostname, os, arch, worker_version,
                created_at, expires_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
            "#,
            pairing.id,
            pairing.code,
            &pairing.poll_secret_hash[..],
            &registration.public_key[..],
            registration.hostname,
            registration.os,
            registration.arch,
            registration.worker_version,
            at(pairing.created_at),
            at(pairing.expires_at),
        )
        .execute(&mut *tx)
        .await;
        match inserted {
            Err(Error::Database(error)) if error.is_unique_violation() => {
                return Err(StoreError::CodeTaken);
            }
            other => other.map_err(backend)?,
        };
        tx.commit().await.map_err(backend)
    }

    async fn pairing(&self, id: Uuid) -> Result<Option<Pairing>, StoreError> {
        let mut tx = self.instance_tx().await.map_err(backend)?;
        let row = sqlx::query!(
            r#"
            SELECT
                p.code, p.poll_secret_hash, p.public_key, p.hostname, p.os, p.arch,
                p.worker_version, p.created_at, p.expires_at, p.worker_id,
                k.org_id AS "org_id?"
            FROM worker_pairing p
            LEFT JOIN worker_key k ON k.worker_id = p.worker_id
            WHERE p.id = $1
            "#,
            id,
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(backend)?;
        tx.commit().await.map_err(backend)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let confirmed = row
            .worker_id
            .zip(row.org_id)
            .map(|(worker_id, org_id)| ConfirmedPairing {
                worker_id: WorkerId::from_uuid(worker_id),
                organization_id: OrganizationId::from_uuid(org_id),
            });
        Ok(Some(Pairing {
            pairing: NewPairing {
                id,
                code: row.code,
                poll_secret_hash: key(&row.poll_secret_hash)?,
                registration: Registration {
                    public_key: key(&row.public_key)?,
                    hostname: row.hostname,
                    os: row.os,
                    arch: row.arch,
                    worker_version: row.worker_version,
                },
                created_at: row.created_at.into(),
                expires_at: row.expires_at.into(),
            },
            confirmed,
        }))
    }

    async fn enroll(
        &self,
        organization_id: OrganizationId,
        token_hash: [u8; 32],
        worker_id: WorkerId,
        registration: Registration,
        now: SystemTime,
    ) -> Result<Enrollment, StoreError> {
        let org_id = organization_id.uuid();
        let mut tenant = self.begin_tenant(org_id).await.map_err(backend)?;
        let token = sqlx::query!(
            r#"
            SELECT id, pool, labels
            FROM enrollment_token
            WHERE token_hash = $1 AND revoked_at IS NULL AND expires_at > $2 AND uses < max_uses
            FOR UPDATE
            "#,
            &token_hash[..],
            at(now),
        )
        .fetch_optional(tenant.conn())
        .await
        .map_err(backend)?;
        let Some(token) = token else {
            return Ok(Enrollment::Refused);
        };
        let key_taken = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM worker_key WHERE public_key = $1) AS "taken!""#,
            &registration.public_key[..],
        )
        .fetch_one(tenant.conn())
        .await
        .map_err(backend)?;
        if key_taken {
            return Ok(Enrollment::KeyTaken);
        }
        sqlx::query!(
            "UPDATE enrollment_token SET uses = uses + 1 WHERE id = $1",
            token.id,
        )
        .execute(tenant.conn())
        .await
        .map_err(backend)?;
        sqlx::query!(
            "INSERT INTO worker_key (worker_id, org_id, public_key) VALUES ($1, $2, $3)",
            worker_id.uuid(),
            org_id,
            &registration.public_key[..],
        )
        .execute(tenant.conn())
        .await
        .map_err(backend)?;
        sqlx::query!(
            r#"
            INSERT INTO worker (id, org_id, pool, labels, hostname, os, arch)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            "#,
            worker_id.uuid(),
            org_id,
            token.pool,
            token.labels,
            registration.hostname,
            registration.os,
            registration.arch,
        )
        .execute(tenant.conn())
        .await
        .map_err(backend)?;
        tenant.commit().await.map_err(backend)?;
        Ok(Enrollment::Enrolled(ConfirmedPairing {
            worker_id,
            organization_id,
        }))
    }

    async fn credential(
        &self,
        worker_id: WorkerId,
    ) -> Result<Option<WorkerCredential>, StoreError> {
        let mut tx = self.instance_tx().await.map_err(backend)?;
        let row = sqlx::query!(
            "SELECT org_id, public_key, revoked_at FROM worker_key WHERE worker_id = $1",
            worker_id.uuid(),
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(backend)?;
        tx.commit().await.map_err(backend)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let mut tenant = self.begin_tenant(row.org_id).await.map_err(backend)?;
        let owner = sqlx::query!(
            r#"
            SELECT w.owner_member_id IS NULL AS "shared!",
                EXISTS (
                    SELECT 1 FROM member m
                    WHERE m.org_id = w.org_id AND m.id = w.owner_member_id
                      AND m.deactivated_at IS NOT NULL
                ) AS "owner_deactivated!"
            FROM worker w
            WHERE w.id = $1
            "#,
            worker_id.uuid(),
        )
        .fetch_optional(tenant.conn())
        .await
        .map_err(backend)?;
        let shared = owner.as_ref().is_some_and(|row| row.shared);
        let owner_deactivated = owner.is_some_and(|row| row.owner_deactivated);
        tenant.commit().await.map_err(backend)?;
        Ok(Some(WorkerCredential {
            worker_id,
            organization_id: OrganizationId::from_uuid(row.org_id),
            public_key: key(&row.public_key)?,
            revoked_at: row.revoked_at.map(SystemTime::from),
            shared,
            owner_deactivated,
        }))
    }

    async fn create_challenge(
        &self,
        worker_id: WorkerId,
        nonce: [u8; 32],
        expires_at: SystemTime,
    ) -> Result<(), StoreError> {
        let mut tx = self.instance_tx().await.map_err(backend)?;
        sqlx::query!("DELETE FROM worker_challenge WHERE expires_at <= now()")
            .execute(&mut *tx)
            .await
            .map_err(backend)?;
        sqlx::query!(
            "INSERT INTO worker_challenge (worker_id, nonce, expires_at) VALUES ($1, $2, $3)",
            worker_id.uuid(),
            &nonce[..],
            at(expires_at),
        )
        .execute(&mut *tx)
        .await
        .map_err(backend)?;
        tx.commit().await.map_err(backend)
    }

    async fn take_challenge(
        &self,
        worker_id: WorkerId,
        nonce: [u8; 32],
        now: SystemTime,
    ) -> Result<bool, StoreError> {
        let mut tx = self.instance_tx().await.map_err(backend)?;
        let expires_at = sqlx::query_scalar!(
            "DELETE FROM worker_challenge WHERE worker_id = $1 AND nonce = $2 RETURNING expires_at",
            worker_id.uuid(),
            &nonce[..],
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(backend)?;
        tx.commit().await.map_err(backend)?;
        Ok(expires_at.is_some_and(|expires_at| at(now) < expires_at))
    }

    async fn create_token(
        &self,
        token_hash: [u8; 32],
        worker_id: WorkerId,
        expires_at: SystemTime,
    ) -> Result<(), StoreError> {
        let mut tx = self.instance_tx().await.map_err(backend)?;
        sqlx::query!("DELETE FROM worker_token WHERE expires_at <= now()")
            .execute(&mut *tx)
            .await
            .map_err(backend)?;
        sqlx::query!(
            "INSERT INTO worker_token (token_hash, worker_id, expires_at) VALUES ($1, $2, $3)",
            &token_hash[..],
            worker_id.uuid(),
            at(expires_at),
        )
        .execute(&mut *tx)
        .await
        .map_err(backend)?;
        tx.commit().await.map_err(backend)
    }

    async fn token(
        &self,
        token_hash: [u8; 32],
        now: SystemTime,
    ) -> Result<Option<(WorkerId, SystemTime)>, StoreError> {
        let mut tx = self.instance_tx().await.map_err(backend)?;
        let row = sqlx::query!(
            r#"
            SELECT t.worker_id, t.expires_at
            FROM worker_token t
            JOIN worker_key k ON k.worker_id = t.worker_id
            WHERE t.token_hash = $1 AND t.expires_at > $2 AND k.revoked_at IS NULL
            "#,
            &token_hash[..],
            at(now),
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(backend)?;
        tx.commit().await.map_err(backend)?;
        Ok(row.map(|row| (WorkerId::from_uuid(row.worker_id), row.expires_at.into())))
    }

    async fn connected(
        &self,
        worker: &WorkerCredential,
        connection: Connection,
    ) -> Result<(), StoreError> {
        let mut tenant = self
            .begin_tenant(worker.organization_id.uuid())
            .await
            .map_err(backend)?;
        let updated = sqlx::query!(
            r#"
            UPDATE worker
            SET status = 'online', connection_id = $2, gateway_replica = $3, worker_version = $4,
                connected_at = $5, last_seen_at = $5, disconnected_at = NULL, availability = $6,
                features = $7, protocol_minor = $8
            WHERE id = $1
            "#,
            worker.worker_id.uuid(),
            connection.connection_id,
            connection.gateway_replica,
            connection.worker_version,
            at(connection.at),
            connection.availability.as_str(),
            &connection.features,
            i32::try_from(connection.protocol_minor).unwrap_or(i32::MAX),
        )
        .execute(tenant.conn())
        .await
        .map_err(backend)?;
        if updated.rows_affected() != 1 {
            return Err(StoreError::Backend(format!(
                "no worker {}",
                worker.worker_id
            )));
        }
        tenant.commit().await.map_err(backend)
    }

    async fn heartbeat(
        &self,
        worker: &WorkerCredential,
        connection_id: Uuid,
        now: SystemTime,
    ) -> Result<Presence, StoreError> {
        let mut tenant = self
            .begin_tenant(worker.organization_id.uuid())
            .await
            .map_err(backend)?;
        let row = sqlx::query!(
            r#"
            SELECT k.revoked_at, w.connection_id
            FROM worker w
            JOIN worker_key k ON k.worker_id = w.id
            WHERE w.id = $1
            "#,
            worker.worker_id.uuid(),
        )
        .fetch_optional(tenant.conn())
        .await
        .map_err(backend)?;
        let presence = match row {
            None => Presence::Unknown,
            Some(row) if row.revoked_at.is_some() => Presence::Revoked,
            Some(row) if row.connection_id != Some(connection_id) => Presence::Replaced,
            Some(_) => {
                sqlx::query!(
                    "UPDATE worker SET status = 'online', last_seen_at = $2 WHERE id = $1",
                    worker.worker_id.uuid(),
                    at(now),
                )
                .execute(tenant.conn())
                .await
                .map_err(backend)?;
                Presence::Current
            }
        };
        tenant.commit().await.map_err(backend)?;
        Ok(presence)
    }

    async fn set_repositories(
        &self,
        worker: &WorkerCredential,
        connection_id: Uuid,
        holdings: Vec<RepositoryHolding>,
        now: SystemTime,
    ) -> Result<Presence, StoreError> {
        let mut tenant = self
            .begin_tenant(worker.organization_id.uuid())
            .await
            .map_err(backend)?;
        let row = sqlx::query!(
            r#"
            SELECT k.revoked_at, w.connection_id
            FROM worker w
            JOIN worker_key k ON k.worker_id = w.id
            WHERE w.id = $1
            "#,
            worker.worker_id.uuid(),
        )
        .fetch_optional(tenant.conn())
        .await
        .map_err(backend)?;
        let presence = match row {
            None => Presence::Unknown,
            Some(row) if row.revoked_at.is_some() => Presence::Revoked,
            Some(row) if row.connection_id != Some(connection_id) => Presence::Replaced,
            Some(_) => {
                let org_id = tenant.org_id();
                let urls: Vec<String> = holdings.iter().map(|h| h.remote_url.clone()).collect();
                let fetches: Vec<String> = holdings.iter().map(|h| h.fetch.clone()).collect();
                let sizes: Vec<i64> = holdings
                    .iter()
                    .map(|h| i64::try_from(h.size_bytes).unwrap_or(i64::MAX))
                    .collect();
                let fetched: Vec<Option<OffsetDateTime>> =
                    holdings.iter().map(|h| h.last_fetch_at.map(at)).collect();
                let clones: Vec<i64> = holdings
                    .iter()
                    .map(|h| i64::try_from(h.clone_millis).unwrap_or(i64::MAX))
                    .collect();
                let warm: Vec<bool> = holdings.iter().map(|h| h.warm_checkout).collect();
                let checkouts: Vec<Option<String>> =
                    holdings.iter().map(|h| h.checkout_path.clone()).collect();
                sqlx::query!(
                    "DELETE FROM worker_repository WHERE worker_id = $1 AND NOT (remote_url = ANY($2))",
                    worker.worker_id.uuid(),
                    &urls,
                )
                .execute(tenant.conn())
                .await
                .map_err(backend)?;
                sqlx::query!(
                    r#"
                    INSERT INTO worker_repository (
                        org_id, worker_id, remote_url, fetch_shape, size_bytes, last_fetch_at,
                        clone_millis, warm_checkout, checkout_path, updated_at
                    )
                    SELECT $1, $2, u.remote_url, u.fetch_shape, u.size_bytes, u.last_fetch_at,
                        u.clone_millis, u.warm_checkout, u.checkout_path, $3
                    FROM unnest($4::text[], $5::text[], $6::int8[], $7::timestamptz[], $8::int8[],
                        $9::bool[], $10::text[])
                        AS u(remote_url, fetch_shape, size_bytes, last_fetch_at, clone_millis,
                            warm_checkout, checkout_path)
                    ON CONFLICT (worker_id, remote_url) DO UPDATE SET
                        fetch_shape = excluded.fetch_shape,
                        size_bytes = excluded.size_bytes,
                        last_fetch_at = excluded.last_fetch_at,
                        clone_millis = excluded.clone_millis,
                        warm_checkout = excluded.warm_checkout,
                        checkout_path = excluded.checkout_path,
                        updated_at = excluded.updated_at
                    "#,
                    org_id,
                    worker.worker_id.uuid(),
                    at(now),
                    &urls,
                    &fetches,
                    &sizes,
                    &fetched as &[Option<OffsetDateTime>],
                    &clones,
                    &warm,
                    &checkouts as &[Option<String>],
                )
                .execute(tenant.conn())
                .await
                .map_err(backend)?;
                Presence::Current
            }
        };
        tenant.commit().await.map_err(backend)?;
        Ok(presence)
    }

    async fn set_accounts(
        &self,
        worker: &WorkerCredential,
        connection_id: Uuid,
        accounts: Vec<AccountReport>,
        now: SystemTime,
    ) -> Result<Presence, StoreError> {
        let mut tenant = self
            .begin_tenant(worker.organization_id.uuid())
            .await
            .map_err(backend)?;
        let row = sqlx::query!(
            r#"
            SELECT k.revoked_at, w.connection_id
            FROM worker w
            JOIN worker_key k ON k.worker_id = w.id
            WHERE w.id = $1
            "#,
            worker.worker_id.uuid(),
        )
        .fetch_optional(tenant.conn())
        .await
        .map_err(backend)?;
        let presence = match row {
            None => Presence::Unknown,
            Some(row) if row.revoked_at.is_some() => Presence::Revoked,
            Some(row) if row.connection_id != Some(connection_id) => Presence::Replaced,
            Some(_) => {
                let mut reported = crate::ReportedLogins::default();
                for account in &accounts {
                    let harness = account.harness.as_str();
                    if let Some(provider) = account.harness.login_provider() {
                        reported.push(harness, provider, account.state.as_str());
                        continue;
                    }
                    let listed =
                        account.state == PresenceState::SignedIn && !account.providers.is_empty();
                    for provider in account.providers.iter().filter(|_| listed) {
                        reported.push(harness, provider, PresenceState::SignedIn.as_str());
                    }
                    let others = if listed || account.state == PresenceState::SignedOut {
                        PresenceState::SignedOut
                    } else {
                        PresenceState::Unknown
                    };
                    reported.otherwise(harness, others.as_str());
                }
                tenant
                    .replace_account_presence(worker.worker_id.uuid(), &reported, at(now))
                    .await
                    .map_err(backend)?;
                Presence::Current
            }
        };
        tenant.commit().await.map_err(backend)?;
        Ok(presence)
    }

    async fn set_capabilities(
        &self,
        worker: &WorkerCredential,
        connection_id: Uuid,
        capabilities: Capabilities,
        now: SystemTime,
    ) -> Result<Presence, StoreError> {
        let mut tenant = self
            .begin_tenant(worker.organization_id.uuid())
            .await
            .map_err(backend)?;
        let row = sqlx::query!(
            r#"
            SELECT k.revoked_at, w.connection_id
            FROM worker w
            JOIN worker_key k ON k.worker_id = w.id
            WHERE w.id = $1
            "#,
            worker.worker_id.uuid(),
        )
        .fetch_optional(tenant.conn())
        .await
        .map_err(backend)?;
        let presence = match row {
            None => Presence::Unknown,
            Some(row) if row.revoked_at.is_some() => Presence::Revoked,
            Some(row) if row.connection_id != Some(connection_id) => Presence::Replaced,
            Some(_) => {
                let org_id = tenant.org_id();
                let harnesses: Vec<String> = capabilities
                    .harnesses
                    .iter()
                    .map(|h| h.harness.as_str().to_owned())
                    .collect();
                let versions: Vec<String> = capabilities
                    .harnesses
                    .iter()
                    .map(|h| h.version.clone())
                    .collect();
                sqlx::query!(
                    "DELETE FROM worker_harness WHERE worker_id = $1",
                    worker.worker_id.uuid(),
                )
                .execute(tenant.conn())
                .await
                .map_err(backend)?;
                sqlx::query!(
                    r#"
                    INSERT INTO worker_harness (org_id, worker_id, harness, version, updated_at)
                    SELECT DISTINCT $1::uuid, $2::uuid, u.harness, u.version, $3::timestamptz
                    FROM unnest($4::text[], $5::text[]) AS u(harness, version)
                    "#,
                    org_id,
                    worker.worker_id.uuid(),
                    at(now),
                    &harnesses,
                    &versions,
                )
                .execute(tenant.conn())
                .await
                .map_err(backend)?;
                let max_attempts = capabilities
                    .max_attempts
                    .map(|n| i32::try_from(n.min(1000)).unwrap_or(1000));
                sqlx::query!(
                    "UPDATE worker SET max_attempts = $2 WHERE id = $1",
                    worker.worker_id.uuid(),
                    max_attempts,
                )
                .execute(tenant.conn())
                .await
                .map_err(backend)?;
                Presence::Current
            }
        };
        tenant.commit().await.map_err(backend)?;
        Ok(presence)
    }

    async fn open_sign_in_terminal(
        &self,
        organization_id: OrganizationId,
        terminal_id: TerminalId,
        ticket_hash: [u8; 32],
        now: SystemTime,
    ) -> Result<Option<SignInTerminal>, StoreError> {
        let mut tenant = self
            .begin_tenant(organization_id.uuid())
            .await
            .map_err(backend)?;
        let opened = tenant
            .open_sign_in_terminal(terminal_id.uuid(), &ticket_hash, at(now))
            .await
            .map_err(backend)?;
        tenant.commit().await.map_err(backend)?;
        Ok(opened.map(|t| SignInTerminal {
            terminal_id: TerminalId::from_uuid(t.id),
            organization_id,
            worker_id: WorkerId::from_uuid(t.worker_id),
            account_id: AccountId::from_uuid(t.account_id),
            member_id: MemberId::from_uuid(t.member_id),
            harness: t.harness,
            provider: t.provider,
        }))
    }

    async fn set_availability(
        &self,
        worker: &WorkerCredential,
        connection_id: Uuid,
        availability: WorkerAvailability,
    ) -> Result<Presence, StoreError> {
        let mut tenant = self
            .begin_tenant(worker.organization_id.uuid())
            .await
            .map_err(backend)?;
        let row = sqlx::query!(
            r#"
            SELECT k.revoked_at, w.connection_id
            FROM worker w
            JOIN worker_key k ON k.worker_id = w.id
            WHERE w.id = $1
            FOR UPDATE OF w
            "#,
            worker.worker_id.uuid(),
        )
        .fetch_optional(tenant.conn())
        .await
        .map_err(backend)?;
        let presence = match row {
            None => Presence::Unknown,
            Some(row) if row.revoked_at.is_some() => Presence::Revoked,
            Some(row) if row.connection_id != Some(connection_id) => Presence::Replaced,
            Some(_) => {
                sqlx::query!(
                    "UPDATE worker SET availability = $2 WHERE id = $1",
                    worker.worker_id.uuid(),
                    availability.as_str(),
                )
                .execute(tenant.conn())
                .await
                .map_err(backend)?;
                Presence::Current
            }
        };
        tenant.commit().await.map_err(backend)?;
        Ok(presence)
    }

    async fn disconnected(
        &self,
        worker: &WorkerCredential,
        connection_id: Uuid,
        now: SystemTime,
    ) -> Result<(), StoreError> {
        let mut tenant = self
            .begin_tenant(worker.organization_id.uuid())
            .await
            .map_err(backend)?;
        sqlx::query!(
            r#"
            UPDATE worker SET status = 'offline', disconnected_at = $3
            WHERE id = $1 AND connection_id = $2
            "#,
            worker.worker_id.uuid(),
            connection_id,
            at(now),
        )
        .execute(tenant.conn())
        .await
        .map_err(backend)?;
        tenant.commit().await.map_err(backend)
    }
}
