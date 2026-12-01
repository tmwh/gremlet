import { Badge } from "@gremlet/ui/components/badge";
import { Skeleton } from "@gremlet/ui/components/skeleton";
import { Trans, useLingui } from "@lingui/react/macro";
import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useContext } from "react";
import { ApiSessionContext } from "../../api-session";
import { InboxItem } from "../../inbox/inbox-page";
import { useMembers } from "../../issue-view/queries";
import { myRequestsKey } from "../../issue-view/requests";
import { useIssue } from "../../use-issue-list";
import { result, useCompany } from "../queries";

const shown = 200;

function useApprovals(state?: "pending") {
  const company = useCompany();
  return useQuery({
    queryKey: [...myRequestsKey(company), "approvals", state ?? "all"],
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return result(
        await client.GET("/v1/approvals", { params: { header, query: { state } }, signal }),
      ).items;
    },
  });
}

type Decided = NonNullable<ReturnType<typeof useApprovals>["data"]>[number];

function DecidedRow({ approval }: { approval: Decided }) {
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
  const pending = useApprovals("pending");
  const all = useApprovals();
  if (pending.isError || all.isError)
    return (
      <p role="alert" className="py-10 text-center text-sm text-muted-foreground">
        <Trans>Could not load the approvals.</Trans>
      </p>
    );
  if (!pending.data || !all.data) return <Skeleton className="h-24 w-full" />;
  const decided = all.data.filter((approval) => approval.state !== "pending");
  return (
    <div className="grid gap-6" data-approvals>
      <section aria-label={t`Waiting for a decision`} className="grid gap-3">
        <h2 className="text-lg font-semibold">
          <Trans>Waiting for a decision</Trans>
        </h2>
        {pending.data.length === 0 ? (
          <p className="text-sm text-muted-foreground" data-approvals-none>
            <Trans>Nothing waits for a decision.</Trans>
          </p>
        ) : (
          <ul className="grid gap-3">
            {pending.data.map((approval) => (
              <li key={approval.id}>
                <InboxItem request={{ type: "approval", approval }} />
              </li>
            ))}
          </ul>
        )}
      </section>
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
        {all.data.length >= shown && (
          <p className="text-xs text-muted-foreground" data-approvals-capped>
            <Trans>Only the newest {shown} approvals are listed.</Trans>
          </p>
        )}
      </section>
    </div>
  );
}
