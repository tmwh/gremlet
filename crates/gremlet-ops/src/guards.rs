//! The guards on wakes and retries, and the one answer to whether a team can run (architecture
//! section 5.9, RUN-16 and ISS-15).
//!
//! [`runnable`] says why a team cannot start an issue now, or nothing. The dispatcher asks
//! [`held`] and [`capped`] before it inserts a run; the issue operations ask [`runnable`],
//! which adds the scheduler's answer for a run that does not exist yet and the issue's place in
//! the team's queue. [`settle_progress`] runs when a run ends: it records whether the run made
//! progress and holds the issue after too many runs that made none.

use gremlet_core::id::{BudgetId, HoldId, ProjectId, TeamId, WorkerId};
use gremlet_core::model::{CannotRunCause, Harness, HoldReason, HoldScope, Role, RunBlockedReason};
use gremlet_core::principal::Principal;
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::{HoldRow, NewHold, PlacementRunRow, RunRow, Tenant};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::notifications;
use crate::operation::{Change, ChangeKind};
use crate::ops::{Hold, placement_policies, sight_of};
use crate::orchestration::Placement;
use crate::platform::internal;
use crate::runs::notice;
use crate::scheduler::{PlacementInput, place};
use gremlet_db::Sight;

/// The window the run caps count in.
const CAP_WINDOW: Duration = Duration::HOUR;

/// The largest count of runs without progress a guard or a release may give.
pub(crate) const MAX_NO_PROGRESS_RUNS: i64 = 1000;

/// The writes through the toolset that count as progress: a status change, a comment, a new
/// issue, a deliverable, or an ask. Deliverables, asks, and approvals are also read from their
/// own rows, which a run's gated call can create without a toolset write.
const PROGRESS_OPERATIONS: &[&str] = &[
    "comment.add",
    "issue.update",
    "issue.move",
    "issue.send_back",
    "issue.create",
    "deliverable.submit",
    "ask.question",
    "ask.secret",
    "ask.manual_step",
    "ask.approval",
];

/// The guards' values (RUN-16). The organization sets them in its settings; a team may narrow
/// them in its own, and the smaller value holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
pub struct GuardSettings {
    /// Runs one issue may start in an hour. A member's own action is never held by it.
    pub issue_runs_per_hour: u32,
    /// Runs one team may start in an hour. A member's own action is never held by it.
    pub team_runs_per_hour: u32,
    /// Consecutive runs without progress after which the issue is held.
    pub no_progress_runs: u32,
    /// The first wait, in seconds, before a failed start is tried again; it doubles each time.
    pub retry_initial_seconds: u32,
    /// The longest wait, in seconds, between two attempts.
    pub retry_max_seconds: u32,
    /// Attempts a run gets before it ends failed.
    pub attempt_limit: u32,
}

impl Default for GuardSettings {
    fn default() -> Self {
        Self {
            issue_runs_per_hour: 12,
            team_runs_per_hour: 60,
            no_progress_runs: 5,
            retry_initial_seconds: 30,
            retry_max_seconds: 1800,
            attempt_limit: 5,
        }
    }
}

/// Guard values to set: each one given replaces the stored one, and null removes it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GuardSettingsInput {
    /// Runs one issue may start in an hour, 1 to 1000. Default 12.
    pub issue_runs_per_hour: Option<u32>,
    /// Runs one team may start in an hour, 1 to 10000. Default 60.
    pub team_runs_per_hour: Option<u32>,
    /// Consecutive runs without progress after which the issue is held, 1 to 1000. Default 5.
    pub no_progress_runs: Option<u32>,
    /// The first wait before a failed start is tried again, 1 to 3600 seconds. Default 30.
    pub retry_initial_seconds: Option<u32>,
    /// The longest wait between two attempts, 1 to 86400 seconds. Default 1800.
    pub retry_max_seconds: Option<u32>,
    /// Attempts a run gets before it ends failed, 1 to 100. Default 5.
    pub attempt_limit: Option<u32>,
}

const RANGES: &[(&str, u32, u32)] = &[
    ("issue_runs_per_hour", 1, 1000),
    ("team_runs_per_hour", 1, 10_000),
    ("no_progress_runs", 1, 1000),
    ("retry_initial_seconds", 1, 3600),
    ("retry_max_seconds", 1, 86_400),
    ("attempt_limit", 1, 100),
];

/// Refuses a `guards` object that names an unknown value or one out of its range. Null and a
/// missing object are fine.
pub(crate) fn check_guards(guards: &Value) -> Result<()> {
    if guards.is_null() {
        return Ok(());
    }
    let Some(fields) = guards.as_object() else {
        return Err(Error::invalid_input(
            "guards must be an object of guard values",
        ));
    };
    for (key, value) in fields {
        let Some((_, min, max)) = RANGES.iter().find(|(name, ..)| name == key) else {
            return Err(Error::invalid_input(format!(
                "guards has no value {key}; it takes {}",
                RANGES
                    .iter()
                    .map(|(name, ..)| *name)
                    .collect::<Vec<_>>()
                    .join(", ")
            )));
        };
        if value.is_null() {
            continue;
        }
        if !value
            .as_u64()
            .is_some_and(|n| n >= u64::from(*min) && n <= u64::from(*max))
        {
            return Err(Error::invalid_input(format!(
                "guards.{key} must be a whole number from {min} to {max}"
            )));
        }
    }
    Ok(())
}

/// The stored `guards` object with `input` applied: given values replace, null ones go.
pub(crate) fn merge_guards(stored: &Value, input: &GuardSettingsInput) -> Result<Value> {
    let mut merged = stored.as_object().cloned().unwrap_or_default();
    let Value::Object(given) = serde_json::to_value(input).map_err(internal)? else {
        return Err(Error::internal("guard input is not an object"));
    };
    for (key, value) in given {
        if value.is_null() {
            merged.remove(&key);
        } else {
            merged.insert(key, value);
        }
    }
    let merged = Value::Object(merged);
    check_guards(&merged)?;
    Ok(merged)
}

impl GuardSettings {
    /// The organization's values over the defaults, each narrowed by the team's when it sets a
    /// smaller one.
    pub(crate) fn effective(organization: &Value, team: &Value) -> Self {
        let read = |guards: &Value, key: &str| {
            guards
                .get(key)
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
        };
        let value = |key: &str, default: u32| {
            let organization = read(organization, key).unwrap_or(default);
            read(team, key).map_or(organization, |team| team.min(organization))
        };
        let defaults = Self::default();
        Self {
            issue_runs_per_hour: value("issue_runs_per_hour", defaults.issue_runs_per_hour),
            team_runs_per_hour: value("team_runs_per_hour", defaults.team_runs_per_hour),
            no_progress_runs: value("no_progress_runs", defaults.no_progress_runs),
            retry_initial_seconds: value("retry_initial_seconds", defaults.retry_initial_seconds),
            retry_max_seconds: value("retry_max_seconds", defaults.retry_max_seconds),
            attempt_limit: value("attempt_limit", defaults.attempt_limit),
        }
    }

    /// The values that hold for a team's runs.
    pub(crate) async fn of_team(tenant: &mut Tenant, team_id: Uuid) -> Result<Self> {
        let (organization, team) = tenant.guard_settings(team_id).await.map_err(internal)?;
        Ok(Self::effective(&organization, &team))
    }

    /// The wait before the attempt after the `failures`th failed one: the first wait, doubled
    /// for each failure before, and never longer than the longest.
    pub(crate) fn backoff(&self, failures: u32) -> Duration {
        let initial = u64::from(self.retry_initial_seconds);
        let longest = u64::from(self.retry_max_seconds.max(self.retry_initial_seconds));
        let doubled = initial.saturating_mul(1u64 << failures.saturating_sub(1).min(32));
        Duration::seconds(i64::try_from(doubled.min(longest)).unwrap_or(i64::MAX))
    }
}

/// Why a team cannot start an issue now (ISS-15), with the one action that clears it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CannotRun {
    /// The cause.
    pub cause: CannotRunCause,
    /// The statement the issue shows, in plain words.
    pub text: String,
    /// The hold that stops it: with team_held, scope_held, and budget_exhausted.
    pub hold_id: Option<HoldId>,
    /// With scope_held: whether the issue, its project, or the organization is held.
    pub scope: Option<HoldScope>,
    /// Why the hold was placed.
    pub hold_reason: Option<HoldReason>,
    /// With budget_exhausted: the budget.
    pub budget_id: Option<BudgetId>,
    /// The scheduler's own reason behind account_missing, account_limited, no_worker, and
    /// worker_offline.
    pub detail: Option<RunBlockedReason>,
    /// With account_limited: the earliest time a limit resets. With capped: when the window
    /// allows the next start.
    pub until: Option<Timestamp>,
    /// With busy: the issue's place in its team's queue, 1 for the next.
    pub queue_position: Option<u32>,
    /// The operation that clears the cause. Null when only time clears it.
    pub action: Option<String>,
    /// Whether the caller may take that action.
    pub may_act: bool,
    /// Who may take it.
    pub actors: Option<String>,
}

impl CannotRun {
    fn new(cause: CannotRunCause, text: String) -> Self {
        Self {
            cause,
            text,
            hold_id: None,
            scope: None,
            hold_reason: None,
            budget_id: None,
            detail: None,
            until: None,
            queue_position: None,
            action: None,
            may_act: false,
            actors: None,
        }
    }

    fn acted(mut self, action: &str, actors: &str, may_act: bool) -> Self {
        self.action = Some(action.to_owned());
        self.actors = Some(actors.to_owned());
        self.may_act = may_act;
        self
    }
}

fn managers(viewer: Option<&Principal>) -> bool {
    viewer.is_some_and(|viewer| {
        matches!(viewer, Principal::Member { .. })
            && matches!(viewer.role(), Role::Owner | Role::Admin)
    })
}

fn person(viewer: Option<&Principal>) -> bool {
    viewer.is_some_and(|viewer| matches!(viewer, Principal::Member { .. }))
}

/// The statement for a pause a team placed on the issue or the team that is held: it names the
/// team when the viewer may see it, with the viewer's own sight: a team sees only what its
/// grants and place reach, never the private reach of the member it acts for (US-18.5).
pub(crate) async fn paused_by_team(
    tenant: &mut Tenant,
    team: Uuid,
    held: &str,
    viewer: Option<&Principal>,
) -> Result<String> {
    Ok(
        match tenant
            .get_team(team, &viewer.map(sight_of).unwrap_or_default())
            .await
            .map_err(internal)?
        {
            Some(team) => format!("The {held} is paused by the team {}.", team.name),
            None => format!("The {held} is paused by a team that manages it."),
        },
    )
}

/// The hold that stops the team, or with `issue` the issue, first the widest: the organization,
/// then the project, the team, the budgets, and the issue itself.
pub(crate) async fn held(
    tenant: &mut Tenant,
    team_id: Uuid,
    project_id: Uuid,
    issue_id: Option<Uuid>,
    viewer: Option<&Principal>,
) -> Result<Option<CannotRun>> {
    let mut holds = tenant
        .team_holds(team_id, project_id)
        .await
        .map_err(internal)?;
    if let Some(issue) = issue_id {
        holds.extend(tenant.issue_holds(issue).await.map_err(internal)?);
    }
    let rank = |hold: &HoldRow| match hold.scope_type.as_str() {
        "organization" => 0,
        "project" => 1,
        "team" => 2,
        "budget" => 3,
        _ => 4,
    };
    holds.sort_by_key(rank);
    let Some(hold) = holds.into_iter().next() else {
        return Ok(None);
    };
    let scope: HoldScope = hold.scope_type.parse().map_err(internal)?;
    let reason: HoldReason = hold.reason.parse().map_err(internal)?;
    let mut answer = match scope {
        HoldScope::Team | HoldScope::Issue if reason == HoldReason::Moving => CannotRun::new(
            CannotRunCause::ScopeHeld,
            "The work is moving to another worker; it starts there once the move is done."
                .to_owned(),
        ),
        HoldScope::Budget => CannotRun::new(
            CannotRunCause::BudgetExhausted,
            "A budget the run would count against is exhausted.".to_owned(),
        )
        .acted("budget.set", "owners and admins", managers(viewer)),
        HoldScope::Team => CannotRun::new(
            CannotRunCause::TeamHeld,
            "The team is paused.".to_owned(),
        )
        .acted("hold.release", "any member", person(viewer)),
        HoldScope::Organization => CannotRun::new(
            CannotRunCause::ScopeHeld,
            "The organization is stopped.".to_owned(),
        )
        .acted("hold.release", "owners and admins", managers(viewer)),
        HoldScope::Project => CannotRun::new(
            CannotRunCause::ScopeHeld,
            "The project is paused.".to_owned(),
        )
        .acted("hold.release", "any member", person(viewer)),
        HoldScope::Issue => CannotRun::new(
            CannotRunCause::ScopeHeld,
            match reason {
                HoldReason::NoProgress => {
                    "The issue is held: its last runs made no progress.".to_owned()
                }
                HoldReason::Stopped => "The issue is held: a person stopped its run.".to_owned(),
                _ => "The issue is paused.".to_owned(),
            },
        )
        .acted("hold.release", "any member", person(viewer)),
    };
    if let Some(team) = hold.set_by_team_id {
        let held = if scope == HoldScope::Team {
            "team"
        } else {
            "issue"
        };
        answer.text = paused_by_team(tenant, team, held, viewer).await?;
    }
    answer.hold_id = Some(HoldId::from_uuid(hold.id));
    answer.hold_reason = Some(reason);
    match scope {
        HoldScope::Budget => answer.budget_id = Some(BudgetId::from_uuid(hold.scope_id)),
        HoldScope::Team => {}
        other => answer.scope = Some(other),
    }
    Ok(Some(answer))
}

/// When the issue or its team is at its run cap: the moment the window allows the next start.
/// None when it is not, or when a member's own action waits among the issue's triggers, which
/// no cap holds (RUN-16).
pub(crate) async fn capped(
    tenant: &mut Tenant,
    guards: &GuardSettings,
    team_id: Uuid,
    issue_id: Uuid,
    now: OffsetDateTime,
) -> Result<Option<OffsetDateTime>> {
    let since = now - CAP_WINDOW;
    let issue = tenant
        .issue_run_starts(issue_id, since)
        .await
        .map_err(internal)?;
    let team = tenant
        .team_run_starts(team_id, since)
        .await
        .map_err(internal)?;
    let until = |starts: &[OffsetDateTime], cap: u32| {
        let cap = usize::try_from(cap).unwrap_or(usize::MAX);
        (starts.len() >= cap).then(|| starts[starts.len() - cap] + CAP_WINDOW)
    };
    let at = until(&issue, guards.issue_runs_per_hour)
        .into_iter()
        .chain(until(&team, guards.team_runs_per_hour))
        .max();
    if at.is_none()
        || tenant
            .has_member_trigger(issue_id)
            .await
            .map_err(internal)?
    {
        return Ok(None);
    }
    Ok(at)
}

/// Whether the team assigned to the issue can start it now, and if not, why (section 5.9).
/// Nothing when the issue has no team, or its run is already under way.
pub(crate) async fn runnable(
    tenant: &mut Tenant,
    issue_id: Uuid,
    viewer: Option<&Principal>,
) -> Result<Option<CannotRun>> {
    let Some(team_id) = tenant.issue_team(issue_id).await.map_err(internal)? else {
        return Ok(None);
    };
    let Some(team) = tenant
        .get_team(team_id, &Sight::all())
        .await
        .map_err(internal)?
    else {
        return Ok(None);
    };
    if let Some(cause) = held(tenant, team.id, team.project_id, Some(issue_id), viewer).await? {
        return Ok(Some(cause));
    }
    if tenant
        .issue_responsible_deactivated(issue_id)
        .await
        .map_err(internal)?
    {
        return Ok(Some(
            CannotRun::new(
                CannotRunCause::ResponsibleDeactivated,
                "The issue is held: its responsible member is deactivated.".to_owned(),
            )
            .acted(
                "issue.update with responsible_member_id",
                "owners and admins",
                managers(viewer),
            ),
        ));
    }
    let own = tenant
        .active_run_of_issue(issue_id)
        .await
        .map_err(internal)?;
    if own.as_ref().is_some_and(|run| run.state != "queued") {
        return Ok(None);
    }
    let now = OffsetDateTime::now_utc();
    if own.is_none() {
        let guards = GuardSettings::of_team(tenant, team.id).await?;
        if let Some(until) = capped(tenant, &guards, team.id, issue_id, now).await? {
            let mut answer = CannotRun::new(
                CannotRunCause::Capped,
                "The issue or its team started as many runs as the guard allows in an hour; \
                 the next one starts when the window allows."
                    .to_owned(),
            );
            answer.until = Some(until.into());
            return Ok(Some(answer));
        }
    }
    if let Some(cause) = placement(tenant, issue_id, team.id, now, viewer).await? {
        return Ok(Some(cause));
    }
    if own.is_some() {
        return Ok(None);
    }
    let busy = tenant
        .active_run_of_team(team.id)
        .await
        .map_err(internal)?
        .is_some_and(|run| run.issue_id != issue_id);
    let queue = tenant.team_queue(team.id, 1000).await.map_err(internal)?;
    let Some(index) = queue.iter().position(|entry| entry.issue_id == issue_id) else {
        return Ok(None);
    };
    if !busy && index == 0 {
        return Ok(None);
    }
    let mut answer = CannotRun::new(
        CannotRunCause::Busy,
        format!(
            "The team is busy with other issues; this one is number {} in its queue.",
            index + 1
        ),
    );
    answer.queue_position = Some(u32::try_from(index + 1).unwrap_or(u32::MAX));
    Ok(Some(answer))
}

/// How many issues deep the chain of waits is followed (TEAM-21).
const MAX_WAIT_DEPTH: usize = 16;

/// Why an issue that waits on other issues cannot move (TEAM-21): following its open waits on
/// other issues, nearest first, to a depth of 16 and visiting each issue once, the first waited
/// issue whose team cannot run it, and why. An issue that its team can run, or that nothing is
/// queued on, passes the search on to the issues it waits on in turn. Nothing when no issue
/// along the chain is stuck.
pub(crate) async fn stuck(
    tenant: &mut Tenant,
    issue_id: Uuid,
    viewer: Option<&Principal>,
) -> Result<Option<(Uuid, CannotRun)>> {
    let mut seen = std::collections::HashSet::from([issue_id]);
    let mut level = tenant.waited_issues(issue_id).await.map_err(internal)?;
    for _ in 0..MAX_WAIT_DEPTH {
        let mut next = Vec::new();
        for waited in level {
            if !seen.insert(waited) {
                continue;
            }
            if let Some(cause) = runnable(tenant, waited, viewer).await? {
                return Ok(Some((waited, cause)));
            }
            next.extend(tenant.waited_issues(waited).await.map_err(internal)?);
        }
        if next.is_empty() {
            break;
        }
        level = next;
    }
    Ok(None)
}

/// The scheduler's answer for a run of the issue that does not exist yet, reserving nothing.
async fn placement(
    tenant: &mut Tenant,
    issue_id: Uuid,
    team_id: Uuid,
    now: OffsetDateTime,
    viewer: Option<&Principal>,
) -> Result<Option<CannotRun>> {
    let Some(run) = tenant
        .placement_candidate(issue_id, team_id)
        .await
        .map_err(internal)?
    else {
        return Ok(None);
    };
    let run_issue = run.issue_id;
    // The worker a run of the issue waits for when it is away: the one the team is pinned to,
    // else the one that holds the issue's workspace.
    let pinned = run.target_worker_id.is_some();
    let awaited = run.target_worker_id.or(run.last_worker_id);
    let harness: Harness = run.harness.parse().map_err(internal)?;
    let (Placement::Blocked(reason), earliest_reset) = place_candidate(tenant, run, now).await?
    else {
        return Ok(None);
    };
    let pairing = "any member for a personal worker, owners and admins for a shared one";
    let mut answer = match reason {
        RunBlockedReason::AccountLimited => {
            let mut answer = CannotRun::new(
                CannotRunCause::AccountLimited,
                "Every credential that could pay for the run is at its limit; the run starts \
                 after it resets."
                    .to_owned(),
            );
            answer.until = earliest_reset.map(Into::into);
            answer
        }
        RunBlockedReason::WorkerOffline => {
            let name = match awaited {
                Some(worker) => tenant
                    .worker(worker)
                    .await
                    .map_err(internal)?
                    .map(|worker| worker.name.unwrap_or(worker.hostname)),
                None => None,
            };
            let name = name.map_or_else(String::new, |name| format!(", {name},"));
            let which = if pinned {
                "The worker the team is pinned to"
            } else {
                "The worker that holds the issue's workspace"
            };
            // Whoever may move the team's work to another worker (relocation.start): owners and
            // admins, and the member responsible for the team.
            let responsible = tenant
                .get_team(team_id, &Sight::all())
                .await
                .map_err(internal)?
                .map(|team| team.responsible_member_id);
            let may_move = managers(viewer)
                || viewer.is_some_and(|viewer| {
                    matches!(viewer, Principal::Member { .. })
                        && responsible == Some(viewer.member_id().uuid())
                });
            CannotRun::new(
                CannotRunCause::WorkerOffline,
                format!(
                    "{which}{name} is away; the run starts when it is back, or once the team \
                     is moved to another worker."
                ),
            )
            .acted(
                "relocation.start",
                "owners and admins, and the member responsible for the team",
                may_move,
            )
        }
        RunBlockedReason::ModelDenied => {
            let model = crate::models::run_model(tenant, run_issue, team_id).await?;
            CannotRun::new(
                CannotRunCause::ModelDenied,
                match model {
                    Some(model) => format!(
                        "The model the run would use, {model}, is one the organization denies; \
                         the run starts once an owner or admin allows it, or the team or the \
                         issue names another."
                    ),
                    None => "The model the run would use is one the organization denies; the run \
                             starts once an owner or admin allows it, or the team or the issue \
                             names another."
                        .to_owned(),
                },
            )
            .acted("organization_settings.update", "owners and admins", managers(viewer))
        }
        RunBlockedReason::ProviderLoginOnly => CannotRun::new(
            CannotRunCause::AccountMissing,
            format!("The provider of the team's model takes only a worker's login, and no worker the run may use has one for {harness}."),
        )
        .acted("worker_login.sign_in", "the worker's owner, or owners and admins for a shared worker", person(viewer)),
        RunBlockedReason::LoginProviderMismatch => CannotRun::new(
            CannotRunCause::LoginProviderMismatch,
            "The worker's chosen login is another provider than the team's model. Choose a login \
             of that provider, or change the team's models."
                .to_owned(),
        )
        .acted(
            "worker_login.choose",
            "the worker's owner, or owners and admins for a shared worker",
            person(viewer),
        ),
        RunBlockedReason::AccountMissing
        | RunBlockedReason::ProviderKeyMissing
        | RunBlockedReason::ContainerLoginUnsupported => CannotRun::new(
            CannotRunCause::AccountMissing,
            format!("No worker the run may use has a login for {harness} that can serve it, and the organization has no key for it."),
        )
        .acted("organization_key.set", "owners and admins", managers(viewer)),
        RunBlockedReason::NoWorker
        | RunBlockedReason::HarnessMissing
        | RunBlockedReason::ContainerRuntimeMissing
        | RunBlockedReason::HostRuntimeShared => CannotRun::new(
            CannotRunCause::NoWorker,
            format!("No worker the run may use offers {harness} the way the team needs it."),
        )
        .acted("worker_pairing.confirm", pairing, person(viewer)),
        _ => return Ok(None),
    };
    answer.detail = Some(reason);
    Ok(Some(answer))
}

/// The scheduler's answer for `run`, a run that need not exist, reserving nothing; and the
/// earliest moment a limited login that could pay for it resets.
pub(crate) async fn place_candidate(
    tenant: &mut Tenant,
    run: PlacementRunRow,
    now: OffsetDateTime,
) -> Result<(Placement, Option<OffsetDateTime>)> {
    let harness: Harness = run.harness.parse().map_err(internal)?;
    let team_id = run.team_id;
    let workers = tenant
        .placement_workers(run.project_id, &run.harness)
        .await
        .map_err(internal)?;
    let ids: Vec<WorkerId> = workers.iter().map(|w| WorkerId::from_uuid(w.id)).collect();
    let (override_model, _) = tenant
        .issue_run_model(run.issue_id)
        .await
        .map_err(internal)?;
    if crate::models::denies_run(tenant, run.issue_id, team_id).await? {
        return Ok((Placement::Blocked(RunBlockedReason::ModelDenied), None));
    }
    let credentials =
        crate::accounts::credentials(tenant, harness, team_id, &ids, override_model.as_deref())
            .await?;
    // The key that pays for a run can be the one at its limit, not only a worker's login, and the
    // statement promises to name when the wait ends either way.
    let earliest_reset = credentials
        .logins
        .values()
        .filter_map(|login| login.limited_until)
        .chain(credentials.key_limited_until)
        .filter(|until| *until > now)
        .min();
    let policies = placement_policies(
        tenant,
        ProjectId::from_uuid(run.project_id),
        TeamId::from_uuid(team_id),
        &ids,
    )
    .await?
    .into_iter()
    .collect();
    let placement = place(&PlacementInput {
        run,
        workers,
        credentials,
        policies,
        now,
    });
    Ok((placement, earliest_reset))
}

/// When a run has ended: records whether it made progress and, when the issue's last runs all
/// made none, holds the issue with reason `no_progress` and says so on it (RUN-16). Returns
/// whether the run made progress.
pub(crate) async fn settle_progress(
    tenant: &mut Tenant,
    changes: &mut Vec<Change>,
    run: &RunRow,
) -> Result<bool> {
    let operations: Vec<String> = PROGRESS_OPERATIONS
        .iter()
        .map(|op| (*op).to_owned())
        .collect();
    let progress = tenant
        .run_made_progress(run.id, &operations)
        .await
        .map_err(internal)?;
    tenant
        .set_made_progress(run.id, progress)
        .await
        .map_err(internal)?;
    if progress
        || !tenant
            .issue_holds(run.issue_id)
            .await
            .map_err(internal)?
            .is_empty()
    {
        return Ok(progress);
    }
    let guards = GuardSettings::of_team(tenant, run.team_id).await?;
    let (recent, given) = tenant
        .progress_since_release(run.issue_id, MAX_NO_PROGRESS_RUNS)
        .await
        .map_err(internal)?;
    let threshold = given
        .and_then(|given| u32::try_from(given).ok())
        .unwrap_or(guards.no_progress_runs);
    let counted = usize::try_from(threshold).unwrap_or(usize::MAX);
    if recent.len() < counted || recent.iter().take(counted).any(|progress| *progress) {
        return Ok(false);
    }
    let row = tenant
        .insert_hold(&NewHold {
            id: HoldId::new().uuid(),
            scope_type: HoldScope::Issue.as_str(),
            scope_id: run.issue_id,
            reason: HoldReason::NoProgress.as_str(),
            note: Some(&format!("{threshold} runs in a row changed nothing.")),
            set_by_member_id: None,
            set_by_team_id: None,
        })
        .await
        .map_err(internal)?;
    notifications::issue_held(tenant, changes, run, &row).await?;
    changes.push(Hold::from_row(row)?.change(ChangeKind::Created)?);
    notice(
        tenant,
        run,
        "warning",
        "no_progress",
        &format!(
            "The issue is held: its last {threshold} runs changed nothing. Release the hold to \
             resume it, optionally with a higher count."
        ),
    )
    .await?;
    Ok(false)
}
