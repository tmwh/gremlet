//! Every operation definition.

mod account;
mod agent;
mod attachment;
mod enrollment;
mod issue;
mod orchestration;
mod organization;
mod project;
mod rule;
mod secret;
mod structure;
mod team;
mod toolset;
mod transcript;
mod worker;
pub(crate) mod workspace;

pub use account::{
    Account, AccountAcknowledge, AccountCreate, AccountDelete, AccountList, AccountPresence,
    AccountSignIn, SIGN_IN_TERMINAL_PATH, SignInTerminal,
};
pub(crate) use account::presence_changes;
pub use agent::{Agent, AgentAdd, AgentArchive, AgentGet, AgentList, AgentUpdate};
pub use attachment::{AttachmentAdd, AttachmentList, AttachmentRead};
pub use enrollment::{EnrollmentTokenCreate, EnrollmentTokenList, EnrollmentTokenRevoke};
pub(crate) use issue::issue_view;
pub use issue::{
    Comment, CommentAdd, CommentCancel, CommentList, CommentUpdate, Issue, IssueAssign,
    IssueCreate, IssueGet, IssueList, IssueMarkRead, IssueMove, IssueRelationAdd,
    IssueRelationRemove, IssueUpdate, LabelList,
};
pub use orchestration::{
    Hold, HoldList, HoldPlace, HoldRelease, QueueEntry, QueueState, Run, RunGet, RunList, RunStop,
    RunStopped, TeamQueue, TeamQueueGet, TeamWaitsList, Wait, WaitList,
};
pub use organization::{MemberList, Organization, OrganizationGet, OrganizationSettingsUpdate};
pub use project::{
    Project, ProjectArchive, ProjectCreate, ProjectGet, ProjectList, ProjectRepository,
    ProjectRepositoryAdd, ProjectRepositoryList, ProjectRepositoryRemove, ProjectUpdate,
};
pub use rule::{ContextEffective, RuleArchive, RuleGet, RuleList, RuleRollback, RuleUpsert};
pub use secret::{Secret, SecretDelete, SecretList, SecretSet};
pub use team::{Team, TeamArchive, TeamCreate, TeamGet, TeamGrant, TeamList, TeamMove, TeamUpdate};
pub use toolset::{ReportRun, WaitCancel, WaitCommand, WaitTimer};
pub use transcript::{IssueSessionGet, TranscriptEvent, TranscriptList, TranscriptPage};
pub(crate) use transcript::session_run_change;
pub use worker::{
    Worker, WorkerList, WorkerOwner, WorkerPairingConfirm, WorkerPool, WorkerPoolList,
    WorkerPoolSet, WorkerRemove,
};
pub(crate) use workspace::placement_policies;
pub(crate) use workspace::policy_for_run;
pub use workspace::{
    AfterIssue, FetchShape, IgnoredFiles, PolicyFields, PolicyScope, PolicySource,
    RepositoryPolicy, ResolvedRepository, ResolvedWorkspacePolicy, Sourced, SourcedPath,
    WorkerRepository, WorkerRepositoryList, WorkspaceMode, WorkspacePolicies, WorkspacePolicy,
    WorkspacePolicyClear, WorkspacePolicyGet, WorkspacePolicyResolve, WorkspacePolicySet, resolve,
};
