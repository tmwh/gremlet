import { Button } from "@gremlet/ui/components/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@gremlet/ui/components/dialog";
import { Label } from "@gremlet/ui/components/label";
import { msg } from "@lingui/core/macro";
import { Trans, useLingui } from "@lingui/react/macro";
import { type FormEvent, useId, useRef, useState } from "react";
import { useIntakeSay } from "../company/projects/project-intake";
import { useProjects, useTeam, useTeams } from "../company/queries";
import { type Issue, type IssueCreateInput, useCreateIssue } from "../use-issue-list";

export type NewIssueDraft = { text?: string; projectId?: string; teamId?: string };

const priorities = {
  none: msg`No priority`,
  low: msg`Low`,
  medium: msg`Medium`,
  high: msg`High`,
  urgent: msg`Urgent`,
} satisfies Record<NonNullable<IssueCreateInput["priority"]>, ReturnType<typeof msg>>;

const controlClass =
  "w-full min-w-0 rounded-lg border border-input bg-background px-2.5 py-1.5 text-base outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 disabled:opacity-50 sm:text-sm";

export function NewIssueDialog({
  draft,
  onClose,
  onCreated,
}: {
  draft: NewIssueDraft;
  onClose(): void;
  onCreated(issue: Issue): void;
}) {
  const { i18n, t } = useLingui();
  const id = useId();
  const form = useRef<HTMLFormElement>(null);
  const textarea = useRef<HTMLTextAreaElement>(null);
  const projectSelect = useRef<HTMLSelectElement>(null);
  const submitting = useRef(false);
  const [text, setText] = useState(draft.text ?? "");
  const [projectId, setProjectId] = useState(draft.projectId ?? "");
  const [teamId, setTeamId] = useState(draft.teamId ?? "");
  const [priority, setPriority] = useState<keyof typeof priorities>("medium");
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<"title" | "length" | "description" | "project" | "create">();
  const projectsQuery = useProjects();
  const teamProjectQuery = useTeam(!projectId ? teamId : "");
  const resolvingProject = Boolean(!projectId && teamId && teamProjectQuery.isPending);
  const projects = projectsQuery.data?.filter((project) => !project.archived_at) ?? [];
  const project =
    projects.find((project) => project.id === (projectId || teamProjectQuery.data?.project_id)) ??
    (!resolvingProject && projects.length === 1 ? projects[0] : undefined);
  const teamsQuery = useTeams(project?.id);
  const teams =
    teamsQuery.data?.filter(
      (team) => team.project_id === project?.id && !team.archived_at && !team.dismissed_at,
    ) ?? [];
  const team = teams.find((team) => team.id === teamId);
  const intakeSay = useIntakeSay(project?.id ?? "");
  const unresolvedTeam = Boolean(teamId && project && !teamsQuery.data);
  const create = useCreateIssue();
  const textError = error === "title" || error === "length" || error === "description";

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (submitting.current || resolvingProject || unresolvedTeam || !projects.length) return;

    const [firstLine = "", ...rest] = text.split(/\r\n?|\n/);
    const title = firstLine.trim();
    const description = rest.join("\n").trim();
    const titleTooLong = [...title].length > 500;
    if (!title || titleTooLong || [...description].length > 100_000) {
      setError(!title ? "title" : titleTooLong ? "length" : "description");
      textarea.current?.focus();
      return;
    }
    if (!project) {
      setError("project");
      projectSelect.current?.focus();
      return;
    }

    submitting.current = true;
    setPending(true);
    setError(undefined);
    let issue: Issue;
    try {
      issue = await create.mutateAsync({
        title,
        description: description || undefined,
        project_id: project.id,
        assignee_team_id: team?.id,
        priority,
      });
    } catch {
      submitting.current = false;
      setPending(false);
      setError("create");
      return;
    }
    if (form.current) onCreated(issue);
  }

  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open && !submitting.current) onClose();
      }}
    >
      <DialogContent
        initialFocus={textarea}
        finalFocus={false}
        showCloseButton={!pending}
        onKeyDown={(event) => {
          if (
            event.key === "Enter" &&
            (event.metaKey || event.ctrlKey) &&
            !event.nativeEvent.isComposing
          ) {
            event.preventDefault();
            form.current?.requestSubmit();
          }
        }}
        className="max-h-[calc(100dvh-2rem)] overflow-y-auto max-sm:inset-x-0 max-sm:top-auto max-sm:bottom-0 max-sm:max-w-none max-sm:translate-none max-sm:rounded-b-none max-sm:pb-[max(1rem,env(safe-area-inset-bottom))] sm:max-w-xl"
      >
        <DialogHeader className="pr-8">
          <DialogTitle>
            <Trans>New issue</Trans>
          </DialogTitle>
          <DialogDescription>
            <Trans>The first line becomes the title. Add details on the lines below.</Trans>
          </DialogDescription>
        </DialogHeader>
        <form ref={form} onSubmit={submit} className="space-y-4" aria-busy={pending}>
          <fieldset disabled={pending} className="min-w-0 space-y-4">
            <div className="space-y-2">
              <Label htmlFor={`${id}-text`}>
                <Trans>What needs doing?</Trans>
              </Label>
              <textarea
                ref={textarea}
                id={`${id}-text`}
                value={text}
                rows={4}
                className={controlClass}
                placeholder={t`One sentence is enough.`}
                aria-invalid={textError || undefined}
                aria-describedby={textError ? `${id}-error` : undefined}
                onChange={(event) => {
                  setText(event.target.value);
                  if (textError) setError(undefined);
                }}
              />
            </div>
            <div className="grid gap-3 sm:grid-cols-3">
              <div className="min-w-0 space-y-2">
                <Label htmlFor={`${id}-project`}>
                  <Trans>Project</Trans>
                </Label>
                <select
                  ref={projectSelect}
                  id={`${id}-project`}
                  className={controlClass}
                  value={project?.id ?? ""}
                  disabled={!projects.length}
                  aria-invalid={error === "project" || undefined}
                  aria-describedby={error === "project" ? `${id}-error` : undefined}
                  onChange={(event) => {
                    setProjectId(event.target.value);
                    setTeamId("");
                    if (error === "project") setError(undefined);
                  }}
                >
                  {!project && <option value="" disabled>{t`Choose a project`}</option>}
                  {projects.map((option) => (
                    <option key={option.id} value={option.id}>
                      {option.name}
                    </option>
                  ))}
                </select>
              </div>
              <div className="min-w-0 space-y-2">
                <Label htmlFor={`${id}-team`}>
                  <Trans>Team</Trans>
                </Label>
                <select
                  id={`${id}-team`}
                  className={controlClass}
                  value={team?.id ?? (unresolvedTeam ? teamId : "")}
                  disabled={!project}
                  onChange={(event) => setTeamId(event.target.value)}
                >
                  <option value="">{intakeSay ? t`Intake decides` : t`Unassigned`}</option>
                  {unresolvedTeam && <option value={teamId}>{t`Selected team`}</option>}
                  {teams.map((option) => (
                    <option key={option.id} value={option.id}>
                      {option.name}
                    </option>
                  ))}
                </select>
              </div>
              <div className="min-w-0 space-y-2">
                <Label htmlFor={`${id}-priority`}>
                  <Trans>Priority</Trans>
                </Label>
                <select
                  id={`${id}-priority`}
                  className={controlClass}
                  value={priority}
                  onChange={(event) => setPriority(event.target.value as keyof typeof priorities)}
                >
                  {Object.entries(priorities).map(([value, label]) => (
                    <option key={value} value={value}>
                      {i18n._(label)}
                    </option>
                  ))}
                </select>
              </div>
            </div>
          </fieldset>
          {!projectsQuery.data && projectsQuery.isError ? (
            <div className="flex items-center justify-between gap-2" role="status">
              <Trans>Could not load projects.</Trans>
              <Button type="button" variant="outline" onClick={() => void projectsQuery.refetch()}>
                <Trans>Retry</Trans>
              </Button>
            </div>
          ) : projectsQuery.isPending ? (
            <p role="status" className="text-muted-foreground">
              <Trans>Loading projects…</Trans>
            </p>
          ) : !projects.length ? (
            <p role="status" className="text-muted-foreground">
              <Trans>Add a project before creating an issue.</Trans>
            </p>
          ) : resolvingProject ? (
            <p role="status" className="text-muted-foreground">
              <Trans>Finding the team’s project…</Trans>
            </p>
          ) : project && !teamsQuery.data && teamsQuery.isError ? (
            <div className="flex items-center justify-between gap-2" role="status">
              <Trans>Could not load teams.</Trans>
              <Button type="button" variant="outline" onClick={() => void teamsQuery.refetch()}>
                <Trans>Retry</Trans>
              </Button>
            </div>
          ) : project && teamsQuery.isPending ? (
            <p role="status" className="text-muted-foreground">
              <Trans>Loading teams…</Trans>
            </p>
          ) : project && !team ? (
            <p role="status" className="text-muted-foreground">
              {teamId ? (
                <Trans>The selected team is unavailable. This issue will be unassigned.</Trans>
              ) : !teams.length ? (
                <Trans>This project has no teams. This issue will be unassigned.</Trans>
              ) : intakeSay ? (
                <Trans>Nobody is picked. {intakeSay}</Trans>
              ) : (
                <Trans>This issue will be unassigned.</Trans>
              )}
            </p>
          ) : null}
          {error && (
            <p role="alert" id={`${id}-error`} className="text-destructive">
              {error === "title" && <Trans>Write what needs doing on the first line.</Trans>}
              {error === "length" && <Trans>Keep the first line to 500 characters or fewer.</Trans>}
              {error === "description" && (
                <Trans>Keep the description to 100,000 characters or fewer.</Trans>
              )}
              {error === "project" && <Trans>Choose a project.</Trans>}
              {error === "create" && <Trans>Could not create the issue. Try again.</Trans>}
            </p>
          )}
          <DialogFooter className="max-sm:-mb-[max(1rem,env(safe-area-inset-bottom))] max-sm:pb-[max(1rem,env(safe-area-inset-bottom))] sm:items-center">
            <p className="grow text-xs text-muted-foreground">
              {project && <Trans>The issue key gets the {project.key} prefix when created.</Trans>}
            </p>
            <Button
              type="submit"
              disabled={pending || resolvingProject || unresolvedTeam || !projects.length}
              aria-keyshortcuts="Meta+Enter Control+Enter"
            >
              {pending ? t`Creating issue…` : team ? t`Give to ${team.name}` : t`Create issue`}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
