import type { components } from "@gremlet/api-client";
import { Badge } from "@gremlet/ui/components/badge";
import { Button } from "@gremlet/ui/components/button";
import { Skeleton } from "@gremlet/ui/components/skeleton";
import { Trans, useLingui } from "@lingui/react/macro";
import { useInfiniteQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useContext, useState } from "react";
import { ApiSessionContext } from "../../api-session";
import { InboxItem } from "../../inbox/inbox-page";
import { useMembers } from "../../issue-view/queries";
import { type Approval, myRequestsKey } from "../../issue-view/requests";
import { useIssue } from "../../use-issue-list";
import { result, useCompany, useTeams } from "../queries";

const filterSelectClass =
  "h-11 max-w-full rounded-md border border-input bg-background px-3 text-base md:h-9 md:max-w-64 md:text-sm";

function useApprovals(teamId: string, requester: string) {
  const company = useCompany();
  return useInfiniteQuery({
    queryKey: [...myRequestsKey(company), "approvals", teamId, requester],
    enabled: Boolean(company.scope),
    retry: false,
    initialPageParam: undefined as string | undefined,
    queryFn: async ({ pageParam, signal }): Promise<components["schemas"]["ApprovalListing"]> => {
      const { client, header } = company.request();
      return result(
        await client.GET("/v1/approvals", {
          params: {
            header,
            query: {
              team_id: teamId || undefined,
              requester: requester || undefined,
              cursor: pageParam,
            },
          },
          signal,
        }),
      );
    },
    getNextPageParam: (page) => page.next_cursor ?? undefined,
  });
}

function DecidedRow({ approval }: { approval: Approval }) {
  const { t, i18n } = useLingui();
  const session = useContext(ApiSessionContext);
  const members = useMembers().data ?? [];
  const issue = useIssue(approval.issue_id).data;
  const states: Record<string, string> = {
    approved: t`Approved. The call is about to run.`,
    rejected: t`Rejected. The call never ran.`,
    expired: t`Nobody answered in time. The call never ran.`,
    executed: t`Approved, and the call ran.`,
    failed: t`Approved, but the call failed when it ran.`,
  };
  const who = approval.decided_by_member_id
    ? approval.decided_by_member_id === session?.memberId
      ? t`You`
      : (members.find((member) => member.id === approval.decided_by_member_id)?.name ?? t`A member`)
    : null;
  return (
    <li className="grid gap-1 p-3" data-approval={approval.id} data-approval-state={approval.state}>
      <span className="flex flex-wrap items-baseline justify-between gap-2">
        <span className="text-sm wrap-anywhere">{approval.summary}</span>
        <Badge variant="outline">{states[approval.state] ?? approval.state}</Badge>
      </span>
      <span className="text-xs text-muted-foreground">
        {issue && (
          <Link
            to="/issues"
            search={{ issue: issue.key }}
            className="me-2 font-mono text-link underline-offset-4 hover:underline"
          >
            {issue.key}
          </Link>
        )}
        {who && approval.decided_at ? (
          <Trans>
            {who} decided on{" "}
            {i18n.date(new Date(approval.decided_at), { dateStyle: "medium", timeStyle: "short" })}
          </Trans>
        ) : (
          <Trans>
            Asked on{" "}
            {i18n.date(new Date(approval.created_at), { dateStyle: "medium", timeStyle: "short" })}
          </Trans>
        )}
      </span>
      {approval.note && <span className="text-sm text-muted-foreground">“{approval.note}”</span>}
    </li>
  );
}

/** Settings → Approvals: the calls that wait for a person, and the ones already decided. */
export function ApprovalsPage() {
  const { t } = useLingui();
  const [draftTeamId, setDraftTeamId] = useState("");
  const [{ teamId, requester }, setFilters] = useState({ teamId: "", requester: "" });
  const teams = useTeams(undefined, true);
  const draftTeam = teams.data?.find((team) => team.id === draftTeamId);
  const query = useApprovals(teamId, requester);
  const approvals = new Map<string, Approval>();
  for (const page of query.data?.pages ?? []) {
    for (const approval of page.items) {
      approvals.delete(approval.id);
      approvals.set(approval.id, approval);
    }
  }
  const pending = [...approvals.values()].filter((approval) => approval.state === "pending");
  const decided = [...approvals.values()].filter((approval) => approval.state !== "pending");
  return (
    <div className="grid gap-6" data-approvals>
      <form
        className="flex flex-wrap items-end gap-3"
        onSubmit={(event) => {
          event.preventDefault();
          const values = new FormData(event.currentTarget);
          setFilters({
            teamId: draftTeam?.id ?? "",
            requester: draftTeam ? String(values.get("requester") ?? "") : "",
          });
        }}
      >
        <label className="grid min-w-0 max-w-full gap-1 text-sm">
          <Trans>Requesting team</Trans>
          <select
            className={filterSelectClass}
            value={draftTeamId}
            onChange={(event) => setDraftTeamId(event.target.value)}
            disabled={teams.isPending || teams.isError}
          >
            <option value="">{t`All teams`}</option>
            {teams.data?.map((team) => (
              <option key={team.id} value={team.id}>
                {team.name} ({team.key})
              </option>
            ))}
          </select>
        </label>
        {draftTeam && (
          <label key={draftTeam.id} className="grid min-w-0 max-w-full gap-1 text-sm">
            <Trans>Requester</Trans>
            <select className={filterSelectClass} name="requester">
              <option value="">{t`Anyone`}</option>
              {draftTeam.agents.map((agent) => (
                <option key={agent.id} value={agent.handle}>
                  {agent.name}
                </option>
              ))}
            </select>
          </label>
        )}
        <Button type="submit" variant="outline" className="min-h-11 md:min-h-0">
          <Trans>Apply filters</Trans>
        </Button>
      </form>
      {teams.isError && (
        <p role="alert" className="text-sm text-muted-foreground">
          <Trans>Could not load the teams.</Trans>
        </p>
      )}
      {query.isError && (
        <p role="alert" className="text-sm text-muted-foreground">
          {query.isFetchNextPageError
            ? t`Could not load more approvals.`
            : t`Could not load the approvals.`}
        </p>
      )}
      {query.isPending && <Skeleton className="h-24 w-full" />}
      {query.data && (
        <>
          <section aria-label={t`Waiting for a decision`} className="grid gap-3">
            <h2 className="text-lg font-semibold">
              <Trans>Waiting for a decision</Trans>
            </h2>
            {pending.length === 0 ? (
              <p className="text-sm text-muted-foreground" data-approvals-none>
                <Trans>Nothing waits for a decision.</Trans>
              </p>
            ) : (
              <ul className="grid gap-3">
                {pending.map((approval) => (
                  <li key={approval.id}>
                    <InboxItem request={{ type: "approval", approval }} />
                  </li>
                ))}
              </ul>
            )}
          </section>
          {(decided.length > 0 || !query.hasNextPage) && (
            <section aria-label={t`Decided`} className="grid gap-3">
              <h2 className="text-lg font-semibold">
                <Trans>Decided</Trans>
              </h2>
              {decided.length === 0 ? (
                <p className="text-sm text-muted-foreground">
                  <Trans>Nothing has been decided yet.</Trans>
                </p>
              ) : (
                <ul className="divide-y rounded-lg border">
                  {decided.map((approval) => (
                    <DecidedRow key={approval.id} approval={approval} />
                  ))}
                </ul>
              )}
            </section>
          )}
          {query.hasNextPage && (
            <Button
              className="min-h-11 justify-self-start md:min-h-0"
              variant="outline"
              disabled={query.isFetching}
              onClick={() => void query.fetchNextPage()}
            >
              <Trans>Load more</Trans>
            </Button>
          )}
        </>
      )}
    </div>
  );
}
