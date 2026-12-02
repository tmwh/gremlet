import { Button } from "@gremlet/ui/components/button";
import { Trans, useLingui } from "@lingui/react/macro";
import { useState } from "react";
import { useCompany, useProjects, useTeams } from "../company/queries";
import { BudgetsBlock } from "./budgets-block";
import { CredentialsBlock } from "./credentials-block";
import { PricesBlock } from "./prices-block";
import {
  costOf,
  formatCost,
  formatRunTime,
  formatTokens,
  type Period,
  periodStart,
  tokensOf,
} from "./usage-model";
import {
  type UsageDimension,
  type UsageSum,
  useBudgets,
  useModelPrices,
  useUsage,
} from "./usage-queries";

function Tile({ label, value, note }: { label: string; value: string; note?: string }) {
  return (
    <div className="rounded-xl border bg-card p-4" data-tile={label}>
      <p className="text-xs text-muted-foreground">{label}</p>
      <p className="mt-1 text-2xl font-semibold tabular-nums">{value}</p>
      {note && <p className="mt-1 text-xs text-muted-foreground">{note}</p>}
    </div>
  );
}

function UsageTable({
  title,
  dimension,
  from,
  label,
}: {
  title: string;
  dimension: UsageDimension;
  from: string;
  label: (key: string) => string;
}) {
  const usage = useUsage(dimension, from);
  return (
    <section aria-label={title} className="space-y-2" data-usage-by={dimension}>
      <h2 className="text-lg font-semibold">{title}</h2>
      {usage.isError ? (
        <p role="alert" className="text-sm text-muted-foreground">
          <Trans>Could not load this.</Trans>
        </p>
      ) : !usage.data ? (
        <p role="status" className="text-sm text-muted-foreground">
          <Trans>Loading…</Trans>
        </p>
      ) : usage.data.length === 0 ? (
        <p className="text-sm text-muted-foreground" data-usage-empty>
          <Trans>Nothing has been used in this period.</Trans>
        </p>
      ) : (
        <>
          <div className="hidden overflow-x-auto rounded-xl border sm:block">
            <table className="w-full min-w-[28rem] text-sm">
              <thead className="bg-muted/40 text-left text-xs text-muted-foreground">
                <tr>
                  <th scope="col" className="px-3 py-2 font-medium">
                    <Trans>Name</Trans>
                  </th>
                  <th scope="col" className="px-3 py-2 text-end font-medium">
                    <Trans>Run time</Trans>
                  </th>
                  <th scope="col" className="px-3 py-2 text-end font-medium">
                    <Trans>Tokens</Trans>
                  </th>
                  <th scope="col" className="px-3 py-2 text-end font-medium">
                    <Trans>Cost</Trans>
                  </th>
                </tr>
              </thead>
              <tbody className="divide-y">
                {usage.data.map((row: UsageSum) => (
                  <tr key={row.key ?? "unknown"} data-usage-row={row.key ?? ""}>
                    <th scope="row" className="px-3 py-2 text-left font-medium wrap-anywhere">
                      {row.key ? label(row.key) : <Trans>Not attributed</Trans>}
                    </th>
                    <td className="px-3 py-2 text-end tabular-nums">
                      {formatRunTime(row.duration_ms)}
                    </td>
                    <td className="px-3 py-2 text-end tabular-nums">
                      {formatTokens(tokensOf(row))}
                    </td>
                    <td className="px-3 py-2 text-end tabular-nums">
                      {formatCost(costOf(row))}
                      {(row.cost_estimated ?? 0) > 0 && (
                        <span className="ms-1 text-xs text-muted-foreground">
                          <Trans>Estimate</Trans>
                        </span>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <ul className="grid gap-2 sm:hidden">
            {usage.data.map((row: UsageSum) => (
              <li
                key={row.key ?? "unknown"}
                data-usage-card={row.key ?? ""}
                className="rounded-xl border p-3"
              >
                <p className="font-medium wrap-anywhere">
                  {row.key ? label(row.key) : <Trans>Not attributed</Trans>}
                </p>
                <dl className="mt-2 grid grid-cols-3 gap-2 text-xs">
                  <div>
                    <dt className="text-muted-foreground">
                      <Trans>Run time</Trans>
                    </dt>
                    <dd className="tabular-nums">{formatRunTime(row.duration_ms)}</dd>
                  </div>
                  <div>
                    <dt className="text-muted-foreground">
                      <Trans>Tokens</Trans>
                    </dt>
                    <dd className="tabular-nums">{formatTokens(tokensOf(row))}</dd>
                  </div>
                  <div>
                    <dt className="text-muted-foreground">
                      <Trans>Cost</Trans>
                    </dt>
                    <dd className="tabular-nums">{formatCost(costOf(row))}</dd>
                  </div>
                </dl>
              </li>
            ))}
          </ul>
        </>
      )}
    </section>
  );
}

export function UsagePage() {
  const { t } = useLingui();
  const company = useCompany();
  const admin = company.role === "owner" || company.role === "admin";
  const [period, setPeriod] = useState<Period>("week");
  const from = periodStart(period).toISOString();
  const total = useUsage("organization", from);
  const runs = useUsage("run", from, 500);
  const teams = useTeams();
  const projects = useProjects();
  const budgets = useBudgets();
  const prices = useModelPrices();
  const sum: UsageSum | undefined =
    total.data &&
    (total.data[0] ?? {
      key: null,
      records: 0,
      input_tokens: 0,
      output_tokens: 0,
      cached_input_tokens: 0,
      duration_ms: 0,
      unpriced_records: 0,
    });
  const unpriced = total.data?.reduce((count, row) => count + row.unpriced_records, 0) ?? 0;
  const nameOf = (list: { id: string; name: string }[] | undefined) => (key: string) =>
    list?.find((entry) => entry.id === key)?.name ?? key;
  return (
    <section
      aria-labelledby="usage-title"
      className="mx-auto w-full max-w-6xl space-y-8 px-5 py-6 sm:px-9 sm:py-12 lg:px-12"
    >
      <header className="flex flex-wrap items-end justify-between gap-4">
        <div className="space-y-2">
          <h1 id="usage-title" className="font-display text-5xl tracking-tight">
            <Trans>Usage and budgets</Trans>
          </h1>
          <p className="text-sm text-muted-foreground">
            <Trans>What your teams used, what they may use, and what the models cost.</Trans>
          </p>
        </div>
        <div role="tablist" aria-label={t`Period`} className="flex gap-1">
          {(["week", "month"] as const).map((id) => (
            <Button
              key={id}
              size="sm"
              variant={period === id ? "secondary" : "ghost"}
              role="tab"
              aria-selected={period === id}
              data-period={id}
              onClick={() => setPeriod(id)}
            >
              {id === "week" ? t`This week` : t`This month`}
            </Button>
          ))}
        </div>
      </header>

      <div className="grid grid-cols-2 gap-3 lg:grid-cols-4" data-usage-tiles>
        <Tile label={t`Run time`} value={sum ? formatRunTime(sum.duration_ms) : "–"} />
        <Tile label={t`Tokens`} value={sum ? formatTokens(tokensOf(sum)) : "–"} />
        <Tile
          label={t`Runs`}
          value={runs.data ? String(runs.data.filter((row) => row.key).length) : "–"}
        />
        <Tile
          label={t`Cost`}
          value={sum ? formatCost(costOf(sum)) : "–"}
          note={
            (sum?.cost_estimated ?? 0) > 0
              ? t`Estimate. Subscriptions have no per-token price; this is what the same tokens would cost at the prices set below.`
              : undefined
          }
        />
      </div>
      {unpriced > 0 && (
        <p className="text-sm text-muted-foreground" role="status" data-unpriced>
          <Trans>
            {unpriced} usage reports have no price, so their cost is not counted. Set the price of
            their model below.
          </Trans>
        </p>
      )}

      <UsageTable title={t`By team`} dimension="team" from={from} label={nameOf(teams.data)} />
      <UsageTable
        title={t`By project`}
        dimension="project"
        from={from}
        label={nameOf(projects.data)}
      />
      <UsageTable title={t`By model`} dimension="model" from={from} label={(key) => key} />
      <BudgetsBlock
        budgets={budgets}
        teams={teams.data ?? []}
        projects={projects.data ?? []}
        admin={admin}
        pricesSet={(prices.data?.length ?? 0) > 0}
      />
      <PricesBlock prices={prices} admin={admin} />
      <CredentialsBlock from={from} />
    </section>
  );
}
