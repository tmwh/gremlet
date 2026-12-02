import { Button } from "@gremlet/ui/components/button";
import { Trans, useLingui } from "@lingui/react/macro";
import type { UseQueryResult } from "@tanstack/react-query";
import { useState } from "react";
import {
  type BudgetState,
  budgetState,
  formatMetric,
  fraction,
  inputFromLimit,
  limitFromInput,
  type Metric,
  setInputFor,
} from "./usage-model";
import { type Budget, type BudgetSetInput, useSetBudget } from "./usage-queries";

type Named = { id: string; name: string };

const field =
  "mt-1 block w-full rounded-md border border-input bg-background px-2 py-1.5 text-base text-foreground md:text-sm outline-none focus-visible:ring-2 focus-visible:ring-ring";

function StateWord({ state }: { state: BudgetState }) {
  if (state.kind === "held")
    return (
      <span className="text-sm font-medium text-status-failed" data-budget-state="held">
        <Trans>Paused</Trans>
      </span>
    );
  if (state.kind === "reached")
    return (
      <span className="text-sm font-medium" data-budget-state="reached">
        <Trans>{state.percent}% reached</Trans>
      </span>
    );
  return (
    <span className="text-sm text-muted-foreground" data-budget-state="within">
      <Trans>Within budget</Trans>
    </span>
  );
}

function Raise({ budget }: { budget: Budget }) {
  const { t } = useLingui();
  const set = useSetBudget();
  const [open, setOpen] = useState(false);
  const [typed, setTyped] = useState("");
  const next = Number(typed);
  const valid = Number.isFinite(next) && limitFromInput(budget.metric, next) > budget.limit;
  if (!open)
    return (
      <Button size="sm" variant="outline" data-raise={budget.id} onClick={() => setOpen(true)}>
        <Trans>Raise</Trans>
      </Button>
    );
  return (
    <form
      className="mt-2 w-full space-y-2"
      onSubmit={(event) => {
        event.preventDefault();
        if (valid)
          set.mutate(setInputFor(budget, limitFromInput(budget.metric, next)), {
            onSuccess: () => setOpen(false),
          });
      }}
    >
      <label className="block text-xs text-muted-foreground">
        <Trans>New limit, now {formatMetric(budget.metric, budget.limit)}</Trans>
        <input
          type="number"
          min={inputFromLimit(budget.metric, budget.limit)}
          step="any"
          value={typed}
          onChange={(event) => setTyped(event.target.value)}
          className={field}
        />
      </label>
      <p className="text-xs text-muted-foreground">
        <Trans>Raising it above what is used resumes the issues it stopped.</Trans>
      </p>
      <div className="flex flex-wrap gap-2">
        <Button type="submit" size="sm" disabled={!valid || set.isPending}>
          {valid
            ? t`Raise to ${formatMetric(budget.metric, limitFromInput(budget.metric, next))} and resume`
            : t`Raise and resume`}
        </Button>
        <Button type="button" size="sm" variant="ghost" onClick={() => setOpen(false)}>
          <Trans>Cancel</Trans>
        </Button>
      </div>
      {set.isError && (
        <p role="alert" className="text-sm text-status-failed">
          {set.error.message}
        </p>
      )}
    </form>
  );
}

function NewBudget({
  teams,
  projects,
  pricesSet,
}: {
  teams: Named[];
  projects: Named[];
  pricesSet: boolean;
}) {
  const { t } = useLingui();
  const set = useSetBudget();
  const [scope, setScope] = useState<"organization" | "project" | "team">("organization");
  const [target, setTarget] = useState("");
  const [metric, setMetric] = useState<Metric>("run_seconds");
  const [period, setPeriod] = useState<Budget["period"]>("week");
  const [typed, setTyped] = useState("");
  const amount = Number(typed);
  const targets = scope === "project" ? projects : scope === "team" ? teams : [];
  const ready = amount > 0 && (scope === "organization" || target !== "");
  return (
    <form
      className="grid gap-3 rounded-xl border p-4 sm:grid-cols-2"
      data-new-budget
      onSubmit={(event) => {
        event.preventDefault();
        if (!ready) return;
        const input: BudgetSetInput = {
          carve: false,
          metric,
          period,
          limit: limitFromInput(metric, amount),
        };
        if (scope === "project") input.project_id = target;
        if (scope === "team") input.team_id = target;
        set.mutate(input, { onSuccess: () => setTyped("") });
      }}
    >
      <label className="text-xs text-muted-foreground">
        <Trans>Applies to</Trans>
        <select
          className={field}
          value={scope}
          onChange={(event) => {
            setScope(event.target.value as typeof scope);
            setTarget("");
          }}
        >
          <option value="organization">{t`The organization`}</option>
          <option value="project">{t`A project`}</option>
          <option value="team">{t`A team`}</option>
        </select>
      </label>
      {scope !== "organization" && (
        <label className="text-xs text-muted-foreground">
          {scope === "project" ? <Trans>Project</Trans> : <Trans>Team</Trans>}
          <select
            className={field}
            value={target}
            onChange={(event) => setTarget(event.target.value)}
          >
            <option value="">{t`Choose…`}</option>
            {targets.map((entry) => (
              <option key={entry.id} value={entry.id}>
                {entry.name}
              </option>
            ))}
          </select>
        </label>
      )}
      <label className="text-xs text-muted-foreground">
        <Trans>Measure</Trans>
        <select
          className={field}
          value={metric}
          onChange={(event) => setMetric(event.target.value as Metric)}
        >
          <option value="run_seconds">{t`Run time (hours)`}</option>
          <option value="tokens">{t`Tokens`}</option>
          <option value="runs">{t`Runs`}</option>
          <option value="cost">{t`Cost (US dollars)`}</option>
        </select>
      </label>
      <label className="text-xs text-muted-foreground">
        <Trans>Period</Trans>
        <select
          className={field}
          value={period}
          onChange={(event) => setPeriod(event.target.value as Budget["period"])}
        >
          <option value="day">{t`Day`}</option>
          <option value="week">{t`Week`}</option>
          <option value="month">{t`Month`}</option>
          <option value="total">{t`Total`}</option>
        </select>
      </label>
      <label className="text-xs text-muted-foreground">
        <Trans>Limit</Trans>
        <input
          type="number"
          min="0"
          step="any"
          value={typed}
          onChange={(event) => setTyped(event.target.value)}
          className={field}
        />
      </label>
      <div className="flex items-end">
        <Button type="submit" size="sm" disabled={!ready || set.isPending}>
          <Trans>New budget</Trans>
        </Button>
      </div>
      {metric === "cost" && !pricesSet && (
        <p className="text-sm text-muted-foreground sm:col-span-2" data-cost-needs-prices>
          <Trans>
            A money budget counts only usage that has a price. No prices are set yet, so it would
            count nothing until they are.
          </Trans>
        </p>
      )}
      {set.isError && (
        <p role="alert" className="text-sm text-status-failed sm:col-span-2">
          {set.error.message}
        </p>
      )}
    </form>
  );
}

export function BudgetsBlock({
  budgets,
  teams,
  projects,
  admin,
  pricesSet,
}: {
  budgets: UseQueryResult<Budget[]>;
  teams: Named[];
  projects: Named[];
  admin: boolean;
  pricesSet: boolean;
}) {
  const { t } = useLingui();
  const scopeName = (budget: Budget) => {
    if (budget.scope === "organization") return t`The organization`;
    if (budget.scope === "project")
      return projects.find((entry) => entry.id === budget.scope_id)?.name ?? budget.scope_id;
    if (budget.scope === "team")
      return teams.find((entry) => entry.id === budget.scope_id)?.name ?? budget.scope_id;
    if (budget.scope === "subtree")
      return t`${teams.find((entry) => entry.id === budget.scope_id)?.name ?? budget.scope_id} and the teams below`;
    return budget.scope_id;
  };
  const measures = { run_seconds: t`Run time`, tokens: t`Tokens`, runs: t`Runs`, cost: t`Cost` };
  const periods = { day: t`a day`, week: t`a week`, month: t`a month`, total: t`in total` };
  return (
    <section aria-label={t`Budgets`} className="space-y-3" data-budgets>
      <h2 className="text-lg font-semibold">
        <Trans>Budgets</Trans>
      </h2>
      <p className="text-sm text-muted-foreground">
        <Trans>
          Budgets nest: a team's fits inside its project's, and a project's inside the
          organization's. Reaching any of them pauses that scope. People are told at 50% and 80%.
        </Trans>
      </p>
      {budgets.isError ? (
        <p role="alert" className="text-sm text-muted-foreground">
          <Trans>Could not load the budgets.</Trans>
        </p>
      ) : !budgets.data ? (
        <p role="status" className="text-sm text-muted-foreground">
          <Trans>Loading…</Trans>
        </p>
      ) : budgets.data.length === 0 ? (
        <p className="text-sm text-muted-foreground" data-budgets-empty>
          <Trans>No budgets are set. Nothing limits what your teams use.</Trans>
        </p>
      ) : (
        <ul className="divide-y rounded-xl border">
          {budgets.data.map((budget) => {
            const state = budgetState(budget);
            return (
              <li
                key={budget.id}
                className="flex flex-wrap items-center gap-x-4 gap-y-2 px-4 py-3"
                data-budget={budget.id}
              >
                <div className="min-w-0 flex-1 basis-56">
                  <p className="font-medium wrap-anywhere">{scopeName(budget)}</p>
                  <p className="text-xs text-muted-foreground">
                    {measures[budget.metric]} · {periods[budget.period]}
                  </p>
                </div>
                <div className="flex-1 basis-48">
                  <div className="h-2 overflow-hidden rounded-full bg-muted" aria-hidden>
                    <div
                      className={`h-full ${state.kind === "held" ? "bg-status-failed" : state.kind === "reached" ? "bg-status-waiting" : "bg-primary"}`}
                      style={{ width: `${Math.round(fraction(budget) * 100)}%` }}
                    />
                  </div>
                  <p className="mt-1 text-xs tabular-nums" data-budget-figure>
                    <Trans>
                      {formatMetric(budget.metric, budget.used)} of{" "}
                      {formatMetric(budget.metric, budget.limit)}
                    </Trans>
                  </p>
                </div>
                <StateWord state={state} />
                {admin && state.kind !== "within" && <Raise budget={budget} />}
              </li>
            );
          })}
        </ul>
      )}
      {admin ? (
        <NewBudget teams={teams} projects={projects} pricesSet={pricesSet} />
      ) : (
        <p className="text-sm text-muted-foreground">
          <Trans>An owner or an admin sets and raises budgets.</Trans>
        </p>
      )}
    </section>
  );
}
