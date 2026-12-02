import { Button } from "@gremlet/ui/components/button";
import { DialogFooter } from "@gremlet/ui/components/dialog";
import { Input } from "@gremlet/ui/components/input";
import { Trans, useLingui } from "@lingui/react/macro";
import { type FormEvent, useId, useState } from "react";
import { useMembers, useWorkers } from "../../issue-view/queries";
import { useBudgets } from "../../usage/usage-queries";
import { type Team, useTeams } from "../queries";
import { Field } from "../teams/fields";
import {
  type InstantiatePreview,
  TemplateRefusal,
  useTemplate,
  useTemplateActions,
  useTemplates,
} from "./template-api";
import { reason } from "./template-parts";
import { type PreviewEntry, TemplatePreview } from "./template-preview";

// The template path of hiring: its setup, then the platform's preview of everything it creates,
// and the hire itself against that preview's hash.
export function TemplateHire({
  template,
  projectId,
  parentTeamId,
  onBack,
  onHired,
}: {
  template: string;
  projectId: string;
  parentTeamId?: string;
  onBack: () => void;
  onHired: (team: Team) => void;
}) {
  const { t } = useLingui();
  const id = useId();
  const detail = useTemplate(template).data;
  const actions = useTemplateActions();
  const [name, setName] = useState("");
  const [preview, setPreview] = useState<InstantiatePreview>();
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  const [changed, setChanged] = useState(false);
  const placement = {
    template,
    project_id: projectId,
    ...(parentTeamId && { parent_team_id: parentTeamId }),
    ...(name.trim() && { name: name.trim() }),
  };

  async function review(event?: FormEvent<HTMLFormElement>) {
    event?.preventDefault();
    setPending(true);
    setError("");
    setChanged(false);
    try {
      setPreview(await actions.previewHire(placement));
    } catch (refusal) {
      setError(reason(refusal) || t`Could not prepare the hire. Try again.`);
    } finally {
      setPending(false);
    }
  }

  async function hire() {
    if (!preview) return;
    setPending(true);
    setError("");
    try {
      const { teams } = await actions.hire({ ...placement, preview_hash: preview.hash });
      const [root] = teams;
      if (root) onHired(root);
    } catch (refusal) {
      if (refusal instanceof TemplateRefusal && refusal.code === "preview_changed")
        setChanged(true);
      else setError(reason(refusal) || t`Could not hire the team. Try again.`);
    } finally {
      setPending(false);
    }
  }

  if (!preview) {
    return (
      <form onSubmit={(event) => void review(event)} className="space-y-5" aria-busy={pending}>
        <Field
          id={`${id}-name`}
          label={<Trans>Team name</Trans>}
          hint={<Trans>Leave blank to use the template's name.</Trans>}
        >
          <Input
            id={`${id}-name`}
            value={name}
            maxLength={200}
            placeholder={detail?.version.node.name}
            onChange={(event) => setName(event.target.value)}
            aria-describedby={`${id}-name-hint`}
          />
        </Field>
        {error && (
          <p role="alert" className="text-destructive">
            {error}
          </p>
        )}
        <DialogFooter>
          <Button type="button" variant="outline" disabled={pending} onClick={onBack}>
            <Trans>Back</Trans>
          </Button>
          <Button type="submit" disabled={pending}>
            {pending ? t`Preparing…` : t`Review`}
          </Button>
        </DialogFooter>
      </form>
    );
  }

  const root = preview.teams.find((team) => !team.parent_path) ?? preview.teams[0];
  return (
    <div className="space-y-5" aria-busy={pending} data-hire-review>
      <PreviewTree preview={preview} />
      {changed && (
        <p role="alert" className="text-sm">
          <Trans>Something changed here since this preview. Nothing was hired.</Trans>{" "}
          <Button variant="outline" size="sm" onClick={() => void review()}>
            <Trans>Preview again</Trans>
          </Button>
        </p>
      )}
      {error && (
        <p role="alert" className="text-destructive">
          {error}
        </p>
      )}
      <DialogFooter>
        <Button
          type="button"
          variant="outline"
          disabled={pending}
          onClick={() => setPreview(undefined)}
        >
          <Trans>Back</Trans>
        </Button>
        <Button disabled={pending || changed} onClick={() => void hire()}>
          {pending ? t`Hiring…` : t`Hire ${root?.name ?? ""}`}
        </Button>
      </DialogFooter>
    </div>
  );
}

// The hire's resolved preview in the lists the import shows: each team with the pool it runs in,
// who it reports to and who pays, its range, and the budgets of the project and organization.
export function PreviewTree({ preview }: { preview: InstantiatePreview }) {
  const { t } = useLingui();
  const members = useMembers().data ?? [];
  const workers = useWorkers().data ?? [];
  const known = useTeams().data ?? [];
  const templates = useTemplates(true).data ?? [];
  const budgets = useBudgets();
  const memberName = (id?: string | null) =>
    members.find((member) => member.id === id)?.name ?? t`a member`;
  const projects = new Map(
    preview.teams.flatMap((team) =>
      team.project.id ? [[team.project.id, team.project.name]] : [],
    ),
  );
  const ancestorIds = new Map<string, string>();
  let parentId = preview.teams[0]?.parent_team_id;
  while (parentId && !ancestorIds.has(parentId)) {
    const parent = known.find((team) => team.id === parentId);
    if (!parent) break;
    ancestorIds.set(parent.id, parent.name);
    parentId = parent.parent_team_id;
  }
  const teams: PreviewEntry[] = preview.teams.map((team) => {
    const entry = preview.teams
      .find((parent) => parent.path === team.parent_path)
      ?.children.find((child) => child.key === team.child_key);
    const pool = preview.defaults.find(
      (item) => item.path === team.path && item.field === "target_pool",
    )?.value;
    return {
      path: team.path,
      parentPath: team.parent_path,
      name: team.name,
      teamKey: team.key,
      harness: team.harness,
      project: team.project.new
        ? t`in a new project, ${team.project.name}`
        : t`in ${team.project.name}`,
      range: entry && { min: entry.min_standing, max: entry.max_total },
      pool: team.target_worker_id
        ? t`runs on ${workers.find((worker) => worker.id === team.target_worker_id)?.name ?? t`a named worker`}`
        : team.target_pool
          ? t`runs in the pool ${team.target_pool}`
          : typeof pool === "string"
            ? t`runs in the pool ${pool}, the project's default`
            : team.project.new
              ? t`runs in the new project's default pool`
              : t`runs on any worker, the project's default`,
      reportsTo: team.parent_team_id
        ? (known.find((other) => other.id === team.parent_team_id)?.name ?? t`a team`)
        : team.reports_to_member_id
          ? memberName(team.reports_to_member_id)
          : undefined,
      pays: memberName(team.responsible_member_id),
      repoAccess: team.repo_access,
      grants: team.grants,
      agents: team.agents,
      rules: team.rules,
    };
  });
  const versions = preview.teams
    .filter(
      (team, index, all) =>
        all.findIndex(
          (other) => other.template === team.template && other.version === team.version,
        ) === index,
    )
    .map((team) => ({
      template: team.template,
      name: templates.find((template) => template.slug === team.template)?.name ?? team.template,
      version: team.version,
      state: "hire" as const,
    }));
  const ranges = preview.teams.flatMap((parent) =>
    parent.children.map((entry) => ({
      key: `${parent.path}/${entry.key}`,
      team:
        preview.teams.find(
          (team) => team.parent_path === parent.path && team.child_key === entry.key,
        )?.name ??
        templates.find((template) => template.slug === entry.template)?.name ??
        entry.template,
      parent: parent.name,
      min: entry.min_standing,
      max: entry.max_total,
    })),
  );
  const around = budgets.data
    ?.filter(
      (budget) =>
        !budget.archived_at &&
        (budget.scope === "organization" ||
          (budget.scope === "project" && projects.has(budget.scope_id)) ||
          (budget.scope === "subtree" && ancestorIds.has(budget.scope_id))),
    )
    .map((budget) => ({
      scope:
        budget.scope === "organization"
          ? t`The organization`
          : budget.scope === "subtree"
            ? t`${ancestorIds.get(budget.scope_id)} and the teams below`
            : (projects.get(budget.scope_id) ?? budget.scope_id),
      budget,
    }));
  return (
    <TemplatePreview
      title={<Trans>Everything this creates</Trans>}
      teams={teams}
      versions={versions}
      ranges={ranges}
      budgets={around ?? (budgets.isError ? "unavailable" : "loading")}
      defaults={preview.defaults}
      hiring
    />
  );
}
