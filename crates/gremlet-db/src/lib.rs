//! sqlx queries, migrations, and row-level security setup.
//!
//! Every request runs in a [`Tenant`] transaction: the role `gremlet_app`, which
//! cannot bypass row-level security, with `gremlet.org_id` set to one
//! organization. The only other ways in are the identity queries (sessions, sign-in,
//! a person's own memberships), which run before an organization is known, and [`System`], the named
//! module for work that is not a request.

mod access;
mod account;
mod api_token;
mod attachment;
mod authorization;
mod blob;
mod change;
mod context;
mod deliverable;
mod drive;
mod enrollment;
mod github;
mod guardrail;
mod guards;
mod identity;
mod intake;
mod issue;
mod notification;
mod oauth;
mod orchestration;
mod organization;
mod people;
mod placement;
mod pull_request;
mod registry;
mod relocation;
mod run;
mod secret;
mod session;
mod staffing;
mod structure;
mod system;
mod template;
mod terminal;
#[cfg(feature = "testing")]
pub mod testing;
mod toolset;
mod usage;
mod worker;
mod workspace;

use std::time::Duration;

use sqlx::migrate::Migrator;
use sqlx::postgres::PgPoolOptions;
use sqlx::{PgConnection, PgPool, Postgres, Transaction};
use uuid::Uuid;

pub use access::{
    AcceptOutcome, Acceptance, AccessGrantRow, GrantSubject, GrantTarget, Grants,
    InvitationPreviewRow, InvitationRow, Joiner, NewInvitation,
};
pub use account::{
    AccountLimitRow, AcknowledgementRow, HarnessKeyRow, LoginRow, LoginStateRow, NewAccountLimit,
    NewAcknowledgement, NewHarnessKey, NewLogin, NewSignInTerminal, OpenedSignInTerminal,
    ReportedLogins, SignInWorkerRow,
};
pub use api_token::{ApiTokenRow, LiveApiTokenRow, NewApiToken};
pub use attachment::{AttachmentRow, NewAttachment};
pub use authorization::{
    ApprovedAuthorizationRow, AuthorizationCodeRow, AuthorizationRequestRow,
    NewAuthorizationRequest, NewRegisteredClient, OAuthClientRow,
};
pub use blob::BlobRow;
pub use change::{CHANGE_REPORTS_KEPT, NewChangeDiff, NewWorkspaceChange, WorkspaceChangeRow};
pub use context::{
    NewRuleVersion, RepositoryRuleSyncRow, RepositoryRuleVersion, RuleFilter, RuleOwner, RuleRow,
    RuleViewer,
};
pub use deliverable::{
    DeliverableFill, DeliverableReviewRow, DeliverableRow, NewDeliverable, NewDeliverableReview,
};
pub use drive::{DriveDeleter, DriveFileRow, DriveReader, DriveRow, DriveScope, NewDriveVersion};
pub use enrollment::{EnrollmentTokenRow, NewEnrollmentToken};
pub use github::{
    GitCredentialGrantRow, GitHubAppRow, GitHubInstallationRow, InstallationClaim,
    InstanceSecretRow, NewGitCredentialGrant, NewGitHubApp, NewGitHubInstallation, SetupStateRow,
};
pub use guardrail::{
    ApprovalFilter, ApprovalRow, AskRow, GatePolicyRow, GuardFilter, NewApproval, NewAsk,
    NewGatePolicy,
};
pub use identity::{Credentials, MembershipRow, NewSession, SessionRow, UserRow};
pub use intake::{AssignmentRow, IntakeRow, NewAssignment, RoutingRuleRow};
pub use issue::{
    CommentRow, IssueChanges, IssueFilter, IssueRelationRow, IssueRow, KeyedIssueRow, NewComment,
    NewIssue, issue_tree_violation,
};
pub use notification::{
    NewNotification, NewPushSubscription, NotificationCounts, NotificationFilter, NotificationRow,
    PushDeliveryRow, PushResult, PushSubscriptionRow,
};
pub use oauth::{
    ApprovedDeviceRow, CredentialCountRow, DevicePoll, DeviceRequestRow, LiveOAuthTokenRow,
    NewDeviceRequest, NewOAuthToken, OAuthAuthorizationRow, Refresh, RefreshedRow,
};
pub use orchestration::{
    HoldRow, LockedTeam, NewHold, NewTrigger, NewWait, OrchestrationSignals, QueueEntryRow, RunRow,
    TriggerRow, WaitRow,
};
pub use organization::{ColleagueRow, MemberRow, OrganizationRow};
pub use people::{
    ApproverPolicyRow, NamedRow, NewPasswordReset, PersonMembershipRow, ResponsibleIssueRow,
    UsedPasswordReset, WaitingApprovalRow,
};
pub use placement::{LostAttemptRow, PlacementRunRow, PlacementWorkerRow, WorkerPoolRow};
pub use pull_request::{NewPullRequest, PullRequestClaim, PullRequestRow, PullRequestState};
pub use registry::{ChangeRow, NewAuditEvent, NewChangeEvent, audit_hash};
pub use relocation::{NewRelocation, RelocationIssueRow, RelocationRow, SourceCopyRow};
pub use run::{
    AttemptRow, CommandRow, FINISHED_PHASES, NewCommand, NewEvent, PendingAnswer, SessionAgentRow,
    TeamSessionRow, TranscriptFilter, TranscriptRow,
};
pub use secret::{
    MasterKeyCheck, NewOrganizationKey, NewSecret, OrganizationKeyRow, SealedSecretRow, SecretRow,
    SecretScope,
};
pub use session::{
    AssignedCopies, CheckpointRow, HarnessSessionRow, LeftoverIssueRow, LeftoverRow, ManifestRow,
    NewCheckpoint, NewManifest, RunHolder, WorkspaceRow,
};
pub use sqlx::Error;
pub use sqlx::migrate::MigrateError;
pub use staffing::{
    EntryChildRow, HireOutcome, HireRequestRow, HiringPolicyRow, IdleTeamRow, NewHireRequest,
    NewHiringPolicy, SubtreeTeamRow, TeamSlotRow,
};
pub use structure::{
    AgentChanges, AgentRow, NewAgent, NewProject, NewProjectRepository, NewTeam, ProjectChanges,
    ProjectRepositoryRow, ProjectRow, Sight, TeamChanges, TeamFilter, TeamGrantRow, TeamRow,
    lock_not_available, team_tree_violation, unique_violation,
};
pub use system::{FirstAdministrator, SetupOutcome, System};
pub use template::{
    NewTemplate, NewTemplateChild, NewTemplateVersion, TemplateChildRow, TemplateRow,
    TemplateVersionRow, TemplateVersionSummaryRow, template_tree_violation,
};
pub use terminal::{AttachedTerminalRow, NewWorkspaceTerminal, TerminalRow, TerminalTargetRow};
pub use toolset::ToolWriteClaim;
pub use usage::{
    BudgetRow, BudgetUsageRow, ModelPriceRow, NewBudget, NewModelPrice, NewUsage, RecordedUsage,
    UsageFilter, UsageSumRow,
};
pub use worker::{
    PairingConfirmation, PendingPairingRow, WorkerHarnessRow, WorkerPlacement, WorkerRow,
};
pub use workspace::{NewWorkspacePolicy, WorkerRepositoryRow, WorkspacePolicyRow};

/// The embedded migrations. Versions are the UTC timestamp of creation
/// (`sqlx migrate add -r <name>` in this crate), each with an `up` and a `down`.
pub static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

#[derive(Clone, Debug)]
pub struct Db {
    pub(crate) pool: PgPool,
}

impl Db {
    pub async fn connect(url: &str, max_connections: u32) -> Result<Self, Error> {
        let pool = PgPoolOptions::new()
            .max_connections(max_connections)
            .acquire_timeout(Duration::from_secs(5))
            .connect(url)
            .await?;
        Ok(Self { pool })
    }

    pub fn from_pool(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn migrate(&self) -> Result<(), MigrateError> {
        MIGRATOR.run(&self.pool).await
    }

    pub async fn ping(&self) -> Result<(), Error> {
        sqlx::query("SELECT 1").execute(&self.pool).await.map(drop)
    }

    /// The pool, for tests that inspect the schema or connect without a tenant.
    #[cfg(feature = "testing")]
    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    pub async fn close(&self) {
        self.pool.close().await;
    }

    /// Opens a transaction confined to one organization.
    pub async fn begin_tenant(&self, org_id: Uuid) -> Result<Tenant, Error> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT set_config('role', 'gremlet_app', true), set_config('gremlet.org_id', $1, true)")
            .bind(org_id.to_string())
            .execute(&mut *tx)
            .await?;
        Ok(Tenant {
            tx,
            org_id,
            audit: Vec::new(),
        })
    }

    /// Work that is not a request: onboarding and fixtures. Each call is confined to
    /// the organization it touches, so it works whether or not the connecting role
    /// bypasses row-level security.
    pub fn system(&self) -> System<'_> {
        System { pool: &self.pool }
    }
}

/// A transaction that sees exactly one organization's rows.
#[derive(Debug)]
pub struct Tenant {
    tx: Transaction<'static, Postgres>,
    org_id: Uuid,
    audit: Vec<registry::AuditEntry>,
}

/// One item of a batch begun with [`Tenant::begin_item`].
#[must_use]
pub struct Item {
    audit: usize,
}

impl Tenant {
    pub fn org_id(&self) -> Uuid {
        self.org_id
    }

    /// Writes the audit events this transaction appended, then commits.
    pub async fn commit(mut self) -> Result<(), Error> {
        self.write_audit().await?;
        self.tx.commit().await
    }

    /// Ends this transaction without its changes and audit events, releasing its row locks
    /// before it returns. Dropping a transaction only queues the rollback, which the pool
    /// sends later, so until then another transaction's SKIP LOCKED passes over those rows.
    pub async fn rollback(self) -> Result<(), Error> {
        self.tx.rollback().await
    }

    /// Marks a point this transaction can go back to, keeping the row locks taken before it.
    /// The name is fixed, so a second savepoint replaces the first for `roll_back_to` and the
    /// audit events it keeps: there is one caller, the runner of approved calls.
    pub async fn savepoint(&mut self) -> Result<Savepoint, Error> {
        sqlx::query("SAVEPOINT attempt")
            .execute(&mut *self.tx)
            .await?;
        Ok(Savepoint {
            audit: self.audit.len(),
        })
    }

    /// Undoes what this transaction did after the savepoint, the audit events it queued
    /// included. It also clears a statement that failed there, a deadlock included, so the
    /// transaction can go on.
    pub async fn roll_back_to(&mut self, savepoint: Savepoint) -> Result<(), Error> {
        sqlx::query("ROLLBACK TO SAVEPOINT attempt")
            .execute(&mut *self.tx)
            .await?;
        self.audit.truncate(savepoint.audit);
        Ok(())
    }

    /// Marks where one item of a batch starts, so that [`Self::rollback_item`] can undo that
    /// item alone, an error included, and leave the rest of the transaction usable.
    pub async fn begin_item(&mut self) -> Result<Item, Error> {
        sqlx::query("SAVEPOINT batch_item")
            .execute(self.conn())
            .await?;
        Ok(Item {
            audit: self.audit.len(),
        })
    }

    /// Keeps what the item since [`Self::begin_item`] did.
    pub async fn keep_item(&mut self, _item: Item) -> Result<(), Error> {
        sqlx::query("RELEASE SAVEPOINT batch_item")
            .execute(self.conn())
            .await
            .map(drop)
    }

    /// Undoes what the item since [`Self::begin_item`] did, the audit events it appended
    /// included.
    pub async fn rollback_item(&mut self, item: Item) -> Result<(), Error> {
        sqlx::query("ROLLBACK TO SAVEPOINT batch_item")
            .execute(self.conn())
            .await?;
        self.audit.truncate(item.audit);
        sqlx::query("RELEASE SAVEPOINT batch_item")
            .execute(self.conn())
            .await
            .map(drop)
    }

    /// Fails the transaction with an error from the database, as a broken row would.
    #[cfg(feature = "testing")]
    pub async fn fail(&mut self) -> Result<(), Error> {
        sqlx::query("SELECT 1 / 0")
            .execute(self.conn())
            .await
            .map(drop)
    }

    /// The raw connection, for tests that probe row-level security directly.
    #[cfg(feature = "testing")]
    pub fn connection(&mut self) -> &mut PgConnection {
        &mut self.tx
    }

    fn conn(&mut self) -> &mut PgConnection {
        &mut self.tx
    }
}

/// A point a `Tenant` transaction can go back to.
#[derive(Debug)]
pub struct Savepoint {
    audit: usize,
}
