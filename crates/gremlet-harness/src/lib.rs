//! The harness adapter contract of docs/architecture.md section 3.3, as code.
//!
//! - [`HarnessAdapter`] and [`HarnessSession`] are the trait an adapter implements, one per
//!   harness (section 3.3). Their argument and result types are in the modules below.
//! - [`Capabilities`] are the flags of section 3.4 and the context flags of section 20.6.
//! - [`WorkspaceRuntime`] is the interface of section 7.1 through which an adapter starts its
//!   harness; [`host::HostRuntime`] runs processes in plain directories on this machine.
//! - [`confine`] is the seam through which a reader's run is confined (section 7.7), and
//!   [`process`] the JSON-lines harness process the real adapters share.
//! - [`env_target::EnvTarget`] runs the contract suite against a real, pinned harness.
//! - [`stub`] is a scripted stand-in harness (the `gremlet-stub-harness` binary) and its adapter.
//! - [`suite`] is the contract test suite, one test per spike scenario S1 to S11. It runs against
//!   the stub in CI, and against a real pinned harness only when an environment variable selects
//!   it (see the crate's README).

mod account;
mod capabilities;
pub mod confine;
mod contract;
pub mod env_target;
mod error;
mod event;
pub mod host;
pub mod process;
mod run;
mod runtime;
mod session;
pub mod stub;
pub mod suite;

pub use account::{
    AccountHome, AccountStatus, Credential, LimitWindow, LoginMethod, Secret, link_login,
    private_dir, standard_root,
};
pub use capabilities::{
    AlwaysTextAfterCompaction, Capabilities, CompactionSupport, CompactionThreshold,
    HarnessDescriptor, LimitReport, NativeFilesHide, PathTriggerDelivery, PermissionPrompts,
    Reasoning, Relocation, Sandbox, Steer, SubagentEvents, SubagentTools,
};
pub use contract::{HarnessAdapter, HarnessSession, Installation};
pub use error::{Error, Result};
pub use event::{
    AdapterOutput, AgentRef, Brief, CompactionTrigger, Delta, DeltaKind, EndReason, EndReport,
    Event, EventKind, FileChange, InputSource, NoticeLevel, PermissionDecision, PermissionId,
    PermissionRequest, RESUME_REFUSED, RestoreOutcome, RestoreVia, ToolOrigin, ToolStatus, Usage,
    UsageTotals,
};
pub use run::{
    CompactionSpec, ContextRestore, ContextSpec, DeliverMode, Delivery, Input, LeadAgent,
    McpServer, Message, NativeFiles, PathTrigger, RosterAgent, RunCx, TeamSnapshot,
    described_with_disciplines, disciplines_clause, instructed_with_disciplines,
};
pub use runtime::{
    ChildProcess, ExitStatus, IsolationLevel, ProcessSpec, Signal, WorkspaceHandle, WorkspacePaths,
    WorkspaceRuntime, WorkspaceSpec,
};
pub use session::{
    Bundle, BundleFile, BundleRoot, EmittedIndex, ImportReport, Origin, SessionCx, SessionLayout,
    place, sha256_hex,
};
