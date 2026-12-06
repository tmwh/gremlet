//! Runs, holds, waits, and a team's queue as operations (architecture sections 5.3, 5.4, 5.7,
//! and 5.8). The orchestrator that acts on them is in [`crate::orchestration`].

use std::collections::BTreeMap;

use gremlet_core::id::{
    BudgetId, HoldId, IssueId, MemberId, OrganizationId, ProjectId, RunId, TeamId, WaitId,
};
use gremlet_core::model::{
    HoldReason, HoldScope, IssuePriority, Role, RunBlockedReason, RunOutcome, RunState, StopReason,
    TriggerKind, UsageState, WaitKind, WaitResolution,
};
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::{HoldRow, NewHold, RunRow, Tenant, WaitRow};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::issue::{Stuck, find_row};
use super::structure::{decode_cursor, encode_cursor, optional, sight};
use super::worker::limit;
use crate::accounts::model_provider;
use crate::operation::{
    Audience, Capability, Change, ChangeKind, Cx, Decision, Effect, Exposure, HttpBinding,
    Operation, OperationDef,
};
use crate::orchestration::{end_run, hold_released, run_change, stop_run};
use crate::platform::internal;
use crate::runs::notice;
use gremlet_db::Sight;

const NOTE_MAX_CHARS: usize = 500;

/// Every surface but the agents' own toolset: a team does not stop or pause itself.
const PEOPLE: Exposure = Exposure {
    api: true,
    mcp_remote: true,
    mcp_injected: false,
    cli: true,
};

/// One execution of a team on an issue (section 5.1).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Run {
    /// The run's identifier.
    pub id: RunId,
    /// The issue the run works on.
    pub issue_id: IssueId,
    /// The issue's key.
    pub issue_key: String,
    /// The team that runs.
    pub team_id: TeamId,
    /// The member whose accounts pay for the run and whose permissions bound it.
    pub responsible_member_id: MemberId,
    /// Where the run is: queued, starting, running, ending, or ended.
    pub state: RunState,
    /// Why a queued run has not started. Null when nothing stops it.
    pub blocked_reason: Option<RunBlockedReason>,
    /// With `checkout_busy`: the issue whose run holds the project's one checkout on the worker.
    pub blocked_by_issue_id: Option<IssueId>,
    /// With `provider_key_missing` or `provider_login_only`: the provider of the lead's model,
    /// whose key is missing or which takes only a worker's login. Null when the lead's model
    /// names no provider.
    pub blocked_provider: Option<String>,
    /// Why the run was asked to stop, if it was.
    pub stop_reason: Option<StopReason>,
    /// The number of the current placement on a worker; 0 before the first.
    pub attempt: u32,
    /// How the run ended. Null until it has.
    pub outcome: Option<RunOutcome>,
    /// The error of a failed run, or why a stopped one stopped.
    pub outcome_detail: Option<String>,
    /// The run's one-line note.
    pub note: Option<String>,
    /// How many times the harness compacted the conversation during the run (D69).
    pub compactions: u32,
    /// With `backoff`: the run is not offered to a worker before this time (RUN-16).
    pub not_before: Option<Timestamp>,
    /// Attempts that failed to start or hit a transient harness error and were tried again.
    pub failed_attempts: u32,
    /// Whether the ended run changed anything: a status, a comment, a deliverable, a new issue,
    /// ask, or approval, or the workspace. Null until it ends.
    pub made_progress: Option<bool>,
    /// Since when the run has stayed too long in a state that should be brief: starting or
    /// ending past its timeout, or running with its worker away past the pool's grace period.
    /// run.force_end ends it (RUN-17). Null while nothing is stuck.
    pub needs_recovery_since: Option<Timestamp>,
    /// What the platform knows of the run's usage: unknown when it ended without a report, until
    /// a late one arrives (AGT-19).
    pub usage_state: UsageState,
    /// When the team took the issue.
    pub started_at: Timestamp,
    /// When the run ended. Null while it has not.
    pub ended_at: Option<Timestamp>,
}

impl Run {
    fn from_row(row: RunRow, issue_key: String) -> Result<Self> {
        Ok(Self {
            id: RunId::from_uuid(row.id),
            issue_id: IssueId::from_uuid(row.issue_id),
            issue_key,
            team_id: TeamId::from_uuid(row.team_id),
            responsible_member_id: MemberId::from_uuid(row.responsible_member_id),
            state: row.state.parse().map_err(internal)?,
            blocked_reason: row
                .blocked_reason
                .as_deref()
                .map(str::parse)
                .transpose()
                .map_err(internal)?,
            blocked_by_issue_id: row.blocked_by_issue_id.map(IssueId::from_uuid),
            blocked_provider: None,
            stop_reason: row
                .stop_reason
                .as_deref()
                .map(str::parse)
                .transpose()
                .map_err(internal)?,
            attempt: u32::try_from(row.current_attempt).map_err(internal)?,
            outcome: row
                .outcome
                .as_deref()
                .map(str::parse)
                .transpose()
                .map_err(internal)?,
            outcome_detail: row.outcome_detail,
            note: row.note,
            compactions: u32::try_from(row.compactions).map_err(internal)?,
            not_before: row.not_before.map(Into::into),
            failed_attempts: u32::try_from(row.failed_attempts).map_err(internal)?,
            made_progress: row.made_progress,
            needs_recovery_since: row.needs_recovery_since.map(Into::into),
            usage_state: UsageState::Pending,
            started_at: row.started_at.into(),
            ended_at: row.ended_at.map(Into::into),
        })
    }

    /// The runs the caller may see, in the order given: a run on an issue in a project hidden
    /// from the caller is left out.
    pub(crate) async fn load_all(
        tenant: &mut Tenant,
        rows: Vec<RunRow>,
        sight: &Sight,
    ) -> Result<Vec<Self>> {
        let ids: Vec<Uuid> = rows.iter().map(|row| row.issue_id).collect();
        let keys: BTreeMap<Uuid, String> = tenant
            .issue_keys(&ids, sight)
            .await
            .map_err(internal)?
            .into_iter()
            .collect();
        let mut runs: Vec<Self> = rows
            .into_iter()
            .filter_map(|row| {
                let key = keys.get(&row.issue_id)?.clone();
                Some(Self::from_row(row, key))
            })
            .collect::<Result<_>>()?;
        let ids: Vec<Uuid> = runs.iter().map(|run| run.id.uuid()).collect();
        let usage: BTreeMap<Uuid, String> = tenant
            .runs_usage_state(&ids)
            .await
            .map_err(internal)?
            .into_iter()
            .collect();
        for run in &mut runs {
            if let Some(state) = usage.get(&run.id.uuid()) {
                run.usage_state = state.parse().map_err(internal)?;
            }
        }
        let by_provider = |run: &Self| {
            matches!(
                run.blocked_reason,
                Some(RunBlockedReason::ProviderKeyMissing | RunBlockedReason::ProviderLoginOnly)
            )
        };
        let teams: Vec<Uuid> = runs
            .iter()
            .filter(|run| by_provider(run))
            .map(|run| run.team_id.uuid())
            .collect();
        if !teams.is_empty() {
            let models: BTreeMap<Uuid, Option<String>> = tenant
                .lead_models(&teams)
                .await
                .map_err(internal)?
                .into_iter()
                .collect();
            for run in runs.iter_mut().filter(|run| by_provider(run)) {
                run.blocked_provider = models
                    .get(&run.team_id.uuid())
                    .and_then(Option::as_deref)
                    .and_then(model_provider)
                    .map(str::to_owned);
            }
        }
        Ok(runs)
    }

    pub(crate) async fn load(tenant: &mut Tenant, row: RunRow, sight: &Sight) -> Result<Self> {
        Self::load_all(tenant, vec![row], sight)
            .await?
            .pop()
            .ok_or_else(|| Error::not_found("no run has this id"))
    }
}

/// What a waiting issue waits for (section 5.8).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Wait {
    /// The wait's identifier.
    pub id: WaitId,
    /// The issue that waits.
    pub issue_id: IssueId,
    /// That issue's key, in a listing; empty elsewhere.
    pub issue_key: String,
    /// What it waits for.
    pub kind: WaitKind,
    /// For an issue wait: the issue waited on. In a listing, null when the caller may not see
    /// that issue.
    pub waited_issue_id: Option<IssueId>,
    /// For an ask, approval, deliverable, or command wait: what resolves it.
    pub reference: Option<String>,
    /// What the wait is for, as the run that registered it said.
    pub note: Option<String>,
    /// For a timer: when it comes due.
    pub due_at: Option<Timestamp>,
    /// When the wait resolves as timed out if nothing else resolved it.
    pub expires_at: Timestamp,
    /// When it resolved. Null while it is open.
    pub resolved_at: Option<Timestamp>,
    /// How it resolved.
    pub resolution: Option<WaitResolution>,
    /// The run that registered it.
    pub created_by_run_id: Option<RunId>,
    /// When it was registered.
    pub created_at: Timestamp,
}

impl Wait {
    pub(crate) fn from_row(row: WaitRow) -> Result<Self> {
        Ok(Self {
            id: WaitId::from_uuid(row.id),
            issue_id: IssueId::from_uuid(row.issue_id),
            issue_key: String::new(),
            kind: row.kind.parse().map_err(internal)?,
            waited_issue_id: row.waited_issue_id.map(IssueId::from_uuid),
            reference: row.reference,
            note: row.note,
            due_at: row.due_at.map(Into::into),
            expires_at: row.expires_at.into(),
            resolved_at: row.resolved_at.map(Into::into),
            resolution: row
                .resolution
                .as_deref()
                .map(str::parse)
                .transpose()
                .map_err(internal)?,
            created_by_run_id: row.created_by_run_id.map(RunId::from_uuid),
            created_at: row.created_at.into(),
        })
    }
}

/// A stop or pause on a scope (section 5.7), by a person, by a managing team on a scope below it
/// (US-18.5), or by the platform. A held scope starts no runs until the hold is released.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Hold {
    /// The hold's identifier.
    pub id: HoldId,
    /// What the hold covers.
    pub scope_type: HoldScope,
    /// The organization, project, team, or issue it covers.
    pub scope_id: String,
    /// Why it was placed.
    pub reason: HoldReason,
    /// What the person who placed it said.
    pub note: Option<String>,
    /// The person who placed it. Null when a team or the platform did.
    pub set_by_member_id: Option<MemberId>,
    /// The managing team that placed it. Null when a person or the platform did.
    pub set_by_team_id: Option<TeamId>,
    /// When it was placed.
    pub created_at: Timestamp,
    /// The person who released it. Null, with released_by_team_id null too, when the platform
    /// released it, or when the change that took what a team paused out from below that team
    /// did.
    pub released_by_member_id: Option<MemberId>,
    /// The managing team that released it.
    pub released_by_team_id: Option<TeamId>,
    /// When it was released. Null while it holds.
    pub released_at: Option<Timestamp>,
}

impl Hold {
    pub(crate) fn from_row(row: HoldRow) -> Result<Self> {
        let scope_type: HoldScope = row.scope_type.parse().map_err(internal)?;
        let scope_id = match scope_type {
            HoldScope::Organization => OrganizationId::from_uuid(row.scope_id).to_string(),
            HoldScope::Project => ProjectId::from_uuid(row.scope_id).to_string(),
            HoldScope::Team => TeamId::from_uuid(row.scope_id).to_string(),
            HoldScope::Issue => IssueId::from_uuid(row.scope_id).to_string(),
            HoldScope::Budget => BudgetId::from_uuid(row.scope_id).to_string(),
        };
        Ok(Self {
            id: HoldId::from_uuid(row.id),
            scope_type,
            scope_id,
            reason: row.reason.parse().map_err(internal)?,
            note: row.note,
            set_by_member_id: row.set_by_member_id.map(MemberId::from_uuid),
            set_by_team_id: row.set_by_team_id.map(TeamId::from_uuid),
            created_at: row.created_at.into(),
            released_by_member_id: row.released_by_member_id.map(MemberId::from_uuid),
            released_by_team_id: row.released_by_team_id.map(TeamId::from_uuid),
            released_at: row.released_at.map(Into::into),
        })
    }

    pub(crate) fn change(&self, kind: ChangeKind) -> Result<Change> {
        Change::new(
            "hold",
            self.id.uuid(),
            kind,
            format!("{} {} hold", self.scope_type, self.reason),
            self,
            Audience::within(self.scope_type.as_str(), &self.scope_id),
        )
    }
}

fn member(cx: &Cx) -> (MemberId, Role) {
    let (member_id, role) = (cx.principal().member_id(), cx.principal().role());
    (member_id, role)
}

/// Who places or releases a hold: the person calling, or the team whose run calls.
fn holder(cx: &Cx) -> (Option<Uuid>, Option<Uuid>) {
    match cx.principal().team() {
        Some(caller) => (None, Some(caller.team_id.uuid())),
        None => (Some(cx.principal().member_id().uuid()), None),
    }
}

/// A team pauses and resumes only issues and teams below it (US-18.5, TEAM-19); `target` is
/// the team held, or the team an issue is assigned to.
async fn below(
    cx: &mut Cx,
    caller: TeamId,
    target: Option<Uuid>,
    action: &str,
) -> Result<Decision> {
    let allowed = match target {
        Some(target) => cx
            .tenant()
            .subtree_allows(caller.uuid(), target, action)
            .await
            .map_err(internal)?,
        None => false,
    };
    Ok(if allowed {
        Decision::Allow
    } else {
        Decision::Deny(
            "a team pauses and resumes only issues and teams below it, never itself or a team \
             above it"
                .to_owned(),
        )
    })
}

/// Owners and admins hold or release the whole organization; any member holds a project, a
/// team, or an issue they can see.
fn may_hold(cx: &Cx, scope: HoldScope) -> Decision {
    let (_, role) = member(cx);
    if scope == HoldScope::Organization && !matches!(role, Role::Owner | Role::Admin) {
        return Decision::Deny("only owners and admins stop the whole organization".to_owned());
    }
    if scope == HoldScope::Budget && !matches!(role, Role::Owner | Role::Admin) {
        return Decision::Deny("only owners and admins release a budget hold".to_owned());
    }
    Decision::Allow
}

/// Whether a caller who does not see every private project and team may see a hold: one on an
/// issue, a team, or a project follows that scope's visibility.
async fn hold_visible(cx: &mut Cx, hold: &HoldRow) -> Result<bool> {
    let scope: HoldScope = hold.scope_type.parse().map_err(internal)?;
    let sight = &sight(cx);
    let tenant = cx.tenant();
    Ok(match scope {
        HoldScope::Issue => !tenant
            .issue_keys(&[hold.scope_id], sight)
            .await
            .map_err(internal)?
            .is_empty(),
        HoldScope::Team => tenant
            .get_team(hold.scope_id, sight)
            .await
            .map_err(internal)?
            .is_some(),
        HoldScope::Project => tenant
            .get_project(hold.scope_id, sight)
            .await
            .map_err(internal)?
            .is_some(),
        HoldScope::Organization | HoldScope::Budget => true,
    })
}

pub(super) async fn visible_team(cx: &mut Cx, id: TeamId) -> Result<gremlet_db::TeamRow> {
    let sight = &sight(cx);
    cx.tenant()
        .get_team(id.uuid(), sight)
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::not_found("no team has this id"))
}

async fn visible_run(cx: &mut Cx, id: RunId) -> Result<(RunRow, Run)> {
    let row = cx
        .tenant()
        .get_run(id.uuid())
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::not_found("no run has this id"))?;
    let sight = &sight(cx);
    let run = Run::load(cx.tenant(), row.clone(), sight).await?;
    Ok((row, run))
}

/// Why the team does what it does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum QueueState {
    /// The team has an active run; it takes nothing else until that run ends.
    Running,
    /// A hold on the team, its project, or the organization stops it; see holds.
    Held,
    /// The team takes the first entry next.
    Ready,
    /// Nothing waits for the team.
    Idle,
}

/// An issue in a team's queue.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct QueueEntry {
    /// The place in the queue among the entries the caller may see, from 1.
    pub position: u32,
    /// The issue.
    pub issue_id: IssueId,
    /// The issue's key.
    pub issue_key: String,
    /// The issue's priority: the first sort key.
    pub priority: IssuePriority,
    /// When its oldest pending trigger arrived: the second sort key.
    pub waiting_since: Timestamp,
    /// What it will react to, oldest first.
    pub triggers: Vec<TriggerKind>,
}

/// What a team will do next, and why (section 5.3).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct TeamQueue {
    /// The team.
    pub team_id: TeamId,
    /// What the team does next.
    pub state: QueueState,
    /// The run the team is on, when it has one.
    pub active_run: Option<Run>,
    /// The holds that stop the team: on it, its project, or the organization.
    pub holds: Vec<Hold>,
    /// The issues with pending triggers, in the order the team takes them: by priority, then by
    /// the age of the oldest pending trigger. Held issues, issues another run holds, and issues
    /// the caller may not see are left out.
    pub entries: Vec<QueueEntry>,
    /// The team's issues that wait on other issues and cannot move, oldest first, each with the
    /// cause found along its chain of waits (TEAM-21). Issues the caller may not see are left
    /// out.
    pub stuck: Vec<StuckEntry>,
}

/// One of a team's waiting issues that cannot move.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct StuckEntry {
    /// The waiting issue.
    pub issue_id: IssueId,
    /// The waiting issue's key.
    pub issue_key: String,
    /// What keeps it from moving.
    pub stuck: Stuck,
}

/// The team whose queue to read.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TeamQueueInput {
    /// The team's identifier.
    pub team_id: TeamId,
    /// How many entries to return, 1 to 200. Defaults to 50.
    #[schemars(range(min = 1, max = 200))]
    pub limit: Option<u32>,
}

pub struct TeamQueueGet;

impl Operation for TeamQueueGet {
    type Input = TeamQueueInput;
    type Output = TeamQueue;

    const DEF: OperationDef = OperationDef {
        name: "team.queue",
        summary: "Read a team's queue",
        description: "Returns what a team will do next and why: its active run, the holds that \
            stop it, and the issues waiting for it in the order it takes them, by priority and \
            then by how long their oldest trigger has waited. A team runs one issue at a time; a \
            waiting issue does not hold the team, and rejoins the queue when what it waits for \
            happens.",
        http: HttpBinding::get("/v1/teams/{team_id}/queue"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let limit = input.limit.unwrap_or(50);
        if !(1..=200).contains(&limit) {
            return Err(Error::invalid_input("limit must be 1 to 200"));
        }
        let team = visible_team(cx, input.team_id).await?;
        let sight = &sight(cx);
        let tenant = cx.tenant();
        let holds = tenant
            .team_holds(team.id, team.project_id)
            .await
            .map_err(internal)?
            .into_iter()
            .map(Hold::from_row)
            .collect::<Result<Vec<_>>>()?;
        let active_run = match tenant.active_run_of_team(team.id).await.map_err(internal)? {
            Some(row) => Run::load_all(tenant, vec![row], sight).await?.pop(),
            None => None,
        };
        let rows = tenant
            .team_queue(team.id, i64::from(limit))
            .await
            .map_err(internal)?;
        let ids: Vec<Uuid> = rows.iter().map(|row| row.issue_id).collect();
        let keys: BTreeMap<Uuid, String> = tenant
            .issue_keys(&ids, sight)
            .await
            .map_err(internal)?
            .into_iter()
            .collect();
        let mut entries = Vec::with_capacity(rows.len());
        for row in rows {
            let Some(issue_key) = keys.get(&row.issue_id).cloned() else {
                continue;
            };
            entries.push(QueueEntry {
                position: u32::try_from(entries.len() + 1).map_err(internal)?,
                issue_id: IssueId::from_uuid(row.issue_id),
                issue_key,
                priority: row.priority.parse().map_err(internal)?,
                waiting_since: row.oldest_trigger_at.into(),
                triggers: row
                    .trigger_kinds
                    .iter()
                    .map(|kind| kind.parse())
                    .collect::<std::result::Result<_, _>>()
                    .map_err(internal)?,
            });
        }
        let waiting = tenant.team_stuck_issues(team.id).await.map_err(internal)?;
        let waiting_keys: BTreeMap<Uuid, String> = tenant
            .issue_keys(&waiting, sight)
            .await
            .map_err(internal)?
            .into_iter()
            .collect();
        let mut stuck = Vec::new();
        for (issue, source, cause) in tenant.issues_stuck(&waiting).await.map_err(internal)? {
            let Some(issue_key) = waiting_keys.get(&issue).cloned() else {
                continue;
            };
            let cause = serde_json::from_value(cause).map_err(internal)?;
            stuck.push(StuckEntry {
                issue_id: IssueId::from_uuid(issue),
                issue_key,
                stuck: Stuck::new(tenant, sight, source, cause).await?,
            });
        }
        stuck.sort_by_key(|entry| waiting.iter().position(|id| *id == entry.issue_id.uuid()));
        let state = if active_run.is_some() {
            QueueState::Running
        } else if !holds.is_empty() {
            QueueState::Held
        } else if entries.is_empty() {
            QueueState::Idle
        } else {
            QueueState::Ready
        };
        Ok(TeamQueue {
            team_id: input.team_id,
            state,
            active_run,
            holds,
            entries,
            stuck,
        })
    }
}

/// The run to read.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunGetInput {
    /// The run's identifier.
    pub run_id: RunId,
}

pub struct RunGet;

impl Operation for RunGet {
    type Input = RunGetInput;
    type Output = Run;

    const DEF: OperationDef = OperationDef {
        name: "run.get",
        summary: "Get a run",
        description: "Returns one run: its issue and team, where it is (queued, starting, running, \
            ending, ended), why a queued run has not started, and, once it ended, its outcome \
            (finished, waiting, needs_you, failed, stopped) with the note and the detail.",
        http: HttpBinding::get("/v1/runs/{run_id}"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"run_id": "run_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        Ok(visible_run(cx, input.run_id).await?.1)
    }
}

/// Which runs to list.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunListInput {
    /// Only the runs on this issue: an id or a key.
    pub issue: Option<String>,
    /// Only the runs of this team.
    pub team_id: Option<TeamId>,
    /// How many runs to return, 1 to 100. Defaults to 50.
    #[schemars(range(min = 1, max = 100))]
    pub limit: Option<u32>,
    /// The `next_cursor` of the previous page.
    pub cursor: Option<String>,
}

/// One page of runs, newest first.
#[derive(Debug, Serialize, JsonSchema)]
pub struct RunListing {
    /// The runs on this page.
    pub items: Vec<Run>,
    /// Pass as `cursor` to get the next page. Null on the last page.
    pub next_cursor: Option<String>,
}

pub struct RunList;

impl Operation for RunList {
    type Input = RunListInput;
    type Output = RunListing;

    const DEF: OperationDef = OperationDef {
        name: "run.list",
        summary: "List runs",
        description: "Lists runs newest first, on one issue, of one team, or both, each with its \
            state and, once ended, its outcome and note. Pages with next_cursor.",
        http: HttpBinding::get("/v1/runs"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"issue": "iss_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let limit = limit(input.limit)?.min(100);
        let issue = match input.issue.as_deref() {
            Some(reference) => Some(find_row(cx, reference).await?.id),
            None => None,
        };
        let team = match input.team_id {
            Some(team) => Some(visible_team(cx, team).await?.id),
            None => None,
        };
        let before = input
            .cursor
            .as_deref()
            .map(decode_cursor::<RunId>)
            .transpose()?;
        let sight = &sight(cx);
        let mut rows = cx
            .tenant()
            .list_runs(issue, team, before.map(RunId::uuid), i64::from(limit) + 1)
            .await
            .map_err(internal)?;
        let more = rows.len() > limit as usize;
        rows.truncate(limit as usize);
        let next_cursor = rows
            .last()
            .filter(|_| more)
            .map(|row| encode_cursor(RunId::from_uuid(row.id)));
        Ok(RunListing {
            items: Run::load_all(cx.tenant(), rows, sight).await?,
            next_cursor,
        })
    }
}

/// The run to stop.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunStopInput {
    /// The run's identifier.
    pub run_id: RunId,
    /// Why, up to 500 characters: kept on the hold.
    pub note: Option<String>,
}

/// A run asked to stop, and the hold that keeps its issue from starting again.
#[derive(Debug, Serialize, JsonSchema)]
pub struct RunStopped {
    /// The run: ended at once if no worker had it, else ending until the worker confirms.
    pub run: Run,
    /// The hold on the issue, released with hold.release.
    pub hold: Hold,
}

pub struct RunStop;

impl Operation for RunStop {
    type Input = RunStopInput;
    type Output = RunStopped;

    const DEF: OperationDef = OperationDef {
        name: "run.stop",
        summary: "Stop a run",
        description: "Stops a run and holds its issue: the worker is told to cancel, the run ends \
            as stopped, and the issue starts no run until a person releases the hold with \
            hold.release. A run no worker has yet ends at once. The team is free to take its next \
            issue as soon as the run has ended.",
        http: HttpBinding::post("/v1/runs/{run_id}/stop"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: PEOPLE,
        example: r#"{"run_id": "run_019ad6a0c3e47b2a9f1d5e8c4b7a6d31", "note": "Wrong approach; I will explain on the issue."}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let note = optional("note", input.note.as_deref(), NOTE_MAX_CHARS)?;
        let (row, _) = visible_run(cx, input.run_id).await?;
        if row.state == RunState::Ended.as_str() {
            return Err(Error::conflict("the run has ended already"));
        }
        let by = holder(cx);
        let hold = place(
            cx,
            HoldScope::Issue,
            row.issue_id,
            HoldReason::Stopped,
            StopReason::Stopped,
            note,
            by,
        )
        .await?;
        let stopped = cx
            .tenant()
            .get_run(row.id)
            .await
            .map_err(internal)?
            .unwrap_or(row);
        let sight = &sight(cx);
        let run = Run::load(cx.tenant(), stopped, sight).await?;
        Ok(RunStopped { run, hold })
    }
}

pub struct RunForceEnd;

impl Operation for RunForceEnd {
    type Input = RunStopInput;
    type Output = RunStopped;

    const DEF: OperationDef = OperationDef {
        name: "run.force_end",
        summary: "End a run now, without its worker",
        description: "Ends a run at once, whether or not its worker can be reached: the current \
            attempt is marked lost and fenced, so nothing its worker sends later is accepted; the \
            run ends as stopped with outcome_detail forced; the team and the issue are free; the \
            issue's checkout on the worker is released; and the issue is held as run.stop holds \
            it. When the worker comes back, what it still held of the attempt is stored as a \
            separate leftover checkpoint. A queued run, which no worker holds, ends as run.stop \
            ends it. Nothing on the platform is deleted. Whoever may stop the run may end it \
            this way.",
        http: HttpBinding::post("/v1/runs/{run_id}/force_end"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: PEOPLE,
        example: r#"{"run_id": "run_019ad6a0c3e47b2a9f1d5e8c4b7a6d35", "note": "The worker is gone; ending it."}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let note = optional("note", input.note.as_deref(), NOTE_MAX_CHARS)?;
        let (row, _) = visible_run(cx, input.run_id).await?;
        if row.state == RunState::Ended.as_str() {
            return Err(Error::conflict("the run has ended already"));
        }
        let by = holder(cx);
        let hold = place(
            cx,
            HoldScope::Issue,
            row.issue_id,
            HoldReason::Stopped,
            StopReason::Stopped,
            note,
            by,
        )
        .await?;
        let mut changes = Vec::new();
        let tenant = cx.tenant();
        let locked = tenant
            .lock_run(row.id)
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::not_found("no run has this id"))?;
        if locked.state != RunState::Ended.as_str() {
            let lost = tenant
                .force_attempt_lost(locked.id)
                .await
                .map_err(internal)?;
            let current = tenant
                .get_run(locked.id)
                .await
                .map_err(internal)?
                .ok_or_else(|| Error::internal("the run is gone"))?;
            end_run(tenant, &mut changes, &current, None, None).await?;
            tenant
                .set_outcome_detail(locked.id, FORCED)
                .await
                .map_err(internal)?;
            tenant
                .release_checkout_lease(locked.issue_id)
                .await
                .map_err(internal)?;
            notice(
                tenant,
                &current,
                "warning",
                "run_forced",
                &match lost {
                    Some(attempt) if attempt > 0 => format!(
                        "The run was ended without its worker. Attempt {attempt} is fenced; \
                         what its worker still holds is kept as a separate checkpoint when it \
                         returns."
                    ),
                    _ => "The run was ended before any worker took it.".to_owned(),
                },
            )
            .await?;
        }
        let ended = tenant
            .get_run(row.id)
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::internal("the run is gone"))?;
        changes.push(run_change(tenant, &ended, ChangeKind::Updated).await?);
        for change in changes {
            cx.changed(change);
        }
        let sight = &sight(cx);
        let run = Run::load(cx.tenant(), ended, sight).await?;
        Ok(RunStopped { run, hold })
    }
}

/// A run the platform marked as needing recovery, with the issue it holds.
#[derive(Debug, Serialize, JsonSchema)]
pub struct RecoveryWaiting {
    /// The run.
    pub run_id: RunId,
    /// The issue it holds.
    pub issue_id: IssueId,
    /// The issue's key, such as WEB-12.
    pub key: String,
    /// The issue's title.
    pub title: String,
    /// Where the run is: starting, running, or ending.
    pub state: String,
    /// What the platform said when it marked the run, in its own words.
    pub said: Option<String>,
}

/// The runs that need recovery, oldest mark first.
#[derive(Debug, Serialize, JsonSchema)]
pub struct RecoveryWaitingList {
    /// One entry per run that needs recovery, oldest mark first.
    pub items: Vec<RecoveryWaiting>,
}

/// The read takes no input: every run in sight that needs recovery is listed.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecoveryListInput {}

pub struct RecoveryList;

impl Operation for RecoveryList {
    type Input = RecoveryListInput;
    type Output = RecoveryWaitingList;

    const DEF: OperationDef = OperationDef {
        name: "recovery.list",
        summary: "The runs that need recovery",
        description: "Lists the runs the platform gave up waiting for, oldest mark first, each \
            with the issue it holds, the state it is stuck in, and the sentence the platform \
            wrote about it: a worker away past its pool's grace period, or a run stuck starting \
            or ending. Running one ends with run.force_end. Only the issues the caller may see \
            are listed.",
        http: HttpBinding::get("/v1/recoveries"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: PEOPLE,
        example: r#"{}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, _: Self::Input) -> Result<Self::Output> {
        let sight = &sight(cx);
        let rows = cx
            .tenant()
            .runs_needing_recovery(sight)
            .await
            .map_err(internal)?;
        Ok(RecoveryWaitingList {
            items: rows
                .into_iter()
                .map(|row| RecoveryWaiting {
                    run_id: RunId::from_uuid(row.run_id),
                    issue_id: IssueId::from_uuid(row.issue_id),
                    key: row.key,
                    title: row.title,
                    state: row.state,
                    said: row.said,
                })
                .collect(),
        })
    }
}

/// The outcome detail of a run a person ended without its worker.
const FORCED: &str = "forced";

/// Places a hold and stops the active runs it covers.
async fn place(
    cx: &mut Cx,
    scope: HoldScope,
    scope_id: Uuid,
    reason: HoldReason,
    stop_reason: StopReason,
    note: &str,
    (set_by_member_id, set_by_team_id): (Option<Uuid>, Option<Uuid>),
) -> Result<Hold> {
    let row = cx
        .tenant()
        .insert_hold(&NewHold {
            id: HoldId::new().uuid(),
            scope_type: scope.as_str(),
            scope_id,
            reason: reason.as_str(),
            note: Some(note).filter(|note| !note.is_empty()),
            set_by_member_id,
            set_by_team_id,
        })
        .await
        .map_err(internal)?;
    let hold = Hold::from_row(row)?;
    cx.changed(hold.change(ChangeKind::Created)?);
    let runs = cx
        .tenant()
        .active_runs_in_scope(scope.as_str(), scope_id)
        .await
        .map_err(internal)?;
    let mut changes = Vec::new();
    for run in runs {
        stop_run(
            cx.tenant(),
            &mut changes,
            run,
            stop_reason,
            Some(hold.id.uuid()),
        )
        .await?;
    }
    for change in changes {
        cx.changed(change);
    }
    Ok(hold)
}

/// What to hold. Name exactly one scope.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HoldPlaceInput {
    /// Pause one issue: an id or a key.
    pub issue: Option<String>,
    /// Pause one team.
    pub team_id: Option<TeamId>,
    /// Pause every team of a project.
    pub project_id: Option<ProjectId>,
    /// Stop the whole organization: every team. Owners and admins only.
    pub organization: Option<bool>,
    /// Why, up to 500 characters.
    pub note: Option<String>,
}

impl HoldPlaceInput {
    fn scope(&self) -> Result<HoldScope> {
        let named = [
            self.issue.is_some(),
            self.team_id.is_some(),
            self.project_id.is_some(),
            self.organization == Some(true),
        ];
        if named.iter().filter(|named| **named).count() != 1 {
            return Err(Error::invalid_input(
                "name exactly one of issue, team_id, project_id, or organization",
            ));
        }
        Ok(if self.issue.is_some() {
            HoldScope::Issue
        } else if self.team_id.is_some() {
            HoldScope::Team
        } else if self.project_id.is_some() {
            HoldScope::Project
        } else {
            HoldScope::Organization
        })
    }
}

pub struct HoldPlace;

impl Operation for HoldPlace {
    type Input = HoldPlaceInput;
    type Output = Hold;

    const DEF: OperationDef = OperationDef {
        name: "hold.place",
        summary: "Pause an issue, a team, a project, or the organization",
        description: "Places a hold: the held issue, team, project, or the whole organization \
            starts no runs until it is released with hold.release. Runs it covers that are \
            active are stopped, and their issues resume when the hold is released. Holding the \
            organization is the global stop; only owners and admins place it. A managing team \
            pauses an issue or a team below it, never itself or a team above it.",
        http: HttpBinding::post("/v1/holds").created(),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d32", "note": "Pausing while we review the roster."}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        let Ok(scope) = input.scope() else {
            return Ok(Decision::Allow);
        };
        let Some(caller) = cx.principal().team().map(|caller| caller.team_id) else {
            return Ok(may_hold(cx, scope));
        };
        let target = match scope {
            HoldScope::Team => input.team_id.map(TeamId::uuid),
            HoldScope::Issue => {
                match find_row(cx, input.issue.as_deref().unwrap_or_default()).await {
                    Ok(issue) => issue.assignee_team_id,
                    Err(_) => return Ok(Decision::Allow),
                }
            }
            _ => None,
        };
        below(cx, caller, target, "run.pause").await
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let scope = input.scope()?;
        let note = optional("note", input.note.as_deref(), NOTE_MAX_CHARS)?;
        let scope_id = match scope {
            HoldScope::Issue => {
                find_row(cx, input.issue.as_deref().unwrap_or_default())
                    .await?
                    .id
            }
            HoldScope::Team => {
                visible_team(cx, input.team_id.ok_or_else(|| Error::internal("no team"))?)
                    .await?
                    .id
            }
            HoldScope::Project => {
                let project = input
                    .project_id
                    .ok_or_else(|| Error::internal("no project"))?;
                let sight = &sight(cx);
                cx.tenant()
                    .get_project(project.uuid(), sight)
                    .await
                    .map_err(internal)?
                    .ok_or_else(|| Error::not_found("no project has this id"))?
                    .id
            }
            HoldScope::Organization | HoldScope::Budget => cx.principal().org_id().uuid(),
        };
        let by = holder(cx);
        place(
            cx,
            scope,
            scope_id,
            HoldReason::Paused,
            StopReason::Held,
            note,
            by,
        )
        .await
    }
}

/// The hold to release.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HoldReleaseInput {
    /// The hold's identifier.
    pub hold_id: HoldId,
    /// Only for a no_progress hold: how many runs in a row without progress the issue may make
    /// before it is held again, 1 to 1000. Defaults to the guard's setting.
    #[schemars(range(min = 1, max = 1000))]
    pub no_progress_runs: Option<u32>,
}

pub struct HoldRelease;

impl Operation for HoldRelease {
    type Input = HoldReleaseInput;
    type Output = Hold;

    const DEF: OperationDef = OperationDef {
        name: "hold.release",
        summary: "Release a hold",
        description: "Releases a hold, whatever placed it: a person's stop or pause, a managing \
            team's pause, a budget, or the no-progress guard. A team releases only a pause it placed \
            itself, on an issue or a team still below it. Issues whose runs the hold stopped, and a held issue itself, get \
            a resume trigger and rejoin their team's queue. Releasing the organization's hold takes \
            an owner or an admin. Releasing a no-progress hold starts the count again; \
            no_progress_runs gives the issue a higher count than the guard's before it is held \
            again.",
        http: HttpBinding::post("/v1/holds/{hold_id}/release"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"hold_id": "hold_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        let Some(hold) = cx
            .tenant()
            .get_hold(input.hold_id.uuid())
            .await
            .map_err(internal)?
        else {
            return Ok(Decision::Allow);
        };
        let Ok(scope) = hold.scope_type.parse::<HoldScope>() else {
            return Ok(Decision::Allow);
        };
        let Some(caller) = cx.principal().team().map(|caller| caller.team_id) else {
            return Ok(may_hold(cx, scope));
        };
        if hold.set_by_team_id != Some(caller.uuid()) {
            return Ok(Decision::Deny(
                "a team releases only a pause it placed itself: a person releases the rest"
                    .to_owned(),
            ));
        }
        let target = match scope {
            HoldScope::Team => Some(hold.scope_id),
            HoldScope::Issue => find_row(cx, &IssueId::from_uuid(hold.scope_id).to_string())
                .await
                .ok()
                .and_then(|issue| issue.assignee_team_id),
            _ => None,
        };
        below(cx, caller, target, "run.resume").await
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let existing = cx
            .tenant()
            .get_hold(input.hold_id.uuid())
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::not_found("no hold has this id"))?;
        if existing.reason == HoldReason::Moving.as_str() && existing.released_at.is_none() {
            return Err(Error::conflict(
                "a move to another worker holds this and releases it when its cut-over ends, \
                 at the latest ten minutes after it began, when the move goes on with the last \
                 checkpoint of any issue whose worker has not answered; run.force_end ends a \
                 stopped run sooner, and a move that has not cut over yet is cancelled with \
                 relocation.cancel",
            ));
        }
        if let Some(runs) = input.no_progress_runs {
            if existing.reason != HoldReason::NoProgress.as_str() {
                return Err(Error::invalid_input(
                    "no_progress_runs is only for a hold the no-progress guard placed",
                ));
            }
            let runs = i32::try_from(runs)
                .ok()
                .filter(|runs| (1..=1000).contains(runs))
                .ok_or_else(|| Error::invalid_input("no_progress_runs must be from 1 to 1000"))?;
            cx.tenant()
                .set_hold_no_progress_runs(existing.id, runs)
                .await
                .map_err(internal)?;
        }
        let (member_id, team_id) = holder(cx);
        let row = cx
            .tenant()
            .release_hold(existing.id, member_id, team_id)
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::conflict("the hold was released already"))?;
        let mut changes = Vec::new();
        let hold = hold_released(cx.tenant(), &mut changes, row, member_id, team_id).await?;
        for change in changes {
            cx.changed(change);
        }
        Ok(hold)
    }
}

/// Which holds to list.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HoldListInput {
    /// Only the holds on this issue: an id or a key.
    pub issue: Option<String>,
    /// Only the holds on this team.
    pub team_id: Option<TeamId>,
    /// Only the holds on this project.
    pub project_id: Option<ProjectId>,
    /// Also list released holds. Defaults to false.
    pub include_released: Option<bool>,
    /// How many holds to return, 1 to 100. Defaults to 50.
    #[schemars(range(min = 1, max = 100))]
    pub limit: Option<u32>,
}

/// Holds, active ones first.
#[derive(Debug, Serialize, JsonSchema)]
pub struct HoldListing {
    /// The holds.
    pub items: Vec<Hold>,
}

pub struct HoldList;

impl Operation for HoldList {
    type Input = HoldListInput;
    type Output = HoldListing;

    const DEF: OperationDef = OperationDef {
        name: "hold.list",
        summary: "List holds",
        description: "Lists the holds that stop work, active ones first, on the whole organization \
            or on one issue, team, or project. include_released adds the released ones.",
        http: HttpBinding::get("/v1/holds"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: "{}",
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let limit = limit(input.limit)?.min(100);
        let named = [
            input.issue.is_some(),
            input.team_id.is_some(),
            input.project_id.is_some(),
        ];
        if named.iter().filter(|named| **named).count() > 1 {
            return Err(Error::invalid_input(
                "name at most one of issue, team_id, or project_id",
            ));
        }
        let sight = &sight(cx);
        let scope = if let Some(reference) = input.issue.as_deref() {
            Some((HoldScope::Issue, find_row(cx, reference).await?.id))
        } else if let Some(team) = input.team_id {
            Some((HoldScope::Team, visible_team(cx, team).await?.id))
        } else if let Some(project) = input.project_id {
            cx.tenant()
                .get_project(project.uuid(), sight)
                .await
                .map_err(internal)?
                .ok_or_else(|| Error::not_found("no project has this id"))?;
            Some((HoldScope::Project, project.uuid()))
        } else {
            None
        };
        let rows = cx
            .tenant()
            .list_holds(
                scope.map(|(scope, id)| (scope.as_str(), id)),
                input.include_released.unwrap_or(false),
                i64::from(limit),
            )
            .await
            .map_err(internal)?;
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            if sight.all || hold_visible(cx, &row).await? {
                items.push(Hold::from_row(row)?);
            }
        }
        Ok(HoldListing { items })
    }
}

/// The issue whose waits to list.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WaitListInput {
    /// The issue: an id or a key.
    pub issue: String,
    /// Also list resolved waits. Defaults to false.
    pub include_resolved: Option<bool>,
}

/// Waits, open ones first.
#[derive(Debug, Serialize, JsonSchema)]
pub struct WaitListing {
    /// The waits.
    pub items: Vec<Wait>,
}

pub struct WaitList;

impl Operation for WaitList {
    type Input = WaitListInput;
    type Output = WaitListing;

    const DEF: OperationDef = OperationDef {
        name: "wait.list",
        summary: "List what an issue waits for",
        description: "Lists an issue's waits: timers, other issues, answers, approvals, reviews, \
            and background commands. When one resolves, or reaches its maximum age, the issue \
            gets a trigger and rejoins its team's queue. team.waits lists a whole team's.",
        http: HttpBinding::get("/v1/issues/{issue}/waits"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"issue": "iss_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "include_resolved": true}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let issue = find_row(cx, &input.issue).await?;
        let rows = cx
            .tenant()
            .list_waits(issue.id, input.include_resolved.unwrap_or(false))
            .await
            .map_err(internal)?;
        visible_waits(cx, rows).await
    }
}

/// The team whose waits to list.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TeamWaitsInput {
    /// The team's identifier.
    pub team_id: TeamId,
    /// Also list resolved waits. Defaults to false.
    pub include_resolved: Option<bool>,
}

pub struct TeamWaitsList;

impl Operation for TeamWaitsList {
    type Input = TeamWaitsInput;
    type Output = WaitListing;

    const DEF: OperationDef = OperationDef {
        name: "team.waits",
        summary: "List what a team's issues wait for",
        description: "Lists the waits of every issue assigned to a team that the caller may see, \
            open ones first, each with its issue's key: what the team's waiting issues wait for, \
            in one call.",
        http: HttpBinding::get("/v1/teams/{team_id}/waits"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let team = visible_team(cx, input.team_id).await?;
        let rows = cx
            .tenant()
            .list_team_waits(team.id, input.include_resolved.unwrap_or(false))
            .await
            .map_err(internal)?;
        visible_waits(cx, rows).await
    }
}

/// Waits as the caller may see them (section 5.3): a wait on a hidden issue is left out, and a
/// hidden issue waited on is blanked.
async fn visible_waits(cx: &mut Cx, rows: Vec<WaitRow>) -> Result<WaitListing> {
    let sight = &sight(cx);
    let ids: Vec<Uuid> = rows
        .iter()
        .flat_map(|row| [Some(row.issue_id), row.waited_issue_id])
        .flatten()
        .collect();
    let keys: BTreeMap<Uuid, String> = cx
        .tenant()
        .issue_keys(&ids, sight)
        .await
        .map_err(internal)?
        .into_iter()
        .collect();
    let mut items = Vec::with_capacity(rows.len());
    for row in rows {
        let Some(issue_key) = keys.get(&row.issue_id).cloned() else {
            continue;
        };
        let mut wait = Wait::from_row(row)?;
        wait.issue_key = issue_key;
        wait.waited_issue_id = wait
            .waited_issue_id
            .filter(|waited| keys.contains_key(&waited.uuid()));
        items.push(wait);
    }
    Ok(WaitListing { items })
}
