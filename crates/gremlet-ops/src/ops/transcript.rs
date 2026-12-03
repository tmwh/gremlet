//! An issue's whole session (architecture section 11.6): the transcript of every run and every
//! agent in order, and the tree of team sessions, agents, and runs it came from. Both read
//! only an issue the caller may see.

use std::collections::BTreeSet;

use gremlet_core::id::{
    AccountId, AgentId, CheckpointId, IssueId, OrganizationKeyId, RunId, SessionAgentId, TeamId,
    TeamSessionId, WorkerId,
};
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::{
    AttemptRow, LeftoverRow, RunRow, SessionAgentRow, TeamSessionRow, Tenant, TranscriptFilter,
    TranscriptRow,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use super::issue::{find_row, issue_view};
use super::structure::sight;
use super::worker_login::{readable_logins, sees_credentials};
use crate::operation::{
    Audience, Capability, Change, ChangeKind, Cx, Decision, Effect, Exposure, HttpBinding,
    Operation, OperationDef,
};
use crate::platform::internal;
use crate::runs::{Command, RestoreWorkspaceCommand};

/// Reached by people, not by a team's own tools.
const PEOPLE: Exposure = Exposure {
    api: true,
    mcp_remote: true,
    mcp_injected: false,
    cli: true,
};

/// The most events one page returns.
const TRANSCRIPT_MAX_LIMIT: u32 = 1000;
const TRANSCRIPT_DEFAULT_LIMIT: u32 = 200;
/// The most runs the session of one issue lists.
const RUNS_MAX: i64 = 1000;

/// Which events of an issue's transcript to read.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TranscriptListInput {
    /// The issue's identifier (iss_…) or a key it has had.
    pub issue: String,
    /// Return events after this sequence number. Defaults to 0, the start.
    #[schemars(range(min = 0))]
    pub after: Option<i64>,
    /// How many events to return, 1 to 1000. Defaults to 200.
    #[schemars(range(min = 1, max = 1000))]
    pub limit: Option<u32>,
    /// Only the events of this agent of the session: the lead or one subagent instance.
    pub agent: Option<SessionAgentId>,
    /// Only the events of this run.
    pub run: Option<RunId>,
}

/// One durable event of an issue's transcript.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct TranscriptEvent {
    /// Gapless per issue across all runs: the cursor, and a stable link to this moment.
    pub seq: i64,
    /// The run it belongs to.
    pub run_id: RunId,
    /// The attempt that reported it. Null for an event the platform wrote.
    pub attempt: Option<i32>,
    /// The attempt's own sequence number. Null for an event the platform wrote.
    pub attempt_seq: Option<i64>,
    /// The agent of the session it belongs to. Null for an event of the run as a whole.
    pub agent: Option<SessionAgentId>,
    /// `run.started`, `input`, `message`, `reasoning`, `tool.call`, `tool.result`,
    /// `steer.accepted`, `permission.requested`, `notice`, `run.ended`, and the others of
    /// section 11.1.
    pub kind: String,
    /// Groups the events of one item, and pairs a tool call with its result.
    pub item_id: String,
    /// Kind-specific.
    pub payload: Value,
    /// When it happened: the harness's time if it gave one, else the worker's.
    pub occurred_at: Timestamp,
    /// Recovered from the harness's session files after the run rather than from its stream.
    pub backfilled: bool,
}

impl TranscriptEvent {
    pub(crate) fn from_row(row: TranscriptRow) -> Self {
        Self {
            seq: row.seq,
            run_id: RunId::from_uuid(row.run_id),
            attempt: row.attempt,
            attempt_seq: row.attempt_seq,
            agent: row.session_agent_id.map(SessionAgentId::from_uuid),
            kind: row.kind,
            item_id: row.item_id,
            payload: row.payload,
            occurred_at: row.occurred_at.into(),
            backfilled: row.backfilled,
        }
    }
}

/// One page of an issue's transcript, in order.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct TranscriptPage {
    /// The events of this page, by sequence number.
    pub items: Vec<TranscriptEvent>,
    /// Pass as `after` to read on. Null when this page reached the newest event.
    pub next_after: Option<i64>,
}

pub struct TranscriptList;

impl Operation for TranscriptList {
    type Input = TranscriptListInput;
    type Output = TranscriptPage;

    const DEF: OperationDef = OperationDef {
        name: "issue.transcript",
        summary: "Read an issue's transcript",
        description: "Returns the durable events of an issue in order, across every run and \
            every agent: what each agent was told, said, reasoned, and did, and what the platform \
            noted. Filter by agent or run; page with next_after. The sequence number of an event \
            is a stable link to that moment.",
        http: HttpBinding::get("/v1/issues/{issue}/transcript"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"issue": "iss_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "after": 0, "limit": 100}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let limit = input.limit.unwrap_or(TRANSCRIPT_DEFAULT_LIMIT);
        if !(1..=TRANSCRIPT_MAX_LIMIT).contains(&limit) {
            return Err(Error::invalid_input(format!(
                "limit must be 1 to {TRANSCRIPT_MAX_LIMIT}"
            )));
        }
        let after = input.after.unwrap_or(0);
        if after < 0 {
            return Err(Error::invalid_input("after must not be negative"));
        }
        let issue = find_row(cx, &input.issue).await?;
        let mut rows = cx
            .tenant()
            .transcript(
                issue.id,
                &TranscriptFilter {
                    after,
                    limit: i64::from(limit) + 1,
                    session_agent_id: input.agent.map(SessionAgentId::uuid),
                    run_id: input.run.map(RunId::uuid),
                },
            )
            .await
            .map_err(internal)?;
        let more = rows.len() > limit as usize;
        rows.truncate(limit as usize);
        let next_after = rows.last().filter(|_| more).map(|row| row.seq);
        Ok(TranscriptPage {
            items: rows.into_iter().map(TranscriptEvent::from_row).collect(),
            next_after,
        })
    }
}

/// The issue whose session to read.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IssueSessionInput {
    /// The issue's identifier (iss_…) or a key it has had.
    pub issue: String,
}

/// An agent of a team session: the lead, or one instance of a subagent.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SessionAgent {
    /// The agent's identifier in the session.
    pub id: SessionAgentId,
    /// The roster agent it is. Null for an agent the harness started that is not on the roster.
    pub agent_id: Option<AgentId>,
    /// "lead" or "subagent".
    pub kind: String,
    /// The harness's own reference to it.
    pub native_ref: String,
    /// The agent that started it. Null for the lead.
    pub parent_id: Option<SessionAgentId>,
    /// A name to show for it.
    pub label: String,
    /// The run in which it first appeared.
    pub first_run_id: RunId,
}

/// One team's session on the issue. An issue worked by several teams has one each.
#[derive(Debug, Serialize, JsonSchema)]
pub struct TeamSession {
    /// The session's identifier.
    pub id: TeamSessionId,
    /// The team whose session it is.
    pub team_id: TeamId,
    /// The harness the session belongs to.
    pub harness: String,
    /// active, moving, or archived.
    pub state: String,
    /// When the team first worked the issue.
    pub created_at: Timestamp,
    /// The lead first, then each subagent instance in the order it appeared.
    pub agents: Vec<SessionAgent>,
}

/// One attempt of a run on a worker.
#[derive(Debug, Serialize, JsonSchema)]
pub struct RunAttempt {
    /// The attempt's number within its run, from 1.
    pub attempt: i32,
    /// The worker it was assigned to.
    pub worker_id: WorkerId,
    /// The worker's login it used (D67), for a caller who may list that login with
    /// worker_login.list; null otherwise and in the change feed. An attempt that ended at the
    /// login's limit has end_reason limit.
    pub account_id: Option<AccountId>,
    /// The organization's key it used, when its worker had no login for the harness (D67), for
    /// an owner or admin; null otherwise and in the change feed.
    pub organization_key_id: Option<OrganizationKeyId>,
    /// The team session it continued.
    pub session_id: TeamSessionId,
    /// "online", or "offline" while its worker is not connected.
    pub worker_link: String,
    /// Since when its worker has not been connected.
    pub worker_offline_since: Option<Timestamp>,
    /// assigned, preparing, restoring_session, launching, running, ending, ended, rejected,
    /// fenced, or lost.
    pub phase: String,
    /// The highest sequence number of the attempt stored without a gap.
    pub acked_seq: i64,
    /// How the harness turn ended, as the worker reported it.
    pub end_reason: Option<String>,
    /// Why the worker refused the assignment.
    pub reject_reason: Option<String>,
    /// When it was assigned.
    pub created_at: Timestamp,
    /// When it finished.
    pub ended_at: Option<Timestamp>,
}

/// One execution of a team on the issue.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SessionRun {
    /// The run's identifier.
    pub id: RunId,
    /// The issue it worked.
    pub issue_id: IssueId,
    /// The team that ran.
    pub team_id: TeamId,
    /// queued, starting, running, ending, or ended.
    pub state: String,
    /// Why a queued run cannot be placed now.
    pub blocked_reason: Option<String>,
    /// Why the run was asked to stop, if it was.
    pub stop_reason: Option<String>,
    /// finished, waiting, needs_you, failed, or stopped, once it ended.
    pub outcome: Option<String>,
    /// What the outcome waits on or why it failed.
    pub outcome_detail: Option<String>,
    /// The run's one-line note.
    pub note: Option<String>,
    /// How many times the harness compacted the conversation during the run (D69).
    pub compactions: i32,
    /// When it was created.
    pub started_at: Timestamp,
    /// When it ended.
    pub ended_at: Option<Timestamp>,
    /// Its attempts, oldest first: a run gets another when its worker was lost or refused it.
    pub attempts: Vec<RunAttempt>,
}

/// What a worker still held when it came back after its attempt was fenced, or after the issue
/// moved away from it (US-25.4), kept as a checkpoint beside the workspace's own. No run starts
/// from it until a person takes it.
#[derive(Debug, Serialize, JsonSchema)]
pub struct LeftoverCheckpoint {
    /// The checkpoint's identifier.
    pub id: CheckpointId,
    /// The worker that stored it.
    pub worker_id: Option<WorkerId>,
    /// The run whose fenced attempt it holds; null for a copy left behind by a move.
    pub run_id: Option<RunId>,
    /// The fenced attempt's number.
    pub attempt: Option<i32>,
    /// Its size in bytes.
    pub size: i64,
    /// When the worker stored it.
    pub created_at: Timestamp,
    /// A later checkpoint of the workspace holds newer work, which taking this one sets aside.
    pub superseded: bool,
}

impl From<LeftoverRow> for LeftoverCheckpoint {
    fn from(row: LeftoverRow) -> Self {
        Self {
            id: CheckpointId::from_uuid(row.id),
            worker_id: row.worker_id.map(WorkerId::from_uuid),
            run_id: row.run_id.map(RunId::from_uuid),
            attempt: row.attempt,
            size: row.size,
            created_at: row.created_at.into(),
            superseded: row.superseded,
        }
    }
}

/// The sessions and runs of an issue.
#[derive(Debug, Serialize, JsonSchema)]
pub struct IssueSession {
    /// One per team that worked the issue, oldest first.
    pub sessions: Vec<TeamSession>,
    /// Oldest first.
    pub runs: Vec<SessionRun>,
    /// Leftover checkpoints a person has not taken or discarded yet, oldest first.
    pub leftovers: Vec<LeftoverCheckpoint>,
}

pub struct IssueSessionGet;

impl Operation for IssueSessionGet {
    type Input = IssueSessionInput;
    type Output = IssueSession;

    const DEF: OperationDef = OperationDef {
        name: "issue.session",
        summary: "Read an issue's session tree and runs",
        description: "Returns the team sessions of an issue with their agents (the lead and \
            each subagent instance, and who started whom) and every run with its attempts, state, \
            and outcome. Read the events themselves with issue.transcript.",
        http: HttpBinding::get("/v1/issues/{issue}/session"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"issue": "iss_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let issue = find_row(cx, &input.issue).await?;
        let tenant = cx.tenant();
        let sessions = tenant.sessions_of_issue(issue.id).await.map_err(internal)?;
        let agents = tenant
            .session_agents_of_issue(issue.id)
            .await
            .map_err(internal)?;
        let mut runs = tenant
            .list_runs(Some(issue.id), None, None, RUNS_MAX)
            .await
            .map_err(internal)?;
        runs.reverse();
        let attempts = tenant.attempts_of_issue(issue.id).await.map_err(internal)?;
        let leftovers = tenant
            .leftovers_of_issue(issue.id)
            .await
            .map_err(internal)?
            .into_iter()
            .map(LeftoverCheckpoint::from)
            .collect();
        let mut runs: Vec<SessionRun> =
            runs.into_iter().map(|run| run_of(run, &attempts)).collect();
        if !sees_credentials(cx) {
            let readable: BTreeSet<AccountId> = readable_logins(cx, None)
                .await?
                .into_iter()
                .map(|login| login.id)
                .collect();
            for attempt in runs.iter_mut().flat_map(|run| run.attempts.iter_mut()) {
                attempt.account_id = attempt.account_id.filter(|id| readable.contains(id));
                attempt.organization_key_id = None;
            }
        }
        Ok(IssueSession {
            sessions: sessions
                .into_iter()
                .map(|session| team_session(session, &agents))
                .collect(),
            runs,
            leftovers,
        })
    }
}

/// A leftover checkpoint of an issue.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LeftoverInput {
    /// The issue's identifier (iss_…) or a key it has had.
    pub issue: String,
    /// The leftover checkpoint, from issue.session.
    pub checkpoint: CheckpointId,
}

/// Where an issue's workspace stands after a person decided on a leftover checkpoint.
#[derive(Debug, Serialize, JsonSchema)]
pub struct LeftoverDecided {
    /// The workspace's latest checkpoint, which the issue's next run starts from.
    pub latest_checkpoint_id: Option<CheckpointId>,
    /// The worker that holds the workspace and was told to restore that checkpoint.
    pub restored_on: Option<WorkerId>,
}

pub struct LeftoverTake;

impl Operation for LeftoverTake {
    type Input = LeftoverInput;
    type Output = LeftoverDecided;

    const DEF: OperationDef = OperationDef {
        name: "issue.take_leftover",
        summary: "Start an issue's next run from a leftover checkpoint",
        description: "Makes a leftover checkpoint (see issue.session) the issue's latest \
            checkpoint, stored again under a new identifier as a person's checkpoint, so its next \
            run starts from what that worker still held. Work in later checkpoints is set aside, \
            not merged. The worker holding the workspace is told to \
            restore it. Refused while the issue has a run under way. Whoever may see the issue \
            may decide.",
        http: HttpBinding::post("/v1/issues/{issue}/leftovers/{checkpoint}/take"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: PEOPLE,
        example: r#"{"issue": "iss_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "checkpoint": "ckp_019ad6a0c3e47b2a9f1d5e8c4b7a6d31"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        decide_leftover(cx, input, true).await
    }
}

pub struct LeftoverDiscard;

impl Operation for LeftoverDiscard {
    type Input = LeftoverInput;
    type Output = LeftoverDecided;

    const DEF: OperationDef = OperationDef {
        name: "issue.discard_leftover",
        summary: "Discard a leftover checkpoint of an issue",
        description: "Discards a leftover checkpoint (see issue.session): it is no longer offered, \
            and retention removes it once no checkpoint builds on it. The issue keeps its latest \
            checkpoint; when the worker that stored the leftover still holds the workspace, it is \
            told to restore that latest checkpoint, so its next run does not start from what it \
            still held. Refused while the issue has a run under way. Whoever may see the issue may \
            decide.",
        http: HttpBinding::post("/v1/issues/{issue}/leftovers/{checkpoint}/discard"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: PEOPLE,
        example: r#"{"issue": "iss_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "checkpoint": "ckp_019ad6a0c3e47b2a9f1d5e8c4b7a6d32"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        decide_leftover(cx, input, false).await
    }
}

/// Takes or discards a leftover checkpoint, then has the worker holding the workspace restore
/// the latest checkpoint when what it holds may differ from it.
async fn decide_leftover(cx: &mut Cx, input: LeftoverInput, take: bool) -> Result<LeftoverDecided> {
    let issue = find_row(cx, &input.issue).await?;
    let viewer = cx.principal().member_id().uuid();
    let id = input.checkpoint.uuid();
    let tenant = cx.tenant();
    let not_found = || Error::not_found("this issue has no leftover checkpoint with this id");
    let workspace = tenant
        .lock_workspace(issue.id)
        .await
        .map_err(internal)?
        .ok_or_else(not_found)?;
    let leftover = tenant
        .leftovers_of_issue(issue.id)
        .await
        .map_err(internal)?
        .into_iter()
        .find(|row| row.id == id)
        .ok_or_else(not_found)?;
    if tenant
        .active_run_of_issue(issue.id)
        .await
        .map_err(internal)?
        .is_some()
    {
        return Err(Error::conflict(
            "the issue has a run under way: stop it or let it end first",
        ));
    }
    let latest = if take {
        let taken = CheckpointId::new().uuid();
        tenant
            .take_leftover(workspace.id, id, taken)
            .await
            .map_err(internal)?;
        Some(taken)
    } else {
        tenant
            .discard_leftover(workspace.id, id)
            .await
            .map_err(internal)?;
        workspace.last_checkpoint_id
    };
    let holder = workspace
        .worker_id
        .filter(|worker| take || leftover.worker_id == Some(*worker));
    let restored_on = match (holder, latest) {
        (Some(worker), Some(checkpoint)) => {
            crate::runs::queue(
                tenant,
                worker,
                None,
                None,
                &Command::RestoreWorkspace(RestoreWorkspaceCommand {
                    workspace_id: IssueId::from_uuid(workspace.id).to_string(),
                    checkpoint_id: CheckpointId::from_uuid(checkpoint).to_string(),
                }),
            )
            .await?;
            Some(WorkerId::from_uuid(worker))
        }
        _ => None,
    };
    if let Some(view) = issue_view(tenant, issue.id, viewer).await? {
        cx.changed(view.change(ChangeKind::Updated)?);
    }
    Ok(LeftoverDecided {
        latest_checkpoint_id: latest.map(CheckpointId::from_uuid),
        restored_on,
    })
}

fn team_session(session: TeamSessionRow, agents: &[SessionAgentRow]) -> TeamSession {
    TeamSession {
        id: TeamSessionId::from_uuid(session.id),
        team_id: TeamId::from_uuid(session.team_id),
        harness: session.harness,
        state: session.state,
        created_at: session.created_at.into(),
        agents: agents
            .iter()
            .filter(|agent| agent.session_id == session.id)
            .map(|agent| SessionAgent {
                id: SessionAgentId::from_uuid(agent.id),
                agent_id: agent.agent_id.map(AgentId::from_uuid),
                kind: agent.kind.clone(),
                native_ref: agent.native_ref.clone(),
                parent_id: agent.parent_id.map(SessionAgentId::from_uuid),
                label: agent.label.clone(),
                first_run_id: RunId::from_uuid(agent.first_run_id),
            })
            .collect(),
    }
}

/// A run as the issue's session shows it, published as a `session_run` change whenever one of
/// its attempts changes: a client following the issue sees a new attempt, its phase, and its
/// worker going offline or coming back without reading the session again.
pub(crate) async fn session_run_change(tenant: &mut Tenant, run_id: Uuid) -> Result<Change> {
    let run = tenant
        .get_run(run_id)
        .await
        .map_err(internal)?
        .ok_or_else(|| internal("a changed run went missing"))?;
    let attempts = tenant
        .attempts_of_issue(run.issue_id)
        .await
        .map_err(internal)?;
    let mut run = run_of(run, &attempts);
    for attempt in &mut run.attempts {
        attempt.account_id = None;
        attempt.organization_key_id = None;
    }
    Change::new(
        "session_run",
        run_id,
        ChangeKind::Updated,
        format!("run {}", run.id),
        &run,
        Audience::issue(run.issue_id),
    )
}

fn run_of(run: RunRow, attempts: &[AttemptRow]) -> SessionRun {
    SessionRun {
        id: RunId::from_uuid(run.id),
        issue_id: IssueId::from_uuid(run.issue_id),
        team_id: TeamId::from_uuid(run.team_id),
        state: run.state,
        blocked_reason: run.blocked_reason,
        stop_reason: run.stop_reason,
        outcome: run.outcome,
        outcome_detail: run.outcome_detail,
        note: run.note,
        compactions: run.compactions,
        started_at: run.started_at.into(),
        ended_at: run.ended_at.map(Into::into),
        attempts: attempts
            .iter()
            .filter(|attempt| attempt.run_id == run.id)
            .map(|attempt| RunAttempt {
                attempt: attempt.attempt,
                worker_id: WorkerId::from_uuid(attempt.worker_id),
                account_id: attempt.account_id.map(AccountId::from_uuid),
                organization_key_id: attempt
                    .organization_key_id
                    .map(OrganizationKeyId::from_uuid),
                session_id: TeamSessionId::from_uuid(attempt.session_id),
                worker_link: attempt.worker_link.clone(),
                worker_offline_since: attempt.worker_offline_since.map(Into::into),
                phase: attempt.phase.clone(),
                acked_seq: attempt.acked_seq,
                end_reason: attempt.end_reason.clone(),
                reject_reason: attempt.reject_reason.clone(),
                created_at: attempt.created_at.into(),
                ended_at: attempt.ended_at.map(Into::into),
            })
            .collect(),
    }
}

/// One issue with a leftover a person has not taken or discarded yet.
#[derive(Debug, Serialize, JsonSchema)]
pub struct LeftoverWaiting {
    /// The issue.
    pub issue_id: IssueId,
    /// Its key, such as WEB-12.
    pub key: String,
    /// Its title.
    pub title: String,
    /// How many of its leftovers wait.
    pub count: i64,
}

/// The issues with leftovers, oldest first.
#[derive(Debug, Serialize, JsonSchema)]
pub struct LeftoverWaitingList {
    /// One entry per issue with a leftover, oldest first.
    pub items: Vec<LeftoverWaiting>,
}

/// The read takes no input: every issue in sight is listed.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LeftoverListInput {}

pub struct LeftoverList;

impl Operation for LeftoverList {
    type Input = LeftoverListInput;
    type Output = LeftoverWaitingList;

    const DEF: OperationDef = OperationDef {
        name: "leftover.list",
        summary: "The issues with a returning worker's leftover",
        description: "Lists the issues, oldest first, that have a leftover checkpoint a person \
            has not taken or discarded yet (see issue.session), with how many wait on each. \
            Only issues the caller may see are listed.",
        http: HttpBinding::get("/v1/leftovers"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: PEOPLE,
        example: r#"{}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, _: Self::Input) -> Result<Self::Output> {
        let sight = sight(cx);
        let rows = cx
            .tenant()
            .leftover_issues(&sight)
            .await
            .map_err(internal)?;
        Ok(LeftoverWaitingList {
            items: rows
                .into_iter()
                .map(|row| LeftoverWaiting {
                    issue_id: IssueId::from_uuid(row.issue_id),
                    key: row.key,
                    title: row.title,
                    count: row.count,
                })
                .collect(),
        })
    }
}
