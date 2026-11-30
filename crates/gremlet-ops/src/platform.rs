use std::fmt::Display;
use std::sync::Arc;

use gremlet_core::id::{MemberId, OrganizationId, UserId};
use gremlet_core::model::{Role, Via};
use gremlet_core::principal::Principal;
use gremlet_core::worker::WorkerStore;
use gremlet_core::{Error, Result};
use gremlet_db::Db;
use serde_json::Value;
use uuid::Uuid;

use crate::auth;
use crate::registry::Registry;

/// Logs an internal failure and turns it into an error that tells the caller nothing more.
pub(crate) fn internal(error: impl Display) -> Error {
    tracing::error!(%error, "internal error");
    Error::internal(error.to_string())
}

#[derive(Debug, thiserror::Error)]
pub enum StartupError {
    #[error("cannot connect to Postgres: {0}")]
    Connect(#[source] gremlet_db::Error),
    #[error("cannot apply the database migrations: {0}")]
    Migrate(#[source] gremlet_db::MigrateError),
}

/// What every role works with: the database and the operation registry.
pub struct Platform {
    db: Db,
    registry: Registry,
}

impl Platform {
    pub fn new(db: Db, registry: Registry) -> Self {
        Self { db, registry }
    }

    pub async fn connect(database_url: &str, max_connections: u32) -> Result<Self, StartupError> {
        let db = Db::connect(database_url, max_connections)
            .await
            .map_err(StartupError::Connect)?;
        Ok(Self::new(db, Registry::standard()))
    }

    pub async fn migrate(&self) -> Result<(), StartupError> {
        self.db.migrate().await.map_err(StartupError::Migrate)
    }

    pub async fn database_reachable(&self) -> bool {
        self.db.ping().await.is_ok()
    }

    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    /// What the gateway persists pairings, worker keys, and liveness in.
    pub fn worker_store(&self) -> Arc<dyn WorkerStore> {
        Arc::new(self.db.clone())
    }

    /// This instance's id, bound into every worker authentication signature.
    pub async fn instance_id(&self) -> Result<Uuid> {
        self.db.instance_id().await.map_err(internal)
    }

    /// The member behind a session token, in the organization the request names.
    /// A token that is not live is `unauthenticated`; an organization the user is
    /// not a member of is `not_found`, so its existence is not revealed.
    pub async fn authenticate(&self, token: &str, org_id: OrganizationId) -> Result<Principal> {
        let user_id = self
            .db
            .session_user(&auth::token_hash(token))
            .await
            .map_err(internal)?
            .ok_or_else(|| {
                Error::unauthenticated("the session token is missing, expired, or revoked")
            })?;
        let mut tenant = self
            .db
            .begin_tenant(org_id.uuid())
            .await
            .map_err(internal)?;
        let member = tenant
            .member_by_user(user_id)
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::not_found(format!("there is no organization {org_id}")))?;
        tenant.commit().await.map_err(internal)?;
        Ok(Principal::Member {
            org_id,
            member_id: MemberId::from_uuid(member.id),
            user_id: UserId::from_uuid(member.user_id),
            role: member.role.parse::<Role>().map_err(internal)?,
        })
    }

    pub async fn call(
        &self,
        principal: Principal,
        via: Via,
        name: &str,
        input: Value,
    ) -> Result<Value> {
        self.registry
            .call(&self.db, principal, via, name, input)
            .await
    }

    #[cfg(feature = "testing")]
    pub(crate) fn db(&self) -> &Db {
        &self.db
    }
}
