//! The embedded worker's lifecycle, pairing, and the instance setting.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, UNIX_EPOCH};

use tokio::runtime::{Builder, Handle, Runtime};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use gremlet_worker::{
    PairError, RunError, RunOptions, Status, Worker, WorkerAvailability, WorkerControl, pair,
};

use crate::paths::{Paths, normalize_instance_url};
use crate::view::{PairingInfo, WorkerPhase, WorkerView};

/// How long a stopping worker may take to say goodbye.
const STOP_TIMEOUT: Duration = Duration::from_secs(10);

/// What a host operation can fail with.
#[derive(Debug, thiserror::Error)]
pub enum HostError {
    /// There is no home directory to keep state in.
    #[error("cannot find a home directory for the worker's state")]
    NoHome,
    /// The text is not the origin of an instance.
    #[error("\"{0}\" is not an instance address; use something like https://gremlet.example.com")]
    InvalidInstanceUrl(String),
    /// Pairing needs an instance to pair with.
    #[error("set the instance address first")]
    NoInstance,
    /// The settings file could not be read or written.
    #[error("cannot use the settings file: {0}")]
    Settings(String),
    /// The bearer token could not be read or saved.
    #[error("cannot use the token store: {0}")]
    Tokens(String),
    /// The worker's runtime could not start.
    #[error("cannot start the worker's runtime: {0}")]
    Runtime(String),
    /// This computer already has a worker, or one is running.
    #[error("this computer is already paired")]
    AlreadyPaired,
    /// A pairing is already waiting for confirmation.
    #[error("a pairing is already waiting for confirmation")]
    PairingInProgress,
    /// Pairing failed before it produced anything to confirm.
    #[error("{0}")]
    Pairing(String),
}

#[derive(Default)]
struct Tasks {
    worker: Option<(CancellationToken, JoinHandle<()>)>,
    pairing: Option<(CancellationToken, JoinHandle<()>)>,
    control: Option<WorkerControl>,
}

/// The settings and the embedded worker of one desktop app.
pub struct DesktopHost {
    paths: Paths,
    options: RunOptions,
    runtime: Mutex<Option<Runtime>>,
    handle: Handle,
    view: watch::Sender<WorkerView>,
    tasks: Mutex<Tasks>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl DesktopHost {
    /// A host with a Tokio runtime of its own. Nothing runs until
    /// [`start_worker`](Self::start_worker) or a pairing.
    pub fn new(paths: Paths, options: RunOptions) -> Result<Arc<Self>, HostError> {
        let runtime = Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("gremlet-worker")
            .enable_all()
            .build()
            .map_err(|error| HostError::Runtime(error.to_string()))?;
        Ok(Arc::new(Self {
            paths,
            options,
            handle: runtime.handle().clone(),
            runtime: Mutex::new(Some(runtime)),
            view: watch::Sender::new(WorkerView::new(WorkerPhase::NotPaired)),
            tasks: Mutex::default(),
        }))
    }

    /// The worker's state now.
    pub fn view(&self) -> WorkerView {
        self.view.borrow().clone()
    }

    /// Follow the worker's state.
    pub fn subscribe(&self) -> watch::Receiver<WorkerView> {
        self.view.subscribe()
    }

    fn set(&self, view: WorkerView) {
        self.view.send_replace(view);
    }

    fn read_settings(&self) -> Result<serde_json::Map<String, serde_json::Value>, HostError> {
        let text = match std::fs::read_to_string(self.paths.settings_file()) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Default::default());
            }
            Err(error) => return Err(HostError::Settings(error.to_string())),
        };
        match serde_json::from_str(&text) {
            Ok(serde_json::Value::Object(settings)) => Ok(settings),
            Ok(_) => Err(HostError::Settings("the file is not an object".to_owned())),
            Err(error) => Err(HostError::Settings(error.to_string())),
        }
    }

    fn write_setting(&self, name: &str, value: serde_json::Value) -> Result<(), HostError> {
        let mut settings = self.read_settings()?;
        settings.insert(name.to_owned(), value);
        let path = self.paths.settings_file();
        let io = |error: std::io::Error| HostError::Settings(error.to_string());
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(io)?;
        }
        let temporary = path.with_extension("json.tmp");
        std::fs::write(&temporary, serde_json::Value::Object(settings).to_string()).map_err(io)?;
        std::fs::rename(&temporary, path).map_err(io)
    }

    /// The saved instance origin, if any.
    pub fn instance_url(&self) -> Result<Option<String>, HostError> {
        Ok(self
            .read_settings()?
            .get("instance_url")
            .and_then(|url| url.as_str())
            .map(str::to_owned))
    }

    /// Validate and save the instance origin; returns it normalised.
    pub fn set_instance_url(&self, raw: &str) -> Result<String, HostError> {
        let origin = normalize_instance_url(raw)?;
        self.write_setting("instance_url", origin.clone().into())?;
        Ok(origin)
    }

    /// Whether the member asked this computer to stay awake while teams work.
    pub fn keep_awake(&self) -> Result<bool, HostError> {
        Ok(self
            .read_settings()?
            .get("keep_awake")
            .and_then(|value| value.as_bool())
            .unwrap_or(false))
    }

    /// Remember whether this computer stays awake while teams work.
    pub fn set_keep_awake(&self, keep: bool) -> Result<(), HostError> {
        self.write_setting("keep_awake", keep.into())
    }

    /// Whether the embedded worker has been paused: no new runs, the current ones continue.
    pub fn paused(&self) -> bool {
        lock(&self.tasks)
            .control
            .as_ref()
            .is_some_and(|control| *control.availability().borrow() == WorkerAvailability::Paused)
    }

    /// Pause or resume the embedded worker. False when there is no running worker to change.
    pub fn set_paused(&self, paused: bool) -> bool {
        let tasks = lock(&self.tasks);
        let Some(control) = tasks.control.as_ref() else {
            return false;
        };
        if paused {
            control.pause()
        } else {
            control.resume()
        }
    }

    /// The bearer token for the saved instance, if the member is signed in.
    pub fn api_token(&self) -> Result<Option<String>, HostError> {
        let Some(origin) = self.instance_url()? else {
            return Ok(None);
        };
        self.paths.token_store().get(&origin)
    }

    /// Keep the bearer token that signing in to the saved instance returned.
    pub fn store_api_token(&self, token: &str) -> Result<(), HostError> {
        let origin = self.instance_url()?.ok_or(HostError::NoInstance)?;
        self.paths.token_store().set(&origin, token)
    }

    /// Forget the bearer token of the saved instance (signing out).
    pub fn clear_api_token(&self) -> Result<(), HostError> {
        let Some(origin) = self.instance_url()? else {
            return Ok(());
        };
        self.paths.token_store().clear(&origin)
    }

    /// Run the worker if this computer is paired and nobody else runs it.
    pub fn start_worker(self: &Arc<Self>) {
        let mut tasks = lock(&self.tasks);
        if tasks.worker.is_some() {
            return;
        }
        let worker = match Worker::load(self.paths.state_dir(), self.options.clone()) {
            Ok(worker) => worker,
            Err(RunError::NotPaired) => return self.set(WorkerView::new(WorkerPhase::NotPaired)),
            Err(RunError::AlreadyRunning) => {
                let mut view = WorkerView::new(WorkerPhase::RunningElsewhere);
                view.detail = Some(
                    "Another process, such as `gremlet worker run`, is running this computer's worker."
                        .to_owned(),
                );
                return self.set(view);
            }
            Err(error) => {
                let mut view = WorkerView::new(WorkerPhase::Offline);
                view.detail = Some(error.to_string());
                return self.set(view);
            }
        };
        let registered = worker.state().clone();
        let identity = WorkerView {
            server_url: Some(registered.server_url),
            worker_id: Some(registered.worker_id),
            key_fingerprint: Some(registered.key_fingerprint),
            ..WorkerView::new(WorkerPhase::Connecting)
        };
        self.set(identity.clone());

        let token = CancellationToken::new();
        let mut status = worker.status();
        tasks.control = Some(worker.control());
        let host = Arc::clone(self);
        let run_token = token.clone();
        let task = self.handle.spawn(async move {
            let forwarder = {
                let host = Arc::clone(&host);
                let identity = identity.clone();
                tokio::spawn(async move {
                    while status.changed().await.is_ok() {
                        let phase = match &*status.borrow_and_update() {
                            Status::Connecting => WorkerPhase::Connecting,
                            Status::Connected { .. } => WorkerPhase::Online,
                            Status::Disconnected => WorkerPhase::Offline,
                        };
                        host.set(WorkerView {
                            phase,
                            ..identity.clone()
                        });
                    }
                })
            };
            let result = worker.run(run_token).await;
            let _ = forwarder.await;
            host.worker_ended(identity, result);
        });
        tasks.worker = Some((token, task));
    }

    fn worker_ended(&self, identity: WorkerView, result: Result<(), RunError>) {
        {
            let mut tasks = lock(&self.tasks);
            tasks.worker = None;
            tasks.control = None;
        }
        let (phase, detail) = match result {
            Ok(()) => (WorkerPhase::Offline, "The worker was stopped."),
            Err(RunError::Revoked) => {
                return self.set(WorkerView {
                    detail: Some("The platform revoked this computer. Pair it again.".to_owned()),
                    ..WorkerView::new(WorkerPhase::NotPaired)
                });
            }
            Err(RunError::UnknownWorker) => (
                WorkerPhase::Offline,
                "The platform does not know this worker. Pair this computer again.",
            ),
            Err(RunError::Replaced) => (
                WorkerPhase::Offline,
                "Another process connected as this worker and took over.",
            ),
            Err(error) => {
                return self.set(WorkerView {
                    phase: WorkerPhase::Offline,
                    detail: Some(error.to_string()),
                    ..identity
                });
            }
        };
        self.set(WorkerView {
            phase,
            detail: Some(detail.to_owned()),
            ..identity
        });
    }

    /// Start pairing with the saved instance and return what the member
    /// confirms. The pairing continues in the background; the worker starts
    /// by itself once it is confirmed.
    pub async fn start_pairing(self: &Arc<Self>) -> Result<PairingInfo, HostError> {
        let server_url = self.instance_url()?.ok_or(HostError::NoInstance)?;
        let dir = self.paths.state_dir();
        let key_store = self.paths.key_store();
        let (shown, info) = tokio::sync::oneshot::channel::<Result<PairingInfo, String>>();
        let shown = Arc::new(Mutex::new(Some(shown)));
        {
            let mut tasks = lock(&self.tasks);
            if tasks.pairing.is_some() {
                return Err(HostError::PairingInProgress);
            }
            let registered = dir
                .load()
                .map_err(|error| HostError::Pairing(error.to_string()))?;
            if tasks.worker.is_some() || registered.is_some() {
                return Err(HostError::AlreadyPaired);
            }
            let token = CancellationToken::new();
            let host = Arc::clone(self);
            let cancel = token.clone();
            let server = server_url.clone();
            let early = Arc::clone(&shown);
            let task = self.handle.spawn(async move {
                let announce = Arc::clone(&host);
                let show = move |code: &gremlet_worker::PairingCode| {
                    let expires_at = code
                        .expires_at
                        .duration_since(UNIX_EPOCH)
                        .map_or(0, |since| since.as_secs());
                    let info = PairingInfo {
                        pairing_id: code.pairing_id.clone(),
                        hostname: code.hostname.clone(),
                        key_fingerprint: code.key_fingerprint.clone(),
                        expires_at,
                        code: code.code.clone(),
                    };
                    announce.set(WorkerView {
                        server_url: Some(server_url.clone()),
                        pairing: Some(info.clone()),
                        ..WorkerView::new(WorkerPhase::Pairing)
                    });
                    if let Some(shown) = lock(&shown).take() {
                        let _ = shown.send(Ok(info));
                    }
                };
                let outcome = tokio::select! {
                    () = cancel.cancelled() => None,
                    result = pair(&server, &dir, key_store, show) => Some(result),
                };
                let failure = match &outcome {
                    Some(Err(error)) => Some(error.to_string()),
                    _ => None,
                };
                host.pairing_ended(outcome);
                if let Some(error) = failure
                    && let Some(shown) = lock(&early).take()
                {
                    let _ = shown.send(Err(error));
                }
            });
            tasks.pairing = Some((token, task));
        }
        match info.await {
            Ok(result) => result.map_err(HostError::Pairing),
            Err(_) => Err(HostError::Pairing("pairing was cancelled".to_owned())),
        }
    }

    fn pairing_ended(
        self: &Arc<Self>,
        outcome: Option<Result<gremlet_worker::WorkerState, PairError>>,
    ) {
        lock(&self.tasks).pairing = None;
        match outcome {
            Some(Ok(_)) => self.start_worker(),
            Some(Err(error)) => self.set(WorkerView {
                detail: Some(error.to_string()),
                ..WorkerView::new(WorkerPhase::NotPaired)
            }),
            None => self.set(WorkerView::new(WorkerPhase::NotPaired)),
        }
    }

    /// Give up on the pairing that is waiting for confirmation.
    pub fn cancel_pairing(&self) {
        if let Some((token, _)) = lock(&self.tasks).pairing.take() {
            token.cancel();
            self.set(WorkerView::new(WorkerPhase::NotPaired));
        }
    }

    /// Stop the worker and wait until it has released its lock.
    pub async fn stop_worker(&self) {
        self.cancel_pairing();
        let worker = {
            let mut tasks = lock(&self.tasks);
            tasks.control = None;
            tasks.worker.take()
        };
        if let Some((token, task)) = worker {
            token.cancel();
            if tokio::time::timeout(STOP_TIMEOUT, task).await.is_err() {
                tracing::warn!("the worker did not stop in time");
            }
        }
    }

    /// Stop everything and release the runtime. The host cannot be used after.
    pub async fn shutdown(&self) {
        self.stop_worker().await;
        if let Some(runtime) = lock(&self.runtime).take() {
            runtime.shutdown_background();
        }
    }
}

impl Drop for DesktopHost {
    fn drop(&mut self) {
        if let Some(runtime) = lock(&self.runtime).take() {
            runtime.shutdown_background();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(home: &std::path::Path) -> Arc<DesktopHost> {
        DesktopHost::new(Paths::isolated(home), RunOptions::default()).expect("host")
    }

    #[test]
    fn settings_keep_each_other() {
        let home = tempfile::tempdir().expect("home");
        let host = host(home.path());
        assert!(!host.keep_awake().expect("default"));
        host.set_instance_url("https://gremlet.example.com")
            .expect("url");
        host.set_keep_awake(true).expect("keep awake");
        assert!(host.keep_awake().expect("read"));
        assert_eq!(
            host.instance_url().expect("url").as_deref(),
            Some("https://gremlet.example.com")
        );
        host.set_instance_url("https://other.example.com")
            .expect("url again");
        assert!(host.keep_awake().expect("still on"));
    }

    #[test]
    fn nothing_to_pause_without_a_worker() {
        let home = tempfile::tempdir().expect("home");
        let host = host(home.path());
        assert!(!host.paused());
        assert!(!host.set_paused(true));
    }
}
