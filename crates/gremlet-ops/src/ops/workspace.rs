//! The workspace policy (architecture section 7.7, ADR-0035): how a project's repositories reach
//! a worker, set on the project and overridden for a worker or a team, and what each worker
//! holds. The most specific setting wins: a team's over a worker's, a worker's over the
//! project's. Sparse paths add up instead: a workspace gets the project's paths plus those of
//! the worker and the team.

use std::collections::BTreeSet;

use gremlet_core::id::{MemberId, ProjectId, ProjectRepositoryId, TeamId, WorkerId};
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::{NewWorkspacePolicy, WorkerRepositoryRow, WorkspacePolicyRow};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::project::{Project, load_project, platform_project};
use super::structure::managers_only;
use super::team::load_team;
use crate::operation::{
    Capability, Change, ChangeKind, Cx, Decision, Effect, Exposure, HttpBinding, Operation,
    OperationDef,
};
use crate::platform::internal;
use gremlet_db::Sight;

const SPARSE_PATHS_MAX: usize = 200;
const SPARSE_PATH_MAX_CHARS: usize = 500;
const DEFAULT_MAX_COLD_WAIT_SECONDS: u32 = 600;
const DEFAULT_KEEP_WARM: u32 = 1;

/// How an issue's workspace is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceMode {
    /// A git worktree per issue from the worker's one mirror of the repository. The default.
    Worktree,
    /// A clone per issue in a container that borrows the worker's objects.
    Clone,
    /// One checkout per project and worker, taken by one writing team at a time.
    Shared,
    /// A member's own checkout on a personal worker, used like the shared one.
    Existing,
}

impl WorkspaceMode {
    /// The feature a worker announces in its Hello when it makes this mode; `worktree` needs
    /// none, and only a worker that runs containers makes `clone`.
    pub fn feature(self) -> Option<&'static str> {
        match self {
            Self::Shared => Some("workspace.shared.v1"),
            Self::Existing => Some("workspace.existing.v1"),
            Self::Clone => Some("workspace.clone.v1"),
            Self::Worktree => None,
        }
    }
}

/// How much of a repository is fetched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FetchShape {
    /// Every commit and every file's contents.
    Full,
    /// Every commit, and file contents only when something asks for them. The default.
    Blobless,
    /// Only recent history, with `fetch_depth` commits. Never a default.
    Shallow,
}

/// What happens to a workspace when its issue closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AfterIssue {
    /// Remove it at once. The default.
    Remove,
    /// Keep the last `keep_warm` closed workspaces of the project on each worker.
    KeepWarm,
}

/// Ignored files when a shared checkout passes to the next team.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IgnoredFiles {
    /// Keep build output for the next team, which is told what was left. The default.
    Keep,
    /// Remove them, so every team starts from a tree with nothing ignored in it.
    Clean,
}

macro_rules! text_enum {
    ($name:ident { $($variant:ident => $text:literal),+ $(,)? }) => {
        impl $name {
            pub fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $text),+ }
            }

            fn parse(text: &str) -> Result<Self> {
                match text {
                    $($text => Ok(Self::$variant),)+
                    other => Err(internal(format!("unknown {} {other:?}", stringify!($name)))),
                }
            }
        }
    };
}

text_enum!(WorkspaceMode { Worktree => "worktree", Clone => "clone", Shared => "shared", Existing => "existing" });
text_enum!(FetchShape { Full => "full", Blobless => "blobless", Shallow => "shallow" });
text_enum!(AfterIssue { Remove => "remove", KeepWarm => "keep_warm" });
text_enum!(IgnoredFiles { Keep => "keep", Clean => "clean" });

/// Fetch shape and paths for one of the project's repositories, where it differs from the
/// policy's own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RepositoryPolicy {
    /// One of the project's repositories.
    pub repository_id: ProjectRepositoryId,
    /// How much of this repository is fetched.
    pub fetch: Option<FetchShape>,
    /// With `shallow`: the number of commits kept.
    pub fetch_depth: Option<u32>,
    /// Directories of this repository to materialize, added to the policy's paths.
    #[serde(default)]
    pub sparse_paths: Vec<String>,
}

/// The settings of one policy row. A null field is not set here and comes from a less specific
/// scope or the default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PolicyFields {
    /// How an issue's workspace is made.
    pub mode: Option<WorkspaceMode>,
    /// How much of each repository is fetched.
    pub fetch: Option<FetchShape>,
    /// With `shallow`: the number of commits kept.
    pub fetch_depth: Option<u32>,
    /// Directories to materialize in every repository (cone-mode sparse checkout). Empty here
    /// and everywhere else means the whole tree.
    pub sparse_paths: Vec<String>,
    /// Per-repository fetch shape and paths.
    pub repositories: Vec<RepositoryPolicy>,
    /// The most workspaces of the project on one worker. Null: no limit.
    pub max_workspaces: Option<u32>,
    /// The most disk the project may use on one worker, in bytes: its mirrors, workspaces, and
    /// parked work. Null: no budget.
    pub disk_budget_bytes: Option<u64>,
    /// What happens to a workspace when its issue closes.
    pub after_issue: Option<AfterIssue>,
    /// With `keep_warm`: how many closed workspaces are kept.
    pub keep_warm: Option<u32>,
    /// Ignored files when a shared checkout passes to the next team.
    pub ignored_files: Option<IgnoredFiles>,
    /// How long a run waits for a worker that already holds the repository before one that
    /// must fetch it is used, in seconds.
    pub max_cold_wait_seconds: Option<u32>,
}

/// Where a policy row applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PolicyScope {
    /// The project's own policy.
    Project,
    /// An override for one worker.
    Worker,
    /// An override for one team.
    Team,
}

/// Where a resolved value comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PolicySource {
    /// Nothing sets it.
    Default,
    /// The project's policy.
    Project,
    /// The worker's override.
    Worker,
    /// The team's override.
    Team,
}

/// One stored policy: the project's, or a worker's or team's override.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct WorkspacePolicy {
    /// The project.
    pub project_id: ProjectId,
    /// Where it applies.
    pub scope: PolicyScope,
    /// With the `team` scope.
    pub team_id: Option<TeamId>,
    /// With the `worker` scope.
    pub worker_id: Option<WorkerId>,
    /// The settings made here.
    pub settings: PolicyFields,
    /// Who set it last.
    pub set_by_member_id: Option<MemberId>,
    /// When it last changed.
    pub updated_at: Timestamp,
}

impl WorkspacePolicy {
    fn from_row(row: WorkspacePolicyRow) -> Result<Self> {
        let repositories: Vec<RepositoryPolicy> =
            serde_json::from_value(row.repositories).map_err(internal)?;
        let scope = match (row.team_id, row.worker_id) {
            (Some(_), _) => PolicyScope::Team,
            (None, Some(_)) => PolicyScope::Worker,
            (None, None) => PolicyScope::Project,
        };
        let count = |value: Option<i32>| value.and_then(|v| u32::try_from(v).ok());
        Ok(Self {
            project_id: ProjectId::from_uuid(row.project_id),
            scope,
            team_id: row.team_id.map(TeamId::from_uuid),
            worker_id: row.worker_id.map(WorkerId::from_uuid),
            settings: PolicyFields {
                mode: row.mode.as_deref().map(WorkspaceMode::parse).transpose()?,
                fetch: row.fetch.as_deref().map(FetchShape::parse).transpose()?,
                fetch_depth: count(row.fetch_depth),
                sparse_paths: row.sparse_paths,
                repositories,
                max_workspaces: count(row.max_workspaces),
                disk_budget_bytes: row.disk_budget_bytes.and_then(|v| u64::try_from(v).ok()),
                after_issue: row
                    .after_issue
                    .as_deref()
                    .map(AfterIssue::parse)
                    .transpose()?,
                keep_warm: count(row.keep_warm),
                ignored_files: row
                    .ignored_files
                    .as_deref()
                    .map(IgnoredFiles::parse)
                    .transpose()?,
                max_cold_wait_seconds: count(row.max_cold_wait_seconds),
            },
            set_by_member_id: row.set_by_member_id.map(MemberId::from_uuid),
            updated_at: row.updated_at.into(),
        })
    }

    fn label(&self) -> String {
        match (self.team_id, self.worker_id) {
            (Some(team), _) => format!("{} for team {team}", self.project_id),
            (None, Some(worker)) => format!("{} for worker {worker}", self.project_id),
            (None, None) => self.project_id.to_string(),
        }
    }
}

/// A resolved value and where it comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Sourced<T> {
    /// The value that applies.
    pub value: T,
    /// The scope that set it.
    pub source: PolicySource,
}

/// A sparse path and the scope that added it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct SourcedPath {
    /// A directory of the repository.
    pub path: String,
    /// The scope that added it.
    pub source: PolicySource,
}

/// How one repository reaches the worker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ResolvedRepository {
    /// The repository.
    pub repository_id: ProjectRepositoryId,
    /// Its remote's URL.
    pub remote_url: String,
    /// How much of it is fetched.
    pub fetch: Sourced<FetchShape>,
    /// With `shallow`: the number of commits kept.
    pub fetch_depth: Option<u32>,
    /// The directories materialized; empty means the whole tree.
    pub sparse_paths: Vec<SourcedPath>,
}

/// The policy that applies to one team on one worker, each value with its source: what a run
/// dispatched there receives in its workspace specification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ResolvedWorkspacePolicy {
    /// The project.
    pub project_id: ProjectId,
    /// The team, when one was named.
    pub team_id: Option<TeamId>,
    /// The worker, when one was named.
    pub worker_id: Option<WorkerId>,
    /// How an issue's workspace is made.
    pub mode: Sourced<WorkspaceMode>,
    /// Each of the project's repositories.
    pub repositories: Vec<ResolvedRepository>,
    /// The most workspaces of the project on the worker; null for no limit.
    pub max_workspaces: Sourced<Option<u32>>,
    /// The project's disk budget on the worker in bytes; null for none.
    pub disk_budget_bytes: Sourced<Option<u64>>,
    /// What happens when an issue closes.
    pub after_issue: Sourced<AfterIssue>,
    /// With `keep_warm`: how many closed workspaces are kept.
    pub keep_warm: Sourced<u32>,
    /// Ignored files when a shared checkout passes on.
    pub ignored_files: Sourced<IgnoredFiles>,
    /// How long to wait for a worker that holds the repository, in seconds.
    pub max_cold_wait_seconds: Sourced<u32>,
}

/// The policy rows of one project, most specific last: project, then workers, then teams.
struct Layers<'a> {
    project: Option<&'a PolicyFields>,
    worker: Option<&'a PolicyFields>,
    team: Option<&'a PolicyFields>,
}

impl Layers<'_> {
    /// From the most specific to the least.
    fn specific_first(&self) -> [(PolicySource, Option<&PolicyFields>); 3] {
        [
            (PolicySource::Team, self.team),
            (PolicySource::Worker, self.worker),
            (PolicySource::Project, self.project),
        ]
    }

    fn pick<T>(&self, field: impl Fn(&PolicyFields) -> Option<T>, default: T) -> Sourced<T> {
        self.specific_first()
            .into_iter()
            .find_map(|(source, fields)| {
                fields
                    .and_then(&field)
                    .map(|value| Sourced { value, source })
            })
            .unwrap_or(Sourced {
                value: default,
                source: PolicySource::Default,
            })
    }
}

impl<'a> Layers<'a> {
    /// The rows that apply to a team on a worker.
    fn of(
        rows: &'a [WorkspacePolicy],
        team_id: Option<TeamId>,
        worker_id: Option<WorkerId>,
    ) -> Self {
        let find = |scope: PolicyScope| {
            rows.iter()
                .find(|row| {
                    row.scope == scope
                        && match scope {
                            PolicyScope::Project => true,
                            PolicyScope::Worker => {
                                worker_id.is_some() && row.worker_id == worker_id
                            }
                            PolicyScope::Team => team_id.is_some() && row.team_id == team_id,
                        }
                })
                .map(|row| &row.settings)
        };
        Self {
            project: find(PolicyScope::Project),
            worker: find(PolicyScope::Worker),
            team: find(PolicyScope::Team),
        }
    }
}

/// The mode that applies to a team on a worker, from the project's stored rows: what placement
/// reads to know whether a run takes the checkout lease (section 7.7).
pub(crate) fn mode_for(
    rows: Vec<WorkspacePolicyRow>,
    team_id: TeamId,
    worker_id: WorkerId,
) -> Result<WorkspaceMode> {
    let rows = rows
        .into_iter()
        .map(WorkspacePolicy::from_row)
        .collect::<Result<Vec<_>>>()?;
    Ok(Layers::of(&rows, Some(team_id), Some(worker_id))
        .pick(|f| f.mode, WorkspaceMode::Worktree)
        .value)
}

/// Resolve the policy for a team on a worker from the project's rows. Pure, so dispatch and the
/// interface agree.
pub fn resolve(
    project: &Project,
    rows: &[WorkspacePolicy],
    team_id: Option<TeamId>,
    worker_id: Option<WorkerId>,
) -> ResolvedWorkspacePolicy {
    let layers = Layers::of(rows, team_id, worker_id);
    let after_issue = layers.pick(|f| f.after_issue, AfterIssue::Remove);
    let keep_warm = match after_issue.value {
        AfterIssue::Remove => Sourced {
            value: 0,
            source: after_issue.source,
        },
        AfterIssue::KeepWarm => layers.pick(|f| f.keep_warm, DEFAULT_KEEP_WARM),
    };
    let repositories = project
        .repositories
        .iter()
        .map(|repository| {
            let own = |fields: &PolicyFields| {
                fields
                    .repositories
                    .iter()
                    .find(|r| r.repository_id == repository.id)
                    .cloned()
            };
            let (fetch, fetch_depth) = layers
                .specific_first()
                .into_iter()
                .find_map(|(source, fields)| {
                    let fields = fields?;
                    own(fields)
                        .and_then(|r| r.fetch.map(|f| (f, r.fetch_depth)))
                        .or_else(|| fields.fetch.map(|f| (f, fields.fetch_depth)))
                        .map(|(value, depth)| (Sourced { value, source }, depth))
                })
                .unwrap_or((
                    Sourced {
                        value: FetchShape::Blobless,
                        source: PolicySource::Default,
                    },
                    None,
                ));
            let mut seen = BTreeSet::new();
            let mut sparse_paths = Vec::new();
            for (source, fields) in layers.specific_first().into_iter().rev() {
                let Some(fields) = fields else { continue };
                let extra = own(fields).map(|r| r.sparse_paths).unwrap_or_default();
                for path in fields.sparse_paths.iter().chain(extra.iter()) {
                    if seen.insert(path.clone()) {
                        sparse_paths.push(SourcedPath {
                            path: path.clone(),
                            source,
                        });
                    }
                }
            }
            ResolvedRepository {
                repository_id: repository.id,
                remote_url: repository.remote_url.clone(),
                fetch_depth: if fetch.value == FetchShape::Shallow {
                    fetch_depth
                } else {
                    None
                },
                fetch,
                sparse_paths,
            }
        })
        .collect();
    ResolvedWorkspacePolicy {
        project_id: project.id,
        team_id,
        worker_id,
        mode: layers.pick(|f| f.mode, WorkspaceMode::Worktree),
        repositories,
        max_workspaces: layers.pick(|f| f.max_workspaces.map(Some), None),
        disk_budget_bytes: layers.pick(|f| f.disk_budget_bytes.map(Some), None),
        after_issue,
        keep_warm,
        ignored_files: layers.pick(|f| f.ignored_files, IgnoredFiles::Keep),
        max_cold_wait_seconds: layers
            .pick(|f| f.max_cold_wait_seconds, DEFAULT_MAX_COLD_WAIT_SECONDS),
    }
}

/// The policy a run of a team receives on a worker, and the project it belongs to, read in
/// the assignment's transaction.
pub(crate) async fn policy_for_run(
    tenant: &mut gremlet_db::Tenant,
    project_id: ProjectId,
    team_id: TeamId,
    worker_id: WorkerId,
) -> Result<(Project, ResolvedWorkspacePolicy)> {
    let row = tenant
        .get_project(project_id.uuid(), &Sight::all())
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::not_found("no project has this id"))?;
    let repositories = tenant
        .list_project_repositories(&[row.id])
        .await
        .map_err(internal)?
        .into_iter()
        .map(super::project::ProjectRepository::from_row)
        .collect::<Result<Vec<_>>>()?;
    let project = Project::from_row(row, repositories)?;
    let rows = tenant
        .list_workspace_policies(project_id.uuid())
        .await
        .map_err(internal)?
        .into_iter()
        .map(WorkspacePolicy::from_row)
        .collect::<Result<Vec<_>>>()?;
    let resolved = resolve(&project, &rows, Some(team_id), Some(worker_id));
    Ok((project, resolved))
}

/// The policy a team of the project gets on each of `workers`, for placement (section 7.7).
pub(crate) async fn placement_policies(
    tenant: &mut gremlet_db::Tenant,
    project_id: ProjectId,
    team_id: TeamId,
    workers: &[WorkerId],
) -> Result<Vec<(WorkerId, ResolvedWorkspacePolicy)>> {
    let project = platform_project(tenant, project_id).await?;
    let rows = tenant
        .list_workspace_policies(project_id.uuid())
        .await
        .map_err(internal)?
        .into_iter()
        .map(WorkspacePolicy::from_row)
        .collect::<Result<Vec<_>>>()?;
    Ok(workers
        .iter()
        .map(|&worker| {
            (
                worker,
                resolve(&project, &rows, Some(team_id), Some(worker)),
            )
        })
        .collect())
}

async fn policies_of(cx: &mut Cx, project_id: ProjectId) -> Result<Vec<WorkspacePolicy>> {
    cx.tenant()
        .list_workspace_policies(project_id.uuid())
        .await
        .map_err(internal)?
        .into_iter()
        .map(WorkspacePolicy::from_row)
        .collect()
}

/// Checks that the team is in the project and the worker in the organization, and with
/// `one_scope` that at most one of them is named.
async fn check_scope(
    cx: &mut Cx,
    project: &Project,
    team_id: Option<TeamId>,
    worker_id: Option<WorkerId>,
    one_scope: bool,
) -> Result<()> {
    if one_scope && team_id.is_some() && worker_id.is_some() {
        return Err(Error::invalid_input(
            "name a team or a worker, not both: an override applies to one of them",
        ));
    }
    if let Some(team_id) = team_id {
        let team = load_team(cx, team_id).await?;
        if team.project_id != project.id {
            return Err(Error::invalid_input("the team is not in this project"));
        }
    }
    if let Some(worker_id) = worker_id
        && !cx
            .tenant()
            .worker_exists(worker_id.uuid())
            .await
            .map_err(internal)?
    {
        return Err(Error::not_found("no worker has this id"));
    }
    Ok(())
}

fn check_paths(field: &str, paths: &[String]) -> Result<Vec<String>> {
    if paths.len() > SPARSE_PATHS_MAX {
        return Err(Error::invalid_input(format!(
            "{field} holds at most {SPARSE_PATHS_MAX} paths"
        )));
    }
    let mut seen = BTreeSet::new();
    let mut checked = Vec::new();
    for path in paths {
        let path = path.trim().trim_end_matches('/');
        let valid = !path.is_empty()
            && path.chars().count() <= SPARSE_PATH_MAX_CHARS
            && !path.starts_with('/')
            && !path.contains(char::from(0))
            && path
                .split('/')
                .all(|part| !part.is_empty() && part != "." && part != "..");
        if !valid {
            return Err(Error::invalid_input(format!(
                "{field} must name directories inside the repository, such as apps/web"
            )));
        }
        if seen.insert(path.to_owned()) {
            checked.push(path.to_owned());
        }
    }
    Ok(checked)
}

fn check_fetch(field: &str, fetch: Option<FetchShape>, depth: Option<u32>) -> Result<()> {
    match (fetch, depth) {
        (Some(FetchShape::Shallow), None) => Err(Error::invalid_input(format!(
            "{field}: a shallow fetch needs fetch_depth"
        ))),
        (Some(FetchShape::Shallow), Some(depth)) if depth == 0 || depth > 1_000_000 => Err(
            Error::invalid_input(format!("{field}: fetch_depth must be 1 to 1000000")),
        ),
        (Some(FetchShape::Shallow), Some(_)) => Ok(()),
        (_, Some(_)) => Err(Error::invalid_input(format!(
            "{field}: fetch_depth goes with a shallow fetch only"
        ))),
        (_, None) => Ok(()),
    }
}

/// Validates settings against the project and returns them normalized.
fn check_fields(project: &Project, mut fields: PolicyFields) -> Result<PolicyFields> {
    check_fetch("fetch", fields.fetch, fields.fetch_depth)?;
    fields.sparse_paths = check_paths("sparse_paths", &fields.sparse_paths)?;
    let mut seen = BTreeSet::new();
    for repository in &mut fields.repositories {
        if !project
            .repositories
            .iter()
            .any(|r| r.id == repository.repository_id)
        {
            return Err(Error::invalid_input(format!(
                "repository {} is not attached to this project",
                repository.repository_id
            )));
        }
        if !seen.insert(repository.repository_id) {
            return Err(Error::invalid_input(format!(
                "repository {} is named twice",
                repository.repository_id
            )));
        }
        check_fetch("repositories", repository.fetch, repository.fetch_depth)?;
        repository.sparse_paths =
            check_paths("repositories.sparse_paths", &repository.sparse_paths)?;
    }
    if fields.max_workspaces.is_some_and(|n| n == 0 || n > 10_000) {
        return Err(Error::invalid_input("max_workspaces must be 1 to 10000"));
    }
    if fields
        .disk_budget_bytes
        .is_some_and(|n| n == 0 || i64::try_from(n).is_err())
    {
        return Err(Error::invalid_input("disk_budget_bytes must be at least 1"));
    }
    if fields.keep_warm.is_some_and(|n| n > 100) {
        return Err(Error::invalid_input("keep_warm must be 0 to 100"));
    }
    if fields.max_cold_wait_seconds.is_some_and(|n| n > 86_400) {
        return Err(Error::invalid_input(
            "max_cold_wait_seconds must be at most 86400",
        ));
    }
    Ok(fields)
}

/// The project whose workspace policy to read.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkspacePolicyGetInput {
    /// The project's identifier.
    pub project_id: ProjectId,
}

/// A project's workspace policy and its overrides.
#[derive(Debug, Serialize, JsonSchema)]
pub struct WorkspacePolicies {
    /// The project.
    pub project_id: ProjectId,
    /// The project's own policy. Null when nothing is set and every value is the default.
    pub project: Option<WorkspacePolicy>,
    /// The overrides for workers and teams, workers first.
    pub overrides: Vec<WorkspacePolicy>,
    /// The project's policy resolved with no override: what applies where nothing differs.
    pub resolved: ResolvedWorkspacePolicy,
}

pub struct WorkspacePolicyGet;

impl Operation for WorkspacePolicyGet {
    type Input = WorkspacePolicyGetInput;
    type Output = WorkspacePolicies;

    const DEF: OperationDef = OperationDef {
        name: "workspace_policy.get",
        summary: "Read a project's workspace policy",
        description: "Returns how the project's repositories reach workers: the project's own \
            policy, the overrides for workers and teams, and the policy that applies where no \
            override does.",
        http: HttpBinding::get("/v1/projects/{project_id}/workspace-policy"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"project_id": "prj_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let project = load_project(cx, input.project_id).await?;
        let rows = policies_of(cx, project.id).await?;
        let resolved = resolve(&project, &rows, None, None);
        let (own, overrides): (Vec<_>, Vec<_>) = rows
            .into_iter()
            .partition(|row| row.scope == PolicyScope::Project);
        Ok(WorkspacePolicies {
            project_id: project.id,
            project: own.into_iter().next(),
            overrides,
            resolved,
        })
    }
}

/// A scope's workspace policy. Every setting not given is cleared at this scope and comes from a
/// less specific one.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkspacePolicySetInput {
    /// The project's identifier.
    pub project_id: ProjectId,
    /// Set an override for this team of the project.
    pub team_id: Option<TeamId>,
    /// Set an override for this worker.
    pub worker_id: Option<WorkerId>,
    /// How an issue's workspace is made: worktree, clone, shared, or existing.
    pub mode: Option<WorkspaceMode>,
    /// How much of each repository is fetched: full, blobless, or shallow.
    pub fetch: Option<FetchShape>,
    /// With a shallow fetch: the number of commits kept.
    pub fetch_depth: Option<u32>,
    /// Directories to materialize, such as apps/web. At most 200.
    #[serde(default)]
    pub sparse_paths: Vec<String>,
    /// Per-repository fetch shape and paths.
    #[serde(default)]
    pub repositories: Vec<RepositoryPolicy>,
    /// The most workspaces of the project on one worker, 1 to 10000.
    pub max_workspaces: Option<u32>,
    /// The most disk the project may use on one worker, in bytes.
    pub disk_budget_bytes: Option<u64>,
    /// What happens to a workspace when its issue closes: remove or keep_warm.
    pub after_issue: Option<AfterIssue>,
    /// With keep_warm: how many closed workspaces are kept, 0 to 100.
    pub keep_warm: Option<u32>,
    /// Ignored files when a shared checkout passes on: keep or clean.
    pub ignored_files: Option<IgnoredFiles>,
    /// How long to wait for a worker that already holds the repository, in seconds.
    pub max_cold_wait_seconds: Option<u32>,
}

pub struct WorkspacePolicySet;

impl Operation for WorkspacePolicySet {
    type Input = WorkspacePolicySetInput;
    type Output = WorkspacePolicy;

    const DEF: OperationDef = OperationDef {
        name: "workspace_policy.set",
        summary: "Set a project's workspace policy or an override",
        description: "Sets the project's workspace policy, or with team_id or worker_id an \
            override for that team or worker, replacing what that scope had. A setting left out \
            comes from a less specific scope: a team's setting wins over a worker's, and a \
            worker's over the project's. Sparse paths add up across scopes. A new mode applies \
            to workspaces made from then on. Owners, admins, and teams granted projects.manage.",
        http: HttpBinding::post("/v1/projects/{project_id}/workspace-policy"),
        capability: Capability::Projects,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"project_id": "prj_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "fetch": "blobless", "sparse_paths": ["apps/web", "packages/ui"], "max_workspaces": 3, "disk_budget_bytes": 128849018880}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(
            cx,
            Self::DEF.capability,
            "set workspace policies",
        ))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let project = load_project(cx, input.project_id).await?;
        if project.archived_at.is_some() {
            return Err(Error::conflict("the project is archived"));
        }
        check_scope(cx, &project, input.team_id, input.worker_id, true).await?;
        let fields = check_fields(
            &project,
            PolicyFields {
                mode: input.mode,
                fetch: input.fetch,
                fetch_depth: input.fetch_depth,
                sparse_paths: input.sparse_paths,
                repositories: input.repositories,
                max_workspaces: input.max_workspaces,
                disk_budget_bytes: input.disk_budget_bytes,
                after_issue: input.after_issue,
                keep_warm: input.keep_warm,
                ignored_files: input.ignored_files,
                max_cold_wait_seconds: input.max_cold_wait_seconds,
            },
        )?;
        let existed = policies_of(cx, project.id)
            .await?
            .iter()
            .any(|row| row.team_id == input.team_id && row.worker_id == input.worker_id);
        let member_id = cx.principal().member_id();
        let repositories = serde_json::to_value(&fields.repositories).map_err(internal)?;
        let count = |value: Option<u32>| value.and_then(|v| i32::try_from(v).ok());
        let row = cx
            .tenant()
            .put_workspace_policy(&NewWorkspacePolicy {
                id: uuid::Uuid::now_v7(),
                project_id: project.id.uuid(),
                team_id: input.team_id.map(TeamId::uuid),
                worker_id: input.worker_id.map(WorkerId::uuid),
                mode: fields.mode.map(WorkspaceMode::as_str),
                fetch: fields.fetch.map(FetchShape::as_str),
                fetch_depth: count(fields.fetch_depth),
                sparse_paths: &fields.sparse_paths,
                repositories: &repositories,
                max_workspaces: count(fields.max_workspaces),
                disk_budget_bytes: fields.disk_budget_bytes.and_then(|v| i64::try_from(v).ok()),
                after_issue: fields.after_issue.map(AfterIssue::as_str),
                keep_warm: count(fields.keep_warm),
                ignored_files: fields.ignored_files.map(IgnoredFiles::as_str),
                max_cold_wait_seconds: count(fields.max_cold_wait_seconds),
                set_by_member_id: Some(member_id.uuid()),
            })
            .await
            .map_err(internal)?;
        let id = row.id;
        let policy = WorkspacePolicy::from_row(row)?;
        cx.changed(
            Change::new(
                "workspace_policy",
                id,
                if existed {
                    ChangeKind::Updated
                } else {
                    ChangeKind::Created
                },
                policy.label(),
                &policy,
            )?
            .within(
                if policy.team_id.is_some() {
                    "team"
                } else {
                    "project"
                },
                &policy
                    .team_id
                    .map_or_else(|| policy.project_id.to_string(), |team| team.to_string()),
            ),
        );
        Ok(policy)
    }
}

/// The scope whose policy to clear.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkspacePolicyClearInput {
    /// The project's identifier.
    pub project_id: ProjectId,
    /// Clear the override for this team.
    pub team_id: Option<TeamId>,
    /// Clear the override for this worker.
    pub worker_id: Option<WorkerId>,
}

pub struct WorkspacePolicyClear;

impl Operation for WorkspacePolicyClear {
    type Input = WorkspacePolicyClearInput;
    type Output = WorkspacePolicy;

    const DEF: OperationDef = OperationDef {
        name: "workspace_policy.clear",
        summary: "Clear a workspace policy or an override",
        description: "Removes the override for a team or a worker, or without either the \
            project's own policy, and returns what was removed. Its settings then come from \
            the less specific scope or the defaults. Owners, admins, and teams granted projects.manage.",
        http: HttpBinding::post("/v1/projects/{project_id}/workspace-policy/clear"),
        capability: Capability::Projects,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"project_id": "prj_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d31"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(
            cx,
            Self::DEF.capability,
            "clear workspace policies",
        ))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let project = load_project(cx, input.project_id).await?;
        check_scope(cx, &project, input.team_id, input.worker_id, true).await?;
        let Some(row) = cx
            .tenant()
            .delete_workspace_policy(
                project.id.uuid(),
                input.team_id.map(TeamId::uuid),
                input.worker_id.map(WorkerId::uuid),
            )
            .await
            .map_err(internal)?
        else {
            return Err(Error::not_found("this scope has no workspace policy set"));
        };
        let id = row.id;
        let policy = WorkspacePolicy::from_row(row)?;
        cx.changed(
            Change::new(
                "workspace_policy",
                id,
                ChangeKind::Deleted,
                policy.label(),
                &policy,
            )?
            .within(
                if policy.team_id.is_some() {
                    "team"
                } else {
                    "project"
                },
                &policy
                    .team_id
                    .map_or_else(|| policy.project_id.to_string(), |team| team.to_string()),
            ),
        );
        Ok(policy)
    }
}

/// The team and worker to resolve the policy for.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkspacePolicyResolveInput {
    /// The project's identifier.
    pub project_id: ProjectId,
    /// A team of the project.
    pub team_id: Option<TeamId>,
    /// A worker.
    pub worker_id: Option<WorkerId>,
}

pub struct WorkspacePolicyResolve;

impl Operation for WorkspacePolicyResolve {
    type Input = WorkspacePolicyResolveInput;
    type Output = ResolvedWorkspacePolicy;

    const DEF: OperationDef = OperationDef {
        name: "workspace_policy.resolve",
        summary: "Resolve the workspace policy for a team on a worker",
        description: "Returns the workspace policy that applies to a team of the project on a \
            worker, each value with the scope it comes from: the team, the worker, the project, \
            or the default. This is what a run of that team on that worker receives.",
        http: HttpBinding::get("/v1/projects/{project_id}/workspace-policy/resolved"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"project_id": "prj_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let project = load_project(cx, input.project_id).await?;
        check_scope(cx, &project, input.team_id, input.worker_id, false).await?;
        let rows = policies_of(cx, project.id).await?;
        Ok(resolve(&project, &rows, input.team_id, input.worker_id))
    }
}

/// A project repository a worker holds, as its heartbeats report it.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct WorkerRepository {
    /// The worker.
    pub worker_id: WorkerId,
    /// The project's repository.
    pub repository_id: ProjectRepositoryId,
    /// Its remote's URL.
    pub remote_url: String,
    /// How much of it the worker's mirror holds.
    pub fetch: FetchShape,
    /// The mirror's size on disk.
    pub size_bytes: u64,
    /// When the worker last fetched it.
    pub last_fetch_at: Option<Timestamp>,
    /// How long the mirror's first fetch took, in milliseconds: the estimate for a worker that
    /// must fetch it.
    pub clone_millis: u64,
    /// Whether the worker keeps a checkout of the default branch for copy-on-write copies.
    pub warm_checkout: bool,
    /// Set when the worker uses a member's existing checkout of the repository, registered on
    /// the machine by its owner: the path it is used at, as it is, with no mirror.
    pub checkout_path: Option<String>,
    /// When the worker last reported it.
    pub updated_at: Timestamp,
}

impl WorkerRepository {
    fn from_row(row: WorkerRepositoryRow) -> Result<Self> {
        Ok(Self {
            worker_id: WorkerId::from_uuid(row.worker_id),
            repository_id: ProjectRepositoryId::from_uuid(row.repository_id),
            remote_url: row.remote_url,
            fetch: FetchShape::parse(&row.fetch)?,
            size_bytes: u64::try_from(row.size_bytes).unwrap_or(0),
            last_fetch_at: row.last_fetch_at.map(Into::into),
            clone_millis: u64::try_from(row.clone_millis).unwrap_or(0),
            warm_checkout: row.warm_checkout,
            checkout_path: row.checkout_path,
            updated_at: row.updated_at.into(),
        })
    }
}

/// The project, and optionally one worker.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkerRepositoryListInput {
    /// The project's identifier.
    pub project_id: ProjectId,
    /// Only this worker.
    pub worker_id: Option<WorkerId>,
}

/// The workers that hold a project's repositories.
#[derive(Debug, Serialize, JsonSchema)]
pub struct WorkerRepositoryPage {
    /// One row per worker and repository, in the order the repositories were attached.
    pub items: Vec<WorkerRepository>,
}

pub struct WorkerRepositoryList;

impl Operation for WorkerRepositoryList {
    type Input = WorkerRepositoryListInput;
    type Output = WorkerRepositoryPage;

    const DEF: OperationDef = OperationDef {
        name: "worker_repository.list",
        summary: "List the workers that hold a project's repositories",
        description: "Lists, per worker, the project's repositories it holds a copy of, with \
            the copy's size, its fetch shape, when it was last fetched, and how long the first \
            fetch took. Placement prefers these workers to one that would have to fetch.",
        http: HttpBinding::get("/v1/projects/{project_id}/worker-repositories"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"project_id": "prj_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let project = load_project(cx, input.project_id).await?;
        let items = cx
            .tenant()
            .list_worker_repositories(project.id.uuid(), input.worker_id.map(WorkerId::uuid))
            .await
            .map_err(internal)?
            .into_iter()
            .map(WorkerRepository::from_row)
            .collect::<Result<_>>()?;
        Ok(WorkerRepositoryPage { items })
    }
}

/// The feature a worker announces when it fetches repositories ahead of a move.
pub const PREFETCH_FEATURE: &str = "workspace.prefetch.v1";

/// How long an acknowledged prefetch counts. One older than this is asked again, so that a move
/// cuts over onto mirrors fetched minutes before rather than days.
const PREFETCH_FRESH: time::Duration = time::Duration::minutes(15);

impl FetchShape {
    /// A mirror fetched in this shape serves a workspace that needs `needed`.
    fn covers(self, needed: Self) -> bool {
        let rank = |shape: Self| match shape {
            Self::Shallow => 0,
            Self::Blobless => 1,
            Self::Full => 2,
        };
        rank(self) >= rank(needed)
    }
}

/// The project, the worker that is the target of a move, and the team that moves.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkerRepositoryPrefetchInput {
    /// The project whose repositories are fetched.
    pub project_id: ProjectId,
    /// The worker that fetches them.
    pub worker_id: WorkerId,
    /// The team that moves: its workspace policy on the worker says how much of each repository
    /// is fetched. Without it, the project's policy on the worker.
    pub team_id: Option<TeamId>,
}

/// One repository of the project on the target worker.
#[derive(Debug, Serialize, JsonSchema)]
pub struct PrefetchedRepository {
    /// The repository.
    pub repository_id: ProjectRepositoryId,
    /// Its remote's URL.
    pub remote_url: String,
    /// How much of it the team's workspaces need.
    pub fetch: FetchShape,
    /// The worker holds it in that shape or a more complete one, and acknowledged the prefetch.
    pub current: bool,
    /// When the worker last fetched it, by the worker's clock; null when it does not hold it.
    pub last_fetch_at: Option<Timestamp>,
    /// The size of the worker's copy in bytes; 0 when it does not hold it.
    pub size_bytes: u64,
}

/// What the target worker holds of a project's repositories, measured against a prefetch.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Prefetch {
    /// The project.
    pub project_id: ProjectId,
    /// The worker.
    pub worker_id: WorkerId,
    /// When the prefetch was asked of the worker: by this call, or by one shortly before. Null
    /// only in a move's preflight, which asks nothing, when none was ever asked.
    pub requested_at: Option<Timestamp>,
    /// When the worker acknowledged it, once every repository was fetched; null while it
    /// fetches, or while it is offline.
    pub fetched_at: Option<Timestamp>,
    /// Every repository is current: a move can cut over to the worker now.
    pub current: bool,
    /// Each of the project's repositories, in the order they were attached.
    pub repositories: Vec<PrefetchedRepository>,
}

/// What the worker holds of the project's repositories, in the shapes `policy` needs, measured
/// against the worker's latest prefetch. With `ask`, a prefetch is asked of the worker first
/// when none is under way and the latest is older than 15 minutes.
pub(crate) async fn prefetch(
    tenant: &mut gremlet_db::Tenant,
    project: &Project,
    policy: &ResolvedWorkspacePolicy,
    worker_id: uuid::Uuid,
    ask: bool,
) -> Result<Prefetch> {
    let project_key = project.id.to_string();
    let latest = tenant
        .latest_prefetch(worker_id, &project_key)
        .await
        .map_err(internal)?;
    let now = time::OffsetDateTime::now_utc();
    let (requested_at, fetched_at) = match latest {
        Some((created, acked)) if acked.is_none_or(|_| now - created < PREFETCH_FRESH) => {
            (Some(created), acked)
        }
        Some((created, acked)) if !ask => (Some(created), acked),
        None if !ask => (None, None),
        _ => {
            crate::runs::queue(
                tenant,
                worker_id,
                None,
                None,
                &crate::runs::Command::Prefetch(crate::runs::PrefetchCommand {
                    project_id: project_key.clone(),
                    repositories: crate::runs::repository_specs(project, policy, false),
                }),
            )
            .await?;
            let queued = tenant
                .latest_prefetch(worker_id, &project_key)
                .await
                .map_err(internal)?
                .ok_or_else(|| Error::internal("the prefetch just asked is not stored"))?;
            (Some(queued.0), None)
        }
    };
    let held = tenant
        .list_worker_repositories(project.id.uuid(), Some(worker_id))
        .await
        .map_err(internal)?
        .into_iter()
        .map(WorkerRepository::from_row)
        .collect::<Result<Vec<_>>>()?;
    let repositories: Vec<PrefetchedRepository> = policy
        .repositories
        .iter()
        .map(|resolved| {
            let holding = held
                .iter()
                .find(|h| h.repository_id == resolved.repository_id);
            PrefetchedRepository {
                repository_id: resolved.repository_id,
                remote_url: resolved.remote_url.clone(),
                fetch: resolved.fetch.value,
                current: fetched_at.is_some()
                    && holding.is_some_and(|h| h.fetch.covers(resolved.fetch.value)),
                last_fetch_at: holding.and_then(|h| h.last_fetch_at),
                size_bytes: holding.map_or(0, |h| h.size_bytes),
            }
        })
        .collect();
    Ok(Prefetch {
        project_id: project.id,
        worker_id: WorkerId::from_uuid(worker_id),
        requested_at: requested_at.map(Into::into),
        fetched_at: fetched_at.map(Into::into),
        current: repositories.iter().all(|r| r.current),
        repositories,
    })
}

pub struct WorkerRepositoryPrefetch;

impl Operation for WorkerRepositoryPrefetch {
    type Input = WorkerRepositoryPrefetchInput;
    type Output = Prefetch;

    const DEF: OperationDef = OperationDef {
        name: "worker_repository.prefetch",
        summary: "Fetch a project's repositories onto a worker ahead of a move",
        description: "Asks a worker to fetch the project's repositories into its copies, without \
            making a workspace, so that an issue moved there does not wait for a clone. Issues \
            keep running where they are meanwhile. Answers what the worker holds: a repository \
            is current once the worker holds it in the shape the team's workspaces need and has \
            acknowledged the prefetch, and the move cuts over when every repository is current. \
            Calling it again while the worker fetches asks nothing new; once a prefetch is more \
            than 15 minutes old, the next call asks for a fresh one. The worker must announce \
            the feature workspace.prefetch.v1. Owners and admins only.",
        http: HttpBinding::post("/v1/projects/{project_id}/worker-repositories/prefetch"),
        capability: Capability::Workers,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"project_id": "prj_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "worker_id": "wkr_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(
            cx,
            Self::DEF.capability,
            "fetch repositories onto a worker",
        ))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let project = load_project(cx, input.project_id).await?;
        if project.archived_at.is_some() {
            return Err(Error::conflict("the project is archived"));
        }
        check_scope(cx, &project, input.team_id, Some(input.worker_id), false).await?;
        let worker = cx
            .tenant()
            .worker(input.worker_id.uuid())
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::not_found("no worker has this id"))?;
        if worker.revoked_at.is_some() {
            return Err(Error::conflict("the worker was removed"));
        }
        if !worker.features.iter().any(|f| f == PREFETCH_FEATURE) {
            return Err(Error::conflict(
                "the worker cannot fetch repositories ahead of a move: update it to a version \
                 that announces workspace.prefetch.v1",
            ));
        }
        if project.repositories.is_empty() {
            return Err(Error::conflict("the project has no repositories"));
        }
        let rows = policies_of(cx, project.id).await?;
        let policy = resolve(&project, &rows, input.team_id, Some(input.worker_id));
        let prefetch = prefetch(cx.tenant(), &project, &policy, worker.id, true).await?;
        cx.changed(Change::new(
            "worker",
            worker.id,
            ChangeKind::Updated,
            format!("{} {} {}", input.worker_id, worker.hostname, project.key),
            &prefetch,
        )?);
        Ok(prefetch)
    }
}
