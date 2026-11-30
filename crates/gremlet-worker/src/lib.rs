//! The worker library: connection, spool, supervisor, workspace runtimes, session sync, and the local MCP server.
//!
//! What exists so far is the worker's side of the protocol of
//! docs/architecture.md section 4: [`pair`] registers this machine with a
//! platform by a code a member confirms, and [`Worker::run`] authenticates with
//! the stored key, holds the WebSocket, sends heartbeats, and reconnects with
//! backoff for as long as it runs. The library has no binary of its own so that
//! the desktop app can embed it (DSK-2); `gremlet worker` is the CLI around it.

mod api;
mod backoff;
mod connection;
mod inventory;
mod pairing;
mod state;

use gremlet_core as _;
use gremlet_harness as _;

pub use api::{Api, ApiError};
pub use backoff::Backoff;
pub use connection::{RunError, RunOptions, Status, Worker};
pub use pairing::{PairError, PairingCode, pair};
pub use state::{KeyStore, StateDir, StateError, WorkerState};

/// The worker binary's version, reported in Hello and at pairing.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
