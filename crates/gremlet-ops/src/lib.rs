//! The operation registry and every operation definition (architecture section 9,
//! ADR-0005). Every action on Gremlet is an [`Operation`]; the REST routes, the
//! OpenAPI document, and the MCP tool catalog are generated from the [`Registry`].

pub mod accounts;
mod auth;
pub mod authorization;
mod blobs;
mod budgets;
pub mod context;
pub mod credentials;
pub mod feed;
pub mod github;
mod guardrails;
pub mod guards;
mod intake;
pub mod isolation;
mod keys;
pub mod lease;
pub mod models;
mod notifications;
pub mod oauth;
mod operation;
mod ops;
pub mod orchestration;
mod password_reset;
mod platform;
pub mod pull_requests;
mod registry;
pub mod relocation;
mod repository_rules;
pub mod runs;
pub mod scheduler;
pub mod schema;
mod secrets;
mod sessions;
pub mod terminals;
#[cfg(feature = "testing")]
pub mod testing;
pub mod toolset;

pub use auth::{
    AcceptInvitationInput, InvitationPreview, InvitationTokenInput, MembershipView, SessionGrant,
    SessionInfo, SessionToken, SessionView, SetupInput, SetupOrganization, SetupStatus,
    SignInInput, SignedIn, UserView, new_session_token,
};
pub use blobs::{BlobReadAuthorization, BlobService, BlobServiceError, UPLOAD_LOCK_WAIT};
pub use budgets::Allowance;
pub use gremlet_core::{Error, ErrorCode, Result};
pub use gremlet_db::MasterKeyCheck;
pub use gremlet_store::{BlobStore, EnvelopeError, MasterKey, S3Config};
pub use keys::{Keyring, KeyringError};
pub use notifications::{
    Notification, NotificationIssue, NotificationKind, PushService, PushSettings,
};
pub use operation::{
    Audience, Capability, Change, ChangeKind, Cx, Decision, Effect, Exposure, HttpBinding,
    HttpMethod, Operation, OperationDef,
};
pub use ops::{
    AccountLimit, OrganizationKey, SIGN_IN_TERMINAL_PATH, SignInTerminal, SignedOutLogin,
    WorkerLogin,
};
pub use ops::{
    AfterIssue, FetchShape, IgnoredFiles, PREFETCH_FEATURE, PolicyFields, PolicyScope,
    PolicySource, Prefetch, PrefetchedRepository, RepositoryPolicy, ResolvedRepository,
    ResolvedWorkspacePolicy, Sourced, SourcedPath, WorkerRepository, WorkspaceMode,
    WorkspacePolicies, WorkspacePolicy, resolve,
};
pub use ops::{
    Agent, Comment, Issue, IssueCreate, IssueList, Organization, OrganizationGet, Project,
    ProjectRepository, Secret, Team, TeamGrant, TranscriptEvent, TranscriptPage, Worker,
    WorkerList, WorkerOwner, WorkerPairingConfirm, WorkerPool,
};
pub use ops::{Approval, Ask, GatePolicy};
pub use ops::{Budget, ModelPrice, UsageSum, UsageSummary};
pub use ops::{
    ChangeDiff, ChangeDocument, ChangeScope, CommitSummary, DIFF_LIMIT_BYTES, DiffState,
    DocumentTexts, FileChange, FileStatus, IssueChanges, REPORT_DIFF_LIMIT_BYTES, ReportedChanges,
    RepositoryChanges, WorkspaceState,
};
pub use ops::{
    ClosedTerminal, OpenTerminal, TERMINAL_FEATURE, WORKSPACE_TERMINAL_PATH, WorkspaceTerminal,
    WorkspaceTerminalListing,
};
pub use ops::{DriveOutcome, ReportedDriveChange, ReportedDriveChanges};
pub use ops::{EffectiveHiringPolicy, HirePreview, HireRequest, HiringPolicy, TeamDismissal};
pub use ops::{Hold, QueueEntry, QueueState, Run, RunStopped, TeamQueue, Wait};
pub use ops::{
    NotificationCount, NotificationListFilter, NotificationPage, NotificationRules, PushPublicKey,
    PushSubscription,
};
pub use orchestration::{
    AnyOnlineWorker, ChannelError, Placement, PlacementRequest, RunAssignment, RunCancel,
    RunChannel, RunReport, RunTrigger, WaitSpec, WorkerChooser,
};
pub use password_reset::{PasswordResetInput, PasswordResetLookupInput, PasswordResetView};
pub use platform::{Platform, StartupError};
pub use registry::Registry;
pub use secrets::{InjectedSecret, RunSecrets, SecretValue};
pub use sessions::{
    Checkpoint, CheckpointKind, MAX_CHUNKS, MAX_MANIFEST_BYTES, ManifestUpload, Retention,
    RetentionReport, SessionService, StoredCheckpoint, StoredManifest, SyncError,
};
