import { Button } from "@gremlet/ui/components/button";
import { DialogFooter } from "@gremlet/ui/components/dialog";
import { Input } from "@gremlet/ui/components/input";
import { Trans, useLingui } from "@lingui/react/macro";
import { type FormEvent, useId, useState } from "react";
import type { Team } from "../queries";
import { accessLabels, Field, harnessLabels } from "../teams/fields";
import {
  type AppliedDefault,
  type InstantiatePreview,
  type PreviewAgent,
  type PreviewTeam,
  TemplateRefusal,
  useTemplate,
  useTemplateActions,
} from "./template-api";
import { reason } from "./template-parts";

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

function PreviewTree({ preview }: { preview: InstantiatePreview }) {
  const { i18n } = useLingui();
  const depth = (path: string) => path.split("/").length - 1;
  const newProjects = preview.teams
    .map((team) => team.project)
    .filter(
      (project, index, all) => project.new && all.findIndex((p) => p.key === project.key) === index,
    );
  return (
    <section className="space-y-3">
      <h3 className="font-medium">
        <Trans>Everything this creates</Trans>
      </h3>
      <ul className="space-y-2">
        {preview.teams.map((team) => (
          <li
            key={team.path}
            className="rounded-lg border px-3 py-2 text-sm"
            style={{ marginInlineStart: `${depth(team.path) * 1.25}rem` }}
            data-preview-team={team.name}
          >
            <p className="font-medium">
              {team.name}{" "}
              <span className="font-mono text-xs text-muted-foreground">{team.key}</span>
            </p>
            <p className="text-xs text-muted-foreground">
              {i18n._(harnessLabels[team.harness])} · {i18n._(accessLabels[team.repo_access])} ·{" "}
              {team.project.new ? (
                <Trans>in a new project, {team.project.name}</Trans>
              ) : (
                <Trans>in {team.project.name}</Trans>
              )}
            </p>
            <TeamTerms team={team} preview={preview} />
            <ul className="mt-1 space-y-0.5 text-xs">
              {team.agents.map((agent) => (
                <PreviewAgentLine key={agent.handle ?? agent.name} agent={agent} />
              ))}
            </ul>
            {team.rules.length > 0 && (
              <p className="mt-1 text-xs text-muted-foreground">
                <Trans>Rules: {team.rules.join(", ")}</Trans>
              </p>
            )}
          </li>
        ))}
      </ul>
      {newProjects.length > 0 && (
        <p className="text-sm">
          <Trans>
            New projects:{" "}
            {newProjects.map((project) => `${project.name} (${project.key})`).join(", ")}
          </Trans>
        </p>
      )}
      {preview.defaults.length > 0 && (
        <div className="space-y-1 text-sm" data-preview-defaults>
          <p className="font-medium">
            <Trans>What Gremlet fills in where the template says nothing</Trans>
          </p>
          <ul className="space-y-0.5 text-xs text-muted-foreground">
            {preview.defaults.map((entry) => (
              <DefaultLine key={`${entry.path}-${entry.field}`} entry={entry} />
            ))}
          </ul>
        </div>
      )}
    </section>
  );
}

// What the preview says a team may do and where it runs: its range under the team that hires it,
// its pool, and its grants.
function TeamTerms({ team, preview }: { team: PreviewTeam; preview: InstantiatePreview }) {
  const { t } = useLingui();
  const entry = preview.teams
    .find((parent) => parent.path === team.parent_path)
    ?.children.find((child) => child.key === team.child_key);
  const parts = [
    entry && t`${entry.min_standing} at the start · up to ${entry.max_total}`,
    team.target_pool ? t`runs in the pool ${team.target_pool}` : undefined,
    team.grants.length
      ? t`may: ${team.grants.map((grant) => grant.capability).join(", ")}`
      : t`no grants beyond the defaults`,
  ].filter(Boolean);
  return (
    <p className="text-xs text-muted-foreground" data-preview-terms>
      {parts.join(" · ")}
    </p>
  );
}

function PreviewAgentLine({ agent }: { agent: PreviewAgent }) {
  const { t } = useLingui();
  const parts = [
    agent.role_description || (agent.kind === "lead" ? t`Team lead` : t`Subagent`),
    agent.model || t`the harness's model`,
    agent.effort,
  ].filter(Boolean);
  return (
    <li data-agent={agent.name}>
      <span className="font-medium">{agent.name}</span>
      <span className="text-muted-foreground"> · {parts.join(" · ")}</span>
    </li>
  );
}

export function DefaultLine({ entry }: { entry: AppliedDefault }) {
  const { t } = useLingui();
  const value =
    entry.value === null || entry.value === undefined
      ? t`the harness's own`
      : typeof entry.value === "string"
        ? entry.value
        : JSON.stringify(entry.value);
  return (
    <li>
      <span className="font-mono">{entry.path}</span> · {entry.field}: {value}
      {entry.reason && <> ({entry.reason})</>}
    </li>
  );
}
