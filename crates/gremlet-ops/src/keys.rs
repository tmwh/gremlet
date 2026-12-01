//! The keyring: the operator's master key and each organization's data keys
//! (architecture section 10.5, ADR-0020).

use std::sync::Arc;

use gremlet_core::id::OrganizationId;
use gremlet_db::{Db, MasterKeyCheck, NewOrganizationKey, OrganizationKeyRow, Tenant};
use gremlet_store::{
    EnvelopeError, FIRST_KEY_VERSION, MasterKey, MasterKeyId, OrganizationKey, OrganizationKeys,
    WrappedKey,
};

/// Why a data key could not be read, made, or used. Carries no key material.
#[derive(Debug, thiserror::Error)]
pub enum KeyringError {
    #[error("the key store failed: {0}")]
    Database(#[from] gremlet_db::Error),
    #[error("{0}")]
    Envelope(#[from] EnvelopeError),
    #[error("a stored data key of version {0} is malformed")]
    MalformedRow(i32),
    #[error(
        "the data key of version {0} was wrapped under another master key; start the server \
         with the master key this database was set up with"
    )]
    OtherMasterKey(i32),
    #[error("another key version was added at the same time; try again")]
    Concurrent,
}

/// Holds the master key and opens each organization's data keys from the database.
#[derive(Clone)]
pub struct Keyring {
    master: Arc<MasterKey>,
}

impl std::fmt::Debug for Keyring {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Keyring")
            .field("master", &self.master)
            .finish()
    }
}

impl Keyring {
    pub fn new(master: MasterKey) -> Self {
        Self {
            master: Arc::new(master),
        }
    }

    pub fn master_key_id(&self) -> MasterKeyId {
        self.master.id()
    }

    /// Compares the master key with the one the database was set up with, recording it
    /// on the first start.
    pub(crate) async fn check(&self, db: &Db) -> Result<MasterKeyCheck, gremlet_db::Error> {
        db.system().check_master_key(&self.master.id().0).await
    }

    fn unwrap_row(
        &self,
        org: OrganizationId,
        row: &OrganizationKeyRow,
    ) -> Result<OrganizationKey, KeyringError> {
        let malformed = || KeyringError::MalformedRow(row.version);
        let wrapped = WrappedKey {
            nonce: row.nonce.as_slice().try_into().map_err(|_| malformed())?,
            ciphertext: row.wrapped_key.clone(),
            master_key_id: MasterKeyId(
                row.master_key_id
                    .as_slice()
                    .try_into()
                    .map_err(|_| malformed())?,
            ),
        };
        if wrapped.master_key_id != self.master.id() {
            return Err(KeyringError::OtherMasterKey(row.version));
        }
        Ok(self.master.unwrap(org, row.version, &wrapped)?)
    }

    /// Every data key version of the tenant's organization, or None before its first.
    pub(crate) async fn existing_keys(
        &self,
        tenant: &mut Tenant,
    ) -> Result<Option<OrganizationKeys>, KeyringError> {
        let org = OrganizationId::from_uuid(tenant.org_id());
        let rows = tenant.organization_keys().await?;
        let keys = rows
            .iter()
            .map(|row| self.unwrap_row(org, row))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(OrganizationKeys::new(org, keys))
    }

    /// Every data key version, making the first one when the organization has none. A
    /// concurrent first key wins or loses atomically: the loser reads the winner's.
    pub(crate) async fn keys(&self, tenant: &mut Tenant) -> Result<OrganizationKeys, KeyringError> {
        if let Some(keys) = self.existing_keys(tenant).await? {
            return Ok(keys);
        }
        self.insert_version(tenant, FIRST_KEY_VERSION).await?;
        self.existing_keys(tenant)
            .await?
            .ok_or(KeyringError::Concurrent)
    }

    /// Adds a data key version after the newest. New ciphertexts use it; every older
    /// version keeps opening what it sealed.
    pub(crate) async fn add_version(
        &self,
        tenant: &mut Tenant,
    ) -> Result<OrganizationKeys, KeyringError> {
        let next = match self.existing_keys(tenant).await? {
            Some(keys) => keys.current_version() + 1,
            None => FIRST_KEY_VERSION,
        };
        if !self.insert_version(tenant, next).await? {
            return Err(KeyringError::Concurrent);
        }
        let keys = self
            .existing_keys(tenant)
            .await?
            .ok_or(KeyringError::Concurrent)?;
        if keys.current_version() != next {
            return Err(KeyringError::Concurrent);
        }
        Ok(keys)
    }

    async fn insert_version(
        &self,
        tenant: &mut Tenant,
        version: i32,
    ) -> Result<bool, KeyringError> {
        let org = OrganizationId::from_uuid(tenant.org_id());
        let (_, wrapped) = self.master.generate(org, version)?;
        Ok(tenant
            .insert_organization_key(&NewOrganizationKey {
                version,
                wrapped_key: &wrapped.ciphertext,
                nonce: &wrapped.nonce,
                master_key_id: &wrapped.master_key_id.0,
            })
            .await?)
    }
}
