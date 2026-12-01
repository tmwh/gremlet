//! The orchestrator's work (architecture sections 5.2 to 5.8, ADR-0013, ADR-0014): triggers
//! from what happens to an issue, the dispatcher that turns a team's queue into runs, the sweep
//! that resolves due waits, placement through the scheduler's seam, cancels for runs asked to
//! stop, and the outcome when a run ends.
//!
//! Two seams leave the rest to other packages. [`RunChannel`] is how a run reaches a worker and
//! how its reports come back ([`Platform::report_run`]); [`WorkerChooser`] is where the
//! dispatcher asks which worker takes a run. [`AnyOnlineWorker`] is the simplest chooser that
//! works until the scheduler replaces it.

use async_trait::async_trait;
use gremlet_core::id::{
    CommentId, HoldId, IssueId, MemberId, OrganizationId, RunId, TeamId, TriggerId, WaitId,
    WorkerId,
};
use gremlet_core::model::{
    Harness, HoldScope, IssueStatus, RunBlockedReason, RunOutcome, StatusType, StopReason,
    TriggerKind, WaitKind, WaitResolution,
};
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::{
    HoldRow, IssueChanges, NewChangeEvent, NewEvent, NewTrigger, NewWait, OrchestrationSignals,
    RunRow, Tenant, TriggerRow, WaitRow, unique_violation,
};
use serde_json::{Value, json};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::accounts;
use crate::budgets::{self, Charge};
use crate::guards::{self, GuardSettings};
use crate::isolation::Step;
use crate::notifications::{self, NotificationParts, Raise, hold_reference};
use crate::operation::{Audience, Change, ChangeKind};
use crate::ops::workspace::{self, WorkspaceMode};
use crate::ops::{Comment, Hold, Run, Wait, issue_view};
use crate::platform::{Platform, internal};
use crate::runs::{notice, release_workspace};
use gremlet_db::Sight;

/// How long an organization stays claimed by one orchestrator before another may take it.
const LEASE: Duration = Duration::seconds(30);
/// The slow sweep: every organization with orchestration rows is looked at this often.
const SWEEP: Duration = Duration::seconds(60);
/// How soon a queued run that found no worker is offered again.
const PLACEMENT_RETRY: Duration = Duration::seconds(5);
/// A wait's maximum age when its creator names none (section 5.8).
pub const WAIT_MAX_AGE: Duration = Duration::days(7);
const BATCH: i64 = 100;
/// How long a run may stay starting or ending before it needs recovery (section 5.9).
const RECOVERY_AFTER: Duration = Duration::minutes(10);
/// How far down its queue the dispatcher looks for an issue that is not at its run cap.
const DISPATCH_LOOKAHEAD: i64 = 20;

/// What one dispatcher pass for a team did.
enum Dispatched {
    /// It started this run.
    Started(Box<Run>),
    /// Every issue it looked at, or the team, is at its run cap until then.
    Capped(OffsetDateTime),
    /// Nothing: the team is held or busy, its queue is empty, or another dispatcher has it.
    Nothing,
}

/// How starting the attempt of a placed run went.
enum Begun {
    /// The attempt started, with the triggers its assignment carries.
    Started(Box<RunRow>, Vec<RunTrigger>),
    /// The run was no longer queued.
    Taken,
    /// Another issue holds the checkout on the chosen worker.
    CheckoutBusy(Uuid),
}

/// A run placed on a worker: what the gateway sends as the assignment (section 4.4).
#[derive(Debug, Clone, PartialEq)]
pub struct RunAssignment {
    pub org_id: OrganizationId,
    pub run_id: RunId,
    /// The fencing token: every report about this attempt carries it (section 5.6).
    pub attempt: u32,
    pub worker_id: WorkerId,
    pub issue_id: IssueId,
    pub team_id: TeamId,
    pub responsible_member_id: MemberId,
    /// What the run reacts to, oldest first: one section of the input message each.
    pub triggers: Vec<RunTrigger>,
}

/// One trigger a run consumed.
#[derive(Debug, Clone, PartialEq)]
pub struct RunTrigger {
    pub id: TriggerId,
    pub kind: TriggerKind,
    pub payload: Value,
    pub actor_member_id: Option<MemberId>,
    pub comment_id: Option<CommentId>,
    pub created_at: Timestamp,
}

/// A run asked to stop while a worker may be running it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunCancel {
    pub org_id: OrganizationId,
    pub run_id: RunId,
    pub attempt: u32,
    pub reason: StopReason,
}

#[derive(Debug, thiserror::Error)]
pub enum ChannelError {
    /// The worker has no live connection: the run goes back to the queue.
    #[error("the worker is not connected")]
    NotConnected,
    /// The worker cannot take the run now, found when the assignment was about to be sent:
    /// the run goes back to the queue with this reason.
    #[error("the worker cannot take the run: {0}")]
    Refused(RunBlockedReason),
    #[error("{0}")]
    Failed(String),
}

/// How runs reach workers: the run frames on the gateway (WP-07) implement it. Whatever the
/// worker says back comes in through [`Platform::report_run`].
#[async_trait]
pub trait RunChannel: Send + Sync {
    /// Sends the assignment to its worker. Returns once the gateway has taken it.
    async fn assign(&self, assignment: RunAssignment) -> Result<(), ChannelError>;
    /// Sends a cancel for the attempt. The worker answers with an end report.
    async fn cancel(&self, cancel: RunCancel) -> Result<(), ChannelError>;
}

/// What a worker reports about an attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunReport {
    /// The harness took the input: the run is running.
    Running,
    /// The worker refused the assignment before starting it; the run waits in the queue.
    Refused { reason: RunBlockedReason },
    /// The lead's turn is over and the final sync is done. `failure` is set when the harness
    /// failed; `note` is the run's one-line note.
    Ended {
        failure: Option<String>,
        note: Option<String>,
    },
    /// The attempt failed in a way that is tried again (RUN-16): its start failed, or the harness
    /// hit a transient error. The run waits out its backoff in the queue, or ends failed at the
    /// attempt limit.
    Retry { failure: String },
}

/// The run the scheduler is asked to place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlacementRequest {
    pub org_id: OrganizationId,
    pub run_id: RunId,
    pub issue_id: IssueId,
    pub team_id: TeamId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    Worker(WorkerId),
    /// No worker now; the run stays queued with this reason.
    Blocked(RunBlockedReason),
}

/// Where the dispatcher asks which worker takes a run: the scheduler (WP-06) implements it.
#[async_trait]
pub trait WorkerChooser: Send + Sync {
    async fn choose(&self, platform: &Platform, request: &PlacementRequest) -> Result<Placement>;
}

/// The stand-in scheduler: the team's own worker if it is pinned to one, else any online worker
/// of its pool that accepts runs.
pub struct AnyOnlineWorker;

#[async_trait]
impl WorkerChooser for AnyOnlineWorker {
    async fn choose(&self, platform: &Platform, request: &PlacementRequest) -> Result<Placement> {
        let mut tenant = platform.tenant(request.org_id.uuid()).await?;
        let (worker, pinned) = tenant
            .placement_worker(request.team_id.uuid())
            .await
            .map_err(internal)?;
        Ok(match (worker, pinned) {
            (Some(worker), _) => Placement::Worker(WorkerId::from_uuid(worker)),
            (None, true) => Placement::Blocked(RunBlockedReason::WorkerOffline),
            (None, false) => Placement::Blocked(RunBlockedReason::NoWorker),
        })
    }
}

/// A wait to register on an issue (section 5.8). The toolset's wait tools create them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitSpec {
    pub issue_id: IssueId,
    pub kind: WaitKind,
    pub created_by_run_id: Option<RunId>,
    /// For an issue wait: the issue waited on.
    pub waited_issue_id: Option<IssueId>,
    /// For an ask, approval, deliverable, or command wait: what resolves it.
    pub reference: Option<String>,
    pub note: Option<String>,
    /// For a timer: when it comes due.
    pub due_at: Option<OffsetDateTime>,
    /// Defaults to [`WAIT_MAX_AGE`].
    pub max_age: Option<Duration>,
}

/// The trigger a resolved wait produces.
fn wait_trigger(kind: &str) -> Result<TriggerKind> {
    Ok(match kind.parse::<WaitKind>().map_err(internal)? {
        WaitKind::Timer => TriggerKind::Timer,
        WaitKind::Issue => TriggerKind::SubIssue,
        WaitKind::Ask => TriggerKind::AskAnswered,
        WaitKind::Approval => TriggerKind::ApprovalDecided,
        WaitKind::Deliverable => TriggerKind::ReviewDecided,
        WaitKind::Command => TriggerKind::CommandExit,
    })
}

/// Who or what a trigger comes from.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Source {
    pub actor_member_id: Option<Uuid>,
    pub comment_id: Option<Uuid>,
    pub wait_id: Option<Uuid>,
}

/// Records a trigger; the database wakes the dispatcher. False when the dedupe key was used.
pub(crate) async fn add_trigger(
    tenant: &mut Tenant,
    issue_id: Uuid,
    kind: TriggerKind,
    payload: Value,
    source: Source,
    dedupe_key: &str,
) -> Result<bool> {
    tenant
        .insert_trigger(&NewTrigger {
            id: TriggerId::new().uuid(),
            issue_id,
            kind: kind.as_str(),
            payload,
            actor_member_id: source.actor_member_id,
            comment_id: source.comment_id,
            wait_id: source.wait_id,
            dedupe_key,
        })
        .await
        .map_err(internal)
}

/// Resolves a wait and wakes its issue with the matching trigger, once.
async fn resolve(
    tenant: &mut Tenant,
    wait: &WaitRow,
    resolution: WaitResolution,
    detail: Value,
) -> Result<bool> {
    if !tenant
        .resolve_wait(wait.id, resolution.as_str())
        .await
        .map_err(internal)?
    {
        return Ok(false);
    }
    if resolution == WaitResolution::Canceled {
        return Ok(true);
    }
    let mut payload = json!({
        "wait_id": WaitId::from_uuid(wait.id),
        "resolution": resolution,
    });
    if let Some(note) = &wait.note {
        payload["note"] = json!(note);
    }
    if let Some(issue) = wait.waited_issue_id {
        payload["issue_id"] = json!(IssueId::from_uuid(issue));
    }
    if let Some(reference) = &wait.reference {
        payload["reference"] = json!(reference);
    }
    if !detail.is_null() {
        payload["detail"] = detail;
    }
    add_trigger(
        tenant,
        wait.issue_id,
        wait_trigger(&wait.kind)?,
        payload,
        Source {
            wait_id: Some(wait.id),
            ..Source::default()
        },
        &format!("wait:{}", wait.id),
    )
    .await?;
    Ok(true)
}

/// Cancels an open wait without waking its issue. False when it had resolved meanwhile.
pub(crate) async fn cancel_wait(tenant: &mut Tenant, wait: &WaitRow) -> Result<bool> {
    resolve(tenant, wait, WaitResolution::Canceled, Value::Null).await
}

/// Resolves the open waits on a reference, or on another issue, and returns how many.
pub(crate) async fn resolve_waits_on(
    tenant: &mut Tenant,
    kind: WaitKind,
    waited_issue_id: Option<Uuid>,
    reference: Option<&str>,
    detail: Value,
) -> Result<usize> {
    let waits = tenant
        .lock_open_waits_on(kind.as_str(), waited_issue_id, reference)
        .await
        .map_err(internal)?;
    let mut resolved = 0;
    for wait in &waits {
        if resolve(tenant, wait, WaitResolution::Done, detail.clone()).await? {
            resolved += 1;
        }
    }
    Ok(resolved)
}

pub(crate) async fn insert_wait(tenant: &mut Tenant, spec: &WaitSpec) -> Result<WaitRow> {
    match spec.kind {
        WaitKind::Timer if spec.due_at.is_none() => {
            return Err(Error::invalid_input("a timer wait needs due_at"));
        }
        WaitKind::Issue if spec.waited_issue_id.is_none() => {
            return Err(Error::invalid_input(
                "an issue wait names the issue it waits on",
            ));
        }
        WaitKind::Ask | WaitKind::Approval | WaitKind::Deliverable | WaitKind::Command
            if spec.reference.as_deref().is_none_or(str::is_empty) =>
        {
            return Err(Error::invalid_input(
                "this wait needs the reference that resolves it",
            ));
        }
        _ => {}
    }
    if spec.waited_issue_id == Some(spec.issue_id) {
        return Err(Error::invalid_input("an issue cannot wait on itself"));
    }
    let max_age = spec.max_age.unwrap_or(WAIT_MAX_AGE);
    if max_age <= Duration::ZERO || max_age > WAIT_MAX_AGE * 4 {
        return Err(Error::invalid_input(
            "a wait's maximum age is between a second and 28 days",
        ));
    }
    let wait = tenant
        .insert_wait(&NewWait {
            id: WaitId::new().uuid(),
            issue_id: spec.issue_id.uuid(),
            created_by_run_id: spec.created_by_run_id.map(RunId::uuid),
            kind: spec.kind.as_str(),
            waited_issue_id: spec.waited_issue_id.map(IssueId::uuid),
            reference: spec.reference.as_deref(),
            note: spec.note.as_deref(),
            due_at: spec.due_at,
            expires_at: OffsetDateTime::now_utc() + max_age,
        })
        .await
        .map_err(internal)?;
    if let Some(waited) = wait.waited_issue_id {
        let status = tenant
            .issue_status(waited)
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::not_found("no issue has this id"))?;
        if settles_waits(status.parse().map_err(internal)?) {
            resolve(
                tenant,
                &wait,
                WaitResolution::Done,
                json!({ "status": status }),
            )
            .await?;
        }
    }
    Ok(wait)
}

/// A status that ends the waits on an issue: it finished, or it is blocked (ISS-6).
fn settles_waits(status: IssueStatus) -> bool {
    status.status_type() == StatusType::Closed || status == IssueStatus::Blocked
}

/// Asks a run to stop and reports the change.
pub(crate) async fn stop_run(
    tenant: &mut Tenant,
    changes: &mut Vec<Change>,
    run_id: Uuid,
    reason: StopReason,
    hold_id: Option<Uuid>,
) -> Result<Option<RunRow>> {
    let Some(row) = tenant
        .stop_run(run_id, reason.as_str(), hold_id)
        .await
        .map_err(internal)?
    else {
        return Ok(None);
    };
    changes.push(run_change(tenant, &row, ChangeKind::Updated).await?);
    Ok(Some(row))
}

/// Appends changes to the change feed in the transaction; streams send them once it commits.
pub(crate) async fn publish(tenant: &mut Tenant, changes: &[Change]) -> Result<()> {
    for change in changes {
        tenant
            .append_change_event(&NewChangeEvent {
                entity_type: change.entity_type,
                entity_id: change.entity_id,
                operation: change.kind.as_str(),
                data: change.data.clone(),
                audience: &change.audience,
            })
            .await
            .map_err(internal)?;
    }
    Ok(())
}

pub(crate) async fn run_change(
    tenant: &mut Tenant,
    row: &RunRow,
    kind: ChangeKind,
) -> Result<Change> {
    let run = Run::load(tenant, row.clone(), &Sight::all()).await?;
    Change::new(
        "run",
        row.id,
        kind,
        format!("run on {}", run.issue_key),
        &run,
        Audience::issue(run.issue_id),
    )
}

/// How routing made an assignment (D68): `rule`, `intake`, or `send_back`, with the comment a
/// send-back carries. The assignment trigger records it, so the lead's input can say so.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Routed {
    pub how: &'static str,
    pub comment_id: Option<Uuid>,
}

/// After a hold is released, by `member`, by `team`, or by neither: the issues whose runs it
/// stopped, and a held issue itself, get a resume trigger, and the cards it raised resolve.
pub(crate) async fn hold_released(
    tenant: &mut Tenant,
    changes: &mut Vec<Change>,
    row: HoldRow,
    member: Option<Uuid>,
    team: Option<Uuid>,
) -> Result<Hold> {
    let mut issues = tenant
        .issues_stopped_by_hold(row.id)
        .await
        .map_err(internal)?;
    if row.scope_type == HoldScope::Issue.as_str() {
        issues.push(row.scope_id);
    }
    issues.sort();
    issues.dedup();
    for issue in issues {
        add_trigger(
            tenant,
            issue,
            TriggerKind::Resume,
            json!({ "hold_id": HoldId::from_uuid(row.id) }),
            Source {
                actor_member_id: member,
                ..Source::default()
            },
            &format!("resume:{}:{issue}", row.id),
        )
        .await?;
    }
    notifications::resolve(tenant, changes, &hold_reference(row.id), member, team).await?;
    let hold = Hold::from_row(row)?;
    changes.push(hold.change(ChangeKind::Updated)?);
    Ok(hold)
}

/// A team's pause does not outlive the team's authority over what it paused (US-18.5): after
/// work moves, or a team is moved, archived, or dismissed, the pauses a team placed on issues
/// and teams no longer below it, and those of a team that is gone, are released by the change.
pub(crate) async fn release_outlived_pauses(
    tenant: &mut Tenant,
    changes: &mut Vec<Change>,
) -> Result<()> {
    for row in tenant
        .release_outlived_team_holds()
        .await
        .map_err(internal)?
    {
        hold_released(tenant, changes, row, None, None).await?;
    }
    Ok(())
}

/// An issue was assigned: a run of another assignee stops, and a new team gets a trigger.
pub(crate) async fn assigned(
    tenant: &mut Tenant,
    changes: &mut Vec<Change>,
    issue_id: Uuid,
    previous_team: Option<Uuid>,
    team: Option<Uuid>,
    actor: Option<Uuid>,
    routed: Option<Routed>,
) -> Result<()> {
    if let Some(run) = tenant
        .active_run_of_issue(issue_id)
        .await
        .map_err(internal)?
        && Some(run.team_id) != team
    {
        stop_run(tenant, changes, run.id, StopReason::Reassigned, None).await?;
    }
    if previous_team != team
        && let Some(issue) = tenant
            .get_issue(issue_id, Uuid::nil(), &Sight::all())
            .await
            .map_err(internal)?
    {
        let id = IssueId::from_uuid(issue_id);
        changes.push(Change::removed(
            "issue",
            issue_id,
            id,
            Audience::lost_issue(
                id,
                gremlet_core::id::ProjectId::from_uuid(issue.project_id),
                previous_team.map(TeamId::from_uuid),
            ),
        )?);
    }
    if let Some(team) = team
        && previous_team != Some(team)
    {
        tenant
            .set_issue_target(issue_id, None, None)
            .await
            .map_err(internal)?;
        let mut payload = json!({ "team_id": TeamId::from_uuid(team) });
        if let Some(routed) = &routed {
            payload["routing"] = json!(routed.how);
        }
        add_trigger(
            tenant,
            issue_id,
            TriggerKind::Assignment,
            payload,
            Source {
                actor_member_id: actor,
                comment_id: routed.and_then(|routed| routed.comment_id),
                ..Source::default()
            },
            &format!("assignment:{issue_id}:{}", Uuid::now_v7()),
        )
        .await?;
    }
    release_outlived_pauses(tenant, changes).await
}

/// A person's comment on an issue assigned to a team: it wakes the team unless it is a steering
/// message for the run that is active (section 5.7).
pub(crate) async fn commented(
    tenant: &mut Tenant,
    issue_id: Uuid,
    assignee_team_id: Option<Uuid>,
    comment_id: Uuid,
    delivery: &str,
    author: Option<Uuid>,
) -> Result<()> {
    if assignee_team_id.is_none() {
        return Ok(());
    }
    let steering = matches!(delivery, "steer" | "interrupt");
    if steering
        && tenant
            .active_run_of_issue(issue_id)
            .await
            .map_err(internal)?
            .is_some()
    {
        return Ok(());
    }
    add_trigger(
        tenant,
        issue_id,
        TriggerKind::Comment,
        json!({ "comment_id": CommentId::from_uuid(comment_id), "delivery": delivery }),
        Source {
            actor_member_id: author,
            comment_id: Some(comment_id),
            wait_id: None,
        },
        &format!("comment:{comment_id}"),
    )
    .await?;
    Ok(())
}

/// A comment was withdrawn, or its delivery changed while pending: its trigger goes, and comes
/// back if the new delivery wakes the team.
pub(crate) async fn comment_changed(
    tenant: &mut Tenant,
    issue_id: Uuid,
    comment_id: Uuid,
    delivery: Option<&str>,
    author: Option<Uuid>,
) -> Result<()> {
    tenant
        .delete_pending_comment_trigger(comment_id)
        .await
        .map_err(internal)?;
    let Some(delivery) = delivery else {
        return Ok(());
    };
    let team = tenant.issue_team(issue_id).await.map_err(internal)?;
    commented(tenant, issue_id, team, comment_id, delivery, author).await
}

/// An issue's status changed: closing it stops its run, cancels its waits, and releases its
/// workspace once no run is live, and an issue that finished or became blocked wakes the issues
/// waiting on it.
pub(crate) async fn status_changed(
    tenant: &mut Tenant,
    changes: &mut Vec<Change>,
    issue_id: Uuid,
    status: IssueStatus,
) -> Result<()> {
    if status.status_type() == StatusType::Closed {
        if let Some(run) = tenant
            .active_run_of_issue(issue_id)
            .await
            .map_err(internal)?
        {
            stop_run(tenant, changes, run.id, StopReason::Closed, None).await?;
        } else {
            release_workspace(tenant, issue_id).await?;
        }
        tenant.cancel_open_waits(issue_id).await.map_err(internal)?;
    }
    if settles_waits(status) {
        resolve_waits_on(
            tenant,
            WaitKind::Issue,
            Some(issue_id),
            None,
            json!({ "status": status }),
        )
        .await?;
    }
    Ok(())
}

/// A run took the issue (ISS-8, ISS-9, section 5.4): an issue that was to do, that waited on a
/// person whose asks and approvals are all answered, or that a failure blocked is being worked
/// on. An issue in review keeps its status while its deliverable waits, and one in backlog keeps
/// the status a person gave it.
async fn work_started(tenant: &mut Tenant, changes: &mut Vec<Change>, run: &RunRow) -> Result<()> {
    let status: IssueStatus = tenant
        .issue_status(run.issue_id)
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::internal("a run's issue is gone"))?
        .parse()
        .map_err(internal)?;
    if !matches!(
        status,
        IssueStatus::Todo | IssueStatus::NeedsYou | IssueStatus::Blocked
    ) {
        return Ok(());
    }
    if status == IssueStatus::NeedsYou
        && tenant
            .list_waits(run.issue_id, false)
            .await
            .map_err(internal)?
            .iter()
            .any(|wait| matches!(wait.kind.as_str(), "ask" | "approval"))
    {
        return Ok(());
    }
    tenant
        .update_issue(
            run.issue_id,
            &IssueChanges {
                status: Some((IssueStatus::InProgress.as_str(), false)),
                ..IssueChanges::default()
            },
        )
        .await
        .map_err(internal)?;
    status_changed(tenant, changes, run.issue_id, IssueStatus::InProgress).await?;
    if let Some(issue) = issue_view(tenant, run.issue_id, run.responsible_member_id).await? {
        changes.push(issue.change(ChangeKind::Updated)?);
    }
    Ok(())
}

/// The outcome of a run whose turn ended, by the rules of section 5.4, in order.
/// The lead's run report (RUN-8) weighs in after a stop and a harness failure: it can declare a
/// failure, or that a person is needed; an open wait still makes the run wait.
fn outcome(
    run: &RunRow,
    failure: Option<&str>,
    reported: Option<&str>,
    open_waits: &[WaitRow],
) -> (RunOutcome, Option<String>) {
    if let Some(reason) = &run.stop_reason {
        return (RunOutcome::Stopped, Some(reason.clone()));
    }
    if let Some(failure) = failure {
        return (RunOutcome::Failed, Some(failure.to_owned()));
    }
    if reported == Some("failed") {
        return (
            RunOutcome::Failed,
            Some("the lead reported that the team cannot do this work".to_owned()),
        );
    }
    if reported == Some("needs_you")
        || open_waits
            .iter()
            .any(|wait| matches!(wait.kind.as_str(), "ask" | "approval"))
    {
        return (RunOutcome::NeedsYou, None);
    }
    if !open_waits.is_empty() {
        return (RunOutcome::Waiting, None);
    }
    (RunOutcome::Finished, None)
}

/// The member a run's card goes to: the issue's responsible member now, who may have changed
/// since the run started.
async fn responsible(tenant: &mut Tenant, run: &RunRow) -> Result<Uuid> {
    Ok(tenant
        .issue_responsible(run.issue_id)
        .await
        .map_err(internal)?
        .unwrap_or(run.responsible_member_id))
}

/// Ends a run: its outcome and its `run.ended` event in the same transaction, so that nobody sees
/// the run ended without the event, the issue's status, and unacknowledged steering turned into
/// triggers. The caller tells transcript streams after its commit.
pub(crate) async fn end_run(
    tenant: &mut Tenant,
    changes: &mut Vec<Change>,
    run: &RunRow,
    failure: Option<&str>,
    note: Option<&str>,
) -> Result<RunRow> {
    let open = tenant
        .list_waits(run.issue_id, false)
        .await
        .map_err(internal)?;
    let reported = tenant
        .run_reported_outcome(run.id)
        .await
        .map_err(internal)?;
    let (outcome, detail) = outcome(run, failure, reported.as_deref(), &open);
    let ended = tenant
        .end_run(
            run.id,
            outcome.as_str(),
            detail.as_deref().map(|detail| truncate(detail, 2000)),
            note.map(|note| truncate(note, 500)),
        )
        .await
        .map_err(internal)?;
    let ended_at = ended
        .ended_at
        .ok_or_else(|| Error::internal("an ended run has no end time"))?;
    let event = NewEvent {
        attempt: None,
        session_agent_id: None,
        kind: "run.ended".to_owned(),
        item_id: String::new(),
        payload: json!({
            "outcome": ended.outcome,
            "outcome_detail": ended.outcome_detail,
            "note": ended.note,
            "duration_ms": (ended_at - ended.started_at).whole_milliseconds(),
        }),
        occurred_at: ended_at,
        backfilled: false,
    };
    tenant
        .append_events(run.issue_id, run.id, &[event])
        .await
        .map_err(internal)?;
    let ended = RunRow {
        made_progress: Some(guards::settle_progress(tenant, changes, &ended).await?),
        ..ended
    };
    changes.push(run_change(tenant, &ended, ChangeKind::Updated).await?);
    notifications::resolve_runs(tenant, changes, run.issue_id).await?;
    let said = detail
        .as_deref()
        .or(note)
        .map(str::trim)
        .filter(|said| !said.is_empty());
    let headline = said.map(notifications::headline);
    let carried = open.iter().any(|wait| {
        matches!(
            wait.kind.parse::<WaitKind>(),
            Ok(WaitKind::Ask | WaitKind::Approval | WaitKind::Deliverable)
        )
    });
    let card = match outcome {
        RunOutcome::Failed => Some(NotificationParts::RunFailed { said: headline }),
        RunOutcome::NeedsYou if !carried => Some(NotificationParts::RunNeedsYou {
            reason: headline
                .unwrap_or_else(|| "the lead reported that it needs a person".to_owned()),
        }),
        _ => None,
    };
    if let Some(parts) = card {
        let member = responsible(tenant, run).await?;
        notifications::raise(
            tenant,
            changes,
            Raise {
                parts,
                member,
                issue: Some(run.issue_id),
                team: Some(run.team_id),
                reference: format!("run:{}", RunId::from_uuid(run.id)),
                excerpt: said,
                actor: None,
            },
        )
        .await?;
    }

    let status: IssueStatus = tenant
        .issue_status(run.issue_id)
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::internal("a run's issue is gone"))?
        .parse()
        .map_err(internal)?;
    if status.status_type() == StatusType::Closed {
        release_workspace(tenant, run.issue_id).await?;
    }
    let next = match outcome {
        RunOutcome::Failed => Some(IssueStatus::Blocked),
        RunOutcome::NeedsYou => Some(IssueStatus::NeedsYou),
        RunOutcome::Waiting if open.iter().any(|wait| wait.kind == "deliverable") => {
            Some(IssueStatus::InReview)
        }
        _ => None,
    }
    .filter(|next| *next != status && status.status_type() == StatusType::Open);
    if let Some(next) = next {
        tenant
            .update_issue(
                run.issue_id,
                &IssueChanges {
                    status: Some((next.as_str(), false)),
                    ..IssueChanges::default()
                },
            )
            .await
            .map_err(internal)?;
        status_changed(tenant, changes, run.issue_id, next).await?;
        if let Some(issue) = issue_view(tenant, run.issue_id, run.responsible_member_id).await? {
            changes.push(issue.change(ChangeKind::Updated)?);
        }
    }

    for (comment, author) in tenant
        .convert_unacknowledged_comments(run.issue_id)
        .await
        .map_err(internal)?
    {
        changes.push(Comment::delivery_changed(tenant, comment).await?);
        add_trigger(
            tenant,
            run.issue_id,
            TriggerKind::Comment,
            json!({ "comment_id": CommentId::from_uuid(comment), "converted": true }),
            Source {
                actor_member_id: author,
                comment_id: Some(comment),
                wait_id: None,
            },
            &format!("comment:{comment}"),
        )
        .await?;
    }
    Ok(ended)
}

/// In the shared and existing modes a writing team's run takes the one checkout of its project
/// on the worker (section 7.7). Returns the issue that holds it when that is another issue.
async fn checkout_holder(
    tenant: &mut Tenant,
    run: &RunRow,
    worker: WorkerId,
) -> Result<Option<Uuid>> {
    let Some(team) = tenant
        .get_team(run.team_id, &Sight::all())
        .await
        .map_err(internal)?
    else {
        return Ok(None);
    };
    if team.repo_access != "write" {
        return Ok(None);
    }
    let rows = tenant
        .list_workspace_policies(team.project_id)
        .await
        .map_err(internal)?;
    let mode = workspace::mode_for(rows, TeamId::from_uuid(team.id), worker)?;
    if !matches!(mode, WorkspaceMode::Shared | WorkspaceMode::Existing) {
        return Ok(None);
    }
    tenant
        .take_checkout_lease(worker.uuid(), team.project_id, run.issue_id, run.id)
        .await
        .map_err(internal)
}

fn truncate(text: &str, max: usize) -> &str {
    match text.char_indices().nth(max) {
        Some((at, _)) => &text[..at],
        None => text,
    }
}

fn run_trigger(row: TriggerRow) -> Result<RunTrigger> {
    Ok(RunTrigger {
        id: TriggerId::from_uuid(row.id),
        kind: row.kind.parse().map_err(internal)?,
        payload: row.payload,
        actor_member_id: row.actor_member_id.map(MemberId::from_uuid),
        comment_id: row.comment_id.map(CommentId::from_uuid),
        created_at: row.created_at.into(),
    })
}

/// A transaction the orchestrator writes in, with the changes it publishes on commit.
pub(crate) struct Work {
    pub(crate) tenant: Tenant,
    pub(crate) changes: Vec<Change>,
}

impl Platform {
    pub(crate) async fn work(&self, org_id: Uuid) -> Result<Work> {
        Ok(Work {
            tenant: self.tenant(org_id).await?,
            changes: Vec::new(),
        })
    }

    pub(crate) async fn commit(&self, work: Work) -> Result<()> {
        let Work {
            mut tenant,
            changes,
        } = work;
        publish(&mut tenant, &changes).await?;
        tenant.commit().await.map_err(internal)?;
        if !changes.is_empty() {
            self.notify_changes();
        }
        Ok(())
    }

    /// Ends `work` without keeping anything. Its row locks end before this returns, not when
    /// the connection goes back to the pool, so whatever the caller does next does not run
    /// into them.
    pub(crate) async fn rollback(&self, work: Work) {
        if let Err(error) = work.tenant.rollback().await {
            tracing::warn!(%error, "cannot roll back a transaction; its connection is dropped");
        }
    }

    /// Runs `body` in a transaction of its own and ends it before returning: commits it when
    /// `body` succeeds, and rolls it back when `body` fails.
    pub(crate) async fn in_work<T>(
        &self,
        org: OrganizationId,
        body: impl AsyncFnOnce(&mut Work) -> Result<T>,
    ) -> Result<T> {
        let mut work = self.work(org.uuid()).await?;
        match body(&mut work).await {
            Ok(value) => {
                self.commit(work).await?;
                Ok(value)
            }
            Err(error) => {
                self.rollback(work).await;
                Err(error)
            }
        }
    }

    /// Wakes the orchestrator when a trigger is inserted, a run ends or is asked to stop, a hold
    /// is released, or a wait is registered, on any replica.
    pub async fn orchestration_signals(&self) -> Result<OrchestrationSignals> {
        self.database()
            .orchestration_signals()
            .await
            .map_err(internal)
    }

    /// One pass over every organization whose orchestration is due. Safe to run on several
    /// replicas at once: each organization is claimed by one of them, and the locks of section
    /// 5.3 hold whatever the claims do. Returns how many organizations it worked on.
    pub async fn orchestrate_due(
        &self,
        chooser: &dyn WorkerChooser,
        channel: &dyn RunChannel,
    ) -> Result<usize> {
        let claimed = self
            .database()
            .system()
            .claim_due_organizations(LEASE, BATCH)
            .await
            .map_err(internal)?;
        for (org_id, lease_until) in &claimed {
            let org = OrganizationId::from_uuid(*org_id);
            let next = match self.orchestrate(org, chooser, channel).await {
                Ok(next) => next,
                Err(error) => {
                    tracing::warn!(%org, %error, "orchestration failed; retrying");
                    OffsetDateTime::now_utc() + PLACEMENT_RETRY
                }
            };
            if let Err(error) = self
                .database()
                .system()
                .finish_orchestration(*org_id, *lease_until, next)
                .await
            {
                tracing::warn!(%org, %error, "cannot record when the organization next needs a look");
            }
        }
        Ok(claimed.len())
    }

    /// Everything one organization needs now: due waits, dispatch for every team with work,
    /// placement, and cancels. Returns when it next needs a look. Every step runs even when an
    /// earlier one failed, and each step skips the items that fail (see [`crate::isolation`]).
    pub async fn orchestrate(
        &self,
        org: OrganizationId,
        chooser: &dyn WorkerChooser,
        channel: &dyn RunChannel,
    ) -> Result<OffsetDateTime> {
        self.step(org, Step::Waits, self.sweep_waits(org).await);
        self.step(org, Step::Approvals, self.sweep_approvals(org).await);
        self.step(org, Step::Budgets, self.sweep_budgets(org).await);
        self.step(org, Step::IdleTeams, self.sweep_idle_teams(org).await);
        self.step(org, Step::Credentials, self.sweep_credentials(org).await);
        self.step(
            org,
            Step::LostAttempts,
            self.reclaim_lost_attempts(org).await,
        );
        self.step(
            org,
            Step::NeedsRecovery,
            self.mark_needs_recovery(org).await,
        );
        let relocating = self
            .step(org, Step::Relocations, self.advance_relocations(org).await)
            .unwrap_or(true);
        self.step(org, Step::PullRequests, self.poll_pull_requests(org).await);
        let teams = async {
            self.tenant(org.uuid())
                .await?
                .teams_with_pending_work()
                .await
                .map_err(internal)
        };
        let mut capped_until: Option<OffsetDateTime> = None;
        for team in self
            .step(org, Step::Dispatch, teams.await)
            .unwrap_or_default()
        {
            let dispatched = self
                .own_item(org, Step::Dispatch, team, async || {
                    self.dispatch(org, TeamId::from_uuid(team)).await
                })
                .await;
            if let Some(Dispatched::Capped(until)) = dispatched {
                capped_until = Some(capped_until.map_or(until, |at| at.min(until)));
            }
        }
        self.step(
            org,
            Step::Placement,
            self.place_runs(org, chooser, channel).await,
        );
        self.step(org, Step::Cancels, self.send_cancels(org, channel).await);
        self.step(org, Step::Stuck, self.mark_stuck(org).await);
        if let Err(error) = self.push().deliver(org.uuid()).await {
            tracing::warn!(%org, %error, "cannot push notifications");
        }

        let mut tenant = self.tenant(org.uuid()).await?;
        let now = OffsetDateTime::now_utc();
        let mut next = now + SWEEP;
        if let Some(until) = capped_until {
            next = next.min(until);
        }
        if let Some(due) = tenant.next_not_before().await.map_err(internal)? {
            next = next.min(due);
        }
        if let Some(due) = tenant.next_wait_due().await.map_err(internal)? {
            next = next.min(due);
        }
        if self.github().is_some()
            && let Some(due) = tenant.next_pull_request_poll().await.map_err(internal)?
        {
            next = next.min(due);
        }
        if relocating || tenant.has_unplaced_runs().await.map_err(internal)? {
            next = next.min(now + PLACEMENT_RETRY);
        }
        Ok(next)
    }

    /// What a step that failed as a whole returned, after noting the failure.
    fn step<T>(&self, org: OrganizationId, step: Step, done: Result<T>) -> Option<T> {
        done.inspect_err(|error| self.step_failed(org, step, error))
            .ok()
    }

    /// Marks the runs stuck in a state that should be brief, and says so once on each issue
    /// with the way out, run.force_end (section 5.9, RUN-17). Returns how many it marked.
    pub async fn mark_needs_recovery(&self, org: OrganizationId) -> Result<usize> {
        self.in_work(org, async |work| {
            let due = work
                .tenant
                .lock_runs_needing_recovery(RECOVERY_AFTER)
                .await
                .map_err(internal)?;
            let mut marked = 0;
            for id in due {
                let done = self
                    .item(org, work, Step::NeedsRecovery, id, async |work| {
                        let Some(run) = work
                            .tenant
                            .mark_needs_recovery(id)
                            .await
                            .map_err(internal)?
                        else {
                            return Ok(false);
                        };
                        Self::needs_recovery(work, &run).await?;
                        Ok(true)
                    })
                    .await?;
                marked += usize::from(done == Some(true));
            }
            Ok(marked)
        })
        .await
    }

    /// Says on a run newly marked as needing recovery, and on its issue, what to do.
    async fn needs_recovery(work: &mut Work, run: &RunRow) -> Result<()> {
        let text = if run.state == "running" {
            "The run's worker has been away longer than its pool's grace period. If it is \
             gone, end the run now with run.force_end."
                .to_owned()
        } else {
            format!(
                "The run has been {} for longer than it should be. If its worker is gone, end \
                 the run now with run.force_end.",
                run.state
            )
        };
        notice(&mut work.tenant, run, "warning", "needs_recovery", &text).await?;
        let change = run_change(&mut work.tenant, run, ChangeKind::Updated).await?;
        work.changes.push(change);
        if let Some(issue) =
            issue_view(&mut work.tenant, run.issue_id, run.responsible_member_id).await?
        {
            work.changes.push(issue.change(ChangeKind::Updated)?);
        }
        Ok(())
    }

    /// Keeps on each issue that waits on other issues why it cannot move, if something along its
    /// chain of waits is stuck, and the issue that cause is on (section 5.9, TEAM-21). Returns
    /// how many issues it changed.
    pub async fn mark_stuck(&self, org: OrganizationId) -> Result<usize> {
        self.in_work(org, async |work| {
            let issues = work.tenant.issues_to_unstick().await.map_err(internal)?;
            let mut changed = 0;
            for issue in issues {
                let done = self
                    .item(org, work, Step::Stuck, issue, async |work| {
                        Self::mark_issue_stuck(work, issue).await
                    })
                    .await?;
                changed += usize::from(done == Some(true));
            }
            self.item(org, work, Step::Stuck, org.uuid(), async |work| {
                notifications::settle_stuck(&mut work.tenant, &mut work.changes).await
            })
            .await?;
            Ok(changed)
        })
        .await
    }

    /// Keeps on one issue why it cannot move, and tells its responsible member. Returns whether
    /// the issue changed.
    async fn mark_issue_stuck(work: &mut Work, issue: Uuid) -> Result<bool> {
        let stuck = guards::stuck(&mut work.tenant, issue, None).await?;
        let cause = stuck
            .as_ref()
            .map(|(_, cause)| serde_json::to_value(cause))
            .transpose()
            .map_err(internal)?;
        let stored = stuck
            .as_ref()
            .zip(cause.as_ref())
            .map(|((source, _), cause)| (*source, cause));
        let updated = work
            .tenant
            .set_stuck(issue, stored)
            .await
            .map_err(internal)?;
        if let Some(responsible) = updated
            && let Some(view) = issue_view(&mut work.tenant, issue, responsible).await?
        {
            work.changes.push(view.change(ChangeKind::Updated)?);
        }
        let Some((source, cause)) = &stuck else {
            return Ok(updated.is_some());
        };
        let responsible = match updated {
            Some(member) => Some(member),
            None => work
                .tenant
                .issue_responsible(issue)
                .await
                .map_err(internal)?,
        };
        if let Some(member) = responsible {
            notifications::issue_stuck(
                &mut work.tenant,
                &mut work.changes,
                issue,
                member,
                *source,
                cause,
            )
            .await?;
        }
        Ok(updated.is_some())
    }

    /// Resolves the waits that came due or expired, each once, with its trigger (section 5.8).
    pub async fn sweep_waits(&self, org: OrganizationId) -> Result<usize> {
        self.in_work(org, async |work| {
            let due = work
                .tenant
                .lock_due_waits(&self.backing_off(org, Step::Waits), BATCH)
                .await
                .map_err(internal)?;
            let mut resolved = 0;
            for wait in &due {
                let fired = wait.due_at.is_some_and(|due_at| due_at <= wait.expires_at);
                let resolution = if fired {
                    WaitResolution::Done
                } else {
                    WaitResolution::TimedOut
                };
                let done = self
                    .item(org, work, Step::Waits, wait.id, async |work| {
                        resolve(&mut work.tenant, wait, resolution, Value::Null).await
                    })
                    .await?;
                resolved += usize::from(done == Some(true));
            }
            Ok(resolved)
        })
        .await
    }

    /// Releases the budget holds whose period rolled over (section 13.2).
    pub async fn sweep_budgets(&self, org: OrganizationId) -> Result<()> {
        self.in_work(org, async |work| {
            let now = OffsetDateTime::now_utc();
            for hold in work.tenant.budget_holds().await.map_err(internal)? {
                self.item(org, work, Step::Budgets, hold.id, async |work| {
                    let Some(budget) = work.tenant.budget(hold.scope_id).await.map_err(internal)?
                    else {
                        return Ok(());
                    };
                    budgets::reconcile(&mut work.tenant, &mut work.changes, &budget, None, now)
                        .await
                })
                .await?;
            }
            Ok(())
        })
        .await
    }

    /// The dispatcher for one team (section 5.3): lock the team, stop if it is held or busy,
    /// take the head of its queue, and start a run on it that consumes its pending triggers.
    /// Returns the run it started, if any.
    pub async fn dispatch_team(&self, org: OrganizationId, team: TeamId) -> Result<Option<Run>> {
        Ok(match self.dispatch(org, team).await? {
            Dispatched::Started(run) => Some(*run),
            Dispatched::Capped(_) | Dispatched::Nothing => None,
        })
    }

    /// The dispatcher's pass for one team. An issue at its run cap keeps its triggers and the
    /// next issue is tried; at the team's cap nothing starts (section 5.9). Either way the answer
    /// says when the window allows the next start.
    async fn dispatch(&self, org: OrganizationId, team: TeamId) -> Result<Dispatched> {
        self.in_work(org, async |work| {
            let tenant = &mut work.tenant;
            let Some(locked) = tenant
                .lock_team_for_dispatch(team.uuid())
                .await
                .map_err(internal)?
            else {
                return Ok(Dispatched::Nothing);
            };
            if guards::held(tenant, locked.id, locked.project_id, None, None)
                .await?
                .is_some()
                || tenant
                    .active_run_of_team(locked.id)
                    .await
                    .map_err(internal)?
                    .is_some()
            {
                return Ok(Dispatched::Nothing);
            }
            let settings = GuardSettings::of_team(tenant, locked.id).await?;
            let now = OffsetDateTime::now_utc();
            let mut capped_until: Option<OffsetDateTime> = None;
            let mut head = None;
            for entry in tenant
                .team_queue(locked.id, DISPATCH_LOOKAHEAD)
                .await
                .map_err(internal)?
            {
                match guards::capped(tenant, &settings, locked.id, entry.issue_id, now).await? {
                    Some(until) => {
                        capped_until = Some(capped_until.map_or(until, |at| at.min(until)));
                    }
                    None => {
                        head = Some(entry);
                        break;
                    }
                }
            }
            let Some(head) = head else {
                return Ok(capped_until.map_or(Dispatched::Nothing, Dispatched::Capped));
            };
            let row = match tenant
                .insert_run(
                    RunId::new().uuid(),
                    head.issue_id,
                    locked.id,
                    head.responsible_member_id,
                )
                .await
            {
                Ok(row) => row,
                Err(error) if unique_violation(&error).is_some() => return Ok(Dispatched::Nothing),
                Err(error) => return Err(internal(error)),
            };
            budgets::charge(
                tenant,
                &mut work.changes,
                head.issue_id,
                locked.id,
                locked.project_id,
                Charge {
                    runs: 1.0,
                    ..Charge::default()
                },
                OffsetDateTime::now_utc(),
            )
            .await?;
            for comment in tenant
                .consume_triggers(head.issue_id, row.id)
                .await
                .map_err(internal)?
                .into_iter()
                .filter_map(|trigger| trigger.comment_id)
            {
                work.changes
                    .push(Comment::delivery_changed(tenant, comment).await?);
            }
            work_started(tenant, &mut work.changes, &row).await?;
            let change = run_change(tenant, &row, ChangeKind::Created).await?;
            let run = Run::load(tenant, row, &Sight::all()).await?;
            work.changes.push(change);
            Ok(Dispatched::Started(Box::new(run)))
        })
        .await
    }

    /// Offers every queued run to the scheduler and sends the placed ones to their workers.
    pub async fn place_runs(
        &self,
        org: OrganizationId,
        chooser: &dyn WorkerChooser,
        channel: &dyn RunChannel,
    ) -> Result<usize> {
        let queued = self
            .tenant(org.uuid())
            .await?
            .runs_to_place(&self.backing_off(org, Step::Placement), BATCH)
            .await
            .map_err(internal)?;
        let mut placed = 0;
        for run in &queued {
            let done = self
                .own_item(org, Step::Placement, run.id, async || {
                    self.place_run(org, chooser, channel, run).await
                })
                .await;
            placed += usize::from(done == Some(true));
        }
        Ok(placed)
    }

    /// Offers one queued run to the scheduler and sends it to its worker if placed. Returns
    /// whether the worker took it.
    async fn place_run(
        &self,
        org: OrganizationId,
        chooser: &dyn WorkerChooser,
        channel: &dyn RunChannel,
        run: &RunRow,
    ) -> Result<bool> {
        let request = PlacementRequest {
            org_id: org,
            run_id: RunId::from_uuid(run.id),
            issue_id: IssueId::from_uuid(run.issue_id),
            team_id: TeamId::from_uuid(run.team_id),
        };
        let worker = match chooser.choose(self, &request).await? {
            Placement::Worker(worker) => worker,
            Placement::Blocked(RunBlockedReason::AccountLimited)
                if self.wait_out_limit(org, run).await? =>
            {
                return Ok(false);
            }
            Placement::Blocked(reason) => {
                if run.blocked_reason.as_deref() != Some(reason.as_str()) {
                    self.block(org, run.id, None, reason, None).await?;
                    if reason == RunBlockedReason::LoginProviderMismatch {
                        self.notice_provider_mismatch(org, run).await?;
                    }
                }
                return Ok(false);
            }
        };
        let mut work = self.work(org.uuid()).await?;
        let begun: Result<Begun> = async {
            let Some(started) = work.tenant.start_attempt(run.id).await.map_err(internal)? else {
                return Ok(Begun::Taken);
            };
            if let Some(holder) = checkout_holder(&mut work.tenant, run, worker).await? {
                return Ok(Begun::CheckoutBusy(holder));
            }
            let triggers = work
                .tenant
                .assignment_triggers(run.issue_id, run.id)
                .await
                .map_err(internal)?
                .into_iter()
                .map(run_trigger)
                .collect::<Result<Vec<_>>>()?;
            let change = run_change(&mut work.tenant, &started, ChangeKind::Updated).await?;
            work.changes.push(change);
            Ok(Begun::Started(Box::new(started), triggers))
        }
        .await;
        let (started, triggers) = match begun {
            Ok(Begun::Started(started, triggers)) => {
                self.commit(work).await?;
                (*started, triggers)
            }
            Ok(Begun::Taken) => {
                self.rollback(work).await;
                return Ok(false);
            }
            Ok(Begun::CheckoutBusy(holder)) => {
                self.rollback(work).await;
                let reason = RunBlockedReason::CheckoutBusy;
                if run.blocked_reason.as_deref() != Some(reason.as_str())
                    || run.blocked_by_issue_id != Some(holder)
                {
                    self.block(org, run.id, None, reason, Some(holder)).await?;
                }
                return Ok(false);
            }
            Err(error) => {
                self.rollback(work).await;
                return Err(error);
            }
        };
        let attempt = u32::try_from(started.current_attempt).map_err(internal)?;
        let assignment = RunAssignment {
            org_id: org,
            run_id: request.run_id,
            attempt,
            worker_id: worker,
            issue_id: request.issue_id,
            team_id: request.team_id,
            responsible_member_id: MemberId::from_uuid(started.responsible_member_id),
            triggers,
        };
        self.sync_team_repository_rules(org, run.team_id).await;
        match channel.assign(assignment).await {
            Ok(()) => return Ok(true),
            Err(error @ (ChannelError::NotConnected | ChannelError::Refused(_))) => {
                let reason = match error {
                    ChannelError::Refused(reason) => reason,
                    _ => RunBlockedReason::WorkerOffline,
                };
                self.in_work(org, async |work| {
                    if work
                        .tenant
                        .return_attempt(run.id, started.current_attempt, reason.as_str())
                        .await
                        .map_err(internal)?
                        && let Some(row) = work.tenant.get_run(run.id).await.map_err(internal)?
                    {
                        let change =
                            run_change(&mut work.tenant, &row, ChangeKind::Updated).await?;
                        work.changes.push(change);
                    }
                    Ok(())
                })
                .await?;
            }
            Err(error) => {
                tracing::warn!(run = %request.run_id, %error, "the assignment may not have reached its worker");
                self.block(
                    org,
                    run.id,
                    Some(started.current_attempt),
                    RunBlockedReason::WorkerOffline,
                    None,
                )
                .await?;
            }
        }
        Ok(false)
    }

    /// Tells the issue why its run waits with `login_provider_mismatch` (D28 with D67): the
    /// provider of the team's model, the worker's chosen oh-my-pi login, and what to change.
    /// Gremlet never switches the chosen login by itself.
    async fn notice_provider_mismatch(&self, org: OrganizationId, run: &RunRow) -> Result<()> {
        let noticed = self.in_work(org, async |work| {
        let providers = accounts::model_providers(&mut work.tenant, run.team_id).await?;
        let mut mismatch = None;
        for login in work.tenant.worker_logins(None).await.map_err(internal)? {
            if !login.chosen || login.harness != Harness::OhMyPi.as_str() {
                continue;
            }
            let usable = work
                .tenant
                .sign_in_worker(login.worker_id)
                .await
                .map_err(internal)?
                .is_some_and(|worker| {
                    worker
                        .owner_member_id
                        .is_none_or(|owner| owner == run.responsible_member_id)
                });
            if let Some(model) = providers.iter().find(|p| **p != login.provider)
                && usable
            {
                mismatch = Some((model.clone(), login.provider));
                break;
            }
        }
        let Some((model, login)) = mismatch else {
            return Ok(false);
        };
        let notice = NewEvent {
            attempt: None,
            session_agent_id: None,
            kind: "notice".to_owned(),
            item_id: String::new(),
            payload: json!({
                "level": "warning",
                "code": RunBlockedReason::LoginProviderMismatch.as_str(),
                "text": format!(
                    "This team's model uses {model}; this worker's oh-my-pi login is {login}. \
                     Choose {model} as the worker's login, or change the team's models."
                ),
                "model_provider": model,
                "login_provider": login,
            }),
            occurred_at: OffsetDateTime::now_utc(),
            backfilled: false,
        };
        work.tenant
            .append_events(run.issue_id, run.id, &[notice])
            .await
            .map_err(internal)?;
        Ok(true)
        })
        .await?;
        if noticed {
            self.runs().stored();
        }
        Ok(())
    }

    /// A run that only a limited worker login keeps from starting does not hold its team
    /// (D31, section 10.4): it ends as waiting, with a timer wait on the issue at the soonest
    /// moment a login of the team's harness lifts and a notice that names it, and the issue
    /// starts again by itself then. False when no login of the harness is limited any more, so
    /// the run stays queued with the cause.
    async fn wait_out_limit(&self, org: OrganizationId, run: &RunRow) -> Result<bool> {
        let waited = self.in_work(org, async |work| {
        let Some(team) = work
            .tenant
            .get_team(run.team_id, &Sight::all())
            .await
            .map_err(internal)?
        else {
            return Ok(false);
        };
        let mut logins = Vec::new();
        for login in work.tenant.worker_logins(None).await.map_err(internal)? {
            let serves_this_run = login.chosen
                && login.harness == team.harness
                && work
                    .tenant
                    .sign_in_worker(login.worker_id)
                    .await
                    .map_err(internal)?
                    .is_some_and(|worker| {
                        worker
                            .owner_member_id
                            .is_none_or(|owner| owner == run.responsible_member_id)
                    });
            if serves_this_run {
                logins.push(login);
            }
        }
        let ids: Vec<Uuid> = logins.iter().map(|login| login.id).collect();
        let limits = work.tenant.account_limits(&ids).await.map_err(internal)?;
        let now = OffsetDateTime::now_utc();
        let Some((login, lifts_at)) = accounts::limited_until(&limits)
            .into_iter()
            .filter(|(_, until)| *until > now)
            .min_by_key(|(_, until)| *until)
            .and_then(|(id, until)| Some((logins.iter().find(|login| login.id == id)?, until)))
        else {
            return Ok(false);
        };
        let until = lifts_at
            .format(&time::format_description::well_known::Rfc3339)
            .map_err(internal)?;
        let notice = NewEvent {
            attempt: None,
            session_agent_id: None,
            kind: "notice".to_owned(),
            item_id: String::new(),
            payload: json!({
                "level": "warning",
                "code": "account_limited",
                "text": format!(
                    "This worker's {} login for {} is at its limit until {until}. The issue \
                     waits and starts again by itself then; the team takes other work meanwhile.",
                    login.provider, login.harness,
                ),
                "worker_id": WorkerId::from_uuid(login.worker_id).to_string(),
                "harness": login.harness,
                "limited_until": until,
            }),
            occurred_at: now,
            backfilled: false,
        };
        work.tenant
            .append_events(run.issue_id, run.id, &[notice])
            .await
            .map_err(internal)?;
        let wait = Wait::from_row(
            insert_wait(
                &mut work.tenant,
                &WaitSpec {
                    issue_id: IssueId::from_uuid(run.issue_id),
                    kind: WaitKind::Timer,
                    created_by_run_id: Some(RunId::from_uuid(run.id)),
                    waited_issue_id: None,
                    reference: None,
                    note: Some("the account's limit window resets".to_owned()),
                    due_at: Some(lifts_at),
                    max_age: None,
                },
            )
            .await?,
        )?;
        work.changes.push(Change::new(
            "wait",
            wait.id.uuid(),
            ChangeKind::Created,
            format!("{} wait", wait.kind),
            &wait,
            Audience::issue(wait.issue_id),
        )?);
        end_run(&mut work.tenant, &mut work.changes, run, None, None).await?;
        Ok(true)
        })
        .await?;
        if waited {
            self.runs().stored();
        }
        Ok(waited)
    }

    async fn block(
        &self,
        org: OrganizationId,
        run_id: Uuid,
        attempt: Option<i32>,
        reason: RunBlockedReason,
        blocked_by_issue_id: Option<Uuid>,
    ) -> Result<()> {
        self.in_work(org, async |work| {
            if work
                .tenant
                .block_run(run_id, attempt, reason.as_str(), blocked_by_issue_id)
                .await
                .map_err(internal)?
                && let Some(row) = work.tenant.get_run(run_id).await.map_err(internal)?
            {
                let change = run_change(&mut work.tenant, &row, ChangeKind::Updated).await?;
                work.changes.push(change);
            }
            Ok(())
        })
        .await
    }

    /// Sends a cancel, once, for every run asked to stop that a worker may be running.
    pub async fn send_cancels(
        &self,
        org: OrganizationId,
        channel: &dyn RunChannel,
    ) -> Result<usize> {
        let due = self
            .in_work(org, async |work| {
                work.tenant
                    .cancels_due(&self.backing_off(org, Step::Cancels), BATCH)
                    .await
                    .map_err(internal)
            })
            .await?;
        let mut sent = 0;
        for id in due {
            let claimed = self
                .own_item(org, Step::Cancels, id, async || {
                    self.in_work(org, async |work| {
                        let Some(run) = work.tenant.claim_cancel(id).await.map_err(internal)?
                        else {
                            return Ok(None);
                        };
                        Ok(Some(RunCancel {
                            org_id: org,
                            run_id: RunId::from_uuid(run.id),
                            attempt: u32::try_from(run.current_attempt).map_err(internal)?,
                            reason: run
                                .stop_reason
                                .as_deref()
                                .unwrap_or("stopped")
                                .parse()
                                .map_err(internal)?,
                        }))
                    })
                    .await
                })
                .await;
            let Some(cancel) = claimed.flatten() else {
                continue;
            };
            sent += 1;
            if let Err(error) = channel.cancel(cancel).await {
                tracing::info!(run = %id, %error, "the cancel did not reach its worker");
            }
        }
        Ok(sent)
    }

    /// A worker's report about an attempt: the gateway calls this for every run status frame.
    /// A report about an attempt that is not the run's current one, or about a run that has
    /// ended, changes nothing (section 5.6).
    pub async fn report_run(
        &self,
        org: OrganizationId,
        run_id: RunId,
        attempt: u32,
        report: RunReport,
    ) -> Result<()> {
        let ended = self.in_work(org, async |work| {
        let run = work
            .tenant
            .lock_run(run_id.uuid())
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::not_found("no run has this id"))?;
        let current = u32::try_from(run.current_attempt).map_err(internal)?;
        if run.state == "ended" || current != attempt {
            return Ok(false);
        }
        let ended = match report {
            RunReport::Running => {
                work.tenant
                    .confirm_restored(run.id, run.current_attempt)
                    .await
                    .map_err(internal)?;
                if work
                    .tenant
                    .mark_run_running(run.id, run.current_attempt)
                    .await
                    .map_err(internal)?
                    && let Some(row) = work.tenant.get_run(run.id).await.map_err(internal)?
                {
                    let change = run_change(&mut work.tenant, &row, ChangeKind::Updated).await?;
                    work.changes.push(change);
                    notifications::resolve_runs(&mut work.tenant, &mut work.changes, run.issue_id)
                        .await?;
                }
                false
            }
            RunReport::Refused { reason } if run.stop_reason.is_none() => {
                if work
                    .tenant
                    .block_run(run.id, Some(run.current_attempt), reason.as_str(), None)
                    .await
                    .map_err(internal)?
                    && let Some(row) = work.tenant.get_run(run.id).await.map_err(internal)?
                {
                    let change = run_change(&mut work.tenant, &row, ChangeKind::Updated).await?;
                    work.changes.push(change);
                    let member = responsible(&mut work.tenant, &run).await?;
                    notifications::raise(
                        &mut work.tenant,
                        &mut work.changes,
                        Raise {
                            parts: NotificationParts::AssignmentRefused { reason },
                            member,
                            issue: Some(run.issue_id),
                            team: Some(run.team_id),
                            reference: format!("refused:{run_id}"),
                            excerpt: None,
                            actor: None,
                        },
                    )
                    .await?;
                }
                false
            }
            RunReport::Refused { .. } => {
                end_run(&mut work.tenant, &mut work.changes, &run, None, None).await?;
                true
            }
            RunReport::Ended { failure, note } => {
                end_run(
                    &mut work.tenant,
                    &mut work.changes,
                    &run,
                    failure.as_deref(),
                    note.as_deref(),
                )
                .await?;
                true
            }
            RunReport::Retry { failure } => {
                let guards = GuardSettings::of_team(&mut work.tenant, run.team_id).await?;
                let failures = u32::try_from(run.failed_attempts).map_err(internal)? + 1;
                if run.stop_reason.is_some() || failures >= guards.attempt_limit {
                    let detail = if run.stop_reason.is_some() {
                        failure
                    } else {
                        format!("{failure} (failed {failures} attempts)")
                    };
                    end_run(
                        &mut work.tenant,
                        &mut work.changes,
                        &run,
                        Some(&detail),
                        None,
                    )
                    .await?;
                    true
                } else {
                    let wait = guards.backoff(failures);
                    let not_before = OffsetDateTime::now_utc() + wait;
                    if work
                        .tenant
                        .requeue_after_failure(run.id, run.current_attempt, not_before)
                        .await
                        .map_err(internal)?
                        && let Some(row) = work.tenant.get_run(run.id).await.map_err(internal)?
                    {
                        notice(
                            &mut work.tenant,
                            &row,
                            "warning",
                            "attempt_failed",
                            &format!(
                                "The attempt failed ({failure}); attempt {} of {} starts in {} seconds.",
                                failures + 1,
                                guards.attempt_limit,
                                wait.whole_seconds()
                            ),
                        )
                        .await?;
                        let change =
                            run_change(&mut work.tenant, &row, ChangeKind::Updated).await?;
                        work.changes.push(change);
                    }
                    false
                }
            }
        };
        Ok(ended)
        })
        .await?;
        if ended {
            self.runs().stored();
        }
        Ok(())
    }

    /// Registers a wait on an issue (section 5.8). The toolset's wait tools call this.
    pub async fn add_wait(&self, org: OrganizationId, spec: WaitSpec) -> Result<Wait> {
        self.in_work(org, async |work| {
            let row = insert_wait(&mut work.tenant, &spec).await?;
            let wait = Wait::from_row(row)?;
            work.changes.push(Change::new(
                "wait",
                wait.id.uuid(),
                ChangeKind::Created,
                format!("{} wait", wait.kind),
                &wait,
                Audience::issue(wait.issue_id),
            )?);
            Ok(wait)
        })
        .await
    }

    /// Resolves the open waits on an ask, an approval, a deliverable, or a background command,
    /// and wakes each waiting issue. Returns how many it resolved.
    pub async fn resolve_waits(
        &self,
        org: OrganizationId,
        kind: WaitKind,
        reference: &str,
        detail: Value,
    ) -> Result<usize> {
        if matches!(kind, WaitKind::Timer | WaitKind::Issue) {
            return Err(Error::invalid_input(
                "timer and issue waits resolve on their own",
            ));
        }
        self.in_work(org, async |work| {
            let resolved =
                resolve_waits_on(&mut work.tenant, kind, None, Some(reference), detail).await?;
            Ok(resolved)
        })
        .await
    }
}
