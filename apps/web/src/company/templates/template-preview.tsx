import type { components } from "@gremlet/api-client";
import { Trans, useLingui } from "@lingui/react/macro";
import type { ReactNode } from "react";
import { useMembers } from "../../issue-view/queries";
import { sentence } from "../../issue-view/terminal-access";
import { formatMetric } from "../../usage/usage-model";
import type { Budget } from "../../usage/usage-queries";
import { accessLabels, harnessLabels } from "../teams/fields";
import type { AppliedDefault, PreviewAgent } from "./template-api";

type S = components["schemas"];

// One team as the preview shows it, from a hire's resolved preview or from a file's tree.
export type PreviewEntry = {
  path: string;
  parentPath?: string | null;
  name: string;
  teamKey?: string;
  harness: S["Harness"];
  project: string;
  range?: { min: number; max: number };
  pool: string;
  reportsTo?: string;
  pays?: string;
  repoAccess: S["RepoAccess"] | null;
  grants: S["TeamGrant"][];
  agents: PreviewAgent[];
  rules: string[];
};

export type PreviewVersion = {
  template: string;
  name: string;
  version: number;
  state: "add" | "skip" | "hire";
};

export type PreviewBudget = { scope: string; budget: Budget };
export type PreviewRange = { key: string; team: string; parent: string; min: number; max: number };

// What a hire or an import creates, in the same lists for both: the tree on one side and
// everything it brings on the other, with the defaults Gremlet applies last.
export function TemplatePreview({
  title,
  teams,
  versions,
  ranges,
  budgets,
  defaults,
  hiring,
}: {
  title: ReactNode;
  teams: PreviewEntry[];
  versions: PreviewVersion[];
  ranges: PreviewRange[];
  budgets?: PreviewBudget[] | "loading" | "unavailable";
  defaults: AppliedDefault[];
  hiring: boolean;
}) {
  const { t, i18n } = useLingui();
  const depth = (path: string) => Math.min(path.split("/").length - 1, 4);
  const nameOf = (path?: string | null) =>
    teams.find((team) => team.path === path)?.name ?? path ?? "";
  const measures = { run_seconds: t`run time`, tokens: t`tokens`, runs: t`runs`, cost: t`cost` };
  const periods = { day: t`a day`, week: t`a week`, month: t`a month`, total: t`in total` };
  return (
    <section className="@container space-y-3" data-preview>
      <h3 className="font-medium wrap-anywhere">{title}</h3>
      <div className="grid gap-5 @2xl:grid-cols-2">
        <ul className="min-w-0 space-y-1.5 text-sm" aria-label={t`The tree`}>
          {teams.map((team) => (
            <li
              key={team.path}
              className="rounded-lg border px-3 py-2"
              style={{ marginInlineStart: `${depth(team.path) * 1.25}rem` }}
              data-preview-team={team.name}
            >
              <p className="font-medium wrap-anywhere">
                {team.name}{" "}
                {team.teamKey && (
                  <span className="font-mono text-xs text-muted-foreground">{team.teamKey}</span>
                )}
              </p>
              <p className="text-xs text-muted-foreground">
                {[
                  i18n._(harnessLabels[team.harness]),
                  team.project,
                  team.range && t`${team.range.min} at the start · up to ${team.range.max}`,
                ]
                  .filter(Boolean)
                  .join(" · ")}
              </p>
              {team.rules.length > 0 && (
                <p className="text-xs text-muted-foreground">
                  <Trans>Rules: {team.rules.join(", ")}</Trans>
                </p>
              )}
            </li>
          ))}
        </ul>
        <div className="min-w-0 space-y-4 text-sm">
          <List title={<Trans>Templates it brings</Trans>} kind="templates">
            {versions.map((entry) => (
              <li key={`${entry.template}-${entry.version}`} data-preview-version={entry.template}>
                {entry.state === "add" ? (
                  <Trans>
                    {entry.name} version {entry.version}, new here
                  </Trans>
                ) : entry.state === "skip" ? (
                  <Trans>
                    {entry.name} version {entry.version}, already here and unchanged
                  </Trans>
                ) : (
                  <Trans>
                    {entry.name} version {entry.version}, copied into the teams it hires
                  </Trans>
                )}
              </li>
            ))}
          </List>
          <List title={<Trans>Agents</Trans>} kind="agents">
            {teams.flatMap((team) =>
              team.agents.map((agent) => (
                <li key={`${team.path}-${agent.handle ?? agent.name}`} data-agent={agent.name}>
                  <span className="font-medium text-foreground">{agent.name}</span> ·{" "}
                  {[
                    team.name,
                    agent.role_description || (agent.kind === "lead" ? t`Team lead` : t`Subagent`),
                    i18n._(harnessLabels[team.harness]),
                    agent.model || t`model not stated`,
                    agent.effort || t`effort not stated`,
                  ].join(" · ")}
                </li>
              )),
            )}
          </List>
          <List title={<Trans>Where it runs and who pays</Trans>} kind="runs">
            {teams.map((team) => (
              <li key={team.path} data-preview-runs={team.name}>
                <span className="font-medium text-foreground">{team.name}</span> ·{" "}
                {[
                  team.pool,
                  team.parentPath
                    ? t`reports to ${nameOf(team.parentPath)}`
                    : team.reportsTo && t`reports to ${team.reportsTo}`,
                  team.pays
                    ? t`${team.pays} pays for its runs`
                    : !hiring &&
                      (team.parentPath
                        ? t`who pays is chosen when you hire`
                        : t`who it reports to and who pays are chosen when you hire`),
                ]
                  .filter(Boolean)
                  .join(" · ")}
              </li>
            ))}
          </List>
          <List title={<Trans>What the teams may do</Trans>} kind="may">
            {teams.map((team) => {
              const others = team.grants.filter((grant) => grant.capability !== "staffing");
              return (
                <li key={team.path} data-preview-may={team.name}>
                  <span className="font-medium text-foreground">{team.name}</span> ·{" "}
                  {[
                    team.grants.some((grant) => grant.capability === "staffing")
                      ? t`hires the teams its template lists`
                      : t`does not hire`,
                    team.repoAccess
                      ? t`repository: ${i18n._(accessLabels[team.repoAccess])}`
                      : t`repository access not stated`,
                    others.length
                      ? t`may: ${others.map((grant) => grant.capability).join(", ")}`
                      : t`nothing beyond what every team may do`,
                  ].join(" · ")}
                </li>
              );
            })}
          </List>
          <List title={<Trans>Limits and budgets it sets</Trans>} kind="limits">
            {ranges.map((range) => (
              <li key={range.key} data-preview-range={range.team}>
                <Trans>
                  {range.team} under {range.parent}: {range.min} at the start, up to {range.max}
                </Trans>
              </li>
            ))}
            <li data-preview-budget="own">
              <Trans>
                A template sets no budget of its own. The budgets around each team apply when it
                runs.
              </Trans>
            </li>
            {budgets === "loading" && (
              <li role="status">
                <Trans>Loading budgets…</Trans>
              </li>
            )}
            {budgets === "unavailable" && (
              <li role="status">
                <Trans>Could not load the budgets.</Trans>
              </li>
            )}
            {Array.isArray(budgets) && budgets.length === 0 && (
              <li data-preview-budget="none">
                <Trans>No existing budgets apply to these teams.</Trans>
              </li>
            )}
            {Array.isArray(budgets) &&
              budgets.map(({ scope, budget }) => (
                <li key={budget.id} data-preview-budget={budget.scope}>
                  <Trans>
                    {scope}: {formatMetric(budget.metric, budget.limit)} of{" "}
                    {measures[budget.metric]} {periods[budget.period]}
                  </Trans>
                </li>
              ))}
          </List>
          <List title={<Trans>Secrets it will ask for</Trans>} kind="secrets">
            <li>
              <Trans>None. A template never holds a secret or asks for one.</Trans>
            </li>
          </List>
          <div data-preview-defaults>
            <h4 className="font-medium">
              <Trans>Defaults Gremlet applies</Trans>
            </h4>
            {defaults.length ? (
              <>
                <p className="text-xs text-muted-foreground">
                  <Trans>
                    The template did not state these. Nothing else is filled in, and each stays
                    marked as a default on the team.
                  </Trans>
                </p>
                <ul className="mt-1 space-y-0.5 text-xs text-muted-foreground wrap-anywhere">
                  {defaults.map((entry) => (
                    <DefaultLine
                      key={`${entry.path}-${entry.field}`}
                      entry={entry}
                      team={nameOf(entry.path)}
                    />
                  ))}
                </ul>
              </>
            ) : (
              <p className="text-xs text-muted-foreground">
                <Trans>The template states everything. Gremlet fills in nothing.</Trans>
              </p>
            )}
          </div>
        </div>
      </div>
    </section>
  );
}

function List({ title, kind, children }: { title: ReactNode; kind: string; children: ReactNode }) {
  return (
    <div data-preview-list={kind}>
      <h4 className="font-medium">{title}</h4>
      <ul className="space-y-0.5 text-muted-foreground wrap-anywhere">{children}</ul>
    </div>
  );
}

// One default the platform fills in, as a line a person reads: the team by name, what the
// setting is, its value in words, and why.
export function DefaultLine({ entry, team }: { entry: AppliedDefault; team: string }) {
  const { t, i18n } = useLingui();
  const members = useMembers().data ?? [];
  const value = entry.value;
  const [agent, setting] = entry.field.startsWith("lead.")
    ? [t`the lead`, entry.field.slice(5)]
    : entry.field.startsWith("roster.")
      ? [entry.field.split(".")[1] ?? "", entry.field.split(".").slice(2).join(".")]
      : [undefined, entry.field];
  const own = t`the harness's own`;
  const words = (): [string, string] => {
    if (agent !== undefined) {
      const said = value == null ? own : Array.isArray(value) ? value.join(", ") : String(value);
      if (setting === "model") return [t`Model of ${agent}`, said];
      if (setting === "effort") return [t`Effort of ${agent}`, said];
      if (setting === "tools") return [t`Tools of ${agent}`, said];
      return [`${agent} · ${setting}`, said];
    }
    switch (entry.field) {
      case "responsible_member_id":
        return [
          t`Who pays`,
          members.find((member) => member.id === value)?.name ?? t`the member who hires it`,
        ];
      case "target_pool":
        return [
          t`Where it runs`,
          value == null ? t`the project's default pool` : t`pool ${String(value)}`,
        ];
      case "visibility":
        return [
          t`Who sees the team`,
          value === "organization" ? t`the whole organization` : String(value),
        ];
      case "project.visibility":
        return [
          t`Who sees the project`,
          value === "organization" ? t`the whole organization` : String(value),
        ];
      case "repo_access":
        return [
          t`Repository access`,
          value === "write" || value === "read" || value === "none"
            ? i18n._(accessLabels[value])
            : String(value),
        ];
      case "grants":
        return [
          t`What it may do`,
          Array.isArray(value) && value.length
            ? value.map(String).join(", ")
            : t`what every team may do`,
        ];
      default:
        return [entry.field.replaceAll("_", " "), value == null ? own : String(value)];
    }
  };
  const [label, said] = words();
  return (
    <li data-default={entry.field}>
      <span className="font-medium text-foreground">{team}</span> · {label}: {said}
      {entry.reason && <span className="block">{sentence(entry.reason)}</span>}
    </li>
  );
}
