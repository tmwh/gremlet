import { Button } from "@gremlet/ui/components/button";
import { Card, CardContent, CardHeader } from "@gremlet/ui/components/card";
import { Trans, useLingui } from "@lingui/react/macro";
import { type ReactNode, useId, useState } from "react";
import { type Team, useProject } from "../queries";
import { controlClass, Field } from "../teams/fields";
import { PolicyEditor } from "./policy-editor";
import { PolicyValues } from "./policy-values";
import {
  useCanEditWorkspacePolicy,
  useResolvedWorkspacePolicy,
  useWorkers,
  useWorkspacePolicy,
} from "./queries";

export function TeamPolicy({ team }: { team: Team }) {
  const headingId = useId();
  const project = useProject(team.project_id);

  return (
    <section aria-labelledby={headingId}>
      <Card>
        <CardHeader>
          <h2 id={headingId} className="text-base font-semibold">
            <Trans>Workspace policy</Trans>
          </h2>
        </CardHeader>
        <CardContent>
          {project.data ? (
            project.data.repositories.length > 0 ? (
              <TeamPolicyDetails
                team={team}
                readOnly={Boolean(
                  project.data.archived_at || team.archived_at || team.dismissed_at,
                )}
              />
            ) : (
              <p className="text-muted-foreground">
                <Trans>
                  This project has no repository, so there’s no workspace policy to configure.
                </Trans>
              </p>
            )
          ) : project.isError ? (
            <LoadError retry={() => void project.refetch()}>
              <Trans>Could not load this team’s project.</Trans>
            </LoadError>
          ) : (
            <p role="status" className="text-muted-foreground">
              <Trans>Loading project…</Trans>
            </p>
          )}
        </CardContent>
      </Card>
    </section>
  );
}

function TeamPolicyDetails({ team, readOnly }: { team: Team; readOnly: boolean }) {
  const projectId = team.project_id;
  const policy = useWorkspacePolicy(projectId);
  const resolved = useResolvedWorkspacePolicy(projectId, { team_id: team.id });
  const canEdit = useCanEditWorkspacePolicy() && !readOnly;

  if (!policy.data || !resolved.data) {
    return policy.isError || resolved.isError ? (
      <LoadError
        retry={() => {
          if (policy.isError) void policy.refetch();
          if (resolved.isError) void resolved.refetch();
        }}
      >
        <Trans>Could not load this team’s workspace policy.</Trans>
      </LoadError>
    ) : (
      <p role="status" className="text-muted-foreground">
        <Trans>Loading workspace policy…</Trans>
      </p>
    );
  }

  const stored = policy.data.overrides.find(
    (override) => override.scope === "team" && override.team_id === team.id,
  );

  return (
    <div className="grid gap-4">
      <p className="text-muted-foreground">
        <Trans>
          This team inherits the project’s policy. Team overrides take precedence over worker and
          project settings. Paths are added to inherited paths.
        </Trans>
      </p>
      {canEdit && (
        <details className="rounded-lg border">
          <summary className="cursor-pointer rounded-lg px-3 py-2 font-medium">
            <Trans>Effective team policy</Trans>
          </summary>
          <div className="border-t p-3">
            <PolicyValues resolved={resolved.data} />
          </div>
        </details>
      )}
      <PolicyEditor
        projectId={projectId}
        scope={{ team_id: team.id }}
        stored={stored ?? null}
        resolved={resolved.data}
        canEdit={canEdit}
      />
      <TeamWorkerPreview projectId={projectId} teamId={team.id} />
    </div>
  );
}

function TeamWorkerPreview({ projectId, teamId }: { projectId: string; teamId: string }) {
  const { t } = useLingui();
  const workerFieldId = useId();
  const [workerId, setWorkerId] = useState("");
  const workers = useWorkers();
  const options = workers.data?.filter((worker) => worker.status !== "revoked") ?? [];
  const selected = options.find((worker) => worker.id === workerId);
  const resolved = useResolvedWorkspacePolicy(
    projectId,
    { team_id: teamId, worker_id: selected?.id },
    Boolean(selected),
  );

  return (
    <div className="grid gap-3 border-t pt-4">
      {options.length ? (
        <Field id={workerFieldId} label={<Trans>Preview on a worker</Trans>}>
          <select
            id={workerFieldId}
            className={`${controlClass} sm:max-w-xs`}
            value={selected?.id ?? ""}
            onChange={(event) => setWorkerId(event.target.value)}
          >
            <option value="">{t`Select a worker`}</option>
            {options.map((worker) => (
              <option key={worker.id} value={worker.id}>
                {worker.hostname}
              </option>
            ))}
          </select>
        </Field>
      ) : workers.data ? (
        <p className="text-muted-foreground">
          <Trans>No workers to preview.</Trans>
        </p>
      ) : workers.isError ? (
        <LoadError retry={() => void workers.refetch()}>
          <Trans>Could not load workers for the preview.</Trans>
        </LoadError>
      ) : (
        <p role="status" className="text-muted-foreground">
          <Trans>Loading workers…</Trans>
        </p>
      )}
      {selected && (
        <div className="grid gap-3">
          <h3 className="font-semibold">
            <Trans>Effective policy on this worker</Trans>
          </h3>
          {resolved.data ? (
            <PolicyValues resolved={resolved.data} />
          ) : resolved.isError ? (
            <LoadError retry={() => void resolved.refetch()}>
              <Trans>Could not load the effective policy on this worker.</Trans>
            </LoadError>
          ) : (
            <p role="status" className="text-muted-foreground">
              <Trans>Loading effective policy…</Trans>
            </p>
          )}
        </div>
      )}
    </div>
  );
}

function LoadError({ children, retry }: { children: ReactNode; retry: () => void }) {
  return (
    <div className="flex flex-wrap items-center gap-2">
      <p role="alert">{children}</p>
      <Button type="button" size="sm" variant="outline" onClick={retry}>
        <Trans>Try again</Trans>
      </Button>
    </div>
  );
}
