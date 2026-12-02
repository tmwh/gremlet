//! The connection: authenticate, hold the WebSocket, send heartbeats, and
//! reconnect with backoff (sections 4.2, 4.3, and 4.6).

use std::time::{Duration, SystemTime};

use ed25519_dalek::{Signer as _, SigningKey};
use futures_util::{SinkExt as _, StreamExt as _};
use prost::Message as _;
use tokio::net::TcpStream;
use tokio::sync::{mpsc, watch};
use tokio::time::{Instant, MissedTickBehavior, sleep_until, timeout};
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{self, Message};
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream};
use tokio_util::sync::CancellationToken;

use gremlet_core::model::WorkerAvailability;
use gremlet_proto::v1::{
    Availability, AvailabilityState, Close, CloseCode, Hello, Inventory, PlatformFrame,
    TokenRequest, Unsupported, Welcome, WorkerFrame, platform_frame, worker_frame,
};
use gremlet_proto::{
    PLATFORM_FRAME_FIELDS, PROTOCOL_VERSION, auth_message, features, unknown_field,
};
use serde::{Deserialize, Serialize};

use crate::accounts::Accounts;
use crate::api::{Api, ApiError};
use crate::backoff::Backoff;
use crate::control::{Snapshot, Source, WorkerControl};
use crate::inventory;
use crate::run::sync::ApiRemote;
use crate::run::{Supervisor, is_run_frame};
use crate::state::{StateDir, StateError, WorkerState};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// Feature strings this worker offers.
const FEATURES: &[&str] = &[
    features::AVAILABILITY,
    features::WORKSPACE_SHARED,
    features::WORKSPACE_EXISTING,
    features::WORKSPACE_PREFETCH,
];

/// Used until Welcome says otherwise.
const DEFAULT_HEARTBEAT: Duration = Duration::from_secs(15);
const DEFAULT_OFFLINE_AFTER: Duration = Duration::from_secs(45);
const WELCOME_TIMEOUT: Duration = Duration::from_secs(10);
const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;
/// How often the account homes' status is read again and reported (section 10.4).
const ACCOUNTS_EVERY: Duration = Duration::from_secs(5 * 60);

/// How the worker reconnects.
#[derive(Clone, Debug)]
pub struct RunOptions {
    /// The first reconnect delay's ceiling.
    pub reconnect_min: Duration,
    /// The largest reconnect delay.
    pub reconnect_max: Duration,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            reconnect_min: Duration::from_secs(1),
            reconnect_max: Duration::from_secs(60),
        }
    }
}

/// The connection's state, for whoever embeds the worker.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Status {
    /// Authenticating or opening the WebSocket.
    Connecting,
    /// Welcomed by the platform on this connection.
    Connected {
        /// The connection id from Welcome.
        connection_id: String,
    },
    /// Waiting to reconnect.
    Disconnected,
}

/// Why the worker stopped for good.
#[derive(Debug, thiserror::Error)]
pub enum RunError {
    /// The platform revoked this worker. Its key and registration were
    /// deleted; adding the machine again is a new pairing.
    #[error("this worker was revoked by the platform; its key was deleted")]
    Revoked,
    /// The platform does not know this worker.
    #[error("the platform does not know this worker; pair it again")]
    UnknownWorker,
    /// Another process connected as this worker and took over.
    #[error("another process connected as this worker")]
    Replaced,
    /// The state directory has no registration.
    #[error("this machine is not paired; run `gremlet worker pair` first")]
    NotPaired,
    /// Another process (the desktop app or `gremlet worker run`) is running
    /// this worker.
    #[error("another process is already running this worker")]
    AlreadyRunning,
    /// The state could not be read or deleted.
    #[error(transparent)]
    State(#[from] StateError),
    /// The client could not be built.
    #[error(transparent)]
    Api(#[from] ApiError),
}

/// How one connection ended.
enum Ended {
    Shutdown,
    Drained,
    Revoked,
    UnknownWorker,
    Replaced,
    UpgradeRequired,
    Lost { welcomed: bool },
}

/// A paired worker, ready to connect.
pub struct Worker {
    dir: StateDir,
    _lock: std::fs::File,
    state: WorkerState,
    key: SigningKey,
    api: Api,
    options: RunOptions,
    status: watch::Sender<Status>,
    control: WorkerControl,
    supervisor: Option<Supervisor>,
    accounts: Option<Accounts>,
    max_attempts: u32,
}

pub use gremlet_core::worker::DEFAULT_MAX_ATTEMPTS;

impl Worker {
    /// Load the registration and key from `dir`, and take the state
    /// directory's lock: one process runs a worker identity at a time
    /// (section 12.5). The lock is released when the `Worker` is dropped.
    /// Refused when the registration names another platform or instance than
    /// the key is pinned to; a key stored before pinning is pinned to the
    /// registration now.
    pub fn load(dir: StateDir, options: RunOptions) -> Result<Self, RunError> {
        let state = dir.load()?.ok_or(RunError::NotPaired)?;
        let lock = dir.lock()?.ok_or(RunError::AlreadyRunning)?;
        let (key, unpinned) = dir.signing_key(&state)?;
        if unpinned {
            dir.save_key(&state, &key)?;
            tracing::info!(server_url = %state.server_url, "pinned the worker's key to its platform");
        }
        let api = Api::new(&state.server_url)?;
        Ok(Self {
            dir,
            _lock: lock,
            state,
            key,
            api,
            options,
            status: watch::Sender::new(Status::Disconnected),
            control: WorkerControl::default(),
            supervisor: None,
            accounts: None,
            max_attempts: DEFAULT_MAX_ATTEMPTS,
        })
    }

    /// The most attempts this worker runs at once, reported in its inventory; the platform
    /// never assigns more (section 7.4).
    #[must_use]
    pub fn with_max_attempts(mut self, max_attempts: u32) -> Self {
        self.max_attempts = max_attempts;
        self
    }

    async fn inventory(&self) -> Inventory {
        let mut inventory = match &self.accounts {
            Some(accounts) => accounts.inventory().await,
            None => inventory::collect(self.dir.path()),
        };
        inventory.max_attempts = Some(self.max_attempts);
        inventory
    }

    /// Run work: hand the platform's run frames to `supervisor` and send what it reports
    /// (section 2.3). Without one the worker connects and answers run frames with `Unsupported`.
    #[must_use]
    pub fn with_supervisor(mut self, supervisor: Supervisor) -> Self {
        self.supervisor = Some(supervisor);
        self
    }

    /// Report `accounts`' homes in the inventory and open their sign-in terminals when the
    /// platform asks (section 10.4). Without them the worker reports no accounts and answers
    /// terminal frames with `Unsupported`.
    #[must_use]
    pub fn with_accounts(mut self, accounts: Accounts) -> Self {
        self.accounts = Some(accounts);
        self
    }

    /// The registration.
    pub fn state(&self) -> &WorkerState {
        &self.state
    }

    /// Session sync and checkpoints over the worker endpoints, signed with this worker's key
    /// for the platform it is pinned to. Nothing outside the running worker signs.
    pub fn session_remote(&self) -> ApiRemote {
        ApiRemote::signed(self.api.clone(), self.state.clone(), self.key.clone())
    }

    /// Follow the connection's state.
    pub fn status(&self) -> watch::Receiver<Status> {
        self.status.subscribe()
    }

    /// Pause, resume, drain, or stop this worker from the process that runs
    /// it. Other processes use the control socket.
    pub fn control(&self) -> WorkerControl {
        self.control.clone()
    }

    /// The worker's state, as the control socket reports it.
    pub fn snapshot(&self) -> Snapshot {
        self.source().snapshot()
    }

    fn source(&self) -> Source {
        Source {
            state: self.state.clone(),
            status: self.status.subscribe(),
            control: self.control.clone(),
        }
    }

    /// Stay connected until `shutdown` is cancelled, the worker is stopped or
    /// drained through its controls, or the platform ends this worker for
    /// good. While it runs, the worker answers on its control socket.
    pub async fn run(self, shutdown: CancellationToken) -> Result<(), RunError> {
        #[cfg(unix)]
        let _control = match crate::control::serve(&self.dir, self.source()) {
            Ok(server) => Some(server),
            Err(error) => {
                tracing::warn!(%error, "could not open the control socket");
                None
            }
        };
        let quit = shutdown.child_token();
        let stop = self.control.stopped().clone();
        let forward = tokio::spawn({
            let quit = quit.clone();
            async move {
                stop.cancelled().await;
                quit.cancel();
            }
        });
        let result = self.run_until(&quit).await;
        forward.abort();
        result
    }

    async fn run_until(&self, shutdown: &CancellationToken) -> Result<(), RunError> {
        let mut backoff = Backoff::new(self.options.reconnect_min, self.options.reconnect_max);
        let mut availability = self.control.availability();
        loop {
            if self.control.current() == WorkerAvailability::Draining && self.runs_active() == 0 {
                tracing::info!("drained");
                return Ok(());
            }
            self.status.send_replace(Status::Connecting);
            let ended = tokio::select! {
                () = shutdown.cancelled() => Ended::Shutdown,
                ended = self.connect_once(shutdown) => ended,
            };
            self.status.send_replace(Status::Disconnected);
            if let Some(supervisor) = &self.supervisor {
                supervisor.disconnected();
            }
            let delay = match ended {
                Ended::Shutdown => return Ok(()),
                Ended::Drained => {
                    tracing::info!("drained");
                    return Ok(());
                }
                Ended::Revoked => {
                    self.dir.forget()?;
                    return Err(RunError::Revoked);
                }
                Ended::UnknownWorker => return Err(RunError::UnknownWorker),
                Ended::Replaced => return Err(RunError::Replaced),
                Ended::UpgradeRequired => self.options.reconnect_max,
                Ended::Lost { welcomed } => {
                    if welcomed {
                        backoff.reset();
                    }
                    backoff.next_delay()
                }
            };
            tracing::info!(delay_ms = delay.as_millis(), "reconnecting after a delay");
            tokio::select! {
                () = shutdown.cancelled() => return Ok(()),
                _ = availability.wait_for(|a| *a == WorkerAvailability::Draining) => {}
                () = tokio::time::sleep(delay) => {}
            }
        }
    }

    async fn open(&self, token: &str) -> Result<Socket, Ended> {
        let lost = Ended::Lost { welcomed: false };
        let mut request = match self.api.connect_url().into_client_request() {
            Ok(request) => request,
            Err(error) => {
                tracing::error!(%error, "the server URL is not a WebSocket URL");
                return Err(lost);
            }
        };
        let Ok(authorization) = HeaderValue::from_str(&format!("Bearer {token}")) else {
            return Err(lost);
        };
        request.headers_mut().insert("authorization", authorization);
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_FRAME_BYTES))
            .max_frame_size(Some(MAX_FRAME_BYTES));
        let connector = Connector::Rustls(self.api.tls());
        match tokio_tungstenite::connect_async_tls_with_config(
            request,
            Some(config),
            false,
            Some(connector),
        )
        .await
        {
            Ok((socket, _)) => Ok(socket),
            Err(tungstenite::Error::Http(response)) if response.status() == 403 => {
                Err(Ended::Revoked)
            }
            Err(error) => {
                tracing::warn!(%error, "could not open the WebSocket");
                Err(lost)
            }
        }
    }

    async fn connect_once(&self, shutdown: &CancellationToken) -> Ended {
        let mut availability = self.control.availability();
        let hello = Hello {
            worker_id: self.state.worker_id.clone(),
            protocol: Some(PROTOCOL_VERSION),
            worker_version: crate::VERSION.to_owned(),
            features: FEATURES
                .iter()
                .copied()
                .chain(
                    self.supervisor
                        .as_ref()
                        .filter(|s| s.runs_in_containers())
                        .map(|_| features::RUNTIME_CONTAINER),
                )
                .chain(
                    self.supervisor
                        .as_ref()
                        .filter(|s| s.runs_in_containers())
                        .map(|_| features::WORKSPACE_CLONE),
                )
                .chain(
                    self.accounts
                        .as_ref()
                        .filter(|a| a.opens_workspace_terminals())
                        .map(|_| features::TERMINAL),
                )
                .map(str::to_owned)
                .collect(),
            inventory: Some(self.inventory().await),
            runs: self
                .supervisor
                .as_ref()
                .map(Supervisor::resumes)
                .unwrap_or_default(),
            availability: availability_state(*availability.borrow_and_update()).into(),
        };
        let token = match authenticate(&self.api, &self.state, &self.key).await {
            Ok(token) => token,
            Err(ApiError::Status { status: 403, .. }) => return Ended::Revoked,
            Err(ApiError::Status { status: 404, .. }) => return Ended::UnknownWorker,
            Err(error) => {
                tracing::warn!(%error, "could not authenticate");
                return Ended::Lost { welcomed: false };
            }
        };
        let mut socket = match self.open(&token).await {
            Ok(socket) => socket,
            Err(ended) => return ended,
        };
        if send(&mut socket, worker_frame::Frame::Hello(hello))
            .await
            .is_err()
        {
            return Ended::Lost { welcomed: false };
        }
        let welcome = match timeout(WELCOME_TIMEOUT, next_frame(&mut socket)).await {
            Ok(Some(platform_frame::Frame::Welcome(welcome))) => welcome,
            Ok(Some(platform_frame::Frame::Close(close))) => return closed(&close),
            _ => {
                tracing::warn!("the platform did not answer Hello with Welcome");
                return Ended::Lost { welcomed: false };
            }
        };
        tracing::info!(
            worker_id = %self.state.worker_id,
            connection_id = %welcome.connection_id,
            "connected"
        );
        self.status.send_replace(Status::Connected {
            connection_id: welcome.connection_id.clone(),
        });
        let outbound = self.supervisor.as_ref().map(|s| s.connected(&welcome));
        let account_frames = self.accounts.as_ref().map(Accounts::connected);
        let ended = self
            .serve(
                &mut socket,
                &welcome,
                availability,
                outbound,
                account_frames,
                shutdown,
            )
            .await;
        if let Some(accounts) = &self.accounts {
            accounts.disconnected();
        }
        ended
    }

    fn runs_active(&self) -> usize {
        self.supervisor.as_ref().map_or(0, Supervisor::active)
    }

    async fn serve(
        &self,
        socket: &mut Socket,
        welcome: &Welcome,
        mut availability: watch::Receiver<WorkerAvailability>,
        mut outbound: Option<mpsc::Receiver<worker_frame::Frame>>,
        mut account_frames: Option<mpsc::Receiver<worker_frame::Frame>>,
        shutdown: &CancellationToken,
    ) -> Ended {
        let mut accounts_check =
            tokio::time::interval_at(Instant::now() + ACCOUNTS_EVERY, ACCOUNTS_EVERY);
        accounts_check.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let lost = Ended::Lost { welcomed: true };
        let limits = welcome.limits.unwrap_or_default();
        let heartbeat_every = limits
            .heartbeat_interval
            .and_then(|d| Duration::try_from(d).ok())
            .filter(|d| !d.is_zero())
            .unwrap_or(DEFAULT_HEARTBEAT);
        let offline_after = limits
            .offline_after
            .and_then(|d| Duration::try_from(d).ok())
            .filter(|d| !d.is_zero())
            .unwrap_or(DEFAULT_OFFLINE_AFTER);
        let mut heartbeat = tokio::time::interval(heartbeat_every);
        heartbeat.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let (beats_tx, mut beats) = mpsc::channel(1);
        let mut beat_pending = false;
        let mut last_heard = Instant::now();
        let reports_availability = welcome
            .features
            .iter()
            .any(|feature| feature == features::AVAILABILITY);
        let mut draining = *availability.borrow() == WorkerAvailability::Draining;
        if let Some(supervisor) = &self.supervisor {
            supervisor.set_accepting(*availability.borrow() == WorkerAvailability::Accepting);
        }
        if draining && self.runs_active() == 0 {
            close(socket, "the worker drained").await;
            return Ended::Drained;
        }
        loop {
            let idle = async {
                match &self.supervisor {
                    Some(supervisor) => supervisor.idle().await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                () = idle, if draining => {
                    close(socket, "the worker drained").await;
                    return Ended::Drained;
                }
                Some(frame) = async {
                    match outbound.as_mut() {
                        Some(outbound) => outbound.recv().await,
                        None => std::future::pending().await,
                    }
                } => {
                    if send(socket, frame).await.is_err() {
                        return lost;
                    }
                }
                Some(frame) = async {
                    match account_frames.as_mut() {
                        Some(frames) => frames.recv().await,
                        None => std::future::pending().await,
                    }
                } => {
                    if send(socket, frame).await.is_err() {
                        return lost;
                    }
                }
                _ = accounts_check.tick(), if self.accounts.is_some() => {
                    let frame = worker_frame::Frame::Inventory(self.inventory().await);
                    if send(socket, frame).await.is_err() {
                        return lost;
                    }
                }
                () = shutdown.cancelled() => {
                    close(socket, "the worker is stopping").await;
                    return Ended::Shutdown;
                }
                Ok(()) = availability.changed() => {
                    let state = *availability.borrow_and_update();
                    tracing::info!(availability = state.as_str(), "availability changed");
                    if reports_availability {
                        let frame = Availability { state: availability_state(state).into() };
                        if send(socket, worker_frame::Frame::Availability(frame)).await.is_err() {
                            return lost;
                        }
                    }
                    if let Some(supervisor) = &self.supervisor {
                        supervisor.set_accepting(state == WorkerAvailability::Accepting);
                    }
                    if state == WorkerAvailability::Draining {
                        draining = true;
                        if self.runs_active() == 0 {
                            close(socket, "the worker drained").await;
                            return Ended::Drained;
                        }
                    }
                }
                _ = heartbeat.tick() => {
                    if socket.send(Message::Ping(Vec::new().into())).await.is_err() {
                        return lost;
                    }
                    if !beat_pending {
                        beat_pending = true;
                        let (dir, supervisor, beats_tx) =
                            (self.dir.path().to_path_buf(), self.supervisor.clone(), beats_tx.clone());
                        tokio::spawn(async move {
                            let mut beat = inventory::heartbeat(&dir);
                            if let Some(supervisor) = supervisor {
                                let report = supervisor.report().await;
                                beat.repositories = report.repositories;
                                beat.projects = report.projects;
                            }
                            let _ = beats_tx.send(beat).await;
                        });
                    }
                }
                Some(beat) = beats.recv() => {
                    beat_pending = false;
                    if send(socket, worker_frame::Frame::Heartbeat(beat)).await.is_err() {
                        return lost;
                    }
                }
                () = sleep_until(last_heard + offline_after) => {
                    tracing::warn!("nothing heard from the platform within the offline limit");
                    return lost;
                }
                message = socket.next() => {
                    let bytes = match message {
                        None | Some(Err(_)) | Some(Ok(Message::Close(_))) => return lost,
                        Some(Ok(Message::Binary(bytes))) => bytes,
                        Some(Ok(_)) => {
                            last_heard = Instant::now();
                            continue;
                        }
                    };
                    last_heard = Instant::now();
                    if let Some(ended) = self.handle(socket, &bytes).await {
                        return ended;
                    }
                }
            }
        }
    }

    async fn handle(&self, socket: &mut Socket, bytes: &[u8]) -> Option<Ended> {
        let Ok(envelope) = PlatformFrame::decode(bytes) else {
            tracing::warn!("the platform sent a malformed frame");
            return Some(Ended::Lost { welcomed: true });
        };
        let command_id = envelope.command_id;
        let Some(frame) = envelope.frame else {
            let field = unknown_field(bytes, PLATFORM_FRAME_FIELDS)?;
            let unsupported = Unsupported {
                frame_field: field,
                frame_kind: String::new(),
            };
            return send(socket, worker_frame::Frame::Unsupported(unsupported))
                .await
                .err();
        };
        if let Some(accounts) = &self.accounts
            && Accounts::is_terminal_frame(&frame)
        {
            accounts.handle(frame);
            return None;
        }
        let frame = match &self.supervisor {
            Some(supervisor) if is_run_frame(&frame) => {
                supervisor.handle(&command_id, frame).await;
                return None;
            }
            _ => frame,
        };
        match frame {
            platform_frame::Frame::Close(close) => Some(closed(&close)),
            platform_frame::Frame::TokenRefresh(refresh) => {
                // The connection needs no token after the upgrade; blob
                // transfers, which arrive with session sync, will use it.
                let expires_at = refresh
                    .expires_at
                    .and_then(|at| SystemTime::try_from(at).ok());
                tracing::debug!(?expires_at, "access token refreshed");
                None
            }
            platform_frame::Frame::Unsupported(unsupported) => {
                tracing::warn!(field = unsupported.frame_field, kind = %unsupported.frame_kind, "the platform does not support a frame");
                None
            }
            platform_frame::Frame::Welcome(_) | platform_frame::Frame::Ack(_) => None,
            platform_frame::Frame::Drain(drain) => {
                tracing::info!(reason = %drain.reason, "the platform asked the worker to drain");
                self.control.drain();
                None
            }
            other => {
                // Runs, workspaces, and terminals arrive with later
                // deliverables; until then the platform is told so.
                let unsupported = Unsupported {
                    frame_field: unknown_field(bytes, &[1]).unwrap_or_default(),
                    frame_kind: other.kind().to_owned(),
                };
                send(socket, worker_frame::Frame::Unsupported(unsupported))
                    .await
                    .err()
            }
        }
    }
}

/// Challenge and response: a fresh access token for a registered worker.
pub(crate) async fn authenticate(
    api: &Api,
    state: &WorkerState,
    key: &SigningKey,
) -> Result<String, ApiError> {
    let challenge = api.challenge(&state.worker_id).await?;
    let signature = key.sign(&auth_message(&state.instance_id, &challenge.nonce));
    let token = api
        .token(&TokenRequest {
            worker_id: state.worker_id.clone(),
            nonce: challenge.nonce,
            signature: signature.to_bytes().to_vec(),
        })
        .await?;
    Ok(token.access_token)
}

fn availability_state(availability: WorkerAvailability) -> AvailabilityState {
    match availability {
        WorkerAvailability::Accepting => AvailabilityState::Accepting,
        WorkerAvailability::Paused => AvailabilityState::Paused,
        WorkerAvailability::Draining => AvailabilityState::Draining,
    }
}

/// End the connection in an orderly way.
async fn close(socket: &mut Socket, message: &str) {
    let close = Close {
        code: CloseCode::Normal.into(),
        message: message.to_owned(),
        upgrade_url: String::new(),
    };
    let _ = send(socket, worker_frame::Frame::Close(close)).await;
    let _ = socket.close(None).await;
    // Wait for the platform to close its side. Dropping a socket with unread
    // data resets the connection, and a reset can discard frames the platform
    // has received but not yet read, such as the Availability just sent.
    let _ = timeout(CLOSE_TIMEOUT, async {
        while let Some(Ok(_)) = socket.next().await {}
    })
    .await;
}

fn closed(close: &Close) -> Ended {
    tracing::info!(code = ?close.code(), message = %close.message, "the platform closed the connection");
    match close.code() {
        CloseCode::Revoked => Ended::Revoked,
        CloseCode::Replaced => Ended::Replaced,
        CloseCode::UpgradeRequired => {
            tracing::error!(url = %close.upgrade_url, "this worker is too old or too new for the platform");
            Ended::UpgradeRequired
        }
        _ => Ended::Lost { welcomed: true },
    }
}

async fn next_frame(socket: &mut Socket) -> Option<platform_frame::Frame> {
    loop {
        match socket.next().await? {
            Ok(Message::Binary(bytes)) => return PlatformFrame::decode(bytes).ok()?.frame,
            Ok(Message::Ping(_) | Message::Pong(_)) => {}
            _ => return None,
        }
    }
}

async fn send(socket: &mut Socket, frame: worker_frame::Frame) -> Result<(), Ended> {
    let bytes = WorkerFrame::from(frame).encode_to_vec();
    socket
        .send(Message::Binary(bytes.into()))
        .await
        .map_err(|_| Ended::Lost { welcomed: true })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::KeyStore;

    #[test]
    fn one_process_runs_a_worker_identity_at_a_time() {
        let home = tempfile::tempdir().unwrap();
        let dir = StateDir::new(home.path().join("worker"));
        assert!(matches!(
            Worker::load(dir.clone(), RunOptions::default()),
            Err(RunError::NotPaired)
        ));
        let state = WorkerState {
            server_url: "http://127.0.0.1:9".to_owned(),
            worker_id: "w".to_owned(),
            organization_id: "o".to_owned(),
            instance_id: "i".to_owned(),
            key_store: KeyStore::File,
            key_fingerprint: "f".to_owned(),
        };
        dir.save_key(&state, &SigningKey::from_bytes(&[1; 32]))
            .unwrap();
        dir.save(&state).unwrap();

        let first = Worker::load(dir.clone(), RunOptions::default()).unwrap();
        assert!(matches!(
            Worker::load(dir.clone(), RunOptions::default()),
            Err(RunError::AlreadyRunning)
        ));
        drop(first);
        assert!(Worker::load(dir, RunOptions::default()).is_ok());
    }
}
