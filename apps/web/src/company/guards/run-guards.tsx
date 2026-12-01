import { Button } from "@gremlet/ui/components/button";
import { Card, CardContent } from "@gremlet/ui/components/card";
import { Trans, useLingui } from "@lingui/react/macro";
import { type FormEvent, useId, useState } from "react";
import { type Team, useCompany, useTeams, useUpdateTeam } from "../queries";
import { controlClass } from "../teams/fields";
import {
  type GuardKey,
  type GuardSettings,
  guardDefaults,
  guardKeys,
  guardRanges,
  teamGuards,
  useGuards,
  useSetGuards,
} from "./guards-api";

type Values = Partial<Record<GuardKey, number | null>>;

function useLabels() {
  const { t } = useLingui();
  const labels: Record<GuardKey, { name: string; about: string }> = {
    issue_runs_per_hour: {
      name: t`Runs one issue may start in an hour`,
      about: t`More triggers are kept and arrive together when the hour allows. A person's message is never held by it.`,
    },
    team_runs_per_hour: {
      name: t`Runs one team may start in an hour`,
      about: t`The same cap for everything a team works on. A person's message is never held by it.`,
    },
    no_progress_runs: {
      name: t`Runs in a row that change nothing before an issue is held`,
      about: t`The issue waits for a person to resume it.`,
    },
    retry_initial_seconds: {
      name: t`Seconds before the first retry`,
      about: t`After a failed start or a passing harness error. Each retry waits twice as long as the one before.`,
    },
    retry_max_seconds: {
      name: t`Longest wait between two attempts, in seconds`,
      about: t`The doubling stops here.`,
    },
    attempt_limit: {
      name: t`Attempts before the run ends as failed`,
      about: t`The first start counts as one.`,
    },
  };
  return labels;
}

/** The six values as numbers; a blank one is not set. Returns what to save, or the sentence that refuses. */
function GuardForm({
  initial,
  hint,
  label,
  onSave,
  onCancel,
  pending,
  readOnly,
}: {
  initial: Values;
  hint: (key: GuardKey) => string;
  label: string;
  onSave: (values: Record<GuardKey, number | null>) => Promise<void>;
  onCancel?: () => void;
  pending: boolean;
  readOnly: boolean;
}) {
  const { t } = useLingui();
  const labels = useLabels();
  const id = useId();
  const [typed, setTyped] = useState(() =>
    Object.fromEntries(guardKeys.map((key) => [key, String(initial[key] ?? "")])),
  );
  const [problem, setProblem] = useState("");

  async function submit(event: FormEvent) {
    event.preventDefault();
    const values = {} as Record<GuardKey, number | null>;
    for (const key of guardKeys) {
      const text = (typed[key] ?? "").trim();
      if (text === "") {
        values[key] = null;
        continue;
      }
      const [min, max] = guardRanges[key];
      const number = Number(text);
      if (!Number.isInteger(number) || number < min || number > max)
        return setProblem(
          t`${labels[key].name}: enter a whole number from ${min} to ${max}, or leave it empty.`,
        );
      values[key] = number;
    }
    setProblem("");
    try {
      await onSave(values);
    } catch {
      setProblem(t`Couldn’t save. Nothing changed. Try again.`);
    }
  }

  return (
    <form className="grid gap-3" onSubmit={submit} aria-label={label}>
      {guardKeys.map((key) => (
        <div key={key} className="grid gap-1 text-sm sm:grid-cols-[minmax(0,1fr)_9rem] sm:gap-4">
          <div>
            <label htmlFor={`${id}-${key}`} className="font-medium">
              {labels[key].name}
            </label>
            <p className="text-xs text-muted-foreground">{labels[key].about}</p>
          </div>
          <input
            id={`${id}-${key}`}
            className={controlClass}
            inputMode="numeric"
            value={typed[key]}
            placeholder={hint(key)}
            data-guard={key}
            readOnly={readOnly}
            onChange={(event) => {
              setTyped({ ...typed, [key]: event.target.value });
              setProblem("");
            }}
          />
        </div>
      ))}
      {problem && (
        <p role="alert" className="text-sm text-destructive">
          {problem}
        </p>
      )}
      {!readOnly && (
        <div className="flex gap-2">
          <Button type="submit" size="sm" disabled={pending}>
            <Trans>Save</Trans>
          </Button>
          {onCancel && (
            <Button type="button" size="sm" variant="outline" onClick={onCancel}>
              <Trans>Cancel</Trans>
            </Button>
          )}
        </div>
      )}
    </form>
  );
}

function TeamRow({
  team,
  effective,
  editing,
  onEdit,
  readOnly,
}: {
  team: Team;
  effective: GuardSettings;
  editing: boolean;
  onEdit: (open: boolean) => void;
  readOnly: boolean;
}) {
  const { t } = useLingui();
  const labels = useLabels();
  const update = useUpdateTeam(team.id);
  const own = teamGuards(team.settings);
  const set = guardKeys.filter((key) => own[key] !== undefined);
  const save = async (values: Record<GuardKey, number | null>) => {
    const guards = Object.fromEntries(Object.entries(values).filter(([, value]) => value !== null));
    const { guards: _, ...rest } = (team.settings as Record<string, unknown> | null) ?? {};
    await update.mutateAsync({
      settings: Object.keys(guards).length > 0 ? { ...rest, guards } : rest,
    });
    onEdit(false);
  };
  return (
    <li className="grid gap-2 py-3" data-guard-team={team.id}>
      <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
        <span className="font-medium">{team.name}</span>
        {!editing && !readOnly && (
          <Button size="sm" variant="ghost" onClick={() => onEdit(true)}>
            <Trans>Edit</Trans>
          </Button>
        )}
      </div>
      {editing ? (
        <GuardForm
          initial={own}
          hint={(key) => String(effective[key])}
          label={t`Narrower values for ${team.name}`}
          pending={update.isPending}
          readOnly={readOnly}
          onSave={save}
          onCancel={() => onEdit(false)}
        />
      ) : (
        <ul className="flex flex-wrap gap-2">
          {set.map((key) => (
            <li
              key={key}
              className="rounded-full border border-border px-2.5 py-0.5 text-xs"
              data-guard-chip={key}
            >
              {labels[key].name}: {own[key]}
              {(own[key] ?? 0) >= effective[key] && (
                <span className="text-muted-foreground">
                  {" "}
                  <Trans>(changes nothing: the organization's is {effective[key]})</Trans>
                </span>
              )}
            </li>
          ))}
        </ul>
      )}
    </li>
  );
}

/** Settings → Run guards: how often work may start, and how failed starts are retried. */
export function RunGuardsSettings() {
  const { t } = useLingui();
  const guards = useGuards();
  const teams = useTeams();
  const set = useSetGuards();
  const company = useCompany();
  const readOnly = company.role !== "owner" && company.role !== "admin";
  const [editing, setEditing] = useState<string>();
  const [adding, setAdding] = useState("");
  const [saved, setSaved] = useState(false);

  if (guards.isError || teams.isError)
    return (
      <p role="alert" className="py-10 text-center text-sm text-muted-foreground">
        <Trans>Could not load the run guards.</Trans>
      </p>
    );
  if (!guards.data || !teams.data)
    return (
      <p role="status" className="py-10 text-center text-sm text-muted-foreground">
        <Trans>Loading the run guards…</Trans>
      </p>
    );
  const effective = guards.data;
  const live = teams.data.filter((team) => !team.archived_at && !team.dismissed_at);
  const narrowed = live.filter((team) => Object.keys(teamGuards(team.settings)).length > 0);
  const rest = live.filter((team) => !narrowed.includes(team));
  const saveOrganization = async (values: Record<GuardKey, number | null>) => {
    await set.mutateAsync(
      Object.fromEntries(
        guardKeys.map((key) => [key, values[key] === guardDefaults[key] ? null : values[key]]),
      ),
    );
    setSaved(true);
  };

  return (
    <div className="grid gap-4" data-run-guards>
      {readOnly && (
        <p className="text-sm text-muted-foreground" data-read-only>
          <Trans>Only owners and admins can change the run guards.</Trans>
        </p>
      )}
      <Card className="py-4">
        <CardContent className="grid gap-3">
          <h2 className="text-lg font-semibold">
            <Trans>For the organization</Trans>
          </h2>
          <p className="text-sm text-muted-foreground">
            <Trans>
              These hold for every team. An empty value goes back to the default shown in it. A
              change applies from the next run.
            </Trans>
          </p>
          <GuardForm
            initial={effective}
            hint={(key) => String(guardDefaults[key])}
            label={t`Organization run guards`}
            pending={set.isPending}
            readOnly={readOnly}
            onSave={async (values) => {
              setSaved(false);
              await saveOrganization(values);
            }}
          />
          {saved && (
            <p role="status" className="text-sm" data-guards-saved>
              <Trans>Saved. It applies from the next run.</Trans>
            </p>
          )}
        </CardContent>
      </Card>
      <Card className="py-4">
        <CardContent className="grid gap-3">
          <h2 className="text-lg font-semibold">
            <Trans>Narrower for a team</Trans>
          </h2>
          <p className="text-sm text-muted-foreground">
            <Trans>
              A team may keep to smaller values than the organization's. The smaller one holds, so a
              larger value changes nothing.
            </Trans>
          </p>
          {narrowed.length === 0 && editing === undefined && (
            <p className="text-sm text-muted-foreground" data-guards-no-teams>
              <Trans>No team has values of its own.</Trans>
            </p>
          )}
          <ul className="divide-y divide-border">
            {live
              .filter((team) => narrowed.includes(team) || team.id === editing)
              .map((team) => (
                <TeamRow
                  key={team.id}
                  team={team}
                  effective={effective}
                  editing={editing === team.id}
                  readOnly={readOnly}
                  onEdit={(open) => setEditing(open ? team.id : undefined)}
                />
              ))}
          </ul>
          {rest.length > 0 && !readOnly && (
            <div className="flex flex-wrap items-end gap-2">
              <label className="grid gap-1 text-sm">
                <Trans>Give a team values of its own</Trans>
                <select
                  className={controlClass}
                  value={adding}
                  onChange={(event) => setAdding(event.target.value)}
                >
                  <option value="">{t`Choose a team`}</option>
                  {rest.map((team) => (
                    <option key={team.id} value={team.id}>
                      {team.name}
                    </option>
                  ))}
                </select>
              </label>
              <Button
                size="sm"
                variant="outline"
                disabled={adding === ""}
                onClick={() => {
                  setEditing(adding);
                  setAdding("");
                }}
              >
                <Trans>Set values</Trans>
              </Button>
            </div>
          )}
        </CardContent>
      </Card>
      <Card className="py-4">
        <CardContent className="grid gap-2">
          <h2 className="text-lg font-semibold">
            <Trans>Always there, not a setting</Trans>
          </h2>
          <ul className="list-disc ps-5 text-sm text-muted-foreground">
            <li>
              <Trans>A person can end any run.</Trans>
            </li>
            <li>
              <Trans>Usage that arrives late never blocks a run.</Trans>
            </li>
          </ul>
        </CardContent>
      </Card>
    </div>
  );
}
