import { Button } from "@gremlet/ui/components/button";
import { Plural, Trans, useLingui } from "@lingui/react/macro";
import type { Entry, SessionFilter } from "./conversation-model";

export type SessionAgentRow = { id: string; name: string; role: string; lead: boolean };

export function SessionPanel({
  agents,
  entries,
  isAgent,
  filter,
  onFilter,
  tokens,
  compactions,
  onShowCompactions,
}: {
  agents: SessionAgentRow[];
  entries: Entry[];
  isAgent: (selected: string) => (agent: string | null) => boolean;
  filter: SessionFilter;
  onFilter: (filter: SessionFilter) => void;
  tokens: number;
  compactions: number;
  onShowCompactions: () => void;
}) {
  const { i18n, t } = useLingui();
  const choice = "min-h-9 items-center gap-2 max-[760px]:min-h-11";
  const toggles = [
    ["steps", t`Steps and tool calls`],
    ["reasoning", t`Reasoning summaries`],
    ["output", t`Full tool output`],
  ] as const;
  return (
    <div className="space-y-5 text-sm" data-session-panel>
      <fieldset className="space-y-1">
        <legend className="mb-1 text-xs font-medium text-muted-foreground">
          <Trans>Agents</Trans>
        </legend>
        <label className={`flex ${choice}`}>
          <input
            type="radio"
            name="session-agent"
            checked={!filter.agent}
            onChange={() => onFilter({ ...filter, agent: undefined })}
            className="size-4 accent-primary"
          />
          <Trans>Everyone on this issue</Trans>
        </label>
        {agents.length === 0 && (
          <p className="text-muted-foreground">
            <Trans>No agent has worked on this issue yet.</Trans>
          </p>
        )}
        {agents.map((agent) => {
          const matches = isAgent(agent.id);
          const runs = new Set<string>();
          let steps = 0;
          for (const entry of entries) {
            if (entry.type === "message" && matches(entry.agent)) runs.add(entry.runId);
            if (entry.type !== "work") continue;
            const own = entry.steps.filter((step) => matches(step.agent)).length;
            if (own) runs.add(entry.runId);
            steps += own;
          }
          return (
            <label
              key={agent.id}
              className={`flex ${choice} ${agent.lead ? "" : "ps-4"}`}
              data-session-agent={agent.id}
            >
              <input
                type="radio"
                name="session-agent"
                checked={filter.agent === agent.id}
                onChange={() => onFilter({ ...filter, agent: agent.id })}
                className="size-4 shrink-0 accent-primary"
              />
              <span className="min-w-0 flex-1">
                <span className="font-medium">{agent.name}</span>{" "}
                <span className="text-xs text-muted-foreground">{agent.role}</span>
                <span className="block text-xs text-muted-foreground tabular-nums">
                  <Plural value={runs.size} one="# run" other="# runs" /> ·{" "}
                  <Plural value={steps} one="# step" other="# steps" />
                </span>
              </span>
            </label>
          );
        })}
      </fieldset>
      <fieldset className="space-y-1">
        <legend className="mb-1 text-xs font-medium text-muted-foreground">
          <Trans>Show</Trans>
        </legend>
        {toggles.map(([key, label]) => (
          <label key={key} className={`flex ${choice}`}>
            <input
              type="checkbox"
              checked={filter[key]}
              onChange={(event) => onFilter({ ...filter, [key]: event.target.checked })}
              className="size-4 accent-primary"
            />
            {label}
          </label>
        ))}
      </fieldset>
      <dl className="grid grid-cols-[auto_1fr] items-center gap-x-4 gap-y-1">
        <dt className="text-xs text-muted-foreground">
          <Trans>Usage on this issue</Trans>
        </dt>
        <dd className="tabular-nums" data-session-tokens>
          <Trans>{i18n.number(tokens)} tokens</Trans>
        </dd>
        <dt className="text-xs text-muted-foreground">
          <Trans>Compactions</Trans>
        </dt>
        <dd data-session-compactions>
          {compactions > 0 ? (
            <Button variant="link" size="sm" className="h-auto px-0" onClick={onShowCompactions}>
              <Plural value={compactions} one="# compaction" other="# compactions" />
            </Button>
          ) : (
            <Trans>None</Trans>
          )}
        </dd>
      </dl>
    </div>
  );
}
