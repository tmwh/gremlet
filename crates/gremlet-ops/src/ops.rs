//! Every operation definition.

mod access;
mod agent;
mod api_token;
mod attachment;
mod change;
pub(crate) mod deliverable;
mod drive;
mod drive_workspace;
mod enrollment;
mod github;
mod guardrail;
mod harness;
mod intake;
mod invitation;
mod issue;
mod memory;
mod model;
mod notification;
mod oauth;
mod orchestration;
mod organization;
mod organization_key;
mod people;
mod project;
mod pull_request;
mod relocation;
mod rule;
mod secret;
mod staffing;
pub(crate) mod structure;
mod team;
mod team_credential;
mod template;
mod toolset;
mod transcript;
mod usage;
mod worker;
mod worker_login;
pub(crate) mod workspace;
mod workspace_terminal;

pub use access::{AccessGrantAdd, AccessGrantList, AccessGrantRemove};
pub use agent::{Agent, AgentAdd, AgentArchive, AgentGet, AgentList, AgentUpdate};
pub use api_token::{
    ApiTokenCreate, ApiTokenList, ApiTokenRevoke, ApiTokenScopesList, MemberRevokeCredentials,
};
pub use attachment::{AttachmentAdd, AttachmentList, AttachmentRead};
pub use change::{
    ChangeDiff, ChangeDocument, ChangeScope, CommitSummary, DIFF_LIMIT_BYTES, DiffState,
    DocumentTexts, FileChange, FileStatus, IssueChangeDiff, IssueChangeDocument, IssueChanges,
    IssueChangesGet, REPORT_DIFF_LIMIT_BYTES, ReportedChanges, RepositoryChanges, WorkspaceState,
};
pub use deliverable::{
    DeliverableGet, DeliverableList, DeliverableReviewDecide, DeliverableSubmit,
    DeliverableWithdraw,
};
pub use drive::{
    DriveDelete, DriveHistoryGet, DriveList, DriveRead, DriveRestore, DriveUsageGet, DriveWrite,
};
pub(crate) use drive_workspace::run_drives;
pub use drive_workspace::{DriveOutcome, ReportedDriveChange, ReportedDriveChanges};
pub use enrollment::{EnrollmentTokenCreate, EnrollmentTokenList, EnrollmentTokenRevoke};
pub use github::{
    GitHubAppCreate, GitHubAppGet, GitHubInstallationConnect, GitHubInstallationList,
    GitHubInstallationRepositories,
};
pub(crate) use guardrail::approval_change;
pub use guardrail::{
    Approval, ApprovalDecide, ApprovalGet, ApprovalList, ApprovalRequired, Ask, AskAnswer,
    AskApproval, AskGet, AskList, AskManualStep, AskQuestion, AskSecret, AskWithdraw, GatePolicy,
    GatePolicyList, GatePolicySet,
};
pub use harness::HarnessList;
pub use intake::{IssueAssignments, IssueSendBack, ProjectIntakeGet, ProjectIntakeSet};
pub use invitation::{InvitationCreate, InvitationList, InvitationRevoke};
pub(crate) use issue::issue_view;
pub use issue::{
    Comment, CommentAdd, CommentCancel, CommentList, CommentUpdate, Issue, IssueAssign,
    IssueCreate, IssueGet, IssueList, IssueMarkRead, IssueMove, IssueRelationAdd,
    IssueRelationRemove, IssueUpdate, LabelList,
};
pub use memory::{MemoryDelete, MemoryGet, MemoryList, MemoryRestore, MemoryWrite};
pub use model::ModelCatalogue;
pub use notification::{
    NotificationCount, NotificationCountGet, NotificationList, NotificationListFilter,
    NotificationMarkAllRead, NotificationMarkRead, NotificationPage, NotificationRules,
    NotificationRulesGet, NotificationRulesUpdate, PushPublicKey, PushPublicKeyGet,
    PushSubscription, PushSubscriptionCreate, PushSubscriptionDelete, PushSubscriptionList,
};
pub(crate) use oauth::device_lookups;
pub use oauth::{
    DeviceRequestApprove, DeviceRequestDeny, DeviceRequestLookup, OAuthAuthorizationList,
    OAuthAuthorizationRevoke, OAuthRequestApprove, OAuthRequestDeny, OAuthRequestGet,
};
pub use orchestration::{
    Hold, HoldList, HoldPlace, HoldRelease, QueueEntry, QueueState, RecoveryList, Run, RunForceEnd,
    RunGet, RunList, RunStop, RunStopped, TeamQueue, TeamQueueGet, TeamWaitsList, Wait, WaitList,
};
pub use organization::{
    MemberList, MemberUpdate, Organization, OrganizationGet, OrganizationSettingsUpdate,
};
pub use organization_key::{
    OrganizationKey, OrganizationKeyDelete, OrganizationKeyList, OrganizationKeySet,
};
pub use people::{
    MemberDeactivate, MemberPasswordReset, MemberReactivate, MemberResponsibilitiesGet,
};
pub use project::{
    Project, ProjectArchive, ProjectCreate, ProjectGet, ProjectList, ProjectNativeInstructionsSet,
    ProjectRepository, ProjectRepositoryAdd, ProjectRepositoryList, ProjectRepositoryRemove,
    ProjectUpdate,
};
pub use pull_request::{
    PullRequestCheckLog, PullRequestChecksGet, PullRequestCommentCreate, PullRequestCommentList,
    PullRequestCreate, PullRequestGet, PullRequestMerge, PullRequestThreadResolve,
    PullRequestUpdate,
};
pub use relocation::{
    RelocationCancel, RelocationGet, RelocationList, RelocationPreflight, RelocationStart,
};
pub(crate) use rule::rule_base;
pub use rule::{ContextEffective, RuleArchive, RuleGet, RuleList, RuleRollback, RuleUpsert};
pub use secret::{Secret, SecretDelete, SecretList, SecretSet};
pub(crate) use staffing::dismiss_if_idle;
pub use staffing::{
    EffectiveHiringPolicy, HireDraft, HireExecute, HireGet, HireList, HirePreview, HireRequest,
    HireSubmit, HireUpdate, HireWithdraw, HiringPolicy, HiringPolicyEffective, HiringPolicyList,
    HiringPolicySet, TeamDismiss, TeamDismissal, TeamKeep,
};
pub(crate) use structure::{sees_every_private, sight_of};
pub use team::{Team, TeamArchive, TeamCreate, TeamGet, TeamGrant, TeamList, TeamMove, TeamUpdate};
pub(crate) use team::{compaction_threshold_tokens, repositories_of};
pub use team_credential::TeamCredentialGet;
pub use template::{
    TemplateArchive, TemplateCreate, TemplateExport, TemplateGet, TemplateImportApply,
    TemplateImportPreview, TemplateInstantiate, TemplateInstantiatePreview, TemplateList,
    TemplatePublish, TemplateRestore, TemplateSaveTeam,
};
pub use toolset::{ReportRun, WaitCancel, WaitCommand, WaitTimer};
pub(crate) use transcript::session_run_change;
pub use transcript::{
    IssueSessionGet, LeftoverDiscard, LeftoverList, LeftoverTake, TranscriptEvent, TranscriptList,
    TranscriptPage,
};
pub use usage::{
    Budget, BudgetArchive, BudgetList, BudgetSet, ModelPrice, ModelPriceList, ModelPriceSet,
    UsageSum, UsageSummary, UsageSummaryGet,
};
pub(crate) use worker::PairingLookups;
pub use worker::{
    Worker, WorkerList, WorkerOwner, WorkerPairingConfirm, WorkerPairingLookup, WorkerPool,
    WorkerPoolList, WorkerPoolSet, WorkerRemove,
};
pub(crate) use worker_login::login_changes;
pub use worker_login::{
    AccountLimit, SIGN_IN_TERMINAL_PATH, SignInTerminal, SignedOutLogin, WorkerLogin,
    WorkerLoginAcknowledge, WorkerLoginChoose, WorkerLoginList, WorkerLoginNotice,
    WorkerLoginSignIn, WorkerLoginSignOut,
};
pub(crate) use workspace::placement_policies;
pub(crate) use workspace::policy_for_run;
pub use workspace::{
    AfterIssue, FetchShape, IgnoredFiles, PREFETCH_FEATURE, PolicyFields, PolicyScope,
    PolicySource, Prefetch, PrefetchedRepository, RepositoryPolicy, ResolvedRepository,
    ResolvedWorkspacePolicy, Sourced, SourcedPath, WorkerRepository, WorkerRepositoryList,
    WorkerRepositoryPrefetch, WorkspaceMode, WorkspacePolicies, WorkspacePolicy,
    WorkspacePolicyClear, WorkspacePolicyGet, WorkspacePolicyResolve, WorkspacePolicySet, resolve,
};
pub use workspace_terminal::{
    ClosedTerminal, OpenTerminal, TERMINAL_FEATURE, WORKSPACE_TERMINAL_PATH, WorkspaceTerminal,
    WorkspaceTerminalAttach, WorkspaceTerminalClose, WorkspaceTerminalList,
    WorkspaceTerminalListing, WorkspaceTerminalOpen,
};
