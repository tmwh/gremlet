//! Moving a team, or one of its issues, to another worker (architecture section 6.6, WRK-12,
//! TEAM-10, WP-14).
//!
//! A move is a row the orchestrator advances on every pass. It waits until the target has a
//! credential for the team's harness, with an ask to whoever can give it one; it fetches the
//! repositories on the target while the issues keep running on their source; then it cuts over.
//! A hold with reason moving stops the runs, each issue's workspace is checkpointed on its
//! source, and the target is set. The run that next starts on the target restores the session
//! and the workspace from the platform's copies, as any run placed on another worker does. The
//! source keeps its copy until the target has restored the issue, or for SOURCE_COPY_KEPT after
//! the cut-over; nothing reads it again.

use gremlet_core::id::{
    AskId, CheckpointId, HoldId, IssueId, MemberId, ProjectId, RelocationId, RunId, TeamId,
    WorkerId,
};
use gremlet_core::model::{
    HoldReason, HoldScope, RelocationIssueState, RelocationState, Role, RunBlockedReason, RunState,
    StopReason, TriggerKind,
};
use gremlet_core::principal::Principal;
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::Sight;
use gremlet_db::{
    NewAsk, NewHold, PlacementRunRow, RelocationIssueRow, RelocationRow, SourceCopyRow, TeamRow,
    Tenant, WorkerRow,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::guards::place_candidate;
use crate::isolation::Step;
use crate::operation::{Audience, Change, ChangeKind};
use crate::ops::workspace::{Prefetch, WorkspaceMode, prefetch};
use crate::ops::{PREFETCH_FEATURE, issue_view, placement_policies, policy_for_run};
use crate::orchestration::{Placement, Source, Work, add_trigger, end_run, stop_run};
use crate::platform::{Platform, internal};
use crate::runs::{
    CancelCommand, CancelReason, CheckpointWorkspaceCommand, Command, DestroyWorkspaceCommand,
    notice, queue, wire_attempt,
};
use crate::sessions::UNKNOWN_GIT_OPERATION;

/// How long a source keeps its copy of an issue that moved and has not run on the target since
/// (section 6.6). The copy is a safety net only: nothing reads it after the cut-over.
pub const SOURCE_COPY_KEPT: Duration = Duration::days(7);

/// The most moves, and source copies, one pass looks at.
const BATCH: i64 = 50;

/// How long the cut-over waits for a connected source to checkpoint an issue's workspace before
/// it moves the issue with its last checkpoint, as it does when the source is away.
const CHECKPOINT_WAIT: Duration = Duration::minutes(10);

/// The outcome detail of a run a move ended without its worker.
const MOVED: &str = "moving";

/// Where a move goes: one worker, or a pool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Target {
    pub worker_id: Option<Uuid>,
    pub pool: Option<String>,
}

impl Target {
    fn of(row: &RelocationRow) -> Self {
        Self {
            worker_id: row.target_worker_id,
            pool: row.target_pool.clone(),
        }
    }
}

/// Why a move cannot go ahead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RelocationCause {
    /// The target has no login for the team's harness and the organization has no key for it.
    /// The move waits for one.
    CredentialMissing,
    /// The target does not offer the team's harness at a version the team accepts.
    HarnessMissing,
    /// The placement rules do not let the team's runs go to the target.
    NoWorker,
    /// The target worker is away.
    WorkerOffline,
    /// The target is shared and does not run attempts in containers.
    ContainerRuntimeMissing,
    /// The workspace policy on the target uses a member's own checkout, and the target reports
    /// none of the project's repositories.
    ExistingCheckoutUnlinked,
    /// The target is another member's personal worker.
    PersonalWorker,
    /// The target worker was removed.
    WorkerRemoved,
    /// A checkout of the issue's workspace is in the middle of a merge, rebase, cherry-pick, or
    /// revert.
    GitOperation,
    /// The issue's checkout on its source is shared with work that does not move.
    SharedCheckout,
    /// The team already has a move under way.
    AlreadyMoving,
    /// The work is on the target already.
    AlreadyThere,
}

impl RelocationCause {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::CredentialMissing => "credential_missing",
            Self::HarnessMissing => "harness_missing",
            Self::NoWorker => "no_worker",
            Self::WorkerOffline => "worker_offline",
            Self::ContainerRuntimeMissing => "container_runtime_missing",
            Self::ExistingCheckoutUnlinked => "existing_checkout_unlinked",
            Self::PersonalWorker => "personal_worker",
            Self::WorkerRemoved => "worker_removed",
            Self::GitOperation => "git_operation",
            Self::SharedCheckout => "shared_checkout",
            Self::AlreadyMoving => "already_moving",
            Self::AlreadyThere => "already_there",
        }
    }
}

/// One thing that keeps a move from going ahead, with the action that clears it.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct RelocationBlocker {
    /// The cause.
    pub cause: RelocationCause,
    /// The issue the cause is on; null when it is the target's or the team's.
    pub issue_id: Option<IssueId>,
    /// What is wrong and how to clear it, in plain words.
    pub text: String,
    /// The operation that clears it; null when only the source or time clears it.
    pub action: Option<String>,
    /// Whether the caller may take that action.
    pub may_act: bool,
    /// Who may take it.
    pub actors: Option<String>,
    /// The move under way that keeps this one from going ahead, for `already_moving`; null for
    /// every other cause.
    pub relocation_id: Option<RelocationId>,
}

/// Whether an issue continues its session on the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SessionPlan {
    /// The team's session of the issue is restored on the target and continues.
    Resume,
    /// The team has no session of the issue yet; its first run starts one.
    New,
}

/// The checkpoint an issue would move with now.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PlannedCheckpoint {
    /// The checkpoint.
    pub checkpoint_id: CheckpointId,
    /// When it was taken.
    pub taken_at: Timestamp,
    /// Files left out of it for their size, relative to the workspace root. They stay behind.
    pub skipped: Vec<String>,
    /// The git operation a checkout was in the middle of: merge, rebase, cherry_pick, or
    /// revert. Null when none.
    pub git_operation: Option<String>,
}

/// One issue a move takes.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PlannedIssue {
    /// The issue.
    pub issue_id: IssueId,
    /// The worker that holds its workspace now; null when none does.
    pub source_worker_id: Option<WorkerId>,
    /// Whether that worker is connected. A move off a worker that is away goes from the
    /// platform's copies and loses what the worker did after its last checkpoint.
    pub source_online: bool,
    /// Its run that the move would stop; null when none is under way.
    pub run_id: Option<RunId>,
    /// Whether its session continues on the target.
    pub session: SessionPlan,
    /// The checkpoint it would move with if its worker were away now; null when its workspace
    /// was never checkpointed. A cut-over takes a fresh one from a connected source.
    pub checkpoint: Option<PlannedCheckpoint>,
    /// What the move cannot know about the issue's workspace and what it does about it, in
    /// plain words; null when nothing.
    pub notice: Option<String>,
}

/// What a move would do, and what keeps it from going ahead.
pub(crate) struct Assessment {
    pub blocking: Vec<RelocationBlocker>,
    pub issues: Vec<PlannedIssue>,
    pub repositories: Option<Prefetch>,
}

impl Assessment {
    /// Every cause is a missing credential: the move may start and wait for one.
    pub fn waits_for_credential(&self) -> bool {
        !self.blocking.is_empty()
            && self
                .blocking
                .iter()
                .all(|b| b.cause == RelocationCause::CredentialMissing)
    }
}

fn blocker(cause: RelocationCause, issue_id: Option<Uuid>, text: String) -> RelocationBlocker {
    RelocationBlocker {
        cause,
        issue_id: issue_id.map(IssueId::from_uuid),
        text,
        action: None,
        may_act: false,
        actors: None,
        relocation_id: None,
    }
}

/// How a worker is named to people: its name, or its host name when it has none.
fn worker_label(worker: &WorkerRow) -> String {
    worker
        .name
        .clone()
        .unwrap_or_else(|| worker.hostname.clone())
}

/// How a worker is named to people, by its id; "its worker" when it is gone.
pub(crate) async fn worker_name(tenant: &mut Tenant, id: Uuid) -> Result<String> {
    Ok(tenant
        .worker(id)
        .await
        .map_err(internal)?
        .map_or_else(|| "its worker".to_owned(), |worker| worker_label(&worker)))
}

/// How a move's target is named to people: the worker, or "the pool …".
async fn place_of(tenant: &mut Tenant, target: &Target) -> Result<String> {
    match (target.worker_id, &target.pool) {
        (Some(worker), _) => worker_name(tenant, worker).await,
        (None, Some(pool)) => Ok(format!("the pool {pool}")),
        (None, None) => Ok("the target".to_owned()),
    }
}

/// Issue keys by id, as people know the issues, for a reader who may see a private project's;
/// otherwise the id. The texts go to the whole organization in the move's change.
async fn keys_of(tenant: &mut Tenant, ids: &[Uuid]) -> Result<HashMap<Uuid, String>> {
    let mut keys: HashMap<Uuid, String> = tenant
        .issue_keys(ids, &Sight::default())
        .await
        .map_err(internal)?
        .into_iter()
        .collect();
    for id in ids {
        keys.entry(*id)
            .or_insert_with(|| IssueId::from_uuid(*id).to_string());
    }
    Ok(keys)
}

/// Who clears a cause only the target's keeper can: its owner for a personal worker, owners
/// and admins for a shared worker or a pool.
fn keepers(worker: Option<&WorkerRow>) -> String {
    match worker {
        Some(worker) if worker.owner_member_id.is_some() => {
            format!("The owner of {}", worker_label(worker))
        }
        _ => "Owners and admins".to_owned(),
    }
}

fn is_manager(viewer: Option<&Principal>) -> bool {
    viewer.is_some_and(|viewer| {
        matches!(viewer, Principal::Member { .. })
            && matches!(viewer.role(), Role::Owner | Role::Admin)
    })
}

/// The placement rules' answer for the team's runs on the target, mapped to a cause; None when
/// the target may take them now or once it has room.
fn placement_cause(reason: RunBlockedReason) -> Option<RelocationCause> {
    match reason {
        RunBlockedReason::AccountLimited
        | RunBlockedReason::Capacity
        | RunBlockedReason::DiskPressure
        | RunBlockedReason::WorkspaceLimit
        | RunBlockedReason::CheckoutBusy
        | RunBlockedReason::CheckoutDirty
        | RunBlockedReason::CheckoutUnfinished => None,
        RunBlockedReason::AccountMissing
        | RunBlockedReason::ProviderKeyMissing
        | RunBlockedReason::ProviderLoginOnly
        | RunBlockedReason::ContainerLoginUnsupported
        | RunBlockedReason::LoginProviderMismatch => Some(RelocationCause::CredentialMissing),
        RunBlockedReason::WorkerOffline => Some(RelocationCause::WorkerOffline),
        RunBlockedReason::HarnessMissing => Some(RelocationCause::HarnessMissing),
        RunBlockedReason::ContainerRuntimeMissing | RunBlockedReason::HostRuntimeShared => {
            Some(RelocationCause::ContainerRuntimeMissing)
        }
        _ => Some(RelocationCause::NoWorker),
    }
}

/// What a placement cause means on the target, named as `place`: a worker, or a pool.
fn placement_text(cause: RelocationCause, harness: &str, place: &str, pool: bool) -> String {
    match (cause, pool) {
        (RelocationCause::CredentialMissing, false) => format!(
            "{place} has no login for {harness} that can serve the team, and the organization \
             has no key for it. Sign {place} in, or set the organization's key; the move goes \
             on by itself once one is there."
        ),
        (RelocationCause::CredentialMissing, true) => format!(
            "No worker of {place} has a login for {harness} that can serve the team, and the \
             organization has no key for it. Sign one of them in, or set the organization's \
             key; the move goes on by itself once one is there."
        ),
        (RelocationCause::WorkerOffline, false) => format!("{place} is away."),
        (RelocationCause::WorkerOffline, true) => format!("No worker of {place} is connected."),
        (RelocationCause::HarnessMissing, false) => {
            format!("{place} does not offer {harness} at a version the team accepts.")
        }
        (RelocationCause::HarnessMissing, true) => {
            format!("No worker of {place} offers {harness} at a version the team accepts.")
        }
        (RelocationCause::ContainerRuntimeMissing, false) => format!(
            "{place} is shared and does not run attempts in containers; a shared worker never \
             runs a team's work on its host."
        ),
        (RelocationCause::ContainerRuntimeMissing, true) => format!(
            "The workers of {place} are shared and do not run attempts in containers; a shared \
             worker never runs a team's work on its host."
        ),
        (RelocationCause::ExistingCheckoutUnlinked, _) => format!(
            "The workspace policy on {place} works in a member's own checkout, and {place} has \
             no linked folder for the project's repositories."
        ),
        _ => format!("The placement rules do not let the team's runs go to {place}."),
    }
}

/// What moving the team's open issues, or only `issue`, to `target` would do now, and every
/// cause that keeps it from going ahead. `viewer` is the person asking; the orchestrator passes
/// none. `moving` is the move being advanced, which does not count as one under way.
pub(crate) async fn assess(
    tenant: &mut Tenant,
    team: &TeamRow,
    issue: Option<Uuid>,
    target: &Target,
    viewer: Option<&Principal>,
    moving: Option<Uuid>,
) -> Result<Assessment> {
    let now = OffsetDateTime::now_utc();
    let mut blocking = Vec::new();
    let issues = match issue {
        Some(issue) => vec![issue],
        None => tenant
            .open_issues_of_team(team.id)
            .await
            .map_err(internal)?,
    };
    if let Some(under_way) = tenant
        .unfinished_relocation(team.id)
        .await
        .map_err(internal)?
        && Some(under_way.id) != moving
    {
        let mut found = blocker(
            RelocationCause::AlreadyMoving,
            None,
            "The team already has a move under way; wait for it to end, or cancel it.".to_owned(),
        );
        found.relocation_id = Some(RelocationId::from_uuid(under_way.id));
        found.action = Some("relocation.cancel".to_owned());
        found.actors = Some(
            "Owners and admins, the member responsible for the team, and whoever asked for that \
             move"
                .to_owned(),
        );
        found.may_act = is_manager(viewer)
            || viewer.is_some_and(|viewer| {
                let member = viewer.member_id().uuid();
                member == team.responsible_member_id || member == under_way.requested_by_member_id
            });
        blocking.push(found);
    }
    let keys = keys_of(tenant, &issues).await?;
    let place = place_of(tenant, target).await?;
    let worker = match target.worker_id {
        Some(id) => Some(
            tenant
                .worker(id)
                .await
                .map_err(internal)?
                .ok_or_else(|| Error::not_found("no worker has this id"))?,
        ),
        None => None,
    };
    if let Some(worker) = &worker {
        if worker.revoked_at.is_some() {
            blocking.push(blocker(
                RelocationCause::WorkerRemoved,
                None,
                format!("{place} was removed."),
            ));
        }
        if let Some(owner) = worker.owner_member_id
            && let Some(viewer) = viewer
            && !is_manager(Some(viewer))
            && viewer.member_id().uuid() != owner
        {
            blocking.push(blocker(
                RelocationCause::PersonalWorker,
                None,
                format!(
                    "{place} is another member's personal worker; only its owner, or an owner or \
                     admin, moves work there."
                ),
            ));
        }
    }

    let project = tenant
        .get_project(team.project_id, &Sight::all())
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::not_found("no project has this id"))?;
    let mut candidates = Vec::new();
    for issue in &issues {
        if let Some(run) = tenant
            .placement_candidate(*issue, team.id)
            .await
            .map_err(internal)?
        {
            candidates.push((Some(*issue), run));
        }
    }
    if candidates.is_empty() {
        candidates.push((
            None,
            PlacementRunRow {
                id: Uuid::now_v7(),
                issue_id: Uuid::nil(),
                team_id: team.id,
                project_id: team.project_id,
                responsible_member_id: team.responsible_member_id,
                harness: team.harness.clone(),
                harness_version_pin: team.harness_version_pin.clone(),
                target_worker_id: None,
                target_pool: None,
                default_pool: project.default_pool.clone(),
                queued_at: now,
                last_worker_id: None,
            },
        ));
    }
    let target_mode = match target.worker_id {
        Some(worker_id) => mode_on(tenant, team, worker_id).await?,
        None => None,
    };
    for (issue, mut run) in candidates {
        run.target_worker_id = target.worker_id;
        run.target_pool.clone_from(&target.pool);
        run.last_worker_id = None;
        let (placement, _) = place_candidate(tenant, run, now).await?;
        let Placement::Blocked(reason) = placement else {
            continue;
        };
        let Some(mut cause) = placement_cause(reason) else {
            continue;
        };
        if cause == RelocationCause::NoWorker && target_mode == Some(WorkspaceMode::Existing) {
            cause = RelocationCause::ExistingCheckoutUnlinked;
        }
        if blocking
            .iter()
            .any(|b: &RelocationBlocker| b.cause == cause)
        {
            continue;
        }
        let mut found = blocker(
            cause,
            None,
            placement_text(cause, &team.harness, &place, worker.is_none()),
        );
        if matches!(
            cause,
            RelocationCause::HarnessMissing
                | RelocationCause::WorkerOffline
                | RelocationCause::ContainerRuntimeMissing
                | RelocationCause::ExistingCheckoutUnlinked
        ) {
            found.actors = Some(keepers(worker.as_ref()));
        }
        if cause == RelocationCause::CredentialMissing {
            found.action = Some(
                if worker.is_some() {
                    "worker_login.sign_in"
                } else {
                    "organization_key.set"
                }
                .to_owned(),
            );
            found.actors = Some(match &worker {
                Some(worker) if worker.owner_member_id.is_some() => format!(
                    "The owner of {place}, or owners and admins through the organization's key"
                ),
                _ => "Owners and admins".to_owned(),
            });
            found.may_act = is_manager(viewer)
                || worker.as_ref().is_some_and(|w| {
                    w.owner_member_id
                        .is_some_and(|owner| viewer.is_some_and(|v| v.member_id().uuid() == owner))
                });
        }
        if let Some(issue) = issue.filter(|_| issues.len() > 1) {
            found.issue_id = Some(IssueId::from_uuid(issue));
            found.text = format!("{}: {}", keys[&issue], found.text);
        }
        blocking.push(found);
    }

    let workers = tenant
        .placement_workers(team.project_id, &team.harness)
        .await
        .map_err(internal)?;
    let issue_targets = tenant.issue_targets(&issues).await.map_err(internal)?;
    let mut planned = Vec::new();
    let mut everything_there = issue.is_some()
        || (team.target_worker_id == target.worker_id && team.target_pool == target.pool);
    let team_move = tenant
        .unfinished_relocation(team.id)
        .await
        .map_err(internal)?
        .map(|row| row.id);
    for issue in &issues {
        if let Some(other) = tenant
            .issue_moving(*issue, moving)
            .await
            .map_err(internal)?
            && Some(other) != team_move
        {
            let mut found = blocker(
                RelocationCause::AlreadyMoving,
                Some(*issue),
                format!(
                    "{} is in another move under way, whichever team has it now; wait for that \
                     move to end.",
                    keys[issue]
                ),
            );
            found.relocation_id = Some(RelocationId::from_uuid(other));
            blocking.push(found);
        }
        let workspace = tenant.lock_workspace(*issue).await.map_err(internal)?;
        let source = workspace.as_ref().and_then(|w| w.worker_id);
        let source_row = workers.iter().find(|w| Some(w.id) == source);
        if source.is_some() && source != target.worker_id {
            everything_there = false;
        }
        let own_target = issue_targets
            .iter()
            .find(|(id, _, _)| id == issue)
            .map(|(_, worker, pool)| (*worker, pool.clone()));
        let current = match own_target {
            Some((worker, pool)) => (worker, pool),
            None => (team.target_worker_id, team.target_pool.clone()),
        };
        if current.0 != target.worker_id || current.1 != target.pool {
            everything_there = false;
        }
        let run = tenant
            .active_run_of_issue(*issue)
            .await
            .map_err(internal)?
            .filter(|run| run.state != RunState::Ended.as_str());
        let session = if tenant
            .has_session(*issue, team.id)
            .await
            .map_err(internal)?
        {
            SessionPlan::Resume
        } else {
            SessionPlan::New
        };
        let checkpoint = match workspace.as_ref().and_then(|w| w.last_checkpoint_id) {
            Some(id) => {
                tenant
                    .checkpoint(id)
                    .await
                    .map_err(internal)?
                    .map(|row| PlannedCheckpoint {
                        checkpoint_id: CheckpointId::from_uuid(row.id),
                        taken_at: row.created_at.into(),
                        skipped: row.skipped,
                        git_operation: row.git_operation,
                    })
            }
            None => None,
        };
        let source_online = match source {
            Some(id) => online(tenant, id).await?,
            None => false,
        };
        let mut notice = None;
        match checkpoint.as_ref().and_then(|c| c.git_operation.as_deref()) {
            Some(UNKNOWN_GIT_OPERATION) if !source_online => {
                notice = Some(GIT_STATE_UNKNOWN.to_owned());
            }
            Some(operation) => {
                let host = match source {
                    Some(source) => worker_name(tenant, source).await?,
                    None => "its worker".to_owned(),
                };
                blocking.push(blocker(
                    RelocationCause::GitOperation,
                    Some(*issue),
                    git_operation_text(operation, &keys[issue], &host),
                ));
            }
            None => {}
        }
        if let (Some(source), Some(row)) = (source, source_row) {
            let shared = matches!(
                mode_on(tenant, team, source).await?,
                Some(WorkspaceMode::Shared | WorkspaceMode::Existing)
            );
            if shared
                && let Some(holder) = row
                    .checkout_issue_id
                    .filter(|holder| holder != issue && !issues.contains(holder))
            {
                let host = worker_name(tenant, source).await?;
                let holder = keys_of(tenant, &[holder])
                    .await?
                    .remove(&holder)
                    .unwrap_or_default();
                blocking.push(blocker(
                    RelocationCause::SharedCheckout,
                    Some(*issue),
                    format!(
                        "The project's checkout on {host}, where {} runs, is in use by {holder}, \
                         which does not move; move when it is free, or move {holder} too.",
                        keys[issue]
                    ),
                ));
            }
        }
        planned.push(PlannedIssue {
            issue_id: IssueId::from_uuid(*issue),
            source_worker_id: source.map(WorkerId::from_uuid),
            source_online,
            run_id: run.map(|run| RunId::from_uuid(run.id)),
            session,
            checkpoint,
            notice,
        });
    }
    if everything_there && moving.is_none() {
        let text = match issue {
            Some(issue) => format!("{} is on {place} already.", keys[&issue]),
            None => format!("The team's work is on {place} already."),
        };
        blocking.push(blocker(RelocationCause::AlreadyThere, None, text));
    }

    let repositories = match &worker {
        Some(worker) => repositories_on(tenant, team, worker.id, false).await?,
        None => None,
    };
    Ok(Assessment {
        blocking,
        issues: planned,
        repositories,
    })
}

/// The workspace mode the team's policy resolves to on the worker.
async fn mode_on(
    tenant: &mut Tenant,
    team: &TeamRow,
    worker: Uuid,
) -> Result<Option<WorkspaceMode>> {
    Ok(placement_policies(
        tenant,
        ProjectId::from_uuid(team.project_id),
        TeamId::from_uuid(team.id),
        &[WorkerId::from_uuid(worker)],
    )
    .await?
    .into_iter()
    .next()
    .map(|(_, policy)| policy.mode.value))
}

/// What the worker holds of the project's repositories in the shapes the team needs there;
/// with `ask`, a prefetch is asked of it first when none is fresh. None when the project has
/// no repositories.
async fn repositories_on(
    tenant: &mut Tenant,
    team: &TeamRow,
    worker: Uuid,
    ask: bool,
) -> Result<Option<Prefetch>> {
    let (project, policy) = policy_for_run(
        tenant,
        ProjectId::from_uuid(team.project_id),
        TeamId::from_uuid(team.id),
        WorkerId::from_uuid(worker),
    )
    .await?;
    if policy.repositories.is_empty() {
        return Ok(None);
    }
    Ok(Some(
        prefetch(tenant, &project, &policy, worker, ask).await?,
    ))
}

async fn online(tenant: &mut Tenant, worker: Uuid) -> Result<bool> {
    Ok(tenant
        .worker(worker)
        .await
        .map_err(internal)?
        .is_some_and(|w| w.status == "online" && w.revoked_at.is_none()))
}

/// Where a source copy of a moved issue is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SourceCopy {
    /// The issue had no workspace on a worker, or has not been cut over yet.
    None,
    /// The source still holds its copy, as a safety net nothing reads; it is deleted once the
    /// target has restored the issue, or 7 days after the cut-over. A copy that may hold newer
    /// work than the platform's stays the 7 days.
    Kept,
    /// The source was told to delete its copy.
    Released,
    /// A run of the issue went back to the source after the cut-over, so the copy there is no
    /// longer this move's: it is the issue's ordinary workspace on that worker. Closing the
    /// issue deletes it, unless a later move off that worker keeps it, which then deletes it in
    /// its own time.
    HandedOver,
}

/// One issue of a move.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct RelocationIssue {
    /// The issue.
    pub issue_id: IssueId,
    /// Where it is in the move.
    pub state: RelocationIssueState,
    /// The worker that held its workspace at the cut-over; null when none did.
    pub source_worker_id: Option<WorkerId>,
    /// The run the cut-over stopped; it continues on the target with a resume trigger.
    pub run_id: Option<RunId>,
    /// The checkpoint it moved with.
    pub checkpoint_id: Option<CheckpointId>,
    /// Why it could not move.
    pub detail: Option<String>,
    /// When a run of it first reached running on the target.
    pub restored_at: Option<Timestamp>,
    /// Whether its source still holds a copy.
    pub source_copy: SourceCopy,
    /// It moved with its last checkpoint because its source was away or did not checkpoint in
    /// time, so newer work may still be on the source. Its copy is then kept for the whole
    /// retention whatever the target does, and a checkpoint the source sends meanwhile is kept
    /// as a leftover.
    pub source_newer: bool,
    /// Until when the source keeps its copy at the latest, while it keeps one.
    pub source_kept_until: Option<Timestamp>,
}

/// A move of a team, or of one issue, to another worker (section 6.6).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Relocation {
    /// The move.
    pub id: RelocationId,
    /// The team that moves, or whose issue moves.
    pub team_id: TeamId,
    /// The issue that moves; null when the whole team moves.
    pub issue_id: Option<IssueId>,
    /// The worker it moves to.
    pub target_worker_id: Option<WorkerId>,
    /// The pool it moves to.
    pub target_pool: Option<String>,
    /// Who asked for it.
    pub requested_by_member_id: MemberId,
    /// Where it is.
    pub state: RelocationState,
    /// What it waits for, or why it failed.
    pub detail: Option<String>,
    /// The ask for a credential on the target, while it waits for one.
    pub ask_id: Option<AskId>,
    /// The hold that stops the runs during the cut-over.
    pub hold_id: Option<HoldId>,
    /// What the platform's copies lack because a source was away at the cut-over.
    pub missing: Option<String>,
    /// When it was asked for.
    pub created_at: Timestamp,
    /// When the cut-over began.
    pub cut_at: Option<Timestamp>,
    /// When it finished.
    pub finished_at: Option<Timestamp>,
    /// The issues it takes, once the cut-over has begun.
    pub issues: Vec<RelocationIssue>,
}

impl Relocation {
    pub(crate) async fn load(tenant: &mut Tenant, row: RelocationRow) -> Result<Self> {
        let cut_at = row.cut_at;
        let issues = tenant
            .relocation_issues(row.id)
            .await
            .map_err(internal)?
            .into_iter()
            .map(|ri| {
                let state: RelocationIssueState = ri.state.parse().map_err(internal)?;
                let source_copy = match (state, ri.source_worker_id, ri.source_released_at) {
                    (_, _, Some(_)) => SourceCopy::Released,
                    (RelocationIssueState::Moved, Some(_), None) if ri.back_on_source => {
                        SourceCopy::HandedOver
                    }
                    (RelocationIssueState::Moved, Some(_), None) => SourceCopy::Kept,
                    _ => SourceCopy::None,
                };
                Ok(RelocationIssue {
                    issue_id: IssueId::from_uuid(ri.issue_id),
                    state,
                    source_worker_id: ri.source_worker_id.map(WorkerId::from_uuid),
                    run_id: ri.run_id.map(RunId::from_uuid),
                    checkpoint_id: ri.checkpoint_id.map(CheckpointId::from_uuid),
                    detail: ri.detail,
                    restored_at: ri.restored_at.map(Into::into),
                    source_copy,
                    source_newer: ri.source_newer,
                    source_kept_until: match (source_copy, cut_at) {
                        (SourceCopy::Kept, Some(cut)) => Some((cut + SOURCE_COPY_KEPT).into()),
                        _ => None,
                    },
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            id: RelocationId::from_uuid(row.id),
            team_id: TeamId::from_uuid(row.team_id),
            issue_id: row.issue_id.map(IssueId::from_uuid),
            target_worker_id: row.target_worker_id.map(WorkerId::from_uuid),
            target_pool: row.target_pool,
            requested_by_member_id: MemberId::from_uuid(row.requested_by_member_id),
            state: row.state.parse().map_err(internal)?,
            detail: row.detail,
            ask_id: row.ask_id.map(AskId::from_uuid),
            hold_id: row.hold_id.map(HoldId::from_uuid),
            missing: row.missing,
            created_at: row.created_at.into(),
            cut_at: row.cut_at.map(Into::into),
            finished_at: row.finished_at.map(Into::into),
            issues,
        })
    }

    pub(crate) fn change(&self, kind: ChangeKind) -> Result<Change> {
        Change::new(
            "relocation",
            self.id.uuid(),
            kind,
            format!("{} {}", self.id, self.state.as_str()),
            self,
            Audience::team(self.team_id),
        )
    }
}

async fn relocation_change(tenant: &mut Tenant, id: Uuid) -> Result<Change> {
    let row = tenant
        .get_relocation(id)
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::internal("the move is gone"))?;
    Relocation::load(tenant, row)
        .await?
        .change(ChangeKind::Updated)
}

/// Opens the ask for a credential on the target, unless one is open: a manual step on an issue
/// that moves, which whoever can sign the target in or set the organization's key marks done.
/// The move does not wait for the answer: it goes on as soon as a credential is there. Nothing
/// is asked when no issue moves.
pub(crate) async fn ask_for_credential(
    tenant: &mut Tenant,
    row: &RelocationRow,
    text: &str,
) -> Result<()> {
    if let Some(ask) = row.ask_id
        && tenant
            .get_ask(ask)
            .await
            .map_err(internal)?
            .is_some_and(|ask| ask.state == "open")
    {
        return Ok(());
    }
    let issue = match row.issue_id {
        Some(issue) => Some(issue),
        None => tenant
            .open_issues_of_team(row.team_id)
            .await
            .map_err(internal)?
            .first()
            .copied(),
    };
    let Some(issue) = issue else {
        return Ok(());
    };
    let id = AskId::new().uuid();
    let prompt = format!(
        "A move of this work to another worker waits for a credential: {text} Mark this step \
         done once it is set; the move also goes on by itself as soon as it is."
    );
    tenant
        .insert_ask(&NewAsk {
            id,
            issue_id: issue,
            run_id: None,
            team_id: row.team_id,
            kind: "manual_step",
            prompt: &prompt,
            options: json!([]),
            secret_name: None,
            command: None,
        })
        .await
        .map_err(internal)?;
    tenant
        .set_relocation_ask(row.id, Some(id))
        .await
        .map_err(internal)?;
    Ok(())
}

/// Withdraws the move's open ask, if any.
pub(crate) async fn withdraw_ask(tenant: &mut Tenant, row: &RelocationRow) -> Result<()> {
    if let Some(ask) = row.ask_id {
        tenant
            .close_ask(ask, "withdrawn", None, None, None)
            .await
            .map_err(internal)?;
    }
    Ok(())
}

impl Platform {
    /// Advances every move under way by one step, each in a transaction of its own, and deletes
    /// the source copies whose time has come, each in a transaction of its own (section 6.6). A
    /// move whose step fails keeps a note of it as its detail and is tried again later, waiting
    /// longer after each failure (see [`crate::isolation`]), and a copy that cannot be released
    /// is tried again on the next pass; neither stops the pass, the other moves or the other
    /// copies. Returns whether any move is still under way.
    pub async fn advance_relocations(&self, org: gremlet_core::id::OrganizationId) -> Result<bool> {
        let waiting = self.backing_off(org, Step::Relocations);
        let ids = self
            .tenant(org.uuid())
            .await?
            .unfinished_relocations(&waiting, BATCH)
            .await
            .map_err(internal)?;
        let mut under_way = !waiting.is_empty();
        for id in ids {
            let advanced = self
                .own_item(org, Step::Relocations, id, async || {
                    self.advance_relocation(org, id).await
                })
                .await;
            match advanced {
                Some(going) => under_way |= going,
                None => {
                    under_way = true;
                    let recorded = self.in_work(org, async |work| {
                        work.tenant
                            .set_relocation_detail(
                                id,
                                "The move's last step failed; it is tried again later.",
                            )
                            .await
                            .map_err(internal)?;
                        let item = work.tenant.begin_item().await.map_err(internal)?;
                        match relocation_change(&mut work.tenant, id).await {
                            Ok(change) => {
                                work.tenant.keep_item(item).await.map_err(internal)?;
                                work.changes.push(change);
                            }
                            Err(error) => {
                                work.tenant.rollback_item(item).await.map_err(internal)?;
                                tracing::warn!(%org, relocation_id = %RelocationId::from_uuid(id), %error, "cannot publish why a move did not advance");
                            }
                        }
                        Ok(())
                    });
                    if let Err(error) = recorded.await {
                        tracing::warn!(%org, %error, "cannot record why a move did not advance");
                    }
                }
            }
        }
        let due = self
            .in_work(org, async |work| {
                work.tenant
                    .source_copies_due(SOURCE_COPY_KEPT.as_seconds_f64(), None, BATCH)
                    .await
                    .map_err(internal)
            })
            .await?;
        for copy in due {
            if let Err(error) = self.release_source_copy(org, &copy).await {
                tracing::warn!(%org, relocation_id = %RelocationId::from_uuid(copy.relocation_id), %error, "cannot release a source copy");
            }
        }
        Ok(under_way)
    }

    /// Tells a source to delete its copy of an issue that moved, if that copy is still due, in
    /// its own transaction (section 6.6).
    async fn release_source_copy(
        &self,
        org: gremlet_core::id::OrganizationId,
        copy: &SourceCopyRow,
    ) -> Result<()> {
        self.in_work(org, async |work| {
            let due = work
                .tenant
                .source_copies_due(
                    SOURCE_COPY_KEPT.as_seconds_f64(),
                    Some((copy.relocation_id, copy.issue_id)),
                    1,
                )
                .await
                .map_err(internal)?;
            let Some(copy) = due.into_iter().next() else {
                return Ok(());
            };
            queue(
                &mut work.tenant,
                copy.source_worker_id,
                None,
                None,
                &Command::DestroyWorkspace(DestroyWorkspaceCommand {
                    workspace_id: IssueId::from_uuid(copy.issue_id).to_string(),
                }),
            )
            .await?;
            work.tenant
                .set_source_released(copy.relocation_id, copy.issue_id)
                .await
                .map_err(internal)?;
            work.changes
                .push(relocation_change(&mut work.tenant, copy.relocation_id).await?);
            Ok(())
        })
        .await
    }

    /// One step of one move, in its own transaction. Returns whether the move is still under
    /// way.
    async fn advance_relocation(
        &self,
        org: gremlet_core::id::OrganizationId,
        id: Uuid,
    ) -> Result<bool> {
        self.in_work(org, async |work| {
            let Some(row) = work.tenant.lock_relocation(id).await.map_err(internal)? else {
                return Ok(false);
            };
            if row.finished_at.is_some() {
                return Ok(false);
            }
            advance(work, row).await?;
            work.changes
                .push(relocation_change(&mut work.tenant, id).await?);
            let going = work
                .tenant
                .get_relocation(id)
                .await
                .map_err(internal)?
                .is_some_and(|row| row.finished_at.is_none());
            Ok(going)
        })
        .await
    }
}

async fn advance(work: &mut Work, row: RelocationRow) -> Result<()> {
    let state: RelocationState = row.state.parse().map_err(internal)?;
    let tenant = &mut work.tenant;
    let Some(team) = tenant
        .get_team(row.team_id, &Sight::all())
        .await
        .map_err(internal)?
    else {
        return Ok(());
    };
    let target = Target::of(&row);
    match state {
        RelocationState::WaitingCredential => {
            let assessment =
                assess(tenant, &team, row.issue_id, &target, None, Some(row.id)).await?;
            if assessment.blocking.is_empty() {
                withdraw_ask(tenant, &row).await?;
                tenant
                    .set_relocation_state(row.id, RelocationState::Prefetching.as_str(), None)
                    .await
                    .map_err(internal)?;
                return Ok(());
            }
            let first = &assessment.blocking[0];
            tenant
                .set_relocation_state(row.id, state.as_str(), Some(&first.text))
                .await
                .map_err(internal)?;
            if first.cause == RelocationCause::CredentialMissing {
                ask_for_credential(tenant, &row, &first.text).await?;
            }
            Ok(())
        }
        RelocationState::Prefetching => {
            if !fetched(tenant, &team, &target).await? {
                return Ok(());
            }
            let assessment =
                assess(tenant, &team, row.issue_id, &target, None, Some(row.id)).await?;
            if !assessment.blocking.is_empty() {
                let reasons: Vec<&str> = assessment
                    .blocking
                    .iter()
                    .map(|blocker| blocker.text.as_str())
                    .collect();
                let place = place_of(tenant, &target).await?;
                tenant
                    .set_relocation_state(
                        row.id,
                        RelocationState::Failed.as_str(),
                        Some(&format!(
                            "Nothing moved: {place} no longer passes the checks. {}",
                            reasons.join(" ")
                        )),
                    )
                    .await
                    .map_err(internal)?;
                return Ok(());
            }
            begin_cut(work, &row).await
        }
        RelocationState::Cutting => cut(work, &row).await,
        RelocationState::Done | RelocationState::Failed | RelocationState::Cancelled => Ok(()),
    }
}

/// What a move says of an issue whose last checkpoint came from a worker on protocol 1.0 while its
/// source is away: it moves on that checkpoint, and the source keeps its copy the whole time.
const GIT_STATE_UNKNOWN: &str = "Its last checkpoint came from a worker on protocol 1.0, which \
    does not say whether a checkout was in the middle of a merge, rebase, cherry-pick or revert, \
    and its source is away, so the state of git on the source is not known. It moves with that \
    checkpoint, and the source keeps its copy for the full 7 days after the cut-over.";

/// Why the git operation of an issue's last checkpoint keeps the issue from moving. A worker
/// that speaks protocol 1.0 does not report one; while the source is connected that is treated
/// as one that blocks. `issue` is the issue's key and `host` its worker's name.
fn git_operation_text(operation: &str, issue: &str, host: &str) -> String {
    if operation == UNKNOWN_GIT_OPERATION {
        return format!(
            "{host}, which took the last checkpoint of {issue}, speaks protocol 1.0, which does \
             not say whether a checkout of its workspace is in the middle of a merge, rebase, \
             cherry-pick or revert; update {host} and let it checkpoint the workspace again, \
             then move."
        );
    }
    format!(
        "A checkout of {issue}'s workspace on {host} is in the middle of a {} (as of its last \
         checkpoint); finish or abort it there, then move.",
        operation.replace('_', "-")
    )
}

/// Whether the target holds every repository the team needs there, asking it to fetch them
/// when it does not. A target that cannot prefetch, or a project with no repositories, needs
/// nothing; a pool needs it of every connected worker that can.
async fn fetched(tenant: &mut Tenant, team: &TeamRow, target: &Target) -> Result<bool> {
    let workers = match (target.worker_id, &target.pool) {
        (Some(worker), _) => vec![worker],
        (None, Some(pool)) => tenant
            .list_workers(None, 1000)
            .await
            .map_err(internal)?
            .into_iter()
            .filter(|w| w.pool.as_deref() == Some(pool.as_str()) && w.revoked_at.is_none())
            .filter(|w| w.status == "online")
            .map(|w| w.id)
            .collect(),
        (None, None) => Vec::new(),
    };
    let mut current = true;
    for worker in workers {
        let Some(row) = tenant.worker(worker).await.map_err(internal)? else {
            continue;
        };
        if !row.features.iter().any(|f| f == PREFETCH_FEATURE) {
            continue;
        }
        if row.status != "online" {
            current = false;
            continue;
        }
        if let Some(prefetch) = repositories_on(tenant, team, worker, true).await? {
            current &= prefetch.current;
        }
    }
    Ok(current)
}

/// Places the moving hold, which stops the runs it covers, records each issue that moves and
/// the worker that holds it, and takes the first step of the cut-over.
async fn begin_cut(work: &mut Work, row: &RelocationRow) -> Result<()> {
    let tenant = &mut work.tenant;
    let issues = match row.issue_id {
        Some(issue) => vec![issue],
        None => tenant
            .open_issues_of_team(row.team_id)
            .await
            .map_err(internal)?,
    };
    let (scope, scope_id) = match row.issue_id {
        Some(issue) => (HoldScope::Issue, issue),
        None => (HoldScope::Team, row.team_id),
    };
    let hold = tenant
        .insert_hold(&NewHold {
            id: HoldId::new().uuid(),
            scope_type: scope.as_str(),
            scope_id,
            reason: HoldReason::Moving.as_str(),
            note: Some("Moving to another worker."),
            set_by_member_id: Some(row.requested_by_member_id),
            set_by_team_id: None,
        })
        .await
        .map_err(internal)?;
    for issue in &issues {
        let source = tenant
            .lock_workspace(*issue)
            .await
            .map_err(internal)?
            .and_then(|w| w.worker_id);
        let run = tenant
            .active_run_of_issue(*issue)
            .await
            .map_err(internal)?
            .filter(|run| run.state != RunState::Ended.as_str() && run.state != "queued");
        tenant
            .insert_relocation_issue(row.id, *issue, source, run.map(|run| run.id))
            .await
            .map_err(internal)?;
    }
    for run in tenant
        .active_runs_in_scope(scope.as_str(), scope_id)
        .await
        .map_err(internal)?
    {
        stop_run(
            tenant,
            &mut work.changes,
            run,
            StopReason::Moving,
            Some(hold.id),
        )
        .await?;
    }
    tenant
        .set_sessions_moving(row.team_id, &issues, "moving")
        .await
        .map_err(internal)?;
    tenant
        .set_relocation_cut(row.id, hold.id)
        .await
        .map_err(internal)?;
    let row = tenant
        .get_relocation(row.id)
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::internal("the move is gone"))?;
    cut(work, &row).await
}

/// One step of the cut-over for each issue still pending: wait for its stopped run to end, or
/// end it without its worker when the worker is away; then checkpoint its workspace on a
/// connected source, or take its last checkpoint from one that is away. Once no issue is
/// pending, the move is done, or fails as a whole when an issue could not move.
async fn cut(work: &mut Work, row: &RelocationRow) -> Result<()> {
    let tenant = &mut work.tenant;
    let pending: Vec<RelocationIssueRow> = tenant
        .relocation_issues(row.id)
        .await
        .map_err(internal)?
        .into_iter()
        .filter(|ri| ri.state == RelocationIssueState::Pending.as_str())
        .collect();
    let waited = tenant
        .cut_waited(row.id, CHECKPOINT_WAIT.as_seconds_f64())
        .await
        .map_err(internal)?;
    let ids: Vec<Uuid> = pending.iter().map(|ri| ri.issue_id).collect();
    let keys = keys_of(tenant, &ids).await?;
    for ri in pending {
        let key = &keys[&ri.issue_id];
        let mut run_kept = false;
        let source_online = match ri.source_worker_id {
            Some(source) => online(tenant, source).await?,
            None => false,
        };
        if let Some(run_id) = ri.run_id {
            let run = tenant
                .get_run(run_id)
                .await
                .map_err(internal)?
                .ok_or_else(|| Error::internal("the run is gone"))?;
            if run.state != RunState::Ended.as_str() {
                if source_online && !waited {
                    continue;
                }
                run_kept = source_online;
                let lost = tenant.force_attempt_lost(run.id).await.map_err(internal)?;
                if source_online
                    && let Some(attempt) = lost
                    && let Some(passed) = tenant
                        .lock_attempt(run.id, attempt)
                        .await
                        .map_err(internal)?
                {
                    queue(
                        tenant,
                        passed.worker_id,
                        Some((run.id, attempt)),
                        None,
                        &Command::Cancel(CancelCommand {
                            run_id: RunId::from_uuid(run.id).to_string(),
                            attempt: wire_attempt(attempt),
                            reason: CancelReason::Fenced,
                            grace_ms: 0,
                        }),
                    )
                    .await?;
                }
                let current = tenant
                    .get_run(run.id)
                    .await
                    .map_err(internal)?
                    .ok_or_else(|| Error::internal("the run is gone"))?;
                end_run(tenant, &mut work.changes, &current, None, None).await?;
                tenant
                    .set_outcome_detail(run.id, MOVED)
                    .await
                    .map_err(internal)?;
                tenant
                    .release_checkout_lease(run.issue_id)
                    .await
                    .map_err(internal)?;
            }
        }
        if let Some(source) = ri.source_worker_id {
            let checkpointed = if source_online && !run_kept {
                match ri.command_id {
                    None => {
                        let command = queue(
                            tenant,
                            source,
                            None,
                            None,
                            &Command::CheckpointWorkspace(CheckpointWorkspaceCommand {
                                workspace_id: IssueId::from_uuid(ri.issue_id).to_string(),
                            }),
                        )
                        .await?;
                        tenant
                            .set_relocation_command(row.id, ri.issue_id, command)
                            .await
                            .map_err(internal)?;
                        continue;
                    }
                    Some(command) => match tenant
                        .command_waited(command, CHECKPOINT_WAIT.as_seconds_f64())
                        .await
                        .map_err(internal)?
                    {
                        Some((true, _)) => true,
                        Some((false, false)) => continue,
                        _ => false,
                    },
                }
            } else {
                false
            };
            if !checkpointed {
                let host = worker_name(tenant, source).await?;
                let why = if run_kept {
                    "did not end its run in time"
                } else if source_online {
                    "did not checkpoint it in time"
                } else {
                    "was away"
                };
                tenant
                    .add_relocation_missing(
                        row.id,
                        &format!(
                            "{key}: its worker {host} {why}, so it moved with its last \
                             checkpoint. Newer work may still be on {host}; it keeps its copy \
                             for {} days after the cut-over, and a checkpoint it sends before \
                             then is kept beside the issue's checkpoints.",
                            SOURCE_COPY_KEPT.whole_days()
                        ),
                    )
                    .await
                    .map_err(internal)?;
                tenant
                    .set_source_newer(row.id, ri.issue_id)
                    .await
                    .map_err(internal)?;
            }
        }
        let checkpoint = tenant
            .lock_workspace(ri.issue_id)
            .await
            .map_err(internal)?
            .and_then(|w| w.last_checkpoint_id);
        let operation = match checkpoint {
            Some(id) => tenant
                .checkpoint(id)
                .await
                .map_err(internal)?
                .and_then(|c| c.git_operation),
            None => None,
        };
        let unknown_and_away =
            operation.as_deref() == Some(UNKNOWN_GIT_OPERATION) && !source_online;
        if unknown_and_away {
            tenant
                .add_relocation_missing(row.id, &format!("{key}: {GIT_STATE_UNKNOWN}"))
                .await
                .map_err(internal)?;
            tenant
                .set_source_newer(row.id, ri.issue_id)
                .await
                .map_err(internal)?;
        }
        match operation.filter(|_| !unknown_and_away) {
            Some(operation) => {
                let host = match ri.source_worker_id {
                    Some(source) => worker_name(tenant, source).await?,
                    None => "its worker".to_owned(),
                };
                tenant
                    .set_relocation_issue(
                        row.id,
                        ri.issue_id,
                        RelocationIssueState::Failed.as_str(),
                        checkpoint,
                        Some(&git_operation_text(&operation, key, &host)),
                    )
                    .await
                    .map_err(internal)?;
            }
            None => {
                tenant
                    .set_relocation_issue(
                        row.id,
                        ri.issue_id,
                        RelocationIssueState::Checkpointed.as_str(),
                        checkpoint,
                        None,
                    )
                    .await
                    .map_err(internal)?;
            }
        }
    }
    let issues = tenant.relocation_issues(row.id).await.map_err(internal)?;
    if issues
        .iter()
        .any(|ri| ri.state == RelocationIssueState::Pending.as_str())
    {
        return Ok(());
    }
    let failed: Vec<&RelocationIssueRow> = issues
        .iter()
        .filter(|ri| ri.state == RelocationIssueState::Failed.as_str())
        .collect();
    if failed.is_empty() {
        return finish(work, row, &issues).await;
    }
    let ids: Vec<Uuid> = failed.iter().map(|ri| ri.issue_id).collect();
    let keys = keys_of(tenant, &ids).await?;
    let mut detail = vec![
        if row.issue_id.is_some() {
            "Nothing moved, and the stopped run goes on where it was. Once the cause is cleared, \
             move the issue again."
        } else {
            "Nothing moved: a team's move takes all its issues or none, and each stopped run goes \
             on where it was. Once each cause is cleared, move the team again, or move an issue \
             on its own; an issue moved on its own keeps that worker or pool as its own target."
        }
        .to_owned(),
    ];
    detail.extend(failed.iter().map(|ri| {
        ri.detail
            .clone()
            .unwrap_or_else(|| format!("{} could not move.", keys[&ri.issue_id]))
    }));
    fail(&mut work.tenant, row, &issues, &detail.join("\n")).await
}

/// Releases the moving hold, and gives each issue whose run the cut-over stopped a resume
/// trigger, so it continues where it now lives. A run that was still queued counts: the hold
/// ended it before it started, and without the trigger nothing would start it again.
async fn release(
    tenant: &mut Tenant,
    row: &RelocationRow,
    issues: &[RelocationIssueRow],
) -> Result<()> {
    let mut stopped: Vec<Uuid> = issues
        .iter()
        .filter(|ri| ri.run_id.is_some())
        .map(|ri| ri.issue_id)
        .collect();
    if let Some(hold) = row.hold_id {
        tenant
            .release_hold(hold, None, None)
            .await
            .map_err(internal)?;
        stopped.extend(
            tenant
                .issues_stopped_by_hold(hold)
                .await
                .map_err(internal)?,
        );
    }
    stopped.sort_unstable();
    stopped.dedup();
    for issue_id in stopped {
        add_trigger(
            tenant,
            issue_id,
            TriggerKind::Resume,
            json!({ "relocation_id": RelocationId::from_uuid(row.id) }),
            Source {
                actor_member_id: Some(row.requested_by_member_id),
                ..Source::default()
            },
            &format!("relocation:{}:{issue_id}", row.id),
        )
        .await?;
    }
    Ok(())
}

/// The move is done: the target is set, the sessions are active again, the source no longer
/// holds the workspaces, and the stopped runs resume, on the target. A session's home stays
/// where it is: the target becomes it by running the session or storing its copy, and until
/// then its assignment carries what a new session starts from (section 6.7).
async fn finish(work: &mut Work, row: &RelocationRow, issues: &[RelocationIssueRow]) -> Result<()> {
    let tenant = &mut work.tenant;
    let target = Target::of(row);
    match row.issue_id {
        Some(issue) => {
            let team = tenant
                .get_team(row.team_id, &Sight::all())
                .await
                .map_err(internal)?;
            let back_with_its_team = team.is_some_and(|team| {
                team.target_worker_id == target.worker_id && team.target_pool == target.pool
            });
            let (worker, pool) = if back_with_its_team {
                (None, None)
            } else {
                (target.worker_id, target.pool.as_deref())
            };
            tenant
                .set_issue_target(issue, worker, pool)
                .await
                .map_err(internal)?;
        }
        None => {
            tenant
                .set_team_target(row.team_id, target.worker_id, target.pool.as_deref())
                .await
                .map_err(internal)?;
            tenant
                .clear_issue_targets_of_team(row.team_id)
                .await
                .map_err(internal)?;
        }
    }
    let ids: Vec<Uuid> = issues.iter().map(|ri| ri.issue_id).collect();
    tenant
        .set_sessions_moving(row.team_id, &ids, "active")
        .await
        .map_err(internal)?;
    for ri in issues {
        tenant
            .release_workspace(ri.issue_id)
            .await
            .map_err(internal)?;
        tenant
            .release_checkout_lease(ri.issue_id)
            .await
            .map_err(internal)?;
        crate::terminals::close_for_release(tenant, ri.issue_id).await?;
    }
    tenant
        .finish_relocation_issues(row.id)
        .await
        .map_err(internal)?;
    tenant
        .set_relocation_state(row.id, RelocationState::Done.as_str(), None)
        .await
        .map_err(internal)?;
    release(tenant, row, issues).await?;
    let tenant = &mut work.tenant;
    let place = match (target.worker_id, &target.pool) {
        (Some(worker), _) => tenant.worker(worker).await.map_err(internal)?.map_or_else(
            || "the target".to_owned(),
            |w| format!("worker {}", w.hostname),
        ),
        (None, Some(pool)) => format!("pool {pool}"),
        (None, None) => "the target".to_owned(),
    };
    let kept_until = OffsetDateTime::now_utc() + SOURCE_COPY_KEPT;
    for ri in issues {
        if let Some(run_id) = ri.run_id
            && let Some(run) = tenant.get_run(run_id).await.map_err(internal)?
        {
            let mut text = format!(
                "The issue moved to {place}. Its next run restores its session and its \
                 workspace there and continues."
            );
            if ri.source_newer {
                let host = match ri.source_worker_id {
                    Some(source) => tenant
                        .worker(source)
                        .await
                        .map_err(internal)?
                        .map_or_else(String::new, |w| w.hostname),
                    None => String::new(),
                };
                text.push_str(&format!(
                    " It moved with its last checkpoint because worker {host} could not \
                     checkpoint it at the cut-over, so newer work may still be on {host} until \
                     {} (UTC).",
                    kept_until.date()
                ));
            }
            notice(tenant, &run, "info", "moved", &text).await?;
        }
        if let Some(view) = issue_view(tenant, ri.issue_id, row.requested_by_member_id).await? {
            work.changes.push(view.change(ChangeKind::Updated)?);
        }
    }
    Ok(())
}

/// The move fails as a whole: nothing changes place, the hold goes, and the stopped runs resume
/// where they were.
async fn fail(
    tenant: &mut Tenant,
    row: &RelocationRow,
    issues: &[RelocationIssueRow],
    detail: &str,
) -> Result<()> {
    let ids: Vec<Uuid> = issues.iter().map(|ri| ri.issue_id).collect();
    tenant
        .set_sessions_moving(row.team_id, &ids, "active")
        .await
        .map_err(internal)?;
    tenant
        .set_relocation_state(row.id, RelocationState::Failed.as_str(), Some(detail))
        .await
        .map_err(internal)?;
    release(tenant, row, issues).await
}

/// An owner or admin ends a cut-over by hand (232-L11): the move fails as a whole, as one whose
/// issue could not move does. Nothing changes place, the hold goes, and each stopped run goes on
/// where it was. An issue still pending is marked failed with why.
pub(crate) async fn end_cut_over(tenant: &mut Tenant, row: &RelocationRow) -> Result<()> {
    const ENDED: &str = "An owner or admin ended the cut-over by hand before this issue moved.";
    for ri in tenant.relocation_issues(row.id).await.map_err(internal)? {
        if ri.state == RelocationIssueState::Pending.as_str() {
            tenant
                .set_relocation_issue(
                    row.id,
                    ri.issue_id,
                    RelocationIssueState::Failed.as_str(),
                    ri.checkpoint_id,
                    Some(ENDED),
                )
                .await
                .map_err(internal)?;
        }
    }
    let issues = tenant.relocation_issues(row.id).await.map_err(internal)?;
    fail(
        tenant,
        row,
        &issues,
        "Nothing moved: an owner or admin ended the cut-over by hand, and each stopped run goes on \
         where it was.",
    )
    .await
}
