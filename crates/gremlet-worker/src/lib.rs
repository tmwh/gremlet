//! The worker library: connection, spool, supervisor, workspace runtimes, session sync, and the local MCP server.
//!
//! What exists so far is the worker's side of the protocol of
//! docs/architecture.md section 4: [`pair`] registers this machine with a
//! platform by a code a member confirms, [`enroll`] registers it with an
//! enrollment token, and [`Worker::run`] authenticates with the stored key,
//! holds the WebSocket, sends heartbeats, and reconnects with backoff for as
//! long as it runs. The host pauses, resumes, drains, and stops it with
//! [`WorkerControl`]; other processes of the same user do the same through
//! the control socket with [`ControlClient`]. [`doctor`] checks that a worker
//! can run. The library has no binary of its own so that
//! the desktop app can embed it (DSK-2); `gremlet worker` is the CLI around it.

mod accounts;
mod api;
mod backoff;
mod connection;
mod container;
mod control;
mod doctor;
mod enroll;
mod inventory;
mod pairing;
mod run;
mod sandbox;
mod state;

pub use accounts::Accounts;
pub use api::CopyAnswer;
pub use api::{Api, ApiError};
pub use backoff::Backoff;
pub use connection::{DEFAULT_MAX_ATTEMPTS, RunError, RunOptions, Status, Worker};
pub use container::{
    CodexSandbox, ContainerConfig, ContainerLimits, ContainerRuntime, DockerError, HOME_PATH,
    IMAGE, NETWORK, WORKSPACE_PATH, probe as probe_docker, reachable as reachable_from_workspace,
};
pub use control::{ControlClient, ControlError, Snapshot, WorkerControl};
pub use doctor::{Check, Outcome, doctor, runtime as doctor_runtime};
pub use enroll::{EnrollError, enroll};
pub use gremlet_core::model::WorkerAvailability;
pub use pairing::{PairError, PairingCode, pair};
pub use run::checkpoint::{self, Checkpointer};
pub use run::sync;
pub use run::sync::{ApiRemote, CHUNK_BYTES, SessionRemote, SyncError};
pub use run::web_fetch::{
    Lookup, PrivateAllowance, SystemLookup, WebFetch, WebFetchLimits, WebFetchSettings,
};
pub use run::{
    ADAPTER_CONTRACT, PlainWorktrees, PrepareError, ReaderWorkspace, RegisteredCheckout,
    Supervisor, SupervisorConfig, SupervisorError, WorkspacePreparer, WorkspaceReport,
    git_credential_helper, mcp_shim, register_checkout, registered_checkouts, unregister_checkout,
};
pub use sandbox::{SANDBOX_EXEC, Seatbelt};
pub use state::{KeyStore, StateDir, StateError, WorkerState, fingerprint};

/// The worker binary's version, reported in Hello and at pairing.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
