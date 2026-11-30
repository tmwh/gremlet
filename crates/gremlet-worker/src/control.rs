//! Pausing, resuming, draining, and stopping a running worker, from the
//! process that hosts it ([`WorkerControl`]) or from another process of the
//! same user through the local control socket ([`ControlClient`], section
//! 12.5).
//!
//! The socket is `control.sock` in the worker's state directory, which only
//! the worker's user can enter. It is created by [`Worker::run`] while the
//! process holds the directory's lock, so it always belongs to the process that
//! runs the worker; its mode is 0600, and a connection from any other user is
//! closed unanswered. Each request and each answer is one line of JSON:
//! `{"command": "status"}` (or `pause`, `resume`, `drain`, `stop`) is
//! answered with `{"snapshot": {...}}` or `{"error": "..."}`.
//!
//! [`Worker::run`]: crate::Worker::run

use std::path::PathBuf;
use std::sync::Arc;

use gremlet_core::model::WorkerAvailability;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::connection::Status;
use crate::state::{StateDir, WorkerState};

const SOCKET_FILE: &str = "control.sock";
#[cfg(unix)]
const MAX_REQUEST_BYTES: u64 = 4096;

/// The path of a worker's control socket.
pub(crate) fn socket_path(dir: &StateDir) -> PathBuf {
    dir.path().join(SOCKET_FILE)
}

/// Controls for a worker, held by the process that runs it. Cheap to clone;
/// every clone controls the same worker.
#[derive(Clone, Debug)]
pub struct WorkerControl {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    availability: watch::Sender<WorkerAvailability>,
    stop: CancellationToken,
}

impl Default for WorkerControl {
    fn default() -> Self {
        Self {
            inner: Arc::new(Inner {
                availability: watch::Sender::new(WorkerAvailability::Accepting),
                stop: CancellationToken::new(),
            }),
        }
    }
}

impl WorkerControl {
    /// Follow whether the worker takes new runs.
    pub fn availability(&self) -> watch::Receiver<WorkerAvailability> {
        self.inner.availability.subscribe()
    }

    /// Take no new runs; the current ones continue. False when the worker is
    /// draining, which only stopping ends.
    pub fn pause(&self) -> bool {
        self.move_from(WorkerAvailability::Accepting, WorkerAvailability::Paused)
            || *self.inner.availability.borrow() == WorkerAvailability::Paused
    }

    /// Take new runs again after [`pause`](Self::pause). False when the worker
    /// is draining.
    pub fn resume(&self) -> bool {
        self.move_from(WorkerAvailability::Paused, WorkerAvailability::Accepting)
            || *self.inner.availability.borrow() == WorkerAvailability::Accepting
    }

    /// Take no new runs, and stop once the current ones end. A worker with no
    /// runs stops at once: [`Worker::run`](crate::Worker::run) returns
    /// `Ok(())` after telling the platform.
    pub fn drain(&self) {
        self.inner.availability.send_if_modified(|availability| {
            let changed = *availability != WorkerAvailability::Draining;
            *availability = WorkerAvailability::Draining;
            changed
        });
    }

    /// Stop the worker now, as cancelling the token given to
    /// [`Worker::run`](crate::Worker::run) does.
    pub fn stop(&self) {
        self.inner.stop.cancel();
    }

    pub(crate) fn current(&self) -> WorkerAvailability {
        *self.inner.availability.borrow()
    }

    pub(crate) fn stopped(&self) -> &CancellationToken {
        &self.inner.stop
    }

    fn move_from(&self, from: WorkerAvailability, to: WorkerAvailability) -> bool {
        self.inner.availability.send_if_modified(|availability| {
            let changed = *availability == from;
            if changed {
                *availability = to;
            }
            changed
        })
    }
}

/// A running worker's state, as its host or the control socket reports it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    /// The worker's id.
    pub worker_id: String,
    /// The platform it is registered with.
    pub server_url: String,
    /// The process that runs it.
    pub pid: u32,
    /// The worker program's version.
    pub worker_version: String,
    /// The connection.
    pub status: Status,
    /// Whether it takes new runs.
    pub availability: WorkerAvailability,
}

/// What a snapshot is made from.
#[derive(Clone)]
pub(crate) struct Source {
    pub(crate) state: WorkerState,
    pub(crate) status: watch::Receiver<Status>,
    pub(crate) control: WorkerControl,
}

impl Source {
    pub(crate) fn snapshot(&self) -> Snapshot {
        Snapshot {
            worker_id: self.state.worker_id.clone(),
            server_url: self.state.server_url.clone(),
            pid: std::process::id(),
            worker_version: crate::VERSION.to_owned(),
            status: self.status.borrow().clone(),
            availability: self.control.current(),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case")]
enum Request {
    Status,
    Pause,
    Resume,
    Drain,
    Stop,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Response {
    #[serde(skip_serializing_if = "Option::is_none")]
    snapshot: Option<Snapshot>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// Why a control request failed.
#[derive(Debug, thiserror::Error)]
pub enum ControlError {
    /// No process is running this worker.
    #[error("no process is running this worker")]
    NotRunning,
    /// The running worker refused the request.
    #[error("the running worker refused: {0}")]
    Refused(String),
    /// The socket failed or answered something unexpected.
    #[error("control socket: {0}")]
    Io(String),
    /// This platform has no control socket yet (Windows).
    #[error("the control socket is not available on this platform")]
    Unsupported,
}

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};

    use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
    use tokio::net::{UnixListener, UnixStream};

    use super::{
        ControlError, MAX_REQUEST_BYTES, Request, Response, Snapshot, Source, socket_path,
    };
    use crate::state::StateDir;

    /// The control socket of a running worker. Removes the socket file when
    /// dropped.
    pub(crate) struct Server {
        path: std::path::PathBuf,
        task: tokio::task::JoinHandle<()>,
    }

    impl Drop for Server {
        fn drop(&mut self) {
            self.task.abort();
            let _ = std::fs::remove_file(&self.path);
        }
    }

    /// Listen on the control socket. The caller holds the state directory's
    /// lock, so a socket file left by a process that died is removed first.
    pub(crate) fn serve(dir: &StateDir, source: Source) -> std::io::Result<Server> {
        let path = socket_path(dir);
        let owner = std::fs::metadata(dir.path())?.uid();
        match std::fs::remove_file(&path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        let listener = UnixListener::bind(&path)?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        let task = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    continue;
                };
                let peer = stream.peer_cred().ok().map(|cred| cred.uid());
                if peer != Some(owner) {
                    tracing::warn!(?peer, "refused a control connection from another user");
                    continue;
                }
                tokio::spawn(answer(stream, source.clone()));
            }
        });
        Ok(Server { path, task })
    }

    async fn answer(stream: UnixStream, source: Source) {
        let (reader, mut writer) = stream.into_split();
        let mut reader = BufReader::new(reader);
        loop {
            let mut line = Vec::new();
            match (&mut reader)
                .take(MAX_REQUEST_BYTES)
                .read_until(b'\n', &mut line)
                .await
            {
                Ok(0) | Err(_) => return,
                Ok(_) => {}
            }
            let response = match serde_json::from_slice::<Request>(&line) {
                Ok(request) => respond(&source, request),
                Err(error) => Response {
                    error: Some(format!("not a control request: {error}")),
                    ..Response::default()
                },
            };
            let Ok(mut bytes) = serde_json::to_vec(&response) else {
                return;
            };
            bytes.push(b'\n');
            if writer.write_all(&bytes).await.is_err() {
                return;
            }
        }
    }

    fn respond(source: &Source, request: Request) -> Response {
        let control = &source.control;
        let refused = match request {
            Request::Status => None,
            Request::Pause => (!control.pause()).then_some("the worker is draining"),
            Request::Resume => (!control.resume()).then_some("the worker is draining"),
            Request::Drain => {
                control.drain();
                None
            }
            Request::Stop => {
                control.stop();
                None
            }
        };
        Response {
            snapshot: Some(source.snapshot()),
            error: refused.map(str::to_owned),
        }
    }

    pub(crate) struct Client {
        stream: BufReader<UnixStream>,
    }

    impl Client {
        pub(crate) async fn connect(dir: &StateDir) -> Result<Self, ControlError> {
            match UnixStream::connect(socket_path(dir)).await {
                Ok(stream) => Ok(Self {
                    stream: BufReader::new(stream),
                }),
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
                    ) =>
                {
                    Err(ControlError::NotRunning)
                }
                Err(error) => Err(ControlError::Io(error.to_string())),
            }
        }

        pub(crate) async fn send(&mut self, request: &Request) -> Result<Snapshot, ControlError> {
            let io = |error: std::io::Error| ControlError::Io(error.to_string());
            let mut bytes =
                serde_json::to_vec(request).map_err(|error| ControlError::Io(error.to_string()))?;
            bytes.push(b'\n');
            self.stream.get_mut().write_all(&bytes).await.map_err(io)?;
            let mut line = String::new();
            if self.stream.read_line(&mut line).await.map_err(io)? == 0 {
                return Err(ControlError::Io(
                    "the worker closed the connection".to_owned(),
                ));
            }
            let response: Response = serde_json::from_str(&line)
                .map_err(|error| ControlError::Io(format!("malformed answer: {error}")))?;
            match (response.snapshot, response.error) {
                (_, Some(error)) => Err(ControlError::Refused(error)),
                (Some(snapshot), None) => Ok(snapshot),
                (None, None) => Err(ControlError::Io("an empty answer".to_owned())),
            }
        }
    }
}

#[cfg(unix)]
pub(crate) use unix::serve;

/// A connection to the control socket of the worker running from a state
/// directory, in this or another process of the same user.
pub struct ControlClient {
    #[cfg(unix)]
    inner: unix::Client,
}

impl ControlClient {
    /// Connect to the worker running from `dir`.
    /// [`ControlError::NotRunning`] when no process runs it.
    pub async fn connect(dir: &StateDir) -> Result<Self, ControlError> {
        #[cfg(unix)]
        return Ok(Self {
            inner: unix::Client::connect(dir).await?,
        });
        #[cfg(not(unix))]
        {
            let _ = dir;
            Err(ControlError::Unsupported)
        }
    }

    async fn send(&mut self, request: Request) -> Result<Snapshot, ControlError> {
        #[cfg(unix)]
        return self.inner.send(&request).await;
        #[cfg(not(unix))]
        {
            let _ = request;
            Err(ControlError::Unsupported)
        }
    }

    /// The worker's state.
    pub async fn status(&mut self) -> Result<Snapshot, ControlError> {
        self.send(Request::Status).await
    }

    /// Pause the worker: no new runs.
    pub async fn pause(&mut self) -> Result<Snapshot, ControlError> {
        self.send(Request::Pause).await
    }

    /// Resume a paused worker.
    pub async fn resume(&mut self) -> Result<Snapshot, ControlError> {
        self.send(Request::Resume).await
    }

    /// Drain the worker: no new runs, and stop once the current ones end.
    pub async fn drain(&mut self) -> Result<Snapshot, ControlError> {
        self.send(Request::Drain).await
    }

    /// Stop the worker now.
    pub async fn stop(&mut self) -> Result<Snapshot, ControlError> {
        self.send(Request::Stop).await
    }
}
