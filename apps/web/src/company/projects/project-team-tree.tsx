import { Badge } from "@gremlet/ui/components/badge";
import { AgentAvatar } from "@gremlet/ui/gremlet/agent-avatar";
import { msg } from "@lingui/core/macro";
import { Trans, useLingui } from "@lingui/react/macro";
import { Link } from "@tanstack/react-router";
import type { Team } from "../queries";
import { TeamChartFacts } from "../staffing/chart-facts";
import { Gremlin } from "../teams/gremlin";
import { reportingOrder } from "../tree";

const harnessLabels = {
  claude_code: msg`Claude Code`,
  codex: msg`Codex`,
  oh_my_pi: msg`oh-my-pi`,
} satisfies Record<Team["harness"], ReturnType<typeof msg>>;

type Branch = { team: Team; children: Branch[] };

export function ProjectTeamTree({ teams }: { teams: Team[] }) {
  if (!teams.length) {
    return (
      <p className="rounded-lg border border-dashed px-4 py-5 text-sm text-muted-foreground">
        <Trans>No teams yet. Issues in this project wait until a team is hired into it.</Trans>
      </p>
    );
  }

  const roots: Branch[] = [];
  const levels = [roots];
  for (const { team, depth } of reportingOrder(teams)) {
    const branch: Branch = { team, children: [] };
    (levels[depth] ?? roots).push(branch);
    levels[depth + 1] = branch.children;
  }

  return <BranchList branches={roots} />;
}

function BranchList({ branches, depth = 0 }: { branches: Branch[]; depth?: number }) {
  return (
    <ul
      className={
        depth === 0
          ? "space-y-2"
          : depth <= 4
            ? "mt-2 space-y-2 border-s pl-2 sm:pl-4"
            : "mt-2 space-y-2"
      }
    >
      {branches.map(({ team, children }) => (
        <li key={team.id}>
          <TeamCard team={team} />
          {children.length > 0 && <BranchList branches={children} depth={depth + 1} />}
        </li>
      ))}
    </ul>
  );
}

function TeamCard({ team }: { team: Team }) {
  const { i18n } = useLingui();
  const [lead, ...roster] = team.agents;
  return (
    <div className="flex min-w-0 items-start gap-3 rounded-lg border bg-card px-3 py-3">
      {lead ? (
        <span role="img" aria-label={lead.name} title={lead.name}>
          <Gremlin seed={lead.avatar_seed} />
        </span>
      ) : (
        <AgentAvatar name={team.name} />
      )}
      <div className="min-w-0 flex-1 space-y-1.5">
        <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
          <Link
            to="/teams/$teamId"
            params={{ teamId: team.id }}
            className="rounded-sm font-medium wrap-anywhere hover:underline focus-visible:outline-2 focus-visible:outline-ring"
          >
            {team.name}
          </Link>
          <Badge variant="secondary">{i18n._(harnessLabels[team.harness])}</Badge>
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
        {team.purpose && (
          <p className="text-sm wrap-anywhere text-muted-foreground">{team.purpose}</p>
        )}
        <TeamChartFacts team={team} />
        {!!roster.length && (
          <div className="flex flex-wrap gap-1">
            {roster.map((agent) => (
              <span key={agent.id} role="img" aria-label={agent.name} title={agent.name}>
                <Gremlin seed={agent.avatar_seed} />
              </span>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
