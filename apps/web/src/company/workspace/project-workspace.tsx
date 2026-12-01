import type { components } from "@gremlet/api-client";
import { Badge } from "@gremlet/ui/components/badge";
import { Button } from "@gremlet/ui/components/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@gremlet/ui/components/dialog";
import { Trans, useLingui } from "@lingui/react/macro";
import { FolderGit2, Server, UsersRound } from "lucide-react";
import { type ReactNode, useContext, useId, useRef, useState } from "react";
import { ApiSessionContext } from "../../api-session";
import { type Project, useTeams } from "../queries";
import { controlClass, Field } from "../teams/fields";
import { formatBytes, formatDuration, repositoryLabel } from "./format";
import { PolicyEditor } from "./policy-editor";
import { afterIssueLabels, fetchLabels, modeLabels, PolicyValues } from "./policy-values";
import {
  useCanEditWorkspacePolicy,
  useResolvedWorkspacePolicy,
  useWorkers,
  useWorkspacePolicy,
} from "./queries";
import { WorkerRepositories } from "./worker-repositories";

type Schemas = components["schemas"];
type OverrideKind = "team" | "worker";
type OverrideDialog = { kind: OverrideKind; id?: string };
type Option = { id: string; name: string };

export function ProjectWorkspace({ project }: { project: Project }) {
  if (project.repositories.length > 0) return <RepositoryWorkspace project={project} />;

  return (
    <section className="flex items-start gap-3 rounded-lg border p-5">
      <FolderGit2 aria-hidden className="mt-0.5 size-5 shrink-0 text-muted-foreground" />
      <div className="space-y-1">
        <h2 className="font-display text-xl tracking-tight">
          <Trans>No repository</Trans>
        </h2>
        <p className="text-sm text-muted-foreground">
          <Trans>
            This project has no repository. There is nothing to fetch or check out on workers.
          </Trans>
        </p>
      </div>
    </section>
  );
}

function RepositoryWorkspace({ project }: { project: Project }) {
  const { t } = useLingui();
  const policy = useWorkspacePolicy(project.id);
  const workers = useWorkers();
  const teams = useTeams(project.id);
  const canManage = useCanEditWorkspacePolicy();
  const canEdit = canManage && !project.archived_at;
  const memberId = useContext(ApiSessionContext)?.memberId;
  const [dialog, setDialog] = useState<OverrideDialog>();
  const opener = useRef<HTMLButtonElement>(null);
  const workersById = new Map(workers.data?.map((worker) => [worker.id, worker.hostname]));
  const workerOptions =
    workers.data
      ?.filter((worker) => !worker.revoked_at && worker.status !== "revoked")
      .map((worker) => ({ id: worker.id, name: worker.hostname })) ?? [];
  const teamOptions = teams.data ?? [];
  const repositories = new Map(
    project.repositories.map((repo) => [repo.id, repositoryLabel(repo.remote_url, repo.id)]),
  );

  function openOverride(button: HTMLButtonElement, kind: OverrideKind, id?: string) {
    opener.current = button;
    setDialog({ kind, id });
  }

  return (
    <div className="space-y-7">
      <header className="space-y-1">
        <h2 className="font-display text-2xl tracking-tight">
          <Trans>Workspace settings</Trans>
        </h2>
        <p className="text-sm text-muted-foreground">
          <Trans>
            How this project’s repositories reach a worker, how much is fetched, and how much disk
            they may use. A worker or a team can differ where it needs to.
          </Trans>
        </p>
      </header>
      {policy.data ? (
        <>
          <PolicyEditor
            projectId={project.id}
            scope={{}}
            stored={policy.data.project ?? null}
            resolved={policy.data.resolved}
            canEdit={canEdit}
          />
          <section className="rounded-lg border">
            <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3">
              <h3 className="font-display text-xl tracking-tight">
                <Trans>Where it differs</Trans>
              </h3>
              {canEdit && (
                <div className="flex flex-wrap gap-2">
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={!workers.data}
                    onClick={(event) => openOverride(event.currentTarget, "worker")}
                  >
                    <Trans>For a worker</Trans>
                  </Button>
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={!teams.data}
                    onClick={(event) => openOverride(event.currentTarget, "team")}
                  >
                    <Trans>For a team</Trans>
                  </Button>
                </div>
              )}
            </div>
            {policy.data.overrides.length === 0 ? (
              <p className="border-t px-4 py-3 text-sm text-muted-foreground">
                <Trans>No worker or team overrides.</Trans>
              </p>
            ) : (
              <ul className="divide-y border-t">
                {policy.data.overrides.map((override) => {
                  const worker = override.scope === "worker";
                  const id = worker ? override.worker_id : override.team_id;
                  if (override.scope === "project" || !id) return null;
                  const name =
                    (worker
                      ? workersById.get(id)
                      : teamOptions.find((team) => team.id === id)?.name) ?? id;
                  const Icon = worker ? Server : UsersRound;
                  return (
                    <li
                      key={`${override.scope}:${id}`}
                      className="flex items-start justify-between gap-3 px-4 py-3"
                    >
                      <div className="min-w-0 space-y-2 text-sm">
                        <div className="flex flex-wrap items-center gap-2">
                          <Icon aria-hidden className="size-4 shrink-0 text-muted-foreground" />
                          <span className="font-semibold wrap-anywhere">{name}</span>
                          <span className="text-muted-foreground">
                            {worker ? <Trans>Worker</Trans> : <Trans>Team</Trans>}
                          </span>
                        </div>
                        <OverrideSummary settings={override.settings} repositories={repositories} />
                        {override.set_by_member_id && (
                          <p className="text-xs wrap-anywhere text-muted-foreground">
                            {override.set_by_member_id === memberId ? (
                              <Trans>Set by you</Trans>
                            ) : (
                              <Trans>Set by {override.set_by_member_id}</Trans>
                            )}
                          </p>
                        )}
                      </div>
                      <Button
                        aria-label={
                          canEdit ? t`Edit override for ${name}` : t`View override for ${name}`
                        }
                        variant="ghost"
                        size="sm"
                        onClick={(event) =>
                          openOverride(event.currentTarget, worker ? "worker" : "team", id)
                        }
                      >
                        {canEdit ? <Trans>Edit</Trans> : <Trans>View</Trans>}
                      </Button>
                    </li>
                  );
                })}
              </ul>
            )}
            <p className="border-t px-4 py-3 text-sm text-muted-foreground">
              <Trans>
                The most specific setting wins: a team’s over a worker’s, a worker’s over the
                project’s.
              </Trans>
            </p>
            <PolicyLookup projectId={project.id} teams={teamOptions} workers={workerOptions} />
          </section>
          <Dialog open={!!dialog} onOpenChange={(open) => !open && setDialog(undefined)}>
            <DialogContent
              className="max-h-[calc(100dvh-2rem)] overflow-y-auto sm:max-w-3xl"
              finalFocus={() => (opener.current?.isConnected ? opener.current : true)}
            >
              {dialog && (
                <OverrideForm
                  key={`${dialog.kind}:${dialog.id ?? ""}`}
                  projectId={project.id}
                  target={dialog}
                  options={dialog.kind === "worker" ? workerOptions : teamOptions}
                  overrides={policy.data.overrides}
                  canEdit={canEdit}
                  onSaved={() => setDialog(undefined)}
                />
              )}
            </DialogContent>
          </Dialog>
        </>
      ) : policy.isError ? (
        <LoadError retry={() => void policy.refetch()}>
          <Trans>Could not load workspace policy.</Trans>
        </LoadError>
      ) : (
        <p role="status" className="text-sm text-muted-foreground">
          <Trans>Loading workspace policy…</Trans>
        </p>
      )}
      {!workers.data && workers.isError && (
        <LoadError retry={() => void workers.refetch()}>
          <Trans>Could not load workers.</Trans>
        </LoadError>
      )}
      {!teams.data && teams.isError && (
        <LoadError retry={() => void teams.refetch()}>
          <Trans>Could not load teams.</Trans>
        </LoadError>
      )}
      <WorkerRepositories projectId={project.id} workers={workersById} />
    </div>
  );
}

function PolicyLookup({
  projectId,
  teams,
  workers,
}: {
  projectId: string;
  teams: Schemas["Team"][];
  workers: Option[];
}) {
  const [teamId, setTeamId] = useState("");
  const [workerId, setWorkerId] = useState("");
  const team = teams.find((entry) => entry.id === teamId);
  const worker = workers.find((entry) => entry.id === workerId);

  return (
    <section className="space-y-3 border-t px-4 py-4">
      <h4 className="font-display text-lg tracking-tight">
        <Trans>What applies to</Trans>
      </h4>
      <div className="grid gap-3 sm:grid-cols-2">
        <TargetSelect kind="team" value={team?.id ?? ""} options={teams} onChange={setTeamId} />
        <TargetSelect
          kind="worker"
          value={worker?.id ?? ""}
          options={workers}
          onChange={setWorkerId}
        />
      </div>
      <ResolvedLookup projectId={projectId} team={team} workerId={worker?.id} />
    </section>
  );
}

function ResolvedLookup({
  projectId,
  team,
  workerId,
}: {
  projectId: string;
  team?: Schemas["Team"];
  workerId?: string;
}) {
  const resolved = useResolvedWorkspacePolicy(projectId, {
    team_id: team?.id,
    worker_id: workerId,
  });
  if (resolved.isError && !resolved.data) {
    return (
      <LoadError retry={() => void resolved.refetch()}>
        <Trans>Could not resolve workspace policy.</Trans>
      </LoadError>
    );
  }
  if (!resolved.data)
    return (
      <p role="status" className="text-sm text-muted-foreground">
        <Trans>Resolving workspace policy…</Trans>
      </p>
    );

  return (
    <>
      <PolicyValues resolved={resolved.data} />
      {team && (
        <p className="text-sm text-muted-foreground">
          {team.repo_access === "read" ? (
            <Trans>This team has read-only repository access.</Trans>
          ) : team.repo_access === "none" ? (
            <Trans>This team has no repository access.</Trans>
          ) : (
            <Trans>This team has write access and uses the checkout mode shown above.</Trans>
          )}
        </p>
      )}
    </>
  );
}

function OverrideForm({
  projectId,
  target,
  options,
  overrides,
  canEdit,
  onSaved,
}: {
  projectId: string;
  target: OverrideDialog;
  options: Option[];
  overrides: Schemas["WorkspacePolicy"][];
  canEdit: boolean;
  onSaved: () => void;
}) {
  const [selected, setSelected] = useState("");
  const id = target.id ?? selected;
  const overrideId = target.kind === "team" ? "team_id" : "worker_id";
  const available = options.filter(
    (option) => !overrides.some((override) => override[overrideId] === option.id),
  );
  const selectedId = target.id || options.some((option) => option.id === id) ? id : "";
  const scope = selectedId ? { [overrideId]: selectedId } : {};
  const stored = overrides.find((override) => override[overrideId] === selectedId) ?? null;
  const resolved = useResolvedWorkspacePolicy(projectId, scope, !!selectedId);
  const name = target.id && (options.find((option) => option.id === target.id)?.name ?? target.id);

  return (
    <>
      <DialogHeader className="pr-9">
        <DialogTitle>
          {target.kind === "worker" ? <Trans>For a worker</Trans> : <Trans>For a team</Trans>}
        </DialogTitle>
        <DialogDescription>
          {name ? (
            <Trans>Workspace settings for {name}.</Trans>
          ) : (
            <Trans>Choose where these workspace settings should differ.</Trans>
          )}
        </DialogDescription>
      </DialogHeader>
      {!target.id &&
        (available.length ? (
          <TargetSelect
            kind={target.kind}
            value={selectedId}
            options={available}
            onChange={setSelected}
            add
          />
        ) : (
          <p className="text-sm text-muted-foreground">
            {target.kind === "worker" ? (
              <Trans>No workers are available to add.</Trans>
            ) : (
              <Trans>No teams are available to add.</Trans>
            )}
          </p>
        ))}
      {selectedId &&
        (resolved.data ? (
          <PolicyEditor
            key={selectedId}
            projectId={projectId}
            scope={scope}
            stored={stored}
            resolved={resolved.data}
            canEdit={canEdit}
            onSaved={onSaved}
          />
        ) : resolved.isError ? (
          <LoadError retry={() => void resolved.refetch()}>
            <Trans>Could not load the settings for this override.</Trans>
          </LoadError>
        ) : (
          <p role="status" className="text-sm text-muted-foreground">
            <Trans>Loading override settings…</Trans>
          </p>
        ))}
    </>
  );
}

function TargetSelect({
  kind,
  value,
  options,
  onChange,
  add = false,
}: {
  kind: OverrideKind;
  value: string;
  options: Option[];
  onChange: (id: string) => void;
  add?: boolean;
}) {
  const id = useId();
  const { t } = useLingui();
  const team = kind === "team";
  return (
    <Field id={id} label={team ? <Trans>Team</Trans> : <Trans>Worker</Trans>}>
      <select
        id={id}
        value={value}
        className={controlClass}
        onChange={(event) => onChange(event.target.value)}
      >
        <option value="">
          {team ? (add ? t`Choose a team` : t`Any team`) : add ? t`Choose a worker` : t`Any worker`}
        </option>
        {options.map((option) => (
          <option key={option.id} value={option.id}>
            {option.name}
          </option>
        ))}
      </select>
    </Field>
  );
}

function OverrideSummary({
  settings,
  repositories,
}: {
  settings: Schemas["PolicyFields"];
  repositories: Map<string, string>;
}) {
  const { t, i18n } = useLingui();
  const list = new Intl.ListFormat(i18n.locale);
  const chips: [string, string][] = [];
  if (settings.mode) chips.push(["mode", t`Checkouts: ${t(modeLabels[settings.mode])}`]);
  if (settings.max_workspaces != null)
    chips.push(["max", t`Workspace limit: ${i18n.number(settings.max_workspaces)}`]);
  if (settings.disk_budget_bytes != null) {
    const budget = formatBytes(settings.disk_budget_bytes, i18n.locale);
    chips.push(["disk", t`Disk budget: ${budget}`]);
  }
  if (settings.after_issue)
    chips.push(["after", t`When an issue closes: ${t(afterIssueLabels[settings.after_issue])}`]);
  if (settings.keep_warm != null)
    chips.push(["warm", t`Workspaces to keep warm: ${i18n.number(settings.keep_warm)}`]);
  if (settings.ignored_files) {
    const action = settings.ignored_files === "keep" ? t`Keep` : t`Clean`;
    chips.push(["ignored", t`Build output: ${action}`]);
  }
  if (settings.max_cold_wait_seconds != null) {
    const wait = formatDuration(settings.max_cold_wait_seconds * 1000, i18n.locale);
    chips.push(["wait", t`Wait for a worker with the repository: ${wait}`]);
  }
  if (settings.fetch) chips.push(["fetch", t`What is fetched: ${t(fetchLabels[settings.fetch])}`]);
  if (settings.fetch_depth != null)
    chips.push(["depth", t`Commits kept: ${i18n.number(settings.fetch_depth)}`]);
  if (settings.sparse_paths.length)
    chips.push(["paths", t`Paths: ${list.format(settings.sparse_paths)}`]);
  for (const repo of settings.repositories) {
    const name = repositories.get(repo.repository_id) ?? repo.repository_id;
    if (repo.fetch)
      chips.push([`${repo.repository_id}:fetch`, t`${name}: ${t(fetchLabels[repo.fetch])}`]);
    if (repo.fetch_depth != null)
      chips.push([
        `${repo.repository_id}:depth`,
        t`${name} commits kept: ${i18n.number(repo.fetch_depth)}`,
      ]);
    if (repo.sparse_paths.length)
      chips.push([
        `${repo.repository_id}:paths`,
        t`${name} paths: ${list.format(repo.sparse_paths)}`,
      ]);
  }

  return chips.length > 0 ? (
    <ul className="flex flex-wrap gap-1.5">
      {chips.map(([key, label]) => (
        <li key={key} className="min-w-0 max-w-full">
          <Badge
            variant="secondary"
            className="h-auto max-w-full whitespace-normal wrap-anywhere text-start"
          >
            {label}
          </Badge>
        </li>
      ))}
    </ul>
  ) : (
    <p className="text-sm text-muted-foreground">
      <Trans>No settings differ.</Trans>
    </p>
  );
}

function LoadError({ children, retry }: { children: ReactNode; retry: () => void }) {
  return (
    <div className="flex flex-wrap items-center gap-3 rounded-lg border p-4 text-sm">
      <p role="alert">{children}</p>
      <Button variant="outline" size="sm" onClick={retry}>
        <Trans>Try again</Trans>
      </Button>
    </div>
  );
}
