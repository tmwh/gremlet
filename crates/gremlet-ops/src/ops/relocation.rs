//! Moving a team, or one of its issues, to another worker (architecture section 6.6, WRK-12,
//! TEAM-10, WP-14). These operations are named apart from issue.move, which moves an issue to
//! another project, and team.move, which changes whom a team reports to.

use gremlet_core::id::{RelocationId, TeamId, WorkerId};
use gremlet_core::model::{RelocationState, Role};
use gremlet_core::{Error, Result};
use gremlet_db::Sight;
use gremlet_db::{NewRelocation, TeamRow, unique_violation};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::issue::find_row;
use super::orchestration::visible_team;
use super::structure::{decode_cursor, encode_cursor, optional};
use super::worker::limit;
use super::workspace::Prefetch;
use crate::operation::{
    Capability, ChangeKind, Cx, Decision, Effect, Exposure, HttpBinding, Operation, OperationDef,
};
use crate::platform::internal;
use crate::relocation::{
    PlannedIssue, Relocation, RelocationBlocker, Target, ask_for_credential, assess, end_cut_over,
    withdraw_ask,
};

/// People only: a team asks for a move through an ask, never makes one (MCP-5).
const PEOPLE: Exposure = Exposure {
    api: true,
    mcp_remote: true,
    mcp_injected: false,
    cli: true,
};

const POOL_MAX_CHARS: usize = 100;

const TRAVELS: &str = "Commits including unpushed ones, staged, unstaged and untracked files, and \
    the workspace's other files, as of a checkpoint taken at the cut-over; the team's session of \
    each issue.";
const STAYS: &str = "Ignored files (dependencies and build output, which the project's setup \
    recreates), files above 50 MiB (listed in each issue's checkpoint), files outside the \
    workspace, and running processes.";

/// What moves, and where to. Name a team or an issue, and a worker or a pool.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RelocationInput {
    /// Move the team: every open issue of it, and its later runs.
    pub team_id: Option<TeamId>,
    /// Move one issue, an id or a key: its later runs go to the target, whatever its team's.
    pub issue: Option<String>,
    /// The worker to move to.
    pub target_worker_id: Option<WorkerId>,
    /// The pool to move to; the placement rules choose a worker of it for each run.
    pub target_pool: Option<String>,
}

struct Subject {
    team: TeamRow,
    issue: Option<Uuid>,
    /// The member responsible for the issue, when one issue moves.
    responsible: Option<Uuid>,
    /// The project's default pool, where the team names none.
    project_pool: Option<String>,
    target: Target,
}

async fn subject(cx: &mut Cx, input: &RelocationInput) -> Result<Subject> {
    if input.team_id.is_some() == input.issue.is_some() {
        return Err(Error::invalid_input("name a team_id or an issue, not both"));
    }
    if input.target_worker_id.is_some() == input.target_pool.is_some() {
        return Err(Error::invalid_input(
            "name a target_worker_id or a target_pool, not both",
        ));
    }
    let pool = input
        .target_pool
        .as_deref()
        .map(|pool| optional("target_pool", Some(pool), POOL_MAX_CHARS))
        .transpose()?
        .filter(|pool| !pool.is_empty())
        .map(str::to_owned);
    if input.target_pool.is_some() && pool.is_none() {
        return Err(Error::invalid_input("target_pool may not be empty"));
    }
    let (team, issue, responsible) = match (&input.team_id, &input.issue) {
        (Some(team), None) => (*team, None, None),
        (None, Some(reference)) => {
            let row = find_row(cx, reference).await?;
            if row.closed_at.is_some() || row.archived_at.is_some() {
                return Err(Error::conflict(
                    "the issue is closed: nothing of it runs any more",
                ));
            }
            let team = row.assignee_team_id.ok_or_else(|| {
                Error::conflict("the issue has no team; only a team's work moves to a worker")
            })?;
            (
                TeamId::from_uuid(team),
                Some(row.id),
                Some(row.responsible_member_id),
            )
        }
        _ => return Err(Error::internal("a subject was checked")),
    };
    let team = visible_team(cx, team).await?;
    if team.archived_at.is_some() {
        return Err(Error::conflict("the team is archived"));
    }
    let project_pool = cx
        .tenant()
        .get_project(team.project_id, &Sight::all())
        .await
        .map_err(internal)?
        .and_then(|project| project.default_pool);
    Ok(Subject {
        team,
        issue,
        responsible,
        project_pool,
        target: Target {
            worker_id: input.target_worker_id.map(WorkerId::uuid),
            pool,
        },
    })
}

/// Owners and admins move any team's work; a member moves the work of a team they are
/// responsible for, and one issue they are responsible for, never its whole team. A member who
/// may move an issue only as its responsible member chooses only where its team's runs already
/// go: the team's worker or pool, or the project's default pool. Any other target would take the
/// run's secrets to a machine whoever created the issue may choose.
async fn may_move(cx: &mut Cx, input: &RelocationInput) -> Result<Decision> {
    if matches!(cx.principal().role(), Role::Owner | Role::Admin) {
        return Ok(Decision::Allow);
    }
    let Ok(subject) = subject(cx, input).await else {
        return Ok(Decision::Allow);
    };
    let member = cx.principal().member_id().uuid();
    if subject.team.responsible_member_id == member {
        return Ok(Decision::Allow);
    }
    if subject.responsible != Some(member) {
        return Ok(Decision::Deny(
            "only owners and admins, the member responsible for the team, and for one issue the \
             member responsible for it, move work"
                .to_owned(),
        ));
    }
    let home = home_of(&subject);
    let tenant = cx.tenant();
    let within = match &home {
        Place::Any => true,
        Place::Worker(worker) => subject.target.worker_id == Some(*worker),
        Place::Pool(pool) => match subject.target.worker_id {
            Some(worker) => tenant
                .worker(worker)
                .await
                .map_err(internal)?
                .is_some_and(|row| row.pool.as_deref() == Some(pool.as_str())),
            None => subject.target.pool.as_deref() == Some(pool.as_str()),
        },
    };
    if within {
        return Ok(Decision::Allow);
    }
    let place = match &home {
        Place::Worker(worker) => crate::relocation::worker_name(tenant, *worker).await?,
        Place::Pool(pool) => format!("the pool {pool}"),
        Place::Any => "anywhere".to_owned(),
    };
    Ok(Decision::Deny(format!(
        "you move this issue only as the member responsible for it, so it may go only where its \
         team's runs go, {place}; owners, admins and the member responsible for the team choose \
         any other target"
    )))
}

/// Where the team's runs go: its own worker or pool, else its project's default pool, else
/// anywhere placement allows.
enum Place {
    Worker(Uuid),
    Pool(String),
    Any,
}

fn home_of(subject: &Subject) -> Place {
    match subject.team.target_worker_id {
        Some(worker) => Place::Worker(worker),
        None => match subject
            .team
            .target_pool
            .clone()
            .or_else(|| subject.project_pool.clone())
        {
            Some(pool) => Place::Pool(pool),
            None => Place::Any,
        },
    }
}

/// What a move would do now, and what keeps it from going ahead.
#[derive(Debug, Serialize, JsonSchema)]
pub struct RelocationPlan {
    /// Nothing keeps the move from going ahead: relocation.start begins it.
    pub ready: bool,
    /// Every cause that keeps it from going ahead, with the action that clears it. A move that
    /// only lacks a credential on the target may start: it waits for one, with an ask.
    pub blocking: Vec<RelocationBlocker>,
    /// The issues it takes: each one's worker, run, session, and the checkpoint it would move
    /// with.
    pub issues: Vec<PlannedIssue>,
    /// What the target worker holds of the project's repositories. A move fetches the missing
    /// ones on the target while the issues keep running, and cuts over once it holds them.
    /// Null for a pool, or a project with no repositories.
    pub repositories: Option<Prefetch>,
    /// What travels with each issue.
    pub travels: String,
    /// What stays behind.
    pub stays: String,
}

pub struct RelocationPreflight;

impl Operation for RelocationPreflight {
    type Input = RelocationInput;
    type Output = RelocationPlan;

    const DEF: OperationDef = OperationDef {
        name: "relocation.preflight",
        summary: "Check a move of a team or an issue to another worker",
        description: "Says what moving a team (every open issue of it) or one issue to a worker \
            or a pool would do now, and every cause that keeps it from going ahead, each with \
            the action that clears it: the target lacks a credential for the team's harness, \
            does not offer the harness, is away, or is not a worker the placement rules let the \
            team use; a checkout is in the middle of a merge or rebase; the checkout on the \
            source is shared with work that does not move. Lists each issue's worker, run, \
            session, and checkpoint, what the target holds of the repositories, and what travels \
            and what stays behind. Changes nothing.",
        http: HttpBinding::post("/v1/relocations/preflight"),
        capability: Capability::Workers,
        effect: Effect::Read,
        exposure: PEOPLE,
        example: r#"{"team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d36", "target_worker_id": "wkr_019ad6a0c3e47b2a9f1d5e8c4b7a6d36"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        may_move(cx, input).await
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let subject = subject(cx, &input).await?;
        let principal = cx.principal().clone();
        let assessment = assess(
            cx.tenant(),
            &subject.team,
            subject.issue,
            &subject.target,
            Some(&principal),
            None,
        )
        .await?;
        Ok(RelocationPlan {
            ready: assessment.blocking.is_empty(),
            blocking: assessment.blocking,
            issues: assessment.issues,
            repositories: assessment.repositories,
            travels: TRAVELS.to_owned(),
            stays: STAYS.to_owned(),
        })
    }
}

pub struct RelocationStart;

impl Operation for RelocationStart {
    type Input = RelocationInput;
    type Output = Relocation;

    const DEF: OperationDef = OperationDef {
        name: "relocation.start",
        summary: "Move a team or an issue to another worker",
        description: "Moves a team (every open issue of it, and its later runs) or one issue to \
            a worker or a pool. Refused with the cause, as relocation.preflight names it, \
            unless the only cause is a missing credential on the target: then the move waits, \
            with a manual-step ask to whoever can sign the target in or set the organization's \
            key, and goes on by itself once a credential is there. The target then fetches the \
            repositories while the issues keep running where they are. At the cut-over a hold \
            stops the runs, each issue's workspace is checkpointed on its worker (or taken from \
            its last checkpoint when its worker is away), and the target is set; the stopped \
            runs resume on the target, restoring their sessions and workspaces. relocation.get \
            follows it. One move at a time per team.",
        http: HttpBinding::post("/v1/relocations").created(),
        capability: Capability::Workers,
        effect: Effect::Write,
        exposure: PEOPLE,
        example: r#"{"team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d36", "target_worker_id": "wkr_019ad6a0c3e47b2a9f1d5e8c4b7a6d36"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        may_move(cx, input).await
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let subject = subject(cx, &input).await?;
        let principal = cx.principal().clone();
        let tenant = cx.tenant();
        tenant.lock_team(subject.team.id).await.map_err(internal)?;
        let assessment = assess(
            tenant,
            &subject.team,
            subject.issue,
            &subject.target,
            Some(&principal),
            None,
        )
        .await?;
        let waits = assessment.waits_for_credential();
        if !assessment.blocking.is_empty() && !waits {
            let first = &assessment.blocking[0];
            return Err(Error::conflict(format!(
                "{}: {}",
                first.cause.as_str(),
                first.text
            )));
        }
        let state = if waits {
            RelocationState::WaitingCredential
        } else {
            RelocationState::Prefetching
        };
        let row = tenant
            .insert_relocation(&NewRelocation {
                id: RelocationId::new().uuid(),
                team_id: subject.team.id,
                issue_id: subject.issue,
                target_worker_id: subject.target.worker_id,
                target_pool: subject.target.pool.as_deref(),
                requested_by_member_id: principal.member_id().uuid(),
                state: state.as_str(),
            })
            .await
            .map_err(|error| match unique_violation(&error) {
                Some("relocation_one_per_issue_idx") => Error::conflict(
                    "already_moving: the issue is in another move under way, whichever team has it",
                ),
                Some(_) => Error::conflict("already_moving: the team already has a move under way"),
                None => internal(error),
            })?;
        if waits {
            let text = assessment.blocking[0].text.clone();
            tenant
                .set_relocation_state(row.id, state.as_str(), Some(&text))
                .await
                .map_err(internal)?;
            ask_for_credential(tenant, &row, &text).await?;
        }
        tenant.wake_orchestration().await.map_err(internal)?;
        let row = tenant
            .get_relocation(row.id)
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::internal("the move is gone"))?;
        let relocation = Relocation::load(tenant, row).await?;
        cx.changed(relocation.change(ChangeKind::Created)?);
        Ok(relocation)
    }
}

/// A move, by its identifier.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RelocationRef {
    /// The move.
    pub relocation_id: RelocationId,
}

async fn visible(cx: &mut Cx, id: RelocationId) -> Result<gremlet_db::RelocationRow> {
    let row = cx
        .tenant()
        .get_relocation(id.uuid())
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::not_found("no move has this id"))?;
    visible_team(cx, TeamId::from_uuid(row.team_id))
        .await
        .map_err(|_| Error::not_found("no move has this id"))?;
    Ok(row)
}

pub struct RelocationGet;

impl Operation for RelocationGet {
    type Input = RelocationRef;
    type Output = Relocation;

    const DEF: OperationDef = OperationDef {
        name: "relocation.get",
        summary: "Get a move to another worker",
        description: "Returns a move: where it is (waiting for a credential, fetching on the \
            target, cutting over, done, failed, or cancelled), what it waits for or why it \
            failed, what the platform's copies lack when a worker was away, and each issue's \
            checkpoint, its stopped run, when the target restored it, and whether its source \
            still holds a copy. A source keeps its copy until the target has restored the issue, \
            or for 7 days after the cut-over.",
        http: HttpBinding::get("/v1/relocations/{relocation_id}"),
        capability: Capability::Workers,
        effect: Effect::Read,
        exposure: PEOPLE,
        example: r#"{"relocation_id": "rel_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let row = visible(cx, input.relocation_id).await?;
        Relocation::load(cx.tenant(), row).await
    }
}

/// Whose moves to list. Name a team or an issue.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RelocationListInput {
    /// The team's moves, and its issues' moves.
    pub team_id: Option<TeamId>,
    /// The moves that took this issue, an id or a key: its own, and its team's.
    pub issue: Option<String>,
    /// At most this many, newest first; 50 by default, at most 200.
    pub limit: Option<u32>,
    /// The `next_cursor` of the previous page.
    pub cursor: Option<String>,
}

/// One page of moves, newest first.
#[derive(Debug, Serialize, JsonSchema)]
pub struct RelocationListing {
    /// The moves on this page.
    pub items: Vec<Relocation>,
    /// Pass as `cursor` to get the next page. Null on the last page.
    pub next_cursor: Option<String>,
}

pub struct RelocationList;

impl Operation for RelocationList {
    type Input = RelocationListInput;
    type Output = RelocationListing;

    const DEF: OperationDef = OperationDef {
        name: "relocation.list",
        summary: "List the moves of a team or an issue",
        description: "Lists the moves of a team, or the moves that took an issue (its own and \
            its team's), newest first. Pages with next_cursor.",
        http: HttpBinding::get("/v1/relocations"),
        capability: Capability::Workers,
        effect: Effect::Read,
        exposure: PEOPLE,
        example: r#"{"team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d37"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let limit = limit(input.limit)?;
        let (team, issue) = match (input.team_id, &input.issue) {
            (Some(team), None) => (Some(visible_team(cx, team).await?.id), None),
            (None, Some(reference)) => (None, Some(find_row(cx, reference).await?.id)),
            _ => return Err(Error::invalid_input("name a team_id or an issue, not both")),
        };
        let before = input
            .cursor
            .as_deref()
            .map(decode_cursor::<RelocationId>)
            .transpose()?;
        let tenant = cx.tenant();
        let mut rows = tenant
            .list_relocations(
                team,
                issue,
                before.map(RelocationId::uuid),
                i64::from(limit) + 1,
            )
            .await
            .map_err(internal)?;
        let more = rows.len() > limit as usize;
        rows.truncate(limit as usize);
        let next_cursor = rows
            .last()
            .filter(|_| more)
            .map(|row| encode_cursor(RelocationId::from_uuid(row.id)));
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            items.push(Relocation::load(tenant, row).await?);
        }
        Ok(RelocationListing { items, next_cursor })
    }
}

/// A move to cancel, and whether to end its cut-over by hand.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RelocationCancelInput {
    /// The move.
    pub relocation_id: RelocationId,
    /// End a cut-over that has begun: the move fails as a whole, nothing changes place, and each
    /// stopped run goes on where it was. Owners and admins only.
    pub force: Option<bool>,
}

pub struct RelocationCancel;

impl Operation for RelocationCancel {
    type Input = RelocationCancelInput;
    type Output = Relocation;

    const DEF: OperationDef = OperationDef {
        name: "relocation.cancel",
        summary: "Cancel a move to another worker",
        description: "Cancels a move that has not begun its cut-over: one waiting for a \
            credential on the target, or fetching there. Its ask is withdrawn and nothing has \
            moved. A cut-over that has begun finishes, or fails as a whole; an owner or admin \
            ends one by hand with force, for a cut-over that does not get anywhere: the move \
            fails, the moving hold goes, nothing changes place, and each stopped run goes on \
            where it was.",
        http: HttpBinding::post("/v1/relocations/{relocation_id}/cancel"),
        capability: Capability::Workers,
        effect: Effect::Write,
        exposure: PEOPLE,
        example: r#"{"relocation_id": "rel_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        if matches!(cx.principal().role(), Role::Owner | Role::Admin) {
            return Ok(Decision::Allow);
        }
        if input.force == Some(true) {
            return Ok(Decision::Deny(
                "only owners and admins end a cut-over by hand".to_owned(),
            ));
        }
        let row = cx
            .tenant()
            .get_relocation(input.relocation_id.uuid())
            .await
            .map_err(internal)?;
        let member = cx.principal().member_id().uuid();
        Ok(match row {
            Some(row) if row.requested_by_member_id != member => {
                let team = cx
                    .tenant()
                    .get_team(row.team_id, &Sight::all())
                    .await
                    .map_err(internal)?;
                if team.is_some_and(|team| team.responsible_member_id == member) {
                    Decision::Allow
                } else {
                    Decision::Deny(
                        "only owners and admins, the member responsible for the team, and whoever \
                         asked for the move cancel it"
                            .to_owned(),
                    )
                }
            }
            _ => Decision::Allow,
        })
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        visible(cx, input.relocation_id).await?;
        let tenant = cx.tenant();
        let row = tenant
            .lock_relocation(input.relocation_id.uuid())
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::not_found("no move has this id"))?;
        let state: RelocationState = row.state.parse().map_err(internal)?;
        match state {
            RelocationState::WaitingCredential | RelocationState::Prefetching => {
                withdraw_ask(tenant, &row).await?;
                tenant
                    .set_relocation_state(row.id, RelocationState::Cancelled.as_str(), None)
                    .await
                    .map_err(internal)?;
            }
            RelocationState::Cutting if input.force == Some(true) => {
                end_cut_over(tenant, &row).await?;
                tenant.wake_orchestration().await.map_err(internal)?;
            }
            RelocationState::Cutting => {
                return Err(Error::conflict(
                    "the move is cutting over: only one that has not begun its cut-over is \
                     cancelled. A cut-over ends by itself at the latest ten minutes after it \
                     began, going on with the last checkpoint of any issue whose worker has not \
                     answered; run.force_end ends a stopped run sooner, and an owner or admin \
                     ends a cut-over that does not get anywhere with force, which leaves the \
                     work where it was",
                ));
            }
            RelocationState::Done | RelocationState::Failed | RelocationState::Cancelled => {
                return Err(Error::conflict(format!(
                    "the move is {}: only one that has not begun its cut-over is cancelled",
                    state.as_str()
                )));
            }
        }
        let row = tenant
            .get_relocation(row.id)
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::internal("the move is gone"))?;
        let relocation = Relocation::load(tenant, row).await?;
        cx.changed(relocation.change(ChangeKind::Updated)?);
        Ok(relocation)
    }
}
