import { Button } from "@gremlet/ui/components/button";
import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useId, useState } from "react";
import { Markdown } from "../../issue-view/markdown";
import { parseBlocks } from "../../issue-view/markdown-model";
import { type Project, useCompany } from "../queries";
import { ProjectRules } from "../rules/organization-rules";
import { controlClass } from "../teams/fields";

function useSaveInstructions(projectId: string) {
  const company = useCompany();
  const cache = useQueryClient();
  return useMutation({
    mutationFn: async (instructions: string) => {
      const { client, header } = company.request();
      const { response, error } = await client.POST("/v1/projects/{project_id}/update", {
        params: { header, path: { project_id: projectId } },
        body: { instructions },
      });
      if (!response.ok)
        throw new Error((error as { detail?: string } | undefined)?.detail || response.statusText);
    },
    onSettled: () => cache.invalidateQueries({ queryKey: company.key("project", projectId) }),
  });
}

function Instructions({ project, readOnly }: { project: Project; readOnly: boolean }) {
  const { t } = useLingui();
  const id = useId();
  const save = useSaveInstructions(project.id);
  const [draft, setDraft] = useState<string | null>(null);
  const text = project.instructions.trim();
  return (
    <section aria-label={t`Instructions`} className="grid gap-3" data-project-instructions>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 className="text-lg font-semibold">
          <Trans>Instructions</Trans>
        </h2>
        {!readOnly && draft === null && !project.archived_at && (
          <Button size="sm" variant="outline" onClick={() => setDraft(project.instructions)}>
            <Trans>Edit instructions</Trans>
          </Button>
        )}
      </div>
      <p className="text-sm text-muted-foreground">
        <Trans>Every team in the project reads these, before its own rules.</Trans>
      </p>
      {draft !== null ? (
        <form
          className="grid gap-2"
          onSubmit={(event) => {
            event.preventDefault();
            save.mutate(draft, { onSuccess: () => setDraft(null) });
          }}
        >
          <label htmlFor={id} className="text-sm">
            <Trans>Instructions, in Markdown</Trans>
          </label>
          <textarea
            id={id}
            className={`${controlClass} min-h-40 resize-y font-mono text-xs leading-5`}
            value={draft}
            onChange={(event) => setDraft(event.target.value)}
          />
          {save.error && (
            <p role="alert" className="text-sm text-destructive">
              {save.error.message}
            </p>
          )}
          <div className="flex flex-wrap gap-2">
            <Button type="submit" size="sm" disabled={save.isPending}>
              <Trans>Save instructions</Trans>
            </Button>
            <Button
              type="button"
              size="sm"
              variant="outline"
              disabled={save.isPending}
              onClick={() => setDraft(null)}
            >
              <Trans>Cancel</Trans>
            </Button>
          </div>
        </form>
      ) : text === "" ? (
        <p className="text-sm text-muted-foreground" data-project-instructions-empty>
          <Trans>The project has no instructions yet.</Trans>
        </p>
      ) : (
        <div className="rounded-lg border p-3">
          <Markdown blocks={parseBlocks(project.instructions).map((entry) => entry.block)} />
        </div>
      )}
      {readOnly && (
        <p className="text-sm text-muted-foreground" data-read-only>
          <Trans>Only owners and admins can change the project’s instructions.</Trans>
        </p>
      )}
    </section>
  );
}

/** The project's Context tab: what its teams are told, as the project owns it. */
export function ProjectContext({ project }: { project: Project }) {
  const company = useCompany();
  const readOnly = company.role !== "owner" && company.role !== "admin";
  return (
    <div className="grid gap-8" data-project-context>
      <Instructions project={project} readOnly={readOnly} />
      <ProjectRules projectId={project.id} />
      <p className="text-sm text-muted-foreground">
        <Trans>Memory belongs to a team: open a team to read what it remembers.</Trans>
      </p>
    </div>
  );
}
