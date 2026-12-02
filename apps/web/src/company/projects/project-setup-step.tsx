import { Button } from "@gremlet/ui/components/button";
import { DialogFooter } from "@gremlet/ui/components/dialog";
import { Trans, useLingui } from "@lingui/react/macro";
import { type FormEvent, useId, useState } from "react";
import { sentence } from "../../issue-view/terminal-access";
import { limitFromInput, type Metric } from "../../usage/usage-model";
import { type Budget, useSetBudget } from "../../usage/usage-queries";
import { type Project, type Team, useTeams } from "../queries";
import { controlClass, Field } from "../teams/fields";
import { useProjectIntake, useSetProjectIntake } from "./project-intake";

// The team issues nobody assigns go to first: the managing team when the staffing has one (the
// team with others under it), else the only team, else none.
export function presetIntake(teams: Pick<Team, "id" | "parent_team_id">[]) {
  const managing = teams.find((team) => teams.some((other) => other.parent_team_id === team.id));
  return managing?.id ?? (teams.length === 1 ? teams[0]?.id : undefined) ?? "";
}

// The third step of Add a project: what every team hired into it uses, now and later. The
// intake team, and the project's budget, which every team's budget comes from inside.
export function ProjectSetupStep({ project, onDone }: { project: Project; onDone: () => void }) {
  const { t } = useLingui();
  const id = useId();
  const teams = (useTeams(project.id).data ?? []).filter(
    (team) => team.project_id === project.id && !team.archived_at && !team.dismissed_at,
  );
  const intake = useProjectIntake(project.id);
  const setIntake = useSetProjectIntake(project.id);
  const setBudget = useSetBudget();
  const [chosen, setChosen] = useState<string>();
  const [metric, setMetric] = useState<Metric>("run_seconds");
  const [period, setPeriod] = useState<Budget["period"]>("week");
  const [typed, setTyped] = useState("");
  const [error, setError] = useState("");
  const intakeTeam = chosen ?? presetIntake(teams);
  const intakeName = teams.find((team) => team.id === intakeTeam)?.name;
  const amount = Number(typed);
  const pending = setIntake.isPending || setBudget.isPending;

  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setError("");
    try {
      if (intakeTeam && intakeTeam !== intake.data?.intake_team_id) {
        await setIntake.mutateAsync({
          intake_team_id: intakeTeam,
          rules: intake.data?.rules ?? [],
        });
      }
      if (amount > 0) {
        await setBudget.mutateAsync({
          carve: false,
          project_id: project.id,
          metric,
          period,
          limit: limitFromInput(metric, amount),
        });
      }
      onDone();
    } catch (refusal) {
      setError(
        refusal instanceof Error && refusal.message
          ? sentence(refusal.message)
          : t`Could not save the setup of ${project.name}. Try again.`,
      );
    }
  }

  return (
    <form onSubmit={save} className="space-y-5" aria-busy={pending} data-step="setup">
      <fieldset disabled={pending} className="min-w-0 space-y-5">
        <section className="space-y-2">
          <h3 className="text-sm font-medium">
            <Trans>Issues nobody assigns</Trans>
          </h3>
          {teams.length === 0 ? (
            <p className="text-sm text-muted-foreground">
              <Trans>
                No team works on {project.name} yet, so issues nobody assigns wait unassigned.
                Choose an intake team in the project's settings once one is hired.
              </Trans>
            </p>
          ) : (
            <Field
              id={`${id}-intake`}
              label={<Trans>Intake team</Trans>}
              hint={
                intakeName ? (
                  <Trans>
                    Issues nobody assigns go to {intakeName} first, and its lead passes each one on.
                  </Trans>
                ) : (
                  <Trans>Issues nobody assigns wait unassigned.</Trans>
                )
              }
            >
              <select
                id={`${id}-intake`}
                value={intakeTeam}
                onChange={(event) => setChosen(event.target.value)}
                className={controlClass}
              >
                <option value="">{t`Nobody: they wait unassigned`}</option>
                {teams.map((team) => (
                  <option key={team.id} value={team.id}>
                    {team.name}
                  </option>
                ))}
              </select>
            </Field>
          )}
        </section>
        <section className="space-y-2">
          <h3 className="text-sm font-medium">
            <Trans>Budget of {project.name}</Trans>
          </h3>
          <p className="text-xs text-muted-foreground">
            <Trans>
              Every team's budget, including teams hired on demand, comes from inside it. Leave the
              limit empty for no budget; it can be set later on Usage and budgets.
            </Trans>
          </p>
          <div className="grid gap-3 sm:grid-cols-3">
            <Field id={`${id}-metric`} label={<Trans>Measure</Trans>}>
              <select
                id={`${id}-metric`}
                value={metric}
                onChange={(event) => setMetric(event.target.value as Metric)}
                className={controlClass}
              >
                <option value="run_seconds">{t`Run time (hours)`}</option>
                <option value="tokens">{t`Tokens`}</option>
                <option value="runs">{t`Runs`}</option>
                <option value="cost">{t`Cost (US dollars)`}</option>
              </select>
            </Field>
            <Field id={`${id}-period`} label={<Trans>Period</Trans>}>
              <select
                id={`${id}-period`}
                value={period}
                onChange={(event) => setPeriod(event.target.value as Budget["period"])}
                className={controlClass}
              >
                <option value="day">{t`Day`}</option>
                <option value="week">{t`Week`}</option>
                <option value="month">{t`Month`}</option>
                <option value="total">{t`Total`}</option>
              </select>
            </Field>
            <Field id={`${id}-limit`} label={<Trans>Limit</Trans>}>
              <input
                id={`${id}-limit`}
                type="number"
                min="0"
                step="any"
                value={typed}
                onChange={(event) => setTyped(event.target.value)}
                className={controlClass}
              />
            </Field>
          </div>
        </section>
      </fieldset>
      {error && (
        <p role="alert" className="text-sm text-destructive">
          {error}
        </p>
      )}
      <DialogFooter>
        <Button type="button" variant="outline" disabled={pending} onClick={onDone}>
          <Trans>Skip</Trans>
        </Button>
        <Button type="submit" disabled={pending}>
          {pending ? t`Saving…` : t`Save and open ${project.name}`}
        </Button>
      </DialogFooter>
    </form>
  );
}
