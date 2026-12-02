import { Button } from "@gremlet/ui/components/button";
import { Trans, useLingui } from "@lingui/react/macro";
import { Link } from "@tanstack/react-router";
import { Zap } from "lucide-react";
import { useState } from "react";
import { useMembers } from "../../issue-view/queries";
import { useIssue } from "../../use-issue-list";
import { type Team, useTeam } from "../queries";
import { useCanAddTeam } from "../teams/hire-dialog";
import { type HireRequest, useHires } from "./staffing-api";
import { DismissTeamDialog, KeepTeamDialog } from "./staffing-dialogs";

// The request that made this team, or brought it back last.
export function hireOf(team: Pick<Team, "id">, hires: HireRequest[]) {
  return hires
    .filter((hire) => hire.created_team_id === team.id && hire.state === "ready")
    .sort(
      (a, b) => Date.parse(b.decided_at ?? b.created_at) - Date.parse(a.decided_at ?? a.created_at),
    )[0];
}

// The agent of the managing team that asked for the hire, by its id, its handle or its role.
export function agentOf(managing: Pick<Team, "agents"> | undefined, requestedBy: string | null) {
  if (!managing || !requestedBy) return undefined;
  const handle = requestedBy.replace(/^subagent:/, "");
  return managing.agents.find(
    (agent) =>
      agent.id === requestedBy ||
      agent.handle === handle ||
      (requestedBy === "lead" && agent.kind === "lead"),
  );
}

function useAgo() {
  const { i18n } = useLingui();
  return (timestamp: string) => {
    const minutes = Math.max(0, Math.floor((Date.now() - Date.parse(timestamp)) / 60_000));
    const relative = new Intl.RelativeTimeFormat(i18n.locale, { numeric: "auto" });
    return minutes < 60
      ? relative.format(-minutes, "minute")
      : minutes < 1440
        ? relative.format(-Math.floor(minutes / 60), "hour")
        : relative.format(-Math.floor(minutes / 1440), "day");
  };
}

// On a team hired on demand: who hired it, when and for which issue, with Keep this team and
// Dismiss for owners and admins. A member reads it without buttons. A kept team is standing,
// so the banner is gone with the chip.
export function OnDemandBanner({ team }: { team: Team }) {
  const { t } = useLingui();
  const ago = useAgo();
  const canManage = useCanAddTeam();
  const managing = useTeam(team.parent_team_id ?? "").data;
  const hire = hireOf(team, useHires(team.parent_team_id ?? "").data ?? []);
  const issue = useIssue(hire?.issue_id ?? undefined, Boolean(hire?.issue_id)).data;
  const members = useMembers().data ?? [];
  const [dialog, setDialog] = useState<"keep" | "dismiss" | null>(null);
  if (team.origin !== "on_demand" || team.archived_at || team.dismissed_at) return null;

  const when = ago(hire?.decided_at ?? team.created_at);
  const who = hire?.requested_by_member_id
    ? (members.find((member) => member.id === hire.requested_by_member_id)?.name ?? t`A member`)
    : (agentOf(managing, hire?.requested_by_agent ?? null)?.name ?? t`The lead`);
  const issueLink = issue ? (
    <Link
      to="/issues"
      search={{ issue: issue.key }}
      className="font-mono text-link underline-offset-4 hover:underline"
    >
      {issue.key}
    </Link>
  ) : null;

  return (
    <section
      role="status"
      aria-label={t`Hired on demand`}
      data-on-demand-banner
      className="mb-5 flex flex-wrap items-center gap-x-4 gap-y-3 rounded-xl border border-dashed bg-card px-4 py-3 text-sm"
    >
      <Zap aria-hidden className="size-4 shrink-0 text-muted-foreground" />
      <p className="min-w-0 flex-1">
        <span className="font-medium">
          <Trans>Hired on demand.</Trans>
        </span>{" "}
        {managing ? (
          issueLink ? (
            <Trans>
              {who} of {managing.name} hired this team {when} for {issueLink}.
            </Trans>
          ) : (
            <Trans>
              {who} of {managing.name} hired this team {when}.
            </Trans>
          )
        ) : (
          <Trans>It was hired {when} by the team it reports to.</Trans>
        )}{" "}
        {managing && (
          <Link
            to="/teams/$teamId"
            params={{ teamId: managing.id }}
            search={{ tab: "settings" }}
            className="text-link underline-offset-4 hover:underline"
          >
            <Trans>See the hire request</Trans>
          </Link>
        )}
      </p>
      {canManage && (
        <div className="flex flex-wrap gap-2">
          <Button size="sm" onClick={() => setDialog("keep")}>
            <Trans>Keep this team</Trans>
          </Button>
          <Button size="sm" variant="outline" onClick={() => setDialog("dismiss")}>
            <Trans>Dismiss</Trans>
          </Button>
        </div>
      )}
      {dialog === "keep" && (
        <KeepTeamDialog team={team} open onOpenChange={(open) => !open && setDialog(null)} />
      )}
      {dialog === "dismiss" && (
        <DismissTeamDialog team={team} open onOpenChange={(open) => !open && setDialog(null)} />
      )}
    </section>
  );
}
