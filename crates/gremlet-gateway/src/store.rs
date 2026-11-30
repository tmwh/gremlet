//! What the gateway keeps about workers, behind one trait.
//!
//! The gateway never talks to a database directly: everything it reads and
//! writes goes through [`WorkerStore`]. [`MemoryStore`] keeps it in memory for
//! tests and for running the gateway without Postgres; the Postgres
//! implementation arrives with the worker tables.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use async_trait::async_trait;
use uuid::Uuid;

/// A worker's id. Moves to gremlet-core with the other identifiers.
pub type WorkerId = Uuid;
/// An organization's id. Moves to gremlet-core with the other identifiers.
pub type OrganizationId = Uuid;
/// A member's id. Moves to gremlet-core with the other identifiers.
pub type MemberId = Uuid;

/// A storage failure.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// An unexpired, unconfirmed pairing already uses this code; draw another.
    #[error("an open pairing already uses this code")]
    CodeTaken,
    /// The backend failed.
    #[error("worker store: {0}")]
    Backend(String),
}

/// Why a pairing code could not be confirmed.
#[derive(Debug, thiserror::Error)]
pub enum ConfirmError {
    /// No open pairing has this code: it was never issued or was already used.
    #[error("no open pairing has this code")]
    UnknownCode,
    /// The pairing expired before it was confirmed.
    #[error("the pairing code expired")]
    Expired,
    /// The store failed.
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// What a machine says about itself when it registers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Registration {
    /// The Ed25519 public key; the private half never leaves the machine.
    pub public_key: [u8; 32],
    /// The machine's host name.
    pub hostname: String,
    /// "macos", "linux", or "windows".
    pub os: String,
    /// "aarch64" or "x86_64".
    pub arch: String,
    /// The worker binary's version.
    pub worker_version: String,
}

/// A pairing to create.
#[derive(Clone, Debug)]
pub struct NewPairing {
    /// The pairing's id.
    pub id: Uuid,
    /// The code without separators, eight characters.
    pub code: String,
    /// SHA-256 of the secret the worker polls with.
    pub poll_secret_hash: [u8; 32],
    /// The machine asking to be paired.
    pub registration: Registration,
    /// When the pairing started.
    pub created_at: SystemTime,
    /// When the code stops being accepted.
    pub expires_at: SystemTime,
}

/// A pairing as stored.
#[derive(Clone, Debug)]
pub struct Pairing {
    /// The pairing as it was created.
    pub pairing: NewPairing,
    /// Set once a member confirmed the code.
    pub confirmed: Option<ConfirmedPairing>,
}

/// The outcome of a confirmed pairing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConfirmedPairing {
    /// The worker the pairing created.
    pub worker_id: WorkerId,
    /// The organization it belongs to.
    pub organization_id: OrganizationId,
}

/// What the member who confirms a code decides about the worker (section
/// 4.2): the machine cannot choose its owner or pool.
#[derive(Clone, Debug, Default)]
pub struct WorkerPlacement {
    /// The organization the worker joins.
    pub organization_id: OrganizationId,
    /// Set for a personal worker: the member it belongs to.
    pub owner_member_id: Option<MemberId>,
    /// The pool it joins, if any.
    pub pool: Option<String>,
    /// Operator labels.
    pub labels: BTreeMap<String, String>,
}

/// Whether a worker is connected.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WorkerStatus {
    /// Holding a connection to a gateway replica.
    Online,
    /// Not connected, or never connected.
    #[default]
    Offline,
}

/// The connection a worker holds, or held last.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Liveness {
    /// Online or offline.
    pub status: WorkerStatus,
    /// The current or last connection.
    pub connection_id: Option<Uuid>,
    /// The gateway replica holding the connection.
    pub gateway_replica: Option<String>,
    /// When the current or last connection was established.
    pub connected_at: Option<SystemTime>,
    /// When the worker was last heard from.
    pub last_seen_at: Option<SystemTime>,
    /// When the worker went offline.
    pub disconnected_at: Option<SystemTime>,
    /// The worker binary's version at the last connection.
    pub worker_version: Option<String>,
}

/// A registered worker.
#[derive(Clone, Debug)]
pub struct Worker {
    /// The worker's id.
    pub id: WorkerId,
    /// Where it was placed when the pairing was confirmed.
    pub placement: WorkerPlacement,
    /// What the machine said at registration, including its public key.
    pub registration: Registration,
    /// When it was registered.
    pub created_at: SystemTime,
    /// Set when it was revoked; a revoked worker is never accepted again.
    pub revoked_at: Option<SystemTime>,
    /// Its connection state.
    pub liveness: Liveness,
}

/// A new connection of a worker.
#[derive(Clone, Debug)]
pub struct Connection {
    /// The connection's id.
    pub connection_id: Uuid,
    /// The replica that holds it.
    pub gateway_replica: String,
    /// When it was established.
    pub at: SystemTime,
    /// The worker binary's version, from Hello.
    pub worker_version: String,
}

/// What a heartbeat learns about the connection it arrived on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    /// This connection is the worker's current one.
    Current,
    /// A newer connection of the same worker took over.
    Replaced,
    /// The worker was revoked.
    Revoked,
    /// The worker does not exist.
    Unknown,
}

/// Persistence for pairing, authentication, and liveness.
#[async_trait]
pub trait WorkerStore: Send + Sync + 'static {
    /// Store a new pairing. Fails with [`StoreError::CodeTaken`] when an open
    /// pairing already uses the code.
    async fn create_pairing(&self, pairing: NewPairing) -> Result<(), StoreError>;

    /// A pairing by id.
    async fn pairing(&self, id: Uuid) -> Result<Option<Pairing>, StoreError>;

    /// Confirm an open pairing by its code and create the worker, atomically.
    async fn confirm_pairing(
        &self,
        code: &str,
        placement: WorkerPlacement,
        now: SystemTime,
    ) -> Result<Worker, ConfirmError>;

    /// A worker by id.
    async fn worker(&self, id: WorkerId) -> Result<Option<Worker>, StoreError>;

    /// Revoke a worker. Returns false when it does not exist.
    async fn revoke_worker(&self, id: WorkerId, now: SystemTime) -> Result<bool, StoreError>;

    /// Store a single-use authentication nonce.
    async fn create_challenge(
        &self,
        worker_id: WorkerId,
        nonce: [u8; 32],
        expires_at: SystemTime,
    ) -> Result<(), StoreError>;

    /// Consume a nonce. True when it existed for this worker and had not
    /// expired; it can never be consumed again either way.
    async fn take_challenge(
        &self,
        worker_id: WorkerId,
        nonce: [u8; 32],
        now: SystemTime,
    ) -> Result<bool, StoreError>;

    /// Store an access token by its SHA-256.
    async fn create_token(
        &self,
        token_hash: [u8; 32],
        worker_id: WorkerId,
        expires_at: SystemTime,
    ) -> Result<(), StoreError>;

    /// The worker an unexpired access token belongs to, and when it expires.
    async fn token(
        &self,
        token_hash: [u8; 32],
        now: SystemTime,
    ) -> Result<Option<(WorkerId, SystemTime)>, StoreError>;

    /// Record a new connection: the worker is online on it.
    async fn connected(
        &self,
        worker_id: WorkerId,
        connection: Connection,
    ) -> Result<(), StoreError>;

    /// Record that a worker was heard from on a connection.
    async fn heartbeat(
        &self,
        worker_id: WorkerId,
        connection_id: Uuid,
        now: SystemTime,
    ) -> Result<Presence, StoreError>;

    /// Record that a connection ended. Does nothing when the worker has
    /// connected again since.
    async fn disconnected(
        &self,
        worker_id: WorkerId,
        connection_id: Uuid,
        now: SystemTime,
    ) -> Result<(), StoreError>;
}

/// A [`WorkerStore`] in memory. Shared between gateway instances, it plays the
/// part of the database across a gateway restart.
#[derive(Debug, Default)]
pub struct MemoryStore {
    state: Mutex<MemoryState>,
}

#[derive(Debug, Default)]
struct MemoryState {
    pairings: HashMap<Uuid, Pairing>,
    workers: HashMap<WorkerId, Worker>,
    challenges: HashMap<(WorkerId, [u8; 32]), SystemTime>,
    tokens: HashMap<[u8; 32], (WorkerId, SystemTime)>,
}

impl MemoryStore {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    fn state(&self) -> MutexGuard<'_, MemoryState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn is_open(pairing: &Pairing, now: SystemTime) -> bool {
    pairing.confirmed.is_none() && now < pairing.pairing.expires_at
}

#[async_trait]
impl WorkerStore for MemoryStore {
    async fn create_pairing(&self, pairing: NewPairing) -> Result<(), StoreError> {
        let mut state = self.state();
        let now = pairing.created_at;
        state.pairings.retain(|_, p| now < p.pairing.expires_at);
        if state
            .pairings
            .values()
            .any(|p| p.pairing.code == pairing.code && is_open(p, now))
        {
            return Err(StoreError::CodeTaken);
        }
        state.pairings.insert(
            pairing.id,
            Pairing {
                pairing,
                confirmed: None,
            },
        );
        Ok(())
    }

    async fn pairing(&self, id: Uuid) -> Result<Option<Pairing>, StoreError> {
        Ok(self.state().pairings.get(&id).cloned())
    }

    async fn confirm_pairing(
        &self,
        code: &str,
        placement: WorkerPlacement,
        now: SystemTime,
    ) -> Result<Worker, ConfirmError> {
        let mut state = self.state();
        let pairing = state
            .pairings
            .values_mut()
            .find(|p| p.pairing.code == code && p.confirmed.is_none())
            .ok_or(ConfirmError::UnknownCode)?;
        if now >= pairing.pairing.expires_at {
            return Err(ConfirmError::Expired);
        }
        let worker = Worker {
            id: Uuid::now_v7(),
            placement,
            registration: pairing.pairing.registration.clone(),
            created_at: now,
            revoked_at: None,
            liveness: Liveness::default(),
        };
        pairing.confirmed = Some(ConfirmedPairing {
            worker_id: worker.id,
            organization_id: worker.placement.organization_id,
        });
        state.workers.insert(worker.id, worker.clone());
        Ok(worker)
    }

    async fn worker(&self, id: WorkerId) -> Result<Option<Worker>, StoreError> {
        Ok(self.state().workers.get(&id).cloned())
    }

    async fn revoke_worker(&self, id: WorkerId, now: SystemTime) -> Result<bool, StoreError> {
        let mut state = self.state();
        let Some(worker) = state.workers.get_mut(&id) else {
            return Ok(false);
        };
        worker.revoked_at.get_or_insert(now);
        state.tokens.retain(|_, (worker_id, _)| *worker_id != id);
        Ok(true)
    }

    async fn create_challenge(
        &self,
        worker_id: WorkerId,
        nonce: [u8; 32],
        expires_at: SystemTime,
    ) -> Result<(), StoreError> {
        let mut state = self.state();
        let now = SystemTime::now();
        state.challenges.retain(|_, expires| now < *expires);
        state.challenges.insert((worker_id, nonce), expires_at);
        Ok(())
    }

    async fn take_challenge(
        &self,
        worker_id: WorkerId,
        nonce: [u8; 32],
        now: SystemTime,
    ) -> Result<bool, StoreError> {
        let expires = self.state().challenges.remove(&(worker_id, nonce));
        Ok(expires.is_some_and(|expires| now < expires))
    }

    async fn create_token(
        &self,
        token_hash: [u8; 32],
        worker_id: WorkerId,
        expires_at: SystemTime,
    ) -> Result<(), StoreError> {
        let mut state = self.state();
        let now = SystemTime::now();
        state.tokens.retain(|_, (_, expires)| now < *expires);
        state.tokens.insert(token_hash, (worker_id, expires_at));
        Ok(())
    }

    async fn token(
        &self,
        token_hash: [u8; 32],
        now: SystemTime,
    ) -> Result<Option<(WorkerId, SystemTime)>, StoreError> {
        Ok(self
            .state()
            .tokens
            .get(&token_hash)
            .copied()
            .filter(|(_, expires)| now < *expires))
    }

    async fn connected(
        &self,
        worker_id: WorkerId,
        connection: Connection,
    ) -> Result<(), StoreError> {
        let mut state = self.state();
        let worker = state
            .workers
            .get_mut(&worker_id)
            .ok_or_else(|| StoreError::Backend(format!("no worker {worker_id}")))?;
        worker.liveness = Liveness {
            status: WorkerStatus::Online,
            connection_id: Some(connection.connection_id),
            gateway_replica: Some(connection.gateway_replica),
            connected_at: Some(connection.at),
            last_seen_at: Some(connection.at),
            disconnected_at: None,
            worker_version: Some(connection.worker_version),
        };
        Ok(())
    }

    async fn heartbeat(
        &self,
        worker_id: WorkerId,
        connection_id: Uuid,
        now: SystemTime,
    ) -> Result<Presence, StoreError> {
        let mut state = self.state();
        let Some(worker) = state.workers.get_mut(&worker_id) else {
            return Ok(Presence::Unknown);
        };
        if worker.revoked_at.is_some() {
            return Ok(Presence::Revoked);
        }
        if worker.liveness.connection_id != Some(connection_id) {
            return Ok(Presence::Replaced);
        }
        worker.liveness.status = WorkerStatus::Online;
        worker.liveness.last_seen_at = Some(now);
        Ok(Presence::Current)
    }

    async fn disconnected(
        &self,
        worker_id: WorkerId,
        connection_id: Uuid,
        now: SystemTime,
    ) -> Result<(), StoreError> {
        let mut state = self.state();
        if let Some(worker) = state.workers.get_mut(&worker_id)
            && worker.liveness.connection_id == Some(connection_id)
        {
            worker.liveness.status = WorkerStatus::Offline;
            worker.liveness.disconnected_at = Some(now);
        }
        Ok(())
    }
}
