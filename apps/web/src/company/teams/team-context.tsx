import { Badge } from "@gremlet/ui/components/badge";
import { Button } from "@gremlet/ui/components/button";
import { Skeleton } from "@gremlet/ui/components/skeleton";
import { msg } from "@lingui/core/macro";
import { Plural, Trans, useLingui } from "@lingui/react/macro";
import { BookOpen, Brain, ChevronRight, Plus } from "lucide-react";
import { useContext, useState } from "react";
import { ApiSessionContext } from "../../api-session";
import { useMembers } from "../../issue-view/queries";
import { RequestCard } from "../../issue-view/request-cards";
import type { Team } from "../queries";
import { contextDelivery } from "./context-delivery";
import { MemoryEditor, RuleEditor } from "./context-editors";
import { useTeamProposals } from "./context-proposals";
import {
  type Attribution,
  type EffectiveAgent,
  type MemoryEntry,
  type Rule,
  type Selector,
  useBroaderRules,
  useContextWrite,
  useEffectiveContext,
  useMemory,
  useTeamRules,
} from "./context-queries";
import { controlClass, harnessLabels, listItems } from "./fields";
import { Gremlin } from "./gremlin";

type View = "effective" | "rules" | "memory";

export const MEMORY_LIMIT = 200;

export const loadModes = {
  always: msg`Always`,
  index: msg`Index`,
  trigger: msg`Trigger`,
};

export function TeamContext({ team }: { team: Team }) {
  const { t } = useLingui();
  const [view, setView] = useState<View>("effective");
  const views: [View, string][] = [
    ["effective", t`Effective context`],
    ["rules", t`Rules`],
    ["memory", t`Memory`],
  ];
  return (
    <div className="grid gap-5">
      <fieldset className="inline-flex w-fit max-w-full flex-wrap gap-1 rounded-lg bg-muted p-1">
        <legend className="sr-only">
          <Trans>Context views</Trans>
        </legend>
        {views.map(([value, label]) => (
          <button
            key={value}
            type="button"
            aria-pressed={view === value}
            onClick={() => setView(value)}
            className="rounded-md px-3 py-1 text-sm text-muted-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring aria-pressed:bg-background aria-pressed:text-foreground aria-pressed:shadow-sm"
          >
            {label}
          </button>
        ))}
      </fieldset>
      {view === "effective" ? (
        <EffectiveView team={team} />
      ) : view === "rules" ? (
        <RulesView team={team} />
      ) : (
        <MemoryView team={team} />
      )}
    </div>
  );
}

export function useAgentName(team?: Team) {
  const { t } = useLingui();
  return (handle: string) =>
    handle === "lead"
      ? (team?.agents.find((agent) => agent.kind === "lead")?.name ?? t`Team lead`)
      : (team?.agents.find((agent) => agent.handle === handle)?.name ?? handle);
}

export function useAddressee() {
  const { t } = useLingui();
  return (value: unknown) => {
    const selector = (value && typeof value === "object" ? value : {}) as Selector;
    const parts = [
      selector.disciplines?.length ? t`disciplines: ${selector.disciplines.join(", ")}` : "",
      selector.roles?.length ? t`roles: ${selector.roles.join(", ")}` : "",
      selector.labels?.length ? t`labels: ${selector.labels.join(", ")}` : "",
      selector.paths?.length ? t`paths: ${selector.paths.join(", ")}` : "",
      selector.teams?.length ? t`chosen teams` : "",
    ].filter(Boolean);
    return parts.length > 0 ? t`to ${parts.join("; ")}` : t`to Everyone`;
  };
}

export function useOwnerName(team: Team) {
  const { t } = useLingui();
  return (owner: Rule["owner_type"]) =>
    owner === "organization"
      ? t`Organization`
      : owner === "project"
        ? t`Project`
        : owner === "team"
          ? team.name
          : t`Responsible member`;
}

function Chip({ children, tone }: { children: React.ReactNode; tone?: "warn" }) {
  return (
    <Badge
      variant="outline"
      className={tone === "warn" ? "border-status-needs-you/40 text-status-needs-you" : undefined}
    >
      {children}
    </Badge>
  );
}

function size(bytes: number) {
  return bytes < 1024 ? `${bytes} B` : `${(bytes / 1024).toFixed(1)} KB`;
}

function EffectiveView({ team }: { team: Team }) {
  const { t, i18n } = useLingui();
  const [handle, setHandle] = useState("lead");
  const [draft, setDraft] = useState("");
  const [labels, setLabels] = useState<string[]>([]);
  const effective = useEffectiveContext(team.id, labels);
  const agentName = useAgentName(team);
  const harness = i18n._(harnessLabels[team.harness]);
  const agents = effective.data?.agents ?? [];
  const agent = agents.find((entry) => entry.handle === handle) ?? agents[0];
  const avatar = (key: string) =>
    team.agents.find((entry) => (key === "lead" ? entry.kind === "lead" : entry.handle === key))
      ?.avatar_seed ?? key;

  if (!effective.data) {
    return effective.isError ? (
      <p role="alert" className="text-sm">
        <Trans>Couldn’t compile this team’s context.</Trans>{" "}
        <Button variant="link" size="sm" onClick={() => void effective.refetch()}>
          <Trans>Try again</Trans>
        </Button>
      </p>
    ) : (
      <Skeleton className="h-40 w-full" />
    );
  }

  return (
    <div className="grid items-start gap-6 lg:grid-cols-[minmax(13rem,1fr)_minmax(0,3fr)]">
      <div className="grid gap-5">
        <div>
          <h2 className="mb-2 text-xs font-medium text-muted-foreground">
            <Trans>Agent</Trans>
          </h2>
          <ul className="grid gap-1">
            {agents.map((entry) => (
              <li key={entry.handle}>
                <button
                  type="button"
                  aria-pressed={entry.handle === agent?.handle}
                  onClick={() => setHandle(entry.handle)}
                  className="flex w-full items-center gap-2 rounded-lg border border-transparent p-1.5 text-start text-sm outline-none hover:bg-accent/50 focus-visible:ring-2 focus-visible:ring-ring aria-pressed:border-border aria-pressed:bg-accent/60"
                >
                  <Gremlin seed={avatar(entry.handle)} />
                  <span className="grid min-w-0">
                    <span className="font-medium break-words">{agentName(entry.handle)}</span>
                    <span className="text-xs text-muted-foreground">
                      {entry.handle === "lead" ? t`Lead` : entry.handle}
                    </span>
                  </span>
                </button>
              </li>
            ))}
          </ul>
        </div>
        <form
          onSubmit={(event) => {
            event.preventDefault();
            setLabels(listItems(draft));
          }}
          className="grid gap-2"
        >
          <label htmlFor="effective-labels" className="text-xs font-medium text-muted-foreground">
            <Trans>On an issue labelled</Trans>
          </label>
          <div className="flex gap-2">
            <input
              id="effective-labels"
              value={draft}
              placeholder={t`No issue`}
              onChange={(event) => setDraft(event.target.value)}
              className={controlClass}
            />
            <Button type="submit" variant="outline" size="sm">
              <Trans>Show</Trans>
            </Button>
          </div>
        </form>
        {agent && (
          <div>
            <h2 className="mb-2 text-xs font-medium text-muted-foreground">
              <Trans>Always text</Trans>
            </h2>
            <div className="h-1.5 overflow-hidden rounded-full bg-muted">
              <div
                className="h-full bg-primary"
                style={{
                  width: `${Math.min(100, Math.round((agent.always_bytes / Math.max(agent.always_limit_bytes, 1)) * 100))}%`,
                }}
              />
            </div>
            <p className="mt-1 text-xs text-muted-foreground" data-testid="always-budget">
              <Trans>
                {size(agent.always_bytes)} of {size(agent.always_limit_bytes)}. Over the limit, the
                narrowest owner’s largest rules become index rules; text is never cut.
              </Trans>
            </p>
          </div>
        )}
      </div>
      {agent && (
        <AgentContext
          key={agent.handle}
          team={team}
          agent={agent}
          name={agentName(agent.handle)}
          harness={harness}
          labelled={labels}
        />
      )}
    </div>
  );
}

function AgentContext({
  team,
  agent,
  name,
  harness,
  labelled,
}: {
  team: Team;
  agent: EffectiveAgent;
  name: string;
  harness: string;
  labelled: string[];
}) {
  const { t } = useLingui();
  const [open, setOpen] = useState(false);
  const how = contextDelivery(team.harness);
  const addressee = useAddressee();
  const ownerName = useOwnerName(team);
  const groups = [
    ["always", t`Always`, t`in the system text of every run`],
    ["index", t`Index`, t`a one-line description; the agent opens the full text when it needs it`],
    ["trigger", t`Trigger`, t`delivered when an issue matches`],
  ] as const;

  const source = (rule: Attribution) =>
    rule.kind === "memory"
      ? t`Memory · v${rule.version}`
      : rule.source === "roster"
        ? t`Roster`
        : rule.source === "native_file"
          ? t`Repository`
          : rule.source === "repository" && rule.origin
            ? t`${rule.origin.repository}: ${rule.origin.path} at ${rule.origin.commit.slice(0, 7)}`
            : t`Platform · v${rule.version}`;
  const delivery = (rule: Attribution, as: Attribution["load_mode"]) =>
    rule.source === "native_file"
      ? t`Read by ${harness} itself`
      : as === "always"
        ? t`System text`
        : as === "index"
          ? t`Toolset: ${rule.kind === "memory" ? "memory_get" : "rule_read"}`
          : t`Opening message of the run`;
  const reason = (entry: EffectiveAgent["excluded"][number]) => {
    const selector = (entry.rule.selector ?? {}) as Selector;
    const by = entry.by ? ownerName(entry.by) : t`a narrower owner`;
    const tags = (entry.agent_disciplines ?? agent.disciplines).join(", ") || "—";
    const wanted = (selector.disciplines ?? []).join(", ");
    const roles = (selector.roles ?? []).join(", ");
    const wantedLabels = (selector.labels ?? []).join(", ");
    switch (entry.reason) {
      case "discipline":
        return t`Addressed to ${wanted}; ${name} is tagged ${tags}.`;
      case "role":
        return t`Addressed to ${roles}, not to ${name}.`;
      case "team":
        return t`Addressed to other teams.`;
      case "label":
        return labelled.length > 0 || entry.issue_labels
          ? t`Addressed to the labels ${wantedLabels}, which this issue does not have.`
          : t`Addressed to the labels ${wantedLabels}. Choose a label to see it apply.`;
      case "replaced":
        return t`Replaced by the rule with the same key from ${by}.`;
      case "switched_off":
        return t`Switched off by ${by} for its own runs.`;
      case "disabled":
        return t`Switched off.`;
      case "invalid_selector":
        return t`Its selector cannot be evaluated: ${entry.error ?? ""}`;
      case "too_large":
        return t`Larger than the ${size(entry.limit_bytes ?? 0)} a rule may be.`;
      case "organization_rule":
        return t`The organization has a rule with this key; a rule from the repository does not replace or switch it off.`;
    }
  };

  return (
    <section className="grid min-w-0 gap-5" aria-label={t`What ${name} is told`}>
      <div className="flex gap-3 rounded-lg border bg-card p-3 text-sm">
        <BookOpen className="mt-0.5 size-4 shrink-0 text-muted-foreground" aria-hidden />
        <p>
          <strong className="font-medium">
            <Trans>What {name} is told before a run, and why.</Trans>
          </strong>{" "}
          {agent.disciplines.length > 0 ? (
            <Trans>
              Compiled from every rule addressed to it; tagged {agent.disciplines.join(", ")}.
            </Trans>
          ) : (
            <Trans>Compiled from every rule addressed to it.</Trans>
          )}{" "}
        </p>
      </div>
      <fieldset
        className="grid gap-3 rounded-lg border border-border bg-muted/30 p-3 text-sm"
        data-context-delivery={team.harness}
      >
        <legend className="sr-only">
          <Trans>How {name}'s harness loads this</Trans>
        </legend>
        <p>
          <strong className="font-medium">
            <Trans>What {harness} loads itself, and what Gremlet delivers.</Trans>
          </strong>
        </p>
        <div className="grid gap-1">
          <h3 className="text-xs font-semibold text-muted-foreground">
            <Trans>Loads natively</Trans>
          </h3>
          <ul className="list-disc ps-5 text-muted-foreground" data-context-native>
            {how.natively.map((line) => (
              <li key={line}>{line}</li>
            ))}
          </ul>
        </div>
        <div className="grid gap-1">
          <h3 className="text-xs font-semibold text-muted-foreground">
            <Trans>Delivered through the Gremlet toolset</Trans>
          </h3>
          <ul className="list-disc ps-5 text-muted-foreground" data-context-toolset>
            {how.throughToolset.map((line) => (
              <li key={line}>{line}</li>
            ))}
          </ul>
        </div>
        <p className="text-muted-foreground" data-context-files>
          {how.files}
        </p>
      </fieldset>
      {groups.map(([mode, title, hint]) => {
        const rules = agent.applied.filter((entry) => entry.delivered_as === mode);
        return (
          <section key={mode} aria-label={title}>
            <h3 className="mb-2 flex flex-wrap items-baseline gap-2 text-sm font-semibold">
              {title}
              <span className="text-xs font-normal text-muted-foreground">{rules.length}</span>
              <span className="text-xs font-normal text-muted-foreground">{hint}</span>
            </h3>
            {rules.length === 0 ? (
              <p className="text-sm text-muted-foreground">
                {mode === "trigger" ? (
                  <Trans>
                    None for this choice. Choose a label to see what an issue with it adds.
                  </Trans>
                ) : (
                  <Trans>None.</Trans>
                )}
              </p>
            ) : (
              <ul className="divide-y rounded-lg border">
                {rules.map((entry) => (
                  <li
                    key={`${entry.rule.owner}:${entry.rule.key}`}
                    data-rule={entry.rule.key}
                    className="grid gap-1.5 p-3"
                  >
                    <div className="flex flex-wrap items-baseline justify-between gap-2">
                      <span className="font-mono text-sm break-all">{entry.rule.key}</span>
                      <span className="text-xs text-muted-foreground">
                        {size(entry.rule.size_bytes)}
                      </span>
                    </div>
                    <div className="flex flex-wrap gap-1.5">
                      <Chip>
                        {entry.rule.kind === "memory"
                          ? t`Team memory`
                          : ownerName(entry.rule.owner)}
                      </Chip>
                      <Chip>{source(entry.rule)}</Chip>
                      <Chip>{addressee(entry.rule.selector)}</Chip>
                      <Chip>{delivery(entry.rule, entry.delivered_as)}</Chip>
                      {entry.replaces && (
                        <Chip>
                          {entry.replaces === "organization" ? (
                            <Trans>Replaces the organization’s rule</Trans>
                          ) : entry.replaces === "project" ? (
                            <Trans>Replaces the project’s rule</Trans>
                          ) : (
                            <Trans>Replaces a broader rule</Trans>
                          )}
                        </Chip>
                      )}
                      {entry.demoted && (
                        <Chip tone="warn">
                          <Trans>Moved to the index: the always text is over its limit</Trans>
                        </Chip>
                      )}
                    </div>
                  </li>
                ))}
              </ul>
            )}
          </section>
        );
      })}
      <section>
        <button
          type="button"
          aria-expanded={open}
          onClick={() => setOpen(!open)}
          className="flex items-center gap-1 text-sm font-semibold outline-none focus-visible:ring-2 focus-visible:ring-ring"
        >
          <ChevronRight className={open ? "size-4 rotate-90" : "size-4"} aria-hidden />
          <Plural
            value={agent.excluded.length}
            one="Not applied · # rule"
            other="Not applied · # rules"
          />
        </button>
        {open && (
          <ul className="mt-2 divide-y rounded-lg border" aria-label={t`Not applied`}>
            {agent.excluded.map((entry) => (
              <li
                key={`${entry.rule.owner}:${entry.rule.key}:${entry.reason}`}
                data-rule={entry.rule.key}
                className="grid gap-1.5 p-3 text-muted-foreground"
              >
                <div className="flex flex-wrap items-baseline gap-2">
                  <span className="font-mono text-sm break-all">{entry.rule.key}</span>
                  <Badge variant="secondary">{entry.rule.load_mode}</Badge>
                  <Chip>{ownerName(entry.rule.owner)}</Chip>
                </div>
                <p className="text-sm text-foreground" data-reason={entry.reason}>
                  {reason(entry)}
                </p>
              </li>
            ))}
          </ul>
        )}
      </section>
    </section>
  );
}

function RulesView({ team }: { team: Team }) {
  const { t, i18n } = useLingui();
  const rules = useTeamRules(team.id);
  const broader = useBroaderRules(team.id, team.project_id);
  const { proposals } = useTeamProposals(team.id);
  const addressee = useAddressee();
  const ownerName = useOwnerName(team);
  const members = useMembers().data ?? [];
  const session = useContext(ApiSessionContext);
  const agentName = useAgentName(team);
  const [editing, setEditing] = useState<{ rule?: Rule; key?: string } | null>(null);
  const readOnly = Boolean(team.archived_at || team.dismissed_at);
  const own = rules.data ?? [];
  const mine = (key: string) => own.find((rule) => rule.key === key && !rule.archived_at);
  const memberName = (id?: string | null) =>
    id === session?.memberId
      ? t`You`
      : (members.find((member) => member.id === id)?.name ?? t`A member`);
  const switchOff = useContextWrite(team.id, ({ client, header }, rule: Rule) =>
    client.POST("/v1/rules", {
      params: { header },
      body: {
        owner_type: "team",
        team_id: team.id,
        key: rule.key,
        description: rule.version.description,
        load_mode: rule.version.load_mode,
        selector: {},
        body: "",
        enabled: false,
      },
    }),
  );
  const switchOn = useContextWrite(team.id, ({ client, header }, rule: Rule) =>
    client.POST("/v1/rules/{rule_id}/archive", {
      params: { header, path: { rule_id: rule.id } },
      body: {},
    }),
  );

  return (
    <div className="grid gap-6">
      <section aria-label={t`Rules ${team.name} owns`}>
        <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
          <h2 className="font-semibold">
            <Trans>Rules {team.name} owns</Trans>
          </h2>
          {!readOnly && (
            <Button size="sm" variant="outline" onClick={() => setEditing({})}>
              <Plus aria-hidden />
              <Trans>New rule</Trans>
            </Button>
          )}
        </div>
        {!rules.data ? (
          rules.isError ? (
            <p role="alert" className="text-sm">
              <Trans>Couldn’t load the team’s rules.</Trans>
            </p>
          ) : (
            <Skeleton className="h-16 w-full" />
          )
        ) : own.length === 0 ? (
          <p className="text-sm text-muted-foreground">
            <Trans>The team owns no rules yet. Its roster’s instructions are its own rules.</Trans>
          </p>
        ) : (
          <ul className="divide-y rounded-lg border">
            {own.map((rule) => (
              <li key={rule.id} data-rule={rule.key}>
                <button
                  type="button"
                  onClick={() => setEditing({ rule })}
                  className="grid w-full gap-1.5 p-3 text-start outline-none hover:bg-accent/50 focus-visible:ring-2 focus-visible:ring-ring"
                >
                  <span className="flex flex-wrap items-baseline justify-between gap-2">
                    <span className="font-mono text-sm break-all">{rule.key}</span>
                    <span className="text-xs text-muted-foreground">
                      v{rule.current_version} ·{" "}
                      {rule.version.author_run_id
                        ? t`the team`
                        : memberName(rule.version.author_member_id)}{" "}
                      · {i18n.date(new Date(rule.updated_at), { dateStyle: "medium" })}
                    </span>
                  </span>
                  <span className="text-sm text-muted-foreground">{rule.version.description}</span>
                  <span className="flex flex-wrap gap-1.5">
                    {rule.archived_at ? (
                      <Badge variant="outline">
                        <Trans>Archived</Trans>
                      </Badge>
                    ) : !rule.version.enabled ? (
                      <Badge variant="outline">
                        <Trans>Switches off the broader rule</Trans>
                      </Badge>
                    ) : (
                      <>
                        <Badge variant="secondary">
                          {i18n._(loadModes[rule.version.load_mode])}
                        </Badge>
                        <Chip>{addressee(rule.version.selector)}</Chip>
                      </>
                    )}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        )}
      </section>
      {proposals.length > 0 && (
        <section aria-label={t`Waiting for approval`} className="grid gap-3">
          <h2 className="font-semibold">
            <Trans>Waiting for approval</Trans>
          </h2>
          {proposals.map((approval) => (
            <RequestCard
              key={approval.id}
              issueId={approval.issue_id}
              request={{ type: "approval", approval }}
              teamName={team.name}
              agentName={(id) =>
                agentName(!id || id === "lead" ? "lead" : id.replace(/^subagent:/, ""))
              }
              memberName={memberName}
            />
          ))}
        </section>
      )}
      <section aria-label={t`Rules from broader owners`}>
        <h2 className="mb-1 font-semibold">
          <Trans>Rules from broader owners</Trans>
        </h2>
        <p className="mb-3 text-sm text-muted-foreground">
          <Trans>
            Organization rules are written by owners and admins, and project rules live in
            .gremlet/rules/ in the repository, changed by pull request. A team rule with the same
            key replaces one for this team, and the team can switch one off for itself.
          </Trans>
        </p>
        {(broader.data ?? []).length === 0 ? (
          <p className="text-sm text-muted-foreground">
            <Trans>None.</Trans>
          </p>
        ) : (
          <ul className="divide-y rounded-lg border">
            {(broader.data ?? []).map((rule) => {
              const local = mine(rule.key);
              return (
                <li key={rule.id} data-rule={rule.key} className="grid gap-1.5 p-3">
                  <div className="flex flex-wrap items-baseline justify-between gap-2">
                    <span className="font-mono text-sm break-all">{rule.key}</span>
                    <span className="text-xs text-muted-foreground">v{rule.current_version}</span>
                  </div>
                  <p className="text-sm text-muted-foreground">{rule.version.description}</p>
                  <div className="flex flex-wrap items-center gap-1.5">
                    <Chip>{ownerName(rule.owner_type)}</Chip>
                    <Badge variant="secondary">{i18n._(loadModes[rule.version.load_mode])}</Badge>
                    <Chip>{addressee(rule.version.selector)}</Chip>
                    {local && (
                      <Badge variant="outline">
                        {local.version.enabled ? (
                          <Trans>Replaced for this team</Trans>
                        ) : (
                          <Trans>Switched off for this team</Trans>
                        )}
                      </Badge>
                    )}
                  </div>
                  {!readOnly && (
                    <div className="flex flex-wrap gap-2">
                      {local && !local.version.enabled ? (
                        <Button
                          size="sm"
                          variant="outline"
                          disabled={switchOn.isPending}
                          onClick={() => switchOn.mutate(local)}
                        >
                          <Trans>Switch back on</Trans>
                        </Button>
                      ) : (
                        !local && (
                          <>
                            <Button
                              size="sm"
                              variant="outline"
                              disabled={switchOff.isPending}
                              onClick={() => switchOff.mutate(rule)}
                            >
                              <Trans>Switch off for this team</Trans>
                            </Button>
                            <Button
                              size="sm"
                              variant="ghost"
                              onClick={() => setEditing({ key: rule.key })}
                            >
                              <Trans>Replace for this team</Trans>
                            </Button>
                          </>
                        )
                      )}
                    </div>
                  )}
                </li>
              );
            })}
          </ul>
        )}
        {(switchOff.error || switchOn.error) && (
          <p role="alert" className="mt-2 text-sm text-destructive">
            {(switchOff.error ?? switchOn.error)?.message}
          </p>
        )}
      </section>
      {editing && (
        <RuleEditor
          team={team}
          rule={editing.rule && (own.find(({ id }) => id === editing.rule?.id) ?? editing.rule)}
          initialKey={editing.key}
          readOnly={readOnly}
          memberName={memberName}
          onClose={() => setEditing(null)}
        />
      )}
    </div>
  );
}

function MemoryView({ team }: { team: Team }) {
  const { t, i18n } = useLingui();
  const memory = useMemory(team.id);
  const [editing, setEditing] = useState<{ entry?: MemoryEntry } | null>(null);
  const [showDeleted, setShowDeleted] = useState(false);
  const lead = team.agents.find((agent) => agent.kind === "lead")?.name ?? t`The lead`;
  const readOnly = Boolean(team.archived_at || team.dismissed_at);
  const entries = memory.data ?? [];
  const kept = entries.filter((entry) => !entry.archived_at);
  const deleted = entries.filter((entry) => entry.archived_at);
  const restore = useContextWrite(team.id, ({ client, header }, entry: MemoryEntry) =>
    client.POST("/v1/memory/{key}/restore", {
      params: { header, path: { key: entry.key } },
      body: { team_id: team.id },
    }),
  );

  const row = (entry: MemoryEntry) => (
    <li key={entry.id} data-memory={entry.key}>
      <button
        type="button"
        disabled={Boolean(entry.archived_at)}
        onClick={() => setEditing({ entry })}
        className="grid w-full gap-1.5 p-3 text-start outline-none hover:bg-accent/50 focus-visible:ring-2 focus-visible:ring-ring disabled:hover:bg-transparent"
      >
        <span className="flex flex-wrap items-baseline justify-between gap-2">
          <span className="flex flex-wrap items-center gap-2">
            <span className="font-mono text-sm break-all">{entry.key}</span>
            {entry.pinned && (
              <Badge variant="secondary">
                <Trans>always</Trans>
              </Badge>
            )}
          </span>
          <span className="text-xs text-muted-foreground">
            v{entry.current_version} ·{" "}
            {i18n.date(new Date(entry.updated_at), { dateStyle: "medium", timeStyle: "short" })}
          </span>
        </span>
        <span className="text-sm text-muted-foreground">{entry.description}</span>
        <span className="flex flex-wrap gap-1.5">
          <Chip>
            {entry.written_by_run_id ? t`Written by ${lead} in a run` : t`Written by a person`}
          </Chip>
        </span>
      </button>
    </li>
  );

  return (
    <div className="grid gap-4">
      <div className="flex gap-3 rounded-lg border bg-card p-3 text-sm">
        <Brain className="mt-0.5 size-4 shrink-0 text-muted-foreground" aria-hidden />
        <p>
          <strong className="font-medium">
            <Trans>What {team.name} has learned.</Trans>
          </strong>{" "}
          <Trans>
            {lead} writes these itself, without asking. It sees each entry’s description at the
            start of a run and opens what it needs. Subagents have no memory: they know what {lead}{" "}
            puts in their brief.
          </Trans>
        </p>
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-xs text-muted-foreground" data-testid="memory-count">
          <Trans>
            {kept.length} of {MEMORY_LIMIT} entries
          </Trans>
        </span>
        <span className="grow" />
        {deleted.length > 0 && (
          <Button
            size="sm"
            variant="ghost"
            aria-expanded={showDeleted}
            onClick={() => setShowDeleted(!showDeleted)}
          >
            <Trans>Deleted ({deleted.length})</Trans>
          </Button>
        )}
        {!readOnly && (
          <Button size="sm" variant="outline" onClick={() => setEditing({})}>
            <Plus aria-hidden />
            <Trans>Add an entry</Trans>
          </Button>
        )}
      </div>
      {!memory.data ? (
        memory.isError ? (
          <p role="alert" className="text-sm">
            <Trans>Couldn’t load the team’s memory.</Trans>
          </p>
        ) : (
          <Skeleton className="h-16 w-full" />
        )
      ) : kept.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          <Trans>Nothing yet. The lead adds entries as it learns.</Trans>
        </p>
      ) : (
        <ul className="divide-y rounded-lg border" aria-label={t`Memory entries`}>
          {kept.map(row)}
        </ul>
      )}
      {showDeleted && deleted.length > 0 && (
        <section aria-label={t`Deleted entries`} className="grid gap-2">
          <h3 className="text-sm font-semibold">
            <Trans>Deleted entries</Trans>
          </h3>
          <ul className="divide-y rounded-lg border">
            {deleted.map((entry) => (
              <li
                key={entry.id}
                data-memory={entry.key}
                className="flex flex-wrap items-center justify-between gap-2 p-3"
              >
                <span className="grid min-w-0 gap-0.5">
                  <span className="font-mono text-sm break-all">{entry.key}</span>
                  <span className="text-sm text-muted-foreground">{entry.description}</span>
                </span>
                {!readOnly && (
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={restore.isPending}
                    onClick={() => restore.mutate(entry)}
                  >
                    <Trans>Restore</Trans>
                  </Button>
                )}
              </li>
            ))}
          </ul>
          {restore.error && (
            <p role="alert" className="text-sm text-destructive">
              {restore.error.message}
            </p>
          )}
        </section>
      )}
      {editing && (
        <MemoryEditor
          team={team}
          entry={editing.entry}
          readOnly={readOnly}
          onClose={() => setEditing(null)}
        />
      )}
    </div>
  );
}
