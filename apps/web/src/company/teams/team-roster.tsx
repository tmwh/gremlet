import { Badge } from "@gremlet/ui/components/badge";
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
  DialogTrigger,
} from "@gremlet/ui/components/dialog";
import { Input } from "@gremlet/ui/components/input";
import { Skeleton } from "@gremlet/ui/components/skeleton";
import { Trans, useLingui } from "@lingui/react/macro";
import { Plus } from "lucide-react";
import { useState } from "react";
import {
  type Agent,
  type Team,
  useAddAgent,
  useArchiveAgent,
  useModelCatalogue,
  useProject,
  useRoster,
  useUpdateAgent,
} from "../queries";
import {
  accessLabels,
  accessOptions,
  accessRank,
  controlClass,
  Field,
  listItems,
  RepositoryAccessFields,
  repositoryRows,
} from "./fields";
import { Gremlin } from "./gremlin";

export function TeamRoster({ team }: { team: Team }) {
  const { t } = useLingui();
  const roster = useRoster(team.id);
  const [selection, setSelection] = useState<string | null>(null);
  const [dirty, setDirty] = useState(false);
  const editingNew = selection === "new";
  const agents = roster.data ?? team.agents;
  const agent = editingNew ? undefined : (agents.find(({ id }) => id === selection) ?? agents[0]);
  const readOnly = Boolean(team.archived_at || team.dismissed_at);

  return (
    <div className="grid items-start gap-5 lg:grid-cols-[minmax(15rem,1fr)_minmax(0,2fr)]">
      <div>
        <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
          <h2 className="font-semibold">
            <Trans>Agents</Trans>
          </h2>
          {!readOnly && (
            <Button
              size="sm"
              variant="outline"
              disabled={editingNew || dirty}
              onClick={() => setSelection("new")}
            >
              <Plus aria-hidden />
              <Trans>Add subagent</Trans>
            </Button>
          )}
        </div>
        {roster.isError && (
          <p role="status" className="mb-3 text-xs text-muted-foreground">
            <Trans>Couldn’t refresh the roster.</Trans>{" "}
            <Button variant="link" size="sm" onClick={() => void roster.refetch()}>
              <Trans>Try again</Trans>
            </Button>
          </p>
        )}
        {agents.length > 0 ? (
          <ul className="grid gap-1">
            {agents.map((entry) => (
              <li key={entry.id}>
                <button
                  type="button"
                  aria-pressed={entry.id === agent?.id}
                  disabled={dirty && entry.id !== agent?.id}
                  onClick={() => setSelection(entry.id)}
                  className="flex w-full items-center gap-3 rounded-lg border border-transparent p-2 text-start outline-none hover:bg-accent/50 focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-60 aria-pressed:border-border aria-pressed:bg-accent/60"
                >
                  <Gremlin seed={entry.avatar_seed} />
                  <span className="grid min-w-0 flex-1 gap-0.5">
                    <span className="flex flex-wrap items-center gap-2">
                      <span className="font-medium break-all">{entry.name}</span>
                      {entry.kind === "lead" && (
                        <Badge variant="secondary">
                          <Trans>Lead</Trans>
                        </Badge>
                      )}
                    </span>
                    {entry.role_description && (
                      <span className="truncate text-xs text-muted-foreground">
                        {entry.role_description}
                      </span>
                    )}
                    <span className="truncate font-mono text-xs text-muted-foreground">
                      {entry.model || <Trans>Harness default</Trans>}
                    </span>
                    <span className="truncate text-xs text-muted-foreground">
                      {team.disciplines.length > 0
                        ? t`Disciplines, from the team: ${team.disciplines.join(", ")}`
                        : t`No disciplines: this agent has none because the team has none`}
                    </span>
                  </span>
                </button>
              </li>
            ))}
          </ul>
        ) : roster.isPending ? (
          <Skeleton className="h-20 w-full" />
        ) : (
          <p className="text-muted-foreground">
            <Trans>No agents in this roster.</Trans>
          </p>
        )}
      </div>
      {(agent || editingNew) && (
        <AgentEditor
          key={agent?.id ?? "new"}
          agent={agent}
          team={team}
          readOnly={readOnly}
          onDirtyChange={setDirty}
          onSelect={setSelection}
        />
      )}
    </div>
  );
}

function agentFields(agent?: Agent) {
  const access: Team["repo_access"] | "" = agent?.repo_access ?? "";
  return {
    name: agent?.name ?? "",
    handle: agent?.handle ?? "",
    role: agent?.role_description ?? "",
    instructions: agent?.instructions ?? "",
    model: agent?.model ?? "",
    effort: agent?.effort ?? "",
    tools: agent?.tools?.join(", ") ?? "",
    noTools: agent?.tools?.length === 0,
    access,
    repositories: JSON.stringify(agent?.repositories ?? {}),
  };
}

function AgentEditor({
  agent,
  team,
  readOnly,
  onDirtyChange,
  onSelect,
}: {
  agent?: Agent;
  team: Team;
  readOnly: boolean;
  onDirtyChange: (dirty: boolean) => void;
  onSelect: (id: string | null) => void;
}) {
  const { t, i18n } = useLingui();
  const initial = agentFields(agent);
  const [draft, setDraft] = useState<Partial<typeof initial>>({});
  const [error, setError] = useState("");
  const [saved, setSaved] = useState(false);
  const [archiveOpen, setArchiveOpen] = useState(false);
  const models = useModelCatalogue(team.harness);
  const project = useProject(team.project_id);
  const repositories = project.data?.repositories ?? [];
  const ceiling: Record<string, string> = {};
  for (const repository of repositories) {
    ceiling[repository.id] = team.repositories?.[repository.id] ?? team.repo_access;
  }
  const add = useAddAgent(team.id);
  const update = useUpdateAgent(team.id);
  const archive = useArchiveAgent(team.id);
  const busy = add.isPending || update.isPending || archive.isPending;
  const form = { ...initial, ...draft };
  const tools = listItems(form.tools);
  const avatarSeed = agent?.avatar_seed || [...form.name.trim()].slice(0, 64).join("") || team.id;
  const invalidAccess = Boolean(
    draft.access && accessRank[draft.access] > accessRank[team.repo_access],
  );

  function change<K extends keyof typeof initial>(key: K, value: (typeof initial)[K]) {
    const next = { ...draft, [key]: value };
    if (value === initial[key]) delete next[key];
    setDraft(next);
    setSaved(false);
    setError("");
    onDirtyChange(Object.keys(next).length > 0);
  }

  function discard() {
    setDraft({});
    setError("");
    setSaved(false);
    onDirtyChange(false);
    if (!agent) onSelect(null);
  }

  async function save() {
    if (tools.length > 200 || tools.some((tool) => tool.length > 200)) {
      setError(t`Enter at most 200 tool names, each up to 200 characters.`);
      return;
    }
    const toolList = form.noTools ? [] : tools.length ? tools : null;
    setError("");
    try {
      if (agent) {
        await update.mutateAsync({
          agentId: agent.id,
          ...(draft.name !== undefined && { name: form.name.trim() }),
          ...(draft.role !== undefined && { role_description: form.role.trim() }),
          ...(draft.instructions !== undefined && { instructions: form.instructions.trim() }),
          ...(draft.model !== undefined && { model: form.model.trim() || null }),
          ...(draft.effort !== undefined && { effort: form.effort.trim() || null }),
          ...((draft.tools !== undefined || draft.noTools !== undefined) && { tools: toolList }),
          ...(draft.access !== undefined && { repo_access: form.access || null }),
          ...(draft.repositories !== undefined && {
            repositories: repositoryRows(form.repositories),
          }),
        });
        discard();
        setSaved(true);
      } else {
        const created = await add.mutateAsync({
          name: form.name.trim(),
          avatar_seed: avatarSeed,
          handle: form.handle.trim() || null,
          role_description: form.role.trim(),
          instructions: form.instructions.trim(),
          model: form.model.trim() || null,
          effort: form.effort.trim() || null,
          tools: toolList,
          repo_access: form.access || null,
          repositories: repositoryRows(form.repositories),
        });
        onDirtyChange(false);
        onSelect(created.id);
      }
    } catch {
      setError(t`Couldn’t save this agent. Check the fields and try again.`);
    }
  }

  async function archiveAgent(id: string) {
    setError("");
    try {
      await archive.mutateAsync(id);
      setArchiveOpen(false);
      onDirtyChange(false);
      onSelect(null);
    } catch {
      setArchiveOpen(false);
      setError(t`Couldn’t archive this subagent. Try again.`);
    }
  }

  return (
    <Card className="py-4">
      <CardContent>
        <form
          onSubmit={(event) => {
            event.preventDefault();
            void save();
          }}
        >
          <div className="mb-5 flex items-center gap-3">
            <Gremlin seed={avatarSeed} size="large" />
            <div className="min-w-0">
              <h2 className="text-base font-semibold break-all">
                {agent?.name ?? t`New subagent`}
              </h2>
              {agent && (
                <p className="font-mono text-xs break-all text-muted-foreground">{agent.handle}</p>
              )}
            </div>
          </div>
          <fieldset className="grid gap-4" disabled={readOnly || busy}>
            <div className={agent ? "" : "grid gap-4 sm:grid-cols-2"}>
              <Field id="agent-name" label={<Trans>Name</Trans>}>
                <Input
                  id="agent-name"
                  name="name"
                  value={form.name}
                  required
                  maxLength={200}
                  onChange={(event) => change("name", event.target.value)}
                />
              </Field>
              {!agent && (
                <Field
                  id="agent-handle"
                  label={<Trans>Handle</Trans>}
                  hint={<Trans>Leave blank to generate it from the name.</Trans>}
                >
                  <Input
                    id="agent-handle"
                    name="handle"
                    aria-describedby="agent-handle-hint"
                    value={form.handle}
                    maxLength={60}
                    pattern="[a-z0-9]+(?:-[a-z0-9]+)*"
                    onChange={(event) => change("handle", event.target.value)}
                  />
                </Field>
              )}
            </div>
            <Field
              id="agent-role"
              label={<Trans>Role</Trans>}
              hint={
                agent?.kind !== "lead" && (
                  <Trans>The lead reads this to decide when to call the subagent.</Trans>
                )
              }
            >
              <Input
                id="agent-role"
                name="role"
                aria-describedby={agent?.kind !== "lead" ? "agent-role-hint" : undefined}
                value={form.role}
                maxLength={2000}
                onChange={(event) => change("role", event.target.value)}
              />
            </Field>
            <Field id="agent-instructions" label={<Trans>Instructions</Trans>}>
              <textarea
                id="agent-instructions"
                name="instructions"
                className={controlClass}
                rows={4}
                maxLength={50000}
                value={form.instructions}
                onChange={(event) => change("instructions", event.target.value)}
              />
            </Field>
            <div className="grid gap-4 sm:grid-cols-[2fr_1fr]">
              <Field
                id="agent-model"
                label={<Trans>Model</Trans>}
                hint={models.data ? t`${models.data.shape}. ${models.data.note}` : undefined}
              >
                <Input
                  id="agent-model"
                  name="model"
                  aria-describedby={models.data ? "agent-model-hint" : undefined}
                  value={form.model}
                  maxLength={200}
                  placeholder={t`Harness default`}
                  onChange={(event) => change("model", event.target.value)}
                />
              </Field>
              <Field id="agent-effort" label={<Trans>Effort</Trans>}>
                <Input
                  id="agent-effort"
                  name="effort"
                  value={form.effort}
                  maxLength={32}
                  placeholder={t`Harness default`}
                  onChange={(event) => change("effort", event.target.value)}
                />
              </Field>
            </div>
            <Field
              id="agent-tools"
              label={<Trans>Tools</Trans>}
              hint={
                <Trans>
                  Enter tool names separated by commas or new lines. Leave blank for the harness
                  defaults.
                </Trans>
              }
            >
              <textarea
                id="agent-tools"
                name="tools"
                aria-describedby="agent-tools-hint"
                className={controlClass}
                rows={2}
                value={form.tools}
                disabled={form.noTools}
                onChange={(event) => change("tools", event.target.value)}
              />
            </Field>
            <div className="-mt-2 grid gap-2">
              <label className="flex w-fit items-center gap-2 text-sm">
                <input
                  type="checkbox"
                  className="size-4 accent-primary"
                  checked={form.noTools}
                  onChange={(event) => change("noTools", event.target.checked)}
                />
                <Trans>Allow no tools</Trans>
              </label>
              {agent?.kind !== "lead" && (
                <p className="text-xs leading-5 text-muted-foreground">
                  {team.harness === "claude_code" ? (
                    <Trans>Claude Code supports enforcing native tool limits per subagent.</Trans>
                  ) : team.harness === "codex" ? (
                    <Trans>
                      Codex CLI only enforces some per-subagent tool limits. It can disable groups
                      of tools, but does not support a per-subagent allowlist for every tool.
                    </Trans>
                  ) : (
                    <Trans>
                      oh-my-pi can restrict built-in tools per subagent. This list does not restrict
                      tools added by MCP servers or extensions.
                    </Trans>
                  )}
                </p>
              )}
            </div>
            <Field
              id="agent-access"
              label={<Trans>Agent repository access</Trans>}
              hint={<Trans>An agent can only have the team’s access or less.</Trans>}
            >
              <select
                id="agent-access"
                name="repo_access"
                className={controlClass}
                aria-describedby="agent-access-hint"
                value={form.access}
                onChange={(event) => change("access", event.target.value as typeof form.access)}
              >
                <option value="">{t`Inherit team access`}</option>
                {accessOptions
                  .filter(
                    (value) =>
                      value === form.access || accessRank[value] <= accessRank[team.repo_access],
                  )
                  .map((value) => (
                    <option
                      key={value}
                      value={value}
                      disabled={accessRank[value] > accessRank[team.repo_access]}
                    >
                      {i18n._(accessLabels[value])}
                    </option>
                  ))}
              </select>
            </Field>
            <RepositoryAccessFields
              id="agent-repositories"
              value={form.repositories}
              repositories={repositories}
              ceiling={ceiling}
              disabled={readOnly || busy}
              onChange={(next) => change("repositories", next)}
            />
          </fieldset>
          {!readOnly && (
            <div className="mt-5 grid gap-3 border-t pt-4">
              <p className="text-xs text-muted-foreground">
                <Trans>Changes apply from the team’s next run.</Trans>
              </p>
              {error && (
                <p role="alert" className="text-destructive">
                  {error}
                </p>
              )}
              {saved && (
                <p role="status">
                  <Trans>Agent saved.</Trans>
                </p>
              )}
              <div className="flex flex-wrap items-center gap-2">
                <Button
                  type="submit"
                  disabled={
                    busy ||
                    !form.name.trim() ||
                    invalidAccess ||
                    (agent != null && Object.keys(draft).length === 0)
                  }
                >
                  <Trans>Save agent</Trans>
                </Button>
                <Button
                  type="button"
                  variant="outline"
                  disabled={busy || (agent != null && Object.keys(draft).length === 0)}
                  onClick={discard}
                >
                  <Trans>Discard</Trans>
                </Button>
                {agent?.kind === "subagent" && (
                  <Dialog
                    open={archiveOpen}
                    onOpenChange={(open) => {
                      if (!archive.isPending) setArchiveOpen(open);
                    }}
                  >
                    <DialogTrigger
                      render={
                        <Button
                          className="sm:ms-auto"
                          type="button"
                          variant="ghost"
                          disabled={busy}
                        />
                      }
                    >
                      <Trans>Archive subagent</Trans>
                    </DialogTrigger>
                    <DialogContent showCloseButton={!archive.isPending}>
                      <DialogHeader>
                        <DialogTitle>
                          <Trans>Archive {agent.name}?</Trans>
                        </DialogTitle>
                        <DialogDescription>
                          <Trans>This subagent will no longer be part of the team’s roster.</Trans>
                        </DialogDescription>
                      </DialogHeader>
                      <DialogFooter>
                        <DialogClose
                          render={
                            <Button type="button" variant="outline" disabled={archive.isPending} />
                          }
                        >
                          <Trans>Cancel</Trans>
                        </DialogClose>
                        <Button
                          type="button"
                          variant="destructive"
                          disabled={archive.isPending}
                          onClick={() => void archiveAgent(agent.id)}
                        >
                          <Trans>Archive</Trans>
                        </Button>
                      </DialogFooter>
                    </DialogContent>
                  </Dialog>
                )}
              </div>
            </div>
          )}
        </form>
      </CardContent>
    </Card>
  );
}
