import type { components } from "@gremlet/api-client";
import { Button } from "@gremlet/ui/components/button";
import { Card, CardContent } from "@gremlet/ui/components/card";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@gremlet/ui/components/dialog";
import { Input } from "@gremlet/ui/components/input";
import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { ArrowDown, ArrowUp, Plus } from "lucide-react";
import { type FormEvent, useId, useState } from "react";
import { sentence } from "../../issue-view/terminal-access";
import { type Team, useCompany, useTeams } from "../queries";
import { controlClass, Field } from "../teams/fields";
import { useCanAddTeam } from "../teams/hire-dialog";

type Rule = components["schemas"]["RoutingRule"];

export function useProjectIntake(projectId: string) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("intake", projectId),
    enabled: Boolean(company.scope && projectId),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { data, error } = await client.GET("/v1/projects/{project_id}/intake", {
        params: { header, path: { project_id: projectId } },
        signal,
      });
      if (!data) throw new Error(error?.detail ?? "");
      return data;
    },
  });
}

export function useSetProjectIntake(projectId: string) {
  const company = useCompany();
  const cache = useQueryClient();
  return useMutation({
    mutationKey: company.key("set-intake", projectId),
    mutationFn: async (body: { intake_team_id: string | null; rules: Rule[] }) => {
      const { client, header } = company.request();
      const { data, error } = await client.POST("/v1/projects/{project_id}/intake", {
        params: { header, path: { project_id: projectId } },
        body,
      });
      if (!data) throw new Error(error?.detail ?? "");
      return data;
    },
    onSuccess(intake) {
      cache.setQueryData(company.key("intake", projectId), intake);
    },
  });
}

// What happens to an issue nobody assigns, in one sentence, for New issue.
export function useIntakeSay(projectId: string) {
  const { t } = useLingui();
  const intake = useProjectIntake(projectId).data;
  const teams = useTeams(projectId || undefined).data ?? [];
  if (!intake) return undefined;
  const intakeTeam = teams.find((team) => team.id === intake.intake_team_id)?.name;
  if (intake.rules.length) {
    return intakeTeam
      ? t`The first routing rule that matches its labels sends it to a team. If none does, ${intakeTeam}, the intake team, passes it on.`
      : t`The first routing rule that matches its labels sends it to a team. If none does, it waits unassigned.`;
  }
  return intakeTeam ? t`${intakeTeam}, the intake team, passes it on.` : undefined;
}

// A project's intake team and its ordered routing rules. A ready issue without an assignee goes to
// the team of the first rule that matches one of its labels, else to the intake team.
export function ProjectIntake({ projectId }: { projectId: string }) {
  const { t } = useLingui();
  const id = useId();
  const canManage = useCanAddTeam();
  const intake = useProjectIntake(projectId);
  const set = useSetProjectIntake(projectId);
  const teams = (useTeams(projectId).data ?? []).filter(
    (team) => team.project_id === projectId && !team.archived_at && !team.dismissed_at,
  );
  const [editing, setEditing] = useState<number | "new">();
  const [error, setError] = useState("");
  if (!intake.data) {
    return intake.isError ? (
      <p role="alert" className="text-sm text-destructive">
        <Trans>Could not load the project's intake.</Trans>
      </p>
    ) : null;
  }
  const { intake_team_id: intakeTeamId = null, rules } = intake.data;
  const nameOf = (teamId: string) =>
    teams.find((team) => team.id === teamId)?.name ?? t`A team that left the project`;
  const intakeName = intakeTeamId ? nameOf(intakeTeamId) : "";

  async function save(next: Partial<{ intake_team_id: string | null; rules: Rule[] }>) {
    setError("");
    try {
      await set.mutateAsync({ intake_team_id: intakeTeamId, rules, ...next });
      return true;
    } catch (refusal) {
      setError(
        (refusal instanceof Error && refusal.message && sentence(refusal.message)) ||
          t`Could not save the intake. Try again.`,
      );
      return false;
    }
  }
  const move = (from: number, to: number) => {
    const next = [...rules];
    const [rule] = next.splice(from, 1);
    if (rule) next.splice(to, 0, rule);
    void save({ rules: next });
  };

  return (
    <Card>
      <CardContent className="grid gap-4" data-intake aria-busy={set.isPending}>
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h3 className="font-medium">
            <Trans>Intake</Trans>
          </h3>
          {canManage && (
            <Button variant="outline" size="sm" onClick={() => setEditing("new")}>
              <Plus aria-hidden />
              <Trans>Add a rule</Trans>
            </Button>
          )}
        </div>
        <Field
          id={`${id}-team`}
          label={<Trans>Intake team</Trans>}
          hint={
            <Trans>
              Issues that are ready and have no assignee go here, unless a rule below sends them to
              a team. Its lead passes each one on.
            </Trans>
          }
        >
          <select
            id={`${id}-team`}
            className={`${controlClass} sm:max-w-xs`}
            value={intakeTeamId ?? ""}
            disabled={!canManage || set.isPending}
            aria-describedby={`${id}-team-hint`}
            onChange={(event) => void save({ intake_team_id: event.target.value || null })}
          >
            <option value="">{t`No intake team`}</option>
            {teams.map((team) => (
              <option key={team.id} value={team.id}>
                {team.name}
              </option>
            ))}
          </select>
        </Field>
        {rules.length > 0 && (
          <ol className="divide-y rounded-lg border text-sm" aria-label={t`Routing rules`}>
            {rules.map((rule, index) => (
              <li
                key={`${rule.team_id}:${rule.labels.join(",")}`}
                className="flex flex-wrap items-center gap-2 px-3 py-2"
                data-rule={index + 1}
              >
                <span className="w-5 text-muted-foreground tabular-nums">{index + 1}</span>
                <span className="min-w-0 flex-1">
                  <RuleSentence rule={rule} team={nameOf(rule.team_id)} />
                </span>
                {canManage && (
                  <span className="flex gap-1">
                    <Button
                      variant="ghost"
                      size="icon-sm"
                      disabled={index === 0 || set.isPending}
                      aria-label={t`Move rule ${index + 1} up`}
                      onClick={() => move(index, index - 1)}
                    >
                      <ArrowUp aria-hidden />
                    </Button>
                    <Button
                      variant="ghost"
                      size="icon-sm"
                      disabled={index === rules.length - 1 || set.isPending}
                      aria-label={t`Move rule ${index + 1} down`}
                      onClick={() => move(index, index + 1)}
                    >
                      <ArrowDown aria-hidden />
                    </Button>
                    <Button
                      variant="ghost"
                      size="sm"
                      aria-label={t`Edit rule ${index + 1}`}
                      onClick={() => setEditing(index)}
                    >
                      <Trans>Edit</Trans>
                    </Button>
                    <Button
                      variant="ghost"
                      size="sm"
                      aria-label={t`Remove rule ${index + 1}`}
                      disabled={set.isPending}
                      onClick={() => void save({ rules: rules.filter((_, at) => at !== index) })}
                    >
                      <Trans>Remove</Trans>
                    </Button>
                  </span>
                )}
              </li>
            ))}
          </ol>
        )}
        <p className="text-sm text-muted-foreground" data-intake-summary>
          {!intakeTeamId && !rules.length
            ? t`Issues nobody assigns wait unassigned.`
            : rules.length
              ? intakeTeamId
                ? t`The first rule that matches wins, and what no rule matches goes to ${intakeName}.`
                : t`The first rule that matches wins. What no rule matches waits unassigned.`
              : t`No rules: everything nobody assigns goes to ${intakeName}.`}{" "}
          <Trans>
            An issue in the backlog is routed when it leaves it. An issue created with a team is not
            touched.
          </Trans>
        </p>
        {error && (
          <p role="alert" className="text-sm text-destructive">
            {error}
          </p>
        )}
        {editing !== undefined && (
          <RuleDialog
            rule={editing === "new" ? undefined : rules[editing]}
            position={editing === "new" ? rules.length + 1 : editing + 1}
            teams={teams}
            onClose={() => setEditing(undefined)}
            onSave={(rule) =>
              save({
                rules:
                  editing === "new"
                    ? [...rules, rule]
                    : rules.map((entry, at) => (at === editing ? rule : entry)),
              })
            }
          />
        )}
      </CardContent>
    </Card>
  );
}

function RuleSentence({ rule, team }: { rule: Rule; team: string }) {
  const { t } = useLingui();
  const labels = rule.labels.join(t` or `);
  return (
    <>
      {rule.labels.length === 1 ? <Trans>Label {labels}</Trans> : <Trans>Labels {labels}</Trans>}{" "}
      <span className="text-muted-foreground">→</span> <span className="font-medium">{team}</span>
    </>
  );
}

const labelsOf = (text: string) => [
  ...new Set(
    text
      .split(",")
      .map((label) => label.trim())
      .filter(Boolean),
  ),
];

function RuleDialog({
  rule,
  position,
  teams,
  onClose,
  onSave,
}: {
  rule?: Rule;
  position: number;
  teams: Team[];
  onClose: () => void;
  onSave: (rule: Rule) => Promise<boolean>;
}) {
  const { t } = useLingui();
  const id = useId();
  const [labels, setLabels] = useState(rule?.labels.join(", ") ?? "");
  const [teamId, setTeamId] = useState(rule?.team_id ?? teams[0]?.id ?? "");
  const [pending, setPending] = useState(false);
  const chosen = labelsOf(labels);
  const tooMany = chosen.length > 20;

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!chosen.length || tooMany || !teamId) return;
    setPending(true);
    const saved = await onSave({ labels: chosen, team_id: teamId });
    setPending(false);
    if (saved) onClose();
  }

  return (
    <Dialog open onOpenChange={(next) => !next && !pending && onClose()}>
      <DialogContent showCloseButton={false} className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>
            {rule ? <Trans>Edit rule {position}</Trans> : <Trans>Add a routing rule</Trans>}
          </DialogTitle>
          <DialogDescription>
            <Trans>
              The rule applies to issues that are ready and have no assignee. Only this project's
              teams can be picked.
            </Trans>
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={(event) => void submit(event)} className="grid gap-4">
          <Field
            id={`${id}-labels`}
            label={<Trans>Has a label</Trans>}
            hint={<Trans>Separate labels with commas. Any one of them is enough.</Trans>}
          >
            <Input
              id={`${id}-labels`}
              value={labels}
              placeholder={t`bug, crash`}
              required
              aria-describedby={`${id}-labels-hint`}
              onChange={(event) => setLabels(event.target.value)}
            />
          </Field>
          <Field id={`${id}-team`} label={<Trans>Goes to</Trans>}>
            <select
              id={`${id}-team`}
              className={controlClass}
              value={teamId}
              onChange={(event) => setTeamId(event.target.value)}
            >
              {teams.map((team) => (
                <option key={team.id} value={team.id}>
                  {team.name}
                </option>
              ))}
            </select>
          </Field>
          {tooMany && (
            <p role="alert" className="text-sm text-destructive">
              <Trans>A rule lists at most 20 labels.</Trans>
            </p>
          )}
          <DialogFooter>
            <DialogClose render={<Button type="button" variant="outline" disabled={pending} />}>
              <Trans>Cancel</Trans>
            </DialogClose>
            <Button type="submit" disabled={pending || !chosen.length || tooMany || !teamId}>
              {rule ? <Trans>Save the rule</Trans> : <Trans>Add the rule</Trans>}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
