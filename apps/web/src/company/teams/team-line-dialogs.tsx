import { Button } from "@gremlet/ui/components/button";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@gremlet/ui/components/dialog";
import { Trans, useLingui } from "@lingui/react/macro";
import { Link } from "@tanstack/react-router";
import { type FormEvent, useId, useState } from "react";
import { useMembers } from "../../issue-view/queries";
import { sentence } from "../../issue-view/terminal-access";
import {
  type Team,
  useArchiveTeam,
  useMoveTeam,
  useOpenIssues,
  useProjects,
  useTeams,
} from "../queries";
import { controlClass, Field } from "./fields";

type Props = { team: Team; open: boolean; onOpenChange: (open: boolean) => void };

const failure = (error: unknown) =>
  error instanceof Error && error.message ? sentence(error.message) : "";

// Changes only the reporting line, with team.move: never the project, worker, rules or who pays.
export function ReportsToDialog({ team, open, onOpenChange }: Props) {
  const { t } = useLingui();
  const id = useId();
  const members = useMembers().data ?? [];
  const teams = (useTeams().data ?? []).filter((entry) => !entry.archived_at);
  const projects = useProjects().data ?? [];
  const move = useMoveTeam(team.id);
  const current = team.parent_team_id ?? team.reports_to_member_id ?? team.responsible_member_id;
  const [target, setTarget] = useState(current);
  const [error, setError] = useState("");

  const under = new Set<string>([team.id]);
  for (let grew = true; grew; ) {
    grew = false;
    for (const entry of teams) {
      if (entry.parent_team_id && under.has(entry.parent_team_id) && !under.has(entry.id)) {
        under.add(entry.id);
        grew = true;
      }
    }
  }
  const member = members.find((entry) => entry.id === target);
  const parent = teams.find((entry) => entry.id === target);
  const targetName = member?.name ?? parent?.name ?? "";
  const onDemand = team.origin === "on_demand";

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setError("");
    try {
      await move.mutateAsync(
        member ? { reports_to_member_id: target } : { parent_team_id: target },
      );
      onOpenChange(false);
    } catch (refusal) {
      setError(failure(refusal) || t`Could not change who ${team.name} reports to. Try again.`);
    }
  }

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (move.isPending) return;
        onOpenChange(next);
        if (!next) {
          setTarget(current);
          setError("");
        }
      }}
    >
      <DialogContent className="sm:max-w-lg" showCloseButton={false}>
        <DialogHeader>
          <DialogTitle>
            <Trans>Change who {team.name} reports to</Trans>
          </DialogTitle>
          <DialogDescription>
            <Trans>
              Work comes down to a team from the one it reports to, and what blocks it goes up
              there. Its project, issues, worker, rules and who pays stay as they are.
            </Trans>
          </DialogDescription>
        </DialogHeader>
        {onDemand ? (
          <p className="text-sm">
            <Trans>
              {team.name} was hired on demand and counts against the team that hired it. Keep it as
              a standing team before it reports to another.
            </Trans>
          </p>
        ) : (
          <form
            id={`${id}-form`}
            onSubmit={submit}
            className="space-y-4"
            aria-busy={move.isPending}
          >
            <Field id={`${id}-target`} label={<Trans>{team.name} reports to</Trans>}>
              <select
                id={`${id}-target`}
                value={target}
                disabled={move.isPending}
                onChange={(event) => setTarget(event.target.value)}
                className={controlClass}
              >
                <optgroup label={t`Nobody above it: it reports to a person`}>
                  {members.map((entry) => (
                    <option key={entry.id} value={entry.id}>
                      {entry.name}
                    </option>
                  ))}
                </optgroup>
                {projects.map((project) => {
                  const inProject = teams.filter((entry) => entry.project_id === project.id);
                  return inProject.length ? (
                    <optgroup key={project.id} label={project.name}>
                      {inProject.map((entry) => (
                        <option key={entry.id} value={entry.id} disabled={under.has(entry.id)}>
                          {entry.id === team.id
                            ? t`${entry.name} (this team)`
                            : under.has(entry.id)
                              ? t`${entry.name} (under ${team.name}: that would make a loop)`
                              : entry.name}
                        </option>
                      ))}
                    </optgroup>
                  ) : null;
                })}
              </select>
            </Field>
            {error && (
              <p role="alert" className="text-sm text-destructive">
                {error}
              </p>
            )}
          </form>
        )}
        <DialogFooter>
          <DialogClose render={<Button variant="outline" disabled={move.isPending} />}>
            <Trans>Cancel</Trans>
          </DialogClose>
          {!onDemand && (
            <Button
              type="submit"
              form={`${id}-form`}
              disabled={move.isPending || target === current || !targetName}
            >
              {move.isPending ? t`Changing…` : t`Report to ${targetName}`}
            </Button>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

// Refused before the press while teams still report to it, as team.archive refuses it.
export function ArchiveTeamDialog({ team, open, onOpenChange }: Props) {
  const { t } = useLingui();
  const below = (useTeams().data ?? []).filter(
    (entry) => entry.parent_team_id === team.id && !entry.archived_at,
  );
  const issues = (useOpenIssues(team.project_id).data ?? []).filter(
    (issue) => issue.assignee_team_id === team.id,
  ).length;
  const archive = useArchiveTeam(team.id);
  const [error, setError] = useState("");

  async function confirm() {
    setError("");
    try {
      await archive.mutateAsync();
      onOpenChange(false);
    } catch (refusal) {
      setError(failure(refusal) || t`Could not archive ${team.name}. Try again.`);
    }
  }

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (archive.isPending) return;
        onOpenChange(next);
        if (!next) setError("");
      }}
    >
      <DialogContent role="alertdialog" className="sm:max-w-lg" showCloseButton={false}>
        <DialogHeader>
          <DialogTitle>
            <Trans>Archive {team.name}?</Trans>
          </DialogTitle>
          <DialogDescription>
            <Trans>
              {team.name} leaves the sidebar, the tree and the pickers and takes no new work. Its
              issues, conversations and sessions are kept and stay readable. While a run of the team
              has not ended it cannot be archived: stop the run or let it end first. An archived
              team cannot be brought back.
            </Trans>
          </DialogDescription>
        </DialogHeader>
        {below.length > 0 ? (
          <p className="text-sm" data-archive-refused>
            <Trans>Teams still report to {team.name}:</Trans>{" "}
            {below.map((entry, index) => (
              <span key={entry.id}>
                {index > 0 && ", "}
                <Link
                  to="/teams/$teamId"
                  params={{ teamId: entry.id }}
                  className="text-link underline-offset-4 hover:underline"
                >
                  {entry.name}
                </Link>
              </span>
            ))}
            {". "}
            <Trans>Change who they report to, or archive them first.</Trans>
          </p>
        ) : (
          issues > 0 && (
            <p className="text-sm">
              {issues === 1
                ? t`It has 1 open issue. It stays in the project with no team, so it can be assigned again.`
                : t`It has ${issues} open issues. They stay in the project with no team, so they can be assigned again.`}
            </p>
          )
        )}
        {error && (
          <p role="alert" className="text-sm text-destructive">
            {error}
          </p>
        )}
        <DialogFooter>
          <DialogClose render={<Button variant="outline" disabled={archive.isPending} />}>
            <Trans>Cancel</Trans>
          </DialogClose>
          {below.length === 0 && (
            <Button
              variant="destructive"
              disabled={archive.isPending}
              onClick={() => void confirm()}
            >
              {archive.isPending ? t`Archiving…` : t`Archive ${team.name}`}
            </Button>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
