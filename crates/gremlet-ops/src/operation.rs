use std::future::Future;

use gremlet_core::id::{IssueId, MemberId, ProjectId, TeamId};
use gremlet_core::principal::Principal;
use gremlet_core::{Error, Result};
use gremlet_db::{Grants, Tenant};

use crate::keys::Keyring;
use schemars::JsonSchema;
use serde::Serialize;
use serde::de::DeserializeOwned;
use uuid::Uuid;

use crate::blobs::BlobService;
use crate::github::GitHubService;
use crate::terminals::TerminalSettings;

/// One action on Gremlet, with one implementation behind every surface.
pub trait Operation: Send + Sync + 'static {
    type Input: DeserializeOwned + Serialize + JsonSchema + Send;
    type Output: Serialize + JsonSchema + Send;

    const DEF: OperationDef;

    /// May this principal do this? Runs inside the call's transaction, before `execute`.
    fn authorize(cx: &mut Cx, input: &Self::Input)
    -> impl Future<Output = Result<Decision>> + Send;

    /// The effect, in the transaction the registry opened. A write operation reports
    /// what it changed with [`Cx::changed`]; the registry turns that into the
    /// change-feed and audit rows.
    fn execute(
        cx: &mut Cx,
        input: Self::Input,
    ) -> impl Future<Output = Result<Self::Output>> + Send;
}

#[derive(Clone, Copy, Debug)]
pub struct OperationDef {
    /// `noun.verb`, for example `issue.create`. The MCP tool name replaces `.` with `_`.
    pub name: &'static str,
    /// One line: the OpenAPI summary and the MCP tool title.
    pub summary: &'static str,
    /// Written for a model as much as for a person.
    pub description: &'static str,
    pub http: HttpBinding,
    pub capability: Capability,
    pub effect: Effect,
    pub exposure: Exposure,
    /// A valid input as JSON: the example in the OpenAPI document, and the input the
    /// cross-tenant suite calls the operation with.
    pub example: &'static str,
}

impl OperationDef {
    pub fn tool_name(&self) -> String {
        self.name.replace('.', "_")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HttpMethod {
    Get,
    Post,
}

impl HttpMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Get => "get",
            Self::Post => "post",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct HttpBinding {
    pub method: HttpMethod,
    /// An axum and OpenAPI path template, for example `/v1/issues/{issue_id}`.
    pub path: &'static str,
    /// The status of a successful response.
    pub status: u16,
}

impl HttpBinding {
    pub const fn get(path: &'static str) -> Self {
        Self {
            method: HttpMethod::Get,
            path,
            status: 200,
        }
    }

    pub const fn post(path: &'static str) -> Self {
        Self {
            method: HttpMethod::Post,
            path,
            status: 200,
        }
    }

    pub const fn created(self) -> Self {
        Self {
            status: 201,
            ..self
        }
    }

    /// The names of the path's `{parameters}`.
    pub fn path_parameters(&self) -> impl Iterator<Item = &'static str> {
        self.path
            .split('/')
            .filter_map(|segment| segment.strip_prefix('{')?.strip_suffix('}'))
    }
}

/// The capability group a team needs to call an operation (section 9.2). Members
/// are bounded by their role instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
    /// Read and write the issues and comments the team can see.
    Issues,
    /// See and add the machines that run the organization's agents.
    Workers,
    /// Create and edit projects and their repositories.
    Projects,
    /// Create and edit teams and their rosters.
    Teams,
    /// Set, list, and delete secrets. Never read their values.
    Secrets,
    /// Manage workers' harness logins and the organization's harness keys, and set the
    /// organization's rule for unofficial clients. Never read a credential.
    Accounts,
    /// Set budgets and the price table.
    Budgets,
    /// Read what the organization's runs used.
    Usage,
    /// Open, edit, read, and merge the pull requests of the team's project's repositories.
    PullRequests,
    /// Hire the children a team's template lists, and dismiss teams hired below it.
    Staffing,
}

impl Capability {
    pub const ALL: [Self; 10] = [
        Self::Issues,
        Self::Workers,
        Self::Projects,
        Self::Teams,
        Self::Secrets,
        Self::Accounts,
        Self::Budgets,
        Self::Usage,
        Self::PullRequests,
        Self::Staffing,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Issues => "issues",
            Self::Workers => "workers",
            Self::Projects => "projects.manage",
            Self::Teams => "teams.manage",
            Self::Secrets => "secrets.manage",
            Self::Accounts => "accounts.manage",
            Self::Budgets => "budgets.manage",
            Self::Usage => "usage.read",
            Self::PullRequests => "pull_requests",
            Self::Staffing => "staffing",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Changes nothing: no audit or change-feed row.
    Read,
    /// Changes state: audited and published to the change feed.
    Write,
}

/// The surfaces an operation is served on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exposure {
    pub api: bool,
    pub mcp_remote: bool,
    pub mcp_injected: bool,
    pub cli: bool,
}

impl Exposure {
    pub const ALL: Self = Self {
        api: true,
        mcp_remote: true,
        mcp_injected: true,
        cli: true,
    };

    pub fn mcp(self) -> bool {
        self.mcp_remote || self.mcp_injected
    }

    pub fn surfaces(self) -> Vec<&'static str> {
        [
            (self.api, "api"),
            (self.mcp_remote, "mcp_remote"),
            (self.mcp_injected, "mcp_injected"),
            (self.cli, "cli"),
        ]
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    Allow,
    /// Refused, with a reason the caller is shown and the audit log keeps.
    Deny(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    Created,
    Updated,
    Deleted,
    /// The reader no longer sees the entity; the change carries its id and nothing else.
    Removed,
}

impl ChangeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Updated => "updated",
            Self::Deleted => "deleted",
            Self::Removed => "removed",
        }
    }
}

/// One entity a write operation changed, with its new public representation.
#[derive(Clone, Debug)]
pub struct Change {
    pub entity_type: &'static str,
    pub entity_id: Uuid,
    pub kind: ChangeKind,
    /// A short human description for the audit log, such as the issue key and title.
    pub label: String,
    pub data: serde_json::Value,
    /// Who the change feed shows it to, the people who may read the entity through the API:
    /// "organization"; "managers" (owners and admins); "member:<member id>"; "project:<id>",
    /// "team:<id>", or "issue:<id>" for whoever may see that project, team, or issue by the
    /// visibility rule (architecture section 10.2), judged when the feed is read; or "none"
    /// for a change shown in no feed at all.
    pub audience: String,
}

impl Change {
    /// A change and who the feed shows it to. The audience is required, so no change kind
    /// reaches the whole organization unless its call site says so.
    pub fn new(
        entity_type: &'static str,
        entity_id: Uuid,
        kind: ChangeKind,
        label: impl Into<String>,
        entity: &impl Serialize,
        audience: Audience,
    ) -> Result<Self> {
        Ok(Self {
            entity_type,
            entity_id,
            kind,
            label: label.into(),
            data: serde_json::to_value(entity)
                .map_err(|error| Error::internal(error.to_string()))?,
            audience: audience.0,
        })
    }

    /// Tells the readers in `audience` that they no longer see an entity, by its id alone.
    pub fn removed(
        entity_type: &'static str,
        entity_id: Uuid,
        id: impl std::fmt::Display,
        audience: Audience,
    ) -> Result<Self> {
        Self::new(
            entity_type,
            entity_id,
            ChangeKind::Removed,
            format!("{id} no longer visible"),
            &serde_json::json!({ "id": id.to_string() }),
            audience,
        )
    }
}

/// Who the change feed shows a change to: the people who may read its entity through the API.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Audience(String);

impl Audience {
    /// Every member, for what every member reads, such as workers, members, and templates.
    pub fn organization() -> Self {
        Self("organization".to_owned())
    }

    /// Owners and admins only, such as an enrollment token or an invitation.
    pub fn managers() -> Self {
        Self("managers".to_owned())
    }

    /// Only this member, such as a change to their own harness accounts.
    pub fn member(member: MemberId) -> Self {
        Self(format!("member:{member}"))
    }

    /// Whoever may see the project.
    pub fn project(project: ProjectId) -> Self {
        Self(format!("project:{project}"))
    }

    /// Whoever may see the team.
    pub fn team(team: TeamId) -> Self {
        Self(format!("team:{team}"))
    }

    /// Whoever may see the issue, as everything about an issue is.
    pub fn issue(issue: IssueId) -> Self {
        Self(format!("issue:{issue}"))
    }

    /// Whoever no longer sees the project: `member` alone, or every reader when it is none.
    pub fn lost_project(member: Option<MemberId>, project: ProjectId) -> Self {
        Self(format!(
            "lost_project:{}:{}",
            Self::who(member),
            project.uuid().simple()
        ))
    }

    /// Whoever sees the team's project and no longer the team: `member` alone, or every such
    /// reader when it is none.
    pub fn lost_team(member: Option<MemberId>, team: TeamId) -> Self {
        Self(format!(
            "lost_team:{}:{}",
            Self::who(member),
            team.uuid().simple()
        ))
    }

    /// Whoever saw the issue in its project and team before a move and no longer sees it.
    pub fn lost_issue(issue: IssueId, project: ProjectId, team: Option<TeamId>) -> Self {
        Self(format!(
            "lost_issue:{}:{}:{}",
            project.uuid().simple(),
            team.map_or_else(
                || "none".to_owned(),
                |team| team.uuid().simple().to_string()
            ),
            issue.uuid().simple()
        ))
    }

    fn who(member: Option<MemberId>) -> String {
        member.map_or_else(
            || "all".to_owned(),
            |member| member.uuid().simple().to_string(),
        )
    }

    /// Whoever may read what a scope names, by the scope's kind as stored (`organization`,
    /// `project`, `team` or `subtree`, `issue`, or `member`) and its id as the API names
    /// it. Any other kind is shown to owners and admins only.
    pub fn within(kind: &str, id: &str) -> Self {
        match kind {
            "organization" => Self::organization(),
            "project" | "team" | "issue" | "member" => Self(format!("{kind}:{id}")),
            "subtree" => Self(format!("team:{id}")),
            _ => Self::managers(),
        }
    }
        self
    }
}

/// What an operation sees: the principal and the call's tenant transaction.
pub struct Cx {
    pub(crate) principal: Principal,
    /// What the caller's own grants open: a member's, and empty for a team's run, which reads
    /// its team's sight and never the grants of the member it acts for.
    pub(crate) grants: Grants,
    pub(crate) tenant: Tenant,
    pub(crate) keys: Keyring,
    pub(crate) changes: Vec<Change>,
    pub(crate) blobs: Option<BlobService>,
    pub(crate) terminals: TerminalSettings,
    pub(crate) pairing_lookups: std::sync::Arc<crate::ops::PairingLookups>,
    pub(crate) device_lookups: std::sync::Arc<crate::credentials::Throttle>,
    pub(crate) github: Option<GitHubService>,
    pub(crate) push: crate::notifications::PushService,
    /// The most bytes the organization's Drives may hold in every version they keep.
    pub(crate) drive_quota: Option<i64>,
    /// Set once the operation reaches outside the database in a way a second run would
    /// repeat, so the registry does not run it again after a deadlock.
    pub(crate) outside: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Whether a signed-in session made the call, rather than a personal access token or an
    /// OAuth token. A worker's runs and the platform itself count as no session.
    pub(crate) session: bool,
}

impl Cx {
    /// Whether a signed-in session made the call, rather than a token: what a person sees in
    /// the web app and a token of the same rights does not.
    pub(crate) fn session(&self) -> bool {
        self.session
    }

    /// The instance's GitHub App, for operations that call GitHub. An operation that writes to
    /// GitHub calls [`Cx::reach_outside`] right before its first writing request.
    pub(crate) fn github(&self) -> Result<&GitHubService> {
        self.github
            .as_ref()
            .ok_or_else(|| Error::invalid_input("this platform does not serve a GitHub App"))
    }

    /// The content store, for operations that keep bytes. An object is stored under the hash
    /// of its content, so an operation run again after a deadlock writes the same object.
    pub fn blobs(&self) -> Result<&BlobService> {
        self.blobs
            .as_ref()
            .ok_or_else(|| Error::internal("no content store is configured"))
    }

    /// The user codes typed on the device page that matched no sign-in, per member.
    pub(crate) fn device_lookups(&self) -> std::sync::Arc<crate::credentials::Throttle> {
        self.device_lookups.clone()
    }

    /// The failed pairing lookups per member. A count is not part of the transaction, so an
    /// operation that used it is not run again after a deadlock.
    pub(crate) fn pairing_lookups(&self) -> std::sync::Arc<crate::ops::PairingLookups> {
        self.reach_outside();
        self.pairing_lookups.clone()
    }

    /// Notes that the operation is about to act on something outside its transaction that a
    /// second run would act on again. From here on no failure is retried or left for the
    /// sweep: a deadlock, or an internal failure such as GitHub answering 5xx or not at all,
    /// answers `outcome_unknown`, and an approved call is recorded as failed.
    pub fn reach_outside(&self) {
        self.outside
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn principal(&self) -> &Principal {
        &self.principal
    }

    /// The private projects and teams the caller's own grants open.
    pub(crate) fn grants(&self) -> &Grants {
        &self.grants
    }

    pub fn tenant(&mut self) -> &mut Tenant {
        &mut self.tenant
    }

    pub fn changed(&mut self, change: Change) {
        self.changes.push(change);
    }
}
