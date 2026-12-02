import { Badge } from "@gremlet/ui/components/badge";
import { Button } from "@gremlet/ui/components/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@gremlet/ui/components/dropdown-menu";
import { AgentAvatar } from "@gremlet/ui/gremlet/agent-avatar";
import { msg } from "@lingui/core/macro";
import { Plural, Trans, useLingui } from "@lingui/react/macro";
import { Link } from "@tanstack/react-router";
import { ChevronDown, ChevronRight, Ellipsis } from "lucide-react";
import { useState } from "react";
import { useMembers } from "../../issue-view/queries";
import { useBudgets } from "../../usage/usage-queries";
import {
  type Agent,
  type Team,
  useArchivedTeams,
  useOpenIssues,
  useProject,
  useTeam,
  useTeams,
} from "../queries";
import { TeamChartFacts, useBudgetFigures } from "../staffing/chart-facts";
import { DismissTeamDialog, HireOneDialog, KeepTeamDialog } from "../staffing/staffing-dialogs";
import { accessLabels, harnessLabels } from "../teams/fields";
import { Gremlin } from "../teams/gremlin";
import { HireDialog, useCanAddTeam } from "../teams/hire-dialog";
import { ArchiveTeamDialog, ReportsToDialog } from "../teams/team-line-dialogs";

type Issue = NonNullable<ReturnType<typeof useOpenIssues>["data"]>[number];
type Action = {
  kind: "hire" | "reports-to" | "archive" | "dismiss" | "keep" | "hire-again";
  team: Team;
};

const roleLabels = { owner: msg`Owner`, admin: msg`Admin`, member: msg`Member` };
const urgency = ["needs_you", "in_progress", "blocked", "in_review", "todo", "backlog"];
const nested = "mt-2 ml-3.5 flex flex-col gap-2 border-l border-input pl-3";
const card =
  "flex min-w-0 flex-col gap-1.5 rounded-xl bg-card p-3 text-sm shadow-[inset_0_0_0_1px_var(--border)]";

// A project's teams as an indented tree: the member each top team reports to, then every team
// with the teams that report to it, in reporting order. Reading it needs nothing new; changing a
// line or archiving goes through team.move and team.archive.
export function ProjectTeams({ projectId }: { projectId: string }) {
  const { i18n } = useLingui();
  const canManage = useCanAddTeam();
  const teams = useTeams(projectId);
  const archived = useArchivedTeams(projectId);
  const members = useMembers().data ?? [];
  const issues = useOpenIssues(projectId).data ?? [];
  const budgets = useBudgets().data ?? [];
  const figures = useBudgetFigures();
  const [folded, setFolded] = useState<Record<string, boolean>>({});
  const [action, setAction] = useState<Action>();

  if (!teams.data) {
    return teams.isError ? (
      <div className="flex flex-wrap items-center gap-3">
        <p role="alert" className="text-sm text-muted-foreground">
          <Trans>Could not load teams.</Trans>
        </p>
        <Button variant="outline" onClick={() => void teams.refetch()}>
          <Trans>Try again</Trans>
        </Button>
      </div>
    ) : (
      <p role="status" className="text-sm text-muted-foreground">
        <Trans>Loading teams…</Trans>
      </p>
    );
  }

  const list = teams.data;
  const ids = new Set(list.map((team) => team.id));
  const under = (parent: string) => list.filter((team) => team.parent_team_id === parent);
  const below = (parent: string): Team[] =>
    under(parent).flatMap((team) => [team, ...below(team.id)]);
  const tops = list.filter((team) => !team.parent_team_id || !ids.has(team.parent_team_id));
  const outside = [
    ...new Set(tops.flatMap((team) => (team.parent_team_id ? [team.parent_team_id] : []))),
  ];
  const people = [
    ...new Set(
      tops
        .filter((team) => !team.parent_team_id)
        .map((team) => team.reports_to_member_id ?? team.responsible_member_id),
    ),
  ];
  const open = (teamId: string) =>
    issues
      .filter((issue) => issue.assignee_team_id === teamId)
      .sort((a, b) => urgency.indexOf(a.status) - urgency.indexOf(b.status));
  const act = (kind: Action["kind"], team: Team) => setAction({ kind, team });
  const dismissed = (archived.data ?? []).filter((team) => team.dismissed_at);
  const archivedOnly = (archived.data ?? []).filter((team) => !team.dismissed_at);
  const close = (next: boolean) => !next && setAction(undefined);

  const branch = (team: Team) => {
    const children = under(team.id);
    const shut = folded[team.id];
    const hidden = below(team.id);
    const needs = hidden.filter((entry) =>
      open(entry.id).some((issue) => issue.status === "needs_you"),
    ).length;
    const hiddenIssues = hidden.reduce((sum, entry) => sum + open(entry.id).length, 0);
    const hiddenBudgets = figures.rollup(
      budgets,
      hidden.map((entry) => entry.id),
    );
    return (
      <li key={team.id} className="flex flex-col">
        <TeamRow team={team} issues={open(team.id)} onAction={canManage ? act : undefined} />
        {children.length > 0 && (
          <>
            <button
              type="button"
              aria-expanded={!shut}
              onClick={() => setFolded((state) => ({ ...state, [team.id]: !shut }))}
              className="mt-1.5 ml-3.5 inline-flex min-h-6 items-center gap-1 self-start rounded-full bg-card px-2 py-0.5 text-xs text-muted-foreground shadow-[inset_0_0_0_1px_var(--border)] hover:text-foreground"
            >
              {shut ? (
                <ChevronRight aria-hidden className="size-3.5" />
              ) : (
                <ChevronDown aria-hidden className="size-3.5" />
              )}
              <span>
                <Plural value={hidden.length} one="# team" other="# teams" />
                {shut && needs > 0 && (
                  <>
                    {" · "}
                    <Plural value={needs} one="# needs you" other="# need you" />
                  </>
                )}
                {shut && (
                  <>
                    {" · "}
                    <Plural value={hiddenIssues} one="# open issue" other="# open issues" />
                  </>
                )}
                {shut && hiddenBudgets.map((sum) => ` · ${figures.carved(sum)}`).join("")}
              </span>
            </button>
            {!shut && <ul className={nested}>{children.map(branch)}</ul>}
          </>
        )}
      </li>
    );
  };

  return (
    <div className="space-y-6">
      {list.length === 0 ? (
        <p className="rounded-lg border border-dashed px-4 py-5 text-sm text-muted-foreground">
          <Trans>No teams yet. Issues in this project wait until a team is hired into it.</Trans>
          {!canManage && (
            <>
              {" "}
              <Trans>Ask an owner or admin to hire one.</Trans>
            </>
          )}
        </p>
      ) : (
        <ul className="flex flex-col gap-4" data-team-tree>
          {people.map((memberId) => {
            const member = members.find((entry) => entry.id === memberId);
            const responsible = list.filter((team) => team.responsible_member_id === memberId);
            return (
              <li key={memberId} className="flex flex-col">
                <div className={`${card} flex-row items-center gap-2.5`} data-person>
                  <AgentAvatar name={member?.name ?? "?"} />
                  <span className="flex min-w-0 flex-col">
                    <b className="truncate font-semibold">
                      {member?.name ?? <Trans>A member</Trans>}
                    </b>
                    <span className="text-xs text-muted-foreground">
                      {member && <>{i18n._(roleLabels[member.role])} · </>}
                      <Plural
                        value={responsible.length}
                        one="responsible for # team"
                        other="responsible for # teams"
                      />
                    </span>
                  </span>
                </div>
                <ul className={nested}>
                  {tops
                    .filter(
                      (team) =>
                        !team.parent_team_id &&
                        (team.reports_to_member_id ?? team.responsible_member_id) === memberId,
                    )
                    .map(branch)}
                </ul>
              </li>
            );
          })}
          {outside.map((parentId) => (
            <li key={parentId} className="flex flex-col">
              <OutsideParent id={parentId} />
              <ul className={nested}>
                {tops.filter((team) => team.parent_team_id === parentId).map(branch)}
              </ul>
            </li>
          ))}
        </ul>
      )}
      {dismissed.length > 0 && (
        <section className="rounded-lg border" data-dismissed-teams>
          <h3 className="px-3 py-2 text-sm font-medium">
            <Trans>Dismissed</Trans>
          </h3>
          <ul className="divide-y border-t">
            {dismissed.map((team) => (
              <li key={team.id} className="flex flex-wrap items-center gap-2.5 px-3 py-2 text-sm">
                <Gremlin seed={team.agents[0]?.avatar_seed ?? team.id} />
                <span className="min-w-0 flex-1">
                  <Link
                    to="/teams/$teamId"
                    params={{ teamId: team.id }}
                    className="font-medium hover:underline"
                  >
                    {team.name}
                  </Link>
                  {team.dismissed_at && (
                    <span className="block text-xs text-muted-foreground">
                      <Trans>
                        Hired on demand, dismissed{" "}
                        {i18n.date(team.dismissed_at, { dateStyle: "medium" })}. Its issues,
                        conversations and sessions are kept.
                      </Trans>
                    </span>
                  )}
                </span>
                {canManage && team.parent_team_id && team.template?.child_key && (
                  <Button variant="outline" size="sm" onClick={() => act("hire-again", team)}>
                    <Trans>Hire again</Trans>
                  </Button>
                )}
              </li>
            ))}
          </ul>
        </section>
      )}
      {archivedOnly.length > 0 && (
        <details className="rounded-lg border" data-archived-teams>
          <summary className="cursor-pointer rounded-lg px-3 py-2 text-sm font-medium">
            <Plural value={archivedOnly.length} one="# archived team" other="# archived teams" />
          </summary>
          <ul className="divide-y border-t">
            {archivedOnly.map((team) => (
              <li key={team.id} className="flex items-center gap-2.5 px-3 py-2 text-sm">
                <Gremlin seed={team.agents[0]?.avatar_seed ?? team.id} />
                <span className="min-w-0 flex-1">
                  <Link
                    to="/teams/$teamId"
                    params={{ teamId: team.id }}
                    className="font-medium hover:underline"
                  >
                    {team.name}
                  </Link>
                  {team.archived_at && (
                    <span className="block text-xs text-muted-foreground">
                      <Trans>
                        Archived {i18n.date(team.archived_at, { dateStyle: "medium" })}. It takes no
                        work.
                      </Trans>
                    </span>
                  )}
                </span>
              </li>
            ))}
          </ul>
        </details>
      )}
      {action?.kind === "hire" && (
        <HireDialog
          projectId={projectId}
          parent={action.team}
          open
          onOpenChange={(next) => !next && setAction(undefined)}
        />
      )}
      {action?.kind === "reports-to" && (
        <ReportsToDialog
          team={action.team}
          open
          onOpenChange={(next) => !next && setAction(undefined)}
        />
      )}
      {action?.kind === "dismiss" && (
        <DismissTeamDialog team={action.team} open onOpenChange={close} />
      )}
      {action?.kind === "keep" && <KeepTeamDialog team={action.team} open onOpenChange={close} />}
      {action?.kind === "hire-again" && action.team.template?.child_key && (
        <HireAgain team={action.team} childKey={action.team.template.child_key} onClose={close} />
      )}
      {action?.kind === "archive" && (
        <ArchiveTeamDialog
          team={action.team}
          open
          onOpenChange={(next) => !next && setAction(undefined)}
        />
      )}
    </div>
  );
}

// Hiring a dismissed team's kind again under its managing team brings that team back.
function HireAgain({
  team,
  childKey,
  onClose,
}: {
  team: Team;
  childKey: string;
  onClose: (open: boolean) => void;
}) {
  const managing = useTeam(team.parent_team_id ?? "").data;
  if (!managing) return null;
  return (
    <HireOneDialog
      managing={managing}
      childKey={childKey}
      dismissed={team}
      open
      onOpenChange={onClose}
    />
  );
}

function OutsideParent({ id }: { id: string }) {
  const parent = useTeam(id).data;
  const project = useProject(parent?.project_id ?? "").data;
  return (
    <div className={`${card} flex-row items-center gap-2.5 opacity-70`} data-outside-parent>
      <Gremlin seed={parent?.agents[0]?.avatar_seed ?? id} />
      <span className="min-w-0 truncate">
        {parent ? (
          <Link
            to="/teams/$teamId"
            params={{ teamId: id }}
            className="font-semibold hover:underline"
          >
            {parent.name}
          </Link>
        ) : (
          <Trans>A team of another project</Trans>
        )}
        {project && (
          <span className="text-muted-foreground">
            {" · "}
            <Trans>in {project.name}</Trans>
          </span>
        )}
      </span>
    </div>
  );
}

function TeamRow({
  team,
  issues,
  onAction,
}: {
  team: Team;
  issues: Issue[];
  onAction?: (kind: Action["kind"], team: Team) => void;
}) {
  const { t, i18n } = useLingui();
  const [shown, setShown] = useState(false);
  const lead = team.agents.find((agent) => agent.kind === "lead") ?? team.agents[0];
  const [current] = issues;
  const status = issues.some((issue) => issue.status === "needs_you")
    ? t`Needs you`
    : issues.some((issue) => issue.status === "in_progress")
      ? t`Working`
      : issues.length
        ? t`Has work waiting`
        : t`Free`;
  return (
    <div
      className={`${card}${team.origin === "on_demand" ? " bg-transparent shadow-none outline-1 outline-input outline-dashed" : ""}`}
      data-team-node={team.name}
    >
      <div className="flex min-w-0 items-center gap-2.5">
        <Gremlin seed={lead?.avatar_seed ?? team.id} />
        <span className="flex min-w-0 flex-1 flex-col">
          <Link
            to="/teams/$teamId"
            params={{ teamId: team.id }}
            className="truncate rounded-sm font-semibold hover:underline focus-visible:outline-2 focus-visible:outline-ring"
          >
            {team.name}
          </Link>
          <span className="truncate text-xs text-muted-foreground" data-team-status>
            {status}
          </span>
        </span>
        {onAction && (
          <DropdownMenu>
            <DropdownMenuTrigger
              render={
                <Button variant="ghost" size="icon-sm" aria-label={t`Actions for ${team.name}`} />
              }
            >
              <Ellipsis aria-hidden />
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end" className="min-w-52">
              <DropdownMenuItem onClick={() => onAction("hire", team)}>
                <Trans>Hire a team under it</Trans>
              </DropdownMenuItem>
              <DropdownMenuItem onClick={() => onAction("reports-to", team)}>
                <Trans>Change who it reports to</Trans>
              </DropdownMenuItem>
              {team.origin === "on_demand" && (
                <>
                  <DropdownMenuItem onClick={() => onAction("keep", team)}>
                    <Trans>Keep this team</Trans>
                  </DropdownMenuItem>
                  <DropdownMenuItem variant="destructive" onClick={() => onAction("dismiss", team)}>
                    <Trans>Dismiss team</Trans>
                  </DropdownMenuItem>
                </>
              )}
              <DropdownMenuItem variant="destructive" onClick={() => onAction("archive", team)}>
                <Trans>Archive team</Trans>
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
        )}
      </div>
      <p
        className="flex min-w-0 items-center gap-1.5 text-xs text-muted-foreground"
        data-current-issue
      >
        {current ? (
          <>
            <Link
              to="/issues"
              search={{ issue: current.key }}
              className="shrink-0 font-mono text-[11px] hover:underline max-[760px]:inline-flex max-[760px]:min-h-11 max-[760px]:items-center"
            >
              {current.key}
            </Link>
            <span className="truncate">{current.title}</span>
            {issues.length > 1 && <span className="shrink-0">+{issues.length - 1}</span>}
          </>
        ) : (
          <Trans>No open issue</Trans>
        )}
      </p>
      <div className="flex flex-wrap items-center gap-1.5">
        <button
          type="button"
          aria-expanded={shown}
          onClick={() => setShown(!shown)}
          className="flex items-center gap-1 rounded-md text-xs text-muted-foreground hover:text-foreground"
        >
          {shown ? (
            <ChevronDown aria-hidden className="size-3.5" />
          ) : (
            <ChevronRight aria-hidden className="size-3.5" />
          )}
          <span className="flex -space-x-1.5" aria-hidden>
            {team.agents.slice(0, 5).map((agent) => (
              <Gremlin key={agent.id} seed={agent.avatar_seed} />
            ))}
          </span>
          <Plural value={team.agents.length} one="# agent" other="# agents" />
        </button>
        <span className="text-xs text-muted-foreground">
          · {i18n._(harnessLabels[team.harness])}
        </span>
        {team.origin === "on_demand" && (
          <Badge variant="outline">
            <Trans>On demand</Trans>
          </Badge>
        )}
        {team.repo_access === "read" && (
          <Badge variant="outline">
            <Trans>Reads only</Trans>
          </Badge>
        )}
        {team.repo_access === "none" && (
          <Badge variant="outline">
            <Trans>No checkout</Trans>
          </Badge>
        )}
      </div>
      <TeamChartFacts team={team} />
      {shown && (
        <div className="space-y-1.5 border-t pt-2" data-roster>
          {team.agents.length === 1 && (
            <p className="text-xs text-muted-foreground">
              <Trans>Only its lead.</Trans>
            </p>
          )}
          <ul className="space-y-1.5">
            {team.agents.map((agent) => (
              <AgentLine key={agent.id} agent={agent} team={team} />
            ))}
          </ul>
          <Link
            to="/teams/$teamId"
            params={{ teamId: team.id }}
            search={{ tab: "roster" }}
            className="text-xs text-link underline-offset-4 hover:underline"
          >
            <Trans>Open the roster</Trans>
          </Link>
        </div>
      )}
    </div>
  );
}

function AgentLine({ agent, team }: { agent: Agent; team: Team }) {
  const { t, i18n } = useLingui();
  const parts = [
    agent.role_description || (agent.kind === "lead" ? t`Team lead` : t`Subagent`),
    agent.model || t`the harness's model`,
    agent.effort,
  ].filter(Boolean);
  const narrower = agent.repo_access && agent.repo_access !== team.repo_access;
  return (
    <li className="flex min-w-0 items-center gap-2 text-xs" data-agent={agent.name}>
      <span role="img" aria-label={agent.name}>
        <Gremlin seed={agent.avatar_seed} />
      </span>
      <span className="min-w-0">
        <span className="font-medium text-foreground">{agent.name}</span>
        <span className="text-muted-foreground"> · {parts.join(" · ")}</span>
        {narrower && agent.repo_access && (
          <Badge variant="outline" className="ms-1.5">
            {i18n._(accessLabels[agent.repo_access])}
          </Badge>
        )}
      </span>
    </li>
  );
}
