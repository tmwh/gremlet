import { msg } from "@lingui/core/macro";
import { Trans, useLingui } from "@lingui/react/macro";
import { type Budget, useBudgets } from "../../usage/usage-queries";
import { type Team, useProject, useTeams } from "../queries";
import { useTemplate } from "../templates/template-api";
import { useEffectiveHiringPolicy } from "./staffing-api";

const unitWords = {
  tokens: msg`tokens`,
  runs: msg`runs`,
} satisfies Partial<Record<Budget["metric"], ReturnType<typeof msg>>>;
const periodWords = {
  day: msg`a day`,
  week: msg`a week`,
  month: msg`a month`,
  total: msg`in total`,
} satisfies Record<Budget["period"], ReturnType<typeof msg>>;
const hiresPeriodWords = {
  day: msg`a day`,
  week: msg`a week`,
  month: msg`a month`,
} as const;

type Figures = { metric: Budget["metric"]; period: Budget["period"]; used: number; limit: number };

const fits = (budget: Budget, other: Budget) =>
  budget.metric === other.metric && budget.period === other.period;

// Budget figures the way the chart reads them: "2.5 h used of 10 h carved a week". Run time is in
// hours, cost in dollars, and tokens and runs carry their unit on the limit.
export function useBudgetFigures() {
  const { t, i18n } = useLingui();
  const bare = (metric: Budget["metric"], value: number) =>
    metric === "run_seconds"
      ? `${i18n.number(value / 3600, { maximumFractionDigits: 1 })} h`
      : metric === "cost"
        ? i18n.number(value, { style: "currency", currency: "USD" })
        : i18n.number(value);
  const full = (metric: Budget["metric"], value: number) =>
    metric === "tokens" || metric === "runs"
      ? `${bare(metric, value)} ${i18n._(unitWords[metric])}`
      : bare(metric, value);
  const period = (value: Budget["period"]) => i18n._(periodWords[value]);
  return {
    full,
    period,
    carved: ({ metric, period: per, used, limit }: Figures) =>
      t`${bare(metric, used)} used of ${full(metric, limit)} carved ${period(per)}`,
    held: ({ metric, period: per, used, limit }: Figures) =>
      t`${bare(metric, used)} used of ${full(metric, limit)} ${period(per)}`,
    // The team budgets of several teams added up by metric and period.
    rollup(budgets: Budget[], teamIds: string[]) {
      const sums: Figures[] = [];
      for (const budget of budgets) {
        if (budget.scope !== "team" || !teamIds.includes(budget.scope_id)) continue;
        const sum = sums.find(
          (entry) => entry.metric === budget.metric && entry.period === budget.period,
        );
        if (sum) {
          sum.used += budget.used;
          sum.limit += budget.limit;
        } else {
          sums.push({
            metric: budget.metric,
            period: budget.period,
            used: budget.used,
            limit: budget.limit,
          });
        }
      }
      return sums;
    },
  };
}

// What the chart shows under a team: the budget it holds, and for a managing team its maximums
// and the ceiling its hires are carved from, which is the nearest subtree ceiling on it or a team
// above it, else its project's budget, as the platform carves.
export function TeamChartFacts({ team }: { team: Team }) {
  const figures = useBudgetFigures();
  const budgets = useBudgets().data;
  const teams = useTeams().data ?? [];
  const template = useTemplate(team.template?.template ?? "", team.template?.version).data;
  const ranges = template?.version.children ?? [];
  const managing = ranges.length > 0 || teams.some((other) => other.parent_team_id === team.id);
  if (!budgets) return null;
  const own = budgets.filter((budget) => budget.scope === "team" && budget.scope_id === team.id);
  return (
    <div className="grid gap-0.5 text-xs text-muted-foreground wrap-anywhere">
      <p data-team-budget>
        {own.length ? (
          own
            .map((budget) =>
              budget.carved_from_budget_id ? figures.carved(budget) : figures.held(budget),
            )
            .join(" · ")
        ) : (
          <Trans>No budget of its own</Trans>
        )}
      </p>
      {managing && (
        <>
          <Maximums team={team} ranges={ranges} teams={teams} />
          <Ceiling team={team} teams={teams} budgets={budgets} />
        </>
      )}
    </div>
  );
}

function Maximums({
  team,
  ranges,
  teams,
}: {
  team: Team;
  ranges: { key: string; max_total: number }[];
  teams: Team[];
}) {
  const { t, i18n } = useLingui();
  const effective = useEffectiveHiringPolicy(team.id).data;
  if (!effective) return null;
  const onDemand = effective.max_on_demand_teams.value;
  const hires = effective.max_hires_per_period.value;
  const depth = effective.max_depth.value;
  const parts = [
    ...ranges.map((range) => {
      const now = teams.filter(
        (other) => other.parent_team_id === team.id && other.template?.child_key === range.key,
      ).length;
      return t`${range.key} ${i18n.number(now)} of ${i18n.number(range.max_total)}`;
    }),
    onDemand == null
      ? t`on demand ${i18n.number(effective.counts.on_demand_teams)}, no limit`
      : t`on demand ${i18n.number(effective.counts.on_demand_teams)} of ${i18n.number(onDemand)}`,
    hires &&
      t`hires ${i18n.number(effective.counts.hires_in_period ?? 0)} of ${i18n.number(hires.count)} ${i18n._(hiresPeriodWords[hires.period])}`,
    depth != null && t`depth ${i18n.number(effective.counts.depth)} of ${i18n.number(depth)}`,
  ].filter(Boolean);
  return (
    <p data-team-maximums>
      <Trans>Maximums: {parts.join(" · ")}</Trans>
    </p>
  );
}

function Ceiling({ team, teams, budgets }: { team: Team; teams: Team[]; budgets: Budget[] }) {
  const { t } = useLingui();
  const figures = useBudgetFigures();
  const project = useProject(team.project_id).data;
  const lineage: Team[] = [];
  for (
    let at: Team | undefined = team;
    at && !lineage.includes(at);
    at = teams.find((other) => other.id === at?.parent_team_id)
  ) {
    lineage.push(at);
  }
  const subtree = (budget: Budget) =>
    budget.scope === "subtree" ? lineage.findIndex((entry) => entry.id === budget.scope_id) : -1;
  const nearest = budgets
    .filter((budget) => subtree(budget) >= 0)
    .sort((a, b) => subtree(a) - subtree(b));
  const ceilings = [
    ...nearest.filter(
      (budget, index) => nearest.findIndex((other) => fits(other, budget)) === index,
    ),
    ...budgets.filter(
      (budget) =>
        budget.scope === "project" &&
        budget.scope_id === team.project_id &&
        !nearest.some((other) => fits(other, budget)),
    ),
  ];
  if (!ceilings.length) {
    return (
      <p data-team-ceiling>
        <Trans>Ceiling: none. No budget above it to carve hires from.</Trans>
      </p>
    );
  }
  return (
    <p data-team-ceiling>
      {ceilings
        .map((budget) => {
          const name =
            budget.scope === "project"
              ? project?.name
              : teams.find((other) => other.id === budget.scope_id)?.name;
          const owner =
            budget.scope === "project"
              ? t`${name ?? "?"}'s budget`
              : budget.scope_id === team.id
                ? t`its own`
                : t`${name ?? "?"}'s`;
          const left = Math.max(0, budget.limit - budget.carved.sum_of_limits);
          return t`Ceiling: ${owner}, ${figures.held(budget)} · ${figures.full(budget.metric, budget.carved.sum_of_limits)} carved · ${figures.full(budget.metric, left)} left to carve`;
        })
        .join("; ")}
    </p>
  );
}
