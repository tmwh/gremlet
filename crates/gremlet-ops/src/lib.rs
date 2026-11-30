//! The operation registry and every operation definition (architecture section 9,
//! ADR-0005). Every action on Gremlet is an [`Operation`]; the REST routes, the
//! OpenAPI document, and the MCP tool catalog are generated from the [`Registry`].

mod auth;
mod operation;
mod ops;
mod platform;
mod registry;
pub mod schema;
#[cfg(feature = "testing")]
pub mod testing;

use gremlet_store as _;

pub use auth::{SessionToken, new_session_token};
pub use gremlet_core::{Error, ErrorCode, Result};
pub use operation::{
    Capability, Change, ChangeKind, Cx, Decision, Effect, Exposure, HttpBinding, HttpMethod,
    Operation, OperationDef,
};
pub use ops::{
    Issue, IssueCreate, IssueList, Organization, OrganizationGet, Worker, WorkerList, WorkerOwner,
    WorkerPairingConfirm,
};
pub use platform::{Platform, StartupError};
pub use registry::Registry;
