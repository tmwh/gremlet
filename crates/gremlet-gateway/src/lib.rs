//! The worker WebSocket endpoint, event ingest, and blob intake.
//!
//! This crate is the `gateway` role of docs/architecture.md section 2.2. It
//! serves the worker protocol of section 4: registration by pairing code,
//! challenge-and-response authentication, and the WebSocket session with
//! liveness. Everything it persists goes through [`WorkerStore`].

mod blobs;
mod changes;
mod credentials;
mod drive;
mod http;
mod runs;
mod session;
mod sessions;
pub mod store;
mod terminal;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use axum::Router;
use axum::extract::ws::WebSocket;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use gremlet_core::id::WorkerId;
use gremlet_ops::Platform;
use gremlet_ops::{BlobService, SessionService};
use gremlet_proto::v1::{TerminalOutput, platform_frame};

pub use credentials::{display_code, fingerprint, normalize_code};
pub use gremlet_core::worker::WorkerStore;
pub use store::{ConfirmError, Liveness, MemoryStore};
pub use terminal::TERMINAL_PROTOCOL;

/// How the gateway behaves. [`GatewayConfig::new`] gives the values of
/// section 4; tests shorten the intervals.
#[derive(Clone, Debug)]
pub struct GatewayConfig {
    /// This platform instance's id, bound into every authentication signature.
    pub instance_id: String,
    /// The origin members open, for the confirmation URL shown with a code.
    /// None: the origin the worker's request came to, from its `Host` and
    /// `X-Forwarded-Proto` headers.
    pub public_url: Option<String>,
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
    /// How often a connection looks at its worker's outbox even without a notification:
    /// commands queued on another replica reach the worker within this interval.
    pub command_poll_interval: Duration,
    /// The largest WebSocket message accepted.
    pub max_frame_bytes: u32,
    /// The oldest worker version the platform serves.
    pub min_worker_version: String,
    /// The version workers should run.
    pub recommended_worker_version: String,
    /// Where a worker that must upgrade downloads a compatible version.
    pub upgrade_url: String,
    /// How many uploads one worker may have in progress on this replica at once; past it an
    /// upload is answered as busy, to try again.
    pub max_uploads_per_worker: usize,
    /// How many uploads this replica takes at once, across workers; past it an upload is
    /// answered as busy. An upload holds one database connection while it stores its content, so
    /// keep this below the size of the database pool.
    pub max_uploads: usize,
    /// How long an upload's whole body may take to arrive once it has its slot; past it the slot
    /// is released and the upload is answered 408. Enough for the largest upload on a slow uplink.
    pub upload_read_timeout: Duration,
}

impl GatewayConfig {
    /// The values of docs/architecture.md section 4 for one instance.
    pub fn new(instance_id: impl Into<String>, public_url: Option<String>) -> Self {
        let version = env!("CARGO_PKG_VERSION").to_owned();
        Self {
            instance_id: instance_id.into(),
            public_url: public_url.map(|url| url.trim_end_matches('/').to_owned()),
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
            command_poll_interval: Duration::from_secs(2),
            max_frame_bytes: 4 * 1024 * 1024,
            min_worker_version: version.clone(),
            recommended_worker_version: version,
            upgrade_url: "https://github.com/tmwh/gremlet/releases".to_owned(),
            max_uploads_per_worker: 4,
            max_uploads: 5,
            upload_read_timeout: Duration::from_secs(120),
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
    blobs: Option<BlobService>,
    runs: OnceLock<Arc<Platform>>,
    sessions: Option<SessionService>,
    shutdown: CancellationToken,
    connections: Mutex<HashMap<WorkerId, LiveConnection>>,
    /// The sign-in terminals relayed through this replica, by terminal id: the worker that
    /// runs each one and where its output goes.
    terminals: Mutex<HashMap<String, (WorkerId, mpsc::UnboundedSender<TerminalOutput>)>>,
    /// The workspace terminals relayed through this replica, by terminal id: where a client
    /// that attaches or reattaches is handed to the terminal's relay.
    attachers: Mutex<HashMap<String, mpsc::UnboundedSender<WebSocket>>>,
    /// How many uploads each worker has in progress on this replica.
    uploads: Mutex<HashMap<WorkerId, usize>>,
}

/// One of a worker's uploads in progress, counted until it is dropped.
pub(crate) struct UploadSlot {
    gateway: Gateway,
    worker: WorkerId,
}

impl Drop for UploadSlot {
    fn drop(&mut self) {
        let mut uploads = self.gateway.uploads();
        if let Some(count) = uploads.get_mut(&self.worker) {
            *count -= 1;
            if *count == 0 {
                uploads.remove(&self.worker);
            }
        }
    }
}

/// A worker's connection to this replica.
struct LiveConnection {
    id: Uuid,
    replaced: CancellationToken,
    /// Frames for the session to send to the worker.
    frames: mpsc::UnboundedSender<platform_frame::Frame>,
}

impl Gateway {
    /// A gateway over `store`.
    pub fn new(config: GatewayConfig, store: Arc<dyn WorkerStore>) -> Self {
        Self::build(config, store, None, None)
    }

    /// A gateway with authenticated bulk transfers.
    pub fn with_blobs(
        config: GatewayConfig,
        store: Arc<dyn WorkerStore>,
        blobs: BlobService,
    ) -> Self {
        Self::build(config, store, Some(blobs), None)
    }

    /// A gateway with bulk transfers, session manifests, and workspace checkpoints, whose
    /// downloads the session layer authorizes.
    pub fn with_sessions(
        config: GatewayConfig,
        store: Arc<dyn WorkerStore>,
        sessions: SessionService,
    ) -> Self {
        Self::build(
            config,
            store,
            Some(sessions.blobs().clone()),
            Some(sessions),
        )
    }

    fn build(
        config: GatewayConfig,
        store: Arc<dyn WorkerStore>,
        blobs: Option<BlobService>,
        sessions: Option<SessionService>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                config,
                store,
                blobs,
                runs: OnceLock::new(),
                sessions,
                shutdown: CancellationToken::new(),
                connections: Mutex::new(HashMap::new()),
                terminals: Mutex::new(HashMap::new()),
                attachers: Mutex::new(HashMap::new()),
                uploads: Mutex::new(HashMap::new()),
            }),
        }
    }

    /// Serve run frames for `platform`: the assignments and other commands of its run outbox
    /// go to workers, and what workers report about their attempts is stored by it and reported
    /// to its orchestrator. Without it the gateway answers run frames as unsupported.
    #[must_use]
    pub fn with_runs(self, platform: Arc<Platform>) -> Self {
        let _ = self.inner.runs.set(platform);
        self
    }

    pub(crate) fn runs(&self) -> Option<&Arc<Platform>> {
        self.inner.runs.get()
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

    /// Stop in an orderly way: refuse new connections, close every open one
    /// with `going_away`, and mark those workers offline. Their workers
    /// reconnect to another replica.
    pub fn shutdown(&self) {
        self.inner.shutdown.cancel();
    }

    fn shutting_down(&self) -> bool {
        self.inner.shutdown.is_cancelled()
    }

    fn connections(&self) -> MutexGuard<'_, HashMap<WorkerId, LiveConnection>> {
        self.inner
            .connections
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn terminals(
        &self,
    ) -> MutexGuard<'_, HashMap<String, (WorkerId, mpsc::UnboundedSender<TerminalOutput>)>> {
        self.inner
            .terminals
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn uploads(&self) -> MutexGuard<'_, HashMap<WorkerId, usize>> {
        self.inner
            .uploads
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// A slot for one more of `worker`'s uploads, or None while it has as many in progress as
    /// [`GatewayConfig::max_uploads_per_worker`] or this replica as many as
    /// [`GatewayConfig::max_uploads`]. A worker that already holds a slot never takes the last
    /// free one, which is kept for a worker holding none: a worker with many uploads cannot keep
    /// a worker with one waiting, since that one wins every slot it frees.
    pub(crate) fn upload_slot(&self, worker: WorkerId) -> Option<UploadSlot> {
        let mut uploads = self.uploads();
        let free = self
            .inner
            .config
            .max_uploads
            .saturating_sub(uploads.values().sum::<usize>());
        let held = uploads.get(&worker).copied().unwrap_or(0);
        let kept_free = usize::from(held > 0);
        if free <= kept_free || held >= self.inner.config.max_uploads_per_worker {
            return None;
        }
        *uploads.entry(worker).or_default() += 1;
        Some(UploadSlot {
            gateway: self.clone(),
            worker,
        })
    }

    fn attachers(&self) -> MutexGuard<'_, HashMap<String, mpsc::UnboundedSender<WebSocket>>> {
        self.inner
            .attachers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Register a connection on this replica, replacing (and cancelling) an
    /// older connection of the same worker. Returns the token cancelled when a
    /// newer connection takes over, and the frames to send on this one.
    fn register(
        &self,
        worker_id: WorkerId,
        connection_id: Uuid,
    ) -> (
        CancellationToken,
        mpsc::UnboundedReceiver<platform_frame::Frame>,
    ) {
        let replaced = CancellationToken::new();
        let (frames, outbound) = mpsc::unbounded_channel();
        let live = LiveConnection {
            id: connection_id,
            replaced: replaced.clone(),
            frames,
        };
        if let Some(older) = self.connections().insert(worker_id, live) {
            older.replaced.cancel();
            self.terminals()
                .retain(|_, (worker, _)| *worker != worker_id);
        }
        (replaced, outbound)
    }

    fn unregister(&self, worker_id: WorkerId, connection_id: Uuid) {
        let mut connections = self.connections();
        if connections
            .get(&worker_id)
            .is_some_and(|live| live.id == connection_id)
        {
            connections.remove(&worker_id);
            self.terminals()
                .retain(|_, (worker, _)| *worker != worker_id);
        }
    }

    /// Send a frame to a worker connected to this replica. False when it is not.
    pub fn send_to_worker(&self, worker_id: WorkerId, frame: platform_frame::Frame) -> bool {
        self.connections()
            .get(&worker_id)
            .is_some_and(|live| live.frames.send(frame).is_ok())
    }

    /// Route a worker's terminal output to the client relaying that terminal. Output for a
    /// terminal this replica does not relay, or from another worker, is dropped.
    fn terminal_output(&self, worker_id: WorkerId, output: TerminalOutput) {
        let mut terminals = self.terminals();
        let Some((worker, client)) = terminals.get(&output.terminal_id) else {
            return;
        };
        if *worker != worker_id {
            return;
        }
        let terminal_id = output.terminal_id.clone();
        let closed = output.closed;
        if client.send(output).is_err() || closed {
            terminals.remove(&terminal_id);
        }
    }
}
