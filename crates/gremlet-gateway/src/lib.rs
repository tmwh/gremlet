//! The worker WebSocket endpoint, event ingest, and blob intake.
//!
//! This crate is the `gateway` role of docs/architecture.md section 2.2. It
//! serves the worker protocol of section 4: registration by pairing code,
//! challenge-and-response authentication, and the WebSocket session with
//! liveness. Everything it persists goes through [`WorkerStore`].

mod credentials;
mod http;
mod session;
pub mod store;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use axum::Router;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use gremlet_ops as _;

pub use credentials::{display_code, fingerprint, normalize_code};
pub use store::{
    ConfirmError, MemoryStore, StoreError, Worker, WorkerId, WorkerPlacement, WorkerStatus,
    WorkerStore,
};

/// How the gateway behaves. [`GatewayConfig::new`] gives the values of
/// section 4; tests shorten the intervals.
#[derive(Clone, Debug)]
pub struct GatewayConfig {
    /// This platform instance's id, bound into every authentication signature.
    pub instance_id: String,
    /// The origin members open, for the confirmation URL shown with a code.
    pub public_url: String,
    /// This replica's name, recorded with each connection.
    pub replica_id: String,
    /// How long a pairing code is accepted.
    pub pairing_ttl: Duration,
    /// How long a pairing long poll waits before answering "pending".
    pub pairing_poll_timeout: Duration,
    /// How often a long poll looks at the store.
    pub pairing_poll_interval: Duration,
    /// How long an authentication nonce is valid.
    pub challenge_ttl: Duration,
    /// How long an access token is valid.
    pub token_ttl: Duration,
    /// How long before expiry a connected worker gets a fresh token.
    pub token_refresh_before: Duration,
    /// How long a new connection may take to send Hello.
    pub hello_timeout: Duration,
    /// How often workers send Heartbeat, announced in Welcome.
    pub heartbeat_interval: Duration,
    /// Silence after which a connection is closed and the worker is offline.
    pub offline_after: Duration,
    /// The largest WebSocket message accepted.
    pub max_frame_bytes: u32,
    /// The oldest worker version the platform serves.
    pub min_worker_version: String,
    /// The version workers should run.
    pub recommended_worker_version: String,
    /// Where a worker that must upgrade downloads a compatible version.
    pub upgrade_url: String,
}

impl GatewayConfig {
    /// The values of docs/architecture.md section 4 for one instance.
    pub fn new(instance_id: impl Into<String>, public_url: impl Into<String>) -> Self {
        let version = env!("CARGO_PKG_VERSION").to_owned();
        Self {
            instance_id: instance_id.into(),
            public_url: public_url.into().trim_end_matches('/').to_owned(),
            replica_id: format!("gateway-{}", Uuid::now_v7()),
            pairing_ttl: Duration::from_secs(10 * 60),
            pairing_poll_timeout: Duration::from_secs(30),
            pairing_poll_interval: Duration::from_millis(500),
            challenge_ttl: Duration::from_secs(30),
            token_ttl: Duration::from_secs(10 * 60),
            token_refresh_before: Duration::from_secs(2 * 60),
            hello_timeout: Duration::from_secs(10),
            heartbeat_interval: Duration::from_secs(15),
            offline_after: Duration::from_secs(45),
            max_frame_bytes: 4 * 1024 * 1024,
            min_worker_version: version.clone(),
            recommended_worker_version: version,
            upgrade_url: "https://github.com/tmwh/gremlet/releases".to_owned(),
        }
    }
}

/// The gateway role. Cheap to clone; every clone is the same gateway.
#[derive(Clone)]
pub struct Gateway {
    inner: Arc<Inner>,
}

struct Inner {
    config: GatewayConfig,
    store: Arc<dyn WorkerStore>,
    shutdown: CancellationToken,
    connections: Mutex<HashMap<WorkerId, (Uuid, CancellationToken)>>,
}

impl Gateway {
    /// A gateway over `store`.
    pub fn new(config: GatewayConfig, store: Arc<dyn WorkerStore>) -> Self {
        Self {
            inner: Arc::new(Inner {
                config,
                store,
                shutdown: CancellationToken::new(),
                connections: Mutex::new(HashMap::new()),
            }),
        }
    }

    /// The routes of the worker protocol under /worker/v1.
    pub fn router(&self) -> Router {
        http::router(self.clone())
    }

    /// The configuration.
    pub fn config(&self) -> &GatewayConfig {
        &self.inner.config
    }

    /// The store.
    pub fn store(&self) -> &Arc<dyn WorkerStore> {
        &self.inner.store
    }

    /// Confirm a pairing code as a member would, creating the worker. The
    /// member-facing operation that calls this, with its permission check, is
    /// part of the API role.
    pub async fn confirm_pairing(
        &self,
        code: &str,
        placement: WorkerPlacement,
    ) -> Result<Worker, ConfirmError> {
        self.inner
            .store
            .confirm_pairing(&normalize_code(code), placement, SystemTime::now())
            .await
    }

    /// Revoke a worker (WRK-3). Its connection is closed with `revoked` at its
    /// next heartbeat, and it is never accepted again. False when it does not
    /// exist.
    pub async fn revoke_worker(&self, id: WorkerId) -> Result<bool, StoreError> {
        self.inner.store.revoke_worker(id, SystemTime::now()).await
    }

    /// Stop in an orderly way: refuse new connections, close every open one
    /// with `going_away`, and mark those workers offline. Their workers
    /// reconnect to another replica.
    pub fn shutdown(&self) {
        self.inner.shutdown.cancel();
    }

    fn shutting_down(&self) -> bool {
        self.inner.shutdown.is_cancelled()
    }

    fn connections(&self) -> MutexGuard<'_, HashMap<WorkerId, (Uuid, CancellationToken)>> {
        self.inner
            .connections
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Register a connection on this replica, replacing (and cancelling) an
    /// older connection of the same worker.
    fn register(&self, worker_id: WorkerId, connection_id: Uuid) -> CancellationToken {
        let token = CancellationToken::new();
        if let Some((_, older)) = self
            .connections()
            .insert(worker_id, (connection_id, token.clone()))
        {
            older.cancel();
        }
        token
    }

    fn unregister(&self, worker_id: WorkerId, connection_id: Uuid) {
        let mut connections = self.connections();
        if connections
            .get(&worker_id)
            .is_some_and(|(current, _)| *current == connection_id)
        {
            connections.remove(&worker_id);
        }
    }
}
