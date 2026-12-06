//! Staffing (architecture section 9.11, ORG-8 to ORG-15, TEAM-19): the hiring policies people
//! set at organization, project, and team scope, hire requests a managing team drafts for a
//! child entry of its template, and dismissal and keeping of teams hired on demand. Submitting a
//! hire instantiates the child's template, so it joins once templates do (WP-24).

use std::collections::BTreeSet;

use gremlet_core::id::WorkerId;
use gremlet_core::id::{
    ApprovalId, AskId, BudgetId, HireRequestId, HiringPolicyId, IssueId, MemberId, OrganizationId,
    ProjectId, TeamId,
};
use gremlet_core::model::{
    AgentKind, ApprovalState, AskKind, BudgetMetric, BudgetPeriod, ChildProject, Gate, HireState,
    HiresPeriod, HiringMode, HiringScope, RunBlockedReason, TeamOrigin,
};
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, ErrorCode, Result};
use gremlet_db::{
    ApprovalRow, HireRequestRow, HiringPolicyRow, NewBudget, NewHireRequest, NewHiringPolicy,
    PlacementRunRow, TeamFilter, TeamRow,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use time::OffsetDateTime;
use uuid::Uuid;

use super::issue::find_row;
use super::orchestration::visible_team;
use super::structure::{managers_only, patch, sight};
use super::team::{Team, record_revision};
use super::worker::MEMBERS_ONLY;
use crate::budgets;
use crate::operation::{
    Audience, Capability, Change, ChangeKind, Cx, Decision, Effect, Exposure, HttpBinding,
    Operation, OperationDef,
};
use crate::orchestration::{Placement, release_outlived_pauses};
use crate::platform::internal;
use gremlet_db::Sight;

/// How long a team hired on demand may have nothing to do before it is dismissed, when no
/// policy sets it (D62).
pub const DEFAULT_IDLE_DISMISS_SECONDS: u32 = 86_400;

/// The largest budget one hire may carve, by metric. A metric left out has no maximum here.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HireBudgetCap {
    /// Tokens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<f64>,
    /// Run time, in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_seconds: Option<f64>,
    /// Runs started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runs: Option<f64>,
    /// US dollars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<f64>,
}

impl HireBudgetCap {
    fn get(&self, metric: BudgetMetric) -> Option<f64> {
        match metric {
            BudgetMetric::Tokens => self.tokens,
            BudgetMetric::RunSeconds => self.run_seconds,
            BudgetMetric::Runs => self.runs,
            BudgetMetric::Cost => self.cost,
        }
    }
}

/// The hiring limits of one scope (ORG-13). Every limit is optional: one left out is not set
/// here, and the broader scopes decide it. A hire must hold under every policy that sets a
/// limit, so a narrower scope can only tighten.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct HiringPolicy {
    /// The policy's identifier.
    pub id: HiringPolicyId,
    /// Where it applies.
    pub scope: HiringScope,
    /// The organization, project, or team it applies to.
    pub scope_id: String,
    /// What a managing team may do about hiring. Organization and team scope only.
    pub mode: Option<HiringMode>,
    /// Whether teams may be hired into the project. Project scope only.
    pub accepts_hires: Option<bool>,
    /// The most live teams hired on demand: in the organization, in the project, or below the
    /// team.
    pub max_on_demand_teams: Option<u32>,
    /// How many levels below the top of the org chart a hired team may sit, 1 to 16.
    pub max_depth: Option<u32>,
    /// The most hires in a period, counted with `hires_period`.
    pub max_hires_per_period: Option<u32>,
    /// The period `max_hires_per_period` counts.
    pub hires_period: Option<HiresPeriod>,
    /// The largest budget one hire may carve, by metric.
    pub max_budget_per_hire: Option<HireBudgetCap>,
    /// Who decides a hire that waits for approval. Null: the issue's responsible member.
    pub approver_member_id: Option<MemberId>,
    /// How long a team hired on demand may have nothing to do before it is dismissed, in
    /// seconds. Organization and team scope only.
    pub idle_dismiss_after_seconds: Option<u32>,
    /// Who set it last.
    pub updated_by_member_id: Option<MemberId>,
    /// When it last changed.
    pub updated_at: Timestamp,
}

fn count(value: Option<i32>) -> Option<u32> {
    value.and_then(|value| u32::try_from(value).ok())
}

fn scope_text(scope: HiringScope, id: Uuid) -> String {
    match scope {
        HiringScope::Organization => OrganizationId::from_uuid(id).to_string(),
        HiringScope::Project => ProjectId::from_uuid(id).to_string(),
        HiringScope::Team => TeamId::from_uuid(id).to_string(),
    }
}

impl HiringPolicy {
    fn from_row(row: HiringPolicyRow) -> Result<Self> {
        let scope: HiringScope = row.scope_type.parse().map_err(internal)?;
        Ok(Self {
            id: HiringPolicyId::from_uuid(row.id),
            scope,
            scope_id: scope_text(scope, row.scope_id),
            mode: row
                .mode
                .map(|mode| mode.parse())
                .transpose()
                .map_err(internal)?,
            accepts_hires: row.accepts_hires,
            max_on_demand_teams: count(row.max_on_demand_teams),
            max_depth: count(row.max_depth),
            max_hires_per_period: count(row.max_hires_per_period),
            hires_period: row
                .hires_period
                .map(|period| period.parse())
                .transpose()
                .map_err(internal)?,
            max_budget_per_hire: row
                .max_budget_per_hire
                .map(serde_json::from_value)
                .transpose()
                .map_err(internal)?,
            approver_member_id: row.approver_member_id.map(MemberId::from_uuid),
            idle_dismiss_after_seconds: count(row.idle_dismiss_after_seconds),
            updated_by_member_id: row.updated_by_member_id.map(MemberId::from_uuid),
            updated_at: row.updated_at.into(),
        })
    }

    fn source(&self) -> HiringPolicySource {
        HiringPolicySource {
            scope: self.scope,
            scope_id: self.scope_id.clone(),
        }
    }
}

/// Which scope an input names: a team, a project, or neither for the organization.
fn hiring_scope(project_id: Option<ProjectId>, team_id: Option<TeamId>) -> Result<HiringScope> {
    match (project_id, team_id) {
        (None, None) => Ok(HiringScope::Organization),
        (Some(_), None) => Ok(HiringScope::Project),
        (None, Some(_)) => Ok(HiringScope::Team),
        (Some(_), Some(_)) => Err(Error::invalid_input(
            "name at most one of project_id and team_id",
        )),
    }
}

async fn visible_project(cx: &mut Cx, id: ProjectId) -> Result<Uuid> {
    let sight = &super::structure::sight(cx);
    Ok(cx
        .tenant()
        .get_project(id.uuid(), sight)
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::not_found("no project has this id"))?
        .id)
}

/// Which policies to list.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HiringPolicyListInput {
    /// Only the policy of this project.
    pub project_id: Option<ProjectId>,
    /// Only the policy of this team.
    pub team_id: Option<TeamId>,
}

/// Hiring policies.
#[derive(Debug, Serialize, JsonSchema)]
pub struct HiringPolicyListing {
    /// The organization's first, then the projects', then the teams'.
    pub items: Vec<HiringPolicy>,
}

pub struct HiringPolicyList;

impl Operation for HiringPolicyList {
    type Input = HiringPolicyListInput;
    type Output = HiringPolicyListing;

    const DEF: OperationDef = OperationDef {
        name: "hiring_policy.list",
        summary: "List hiring policies",
        description: "Lists the hiring policies set in the organization, or the one of a project or \
            a team. A scope with no policy has none in the list; the broader scopes decide for it.",
        http: HttpBinding::get("/v1/hiring-policies"),
        capability: Capability::Teams,
        effect: Effect::Read,
        exposure: MEMBERS_ONLY,
        example: r#"{"team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let scope = hiring_scope(input.project_id, input.team_id)?;
        let filter = match (input.project_id, input.team_id) {
            (Some(project), _) => Some((scope.as_str(), visible_project(cx, project).await?)),
            (_, Some(team)) => Some((scope.as_str(), visible_team(cx, team).await?.id)),
            _ => None,
        };
        let rows = cx
            .tenant()
            .hiring_policies(filter)
            .await
            .map_err(internal)?;
        Ok(HiringPolicyListing {
            items: rows
                .into_iter()
                .map(HiringPolicy::from_row)
                .collect::<Result<_>>()?,
        })
    }
}

/// The whole policy of one scope. A limit left out or null is not set there.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HiringPolicySetInput {
    /// Set the policy of this project.
    pub project_id: Option<ProjectId>,
    /// Set the policy of this team: it binds the team and every team below it.
    pub team_id: Option<TeamId>,
    /// What a managing team may do about hiring. Organization and team scope only.
    pub mode: Option<HiringMode>,
    /// Whether teams may be hired into the project. Project scope only.
    pub accepts_hires: Option<bool>,
    /// The most live teams hired on demand in the scope.
    pub max_on_demand_teams: Option<u32>,
    /// How many levels below the top of the org chart a hired team may sit, 1 to 16.
    pub max_depth: Option<u32>,
    /// The most hires in a period; needs `hires_period`.
    pub max_hires_per_period: Option<u32>,
    /// The period `max_hires_per_period` counts.
    pub hires_period: Option<HiresPeriod>,
    /// The largest budget one hire may carve, by metric.
    pub max_budget_per_hire: Option<HireBudgetCap>,
    /// Who decides a hire that waits for approval.
    pub approver_member_id: Option<MemberId>,
    /// Seconds a team hired on demand may have nothing to do before it is dismissed.
    /// Organization and team scope only.
    pub idle_dismiss_after_seconds: Option<u32>,
}

fn mode_rank(mode: HiringMode) -> u8 {
    match mode {
        HiringMode::Off => 0,
        HiringMode::Propose => 1,
        HiringMode::Automatic => 2,
    }
}

fn check_cap(cap: &HireBudgetCap) -> Result<()> {
    for metric in BudgetMetric::ALL {
        if let Some(value) = cap.get(*metric) {
            budgets::check_limit(value).map_err(|_| {
                Error::invalid_input(format!(
                    "max_budget_per_hire.{metric} must be a positive number"
                ))
            })?;
        }
    }
    Ok(())
}

/// Refuses a value looser than one a broader scope sets (ORG-13).
fn looser_than(input: &HiringPolicySetInput, broader: &HiringPolicy) -> Result<()> {
    let refuse = |field: &str, value: String, theirs: String| {
        Err(Error::invalid_input(format!(
            "policy_looser_than_parent: {field} {value} is looser than {theirs}, set on the {} {};              a narrower scope can only tighten",
            broader.scope, broader.scope_id
        )))
    };
    if let (Some(mine), Some(theirs)) = (input.mode, broader.mode)
        && mode_rank(mine) > mode_rank(theirs)
    {
        return refuse("mode", mine.to_string(), theirs.to_string());
    }
    let limits = [
        (
            "max_on_demand_teams",
            input.max_on_demand_teams,
            broader.max_on_demand_teams,
        ),
        ("max_depth", input.max_depth, broader.max_depth),
    ];
    for (field, mine, theirs) in limits {
        if let (Some(mine), Some(theirs)) = (mine, theirs)
            && mine > theirs
        {
            return refuse(field, mine.to_string(), theirs.to_string());
        }
    }
    if let (Some(mine), Some(theirs)) = (input.max_hires_per_period, broader.max_hires_per_period)
        && input.hires_period == broader.hires_period
        && mine > theirs
    {
        return refuse("max_hires_per_period", mine.to_string(), theirs.to_string());
    }
    if let (Some(mine), Some(theirs)) = (&input.max_budget_per_hire, &broader.max_budget_per_hire) {
        for metric in BudgetMetric::ALL {
            if let (Some(a), Some(b)) = (mine.get(*metric), theirs.get(*metric))
                && a > b
            {
                return refuse(
                    &format!("max_budget_per_hire.{metric}"),
                    a.to_string(),
                    b.to_string(),
                );
            }
        }
    }
    Ok(())
}

pub struct HiringPolicySet;

impl Operation for HiringPolicySet {
    type Input = HiringPolicySetInput;
    type Output = HiringPolicy;

    const DEF: OperationDef = OperationDef {
        name: "hiring_policy.set",
        summary: "Set a hiring policy",
        description: "Sets the whole hiring policy of the organization, a project, or a team: the \
            organization when no scope is named. A hire is checked against the organization's \
            policy, its project's, and those of the managing team and every team above it, and \
            must hold under each, so a narrower scope can only tighten. A value looser than one a \
            broader scope sets is refused with policy_looser_than_parent. Owners and admins set \
            policies; no team does.",
        http: HttpBinding::post("/v1/hiring-policies"),
        capability: Capability::Teams,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "mode": "propose", "max_on_demand_teams": 3}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(
            cx,
            Self::DEF.capability,
            "set hiring policies",
        ))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let scope = hiring_scope(input.project_id, input.team_id)?;
        if scope == HiringScope::Project
            && (input.mode.is_some() || input.idle_dismiss_after_seconds.is_some())
        {
            return Err(Error::invalid_input(
                "a project sets no mode or idle dismissal: the managing team's policy decides them",
            ));
        }
        if scope != HiringScope::Project && input.accepts_hires.is_some() {
            return Err(Error::invalid_input("accepts_hires is set on a project"));
        }
        if input
            .max_depth
            .is_some_and(|depth| !(1..=16).contains(&depth))
        {
            return Err(Error::invalid_input("max_depth is 1 to 16"));
        }
        if input.max_hires_per_period.is_some() != input.hires_period.is_some() {
            return Err(Error::invalid_input(
                "max_hires_per_period and hires_period are set together",
            ));
        }
        if input.idle_dismiss_after_seconds == Some(0) {
            return Err(Error::invalid_input(
                "idle_dismiss_after_seconds must be positive",
            ));
        }
        if let Some(cap) = &input.max_budget_per_hire {
            check_cap(cap)?;
        }
        let org = cx.principal().org_id().uuid();
        let (scope_id, broader) = match (input.project_id, input.team_id) {
            (Some(project), _) => {
                let id = visible_project(cx, project).await?;
                let broader = cx
                    .tenant()
                    .hiring_policies(Some((HiringScope::Organization.as_str(), org)))
                    .await
                    .map_err(internal)?;
                (id, broader)
            }
            (_, Some(team)) => {
                let row = visible_team(cx, team).await?;
                let broader = cx
                    .tenant()
                    .hiring_policies_for(row.id, row.project_id)
                    .await
                    .map_err(internal)?
                    .into_iter()
                    .filter(|policy| !(policy.scope_type == "team" && policy.scope_id == row.id))
                    .collect();
                (row.id, broader)
            }
            _ => (org, Vec::new()),
        };
        for policy in broader {
            looser_than(&input, &HiringPolicy::from_row(policy)?)?;
        }
        let to_i32 =
            |value: Option<u32>| value.map(|value| i32::try_from(value).unwrap_or(i32::MAX));
        let cap = input
            .max_budget_per_hire
            .as_ref()
            .map(serde_json::to_value)
            .transpose()
            .map_err(internal)?;
        if let Some(approver) = input.approver_member_id {
            super::team::require_member(cx, "approver_member_id", approver).await?;
        }
        let member = cx.principal().member_id().uuid();
        let row = cx
            .tenant()
            .set_hiring_policy(&NewHiringPolicy {
                id: HiringPolicyId::new().uuid(),
                scope_type: scope.as_str(),
                scope_id,
                mode: input.mode.map(HiringMode::as_str),
                accepts_hires: input.accepts_hires,
                max_on_demand_teams: to_i32(input.max_on_demand_teams),
                max_depth: to_i32(input.max_depth),
                max_hires_per_period: to_i32(input.max_hires_per_period),
                hires_period: input.hires_period.map(HiresPeriod::as_str),
                max_budget_per_hire: cap.as_ref(),
                approver_member_id: input.approver_member_id.map(MemberId::uuid),
                idle_dismiss_after_seconds: to_i32(input.idle_dismiss_after_seconds),
                updated_by_member_id: Some(member),
            })
            .await
            .map_err(internal)?;
        let policy = HiringPolicy::from_row(row)?;
        cx.changed(Change::new(
            "hiring_policy",
            policy.id.uuid(),
            ChangeKind::Updated,
            format!("{} {} hiring policy", policy.scope, policy.scope_id),
            &policy,
            Audience::within(policy.scope.as_str(), &policy.scope_id),
        )?);
        Ok(policy)
    }
}

/// The scope a policy value comes from.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct HiringPolicySource {
    /// Where the policy applies.
    pub scope: HiringScope,
    /// The organization, project, or team.
    pub scope_id: String,
}

/// One limit as it binds a team: the strictest value any policy sets, and where it is set.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct EffectiveLimit<T> {
    /// The value. Null: no policy sets it, so there is no limit.
    pub value: Option<T>,
    /// The policy it comes from. Null for a default or no limit.
    pub source: Option<HiringPolicySource>,
}

impl<T> EffectiveLimit<T> {
    fn none() -> Self {
        Self {
            value: None,
            source: None,
        }
    }
}

/// A number of hires in a period.
#[derive(Debug, Clone, Copy, Serialize, JsonSchema)]
pub struct HireRate {
    /// The most hires.
    pub count: u32,
    /// The period they are counted over.
    pub period: HiresPeriod,
}

fn rate_per_day(rate: HireRate) -> f64 {
    let days = match rate.period {
        HiresPeriod::Day => 1.0,
        HiresPeriod::Week => 7.0,
        HiresPeriod::Month => 30.0,
    };
    f64::from(rate.count) / days
}

/// The largest budget one hire may carve, metric by metric.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct EffectiveBudgetCap {
    /// The most tokens one hire may carve.
    pub tokens: EffectiveLimit<f64>,
    /// The most run time, in seconds, one hire may carve.
    pub run_seconds: EffectiveLimit<f64>,
    /// The most runs one hire may carve.
    pub runs: EffectiveLimit<f64>,
    /// The most US dollars one hire may carve.
    pub cost: EffectiveLimit<f64>,
}

impl EffectiveBudgetCap {
    fn get_mut(&mut self, metric: BudgetMetric) -> &mut EffectiveLimit<f64> {
        match metric {
            BudgetMetric::Tokens => &mut self.tokens,
            BudgetMetric::RunSeconds => &mut self.run_seconds,
            BudgetMetric::Runs => &mut self.runs,
            BudgetMetric::Cost => &mut self.cost,
        }
    }
}

/// What a team's hires are counted at now.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct HiringCounts {
    /// Live teams hired on demand below the team.
    pub on_demand_teams: i64,
    /// Hires by the team and the teams below it in the effective period; null without one.
    pub hires_in_period: Option<i64>,
    /// How far below the top of the org chart the team sits: 0 at the top.
    pub depth: i32,
}

/// The hiring limits that bind a managing team, each with its source.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct EffectiveHiringPolicy {
    /// The managing team.
    pub team_id: TeamId,
    /// What the team may do about hiring. propose when no policy sets it.
    pub mode: EffectiveLimit<HiringMode>,
    /// Whether the team's project takes hires. true when its policy does not say.
    pub accepts_hires: EffectiveLimit<bool>,
    /// The most live teams hired on demand below the team.
    pub max_on_demand_teams: EffectiveLimit<u32>,
    /// How many levels below the top of the org chart a hired team may sit.
    pub max_depth: EffectiveLimit<u32>,
    /// The strictest rate of hires any policy sets.
    pub max_hires_per_period: EffectiveLimit<HireRate>,
    /// The largest budget one hire may carve, by metric.
    pub max_budget_per_hire: EffectiveBudgetCap,
    /// Who decides a hire that waits for approval: the nearest policy that names someone.
    /// Null: the issue's responsible member.
    pub approver_member_id: EffectiveLimit<MemberId>,
    /// Seconds a team the team hires may have nothing to do before it is dismissed: the
    /// nearest policy that sets it, else a day.
    pub idle_dismiss_after_seconds: EffectiveLimit<u32>,
    /// The counts the limits are checked against.
    pub counts: HiringCounts,
}

fn stricter<T: Copy>(
    current: &mut EffectiveLimit<T>,
    value: Option<T>,
    source: &HiringPolicySource,
    tighter: impl Fn(T, T) -> bool,
) {
    let Some(value) = value else { return };
    if current.value.is_none_or(|held| tighter(value, held)) {
        current.value = Some(value);
        current.source = Some(source.clone());
    }
}

/// Resolves the policies that bind a managing team: the organization's, its project's, its own
/// and every team's above it.
pub(crate) async fn effective_policy(cx: &mut Cx, team: &TeamRow) -> Result<EffectiveHiringPolicy> {
    let rows = cx
        .tenant()
        .hiring_policies_for(team.id, team.project_id)
        .await
        .map_err(internal)?;
    let mut effective = EffectiveHiringPolicy {
        team_id: TeamId::from_uuid(team.id),
        mode: EffectiveLimit::none(),
        accepts_hires: EffectiveLimit::none(),
        max_on_demand_teams: EffectiveLimit::none(),
        max_depth: EffectiveLimit::none(),
        max_hires_per_period: EffectiveLimit::none(),
        max_budget_per_hire: EffectiveBudgetCap {
            tokens: EffectiveLimit::none(),
            run_seconds: EffectiveLimit::none(),
            runs: EffectiveLimit::none(),
            cost: EffectiveLimit::none(),
        },
        approver_member_id: EffectiveLimit::none(),
        idle_dismiss_after_seconds: EffectiveLimit::none(),
        counts: HiringCounts {
            on_demand_teams: 0,
            hires_in_period: None,
            depth: 0,
        },
    };
    for row in rows {
        let policy = HiringPolicy::from_row(row)?;
        let source = policy.source();
        stricter(&mut effective.mode, policy.mode, &source, |a, b| {
            mode_rank(a) < mode_rank(b)
        });
        stricter(
            &mut effective.accepts_hires,
            policy.accepts_hires,
            &source,
            |a, b| !a && b,
        );
        stricter(
            &mut effective.max_on_demand_teams,
            policy.max_on_demand_teams,
            &source,
            |a, b| a < b,
        );
        stricter(
            &mut effective.max_depth,
            policy.max_depth,
            &source,
            |a, b| a < b,
        );
        let rate = policy
            .max_hires_per_period
            .zip(policy.hires_period)
            .map(|(count, period)| HireRate { count, period });
        stricter(
            &mut effective.max_hires_per_period,
            rate,
            &source,
            |a, b| rate_per_day(a) < rate_per_day(b),
        );
        if let Some(cap) = &policy.max_budget_per_hire {
            for metric in BudgetMetric::ALL {
                stricter(
                    effective.max_budget_per_hire.get_mut(*metric),
                    cap.get(*metric),
                    &source,
                    |a, b| a < b,
                );
            }
        }
        stricter(
            &mut effective.approver_member_id,
            policy.approver_member_id,
            &source,
            |_, _| false,
        );
        stricter(
            &mut effective.idle_dismiss_after_seconds,
            policy.idle_dismiss_after_seconds,
            &source,
            |_, _| false,
        );
    }
    if effective.mode.value.is_none() {
        effective.mode.value = Some(HiringMode::Propose);
    }
    if effective.accepts_hires.value.is_none() {
        effective.accepts_hires.value = Some(true);
    }
    if effective.idle_dismiss_after_seconds.value.is_none() {
        effective.idle_dismiss_after_seconds.value = Some(DEFAULT_IDLE_DISMISS_SECONDS);
    }
    let lineage = cx
        .tenant()
        .team_lineage_ids(team.id)
        .await
        .map_err(internal)?;
    effective.counts.depth = lineage.last().map_or(0, |(_, depth)| *depth);
    effective.counts.on_demand_teams = cx
        .tenant()
        .count_on_demand_teams("team", team.id)
        .await
        .map_err(internal)?;
    if let Some(rate) = effective.max_hires_per_period.value {
        let period = match rate.period {
            HiresPeriod::Day => BudgetPeriod::Day,
            HiresPeriod::Week => BudgetPeriod::Week,
            HiresPeriod::Month => BudgetPeriod::Month,
        };
        let since = budgets::period_start(period, OffsetDateTime::now_utc());
        effective.counts.hires_in_period = Some(
            cx.tenant()
                .count_hires_since("team", team.id, since)
                .await
                .map_err(internal)?,
        );
    }
    Ok(effective)
}

/// The team whose effective policy to resolve.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HiringPolicyEffectiveInput {
    /// The managing team.
    pub team_id: TeamId,
}

pub struct HiringPolicyEffective;

impl Operation for HiringPolicyEffective {
    type Input = HiringPolicyEffectiveInput;
    type Output = EffectiveHiringPolicy;

    const DEF: OperationDef = OperationDef {
        name: "hiring_policy.effective",
        summary: "Resolve a team's hiring limits",
        description: "Resolves the hiring limits that bind a managing team: for each, the strictest \
            value any policy above the team sets and where it is set, with the counts a hire is \
            checked against. A team reads its own limits before it drafts a hire.",
        http: HttpBinding::get("/v1/teams/{team_id}/hiring-policy"),
        capability: Capability::Staffing,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let team = visible_team(cx, input.team_id).await?;
        effective_policy(cx, &team).await
    }
}

/// A budget a hire carves for the new team.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HireBudget {
    /// What it counts.
    pub metric: BudgetMetric,
    /// The period its counter covers.
    pub period: BudgetPeriod,
    /// The limit, a positive number in the metric's unit.
    pub limit: f64,
}

/// A managing team's request to hire a child entry of its template (ORG-15).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct HireRequest {
    /// The request's identifier.
    pub id: HireRequestId,
    /// Where it stands.
    pub state: HireState,
    /// The team that hires: the new team reports to it.
    pub managing_team_id: TeamId,
    /// The child entry of the managing team's template the hire instantiates.
    pub child_key: String,
    /// The issue the hire is for. Its responsible member pays for the new team's runs.
    pub issue_id: Option<IssueId>,
    /// The budgets the hire carves for the new team.
    pub budgets: Vec<HireBudget>,
    /// The resolved result of the hire, stored at submit; the approval card renders it unchanged.
    pub preview: Option<Value>,
    /// Why it was refused: a code, a message, and what the code names.
    pub refusal: Option<Value>,
    /// The approval it waits for.
    pub approval_id: Option<ApprovalId>,
    /// The ask it waits for.
    pub ask_id: Option<AskId>,
    /// The team it made or brought back.
    pub created_team_id: Option<TeamId>,
    /// Whether it brought back a dismissed team.
    pub revived: bool,
    /// The person who drafted it, if a person did.
    pub requested_by_member_id: Option<MemberId>,
    /// The agent that drafted it, if a team did.
    pub requested_by_agent: Option<String>,
    /// When it was submitted.
    pub submitted_at: Option<Timestamp>,
    /// When it became ready, denied, or failed.
    pub decided_at: Option<Timestamp>,
    /// When it was drafted.
    pub created_at: Timestamp,
    /// When it last changed.
    pub updated_at: Timestamp,
}

impl HireRequest {
    fn from_row(row: HireRequestRow) -> Result<Self> {
        Ok(Self {
            id: HireRequestId::from_uuid(row.id),
            state: row.state.parse().map_err(internal)?,
            managing_team_id: TeamId::from_uuid(row.managing_team_id),
            child_key: row.child_key,
            issue_id: row.issue_id.map(IssueId::from_uuid),
            budgets: serde_json::from_value(row.budgets).map_err(internal)?,
            preview: row.preview,
            refusal: row.refusal,
            approval_id: row.approval_id.map(ApprovalId::from_uuid),
            ask_id: row.ask_id.map(AskId::from_uuid),
            created_team_id: row.created_team_id.map(TeamId::from_uuid),
            revived: row.revived,
            requested_by_member_id: row.requested_by_member_id.map(MemberId::from_uuid),
            requested_by_agent: row.requested_by_agent,
            submitted_at: row.submitted_at.map(Into::into),
            decided_at: row.decided_at.map(Into::into),
            created_at: row.created_at.into(),
            updated_at: row.updated_at.into(),
        })
    }

    /// The request as it stands: a pending one whose approval was rejected or expired is denied,
    /// and one whose approved hire failed has failed.
    async fn load(cx: &mut Cx, row: HireRequestRow) -> Result<Self> {
        let mut hire = Self::from_row(row)?;
        if hire.state == HireState::Pending
            && let Some(approval) = hire.approval_id
        {
            let row = cx
                .tenant()
                .get_approval(approval.uuid())
                .await
                .map_err(internal)?;
            let state = row.as_ref().map(|row| row.state.as_str());
            if state == Some(ApprovalState::Rejected.as_str()) {
                hire.state = HireState::Denied;
                hire.refusal = Some(refusal(
                    "approval_rejected",
                    row.and_then(|row| row.note)
                        .unwrap_or_else(|| "A person rejected the hire.".to_owned()),
                ));
            } else if state == Some(ApprovalState::Expired.as_str()) {
                hire.state = HireState::Denied;
                hire.refusal = Some(refusal(
                    "approval_expired",
                    "Nobody decided the hire before its approval expired.",
                ));
            } else if state == Some(ApprovalState::Failed.as_str()) {
                hire.state = HireState::Failed;
            }
        }
        Ok(hire)
    }

    fn changed(&self, cx: &mut Cx, kind: ChangeKind) -> Result<()> {
        cx.changed(Change::new(
            "hire_request",
            self.id.uuid(),
            kind,
            format!("hire {} ({})", self.child_key, self.state),
            self,
            Audience::team(self.managing_team_id),
        )?);
        Ok(())
    }
}

/// The hire request an approval stores the call of, and its child entry.
pub(crate) async fn hire_of(
    cx: &mut Cx,
    approval: &ApprovalRow,
) -> Result<Option<(HireRequestId, String)>> {
    if approval.operation != HireExecute::DEF.name {
        return Ok(None);
    }
    let Some(id) = approval
        .arguments
        .get("hire_request_id")
        .and_then(Value::as_str)
        .and_then(|id| id.parse::<HireRequestId>().ok())
    else {
        return Ok(None);
    };
    Ok(cx
        .tenant()
        .hire_request(id.uuid())
        .await
        .map_err(internal)?
        .map(|row| (id, row.child_key)))
}

/// A person may act on hires as an owner or admin; a team only as the managing team.
fn hire_writer(cx: &Cx) -> Decision {
    if cx.principal().team().is_some() {
        Decision::Allow
    } else {
        managers_only(cx, Capability::Staffing, "draft and withdraw hires")
    }
}

/// The managing team a hire names: a team caller's own, or the one a person names.
async fn managing_team(cx: &mut Cx, team_id: Option<TeamId>) -> Result<TeamRow> {
    let own = cx.principal().team().map(|caller| caller.team_id);
    let id = match (own, team_id) {
        (Some(own), Some(named)) if own != named => {
            return Err(Error::forbidden(
                "a team hires only for itself: the new team reports to the caller",
            ));
        }
        (Some(own), _) => own,
        (None, Some(named)) => named,
        (None, None) => return Err(Error::invalid_input("team_id names the managing team")),
    };
    let row = visible_team(cx, id).await?;
    if row.archived_at.is_some() {
        return Err(Error::conflict("an archived team hires no one"));
    }
    Ok(row)
}

fn check_child_key(key: &str) -> Result<()> {
    let valid = !key.is_empty()
        && key.len() <= 63
        && key
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && !key.starts_with('-');
    if valid {
        Ok(())
    } else {
        Err(Error::invalid_input(
            "child_key is the key of a child entry: lowercase letters, digits, and hyphens",
        ))
    }
}

/// Checks a hire's budgets: one per metric and period, each positive and within the strictest
/// per-hire maximum.
async fn check_hire_budgets(cx: &mut Cx, team: &TeamRow, items: &[HireBudget]) -> Result<Value> {
    for (index, item) in items.iter().enumerate() {
        budgets::check_limit(item.limit)?;
        if items[..index]
            .iter()
            .any(|other| other.metric == item.metric && other.period == item.period)
        {
            return Err(Error::invalid_input(format!(
                "budgets: one {} budget per period",
                item.metric
            )));
        }
    }
    let effective = effective_policy(cx, team).await?;
    let mut caps = effective.max_budget_per_hire;
    for item in items {
        let cap = caps.get_mut(item.metric);
        if let Some(max) = cap.value
            && item.limit > max
        {
            let source = cap
                .source
                .as_ref()
                .map(|source| format!("{} {}", source.scope, source.scope_id))
                .unwrap_or_default();
            return Err(Error::conflict(format!(
                "over_max_budget_per_hire: a {} budget of {} is above the {} one hire may carve, \
                 set on the {source}",
                item.metric, item.limit, max
            )));
        }
    }
    serde_json::to_value(items).map_err(internal)
}

/// A request the caller may see: any visible one for a person, one by the team or a team below
/// it for a team.
async fn visible_hire(cx: &mut Cx, id: HireRequestId, lock: bool) -> Result<HireRequestRow> {
    let not_found = || Error::not_found("no hire request has this id");
    let row = if lock {
        cx.tenant().lock_hire_request(id.uuid()).await
    } else {
        cx.tenant().hire_request(id.uuid()).await
    }
    .map_err(internal)?
    .ok_or_else(not_found)?;
    visible_team(cx, TeamId::from_uuid(row.managing_team_id))
        .await
        .map_err(|_| not_found())?;
    if let Some(caller) = cx.principal().team().map(|caller| caller.team_id.uuid()) {
        let lineage = cx
            .tenant()
            .team_lineage_ids(row.managing_team_id)
            .await
            .map_err(internal)?;
        if !lineage.iter().any(|(id, _)| *id == caller) {
            return Err(not_found());
        }
    }
    Ok(row)
}

/// A hire to draft.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HireDraftInput {
    /// The managing team. A team hires for itself and leaves it out; a person names it.
    pub team_id: Option<TeamId>,
    /// The child entry of the managing team's template to hire.
    pub child_key: String,
    /// The issue the hire is for: an id or a key.
    pub issue: Option<String>,
    /// The budgets to carve for the new team, one per metric and period.
    #[serde(default)]
    pub budgets: Vec<HireBudget>,
}

pub struct HireDraft;

impl Operation for HireDraft {
    type Input = HireDraftInput;
    type Output = HireRequest;

    const DEF: OperationDef = OperationDef {
        name: "hire.draft",
        summary: "Draft a hire",
        description: "Drafts a request to hire a child entry of the managing team's template, for \
            an issue, with the budgets to carve for the new team. Nothing is checked against the \
            hiring limits until it is submitted, except the largest budget one hire may carve. A \
            retry by the same caller for the same entry and issue returns the same request while \
            it is a draft or waits for a decision; once it is ready, denied, withdrawn, or \
            failed, the next draft is a new request.",
        http: HttpBinding::post("/v1/hires").created(),
        capability: Capability::Staffing,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "child_key": "development", "budgets": [{"metric": "run_seconds", "period": "week", "limit": 36000}]}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(hire_writer(cx))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let child_key = input.child_key.trim().to_owned();
        check_child_key(&child_key)?;
        let team = managing_team(cx, input.team_id).await?;
        let issue_id = match input.issue.as_deref() {
            Some(issue) => Some(find_row(cx, issue).await?.id),
            None => None,
        };
        let budgets = check_hire_budgets(cx, &team, &input.budgets).await?;
        let (member, agent, caller) = match cx.principal().team() {
            Some(caller) => (
                None,
                Some(caller.agent.clone()),
                format!("team:{}", caller.team_id),
            ),
            None => {
                let member = cx.principal().member_id();
                (Some(member.uuid()), None, format!("member:{member}"))
            }
        };
        let dedupe_key = format!(
            "{caller}|{}|{child_key}|{}",
            TeamId::from_uuid(team.id),
            issue_id
                .map(|id| IssueId::from_uuid(id).to_string())
                .unwrap_or_default()
        );
        let row = cx
            .tenant()
            .draft_hire(&NewHireRequest {
                id: HireRequestId::new().uuid(),
                managing_team_id: team.id,
                child_key: &child_key,
                issue_id,
                budgets: &budgets,
                dedupe_key: &dedupe_key,
                requested_by_member_id: member,
                requested_by_agent: agent.as_deref(),
            })
            .await
            .map_err(internal)?;
        let hire = HireRequest::from_row(row)?;
        hire.changed(cx, ChangeKind::Updated)?;
        Ok(hire)
    }
}

/// The draft to change.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HireUpdateInput {
    /// The request's identifier.
    pub hire_request_id: HireRequestId,
    /// The budgets to carve, replacing the draft's.
    pub budgets: Option<Vec<HireBudget>>,
    /// The issue the hire is for: an id or a key. Null: for no issue.
    #[serde(
        default,
        deserialize_with = "patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub issue: Option<Option<String>>,
}

pub struct HireUpdate;

impl Operation for HireUpdate {
    type Input = HireUpdateInput;
    type Output = HireRequest;

    const DEF: OperationDef = OperationDef {
        name: "hire.update",
        summary: "Change a hire draft",
        description: "Changes a draft's budgets or issue. A submitted request does not change; \
            withdraw it and draft another.",
        http: HttpBinding::post("/v1/hires/{hire_request_id}/update"),
        capability: Capability::Staffing,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"hire_request_id": "hire_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "budgets": [{"metric": "runs", "period": "day", "limit": 20}]}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(hire_writer(cx))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let row = visible_hire(cx, input.hire_request_id, true).await?;
        if let Some(caller) = cx.principal().team()
            && caller.team_id.uuid() != row.managing_team_id
        {
            return Err(Error::forbidden("only the managing team changes its hire"));
        }
        if row.state != HireState::Draft.as_str() {
            return Err(Error::conflict(format!(
                "this request is {}; only a draft changes",
                row.state
            )));
        }
        let team = visible_team(cx, TeamId::from_uuid(row.managing_team_id)).await?;
        let budgets = match input.budgets {
            Some(items) => check_hire_budgets(cx, &team, &items).await?,
            None => row.budgets.clone(),
        };
        let issue_id = match input.issue {
            Some(Some(issue)) => Some(find_row(cx, &issue).await?.id),
            Some(None) => None,
            None => row.issue_id,
        };
        cx.tenant()
            .update_hire_draft(row.id, issue_id, &budgets)
            .await
            .map_err(internal)?;
        let row = visible_hire(cx, input.hire_request_id, false).await?;
        let hire = HireRequest::from_row(row)?;
        hire.changed(cx, ChangeKind::Updated)?;
        Ok(hire)
    }
}

/// The request to withdraw.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HireWithdrawInput {
    /// The request's identifier.
    pub hire_request_id: HireRequestId,
}

pub struct HireWithdraw;

impl Operation for HireWithdraw {
    type Input = HireWithdrawInput;
    type Output = HireRequest;

    const DEF: OperationDef = OperationDef {
        name: "hire.withdraw",
        summary: "Withdraw a hire",
        description: "Withdraws a draft or a request still waiting for a person; a decided one \
            stays as it is. Withdrawing a withdrawn request changes nothing.",
        http: HttpBinding::post("/v1/hires/{hire_request_id}/withdraw"),
        capability: Capability::Staffing,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"hire_request_id": "hire_019ad6a0c3e47b2a9f1d5e8c4b7a6d31"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(hire_writer(cx))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let row = visible_hire(cx, input.hire_request_id, true).await?;
        if let Some(caller) = cx.principal().team()
            && caller.team_id.uuid() != row.managing_team_id
        {
            return Err(Error::forbidden(
                "only the managing team withdraws its hire",
            ));
        }
        let state: HireState = row.state.parse().map_err(internal)?;
        match state {
            HireState::Withdrawn => {
                let hire = HireRequest::from_row(row)?;
                hire.changed(cx, ChangeKind::Updated)?;
                return Ok(hire);
            }
            HireState::Draft | HireState::Pending => {}
            other => {
                return Err(Error::conflict(format!(
                    "this request is {other}; a decided request is not withdrawn"
                )));
            }
        }
        cx.tenant()
            .settle_hire(
                row.id,
                &gremlet_db::HireOutcome {
                    state: HireState::Withdrawn.as_str(),
                    preview: None,
                    refusal: None,
                    approval_id: None,
                    ask_id: None,
                    created_team_id: None,
                    revived: false,
                },
            )
            .await
            .map_err(internal)?;
        let row = visible_hire(cx, input.hire_request_id, false).await?;
        let hire = HireRequest::from_row(row)?;
        hire.changed(cx, ChangeKind::Updated)?;
        Ok(hire)
    }
}

/// The request to read.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HireGetInput {
    /// The request's identifier.
    pub hire_request_id: HireRequestId,
}

pub struct HireGet;

impl Operation for HireGet {
    type Input = HireGetInput;
    type Output = HireRequest;

    const DEF: OperationDef = OperationDef {
        name: "hire.get",
        summary: "Read a hire request",
        description: "Reads a hire request: its state, budgets, and, once submitted, its preview \
            or why it was refused. A team reads its own requests and those of the teams below it.",
        http: HttpBinding::get("/v1/hires/{hire_request_id}"),
        capability: Capability::Staffing,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"hire_request_id": "hire_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let row = visible_hire(cx, input.hire_request_id, false).await?;
        HireRequest::load(cx, row).await
    }
}

/// Which requests to list.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HireListInput {
    /// Only the requests of this managing team. A team lists its own by default.
    pub team_id: Option<TeamId>,
    /// Only requests in this state.
    pub state: Option<HireState>,
    /// How many, 1 to 200, the newest first. Defaults to 50.
    #[schemars(range(min = 1, max = 200))]
    pub limit: Option<u32>,
    /// The `next_cursor` of the previous page.
    pub cursor: Option<String>,
}

/// One page of hire requests, the newest first.
#[derive(Debug, Serialize, JsonSchema)]
pub struct HireListing {
    /// The newest first.
    pub items: Vec<HireRequest>,
    /// Pass as `cursor` to get the next page. Null on the last page.
    pub next_cursor: Option<String>,
}

pub struct HireList;

impl Operation for HireList {
    type Input = HireListInput;
    type Output = HireListing;

    const DEF: OperationDef = OperationDef {
        name: "hire.list",
        summary: "List hire requests",
        description: "Lists hire requests, the newest first: a managing team's, or every one the \
            caller can see. A team lists its own unless it names a team below it. Pages with \
            next_cursor.",
        http: HttpBinding::get("/v1/hires"),
        capability: Capability::Staffing,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "state": "pending"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let caller = cx.principal().team().map(|caller| caller.team_id);
        let team = match (caller, input.team_id) {
            (Some(own), Some(named)) if own != named => {
                if !cx
                    .tenant()
                    .subtree_allows(own.uuid(), named.uuid(), "issue.read")
                    .await
                    .map_err(internal)?
                {
                    return Err(Error::not_found("no team below this one has this id"));
                }
                Some(named)
            }
            (Some(own), _) => Some(own),
            (None, named) => named,
        };
        let team = match team {
            Some(team) => Some(visible_team(cx, team).await?.id),
            None => None,
        };
        let limit = i64::from(input.limit.unwrap_or(50).clamp(1, 200));
        let before = input
            .cursor
            .as_deref()
            .map(super::structure::decode_cursor::<HireRequestId>)
            .transpose()?;
        let mut rows = cx
            .tenant()
            .hire_requests(
                team,
                input.state.map(HireState::as_str),
                before.map(HireRequestId::uuid),
                limit + 1,
            )
            .await
            .map_err(internal)?;
        let more = rows.len() as i64 > limit;
        rows.truncate(limit as usize);
        let next_cursor = rows
            .last()
            .filter(|_| more)
            .map(|row| super::structure::encode_cursor(HireRequestId::from_uuid(row.id)));
        let sight = &super::structure::sight(cx);
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            let visible = team.is_some()
                || cx
                    .tenant()
                    .get_team(row.managing_team_id, sight)
                    .await
                    .map_err(internal)?
                    .is_some();
            if visible {
                items.push(HireRequest::load(cx, row).await?);
            }
        }
        Ok(HireListing { items, next_cursor })
    }
}

/// The team to dismiss.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TeamDismissInput {
    /// The team hired on demand to dismiss, with every team below it.
    pub team_id: TeamId,
}

/// What a dismissal ended.
#[derive(Debug, Serialize, JsonSchema)]
pub struct TeamDismissal {
    /// The team and every team below it, now dismissed.
    pub dismissed: Vec<TeamId>,
    /// Their carved budgets, ended, which returns them to what they were carved from.
    pub budgets_returned: Vec<BudgetId>,
}

pub struct TeamDismiss;

impl Operation for TeamDismiss {
    type Input = TeamDismissInput;
    type Output = TeamDismissal;

    const DEF: OperationDef = OperationDef {
        name: "team.dismiss",
        summary: "Dismiss a team hired on demand",
        description: "Dismisses a team hired on demand and every team below it: they are archived \
            with their agents, and their carved budgets return to what they were carved from. A \
            later hire of the same entry brings the team back with its memory. Refused with \
            team_busy while any of them has an open issue or a run, and with standing_below when \
            a standing team sits below it; both name what blocks it. A managing team dismisses \
            the teams below it; owners and admins dismiss any.",
        http: HttpBinding::post("/v1/teams/{team_id}/dismiss"),
        capability: Capability::Staffing,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d33"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        let Some(caller) = cx.principal().team().map(|caller| caller.team_id) else {
            return Ok(managers_only(cx, Self::DEF.capability, "dismiss teams"));
        };
        let allowed = cx
            .tenant()
            .subtree_allows(caller.uuid(), input.team_id.uuid(), "team.dismiss")
            .await
            .map_err(internal)?;
        Ok(if allowed {
            Decision::Allow
        } else {
            Decision::Deny("a team dismisses only teams hired on demand below it".to_owned())
        })
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let team = visible_team(cx, input.team_id).await?;
        dismiss(cx, &team).await
    }
}

/// Dismisses an on-demand team and every team below it (section 9.11): refused while any of
/// them is busy or a standing team sits below it.
async fn dismiss(cx: &mut Cx, team: &gremlet_db::TeamRow) -> Result<TeamDismissal> {
    if team.archived_at.is_some() {
        return Err(Error::conflict("this team is already archived"));
    }
    if team.origin != TeamOrigin::OnDemand.as_str() {
        return Err(Error::conflict(
            "a standing team is not dismissed; archive it with team.archive",
        ));
    }
    let subtree = cx.tenant().team_subtree(team.id).await.map_err(internal)?;
    let standing: Vec<String> = subtree
        .iter()
        .skip(1)
        .filter(|row| row.origin != TeamOrigin::OnDemand.as_str())
        .map(|row| format!("{} ({})", row.name, TeamId::from_uuid(row.id)))
        .collect();
    if !standing.is_empty() {
        return Err(Error::conflict(format!(
            "standing_below: standing teams sit below this one: {}",
            standing.join(", ")
        )));
    }
    let busy: Vec<String> = subtree
        .iter()
        .filter(|row| row.open_issues > 0 || row.active_runs > 0)
        .map(|row| {
            format!(
                "{} ({}): {} open issues, {} runs",
                row.name,
                TeamId::from_uuid(row.id),
                row.open_issues,
                row.active_runs
            )
        })
        .collect();
    if !busy.is_empty() {
        return Err(Error::conflict(format!("team_busy: {}", busy.join("; "))));
    }
    let ids: Vec<Uuid> = subtree.iter().map(|row| row.id).collect();
    cx.tenant().dismiss_teams(&ids).await.map_err(internal)?;
    let returned = cx
        .tenant()
        .return_carved_budgets(&ids)
        .await
        .map_err(internal)?;
    let member = cx.principal().member_id().uuid();
    let mut changes = Vec::new();
    for row in &returned {
        budgets::reconcile(
            cx.tenant(),
            &mut changes,
            row,
            Some(member),
            OffsetDateTime::now_utc(),
        )
        .await?;
    }
    release_outlived_pauses(cx.tenant(), &mut changes).await?;
    for change in changes {
        cx.changed(change);
    }
    for id in &ids {
        record_revision(cx, TeamId::from_uuid(*id)).await?;
    }
    Ok(TeamDismissal {
        dismissed: ids.into_iter().map(TeamId::from_uuid).collect(),
        budgets_returned: returned
            .into_iter()
            .map(|row| BudgetId::from_uuid(row.id))
            .collect(),
    })
}

/// Dismisses a team hired on demand once it has been idle for its managing team's
/// idle_dismiss_after (section 9.11, D62), the way team.dismiss does. Returns the audit summary
/// when it dismissed the team, and nothing when the time has not come or the team is busy.
pub(crate) async fn dismiss_if_idle(
    cx: &mut Cx,
    idle: &gremlet_db::IdleTeamRow,
) -> Result<Option<String>> {
    let Some(parent) = idle.parent_team_id else {
        return Ok(None);
    };
    let managing = visible_team(cx, TeamId::from_uuid(parent)).await?;
    let after = effective_policy(cx, &managing)
        .await?
        .idle_dismiss_after_seconds
        .value
        .unwrap_or(DEFAULT_IDLE_DISMISS_SECONDS);
    if idle.idle_since + time::Duration::seconds(i64::from(after)) > OffsetDateTime::now_utc() {
        return Ok(None);
    }
    let team = visible_team(cx, TeamId::from_uuid(idle.id)).await?;
    match dismiss(cx, &team).await {
        Ok(_) => {}
        Err(error) if error.code == ErrorCode::Conflict => return Ok(None),
        Err(error) => return Err(error),
    }
    let since = idle
        .idle_since
        .format(&time::format_description::well_known::Rfc3339)
        .map_err(internal)?;
    Ok(Some(format!(
        "team.dismiss {} ({}): idle since {since}, dismissed after {after} seconds",
        team.name,
        TeamId::from_uuid(team.id)
    )))
}

/// The team to keep.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TeamKeepInput {
    /// The team hired on demand to make standing.
    pub team_id: TeamId,
}

pub struct TeamKeep;

impl Operation for TeamKeep {
    type Input = TeamKeepInput;
    type Output = Team;

    const DEF: OperationDef = OperationDef {
        name: "team.keep",
        summary: "Keep a team hired on demand",
        description: "Makes a team hired on demand a standing one: it is no longer dismissed when \
            idle, and no managing team can dismiss it. Refused with above_range while its parent \
            has more teams of its template entry than the entry's maximum. Owners and admins keep \
            teams.",
        http: HttpBinding::post("/v1/teams/{team_id}/keep"),
        capability: Capability::Teams,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d34"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(cx, Self::DEF.capability, "keep teams"))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let team = visible_team(cx, input.team_id).await?;
        if let (Some(slot), Some(parent)) = (
            cx.tenant().team_slot(team.id).await.map_err(internal)?,
            team.parent_team_id,
        ) && slot.count > i64::from(slot.max_total)
        {
            let managing = visible_team(cx, TeamId::from_uuid(parent)).await?;
            return Err(Error::conflict(format!(
                "above_range: {} is above the top of its range. {} has {} {} teams and the range \
                 is up to {}. A team above the range is not kept: it stays hired on demand.",
                team.name, managing.name, slot.count, slot.key, slot.max_total
            )));
        }
        if !cx.tenant().keep_team(team.id).await.map_err(internal)? {
            return Err(Error::conflict(
                "only a team hired on demand that is not archived is kept",
            ));
        }
        record_revision(cx, input.team_id).await
    }
}

/// A limit a submitted hire was checked against.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct HireLimit {
    /// The limit: max_total, max_on_demand_teams, max_depth, or max_hires_per_period.
    pub name: String,
    /// Where it is set: entry, organization, project, or team.
    pub scope: String,
    /// The child entry's key, or the organization, project, or team.
    pub scope_id: String,
    /// The limit's value.
    pub limit: u32,
    /// What the hire would make the count.
    pub count: i64,
    /// Whether the hire goes past it.
    pub exceeded: bool,
}

/// A budget a submitted hire carves, with what it is carved from.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct CarvedBudget {
    /// What it counts.
    pub metric: BudgetMetric,
    /// The period its counter covers.
    pub period: BudgetPeriod,
    /// The limit.
    pub limit: f64,
    /// The subtree or project budget it is carved from.
    pub carved_from_budget_id: BudgetId,
}

/// What a submitted hire would do, stored on the request and shown on its approval card.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct HirePreview {
    /// The managing team the new team reports to.
    pub managing_team_id: TeamId,
    /// The child entry it fills.
    pub child_key: String,
    /// The child's template.
    pub template: String,
    /// The child's pinned version.
    pub version: u32,
    /// The managing team's effective mode when it was submitted.
    pub mode: HiringMode,
    /// A dismissed team the hire brings back instead of making a new one.
    pub revives_team_id: Option<TeamId>,
    /// The teams a new instantiation creates, every one hired on demand.
    pub instantiation: super::template::InstantiatePreview,
    /// The member who pays for the new team's runs: the issue's responsible member, else the
    /// managing team's.
    pub payer_member_id: MemberId,
    /// The budgets it carves.
    pub budgets: Vec<CarvedBudget>,
    /// Every limit it was checked against.
    pub limits: Vec<HireLimit>,
}

/// What submitting found.
enum Assessment {
    /// Refused: a code, a message, and what the code names.
    Refused(Value),
    /// Nothing could run the new team; why.
    NoCapacity(String),
    /// The entry is at its maximum and every child is busy, so the issue goes to the child with
    /// the shortest queue instead of a new team (ORG-9, TEAM-18).
    Queued {
        issue_id: Uuid,
        team_id: Uuid,
        name: String,
        queue: i64,
        max_total: u32,
    },
    /// It can go ahead, after a person's approval when that is needed.
    Ready {
        preview: Box<HirePreview>,
        child_id: Uuid,
        needs_approval: bool,
    },
}

fn refusal(code: &str, message: impl Into<String>) -> Value {
    serde_json::json!({ "code": code, "message": message.into() })
}

/// The code an error from a check starts with, when it is a refusal of the hire.
fn refusal_of(error: &Error) -> Option<Value> {
    let (code, _) = error.message.split_once(':')?;
    matches!(code, "budget_exceeds_parent" | "over_max_budget_per_hire")
        .then(|| refusal(code, error.message.clone()))
}

/// Why no worker could run the planned team for this payer, if none could: the scheduler's
/// predicate with a run that does not exist yet and the planned team's own models, reserving
/// nothing (section 9.11).
async fn capacity_gap(
    cx: &mut Cx,
    managing: &TeamRow,
    plan: &super::template::Plan,
    issue_id: Option<Uuid>,
    payer: Uuid,
) -> Result<Option<RunBlockedReason>> {
    let (Some((node, None)), Some(team)) = (plan.teams.first(), plan.preview.teams.first()) else {
        return Ok(None);
    };
    let project = managing.project_id;
    let default_pool = cx
        .tenant()
        .get_project(project, &Sight::all())
        .await
        .map_err(internal)?
        .and_then(|row| row.default_pool);
    let workers = cx
        .tenant()
        .placement_workers(project, node.harness.as_str())
        .await
        .map_err(internal)?;
    let ids: Vec<WorkerId> = workers.iter().map(|w| WorkerId::from_uuid(w.id)).collect();
    let lead_model = team
        .agents
        .iter()
        .find(|agent| agent.kind == AgentKind::Lead)
        .and_then(|agent| agent.model.as_deref());
    let models: Vec<String> = team
        .agents
        .iter()
        .filter_map(|agent| agent.model.clone())
        .collect();
    let credentials =
        crate::accounts::credentials_for(cx.tenant(), node.harness, lead_model, &models, &ids)
            .await?;
    let policies = super::workspace::placement_policies(
        cx.tenant(),
        ProjectId::from_uuid(project),
        TeamId::from_uuid(managing.id),
        &ids,
    )
    .await?
    .into_iter()
    .collect();
    let now = OffsetDateTime::now_utc();
    let placement = crate::scheduler::place(&crate::scheduler::PlacementInput {
        run: PlacementRunRow {
            id: Uuid::nil(),
            issue_id: issue_id.unwrap_or(Uuid::nil()),
            team_id: managing.id,
            project_id: project,
            responsible_member_id: payer,
            harness: node.harness.as_str().to_owned(),
            harness_version_pin: node.harness_version_pin.clone(),
            target_worker_id: team.target_worker_id.map(WorkerId::uuid),
            target_pool: team.target_pool.clone(),
            default_pool,
            queued_at: now,
            last_worker_id: None,
        },
        workers,
        credentials,
        policies,
        now,
    });
    Ok(match placement {
        Placement::Worker(_) => None,
        Placement::Blocked(
            RunBlockedReason::WorkerOffline
            | RunBlockedReason::Capacity
            | RunBlockedReason::DiskPressure
            | RunBlockedReason::WorkspaceLimit
            | RunBlockedReason::CheckoutBusy
            | RunBlockedReason::CheckoutDirty
            | RunBlockedReason::CheckoutUnfinished,
        ) => None,
        Placement::Blocked(reason) => Some(reason),
    })
}

/// The plan of a hired team under its managing team. The team takes the entry's key as its
/// slug, or the key with the next free number when a team of the project already has it, and
/// its template's name with that number beside it.
async fn hire_plan(
    cx: &mut Cx,
    managing: &TeamRow,
    template: &str,
    version: u32,
    project_id: Option<ProjectId>,
    key: &str,
) -> Result<super::template::Plan> {
    let base = super::template::root_name(cx, template, version).await?;
    let mut slugs = BTreeSet::new();
    let mut names = BTreeSet::new();
    if let Some(project) = project_id {
        let filter = TeamFilter {
            project_id: Some(project.uuid()),
            parent_team_id: None,
            include_archived: true,
            sight: sight(cx),
        };
        for team in cx
            .tenant()
            .list_teams(&filter, None, 1000)
            .await
            .map_err(internal)?
        {
            slugs.insert(team.slug);
            names.insert(team.name);
        }
    }
    let mut number = 1;
    loop {
        let slug = if number == 1 {
            key.to_owned()
        } else {
            format!("{key}-{number}")
        };
        let name = base
            .as_ref()
            .filter(|_| number > 1)
            .map(|base| format!("{base} {number}"));
        let named = name.clone().or_else(|| base.clone());
        let named = named.is_none_or(|named| !names.contains(&named));
        if !slugs.contains(&slug) && named {
            let planned = super::template::plan(
                cx,
                &super::template::TemplateInstantiatePreviewInput {
                    template: template.to_owned(),
                    version: Some(version),
                    project_id,
                    parent_team_id: Some(TeamId::from_uuid(managing.id)),
                    reports_to_member_id: None,
                    name,
                    slug: Some(slug),
                    responsible_member_id: Some(MemberId::from_uuid(
                        managing.responsible_member_id,
                    )),
                    target_worker_id: None,
                    target_pool: None,
                },
            )
            .await;
            match planned {
                Err(error)
                    if error.code == ErrorCode::Conflict
                        && error.message.contains("already has the slug")
                        && number < 100 =>
                {
                    number += 1;
                }
                other => return other,
            }
        } else if number < 100 {
            number += 1;
        } else {
            return Err(Error::conflict(format!(
                "the project has no free name or slug for a hire from {template}"
            )));
        }
    }
}

/// Runs the checks of hire.submit in order (section 9.11). With approved set, a limit that is
/// exceeded no longer needs approval: a person approved it.
async fn assess(cx: &mut Cx, row: &HireRequestRow, approved: bool) -> Result<Assessment> {
    let managing = visible_team(cx, TeamId::from_uuid(row.managing_team_id)).await?;
    if managing.archived_at.is_some() {
        return Ok(Assessment::Refused(refusal(
            "team_archived",
            "the managing team is archived",
        )));
    }
    let team = super::team::load_team(cx, TeamId::from_uuid(managing.id)).await?;
    let Some(link) = team.template else {
        return Ok(Assessment::Refused(refusal(
            "no_template",
            "the managing team was not made from a template, so it lists no child to hire",
        )));
    };
    let Some((child_id, entry)) =
        super::template::child_entry(cx, &link.template, link.version, &row.child_key).await?
    else {
        return Ok(Assessment::Refused(refusal(
            "no_child_entry",
            format!(
                "{}@{} lists no child entry {}",
                link.template, link.version, row.child_key
            ),
        )));
    };
    let effective = effective_policy(cx, &managing).await?;
    let mode = effective.mode.value.unwrap_or(HiringMode::Propose);
    if mode == HiringMode::Off {
        return Ok(Assessment::Refused(refusal(
            "staffing_off",
            "the managing team's hiring mode is off",
        )));
    }
    let inherits = entry.project == ChildProject::Inherit;
    if inherits && effective.accepts_hires.value == Some(false) {
        return Ok(Assessment::Refused(refusal(
            "project_closed",
            "the managing team's project takes no hires",
        )));
    }
    let children = cx
        .tenant()
        .entry_children(managing.id, child_id)
        .await
        .map_err(internal)?;
    if let Some(free) = children
        .iter()
        .find(|child| child.open_issues == 0 && child.active_runs == 0)
    {
        let id = TeamId::from_uuid(free.id);
        let mut refused = refusal(
            "free_team_exists",
            format!(
                "{} ({id}) fills this entry and is free: file the work to it",
                free.name
            ),
        );
        refused["team_id"] = serde_json::json!(id);
        return Ok(Assessment::Refused(refused));
    }
    // In automatic mode, at the entry's maximum with every child busy, the issue joins the queue
    // of the child with the shortest queue rather than waiting for a person to approve one team
    // too many (ORG-9, TEAM-18). Under propose a hire waits for a person wherever the limits
    // stand (ORG-8, ORG-15), a person's own hire is their decision, and a hire that names no
    // issue has no queue to join.
    if !approved
        && mode == HiringMode::Automatic
        && cx.principal().team().is_some()
        && children.len() >= entry.max_total as usize
        && let Some(issue) = row.issue_id
    {
        let row = find_row(cx, &IssueId::from_uuid(issue).to_string()).await?;
        let sight = sight(cx);
        let mut shortest: Option<&gremlet_db::SubtreeTeamRow> = None;
        for child in &children {
            let Some(team) = cx
                .tenant()
                .get_team(child.id, &sight)
                .await
                .map_err(internal)?
            else {
                continue;
            };
            if team.project_id == row.project_id
                && shortest.is_none_or(|best| child.open_issues < best.open_issues)
            {
                shortest = Some(child);
            }
        }
        if let Some(shortest) = shortest {
            return Ok(Assessment::Queued {
                issue_id: issue,
                team_id: shortest.id,
                name: shortest.name.clone(),
                queue: shortest.open_issues,
                max_total: entry.max_total,
            });
        }
    }
    let payer = match row.issue_id {
        Some(issue) => {
            find_row(cx, &IssueId::from_uuid(issue).to_string())
                .await?
                .responsible_member_id
        }
        None => managing.responsible_member_id,
    };
    let plan = hire_plan(
        cx,
        &managing,
        &entry.template,
        entry.version,
        inherits.then(|| ProjectId::from_uuid(managing.project_id)),
        &row.child_key,
    )
    .await?;
    if let Some(reason) = capacity_gap(cx, &managing, &plan, row.issue_id, payer).await? {
        if reason == RunBlockedReason::AccountLimited {
            return Ok(Assessment::Refused(refusal(
                "account_limited",
                format!(
                    "every credential for {} that could run the new team is inside a limit \
                     window; hire again after it resets",
                    plan.teams[0].0.harness
                ),
            )));
        }
        return Ok(Assessment::NoCapacity(format!(
            "staffing_capacity: the hire of {} ({}@{}) cannot run anywhere: {reason}. A worker \
             in the team's pool needs {} with a login or the organization's key for it.",
            row.child_key, entry.template, entry.version, plan.teams[0].0.harness
        )));
    }
    let mut limits = vec![HireLimit {
        name: "max_total".to_owned(),
        scope: "entry".to_owned(),
        scope_id: row.child_key.clone(),
        limit: entry.max_total,
        count: i64::try_from(children.len()).unwrap_or(i64::MAX) + 1,
        exceeded: children.len() >= entry.max_total as usize,
    }];
    let rows = cx
        .tenant()
        .hiring_policies_for(managing.id, managing.project_id)
        .await
        .map_err(internal)?;
    for policy_row in rows {
        let (scope_type, scope_uuid) = (policy_row.scope_type.clone(), policy_row.scope_id);
        let policy = HiringPolicy::from_row(policy_row)?;
        let mut check = |name: &str, limit: u32, count: i64| {
            limits.push(HireLimit {
                name: name.to_owned(),
                scope: scope_type.clone(),
                scope_id: policy.scope_id.clone(),
                limit,
                count,
                exceeded: count > i64::from(limit),
            });
        };
        if let Some(max) = policy.max_depth {
            check("max_depth", max, i64::from(effective.counts.depth) + 1);
        }
        if let Some(max) = policy.max_on_demand_teams {
            let count = cx
                .tenant()
                .count_on_demand_teams(&scope_type, scope_uuid)
                .await
                .map_err(internal)?;
            limits.push(HireLimit {
                name: "max_on_demand_teams".to_owned(),
                scope: scope_type.clone(),
                scope_id: policy.scope_id.clone(),
                limit: max,
                count: count + 1,
                exceeded: count + 1 > i64::from(max),
            });
        }
        if let (Some(max), Some(period)) = (policy.max_hires_per_period, policy.hires_period) {
            let period = match period {
                HiresPeriod::Day => BudgetPeriod::Day,
                HiresPeriod::Week => BudgetPeriod::Week,
                HiresPeriod::Month => BudgetPeriod::Month,
            };
            let since = budgets::period_start(period, OffsetDateTime::now_utc());
            let count = cx
                .tenant()
                .count_hires_since(&scope_type, scope_uuid, since)
                .await
                .map_err(internal)?;
            limits.push(HireLimit {
                name: "max_hires_per_period".to_owned(),
                scope: scope_type.clone(),
                scope_id: policy.scope_id.clone(),
                limit: max,
                count: count + 1,
                exceeded: count + 1 > i64::from(max),
            });
        }
    }
    let items: Vec<HireBudget> = serde_json::from_value(row.budgets.clone()).map_err(internal)?;
    let mut carved = Vec::with_capacity(items.len());
    if let Err(error) = check_hire_budgets(cx, &managing, &items).await {
        return refusal_of(&error).map(Assessment::Refused).ok_or(error);
    }
    for item in items {
        match super::usage::carve_below(
            cx,
            Some(managing.id),
            managing.project_id,
            (item.metric, item.period, item.limit),
            None,
        )
        .await
        {
            Ok(source) => carved.push(CarvedBudget {
                metric: item.metric,
                period: item.period,
                limit: item.limit,
                carved_from_budget_id: BudgetId::from_uuid(source),
            }),
            Err(error) => return refusal_of(&error).map(Assessment::Refused).ok_or(error),
        }
    }
    let revives = cx
        .tenant()
        .dismissed_team_for_entry(managing.id, child_id)
        .await
        .map_err(internal)?;
    let exceeded = limits.iter().any(|limit| limit.exceeded);
    Ok(Assessment::Ready {
        needs_approval: !approved && (mode == HiringMode::Propose || exceeded),
        child_id,
        preview: Box::new(HirePreview {
            managing_team_id: TeamId::from_uuid(managing.id),
            child_key: row.child_key.clone(),
            template: entry.template,
            version: entry.version,
            mode,
            revives_team_id: revives.map(TeamId::from_uuid),
            instantiation: plan.preview,
            payer_member_id: MemberId::from_uuid(payer),
            budgets: carved,
            limits,
        }),
    })
}

/// Makes or brings back the team a hire is for, carves its budgets, and marks the request ready.
async fn hire(
    cx: &mut Cx,
    row: &HireRequestRow,
    preview: &HirePreview,
    child_id: Uuid,
) -> Result<()> {
    let managing = row.managing_team_id;
    let hired_by_person = cx.principal().team().is_none();
    let (team_id, revived) = match preview.revives_team_id {
        Some(team) => {
            cx.tenant()
                .revive_team(team.uuid())
                .await
                .map_err(internal)?;
            if hired_by_person {
                cx.tenant().keep_team(team.uuid()).await.map_err(internal)?;
            }
            let version =
                super::template::version_id(cx, &preview.template, preview.version).await?;
            cx.tenant()
                .set_team_template_version(team.uuid(), version)
                .await
                .map_err(internal)?;
            (team, true)
        }
        None => {
            let managing_row = visible_team(cx, TeamId::from_uuid(managing)).await?;
            let project_id = preview
                .instantiation
                .teams
                .first()
                .and_then(|team| team.project.id);
            let plan = hire_plan(
                cx,
                &managing_row,
                &preview.template,
                preview.version,
                project_id,
                &preview.child_key,
            )
            .await?;
            let origin = if hired_by_person {
                TeamOrigin::Standing
            } else {
                TeamOrigin::OnDemand
            };
            let made = super::template::apply(cx, plan, origin, Some(child_id)).await?;
            let root = made
                .teams
                .first()
                .ok_or_else(|| Error::internal("a hire made no team"))?;
            (root.id, false)
        }
    };
    let member = cx.principal().member_id().uuid();
    for budget in &preview.budgets {
        cx.tenant()
            .set_budget(&NewBudget {
                id: BudgetId::new().uuid(),
                scope_type: "team",
                scope_id: team_id.uuid(),
                metric: budget.metric.as_str(),
                period: budget.period.as_str(),
                limit_value: budget.limit,
                thresholds: &budgets::DEFAULT_THRESHOLDS[..],
                set_by_member_id: Some(member),
                carved_from_budget_id: Some(budget.carved_from_budget_id.uuid()),
            })
            .await
            .map_err(internal)?;
    }
    cx.tenant()
        .link_team_hire(team_id.uuid(), row.id)
        .await
        .map_err(internal)?;
    record_revision(cx, team_id).await?;
    let stored = serde_json::to_value(preview).map_err(internal)?;
    cx.tenant()
        .settle_hire(
            row.id,
            &gremlet_db::HireOutcome {
                state: HireState::Ready.as_str(),
                preview: Some(&stored),
                refusal: None,
                approval_id: None,
                ask_id: None,
                created_team_id: Some(team_id.uuid()),
                revived,
            },
        )
        .await
        .map_err(internal)?;
    Ok(())
}

async fn settle_state(
    cx: &mut Cx,
    id: Uuid,
    state: HireState,
    preview: Option<&Value>,
    refused: Option<&Value>,
    approval_id: Option<Uuid>,
    ask_id: Option<Uuid>,
) -> Result<()> {
    cx.tenant()
        .settle_hire(
            id,
            &gremlet_db::HireOutcome {
                state: state.as_str(),
                preview,
                refusal: refused,
                approval_id,
                ask_id,
                created_team_id: None,
                revived: false,
            },
        )
        .await
        .map_err(internal)
}

/// The request to submit.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HireSubmitInput {
    /// The request's identifier.
    pub hire_request_id: HireRequestId,
}

pub struct HireSubmit;

impl Operation for HireSubmit {
    type Input = HireSubmitInput;
    type Output = HireRequest;

    const DEF: OperationDef = OperationDef {
        name: "hire.submit",
        summary: "Submit a hire",
        description: "Submits a draft, or a request whose capacity ask was answered, and runs the \
            hiring checks in order. It is refused (state denied, with the code in refusal) with \
            staffing_off, project_closed, free_team_exists naming the free team, \
            entry_at_maximum, which assigns the issue to the child with the shortest queue when \
            the entry is at its maximum and every child is busy, account_limited, \
            budget_exceeds_parent, or over_max_budget_per_hire. When no worker could run the new \
            team, it waits on an ask that names what is missing. Under the propose mode or past \
            any limit, a team's request waits for a person to approve the stored hire; otherwise \
            the team is made under the managing team with its carved budgets, hired on demand \
            when a team hires it and standing when a person does, or a dismissed team of the same \
            entry comes back with its memory. The preview shows what it makes, who pays, and \
            every limit with its count.",
        http: HttpBinding::post("/v1/hires/{hire_request_id}/submit"),
        capability: Capability::Staffing,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"hire_request_id": "hire_019ad6a0c3e47b2a9f1d5e8c4b7a6d32"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(hire_writer(cx))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let row = visible_hire(cx, input.hire_request_id, true).await?;
        let caller = cx.principal().team().cloned();
        if let Some(caller) = &caller
            && caller.team_id.uuid() != row.managing_team_id
        {
            return Err(Error::forbidden("only the managing team submits its hire"));
        }
        let resubmit = row.state == HireState::Pending.as_str()
            && row.ask_id.is_some()
            && row.approval_id.is_none();
        if row.state != HireState::Draft.as_str() && !resubmit {
            return Err(Error::conflict(format!(
                "this request is {}; only a draft, or one whose capacity ask was answered, is \
                 submitted",
                row.state
            )));
        }
        match assess(cx, &row, false).await? {
            Assessment::Refused(refused) => {
                settle_state(
                    cx,
                    row.id,
                    HireState::Denied,
                    None,
                    Some(&refused),
                    None,
                    None,
                )
                .await?;
            }
            Assessment::Queued {
                issue_id,
                team_id,
                name,
                queue,
                max_total,
            } => {
                cx.tenant()
                    .update_issue(
                        issue_id,
                        &gremlet_db::IssueChanges {
                            title: None,
                            description: None,
                            status: None,
                            priority: None,
                            assignee: Some((Some(team_id), None)),
                            parent_issue_id: None,
                            due_date: None,
                        },
                    )
                    .await
                    .map_err(internal)?;
                let team = TeamId::from_uuid(team_id);
                let refused = serde_json::json!({
                    "code": "entry_at_maximum",
                    "message": format!(
                        "the entry {} has its maximum of {} teams under this team and every one \
                         is busy: the issue went to {name} ({team}), whose queue is shortest \
                         ({queue} open issues)",
                        row.child_key, max_total,
                    ),
                    "team_id": team,
                });
                settle_state(
                    cx,
                    row.id,
                    HireState::Denied,
                    None,
                    Some(&refused),
                    None,
                    None,
                )
                .await?;
                super::issue::changed(cx, IssueId::from_uuid(issue_id), ChangeKind::Updated)
                    .await?;
            }
            Assessment::NoCapacity(message) => match &caller {
                Some(_) => {
                    let ask = super::guardrail::ask(
                        cx,
                        AskKind::ManualStep,
                        &message,
                        Vec::new(),
                        None,
                        None,
                        Some(format!("capacity for the hire of {}", row.child_key)),
                    )
                    .await?;
                    settle_state(
                        cx,
                        row.id,
                        HireState::Pending,
                        None,
                        None,
                        None,
                        Some(ask.id.uuid()),
                    )
                    .await?;
                }
                None => {
                    let refused = refusal("staffing_capacity", message);
                    settle_state(
                        cx,
                        row.id,
                        HireState::Denied,
                        None,
                        Some(&refused),
                        None,
                        None,
                    )
                    .await?;
                }
            },
            Assessment::Ready {
                preview,
                child_id,
                needs_approval,
            } => match &caller {
                Some(caller) if needs_approval => {
                    let stored = serde_json::to_value(&*preview).map_err(internal)?;
                    let managing =
                        visible_team(cx, TeamId::from_uuid(row.managing_team_id)).await?;
                    let approver = match effective_policy(cx, &managing)
                        .await?
                        .approver_member_id
                        .value
                    {
                        Some(approver)
                            if cx
                                .tenant()
                                .member_active(approver.uuid())
                                .await
                                .map_err(internal)?
                                == Some(true) =>
                        {
                            Some(approver)
                        }
                        _ => None,
                    };
                    let output = crate::guardrails::request_approval(
                        cx,
                        caller,
                        crate::guardrails::CallRequest {
                            def: HireExecute::DEF,
                            input: serde_json::json!({ "hire_request_id": input.hire_request_id }),
                            summary: Some(format!(
                                "Hire {} ({}@{}) on demand under this team",
                                preview.child_key, preview.template, preview.version
                            )),
                            gate: Some(Gate::Hire),
                            definition_hash: crate::Registry::standard()
                                .definition_hash(&HireExecute::DEF),
                            base: Some(stored.clone()),
                            approver,
                        },
                    )
                    .await?;
                    let approval: ApprovalId = output["approval_id"]
                        .as_str()
                        .and_then(|id| id.parse().ok())
                        .ok_or_else(|| Error::internal("an approval has no id"))?;
                    settle_state(
                        cx,
                        row.id,
                        HireState::Pending,
                        Some(&stored),
                        None,
                        Some(approval.uuid()),
                        None,
                    )
                    .await?;
                }
                _ => hire(cx, &row, &preview, child_id).await?,
            },
        }
        let row = visible_hire(cx, input.hire_request_id, false).await?;
        let hire = HireRequest::load(cx, row).await?;
        hire.changed(cx, ChangeKind::Updated)?;
        Ok(hire)
    }
}

/// The approved hire to carry out.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HireExecuteInput {
    /// The request's identifier.
    pub hire_request_id: HireRequestId,
}

pub struct HireExecute;

impl Operation for HireExecute {
    type Input = HireExecuteInput;
    type Output = HireRequest;

    const DEF: OperationDef = OperationDef {
        name: "hire.execute",
        summary: "Carry out an approved hire",
        description: "The call a hire's approval stores: it runs once, as the managing team, \
            when a person approves the request. It checks the hire again, except the limits the \
            person approved past, and makes or brings back the team.",
        http: HttpBinding::post("/v1/hires/{hire_request_id}/execute"),
        capability: Capability::Staffing,
        effect: Effect::Write,
        exposure: Exposure {
            api: false,
            mcp_remote: false,
            mcp_injected: false,
            cli: false,
        },
        example: r#"{"hire_request_id": "hire_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        let deny = || Decision::Deny("hire.execute runs only as an approved hire".to_owned());
        let Some(row) = cx
            .tenant()
            .hire_request(input.hire_request_id.uuid())
            .await
            .map_err(internal)?
        else {
            return Ok(deny());
        };
        let Some(approval) = row.approval_id else {
            return Ok(deny());
        };
        let approved = cx
            .tenant()
            .get_approval(approval)
            .await
            .map_err(internal)?
            .is_some_and(|approval| approval.state == ApprovalState::Approved.as_str());
        Ok(if approved && row.state == HireState::Pending.as_str() {
            Decision::Allow
        } else {
            deny()
        })
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let row = visible_hire(cx, input.hire_request_id, true).await?;
        match assess(cx, &row, true).await? {
            Assessment::Refused(refused) => {
                settle_state(
                    cx,
                    row.id,
                    HireState::Denied,
                    None,
                    Some(&refused),
                    None,
                    None,
                )
                .await?;
            }
            Assessment::NoCapacity(message) => {
                let refused = refusal("staffing_capacity", message);
                settle_state(
                    cx,
                    row.id,
                    HireState::Failed,
                    None,
                    Some(&refused),
                    None,
                    None,
                )
                .await?;
            }
            Assessment::Queued { .. } => {
                return Err(Error::internal(
                    "an approved hire reaches the queue check it already passed",
                ));
            }
            Assessment::Ready {
                preview, child_id, ..
            } => hire(cx, &row, &preview, child_id).await?,
        }
        let row = visible_hire(cx, input.hire_request_id, false).await?;
        let hire = HireRequest::load(cx, row).await?;
        hire.changed(cx, ChangeKind::Updated)?;
        Ok(hire)
    }
}
