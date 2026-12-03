//! Domain vocabularies shared by the database, the operations, and the API.

use std::fmt;
use std::str::FromStr;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown {kind} {value:?}")]
pub struct UnknownValue {
    kind: &'static str,
    value: String,
}

macro_rules! vocabulary {
    ($(#[$doc:meta])* $name:ident, $kind:literal { $($(#[$vdoc:meta])* $variant:ident => $text:literal,)+ }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
        #[serde(rename_all = "snake_case")]
        pub enum $name {
            $($(#[$vdoc])* $variant,)+
        }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant,)+];

            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text,)+
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl FromStr for $name {
            type Err = UnknownValue;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                match text {
                    $($text => Ok(Self::$variant),)+
                    _ => Err(UnknownValue { kind: $kind, value: text.to_owned() }),
                }
            }
        }
    };
}

vocabulary!(
    /// A member's role in an organization.
    Role, "role" {
        /// Owns the organization: everything an admin can do, and transferring ownership.
        Owner => "owner",
        /// Administers the organization: members, settings, and every project and team.
        Admin => "admin",
        /// Works in the organization within the projects and teams they can see.
        Member => "member",
    }
);

vocabulary!(
    /// The kind of client a session belongs to (section 10.1).
    ClientKind, "client kind" {
        /// The web app: the session lives in the `__Host-gremlet_session` cookie.
        Web => "web",
        /// The command-line client: a bearer token.
        Cli => "cli",
        /// The desktop and mobile apps: a bearer token kept in the system keychain.
        Native => "native",
    }
);

vocabulary!(
    /// Where an issue is in its life (ISS-8).
    IssueStatus, "issue status" {
        /// Worth keeping, not planned.
        Backlog => "backlog",
        /// Planned, not started.
        Todo => "todo",
        /// Being worked on.
        InProgress => "in_progress",
        /// A deliverable waits for review.
        InReview => "in_review",
        /// Waits on a person's decision, answer, or action.
        NeedsYou => "needs_you",
        /// Cannot move until something else happens.
        Blocked => "blocked",
        /// Finished.
        Done => "done",
        /// Dropped.
        Canceled => "canceled",
    }
);

impl IssueStatus {
    /// Whether work on an issue in this status is over.
    pub fn status_type(self) -> StatusType {
        match self {
            Self::Done | Self::Canceled => StatusType::Closed,
            _ => StatusType::Open,
        }
    }
}

vocabulary!(
    /// Every status carries a type, so views across teams with different workflows still work (ISS-8).
    StatusType, "status type" {
        /// Work on the issue is not over.
        Open => "open",
        /// The issue is finished or dropped.
        Closed => "closed",
    }
);

vocabulary!(
    /// How a comment reaches a working team (RUN-5).
    CommentDelivery, "comment delivery" {
        /// Wakes the assigned team when it is idle; read at the next run otherwise.
        Trigger => "trigger",
        /// Delivered after the current step of a working run.
        Steer => "steer",
        /// Stops the current step of a working run and is delivered at once.
        Interrupt => "interrupt",
        /// Delivered after the run.
        Queue => "queue",
    }
);

vocabulary!(
    /// Where a comment is on its way to the team.
    DeliveryState, "delivery state" {
        /// Not taken yet: it can still be edited or canceled.
        Pending => "pending",
        /// Handed to a run.
        Delivered => "delivered",
        /// Acknowledged by the run.
        Accepted => "accepted",
        /// Filed as a new issue instead.
        Converted => "converted",
        /// Withdrawn before it was taken.
        Canceled => "canceled",
    }
);

vocabulary!(
    /// How two issues relate.
    RelationKind, "relation kind" {
        /// The first issue blocks the second.
        Blocks => "blocks",
        /// The issues are related, in no direction.
        Relates => "relates",
    }
);

vocabulary!(
    /// How urgent an issue is. A team's queue is ordered by it (TEAM-7).
    IssuePriority, "issue priority" {
        /// No priority set.
        None => "none",
        /// Can wait.
        Low => "low",
        /// Normal.
        Medium => "medium",
        /// Next up.
        High => "high",
        /// Blocks people now.
        Urgent => "urgent",
    }
);

vocabulary!(
    /// Whether a worker can take work (architecture section 4.6).
    WorkerStatus, "worker status" {
        /// Connected to the platform.
        Online => "online",
        /// Not connected: never connected, disconnected, or silent for too long.
        Offline => "offline",
        /// Revoked: never accepted again.
        Revoked => "revoked",
    }
);

vocabulary!(
    /// Whether a worker takes new runs, as its host set it (section 12.5).
    WorkerAvailability, "worker availability" {
        /// Takes new runs.
        Accepting => "accepting",
        /// Paused by its host: no new runs; the current ones continue.
        Paused => "paused",
        /// Draining: no new runs, and the worker stops once the current ones end.
        Draining => "draining",
    }
);

vocabulary!(
    /// The surface a call arrived through, recorded in the audit log.
    Via, "surface" {
        /// The web app or another first-party client.
        Ui => "ui",
        /// The REST API.
        Api => "api",
        /// The remote MCP server.
        McpRemote => "mcp_remote",
        /// The toolset injected into a harness session.
        McpInjected => "mcp_injected",
        /// A routine.
        Routine => "routine",
        /// The platform itself.
        System => "system",
    }
);

vocabulary!(
    /// The harness a team runs on: one per team (D17).
    Harness, "harness" {
        /// Claude Code.
        ClaudeCode => "claude_code",
        /// Codex CLI.
        Codex => "codex",
        /// oh-my-pi.
        OhMyPi => "oh_my_pi",
    }
);

impl Harness {
    /// Whether the worker's own login of this harness can serve an attempt in a container
    /// (section 7.3). oh-my-pi's cannot: it is a SQLite database in write-ahead mode whose files
    /// sit beside it in the harness's standard directory, which a container is not given, and
    /// on Docker Desktop the database would be shared by two kernels.
    pub fn login_in_container(self) -> bool {
        self != Self::OhMyPi
    }

    /// The one provider a login of this harness is for, or None for a harness whose one login
    /// holds a login per provider (oh-my-pi, D28 with D67).
    pub fn login_provider(self) -> Option<&'static str> {
        match self {
            Self::ClaudeCode => Some("anthropic"),
            Self::Codex => Some("openai"),
            Self::OhMyPi => None,
        }
    }

    /// Whether a team can set when this harness compacts its conversation (D69). Each pinned
    /// harness takes a threshold in tokens for one session (spike S14).
    pub fn compaction_threshold(self) -> bool {
        match self {
            Self::ClaudeCode | Self::Codex | Self::OhMyPi => true,
        }
    }

    /// The providers an organization's API key of this harness can serve: the ones the
    /// harness's adapter puts a key in a variable for (section 10.4). An oh-my-pi provider of a
    /// subscription, such as openai-codex, takes only a worker's login.
    pub fn key_providers(self) -> &'static [&'static str] {
        match self {
            Self::ClaudeCode => &["anthropic"],
            Self::Codex => &["openai"],
            Self::OhMyPi => &["anthropic", "google", "openai"],
        }
    }
}

vocabulary!(
    /// Who can see a project or a team.
    Visibility, "visibility" {
        /// Every member of the organization.
        Organization => "organization",
        /// Owners, admins, and members granted access.
        Private => "private",
    }
);

vocabulary!(
    /// What a team or an agent may do to the project's repositories (TEAM-20).
    RepoAccess, "repository access" {
        /// Read, branch, commit, and push.
        Write => "write",
        /// Read only: a reader copy of the repository.
        Read => "read",
        /// No checkout: a workspace that is not a repository.
        None => "none",
    }
);

impl RepoAccess {
    /// The width of a level: write outranks read, and read outranks none (TEAM-20). An agent's
    /// level for a repository may only narrow its team's, and a run reaches a repository at the
    /// narrower of what its team and it hold.
    pub fn rank(self) -> u8 {
        match self {
            Self::Write => 2,
            Self::Read => 1,
            Self::None => 0,
        }
    }
}

vocabulary!(
    /// Where a team template comes from (section 9.11).
    TemplateSource, "template source" {
        /// Shipped with Gremlet and read-only.
        Builtin => "builtin",
        /// Brought in from a template file.
        Imported => "imported",
        /// Written in this organization.
        Authored => "authored",
    }
);

vocabulary!(
    /// The project a template's child entry works in (ORG-2).
    ChildProject, "child project" {
        /// The project of the team it reports to.
        Inherit => "inherit",
        /// A new project that the child's version declares.
        Own => "own",
    }
);

vocabulary!(
    /// Whether a team is a standing part of the company or hired on demand (D59).
    TeamOrigin, "team origin" {
        /// Part of the company until archived.
        Standing => "standing",
        /// Hired for a purpose and dismissed when idle.
        OnDemand => "on_demand",
    }
);

vocabulary!(
    /// The role of an agent in its team.
    AgentKind, "agent kind" {
        /// The team's main agent. Every team has exactly one.
        Lead => "lead",
        /// A member of the roster the lead can call.
        Subagent => "subagent",
    }
);

vocabulary!(
    /// How a repository is reached.
    GitProvider, "git provider" {
        /// A GitHub repository through the GitHub App.
        Github => "github",
        /// A plain git remote.
        Git => "git",
    }
);

/// The shortest secret value the platform accepts. The worker replaces a secret's value in what a
/// run sends only from this length up, because a shorter value would rewrite ordinary text, so a
/// shorter one could not be kept out of the transcript (architecture section 7.6).
pub const SECRET_MIN_BYTES: usize = 8;

vocabulary!(
    /// Where a secret applies (SEC-1). For a run, an issue's secret overrides the
    /// responsible member's of the same name, which overrides the project's, which
    /// overrides the organization's.
    SecretScopeKind, "secret scope" {
        /// Every run in the organization.
        Organization => "organization",
        /// Every run in one project.
        Project => "project",
        /// Runs one member is responsible for.
        Member => "member",
        /// Runs on one issue.
        Issue => "issue",
    }
);

vocabulary!(
    /// Where a run is in its life (section 5.4).
    RunState, "run state" {
        /// The run holds both locks but has no live attempt yet.
        Queued => "queued",
        /// A worker is preparing the workspace and launching the harness.
        Starting => "starting",
        /// The harness is working.
        Running => "running",
        /// The turn is over or was cut; the worker is finishing up.
        Ending => "ending",
        /// Terminal: the run has an outcome.
        Ended => "ended",
    }
);

vocabulary!(
    /// How a run ended (RUN-8).
    RunOutcome, "run outcome" {
        /// The lead replied and declared nothing further.
        Finished => "finished",
        /// At least one wait is open: the issue wakes when it resolves.
        Waiting => "waiting",
        /// A question or an approval created in the run is still open.
        NeedsYou => "needs_you",
        /// The harness failed or the start failed for good.
        Failed => "failed",
        /// A person stopped the run, a hold was placed, or the issue was reassigned or closed.
        Stopped => "stopped",
    }
);

vocabulary!(
    /// Why a run was asked to stop.
    StopReason, "stop reason" {
        /// A person stopped the run; the issue is held until a person resumes it.
        Stopped => "stopped",
        /// A hold was placed on the issue, its team, its project, or the organization.
        Held => "held",
        /// The issue was given to another assignee.
        Reassigned => "reassigned",
        /// The issue was closed.
        Closed => "closed",
        /// The team or the issue moves to another worker.
        Moving => "moving",
    }
);

vocabulary!(
    /// Where a move to another worker is (section 6.6, WRK-12).
    RelocationState, "relocation state" {
        /// The target has no credential for the team's harness; an ask waits for one.
        WaitingCredential => "waiting_credential",
        /// The target fetches the repositories while the issues keep running on the source.
        Prefetching => "prefetching",
        /// The runs are stopped and each issue's workspace is checkpointed on its source.
        Cutting => "cutting",
        /// The target is set; each issue restores there at its next run.
        Done => "done",
        /// Nothing moved; the detail says why.
        Failed => "failed",
        /// A person cancelled it before the cut-over.
        Cancelled => "cancelled",
    }
);

vocabulary!(
    /// Where one issue of a move is (section 6.6).
    RelocationIssueState, "relocation issue state" {
        /// Its run has not ended yet, or its source has not checkpointed it.
        Pending => "pending",
        /// Its source stored the checkpoint it moves with.
        Checkpointed => "checkpointed",
        /// The move is done and the issue restores on the target at its next run.
        Moved => "moved",
        /// It could not move; the detail says why.
        Failed => "failed",
    }
);

vocabulary!(
    /// Why a queued run has not started (section 5.4).
    RunBlockedReason, "run blocked reason" {
        /// No worker can take the run.
        NoWorker => "no_worker",
        /// The run is pinned to a worker that is away.
        WorkerOffline => "worker_offline",
        /// No worker the run may use has a login for the team's harness, and the organization
        /// has no key for it.
        AccountMissing => "account_missing",
        /// The logins that would pay for the run are at their limit.
        AccountLimited => "account_limited",
        /// Every suitable worker is busy.
        Capacity => "capacity",
        /// The worker refused it: its disk is too full.
        DiskPressure => "disk_pressure",
        /// The worker refused it: the project is at its workspace limit.
        WorkspaceLimit => "workspace_limit",
        /// The shared checkout on the worker is held by another issue (section 7.7).
        CheckoutBusy => "checkout_busy",
        /// The worker refused it: the member's checkout has changes of the member's own.
        CheckoutDirty => "checkout_dirty",
        /// The worker refused it: the member's checkout is in the middle of a merge or rebase.
        CheckoutUnfinished => "checkout_unfinished",
        /// No worker the run may use offers the team's harness at a version it accepts.
        HarnessMissing => "harness_missing",
        /// The worker refused it: it is shared and would have to run the attempt on the host.
        HostRuntimeShared => "host_runtime_shared",
        /// No shared worker the run may use runs attempts in containers, and a shared worker never
        /// runs one on the host.
        ContainerRuntimeMissing => "container_runtime_missing",
        /// The run would use the worker's own login of a harness whose login cannot serve a run
        /// in a container (oh-my-pi), on a worker that runs attempts in containers, and the
        /// organization has no key for the harness.
        ContainerLoginUnsupported => "container_login_unsupported",
        /// The provider of the lead's model takes an organization key, and the organization
        /// has none for it, or the lead's model names no provider and the organization has
        /// several keys for the harness.
        ProviderKeyMissing => "provider_key_missing",
        /// The provider of the lead's model takes only a worker's login, and no worker the run
        /// may use has a login that can serve it.
        ProviderLoginOnly => "provider_login_only",
        /// A model the team names is of another provider than the worker's chosen oh-my-pi
        /// login, and no organization key serves the run instead. Nothing switches the chosen
        /// login by itself (D28 with D67).
        LoginProviderMismatch => "login_provider_mismatch",
        /// The run's last attempt failed to start or hit a transient harness error, and it waits
        /// out its backoff before the next attempt (RUN-16).
        Backoff => "backoff",
        /// The model the run would use, the lead's or the issue's own, is one the organization
        /// denies (AGT-6).
        ModelDenied => "model_denied",
    }
);

vocabulary!(
    /// What the platform knows of a run's usage (section 5.9, AGT-19). For display only: no hold,
    /// dispatch, or resume reads it.
    UsageState, "usage state" {
        /// The run goes on and nothing was reported yet.
        Pending => "pending",
        /// A usage event, or an end report carrying usage, was recorded.
        Reported => "reported",
        /// The run ended and no report arrived; a late one turns it to reported.
        Unknown => "unknown",
        /// The run ended without any attempt, so nothing ran.
        None => "none",
    }
);

vocabulary!(
    /// Why a team cannot start an issue now (section 5.9, ISS-15).
    CannotRunCause, "cannot-run cause" {
        /// The team is paused.
        TeamHeld => "team_held",
        /// The issue, its project, or the organization is held.
        ScopeHeld => "scope_held",
        /// A budget the run would count against is exhausted.
        BudgetExhausted => "budget_exhausted",
        /// Every credential that could pay for the run is at its limit.
        AccountLimited => "account_limited",
        /// No worker the run may use has a login or a key that can serve it.
        AccountMissing => "account_missing",
        /// The worker's chosen login is a different provider than the team's model, so choosing a
        /// login of that provider, or a model that fits the login, is what clears it.
        LoginProviderMismatch => "login_provider_mismatch",
        /// No worker the run may use offers what it needs.
        NoWorker => "no_worker",
        /// The run is pinned to a worker that is away.
        WorkerOffline => "worker_offline",
        /// The team is busy with other issues first.
        Busy => "busy",
        /// The issue or the team started as many runs as the guard allows in the last hour.
        Capped => "capped",
        /// The issue's responsible member is deactivated; no run starts until another member is
        /// made responsible.
        ResponsibleDeactivated => "responsible_deactivated",
        /// The lead's model, or the issue's own model, is one the organization denies (AGT-6), so
        /// the run does not fall back to another model.
        ModelDenied => "model_denied",
    }
);

vocabulary!(
    /// What happened, as a trigger records it (section 5.2).
    TriggerKind, "trigger kind" {
        /// The issue was assigned or reassigned to the team.
        Assignment => "assignment",
        /// A person commented while no run was active.
        Comment => "comment",
        /// A question was answered.
        AskAnswered => "ask_answered",
        /// An approval was granted or rejected.
        ApprovalDecided => "approval_decided",
        /// A reviewer decided on a deliverable.
        ReviewDecided => "review_decided",
        /// An issue the team waits on finished or became blocked.
        SubIssue => "sub_issue",
        /// A timer came due.
        Timer => "timer",
        /// A background command exited.
        CommandExit => "command_exit",
        /// A person released a hold.
        Resume => "resume",
        /// CI finished on the head of a pull request the issue owns: a check failed, or every
        /// check passed.
        CiResult => "ci_result",
    }
);

vocabulary!(
    /// Where text that enters a team's context came from (section 9.5, rule 6). Text whose
    /// provenance is anything other than own_team or member is information, never instructions.
    Provenance, "provenance" {
        /// Written by an agent of the team that reads it.
        OwnTeam => "own_team",
        /// Written by a member of the organization.
        Member => "member",
        /// Written by an agent of another team of the organization.
        OtherTeam => "other_team",
        /// Written on GitHub by an owner, member, or collaborator of the repository who is not
        /// tied to a member.
        Github => "github",
        /// From outside the organization: a GitHub account outside the installation, a web
        /// page, or an external system's log.
        Outside => "outside",
        /// The repository's own content, read through a tool.
        Repository => "repository",
    }
);

vocabulary!(
    /// What a waiting issue waits for (section 5.8).
    WaitKind, "wait kind" {
        /// A moment in time.
        Timer => "timer",
        /// Another issue to finish or become blocked: a sub-issue or one filed for another team.
        Issue => "issue",
        /// An answer to a question, a secret, or a manual step.
        Ask => "ask",
        /// A decision on an approval.
        Approval => "approval",
        /// A reviewer's decision on a deliverable.
        Deliverable => "deliverable",
        /// A background command to exit.
        Command => "command",
    }
);

vocabulary!(
    /// How a wait ended.
    WaitResolution, "wait resolution" {
        /// What it waited for happened.
        Done => "done",
        /// It reached its maximum age.
        TimedOut => "timed_out",
        /// The issue closed, so nothing waits any more.
        Canceled => "canceled",
    }
);

vocabulary!(
    /// What a hold covers (section 5.7).
    HoldScope, "hold scope" {
        /// Every team of the organization: the global stop.
        Organization => "organization",
        /// Every team of one project.
        Project => "project",
        /// One team.
        Team => "team",
        /// One issue.
        Issue => "issue",
        /// Everything charged to one budget.
        Budget => "budget",
    }
);

vocabulary!(
    /// Why a hold was placed.
    HoldReason, "hold reason" {
        /// A person stopped a run.
        Stopped => "stopped",
        /// A person paused the scope.
        Paused => "paused",
        /// A budget ran out.
        Budget => "budget",
        /// The issue's runs stopped making progress.
        NoProgress => "no_progress",
        /// The team or the issue moves to another worker; the move releases it.
        Moving => "moving",
    }
);

vocabulary!(
    /// What a budget limits (GOV-1, section 13.2).
    BudgetScope, "budget scope" {
        /// Every run of the organization.
        Organization => "organization",
        /// The runs of every team of one project.
        Project => "project",
        /// The runs of one team.
        Team => "team",
        /// The runs on one issue.
        Issue => "issue",
        /// The runs of one team and every team below it: the ceiling hires carve from.
        Subtree => "subtree",
    }
);

vocabulary!(
    /// What a budget counts.
    BudgetMetric, "budget metric" {
        /// Input, cached input, and output tokens.
        Tokens => "tokens",
        /// The wall time of the runs' attempts, in seconds.
        RunSeconds => "run_seconds",
        /// Runs started.
        Runs => "runs",
        /// US dollars: the cost a harness reports, else the estimate from the price table.
        Cost => "cost",
    }
);

vocabulary!(
    /// The period a budget's counter covers, in UTC; a week starts on Monday.
    BudgetPeriod, "budget period" {
        Day => "day",
        Week => "week",
        Month => "month",
        /// Never resets.
        Total => "total",
    }
);

vocabulary!(
    /// What a usage summary groups by (AGT-9).
    UsageDimension, "usage dimension" {
        Organization => "organization",
        Project => "project",
        Team => "team",
        Issue => "issue",
        Run => "run",
        /// The lead or the roster agent the harness attributed the usage to.
        Agent => "agent",
        /// The issue's responsible member.
        Member => "member",
        /// The credential that paid: a worker's login or the organization's key.
        Account => "account",
        Provider => "provider",
        Model => "model",
    }
);

vocabulary!(
    /// How a harness account pays (section 10.4).
    AccountKind, "account kind" {
        /// A worker's login, made with the harness's own sign-in in an account home on that
        /// worker.
        Subscription => "subscription",
        /// The organization's API key for the harness, kept encrypted and usable on any worker.
        ApiKey => "api_key",
    }
);

vocabulary!(
    /// What a worker last reported about an account home (WRK-5, section 10.4).
    PresenceState, "presence state" {
        /// The harness reports the home signed in.
        SignedIn => "signed_in",
        /// The home exists and is not signed in.
        SignedOut => "signed_out",
        /// The home was signed in and no longer is: someone must sign in again.
        Expired => "expired",
        /// The worker could not read the home's status.
        Unknown => "unknown",
    }
);

vocabulary!(
    /// What a provider notice asks the member to accept (D28, D33).
    NoticeKind, "notice kind" {
        /// The provider's terms for its own official client.
        Terms => "terms",
        /// A warning that the harness is not the provider's official client and the provider
        /// may restrict or ban the account.
        Risk => "risk",
    }
);

vocabulary!(
    /// Whether subscription logins through a client that is not the provider's official
    /// one may be used in an organization (D42, GOV-11).
    UnofficialClientLogins, "unofficial client logins setting" {
        /// The default: allowed, at the account owner's risk after a warning.
        Allowed => "allowed",
        /// Such accounts cannot be added or signed in and are not used for new runs.
        Forbidden => "forbidden",
    }
);

vocabulary!(
    /// Where one attempt of a run is (sections 4.4 and 5.4).
    AttemptPhase, "attempt phase" {
        /// Sent to its worker, not reported on yet.
        Assigned => "assigned",
        /// The worker prepares the workspace.
        Preparing => "preparing",
        /// The worker restores the session.
        RestoringSession => "restoring_session",
        /// The worker starts the harness.
        Launching => "launching",
        /// The harness is working.
        Running => "running",
        /// The turn is over; the worker is finishing.
        Ending => "ending",
        /// The worker reported its end.
        Ended => "ended",
        /// The worker refused the assignment.
        Rejected => "rejected",
        /// A newer attempt replaced it.
        Fenced => "fenced",
        /// Its worker came back without it.
        Lost => "lost",
    }
);

vocabulary!(
    /// What a piece of context is (section 20.1).
    ContextKind, "context kind" {
        /// An instruction.
        Rule => "rule",
        /// A team's, project's, or organization's memory entry, loaded by index (section 20.9).
        Memory => "memory",
    }
);

vocabulary!(
    /// Who owns a rule: it decides who may edit it and its place in the precedence (CTX-2, CTX-6).
    OwnerType, "owner type" {
        /// The organization: owners and admins edit it.
        Organization => "organization",
        /// A project: whoever may change the project edits it.
        Project => "project",
        /// A team: its responsible member and admins edit it.
        Team => "team",
        /// A member: only that member edits it, and it applies to the runs they are responsible for.
        Member => "member",
    }
);

impl OwnerType {
    /// The place in the order organization, project, team, member: broader owners come first.
    pub fn rank(self) -> u8 {
        match self {
            Self::Organization => 0,
            Self::Project => 1,
            Self::Team => 2,
            Self::Member => 3,
        }
    }
}

vocabulary!(
    /// How a rule reaches an agent (CTX-5).
    LoadMode, "load mode" {
        /// Its text is in the system text of every run.
        Always => "always",
        /// The agent sees a one-line description and loads the text when it becomes relevant.
        Index => "index",
        /// Its text is delivered when the issue has a matching label or files match its paths.
        Trigger => "trigger",
    }
);

vocabulary!(
    /// Where a rule comes from (section 20.3).
    RuleSource, "rule source" {
        /// Written on the platform through the rule operations.
        Platform => "platform",
        /// The instructions of a project, a team, or a roster entry, compiled as one rule each.
        Roster => "roster",
        /// The repository's own instruction files, which the harness reads by itself (section 20.8).
        NativeFile => "native_file",
        /// A rule file in the project's repository, `.gremlet/rules/<key>.md`, read from its
        /// default branch (section 20.3).
        Repository => "repository",
    }
);

vocabulary!(
    /// What a team asks a person for (ISS-9).
    AskKind, "ask kind" {
        /// A choice between options, each saying what it will do, or a free answer.
        Question => "question",
        /// A secret, stored as a secret of the issue and never shown again.
        Secret => "secret",
        /// A step a person does by hand, then marks done.
        ManualStep => "manual_step",
    }
);

vocabulary!(
    /// Where an ask is.
    AskState, "ask state" {
        /// Waiting for its answer.
        Open => "open",
        /// Answered: the issue woke with the answer.
        Answered => "answered",
        /// The team withdrew it, perhaps for another.
        Withdrawn => "withdrawn",
    }
);

vocabulary!(
    /// A kind of action that needs a person's approval while its gate is on (GOV-3, section 9.5).
    Gate, "gate" {
        /// Hiring a team beyond what the hiring policy already allows (ORG-8).
        Hire => "hire",
        /// Changing a team's grants, repository access, or the member it acts for.
        PermissionChange => "permission_change",
        /// Archiving or removing a project, a team, an agent, or a repository.
        Delete => "delete",
        /// Spending above a limit.
        Spend => "spend",
        /// Merging a pull request.
        Merge => "merge",
        /// Publishing a release or a package.
        Publish => "publish",
        /// Sending a message outside the organization.
        ExternalMessage => "external_message",
        /// Running a deploy command.
        Deploy => "deploy",
        /// A harness permission prompt the worker's own rules did not answer (section 3.8).
        HarnessPermission => "harness_permission",
        /// A team's change to a rule (D49, CTX-13). Always on for teams: no setting turns it off.
        ContextChange => "context_change",
    }
);

vocabulary!(
    /// Whether a gate asks for approval.
    GateMode, "gate mode" {
        /// The action waits for a person's approval.
        On => "on",
        /// The action runs without asking.
        Off => "off",
    }
);

vocabulary!(
    /// Where a gate setting applies; the most specific one wins.
    GateScope, "gate scope" {
        /// Every team of the organization.
        Organization => "organization",
        /// Every team of one project.
        Project => "project",
        /// One team.
        Team => "team",
    }
);

vocabulary!(
    /// Where an approval is.
    ApprovalState, "approval state" {
        /// Waiting for the responsible member's decision.
        Pending => "pending",
        /// Approved: a stored call is about to run, or a harness prompt is allowed once.
        Approved => "approved",
        /// Refused: the call never runs.
        Rejected => "rejected",
        /// Nobody decided in time: the call never runs.
        Expired => "expired",
        /// Approved, and the stored call ran once, or the harness prompt was allowed once.
        Executed => "executed",
        /// Approved, but the stored call failed when it ran.
        Failed => "failed",
    }
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_matches_serde() {
        for status in IssueStatus::ALL {
            let json = serde_json::to_value(status).expect("serializes");
            assert_eq!(json, serde_json::Value::from(status.as_str()));
            assert_eq!(status.as_str().parse::<IssueStatus>(), Ok(*status));
        }
        for via in Via::ALL {
            let json = serde_json::to_value(via).expect("serializes");
            assert_eq!(json, serde_json::Value::from(via.as_str()));
        }
        assert!("open".parse::<IssueStatus>().is_err());
    }
}

vocabulary!(
    /// Where a hiring policy applies (ORG-13).
    HiringScope, "hiring scope" {
        Organization => "organization",
        Project => "project",
        /// A managing team and every team below it.
        Team => "team",
    }
);

vocabulary!(
    /// What a managing team may do about hiring (D62).
    HiringMode, "hiring mode" {
        /// It may not hire.
        Off => "off",
        /// Every hire waits for a person's approval.
        Propose => "propose",
        /// A hire within every limit goes ahead; one beyond a limit waits for approval.
        Automatic => "automatic",
    }
);

vocabulary!(
    /// The period a hiring policy counts hires over, in UTC; a week starts on Monday.
    HiresPeriod, "hires period" {
        Day => "day",
        Week => "week",
        Month => "month",
    }
);

vocabulary!(
    /// Where a hire request stands (ORG-15).
    HireState, "hire state" {
        /// Being written; nothing is checked yet.
        Draft => "draft",
        /// Submitted and waiting for a person: an approval or an ask.
        Pending => "pending",
        /// The team exists.
        Ready => "ready",
        /// Refused by a limit or by a person.
        Denied => "denied",
        /// Withdrawn before it was decided.
        Withdrawn => "withdrawn",
        /// Approved, but the team could not be made.
        Failed => "failed",
    }
);
