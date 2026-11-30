//! What the host reports to the window and the tray.

use serde::Serialize;

/// Where the embedded worker is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkerPhase {
    /// This computer has no worker registration.
    NotPaired,
    /// A pairing is waiting for a member to confirm it.
    Pairing,
    /// Authenticating or opening the connection.
    Connecting,
    /// Connected to the platform.
    Online,
    /// Not connected; the worker reconnects on its own unless `detail` says it stopped.
    Offline,
    /// Another process (the CLI) holds the worker's lock and runs it.
    RunningElsewhere,
}

impl WorkerPhase {
    /// The tray's wording.
    pub fn label(self) -> &'static str {
        match self {
            Self::NotPaired => "Not paired",
            Self::Pairing => "Waiting for confirmation",
            Self::Connecting => "Connecting",
            Self::Online => "Online",
            Self::Offline => "Offline",
            Self::RunningElsewhere => "Running elsewhere",
        }
    }
}

/// What the window shows while a pairing waits for confirmation. The signed-in
/// app confirms it with `code`, which the member never types: the platform's
/// confirm operation takes the code, not the pairing id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PairingInfo {
    /// The platform's id for the pairing.
    pub pairing_id: String,
    /// This computer's host name.
    pub hostname: String,
    /// The fingerprint of the key this computer generated.
    pub key_fingerprint: String,
    /// Seconds since the Unix epoch when the pairing stops being accepted.
    pub expires_at: u64,
    /// The pairing code shown by this computer.
    pub code: String,
}

/// The worker's state as the window and the tray see it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WorkerView {
    /// The phase.
    pub phase: WorkerPhase,
    /// A sentence that explains a phase, such as why the worker stopped.
    pub detail: Option<String>,
    /// The instance this worker is registered with.
    pub server_url: Option<String>,
    /// The worker's id on the platform.
    pub worker_id: Option<String>,
    /// The fingerprint of the registered key.
    pub key_fingerprint: Option<String>,
    /// The pairing in progress.
    pub pairing: Option<PairingInfo>,
}

impl WorkerView {
    pub(crate) fn new(phase: WorkerPhase) -> Self {
        Self {
            phase,
            detail: None,
            server_url: None,
            worker_id: None,
            key_fingerprint: None,
            pairing: None,
        }
    }
}
