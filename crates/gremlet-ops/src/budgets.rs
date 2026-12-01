//! Usage and budgets (architecture section 13, WP-17): each usage report of a run becomes a
//! row of the ledger, and the same transaction counts it against every budget that covers the
//! run. A budget that crosses a threshold records it for the people who may raise it; one that
//! runs out places a hold with reason budget on everything it covers and stops the runs inside
//! it, except a run-count budget, which only keeps new runs from starting. Raising the limit,
//! or a new period, releases the hold and resumes each issue it stopped. Nothing here waits for
//! a usage report: a run without one has simply charged nothing yet.

use gremlet_core::id::{BudgetId, HoldId};
use gremlet_core::model::{
    BudgetMetric, BudgetPeriod, HoldReason, HoldScope, StopReason, TriggerKind,
};
use gremlet_core::{Error, Result};
use gremlet_db::{BudgetRow, HoldRow, NewHold, NewUsage, RecordedUsage, Tenant};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use time::{Date, Duration, Month, OffsetDateTime, Time};
use uuid::Uuid;

use crate::notifications;
use crate::operation::{Change, ChangeKind};
use crate::ops::Hold;
use crate::orchestration::{Source, add_trigger, stop_run};
use crate::platform::internal;

/// The percentages of a limit at which a new budget alerts, unless it names its own.
pub(crate) const DEFAULT_THRESHOLDS: [i32; 3] = [50, 80, 100];

/// The start of the period of a budget's counter that contains at, in UTC. A week starts on
/// Monday; a total budget has one period, from the epoch.
pub(crate) fn period_start(period: BudgetPeriod, at: OffsetDateTime) -> OffsetDateTime {
    let day = at.to_offset(time::UtcOffset::UTC).date();
    let date = match period {
        BudgetPeriod::Day => day,
        BudgetPeriod::Week => {
            day - Duration::days(i64::from(day.weekday().number_days_from_monday()))
        }
        BudgetPeriod::Month => Date::from_calendar_date(day.year(), day.month(), 1).unwrap_or(day),
        BudgetPeriod::Total => Date::from_calendar_date(1970, Month::January, 1).unwrap_or(day),
    };
    date.with_time(Time::MIDNIGHT).assume_utc()
}

/// A usage report as a worker sends it: the payload of a usage event, or the totals of an
/// attempt's end report. Missing counts are zero.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct ReportedUsage {
    pub model: Option<String>,
    pub input_tokens: u64,
    pub cached_input_tokens: u64,
    pub output_tokens: u64,
    pub cost_usd: Option<f64>,
}

impl ReportedUsage {
    /// The report in a payload; an unreadable one counts as nothing.
    pub(crate) fn from_value(value: &Value) -> Self {
        serde_json::from_value(value.clone()).unwrap_or_default()
    }
}

/// Where a usage row comes from in a run.
pub(crate) struct UsageSource {
    pub run_id: Uuid,
    pub attempt: i32,
    /// The usage event's sequence number, or 0 for the attempt's end.
    pub seq: i64,
    pub session_agent_id: Option<Uuid>,
    pub duration_ms: i64,
    pub at: OffsetDateTime,
}

/// Records a usage report once and counts it against the budgets that cover its run.
pub(crate) async fn record(
    tenant: &mut Tenant,
    changes: &mut Vec<Change>,
    source: &UsageSource,
    usage: &ReportedUsage,
) -> Result<()> {
    let tokens = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
    let Some(recorded) = tenant
        .insert_usage(&NewUsage {
            id: Uuid::now_v7(),
            run_id: source.run_id,
            attempt: source.attempt,
            seq: source.seq,
            session_agent_id: source.session_agent_id,
            model: usage.model.as_deref().filter(|model| !model.is_empty()),
            input_tokens: tokens(usage.input_tokens),
            cached_input_tokens: tokens(usage.cached_input_tokens),
            output_tokens: tokens(usage.output_tokens),
            duration_ms: source.duration_ms.max(0),
            cost_reported: usage
                .cost_usd
                .filter(|cost| cost.is_finite() && *cost >= 0.0),
            occurred_at: source.at,
        })
        .await
        .map_err(internal)?
    else {
        return Ok(());
    };
    charge(
        tenant,
        changes,
        recorded.issue_id,
        recorded.team_id,
        recorded.project_id,
        Charge::of(&recorded),
        source.at,
    )
    .await
}

/// Records what an attempt's end report adds to its usage events: the totals less what the
/// events already counted, and the attempt's duration.
pub(crate) async fn record_end(
    tenant: &mut Tenant,
    changes: &mut Vec<Change>,
    source: &UsageSource,
    totals: &ReportedUsage,
) -> Result<()> {
    let (input, cached, output, cost) = tenant
        .attempt_event_usage(source.run_id, source.attempt)
        .await
        .map_err(internal)?;
    let rest = |total: u64, counted: i64| total.saturating_sub(u64::try_from(counted).unwrap_or(0));
    let usage = ReportedUsage {
        model: None,
        input_tokens: rest(totals.input_tokens, input),
        cached_input_tokens: rest(totals.cached_input_tokens, cached),
        output_tokens: rest(totals.output_tokens, output),
        cost_usd: totals.cost_usd.map(|total| (total - cost).max(0.0)),
    };
    record(tenant, changes, source, &usage).await
}

/// What one usage row or one run start charges, by metric.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Charge {
    pub tokens: f64,
    pub run_seconds: f64,
    pub runs: f64,
    pub cost: f64,
}

impl Charge {
    pub(crate) fn of(usage: &RecordedUsage) -> Self {
        #[allow(clippy::cast_precision_loss)]
        Self {
            tokens: usage.tokens as f64,
            run_seconds: usage.duration_ms as f64 / 1000.0,
            runs: 0.0,
            cost: usage.cost,
        }
    }

    fn amount(self, metric: BudgetMetric) -> f64 {
        match metric {
            BudgetMetric::Tokens => self.tokens,
            BudgetMetric::RunSeconds => self.run_seconds,
            BudgetMetric::Runs => self.runs,
            BudgetMetric::Cost => self.cost,
        }
    }
}

fn parse(row: &BudgetRow) -> Result<(BudgetMetric, BudgetPeriod)> {
    Ok((
        row.metric.parse().map_err(internal)?,
        row.period.parse().map_err(internal)?,
    ))
}

/// A budget's change in the change feed, with the thresholds just crossed, if any, for the
/// people who may raise it.
fn budget_change(row: &BudgetRow, used: f64, crossed: &[i32]) -> Result<Change> {
    Change::new(
        "budget",
        row.id,
        ChangeKind::Updated,
        format!("{} {} budget", row.scope_type, row.metric),
        &json!({
            "id": BudgetId::from_uuid(row.id),
            "scope_type": row.scope_type,
            "metric": row.metric,
            "period": row.period,
            "limit": row.limit_value,
            "used": used,
            "crossed_thresholds": crossed,
        }),
    )
}

/// Counts a charge against every budget that covers a run of this issue, team, and project,
/// and acts on what it crosses.
pub(crate) async fn charge(
    tenant: &mut Tenant,
    changes: &mut Vec<Change>,
    issue_id: Uuid,
    team_id: Uuid,
    project_id: Uuid,
    charge: Charge,
    at: OffsetDateTime,
) -> Result<()> {
    for budget in tenant
        .budgets_covering(issue_id, team_id, project_id)
        .await
        .map_err(internal)?
    {
        let (metric, period) = parse(&budget)?;
        let amount = charge.amount(metric);
        if amount <= 0.0 {
            continue;
        }
        let start = period_start(period, at);
        let usage = tenant
            .charge_budget(budget.id, start, amount)
            .await
            .map_err(internal)?;
        let percent = usage.used_value / budget.limit_value * 100.0;
        let crossed: Vec<i32> = budget
            .thresholds
            .iter()
            .copied()
            .filter(|t| f64::from(*t) <= percent && !usage.alerted_thresholds.contains(t))
            .collect();
        if !crossed.is_empty() {
            tenant
                .mark_budget_alerted(budget.id, start, &crossed)
                .await
                .map_err(internal)?;
            changes.push(budget_change(&budget, usage.used_value, &crossed)?);
            if let Some(threshold) = crossed.iter().copied().max()
                && usage.used_value < budget.limit_value
            {
                notifications::budget_crossed(
                    tenant,
                    changes,
                    &budget,
                    start,
                    threshold,
                    usage.used_value,
                )
                .await?;
            }
        }
        if usage.used_value >= budget.limit_value {
            hold(tenant, changes, &budget, metric).await?;
        }
    }
    Ok(())
}

/// Places the budget's hold unless it has one, and stops the runs it covers, except for a
/// run-count budget, whose runs already started within it.
async fn hold(
    tenant: &mut Tenant,
    changes: &mut Vec<Change>,
    budget: &BudgetRow,
    metric: BudgetMetric,
) -> Result<()> {
    if tenant
        .budget_hold(budget.id)
        .await
        .map_err(internal)?
        .is_some()
    {
        return Ok(());
    }
    let row = tenant
        .insert_hold(&NewHold {
            id: HoldId::new().uuid(),
            scope_type: HoldScope::Budget.as_str(),
            scope_id: budget.id,
            reason: HoldReason::Budget.as_str(),
            note: Some("the budget is used up"),
            set_by_member_id: None,
        })
        .await
        .map_err(internal)?;
    let hold_id = row.id;
    changes.push(Hold::from_row(row)?.change(ChangeKind::Created)?);
    notifications::budget_exhausted(tenant, changes, budget, hold_id).await?;
    if metric == BudgetMetric::Runs {
        return Ok(());
    }
    for run in tenant
        .active_runs_in_scope(HoldScope::Budget.as_str(), budget.id)
        .await
        .map_err(internal)?
    {
        stop_run(tenant, changes, run, StopReason::Held, Some(hold_id)).await?;
    }
    Ok(())
}

/// Releases a budget's hold and resumes each issue it stopped.
pub(crate) async fn release(
    tenant: &mut Tenant,
    changes: &mut Vec<Change>,
    hold: &HoldRow,
    member: Option<Uuid>,
) -> Result<()> {
    let Some(row) = tenant
        .release_hold(hold.id, member)
        .await
        .map_err(internal)?
    else {
        return Ok(());
    };
    let mut issues = tenant
        .issues_stopped_by_hold(row.id)
        .await
        .map_err(internal)?;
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
    notifications::resolve(
        tenant,
        changes,
        &notifications::hold_reference(row.id),
        member,
        None,
    )
    .await?;
    changes.push(Hold::from_row(row)?.change(ChangeKind::Updated)?);
    Ok(())
}

/// Brings a budget's hold in line with its counter in the current period: placed when it is
/// used up, released when it is not, as after a raise, a new period, or the budget's end.
pub(crate) async fn reconcile(
    tenant: &mut Tenant,
    changes: &mut Vec<Change>,
    budget: &BudgetRow,
    member: Option<Uuid>,
    at: OffsetDateTime,
) -> Result<()> {
    let (metric, period) = parse(budget)?;
    let used = tenant
        .budget_usage(budget.id, period_start(period, at))
        .await
        .map_err(internal)?
        .used_value;
    let exhausted = budget.archived_at.is_none() && used >= budget.limit_value;
    match tenant.budget_hold(budget.id).await.map_err(internal)? {
        Some(hold) if !exhausted => release(tenant, changes, &hold, member).await,
        None if exhausted => hold(tenant, changes, budget, metric).await,
        _ => Ok(()),
    }
}

/// Releases the holds of budgets whose period has rolled over or that ended since.
pub(crate) async fn sweep(
    tenant: &mut Tenant,
    changes: &mut Vec<Change>,
    at: OffsetDateTime,
) -> Result<()> {
    for hold in tenant.budget_holds().await.map_err(internal)? {
        let Some(budget) = tenant.budget(hold.scope_id).await.map_err(internal)? else {
            continue;
        };
        reconcile(tenant, changes, &budget, None, at).await?;
    }
    Ok(())
}

/// What a run of this issue, team, and project may still use before a budget runs out: tokens
/// and run seconds, the two a worker can count by itself while it is disconnected. None where
/// no budget limits that metric.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Allowance {
    pub tokens: Option<u64>,
    pub run_seconds: Option<u64>,
}

pub(crate) async fn allowance(
    tenant: &mut Tenant,
    issue_id: Uuid,
    team_id: Uuid,
    project_id: Uuid,
    at: OffsetDateTime,
) -> Result<Allowance> {
    let mut out = Allowance::default();
    for budget in tenant
        .budgets_covering(issue_id, team_id, project_id)
        .await
        .map_err(internal)?
    {
        let (metric, period) = parse(&budget)?;
        let slot = match metric {
            BudgetMetric::Tokens => &mut out.tokens,
            BudgetMetric::RunSeconds => &mut out.run_seconds,
            BudgetMetric::Runs | BudgetMetric::Cost => continue,
        };
        let used = tenant
            .budget_usage(budget.id, period_start(period, at))
            .await
            .map_err(internal)?
            .used_value;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let left = (budget.limit_value - used).max(0.0).floor() as u64;
        *slot = Some(slot.map_or(left, |current| current.min(left)));
    }
    Ok(out)
}

/// A limit must be a positive, finite number.
pub(crate) fn check_limit(limit: f64) -> Result<()> {
    if limit.is_finite() && limit > 0.0 {
        Ok(())
    } else {
        Err(Error::invalid_input("limit must be a positive number"))
    }
}
