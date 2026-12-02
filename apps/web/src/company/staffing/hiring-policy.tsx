import { Button } from "@gremlet/ui/components/button";
import { Card, CardContent } from "@gremlet/ui/components/card";
import { msg } from "@lingui/core/macro";
import { Trans, useLingui } from "@lingui/react/macro";
import { Link } from "@tanstack/react-router";
import { type FormEvent, useId, useState } from "react";
import { useMembers } from "../../issue-view/queries";
import { sentence } from "../../issue-view/terminal-access";
import { type Project, type Team, useProjects, useTeams } from "../queries";
import { controlClass } from "../teams/fields";
import { useCanAddTeam } from "../teams/hire-dialog";
import {
  type EffectiveHiringPolicy,
  type HiringPolicy,
  type HiringPolicyInput,
  type HiringScope,
  useEffectiveHiringPolicy,
  useHiringPolicies,
  useSetHiringPolicy,
} from "./staffing-api";

type Scope = HiringPolicy["scope"];
type Mode = NonNullable<HiringPolicy["mode"]>;
type Period = NonNullable<HiringPolicy["hires_period"]>;
type Cap = NonNullable<HiringPolicy["max_budget_per_hire"]>;
type Row =
  | "mode"
  | "max_on_demand_teams"
  | "max_depth"
  | "max_hires_per_period"
  | "max_budget_per_hire"
  | "idle_dismiss_after_seconds"
  | "approver_member_id";

// What one scope sets, or what binds a team, in the same shape so one formatter reads both.
type Values = {
  mode?: Mode | null;
  max_on_demand_teams?: number | null;
  max_depth?: number | null;
  hires?: { count: number; period: Period } | null;
  budget?: Cap | null;
  idle?: number | null;
  approver?: string | null;
};
type Column = { scope: Scope; label: string; policy?: HiringPolicy };

const rows: Row[] = [
  "mode",
  "max_on_demand_teams",
  "max_depth",
  "max_hires_per_period",
  "max_budget_per_hire",
  "idle_dismiss_after_seconds",
  "approver_member_id",
];
const rowScopes: Record<Row, Scope[]> = {
  mode: ["organization", "team"],
  max_on_demand_teams: ["organization", "project", "team"],
  max_depth: ["organization", "project", "team"],
  max_hires_per_period: ["organization", "project", "team"],
  max_budget_per_hire: ["organization", "project", "team"],
  idle_dismiss_after_seconds: ["organization", "team"],
  approver_member_id: ["organization", "project", "team"],
};
const rowLabels = {
  mode: msg`Hiring mode`,
  max_on_demand_teams: msg`Teams hired on demand under one managing team`,
  max_depth: msg`Levels of teams below a managing team`,
  max_hires_per_period: msg`Hires in a period`,
  max_budget_per_hire: msg`Largest budget one hire may carve`,
  idle_dismiss_after_seconds: msg`Idle time before a hired team is dismissed`,
  approver_member_id: msg`Who answers a hire request`,
} satisfies Record<Row, ReturnType<typeof msg>>;
export const modeLabels = {
  off: msg`Only people hire`,
  propose: msg`Proposes each hire`,
  automatic: msg`Hires inside the limits`,
} satisfies Record<Mode, ReturnType<typeof msg>>;
export const modeSentences = {
  off: msg`The team gives work to the teams it has. It cannot hire.`,
  propose: msg`It asks for each team it wants, and nothing is hired until a person approves.`,
  automatic: msg`It hires without asking inside every limit, and asks beyond one.`,
} satisfies Record<Mode, ReturnType<typeof msg>>;
const periodLabels = {
  day: msg`a day`,
  week: msg`a week`,
  month: msg`a month`,
} satisfies Record<Period, ReturnType<typeof msg>>;
const scopeLabels = {
  organization: msg`Organization`,
  project: msg`Project`,
  team: msg`Team`,
} satisfies Record<Scope, ReturnType<typeof msg>>;

export const valuesOf = (policy?: HiringPolicy): Values => ({
  mode: policy?.mode,
  max_on_demand_teams: policy?.max_on_demand_teams,
  max_depth: policy?.max_depth,
  hires:
    policy?.max_hires_per_period != null && policy.hires_period
      ? { count: policy.max_hires_per_period, period: policy.hires_period }
      : null,
  budget: policy?.max_budget_per_hire,
  idle: policy?.idle_dismiss_after_seconds,
  approver: policy?.approver_member_id,
});

const valueKey = {
  mode: "mode",
  max_on_demand_teams: "max_on_demand_teams",
  max_depth: "max_depth",
  max_hires_per_period: "hires",
  max_budget_per_hire: "budget",
  idle_dismiss_after_seconds: "idle",
  approver_member_id: "approver",
} as const satisfies Record<Row, keyof Values>;

const isSet = (values: Values, row: Row) => {
  const value = values[valueKey[row]];
  if (row === "max_budget_per_hire") {
    return Boolean(value && Object.values(value as Cap).some((figure) => figure != null));
  }
  return value != null;
};

// One sentence per value, the way a person reads it: "8 h of run time · $40".
export function useValueText() {
  const { t, i18n } = useLingui();
  const members = useMembers().data ?? [];
  const hours = (seconds: number) => i18n.number(seconds / 3600, { maximumFractionDigits: 1 });
  const budgetText = (cap: Cap) =>
    [
      cap.run_seconds != null && t`${hours(cap.run_seconds)} h of run time`,
      cap.tokens != null && t`${i18n.number(cap.tokens)} tokens`,
      cap.runs != null && t`${i18n.number(cap.runs)} runs`,
      cap.cost != null && i18n.number(cap.cost, { style: "currency", currency: "USD" }),
    ]
      .filter(Boolean)
      .join(" · ");
  return (row: Row, values: Values): string | undefined => {
    if (!isSet(values, row)) return undefined;
    switch (row) {
      case "mode":
        return values.mode ? i18n._(modeLabels[values.mode]) : undefined;
      case "max_on_demand_teams":
        return i18n.number(values.max_on_demand_teams ?? 0);
      case "max_depth":
        return i18n.number(values.max_depth ?? 0);
      case "max_hires_per_period":
        return values.hires
          ? `${i18n.number(values.hires.count)} ${i18n._(periodLabels[values.hires.period])}`
          : undefined;
      case "max_budget_per_hire":
        return values.budget ? budgetText(values.budget) : undefined;
      case "idle_dismiss_after_seconds":
        return t`${hours(values.idle ?? 0)} h`;
      case "approver_member_id":
        return members.find((member) => member.id === values.approver)?.name ?? t`A member`;
    }
  };
}

function useDefaultText() {
  const { t } = useLingui();
  return (row: Row) =>
    row === "mode"
      ? t`Proposes each hire · the default`
      : row === "idle_dismiss_after_seconds"
        ? t`A day · the default`
        : row === "approver_member_id"
          ? t`The member responsible for the issue`
          : t`No limit`;
}

type Draft = {
  mode: string;
  max_on_demand_teams: string;
  max_depth: string;
  hires: string;
  period: Period;
  run_hours: string;
  tokens: string;
  runs: string;
  cost: string;
  idle_hours: string;
  approver: string;
};

const text = (value?: number | null) => (value == null ? "" : String(value));
const draftOf = (policy?: HiringPolicy): Draft => ({
  mode: policy?.mode ?? "",
  max_on_demand_teams: text(policy?.max_on_demand_teams),
  max_depth: text(policy?.max_depth),
  hires: text(policy?.max_hires_per_period),
  period: policy?.hires_period ?? "day",
  run_hours: text(
    policy?.max_budget_per_hire?.run_seconds == null
      ? null
      : policy.max_budget_per_hire.run_seconds / 3600,
  ),
  tokens: text(policy?.max_budget_per_hire?.tokens),
  runs: text(policy?.max_budget_per_hire?.runs),
  cost: text(policy?.max_budget_per_hire?.cost),
  idle_hours: text(
    policy?.idle_dismiss_after_seconds == null ? null : policy.idle_dismiss_after_seconds / 3600,
  ),
  approver: policy?.approver_member_id ?? "",
});

const figure = (value: string) => (value.trim() === "" ? null : Number(value));

function inputOf(draft: Draft, scope: Scope, current?: HiringPolicy): HiringPolicyInput {
  const allowed = (row: Row) => rowScopes[row].includes(scope);
  const hires = figure(draft.hires);
  const runHours = figure(draft.run_hours);
  const cap: Cap = {
    run_seconds: runHours == null ? null : Math.round(runHours * 3600),
    tokens: figure(draft.tokens),
    runs: figure(draft.runs),
    cost: figure(draft.cost),
  };
  const idle = figure(draft.idle_hours);
  return {
    accepts_hires: scope === "project" ? (current?.accepts_hires ?? null) : null,
    mode: allowed("mode") && draft.mode ? (draft.mode as Mode) : null,
    max_on_demand_teams: figure(draft.max_on_demand_teams),
    max_depth: figure(draft.max_depth),
    max_hires_per_period: hires,
    hires_period: hires == null ? null : draft.period,
    max_budget_per_hire: Object.values(cap).some((value) => value != null) ? cap : null,
    idle_dismiss_after_seconds:
      allowed("idle_dismiss_after_seconds") && idle != null ? Math.round(idle * 3600) : null,
    approver_member_id: draft.approver || null,
  };
}

// The platform refuses a value looser than a broader scope's with policy_looser_than_parent:
// "policy_looser_than_parent: max_depth 6 is looser than 4, set on the organization <id>; ...".
export function looserOf(message: string) {
  const found =
    /^policy_looser_than_parent: (\S+) (\S+) is looser than (\S+), set on the (\w+)/.exec(message);
  if (!found) return undefined;
  const [, field = "", , theirs = "", scope = ""] = found;
  const row = rows.find((entry) => field === entry || field.startsWith(`${entry}.`));
  return row ? { row, field, theirs, scope: scope as Scope } : undefined;
}

// The hiring policy as one table: a column per scope, the one being edited as fields, and In
// force, the value a hire meets with where it comes from and, for a count, where it stands.
function PolicyTable({
  columns,
  editing,
  inForce,
}: {
  columns: Column[];
  editing?: HiringScope;
  inForce: (row: Row) => { value?: string; scope?: Scope; count?: number | null };
}) {
  const { t, i18n } = useLingui();
  const id = useId();
  const members = useMembers().data ?? [];
  const valueText = useValueText();
  const defaultText = useDefaultText();
  const editable = editing ? columns.find((column) => column.scope === editing.kind) : undefined;
  const set = useSetHiringPolicy(editing ?? { kind: "organization" });
  const [draft, setDraft] = useState(() => draftOf(editable?.policy));
  const [saved, setSaved] = useState(false);
  const [error, setError] = useState("");
  const [looser, setLooser] = useState<ReturnType<typeof looserOf>>();

  const change = (patch: Partial<Draft>) => {
    setDraft((current) => ({ ...current, ...patch }));
    setSaved(false);
    setError("");
    setLooser(undefined);
  };

  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!editable) return;
    setError("");
    setLooser(undefined);
    try {
      await set.mutateAsync(inputOf(draft, editable.scope, editable.policy));
      setSaved(true);
    } catch (refusal) {
      const message = refusal instanceof Error ? refusal.message : "";
      const found = looserOf(message);
      if (found) setLooser(found);
      else setError(sentence(message) || t`Could not save the hiring policy. Try again.`);
    }
  }

  const field = (row: Row) => {
    const own = `${id}-${row}`;
    const invalid = looser?.row === row;
    const common = {
      "aria-invalid": invalid || undefined,
      "aria-describedby": invalid ? `${own}-error` : undefined,
      disabled: set.isPending,
    };
    const label = i18n._(rowLabels[row]);
    const placeholder = editable?.scope === "organization" ? defaultText(row) : t`as above`;
    const number = (key: keyof Draft, name: string, extra?: { min?: number; max?: number }) => (
      <input
        {...common}
        id={key === valueKey[row] || key === row ? own : undefined}
        aria-label={name}
        type="number"
        min={extra?.min ?? 0}
        max={extra?.max}
        step="any"
        inputMode="decimal"
        value={draft[key]}
        placeholder={placeholder}
        onChange={(event) => change({ [key]: event.target.value })}
        className={`${controlClass} h-8 w-24 min-w-0 max-[760px]:w-full`}
      />
    );
    switch (row) {
      case "mode":
        return (
          <select
            {...common}
            id={own}
            aria-label={label}
            value={draft.mode}
            onChange={(event) => change({ mode: event.target.value })}
            className={`${controlClass} h-8 max-[760px]:w-full`}
          >
            <option value="">{placeholder}</option>
            {(["off", "propose", "automatic"] as const).map((mode) => (
              <option key={mode} value={mode}>
                {i18n._(modeLabels[mode])}
              </option>
            ))}
          </select>
        );
      case "max_on_demand_teams":
        return number("max_on_demand_teams", label);
      case "max_depth":
        return number("max_depth", label, { min: 1, max: 16 });
      case "max_hires_per_period":
        return (
          <span className="flex flex-wrap items-center gap-1.5 max-[760px]:grid max-[760px]:grid-cols-2">
            {number("hires", label)}
            <select
              {...common}
              aria-label={t`Period`}
              value={draft.period}
              onChange={(event) => change({ period: event.target.value as Period })}
              className={`${controlClass} h-8 w-auto max-[760px]:w-full`}
            >
              {(["day", "week", "month"] as const).map((period) => (
                <option key={period} value={period}>
                  {i18n._(periodLabels[period])}
                </option>
              ))}
            </select>
          </span>
        );
      case "max_budget_per_hire":
        return (
          <span className="grid grid-cols-2 gap-1.5">
            <span className="grid gap-0.5 text-xs text-muted-foreground">
              <Trans>Run time, h</Trans>
              {number("run_hours", t`Run time, in hours`)}
            </span>
            <span className="grid gap-0.5 text-xs text-muted-foreground">
              <Trans>Tokens</Trans>
              {number("tokens", t`Tokens`)}
            </span>
            <span className="grid gap-0.5 text-xs text-muted-foreground">
              <Trans>Runs</Trans>
              {number("runs", t`Runs`)}
            </span>
            <span className="grid gap-0.5 text-xs text-muted-foreground">
              <Trans>Cost, $</Trans>
              {number("cost", t`Cost, in US dollars`)}
            </span>
          </span>
        );
      case "idle_dismiss_after_seconds":
        return number("idle_hours", t`${label}, in hours`);
      case "approver_member_id":
        return (
          <select
            {...common}
            id={own}
            aria-label={label}
            value={draft.approver}
            onChange={(event) => change({ approver: event.target.value })}
            className={`${controlClass} h-8 max-[760px]:w-full`}
          >
            <option value="">{placeholder}</option>
            {members.map((member) => (
              <option key={member.id} value={member.id}>
                {member.name}
              </option>
            ))}
          </select>
        );
    }
  };

  const looserText = (found: NonNullable<typeof looser>) => {
    const broader = columns.find((column) => column.scope === found.scope);
    const name = broader?.label ?? i18n._(scopeLabels[found.scope]);
    const theirs =
      found.row === "mode"
        ? i18n._(modeLabels[found.theirs as Mode] ?? modeLabels.propose)
        : found.field === "max_budget_per_hire.run_seconds"
          ? t`${i18n.number(Number(found.theirs) / 3600, { maximumFractionDigits: 1 })} h`
          : found.theirs;
    return editable?.scope === "project"
      ? t`${name} says ${theirs}. A project can only be narrower: choose ${theirs} or less.`
      : t`${name} says ${theirs}. A team can only be narrower: choose ${theirs} or less.`;
  };

  return (
    <form onSubmit={save} className="grid gap-3" data-hiring-policy>
      <div className="overflow-x-auto">
        <table className="w-full min-w-0 border-collapse text-sm max-[760px]:block">
          <thead className="max-[760px]:hidden">
            <tr className="border-b text-left text-xs text-muted-foreground">
              <th scope="col" className="py-2 pe-3 font-medium">
                <Trans>Limit</Trans>
              </th>
              {columns.map((column) => (
                <th
                  key={column.scope}
                  scope="col"
                  className={`py-2 pe-3 font-medium${column === editable ? "" : " max-[760px]:hidden"}`}
                >
                  {column.label}
                </th>
              ))}
              <th scope="col" className="py-2 font-medium">
                <Trans>In force</Trans>
              </th>
            </tr>
          </thead>
          <tbody className="max-[760px]:block">
            {rows.map((row) => {
              const force = inForce(row);
              return (
                <tr
                  key={row}
                  className="border-b align-top last:border-0 max-[760px]:grid max-[760px]:gap-1.5 max-[760px]:py-3"
                  data-policy-row={row}
                >
                  <th
                    scope="row"
                    className="py-2.5 pe-3 text-left font-normal max-[760px]:block max-[760px]:p-0 max-[760px]:font-medium"
                  >
                    {i18n._(rowLabels[row])}
                  </th>
                  {columns.map((column) => {
                    const allowed = rowScopes[row].includes(column.scope);
                    return (
                      <td
                        key={column.scope}
                        className={`py-2 pe-3 max-[760px]:block max-[760px]:p-0${column === editable ? "" : " max-[760px]:hidden"}`}
                      >
                        {!allowed ? (
                          <span className="text-muted-foreground">—</span>
                        ) : column === editable ? (
                          <>
                            {field(row)}
                            {looser?.row === row && (
                              <p
                                id={`${id}-${row}-error`}
                                className="mt-1 max-w-64 text-xs text-destructive"
                              >
                                {looserText(looser)}
                              </p>
                            )}
                          </>
                        ) : (
                          <span
                            className={
                              column.policy && isSet(valuesOf(column.policy), row)
                                ? ""
                                : "text-muted-foreground"
                            }
                          >
                            {valueText(row, valuesOf(column.policy)) ??
                              (editable || column.scope !== "organization"
                                ? t`as above`
                                : defaultText(row))}
                          </span>
                        )}
                      </td>
                    );
                  })}
                  <td
                    className="py-2.5 max-[760px]:block max-[760px]:p-0 max-[760px]:text-xs"
                    data-in-force
                  >
                    <span className="text-muted-foreground min-[761px]:hidden">
                      <Trans>In force:</Trans>{" "}
                    </span>
                    <span className="font-medium">{force.value ?? defaultText(row)}</span>
                    {force.count != null && (
                      <span className="text-muted-foreground">
                        {" · "}
                        <Trans>{i18n.number(force.count)} now</Trans>
                      </span>
                    )}
                    {force.value && force.scope && (
                      <span className="block text-xs text-muted-foreground">
                        {columns.find((column) => column.scope === force.scope)?.label ??
                          i18n._(scopeLabels[force.scope])}
                      </span>
                    )}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
      {editable && (
        <div className="flex flex-wrap items-center gap-3">
          <Button type="submit" disabled={set.isPending}>
            {set.isPending ? <Trans>Saving…</Trans> : <Trans>Save the hiring policy</Trans>}
          </Button>
          {saved && (
            <p role="status" className="text-sm text-muted-foreground">
              <Trans>Saved. It applies from the next hire.</Trans>
            </p>
          )}
          {looser && (
            <p role="alert" className="text-sm text-destructive">
              <Trans>Nothing was saved. One value is looser than a broader scope allows.</Trans>
            </p>
          )}
          {error && (
            <p role="alert" className="text-sm text-destructive">
              {error}
            </p>
          )}
        </div>
      )}
    </form>
  );
}

// In force where no endpoint resolves it: the narrowest column that sets the row, since the
// platform refuses a narrower scope that is looser.
function narrowest(columns: Column[], valueText: ReturnType<typeof useValueText>) {
  return (row: Row) => {
    for (const column of [...columns].reverse()) {
      const value = valueText(row, valuesOf(column.policy));
      if (value) return { value, scope: column.scope };
    }
    return {};
  };
}

const findPolicy = (policies: HiringPolicy[] | undefined, scope: Scope, scopeId?: string) =>
  policies?.find(
    (policy) => policy.scope === scope && (scope === "organization" || policy.scope_id === scopeId),
  );

function Loading({ query }: { query: { isError: boolean; refetch: () => unknown } }) {
  return query.isError ? (
    <div className="flex flex-wrap items-center gap-3">
      <p role="alert" className="text-sm text-muted-foreground">
        <Trans>Could not load the hiring policy.</Trans>
      </p>
      <Button variant="outline" onClick={() => void query.refetch()}>
        <Trans>Try again</Trans>
      </Button>
    </div>
  ) : (
    <p role="status" className="text-sm text-muted-foreground">
      <Trans>Loading the hiring policy…</Trans>
    </p>
  );
}

// Settings → Hiring policy: the organization's limits, and every scope that narrows them.
export function OrganizationHiringPolicy() {
  const { t } = useLingui();
  const canManage = useCanAddTeam();
  const policies = useHiringPolicies();
  const valueText = useValueText();
  if (!policies.data) return <Loading query={policies} />;
  const columns: Column[] = [
    {
      scope: "organization",
      label: t`Organization`,
      policy: findPolicy(policies.data, "organization"),
    },
  ];
  return (
    <section className="grid gap-5" aria-labelledby="hiring-policy-title">
      <div className="space-y-1">
        <h2 id="hiring-policy-title" className="font-display text-2xl tracking-tight">
          <Trans>Hiring policy</Trans>
        </h2>
        <p className="max-w-2xl text-sm text-muted-foreground">
          <Trans>
            What a managing team may hire by itself. A project and a managing team can only be
            narrower than this, and every hire must pass all three. The check is in the one place a
            hire is made, so the interface, the API and a team's own tools meet the same limits.
          </Trans>
        </p>
      </div>
      <Card>
        <CardContent>
          <PolicyTable
            columns={columns}
            editing={canManage ? { kind: "organization" } : undefined}
            inForce={narrowest(columns, valueText)}
          />
          {!canManage && (
            <p className="mt-3 text-sm text-muted-foreground">
              <Trans>Owners and admins set the hiring policy.</Trans>
            </p>
          )}
        </CardContent>
      </Card>
      <NarrowerIn policies={policies.data.filter((policy) => policy.scope !== "organization")} />
      <p className="max-w-2xl text-sm text-muted-foreground">
        <Trans>
          A team cannot change any of this. A managing team can ask for one hire beyond a limit, and
          a person answers that one request. Raising a limit is done here, by a person.
        </Trans>
      </p>
    </section>
  );
}

function NarrowerIn({ policies }: { policies: HiringPolicy[] }) {
  const { t, i18n } = useLingui();
  const valueText = useValueText();
  const projects = useProjects().data ?? [];
  const teams = useTeams().data ?? [];
  const named = (policy: HiringPolicy): Project | Team | undefined =>
    policy.scope === "project"
      ? projects.find((project) => project.id === policy.scope_id)
      : teams.find((team) => team.id === policy.scope_id);
  return (
    <section className="grid gap-2" aria-labelledby="narrower-in-title" data-narrower-in>
      <h3 id="narrower-in-title" className="font-medium">
        <Trans>Narrower in</Trans>
      </h3>
      {policies.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          <Trans>No project or managing team narrows anything.</Trans>
        </p>
      ) : (
        <ul className="divide-y rounded-lg border">
          {policies.map((policy) => {
            const values = valuesOf(policy);
            const chips = rows.flatMap((row) => {
              const value = valueText(row, values);
              return value ? [`${i18n._(rowLabels[row])}: ${value}`] : [];
            });
            if (policy.scope === "project" && policy.accepts_hires === false) {
              chips.unshift(t`Takes no hires by managing teams`);
            }
            const name =
              named(policy)?.name ?? (policy.scope === "project" ? t`A project` : t`A team`);
            return (
              <li key={policy.id} className="flex flex-wrap items-center gap-2 px-3 py-2 text-sm">
                {policy.scope === "project" ? (
                  <Link
                    to="/projects/$projectId"
                    params={{ projectId: policy.scope_id }}
                    search={{ tab: "settings" }}
                    className="font-medium hover:underline"
                  >
                    {name}
                  </Link>
                ) : (
                  <Link
                    to="/teams/$teamId"
                    params={{ teamId: policy.scope_id }}
                    search={{ tab: "settings" }}
                    className="font-medium hover:underline"
                  >
                    {name}
                  </Link>
                )}
                {chips.map((chip) => (
                  <span
                    key={chip}
                    className="rounded-full border px-2 py-0.5 text-xs text-muted-foreground"
                  >
                    {chip}
                  </span>
                ))}
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}

// Project → Settings → Hiring into <project>: the switch, then the organization's column and
// the project's.
export function ProjectHiring({ project }: { project: Project }) {
  const { t } = useLingui();
  const id = useId();
  const canManage = useCanAddTeam();
  const policies = useHiringPolicies();
  const valueText = useValueText();
  const set = useSetHiringPolicy({ kind: "project", projectId: project.id });
  const [error, setError] = useState("");
  const own = findPolicy(policies.data, "project", project.id);
  const accepts = own?.accepts_hires !== false;
  const columns: Column[] = [
    {
      scope: "organization",
      label: t`Organization`,
      policy: findPolicy(policies.data, "organization"),
    },
    { scope: "project", label: project.name, policy: own },
  ];

  async function toggle() {
    setError("");
    try {
      await set.mutateAsync({ ...inputOf(draftOf(own), "project", own), accepts_hires: !accepts });
    } catch (refusal) {
      setError(
        (refusal instanceof Error && sentence(refusal.message)) ||
          t`Could not change hiring here. Try again.`,
      );
    }
  }

  return (
    <Card data-project-hiring>
      <CardContent className="grid gap-4">
        <h3 className="font-medium">
          <Trans>Hiring into {project.name}</Trans>
        </h3>
        {!policies.data ? (
          <Loading query={policies} />
        ) : (
          <>
            <div className="flex items-start gap-3">
              <input
                id={`${id}-accepts`}
                type="checkbox"
                role="switch"
                aria-checked={accepts}
                checked={accepts}
                disabled={!canManage || set.isPending}
                onChange={() => void toggle()}
                className="mt-1 size-4 accent-primary"
              />
              <label htmlFor={`${id}-accepts`} className="grid gap-0.5 text-sm">
                <span className="font-medium">
                  <Trans>Managing teams may hire into this project</Trans>
                </span>
                <span className="text-muted-foreground">
                  <Trans>
                    Off: only people hire here. A managing team that tries is refused and told why.
                  </Trans>
                </span>
              </label>
            </div>
            {error && (
              <p role="alert" className="text-sm text-destructive">
                {error}
              </p>
            )}
            <PolicyTable
              columns={columns}
              editing={canManage ? { kind: "project", projectId: project.id } : undefined}
              inForce={narrowest(columns, valueText)}
            />
          </>
        )}
      </CardContent>
    </Card>
  );
}

// Under Staffing on a managing team: the organization's, the project's and the team's columns,
// and In force as the platform resolves it for the team, with the counts a hire is checked
// against.
export function TeamHiringPolicy({ team, projectName }: { team: Team; projectName?: string }) {
  const { t } = useLingui();
  const canManage = useCanAddTeam();
  const policies = useHiringPolicies();
  const effective = useEffectiveHiringPolicy(team.id);
  const valueText = useValueText();
  const readOnly = Boolean(team.archived_at || team.dismissed_at);
  const own = findPolicy(policies.data, "team", team.id);
  const columns: Column[] = [
    {
      scope: "organization",
      label: t`Organization`,
      policy: findPolicy(policies.data, "organization"),
    },
    {
      scope: "project",
      label: projectName ?? t`Project`,
      policy: findPolicy(policies.data, "project", team.project_id),
    },
    { scope: "team", label: team.name, policy: own },
  ];
  return (
    <Card data-team-hiring-policy>
      <CardContent className="grid gap-3">
        <h3 className="font-medium">
          <Trans>Hiring policy in force</Trans>
        </h3>
        {!policies.data || !effective.data ? (
          <Loading query={policies.data ? effective : policies} />
        ) : (
          <PolicyTable
            columns={columns}
            editing={canManage && !readOnly ? { kind: "team", teamId: team.id } : undefined}
            inForce={inForceOf(effective.data, valueText, team.id)}
          />
        )}
      </CardContent>
    </Card>
  );
}

function inForceOf(
  effective: EffectiveHiringPolicy,
  valueText: ReturnType<typeof useValueText>,
  teamId: string,
) {
  const budgetSource = Object.values(effective.max_budget_per_hire).find(
    (limit) => limit.source,
  )?.source;
  const values: Values = {
    mode: effective.mode.value,
    max_on_demand_teams: effective.max_on_demand_teams.value,
    max_depth: effective.max_depth.value,
    hires: effective.max_hires_per_period.value,
    budget: {
      run_seconds: effective.max_budget_per_hire.run_seconds.value,
      tokens: effective.max_budget_per_hire.tokens.value,
      runs: effective.max_budget_per_hire.runs.value,
      cost: effective.max_budget_per_hire.cost.value,
    },
    idle: effective.idle_dismiss_after_seconds.value,
    approver: effective.approver_member_id.value,
  };
  const sources = {
    mode: effective.mode.source,
    max_on_demand_teams: effective.max_on_demand_teams.source,
    max_depth: effective.max_depth.source,
    max_hires_per_period: effective.max_hires_per_period.source,
    max_budget_per_hire: budgetSource,
    idle_dismiss_after_seconds: effective.idle_dismiss_after_seconds.source,
    approver_member_id: effective.approver_member_id.source,
  } satisfies Record<Row, unknown>;
  const counts: Partial<Record<Row, number | null | undefined>> = {
    max_on_demand_teams: effective.counts.on_demand_teams,
    max_depth: effective.counts.depth,
    max_hires_per_period: effective.counts.hires_in_period,
  };
  return (row: Row) => {
    const source = sources[row];
    // A limit set on a team above this one is still the team scope; it reads as "Team".
    const scope = source
      ? source.scope === "team" && source.scope_id !== teamId
        ? undefined
        : source.scope
      : undefined;
    return { value: valueText(row, values), scope, count: counts[row] };
  };
}
