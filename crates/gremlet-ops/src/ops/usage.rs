//! Usage and budget operations (GOV-1, GOV-2, AGT-9; architecture section 13): usage summed
//! by any dimension the ledger records, the budgets that stop a scope when it runs out, and the
//! organization's price table for the estimated cost. Every member may read usage, budgets,
//! and prices, usage by account only for the logins they may list; owners and admins set them. No team tool sets a budget, so a team never raises
//! one that applies to itself (section 9.5).

use std::collections::BTreeSet;

use gremlet_core::id::{
    AccountId, AgentId, BudgetId, IssueId, MemberId, ModelPriceId, OrganizationId,
    OrganizationKeyId, ProjectId, RunId, TeamId,
};
use gremlet_core::model::{BudgetMetric, BudgetPeriod, BudgetScope, UsageDimension};
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::{BudgetRow, ModelPriceRow, NewBudget, NewModelPrice, UsageFilter, UsageSumRow};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use super::issue::find_row;
use super::orchestration::visible_team;
use super::structure::{managers_only, sight};
use super::worker::MEMBERS_ONLY;
use super::worker_login::{readable_logins, sees_credentials};
use crate::budgets::{self, DEFAULT_THRESHOLDS};
use crate::operation::{
    Audience, Capability, Change, ChangeKind, Cx, Decision, Effect, HttpBinding, Operation,
    OperationDef,
};
use crate::platform::internal;
use gremlet_db::Sight;

/// A limit on what a scope may use in a period, with what it used in the current one.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Budget {
    /// The budget's identifier.
    pub id: BudgetId,
    /// What it limits.
    pub scope: BudgetScope,
    /// The organization, project, team, or issue it limits.
    pub scope_id: String,
    /// What it counts.
    pub metric: BudgetMetric,
    /// The period its counter covers.
    pub period: BudgetPeriod,
    /// The limit, in the metric's unit: tokens, seconds, runs, or US dollars.
    pub limit: f64,
    /// The percentages of the limit at which the people who can raise it are told.
    pub thresholds: Vec<i32>,
    /// What the scope used in the current period.
    pub used: f64,
    /// When the current period started, in UTC.
    pub period_start: Timestamp,
    /// Whether it is used up and holds its scope.
    pub held: bool,
    /// Who set it last.
    pub set_by_member_id: Option<MemberId>,
    /// When it was created.
    pub created_at: Timestamp,
    /// When its limit or thresholds last changed.
    pub updated_at: Timestamp,
    /// When it ended, if it did.
    pub archived_at: Option<Timestamp>,
    /// The budget it was carved from: a subtree ceiling above its team, or its project's
    /// budget. Null unless carved.
    pub carved_from_budget_id: Option<BudgetId>,
    /// The budgets in force carved from this one.
    pub carved: Carved,
}

/// The budgets carved from one budget.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Carved {
    /// How many are in force.
    pub count: i64,
    /// Their limits, summed; at most this budget's own limit.
    pub sum_of_limits: f64,
}

impl Budget {
    async fn load(cx: &mut Cx, row: BudgetRow) -> Result<Self> {
        let scope: BudgetScope = row.scope_type.parse().map_err(internal)?;
        let period: BudgetPeriod = row.period.parse().map_err(internal)?;
        let start = budgets::period_start(period, OffsetDateTime::now_utc());
        let used = cx
            .tenant()
            .budget_usage(row.id, start)
            .await
            .map_err(internal)?
            .used_value;
        let held = cx
            .tenant()
            .budget_hold(row.id)
            .await
            .map_err(internal)?
            .is_some();
        let (count, sum_of_limits) = cx
            .tenant()
            .carved_from(row.id, None)
            .await
            .map_err(internal)?;
        Ok(Self {
            id: BudgetId::from_uuid(row.id),
            scope,
            scope_id: match scope {
                BudgetScope::Organization => OrganizationId::from_uuid(row.scope_id).to_string(),
                BudgetScope::Project => ProjectId::from_uuid(row.scope_id).to_string(),
                BudgetScope::Team | BudgetScope::Subtree => {
                    TeamId::from_uuid(row.scope_id).to_string()
                }
                BudgetScope::Issue => IssueId::from_uuid(row.scope_id).to_string(),
            },
            metric: row.metric.parse().map_err(internal)?,
            period,
            limit: row.limit_value,
            thresholds: row.thresholds,
            used,
            period_start: start.into(),
            held,
            set_by_member_id: row.set_by_member_id.map(MemberId::from_uuid),
            created_at: row.created_at.into(),
            updated_at: row.updated_at.into(),
            archived_at: row.archived_at.map(Into::into),
            carved_from_budget_id: row.carved_from_budget_id.map(BudgetId::from_uuid),
            carved: Carved {
                count,
                sum_of_limits,
            },
        })
    }

    fn change(&self, kind: ChangeKind) -> Result<Change> {
        Change::new(
            "budget",
            self.id.uuid(),
            kind,
            format!("{} {} budget", self.scope, self.metric),
            self,
            Audience::within(self.scope.as_str(), &self.scope_id),
        )
    }
}

/// The scope a budget input names.
struct ScopeInput<'a> {
    issue: Option<&'a str>,
    team_id: Option<TeamId>,
    subtree_team_id: Option<TeamId>,
    project_id: Option<ProjectId>,
}

impl ScopeInput<'_> {
    fn named(&self) -> bool {
        self.issue.is_some()
            || self.team_id.is_some()
            || self.subtree_team_id.is_some()
            || self.project_id.is_some()
    }
}

/// Which scope an input names: exactly one of issue, team, subtree, and project, or none for
/// the organization.
fn scope_of(input: &ScopeInput<'_>) -> Result<BudgetScope> {
    match (
        input.issue.is_some(),
        input.team_id.is_some(),
        input.subtree_team_id.is_some(),
        input.project_id.is_some(),
    ) {
        (false, false, false, false) => Ok(BudgetScope::Organization),
        (true, false, false, false) => Ok(BudgetScope::Issue),
        (false, true, false, false) => Ok(BudgetScope::Team),
        (false, false, true, false) => Ok(BudgetScope::Subtree),
        (false, false, false, true) => Ok(BudgetScope::Project),
        _ => Err(Error::invalid_input(
            "name at most one of issue, team_id, subtree_team_id, and project_id",
        )),
    }
}

async fn scope_id(cx: &mut Cx, scope: BudgetScope, input: &ScopeInput<'_>) -> Result<Uuid> {
    Ok(
        match (
            scope,
            input.issue,
            input.team_id.or(input.subtree_team_id),
            input.project_id,
        ) {
            (BudgetScope::Issue, Some(issue), _, _) => find_row(cx, issue).await?.id,
            (BudgetScope::Team | BudgetScope::Subtree, _, Some(team), _) => {
                visible_team(cx, team).await?.id
            }
            (BudgetScope::Project, _, _, Some(project)) => {
                let sight = &sight(cx);
                cx.tenant()
                    .get_project(project.uuid(), sight)
                    .await
                    .map_err(internal)?
                    .ok_or_else(|| Error::not_found("no project has this id"))?
                    .id
            }
            _ => cx.principal().org_id().uuid(),
        },
    )
}

/// Finds the budget a team's budget is carved from and checks it has room (ORG-14): the
/// nearest subtree budget on a team above it, else its project's budget, of the same metric and
/// period. The source row stays locked until the call ends, so two carves take turns.
pub(crate) async fn carve(
    cx: &mut Cx,
    team_id: Uuid,
    metric: BudgetMetric,
    period: BudgetPeriod,
    limit: f64,
) -> Result<Uuid> {
    let team = cx
        .tenant()
        .get_team(team_id, &Sight::all())
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::not_found("no team has this id"))?;
    let existing = cx
        .tenant()
        .budgets(Some((BudgetScope::Team.as_str(), team_id)))
        .await
        .map_err(internal)?
        .into_iter()
        .find(|row| row.metric == metric.as_str() && row.period == period.as_str())
        .map(|row| row.id);
    carve_below(
        cx,
        team.parent_team_id,
        team.project_id,
        (metric, period, limit),
        existing,
    )
    .await
}

/// Finds the budget a team below `parent` in `project` carves from and checks it has room for
/// `limit` more, not counting the budget `except` that the carve replaces.
pub(crate) async fn carve_below(
    cx: &mut Cx,
    parent: Option<Uuid>,
    project: Uuid,
    (metric, period, limit): (BudgetMetric, BudgetPeriod, f64),
    except: Option<Uuid>,
) -> Result<Uuid> {
    let source = cx
        .tenant()
        .lock_carve_source(
            parent.unwrap_or(Uuid::nil()),
            project,
            metric.as_str(),
            period.as_str(),
        )
        .await
        .map_err(internal)?
        .ok_or_else(|| {
            Error::conflict(format!(
                "budget_exceeds_parent: there is no {metric} budget per {period} above this team \
                 to carve from: set one on a team above it, or on its project"
            ))
        })?;
    let (_, carved) = cx
        .tenant()
        .carved_from(source.id, except)
        .await
        .map_err(internal)?;
    if carved + limit > source.limit_value {
        return Err(Error::conflict(format!(
            "budget_exceeds_parent: {} is carved from budget {} already, and {limit} more would \
             pass its limit of {}",
            carved,
            BudgetId::from_uuid(source.id),
            source.limit_value
        )));
    }
    Ok(source.id)
}

/// The budget to set.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BudgetSetInput {
    /// Limit one issue: an id or a key.
    pub issue: Option<String>,
    /// Limit one team.
    pub team_id: Option<TeamId>,
    /// Limit a team and every team below it together: the ceiling the budgets of teams hired
    /// below it are carved from.
    pub subtree_team_id: Option<TeamId>,
    /// Limit every team of a project.
    pub project_id: Option<ProjectId>,
    /// With team_id: carve the budget from the nearest subtree budget above the team, else from
    /// its project's budget, of the same metric and period. Refused with budget_exceeds_parent
    /// when the budgets carved from it would sum above its limit.
    #[serde(default)]
    pub carve: bool,
    /// What to count.
    pub metric: BudgetMetric,
    /// The period the counter covers.
    pub period: BudgetPeriod,
    /// The limit, a positive number in the metric's unit: tokens, seconds, runs, or US dollars.
    pub limit: f64,
    /// The percentages of the limit, 1 to 100, at which the people who can raise it are told.
    /// Defaults to 50, 80, and 100.
    pub thresholds: Option<Vec<i32>>,
}

pub struct BudgetSet;

impl Operation for BudgetSet {
    type Input = BudgetSetInput;
    type Output = Budget;

    const DEF: OperationDef = OperationDef {
        name: "budget.set",
        summary: "Set a budget",
        description: "Sets the budget of the organization, a project, a team, or an issue for \
            one metric and period: the organization when no scope is named. A run counts against \
            every budget that covers it. A budget that is used up holds its scope, stops the \
            runs inside it (a run-count budget only keeps new ones from starting), and dispatches \
            nothing there until it is raised or its period ends; raising the limit above what \
            was used releases the hold and resumes each issue it stopped. Owners and admins set \
            budgets.",
        http: HttpBinding::post("/v1/budgets"),
        capability: Capability::Budgets,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"project_id": "prj_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "metric": "run_seconds", "period": "week", "limit": 72000}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(cx, Self::DEF.capability, "set budgets"))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let named = ScopeInput {
            issue: input.issue.as_deref(),
            team_id: input.team_id,
            subtree_team_id: input.subtree_team_id,
            project_id: input.project_id,
        };
        let scope = scope_of(&named)?;
        if input.carve && scope != BudgetScope::Team {
            return Err(Error::invalid_input("only a team's budget is carved"));
        }
        budgets::check_limit(input.limit)?;
        let mut thresholds = input
            .thresholds
            .unwrap_or_else(|| DEFAULT_THRESHOLDS.to_vec());
        thresholds.sort_unstable();
        thresholds.dedup();
        if thresholds.iter().any(|t| !(1..=100).contains(t)) {
            return Err(Error::invalid_input(
                "thresholds are percentages from 1 to 100",
            ));
        }
        let scope_id = scope_id(cx, scope, &named).await?;
        let carved_from_budget_id = if input.carve {
            Some(carve(cx, scope_id, input.metric, input.period, input.limit).await?)
        } else {
            None
        };
        let member = cx.principal().member_id().uuid();
        let row = cx
            .tenant()
            .set_budget(&NewBudget {
                id: BudgetId::new().uuid(),
                scope_type: scope.as_str(),
                scope_id,
                metric: input.metric.as_str(),
                period: input.period.as_str(),
                limit_value: input.limit,
                thresholds: &thresholds,
                set_by_member_id: Some(member),
                carved_from_budget_id,
            })
            .await
            .map_err(internal)?;
        let mut changes = Vec::new();
        budgets::reconcile(
            cx.tenant(),
            &mut changes,
            &row,
            Some(member),
            OffsetDateTime::now_utc(),
        )
        .await?;
        for change in changes {
            cx.changed(change);
        }
        let budget = Budget::load(cx, row).await?;
        cx.changed(budget.change(ChangeKind::Updated)?);
        Ok(budget)
    }
}

/// Which budgets to list.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BudgetListInput {
    /// Only the budgets of this issue: an id or a key.
    pub issue: Option<String>,
    /// Only the budgets of this team.
    pub team_id: Option<TeamId>,
    /// Only the subtree budgets of this team.
    pub subtree_team_id: Option<TeamId>,
    /// Only the budgets of this project.
    pub project_id: Option<ProjectId>,
}

/// Budgets in force.
#[derive(Debug, Serialize, JsonSchema)]
pub struct BudgetListing {
    /// The budgets.
    pub items: Vec<Budget>,
}

pub struct BudgetList;

impl Operation for BudgetList {
    type Input = BudgetListInput;
    type Output = BudgetListing;

    const DEF: OperationDef = OperationDef {
        name: "budget.list",
        summary: "List budgets",
        description: "Lists the budgets in force, or those of one issue, team, or project, each \
            with what its scope used in the current period and whether it holds the scope.",
        http: HttpBinding::get("/v1/budgets"),
        capability: Capability::Usage,
        effect: Effect::Read,
        exposure: MEMBERS_ONLY,
        example: "{}",
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let named = ScopeInput {
            issue: input.issue.as_deref(),
            team_id: input.team_id,
            subtree_team_id: input.subtree_team_id,
            project_id: input.project_id,
        };
        let scope = scope_of(&named)?;
        let filter = if named.named() {
            let id = scope_id(cx, scope, &named).await?;
            Some((scope.as_str(), id))
        } else {
            None
        };
        let rows = cx.tenant().budgets(filter).await.map_err(internal)?;
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            items.push(Budget::load(cx, row).await?);
        }
        Ok(BudgetListing { items })
    }
}

/// The budget to end.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BudgetArchiveInput {
    /// The budget's identifier.
    pub budget_id: BudgetId,
}

pub struct BudgetArchive;

impl Operation for BudgetArchive {
    type Input = BudgetArchiveInput;
    type Output = Budget;

    const DEF: OperationDef = OperationDef {
        name: "budget.archive",
        summary: "End a budget",
        description: "Ends a budget: it counts nothing more, and its hold, if it has one, is \
            released and the issues it stopped resume. Owners and admins end budgets.",
        http: HttpBinding::post("/v1/budgets/{budget_id}/archive"),
        capability: Capability::Budgets,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"budget_id": "bud_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(cx, Self::DEF.capability, "end budgets"))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let row = cx
            .tenant()
            .archive_budget(input.budget_id.uuid())
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::not_found("no budget in force has this id"))?;
        let member = cx.principal().member_id().uuid();
        let mut changes = Vec::new();
        budgets::reconcile(
            cx.tenant(),
            &mut changes,
            &row,
            Some(member),
            OffsetDateTime::now_utc(),
        )
        .await?;
        for change in changes {
            cx.changed(change);
        }
        let budget = Budget::load(cx, row).await?;
        cx.changed(budget.change(ChangeKind::Deleted)?);
        Ok(budget)
    }
}

/// A model's price per million tokens from a time on, for the estimated cost.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ModelPrice {
    /// The price's identifier.
    pub id: ModelPriceId,
    /// The provider, such as anthropic or openai.
    pub provider: String,
    /// The model as the harness reports it, without the provider.
    pub model: String,
    /// From when usage is priced with it.
    pub effective_from: Timestamp,
    /// US dollars per million input tokens.
    pub input_per_mtok: f64,
    /// US dollars per million cached input tokens.
    pub cached_input_per_mtok: f64,
    /// US dollars per million output tokens.
    pub output_per_mtok: f64,
    /// Who set it.
    pub set_by_member_id: Option<MemberId>,
}

impl ModelPrice {
    fn from_row(row: ModelPriceRow) -> Self {
        Self {
            id: ModelPriceId::from_uuid(row.id),
            provider: row.provider,
            model: row.model,
            effective_from: row.effective_from.into(),
            input_per_mtok: row.input_per_mtok,
            cached_input_per_mtok: row.cached_input_per_mtok,
            output_per_mtok: row.output_per_mtok,
            set_by_member_id: row.set_by_member_id.map(MemberId::from_uuid),
        }
    }
}

/// No input: the whole price table.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ModelPriceListInput {}

/// The organization's price table.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ModelPriceListing {
    /// By provider and model, newest first.
    pub items: Vec<ModelPrice>,
}

pub struct ModelPriceList;

impl Operation for ModelPriceList {
    type Input = ModelPriceListInput;
    type Output = ModelPriceListing;

    const DEF: OperationDef = OperationDef {
        name: "model_price.list",
        summary: "List the price table",
        description: "Lists the organization's model prices, by provider and model and newest \
            first. A usage report without a cost of its own is estimated with the price of its \
            provider and model in effect when it occurred; one with no such price is shown as \
            unpriced.",
        http: HttpBinding::get("/v1/model-prices"),
        capability: Capability::Usage,
        effect: Effect::Read,
        exposure: MEMBERS_ONLY,
        example: "{}",
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, _: Self::Input) -> Result<Self::Output> {
        let rows = cx.tenant().model_prices().await.map_err(internal)?;
        Ok(ModelPriceListing {
            items: rows.into_iter().map(ModelPrice::from_row).collect(),
        })
    }
}

/// The price to set.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ModelPriceSetInput {
    /// The provider, such as anthropic or openai.
    pub provider: String,
    /// The model as the harness reports it, without the provider.
    pub model: String,
    /// US dollars per million input tokens.
    pub input_per_mtok: f64,
    /// US dollars per million cached input tokens. Defaults to the input price.
    pub cached_input_per_mtok: Option<f64>,
    /// US dollars per million output tokens.
    pub output_per_mtok: f64,
    /// From when usage is priced with it. Defaults to now; usage recorded before keeps its
    /// estimate.
    pub effective_from: Option<Timestamp>,
}

pub struct ModelPriceSet;

impl Operation for ModelPriceSet {
    type Input = ModelPriceSetInput;
    type Output = ModelPrice;

    const DEF: OperationDef = OperationDef {
        name: "model_price.set",
        summary: "Set a model's price",
        description: "Sets the price per million tokens of a provider's model from a time on, \
            for the estimated cost of usage the harness does not price itself. A price set from \
            the same time replaces it. Owners and admins set prices.",
        http: HttpBinding::post("/v1/model-prices"),
        capability: Capability::Budgets,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"provider": "anthropic", "model": "claude-sonnet-4-5", "input_per_mtok": 3, "cached_input_per_mtok": 0.3, "output_per_mtok": 15}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(cx, Self::DEF.capability, "set model prices"))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let provider = input.provider.trim();
        let model = input.model.trim();
        if provider.is_empty() || model.is_empty() || provider.len() > 100 || model.len() > 200 {
            return Err(Error::invalid_input(
                "provider and model are required, up to 100 and 200 characters",
            ));
        }
        let cached = input.cached_input_per_mtok.unwrap_or(input.input_per_mtok);
        if [input.input_per_mtok, cached, input.output_per_mtok]
            .iter()
            .any(|price| !price.is_finite() || *price < 0.0)
        {
            return Err(Error::invalid_input("prices are numbers of 0 or more"));
        }
        let member = cx.principal().member_id().uuid();
        let row = cx
            .tenant()
            .set_model_price(&NewModelPrice {
                id: ModelPriceId::new().uuid(),
                provider,
                model,
                effective_from: input
                    .effective_from
                    .map_or_else(OffsetDateTime::now_utc, |at| at.0),
                input_per_mtok: input.input_per_mtok,
                cached_input_per_mtok: cached,
                output_per_mtok: input.output_per_mtok,
                set_by_member_id: Some(member),
            })
            .await
            .map_err(internal)?;
        let price = ModelPrice::from_row(row);
        cx.changed(Change::new(
            "model_price",
            price.id.uuid(),
            ChangeKind::Updated,
            format!("{}/{} price", price.provider, price.model),
            &price,
            Audience::organization(),
        )?);
        Ok(price)
    }
}

/// Which usage to sum, and by what.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UsageSummaryInput {
    /// What to group by. Defaults to organization: one total.
    pub group_by: Option<UsageDimension>,
    /// Only usage at or after this time.
    pub from: Option<Timestamp>,
    /// Only usage before this time.
    pub to: Option<Timestamp>,
    /// Only the usage of this project.
    pub project_id: Option<ProjectId>,
    /// Only the usage of this team.
    pub team_id: Option<TeamId>,
    /// Only the usage of this issue: an id or a key.
    pub issue: Option<String>,
    /// Only the usage of issues this member is responsible for.
    pub member_id: Option<MemberId>,
    /// Only the usage of this run.
    pub run_id: Option<RunId>,
    /// How many groups to return, 1 to 500, the largest by tokens first. Defaults to 100.
    #[schemars(range(min = 1, max = 500))]
    pub limit: Option<u32>,
}

/// Usage summed over one value of the dimension.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct UsageSum {
    /// The value: an identifier, a provider, or a model. Null where the usage names none, such
    /// as a report without a model.
    pub key: Option<String>,
    /// How many usage reports it sums.
    pub records: i64,
    /// Input tokens, not counting cached ones.
    pub input_tokens: i64,
    /// Input tokens read from the provider's cache.
    pub cached_input_tokens: i64,
    /// Output tokens.
    pub output_tokens: i64,
    /// Wall time of the attempts that ended, in milliseconds.
    pub duration_ms: i64,
    /// The cost the harnesses reported, in US dollars, where they did.
    pub cost_reported: Option<f64>,
    /// The cost estimated from the price table, in US dollars: for a subscription, what the
    /// usage would have cost on the API.
    pub cost_estimated: Option<f64>,
    /// Reports with tokens that have neither a reported cost nor a price.
    pub unpriced_records: i64,
}

/// Usage by the requested dimension. A run with no usage reports yet has no group: its usage is
/// unknown, not zero.
#[derive(Debug, Serialize, JsonSchema)]
pub struct UsageSummary {
    /// The dimension it groups by.
    pub group_by: UsageDimension,
    /// The groups, the largest by tokens first.
    pub items: Vec<UsageSum>,
}

fn usage_key(dimension: UsageDimension, key: Option<String>) -> Option<String> {
    let key = key?;
    let id = |raw: &str| raw.parse::<Uuid>().ok();
    let typed = match dimension {
        UsageDimension::Organization => id(&key).map(|u| OrganizationId::from_uuid(u).to_string()),
        UsageDimension::Project => id(&key).map(|u| ProjectId::from_uuid(u).to_string()),
        UsageDimension::Team => id(&key).map(|u| TeamId::from_uuid(u).to_string()),
        UsageDimension::Issue => id(&key).map(|u| IssueId::from_uuid(u).to_string()),
        UsageDimension::Run => id(&key).map(|u| RunId::from_uuid(u).to_string()),
        UsageDimension::Agent => id(&key).map(|u| AgentId::from_uuid(u).to_string()),
        UsageDimension::Member => id(&key).map(|u| MemberId::from_uuid(u).to_string()),
        UsageDimension::Account => match key.split_once(':') {
            Some(("account", raw)) => id(raw).map(|u| AccountId::from_uuid(u).to_string()),
            Some(("key", raw)) => id(raw).map(|u| OrganizationKeyId::from_uuid(u).to_string()),
            _ => None,
        },
        UsageDimension::Provider | UsageDimension::Model => Some(key.clone()),
    };
    Some(typed.unwrap_or(key))
}

fn add(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a + b),
        (a, b) => a.or(b),
    }
}

pub struct UsageSummaryGet;

impl Operation for UsageSummaryGet {
    type Input = UsageSummaryInput;
    type Output = UsageSummary;

    const DEF: OperationDef = OperationDef {
        name: "usage.summary",
        summary: "Sum usage",
        description: "Sums the usage ledger by organization, project, team, issue, run, agent, \
            member, account, provider, or model, over a time range and optionally within one \
            project, team, issue, member's issues, or run: tokens, run time, the reported cost, \
            and the estimate from the price table. A run that has sent no usage report has no \
            group, so its usage is unknown rather than zero; a late report is counted when it \
            arrives. By account, a member who is not an owner or admin sees a row only for each \
            login worker_login.list shows them, and the rest summed in one row without a key.",
        http: HttpBinding::get("/v1/usage"),
        capability: Capability::Usage,
        effect: Effect::Read,
        exposure: MEMBERS_ONLY,
        example: r#"{"group_by": "team", "project_id": "prj_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let group_by = input.group_by.unwrap_or(UsageDimension::Organization);
        let issue_id = match input.issue.as_deref() {
            Some(issue) => Some(find_row(cx, issue).await?.id),
            None => None,
        };
        let filter = UsageFilter {
            from: input.from.map(|at| at.0),
            to: input.to.map(|at| at.0),
            project_id: input.project_id.map(ProjectId::uuid),
            team_id: input.team_id.map(TeamId::uuid),
            issue_id,
            member_id: input.member_id.map(MemberId::uuid),
            run_id: input.run_id.map(RunId::uuid),
        };
        let limit = i64::from(input.limit.unwrap_or(100).clamp(1, 500));
        let rows = cx
            .tenant()
            .usage_sums(group_by.as_str(), &filter, limit)
            .await
            .map_err(internal)?;
        let mut items: Vec<UsageSum> = rows
            .into_iter()
            .map(|row: UsageSumRow| UsageSum {
                key: usage_key(group_by, row.key),
                records: row.records,
                input_tokens: row.input_tokens,
                cached_input_tokens: row.cached_input_tokens,
                output_tokens: row.output_tokens,
                duration_ms: row.duration_ms,
                cost_reported: row.cost_reported,
                cost_estimated: row.cost_estimated,
                unpriced_records: row.unpriced_records,
            })
            .collect();
        if group_by == UsageDimension::Account && !sees_credentials(cx) {
            let readable: BTreeSet<String> = readable_logins(cx, None)
                .await?
                .into_iter()
                .map(|login| login.id.to_string())
                .collect();
            let (mut named, rest): (Vec<UsageSum>, Vec<UsageSum>) = items
                .into_iter()
                .partition(|sum| sum.key.as_ref().is_some_and(|key| readable.contains(key)));
            if let Some(rest) = rest.into_iter().reduce(|total, sum| UsageSum {
                key: None,
                records: total.records + sum.records,
                input_tokens: total.input_tokens + sum.input_tokens,
                cached_input_tokens: total.cached_input_tokens + sum.cached_input_tokens,
                output_tokens: total.output_tokens + sum.output_tokens,
                duration_ms: total.duration_ms + sum.duration_ms,
                cost_reported: add(total.cost_reported, sum.cost_reported),
                cost_estimated: add(total.cost_estimated, sum.cost_estimated),
                unpriced_records: total.unpriced_records + sum.unpriced_records,
            }) {
                named.push(UsageSum { key: None, ..rest });
                named.sort_by_key(|sum| {
                    std::cmp::Reverse(
                        sum.input_tokens + sum.cached_input_tokens + sum.output_tokens,
                    )
                });
            }
            items = named;
        }
        Ok(UsageSummary { group_by, items })
    }
}
