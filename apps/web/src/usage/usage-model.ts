import type { Budget, BudgetSetInput, UsageSum } from "./usage-queries";

export type Period = "week" | "month";

/** The start of the current week (Monday) or month in UTC, which is where the platform's counters start. */
export function periodStart(period: Period, now = new Date()) {
  const day = Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate());
  if (period === "month") return new Date(Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), 1));
  return new Date(day - ((now.getUTCDay() + 6) % 7) * 86_400_000);
}

export const tokensOf = (sum: UsageSum) => sum.input_tokens + sum.output_tokens;

export const costOf = (sum: UsageSum) => (sum.cost_reported ?? 0) + (sum.cost_estimated ?? 0);

export function formatTokens(count: number) {
  if (count >= 1_000_000) return `${(count / 1_000_000).toFixed(1)}M`;
  if (count >= 1_000) return `${(count / 1_000).toFixed(1)}k`;
  return String(count);
}

export function formatRunTime(milliseconds: number) {
  const minutes = Math.round(milliseconds / 60_000);
  if (minutes < 60) return `${minutes} min`;
  return `${(minutes / 60).toFixed(1)} h`;
}

export const formatCost = (usd: number) => `$${usd.toFixed(2)}`;

export type Metric = Budget["metric"];

/** A budget figure in the unit people think in: hours of run time, dollars, tokens, runs. */
export function formatMetric(metric: Metric, value: number) {
  if (metric === "run_seconds") return `${Number((value / 3600).toFixed(1))} h`;
  if (metric === "cost") return formatCost(value);
  if (metric === "tokens") return formatTokens(value);
  return String(value);
}

/** What a person types into the limit field is hours for run time and the metric's own unit otherwise. */
export const limitFromInput = (metric: Metric, typed: number) =>
  metric === "run_seconds" ? Math.round(typed * 3600) : typed;

export const inputFromLimit = (metric: Metric, limit: number) =>
  metric === "run_seconds" ? Number((limit / 3600).toFixed(2)) : limit;

export type BudgetState =
  | { kind: "within" }
  | { kind: "reached"; percent: number }
  | { kind: "held" };

export function budgetState(budget: Budget): BudgetState {
  const percent = budget.limit > 0 ? (budget.used / budget.limit) * 100 : 0;
  if (budget.held || percent >= 100) return { kind: "held" };
  const crossed = budget.thresholds.filter((threshold) => percent >= threshold);
  return crossed.length ? { kind: "reached", percent: Math.max(...crossed) } : { kind: "within" };
}

export const fraction = (budget: Budget) =>
  budget.limit > 0 ? Math.min(1, budget.used / budget.limit) : 0;

/** The input that sets a budget again for the same scope, metric and period, with a new limit. */
export function setInputFor(budget: Budget, limit: number): BudgetSetInput {
  const base = {
    carve: false,
    metric: budget.metric,
    period: budget.period,
    limit,
    thresholds: budget.thresholds,
  };
  if (budget.scope === "project") return { ...base, project_id: budget.scope_id };
  if (budget.scope === "team") return { ...base, team_id: budget.scope_id };
  if (budget.scope === "subtree") return { ...base, subtree_team_id: budget.scope_id };
  if (budget.scope === "issue") return { ...base, issue: budget.scope_id };
  return base;
}
