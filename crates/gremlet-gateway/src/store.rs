//! [`MemoryStore`]: the gateway's store kept in memory, for tests and for
//! running the gateway without Postgres. The Postgres store is gremlet-db's
//! implementation of the same trait.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use async_trait::async_trait;
use uuid::Uuid;

use gremlet_core::id::{OrganizationId, TerminalId, WorkerId};
use gremlet_core::model::WorkerAvailability;
use gremlet_core::worker::{
    AccountReport, Capabilities, ConfirmedPairing, Connection, Enrollment, NewPairing, Pairing,
    Presence, Registration, RepositoryHolding, SignInTerminal, StoreError, WorkerCredential,
    WorkerStore,
};

/// Why a pairing code could not be confirmed.
#[derive(Debug, thiserror::Error)]
pub enum ConfirmError {
    /// No open pairing has this code: it was never issued or was already used.
    #[error("no open pairing has this code")]
    UnknownCode,
    /// The pairing expired before it was confirmed.
    #[error("the pairing code expired")]
    Expired,
}

/// Whether a worker is connected, and since when.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Liveness {
    /// Holding a connection to a gateway replica.
    pub online: bool,
    /// The current or last connection.
    pub connection_id: Option<Uuid>,
    /// When the current or last connection was established.
    pub connected_at: Option<SystemTime>,
    /// When the worker was last heard from.
    pub last_seen_at: Option<SystemTime>,
    /// The worker binary's version at the last connection.
    pub worker_version: Option<String>,
    /// Whether the worker takes new runs, as it last said.
    pub availability: Option<WorkerAvailability>,
    /// The minor of the protocol version the last connection negotiated.
    pub protocol_minor: Option<u32>,
}

/// An enrollment token in a [`MemoryStore`].
#[derive(Clone, Debug)]
struct EnrollmentToken {
    organization_id: OrganizationId,
    max_uses: u32,
    uses: u32,
    expires_at: SystemTime,
    revoked: bool,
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
    credentials: HashMap<WorkerId, WorkerCredential>,
    liveness: HashMap<WorkerId, Liveness>,
    challenges: HashMap<(WorkerId, [u8; 32]), SystemTime>,
    tokens: HashMap<[u8; 32], (WorkerId, SystemTime)>,
    enrollment_tokens: HashMap<[u8; 32], EnrollmentToken>,
    repositories: HashMap<WorkerId, Vec<RepositoryHolding>>,
    accounts: HashMap<WorkerId, Vec<AccountReport>>,
    capabilities: HashMap<WorkerId, Capabilities>,
    sign_in_terminals: HashMap<TerminalId, (SignInTerminal, [u8; 32], SystemTime)>,
}

impl MemoryStore {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    fn state(&self) -> MutexGuard<'_, MemoryState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Confirm an open pairing by its code (without separators) and create the
    /// worker in `organization_id`, as the member-facing operation does on
    /// Postgres.
    pub fn confirm_pairing(
        &self,
        code: &str,
        organization_id: OrganizationId,
        now: SystemTime,
    ) -> Result<WorkerCredential, ConfirmError> {
        let mut state = self.state();
        let pairing = state
            .pairings
            .values_mut()
            .find(|p| p.pairing.code == code && p.confirmed.is_none())
            .ok_or(ConfirmError::UnknownCode)?;
        if now >= pairing.pairing.expires_at {
            return Err(ConfirmError::Expired);
        }
        let credential = WorkerCredential {
            worker_id: WorkerId::new(),
            organization_id,
            public_key: pairing.pairing.registration.public_key,
            revoked_at: None,
            shared: false,
            owner_deactivated: false,
        };
        pairing.confirmed = Some(ConfirmedPairing {
            worker_id: credential.worker_id,
            organization_id,
        });
        state
            .credentials
            .insert(credential.worker_id, credential.clone());
        state
            .liveness
            .insert(credential.worker_id, Liveness::default());
        Ok(credential)
    }

    /// Revoke a worker. False when it does not exist.
    pub fn revoke_worker(&self, id: WorkerId, now: SystemTime) -> bool {
        let mut state = self.state();
        let Some(credential) = state.credentials.get_mut(&id) else {
            return false;
        };
        credential.revoked_at.get_or_insert(now);
        state.tokens.retain(|_, (worker_id, _)| *worker_id != id);
        true
    }

    /// Create an enrollment token for `organization_id`, stored by its SHA-256,
    /// as the member-facing operation does on Postgres. Returns the token.
    pub fn add_enrollment_token(
        &self,
        organization_id: OrganizationId,
        max_uses: u32,
        expires_at: SystemTime,
    ) -> String {
        let token = gremlet_core::worker::enrollment_token(
            organization_id,
            &crate::credentials::new_secret(""),
        );
        self.state().enrollment_tokens.insert(
            crate::credentials::sha256(token.as_bytes()),
            EnrollmentToken {
                organization_id,
                max_uses,
                uses: 0,
                expires_at,
                revoked: false,
            },
        );
        token
    }

    /// Revoke an enrollment token. False when it does not exist.
    pub fn revoke_enrollment_token(&self, token: &str) -> bool {
        self.state()
            .enrollment_tokens
            .get_mut(&crate::credentials::sha256(token.as_bytes()))
            .map(|token| token.revoked = true)
            .is_some()
    }

    /// The repositories a worker reported holding.
    pub fn repositories(&self, id: WorkerId) -> Vec<RepositoryHolding> {
        self.state()
            .repositories
            .get(&id)
            .cloned()
            .unwrap_or_default()
    }

    /// A worker's connection state.
    /// The account homes a worker last reported.
    pub fn accounts(&self, id: WorkerId) -> Vec<AccountReport> {
        self.state().accounts.get(&id).cloned().unwrap_or_default()
    }

    /// What the worker last reported it can run.
    pub fn capabilities(&self, id: WorkerId) -> Capabilities {
        self.state()
            .capabilities
            .get(&id)
            .cloned()
            .unwrap_or_default()
    }

    /// Add a sign-in terminal whose ticket hashes to `ticket_hash`, usable once until
    /// `expires_at`, as the account operation does in the database.
    pub fn add_sign_in_terminal(
        &self,
        terminal: SignInTerminal,
        ticket_hash: [u8; 32],
        expires_at: SystemTime,
    ) {
        self.state()
            .sign_in_terminals
            .insert(terminal.terminal_id, (terminal, ticket_hash, expires_at));
    }

    pub fn liveness(&self, id: WorkerId) -> Option<Liveness> {
        self.state().liveness.get(&id).cloned()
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

    async fn enroll(
        &self,
        organization_id: OrganizationId,
        token_hash: [u8; 32],
        worker_id: WorkerId,
        registration: Registration,
        now: SystemTime,
    ) -> Result<Enrollment, StoreError> {
        let mut state = self.state();
        if state
            .credentials
            .values()
            .any(|c| c.public_key == registration.public_key)
        {
            return Ok(Enrollment::KeyTaken);
        }
        let Some(token) = state.enrollment_tokens.get_mut(&token_hash).filter(|t| {
            t.organization_id == organization_id
                && !t.revoked
                && now < t.expires_at
                && t.uses < t.max_uses
        }) else {
            return Ok(Enrollment::Refused);
        };
        token.uses += 1;
        state.credentials.insert(
            worker_id,
            WorkerCredential {
                worker_id,
                organization_id,
                public_key: registration.public_key,
                revoked_at: None,
                shared: true,
                owner_deactivated: false,
            },
        );
        state.liveness.insert(worker_id, Liveness::default());
        Ok(Enrollment::Enrolled(ConfirmedPairing {
            worker_id,
            organization_id,
        }))
    }

    async fn credential(
        &self,
        worker_id: WorkerId,
    ) -> Result<Option<WorkerCredential>, StoreError> {
        Ok(self.state().credentials.get(&worker_id).cloned())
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
        worker: &WorkerCredential,
        connection: Connection,
    ) -> Result<(), StoreError> {
        self.state().liveness.insert(
            worker.worker_id,
            Liveness {
                online: true,
                connection_id: Some(connection.connection_id),
                connected_at: Some(connection.at),
                last_seen_at: Some(connection.at),
                worker_version: Some(connection.worker_version),
                availability: Some(connection.availability),
                protocol_minor: Some(connection.protocol_minor),
            },
        );
        Ok(())
    }

    async fn heartbeat(
        &self,
        worker: &WorkerCredential,
        connection_id: Uuid,
        now: SystemTime,
    ) -> Result<Presence, StoreError> {
        let mut state = self.state();
        match state.credentials.get(&worker.worker_id) {
            None => return Ok(Presence::Unknown),
            Some(credential) if credential.revoked_at.is_some() => return Ok(Presence::Revoked),
            Some(_) => {}
        }
        let liveness = state.liveness.entry(worker.worker_id).or_default();
        if liveness.connection_id != Some(connection_id) {
            return Ok(Presence::Replaced);
        }
        liveness.online = true;
        liveness.last_seen_at = Some(now);
        Ok(Presence::Current)
    }

    async fn set_repositories(
        &self,
        worker: &WorkerCredential,
        connection_id: Uuid,
        holdings: Vec<RepositoryHolding>,
        _now: SystemTime,
    ) -> Result<Presence, StoreError> {
        let mut state = self.state();
        match state.credentials.get(&worker.worker_id) {
            None => return Ok(Presence::Unknown),
            Some(credential) if credential.revoked_at.is_some() => return Ok(Presence::Revoked),
            Some(_) => {}
        }
        if state
            .liveness
            .get(&worker.worker_id)
            .and_then(|l| l.connection_id)
            != Some(connection_id)
        {
            return Ok(Presence::Replaced);
        }
        state.repositories.insert(worker.worker_id, holdings);
        Ok(Presence::Current)
    }

    async fn set_accounts(
        &self,
        worker: &WorkerCredential,
        connection_id: Uuid,
        accounts: Vec<AccountReport>,
        _now: SystemTime,
    ) -> Result<Presence, StoreError> {
        let mut state = self.state();
        match state.credentials.get(&worker.worker_id) {
            None => return Ok(Presence::Unknown),
            Some(credential) if credential.revoked_at.is_some() => return Ok(Presence::Revoked),
            Some(_) => {}
        }
        if state
            .liveness
            .get(&worker.worker_id)
            .and_then(|l| l.connection_id)
            != Some(connection_id)
        {
            return Ok(Presence::Replaced);
        }
        state.accounts.insert(worker.worker_id, accounts);
        Ok(Presence::Current)
    }

    async fn set_capabilities(
        &self,
        worker: &WorkerCredential,
        connection_id: Uuid,
        capabilities: Capabilities,
        _now: SystemTime,
    ) -> Result<Presence, StoreError> {
        let mut state = self.state();
        match state.credentials.get(&worker.worker_id) {
            None => return Ok(Presence::Unknown),
            Some(credential) if credential.revoked_at.is_some() => return Ok(Presence::Revoked),
            Some(_) => {}
        }
        if state
            .liveness
            .get(&worker.worker_id)
            .and_then(|l| l.connection_id)
            != Some(connection_id)
        {
            return Ok(Presence::Replaced);
        }
        state.capabilities.insert(worker.worker_id, capabilities);
        Ok(Presence::Current)
    }

    async fn open_sign_in_terminal(
        &self,
        organization_id: OrganizationId,
        terminal_id: TerminalId,
        ticket_hash: [u8; 32],
        now: SystemTime,
    ) -> Result<Option<SignInTerminal>, StoreError> {
        let mut state = self.state();
        let usable = state.sign_in_terminals.get(&terminal_id).is_some_and(
            |(terminal, hash, expires_at)| {
                terminal.organization_id == organization_id
                    && *hash == ticket_hash
                    && now < *expires_at
            },
        );
        Ok(usable
            .then(|| state.sign_in_terminals.remove(&terminal_id))
            .flatten()
            .map(|(terminal, _, _)| terminal))
    }

    async fn set_availability(
        &self,
        worker: &WorkerCredential,
        connection_id: Uuid,
        availability: WorkerAvailability,
    ) -> Result<Presence, StoreError> {
        let mut state = self.state();
        match state.credentials.get(&worker.worker_id) {
            None => return Ok(Presence::Unknown),
            Some(credential) if credential.revoked_at.is_some() => return Ok(Presence::Revoked),
            Some(_) => {}
        }
        let liveness = state.liveness.entry(worker.worker_id).or_default();
        if liveness.connection_id != Some(connection_id) {
            return Ok(Presence::Replaced);
        }
        liveness.availability = Some(availability);
        Ok(Presence::Current)
    }

    async fn disconnected(
        &self,
        worker: &WorkerCredential,
        connection_id: Uuid,
        _now: SystemTime,
    ) -> Result<(), StoreError> {
        if let Some(liveness) = self.state().liveness.get_mut(&worker.worker_id)
            && liveness.connection_id == Some(connection_id)
        {
            liveness.online = false;
        }
        Ok(())
    }
}
