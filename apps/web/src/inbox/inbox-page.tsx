import { Card, CardContent } from "@gremlet/ui/components/card";
import { Trans, useLingui } from "@lingui/react/macro";
import { Link } from "@tanstack/react-router";
import { Diamond } from "lucide-react";
import { useContext } from "react";
import { ApiSessionContext } from "../api-session";
import { useTeam } from "../company/queries";
import { useMembers } from "../issue-view/queries";
import { RequestCard, requestElementId } from "../issue-view/request-cards";
import { type Request, requestId, requestIssueId, useMyRequests } from "../issue-view/requests";
import { SurfacePage } from "../surface-page";
import { surfaces } from "../surfaces";
import { useIssue } from "../use-issue-list";

export function InboxPage() {
  const { t } = useLingui();
  const needs = useMyRequests();
  return (
    <SurfacePage surface={surfaces.inbox}>
      <section aria-labelledby="needs-you-title" className="space-y-4">
        <h2 id="needs-you-title" className="flex items-center gap-2 text-lg font-semibold">
          <Diamond aria-hidden className="size-4 fill-current text-status-needs-you" />
          <Trans>Needs you</Trans>
          {needs.requests.length > 0 && (
            <span className="text-sm font-normal text-muted-foreground tabular-nums">
              {needs.requests.length}
            </span>
          )}
        </h2>
        {needs.isPending ? (
          <p role="status" className="text-sm text-muted-foreground">
            <Trans>Loading what needs you…</Trans>
          </p>
        ) : needs.isError ? (
          <p role="alert" className="text-sm text-muted-foreground">
            <Trans>Could not load what needs you. It is still waiting on each issue.</Trans>
          </p>
        ) : needs.requests.length === 0 ? (
          <Card className="border bg-card py-0 shadow-none ring-0">
            <CardContent className="px-5 py-10 text-center">
              <p className="font-medium">
                <Trans>Nothing needs you. The gremlins have it.</Trans>
              </p>
              <p className="mt-1 text-sm text-muted-foreground">
                <Trans>Anything that needs a decision shows up here and on your phone.</Trans>
              </p>
            </CardContent>
          </Card>
        ) : (
          <ul aria-label={t`Needs you`} className="space-y-3">
            {needs.requests.map((request) => (
              <li key={requestId(request)}>
                <InboxItem request={request} />
              </li>
            ))}
          </ul>
        )}
      </section>
    </SurfacePage>
  );
}

export function InboxItem({ request }: { request: Request }) {
  const { t } = useLingui();
  const session = useContext(ApiSessionContext);
  const issueId = requestIssueId(request);
  const issue = useIssue(issueId).data;
  const team = useTeam(issue?.assignee_team_id ?? "").data;
  const members = useMembers().data ?? [];
  const lead = team?.agents.find((agent) => agent.kind === "lead");
  return (
    <RequestCard
      issueId={issueId}
      request={request}
      teamName={team?.name ?? t`The team`}
      agentName={(id) =>
        !id || id === "lead"
          ? (lead?.name ?? t`Team lead`)
          : (team?.agents.find((agent) => `subagent:${agent.handle}` === id)?.name ??
            id.replace(/^subagent:/, ""))
      }
      memberName={(id) =>
        id === session?.memberId
          ? t`You`
          : (members.find((member) => member.id === id)?.name ?? t`A member`)
      }
      issue={
        issue ? (
          <Link
            to="/issues"
            search={{ issue: issue.key }}
            hash={requestElementId(requestId(request))}
            className="mt-1 flex min-w-0 items-baseline gap-2 text-sm text-link underline-offset-4 hover:underline"
          >
            <span className="shrink-0 font-mono text-xs">{issue.key}</span>
            <span className="line-clamp-2 min-w-0 wrap-anywhere">{issue.title}</span>
          </Link>
        ) : null
      }
    />
  );
}
