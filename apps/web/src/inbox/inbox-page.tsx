import { Button } from "@gremlet/ui/components/button";
import { Card, CardContent } from "@gremlet/ui/components/card";
import { Skeleton } from "@gremlet/ui/components/skeleton";
import { cn } from "@gremlet/ui/lib/utils";
import { Trans, useLingui } from "@lingui/react/macro";
import { Link, useNavigate, useSearch } from "@tanstack/react-router";
import { Diamond, Gauge, Mail, MailOpen } from "lucide-react";
import { type ReactNode, useContext, useEffect, useRef, useState } from "react";
import { toast } from "sonner";
import { ApiSessionContext } from "../api-session";
import { InboxRecoveryCard } from "../company/orchestration/recovery";
import { useTeam } from "../company/queries";
import { useMembers } from "../issue-view/queries";
import { RequestCard, requestElementId } from "../issue-view/request-cards";
import { type Request, requestId, requestIssueId, useMyRequests } from "../issue-view/requests";
import { SurfacePage } from "../surface-page";
import { surfaces } from "../surfaces";
import { useIssue } from "../use-issue-list";
import { notificationTitle } from "./notification-title";
import {
  kindLabels,
  type Notification,
  needsYou,
  useMarkAllRead,
  useMarkRead,
  useNotificationCount,
  useNotifications,
} from "./notifications-api";
import { PushOffer } from "./push-settings";

export type InboxSearch = { tab?: "updates"; unread?: true };

export function validateInboxSearch(search: Record<string, unknown>): InboxSearch {
  return {
    ...(search.tab === "updates" ? { tab: "updates" as const } : {}),
    ...(search.unread === true || search.unread === "true" ? { unread: true as const } : {}),
  };
}

const tabClass =
  "inline-flex min-h-9 items-center gap-2 rounded-full max-[760px]:min-h-11 border border-border px-3 py-1.5 text-sm outline-none hover:bg-accent/50 focus-visible:ring-2 focus-visible:ring-ring aria-[current=page]:border-foreground aria-[current=page]:bg-accent aria-[current=page]:font-medium";

export function InboxPage() {
  const { t } = useLingui();
  const search = useSearch({ from: "/_workspace/inbox" });
  const count = useNotificationCount().data;
  const unreadUpdate = (count?.updates_unread ?? 0) > 0;
  return (
    <SurfacePage surface={surfaces.inbox}>
      <div className="space-y-4">
        <nav aria-label={t`Inbox lists`}>
          <ul className="flex flex-wrap gap-2">
            <li>
              <Link
                to="/inbox"
                aria-current={search.tab ? undefined : "page"}
                activeOptions={{ includeSearch: false }}
                className={tabClass}
              >
                <Diamond aria-hidden className="size-3.5 fill-current text-status-needs-you" />
                <Trans>Needs you</Trans>
                {count && count.action_required > 0 && (
                  <span className="text-muted-foreground tabular-nums">
                    {count.action_required}
                  </span>
                )}
              </Link>
            </li>
            <li>
              <Link
                to="/inbox"
                search={{ tab: "updates" }}
                aria-current={search.tab === "updates" ? "page" : undefined}
                activeOptions={{ includeSearch: false }}
                className={tabClass}
              >
                <Trans>Updates</Trans>
                {unreadUpdate && (
                  <span data-unread-updates className="size-2 rounded-full bg-primary">
                    <span className="sr-only">
                      <Trans>Unread</Trans>
                    </span>
                  </span>
                )}
              </Link>
            </li>
          </ul>
        </nav>
        <PushOffer />
        {search.tab === "updates" ? (
          <UpdatesList unread={search.unread === true} />
        ) : (
          <NeedsYouList />
        )}
      </div>
    </SurfacePage>
  );
}

const rows = (data: { pages: { items: Notification[] }[] } | undefined) =>
  data?.pages.flatMap((page) => page.items) ?? [];

export function NeedsYouList() {
  const { t } = useLingui();
  const query = useNotifications("action_required");
  const items = useKeptSettled(rows(query.data));
  const announce = useNewCards(items, query.isSuccess);
  return (
    <section aria-labelledby="needs-you-title" className="space-y-3">
      <InboxRecoveryCard />
      <h2 id="needs-you-title" className="sr-only">
        <Trans>Needs you</Trans>
      </h2>
      <p aria-live="polite" className="sr-only">
        {announce ? t`${announce} new in Needs you` : ""}
      </p>
      {query.isPending ? (
        <SkeletonRows count={3} />
      ) : query.isError ? (
        <LoadFailed retry={() => void query.refetch()} />
      ) : items.length === 0 ? (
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
          {items.map((notification) => (
            <li key={notification.id}>
              <NotificationRow notification={notification} folds />
            </li>
          ))}
        </ul>
      )}
      <ShowEarlier query={query} />
    </section>
  );
}

function UpdatesList({ unread }: { unread: boolean }) {
  const { t } = useLingui();
  const navigate = useNavigate();
  const query = useNotifications(unread ? "unread" : "updates");
  const markAll = useMarkAllRead();
  const items = rows(query.data).filter((row) => !needsYou(row));
  const anyUnread = items.some((row) => !row.read_at);
  async function markAllRead() {
    try {
      const { updated } = await markAll.mutateAsync(new Date(query.dataUpdatedAt).toISOString());
      toast(t`${updated} marked as read.`);
    } catch {
      toast.error(t`Could not mark them as read. Try again.`);
    }
  }
  return (
    <section aria-labelledby="updates-title" className="space-y-3">
      <h2 id="updates-title" className="sr-only">
        <Trans>Updates</Trans>
      </h2>
      <div className="flex flex-wrap items-center gap-3">
        <label className="inline-flex min-h-9 items-center gap-2 text-sm max-[760px]:min-h-11">
          <input
            type="checkbox"
            checked={unread}
            onChange={(event) =>
              void navigate({
                to: "/inbox",
                search: event.target.checked
                  ? { tab: "updates", unread: true }
                  : { tab: "updates" },
              })
            }
            className="size-4 accent-primary"
          />
          <Trans>Unread only</Trans>
        </label>
        {anyUnread && (
          <Button
            variant="outline"
            size="sm"
            className="ml-auto"
            disabled={markAll.isPending}
            onClick={() => void markAllRead()}
          >
            <Trans>Mark all as read</Trans>
          </Button>
        )}
      </div>
      {query.isPending ? (
        <SkeletonRows count={3} />
      ) : query.isError ? (
        <LoadFailed retry={() => void query.refetch()} />
      ) : items.length === 0 ? (
        <Card className="border bg-card py-0 shadow-none ring-0">
          <CardContent className="px-5 py-10 text-center">
            {unread ? (
              <div className="space-y-3">
                <p className="font-medium">
                  <Trans>Nothing unread.</Trans>
                </p>
                <Button
                  variant="outline"
                  size="sm"
                  render={<Link to="/inbox" search={{ tab: "updates" }} />}
                >
                  <Trans>Show all</Trans>
                </Button>
              </div>
            ) : (
              <p className="font-medium">
                <Trans>Nothing has happened that you have not seen.</Trans>
              </p>
            )}
          </CardContent>
        </Card>
      ) : (
        <ul aria-label={t`Updates`} className="space-y-3">
          {items.map((notification) => (
            <li key={notification.id}>
              <NotificationRow notification={notification} />
            </li>
          ))}
        </ul>
      )}
      <ShowEarlier query={query} />
    </section>
  );
}

// Needs you lists only what is not settled, so a refetch drops a card that settled while the
// reader looked at it. Such a card keeps its place, folded, until the reader leaves the list.
function useKeptSettled(items: Notification[]) {
  const drawn = useRef<Notification[]>([]);
  const listed = new Set(items.map((item) => item.id));
  const shown = [...items];
  drawn.current.forEach((card, index) => {
    if (!card.resolved_at || listed.has(card.id)) return;
    let at = 0;
    for (let before = index - 1; before >= 0; before--) {
      const place = shown.findIndex((item) => item.id === drawn.current[before]?.id);
      if (place >= 0) {
        at = place + 1;
        break;
      }
    }
    shown.splice(at, 0, card);
  });
  useEffect(() => {
    drawn.current = shown;
  });
  return shown;
}

// How many cards arrived since the list was first drawn, for the polite live region.
function useNewCards(items: Notification[], loaded: boolean) {
  const seen = useRef<Set<string> | null>(null);
  const [fresh, setFresh] = useState(0);
  const ids = items.map((item) => item.id).join(" ");
  useEffect(() => {
    if (!loaded) return;
    const current = ids ? ids.split(" ") : [];
    if (seen.current) {
      const previous = seen.current;
      const added = current.filter((id) => !previous.has(id)).length;
      if (added > 0) setFresh(added);
    }
    seen.current = new Set(current);
  }, [ids, loaded]);
  return fresh;
}

function ShowEarlier({ query }: { query: ReturnType<typeof useNotifications> }) {
  if (query.isFetchingNextPage) return <SkeletonRows count={3} />;
  if (!query.hasNextPage) return null;
  return (
    <div className="flex justify-center">
      <Button variant="outline" size="sm" onClick={() => void query.fetchNextPage()}>
        <Trans>Show earlier</Trans>
      </Button>
    </div>
  );
}

function SkeletonRows({ count }: { count: number }) {
  const { t } = useLingui();
  return (
    <div role="status" aria-label={t`Loading the inbox`} className="space-y-3">
      {Array.from({ length: count }, (_, index) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: placeholders have no identity
        <Skeleton key={index} className="h-24 w-full rounded-xl" />
      ))}
    </div>
  );
}

function LoadFailed({ retry }: { retry: () => void }) {
  return (
    <div role="alert" className="space-y-3 rounded-xl border px-5 py-6 text-sm">
      <p>
        <Trans>Could not load the inbox. What needs you is still waiting on each issue.</Trans>
      </p>
      <Button variant="outline" size="sm" onClick={retry}>
        <Trans>Try again</Trans>
      </Button>
    </div>
  );
}

// The request a card is about, among the member's open ones: the ask or approval its
// reference names, while the card still needs the member.
export function matchRequest(notification: Notification, requests: Request[]) {
  const { reference } = notification;
  if (!needsYou(notification) || (reference.kind !== "ask" && reference.kind !== "approval")) {
    return undefined;
  }
  return requests.find(
    (request) => request.type === reference.kind && requestId(request) === reference.id,
  );
}

function useTime() {
  const { i18n } = useLingui();
  return (value: string) => {
    const date = new Date(value);
    return date.toDateString() === new Date().toDateString()
      ? i18n.date(date, { timeStyle: "short" })
      : i18n.date(date, { day: "numeric", month: "short" });
  };
}

// One card. In Needs you a card settled while it is on the screen folds to one line, and is
// gone on the next load.
function NotificationRow({
  notification,
  folds = false,
}: {
  notification: Notification;
  folds?: boolean;
}) {
  const { i18n } = useLingui();
  const time = useTime();
  const settledLine = useSettledLine(notification);
  const raiser = useTeam(notification.team_id ?? "").data;
  const title = notificationTitle(
    notification,
    i18n,
    notification.team_id ? raiser?.name : undefined,
  );
  const requests = useMyRequests().requests;
  const request = matchRequest(notification, requests);
  const unread = !notification.read_at;
  const settled = notification.action_required && notification.resolved_at;
  const issue = notification.issue;

  if (folds && notification.resolved_at) {
    return (
      <article
        data-notification={notification.kind}
        data-settled
        aria-label={title}
        className="rounded-xl border bg-card px-4 py-2.5 text-sm text-muted-foreground"
      >
        <p className="truncate">
          {settledLine} <Trans>It no longer needs you.</Trans>{" "}
          <span className="text-foreground">{title}</span>
        </p>
      </article>
    );
  }

  const issueLink = issue ? (
    <Link
      to="/issues"
      search={{ issue: issue.key }}
      hash={request ? requestElementId(requestId(request)) : undefined}
      className="mt-1 flex min-w-0 items-baseline gap-2 text-sm text-link underline-offset-4 hover:underline max-[760px]:min-h-11 max-[760px]:items-center"
    >
      <span className="shrink-0 font-mono text-xs">{issue.key}</span>
      <span className="line-clamp-2 min-w-0 wrap-anywhere">{issue.title}</span>
    </Link>
  ) : (
    <Link
      to="/usage"
      className="mt-1 inline-flex text-sm text-link underline-offset-4 hover:underline max-[760px]:min-h-11 max-[760px]:items-center"
    >
      <Trans>Usage and budgets</Trans>
    </Link>
  );

  let offer: ReactNode = null;
  if (settled) {
    offer = <p className="text-sm text-muted-foreground">{settledLine}</p>;
  } else if (notification.parts?.kind === "stuck" && notification.parts.issue) {
    offer = (
      <Button
        variant="outline"
        size="sm"
        render={<Link to="/issues" search={{ issue: notification.parts.issue }} />}
      >
        <Trans>Open {notification.parts.issue}</Trans>
      </Button>
    );
  } else if (notification.kind === "budget_exhausted") {
    offer = (
      <Button size="sm" render={<Link to="/usage" />}>
        <Trans>Raise the limit</Trans>
      </Button>
    );
  } else if (notification.action_required && issue && !request) {
    offer = (
      <Button
        variant="outline"
        size="sm"
        render={<Link to="/issues" search={{ issue: issue.key }} />}
      >
        <Trans>Open the issue</Trans>
      </Button>
    );
  }

  return (
    <article
      data-notification={notification.kind}
      data-unread={unread || undefined}
      data-settled={settled ? true : undefined}
      aria-label={title}
      className="group rounded-xl border bg-card p-4"
    >
      <div className="flex items-start gap-3">
        <RowAvatar notification={notification} />
        <div className="min-w-0 flex-1 space-y-1.5">
          <p className="flex flex-wrap items-center gap-x-2 text-xs text-muted-foreground">
            {unread && (
              <span className="size-2 rounded-full bg-primary">
                <span className="sr-only">
                  <Trans>Unread</Trans>
                </span>
              </span>
            )}
            <span className="font-medium text-foreground">
              {i18n._(kindLabels[notification.kind])}
            </span>
            <time dateTime={notification.created_at}>{time(notification.created_at)}</time>
            {request && issue && raiser && <span>{raiser.name}</span>}
          </p>
          {!(request && issue) && (
            <p className={cn("line-clamp-3 wrap-anywhere", unread && "font-semibold")}>{title}</p>
          )}
          {!request && issueLink}
          {!request && notification.excerpt && !title.includes(notification.excerpt) && (
            <p className="line-clamp-2 text-sm wrap-anywhere text-muted-foreground">
              {notification.excerpt}
            </p>
          )}
          {!(request && issue) && offer && <div className="pt-1">{offer}</div>}
        </div>
        <ReadToggle notification={notification} />
      </div>
      {request && issue && (
        <div className="mt-3 min-w-0">
          <InboxItem request={request} issueLink={issueLink} />
        </div>
      )}
    </article>
  );
}

// The team that raised the card, or the gauge for what the platform raised, such as a budget.
function RowAvatar({ notification }: { notification: Notification }) {
  const team = useTeam(notification.team_id ?? "").data;
  if (!notification.team_id) {
    return (
      <span aria-hidden className="grid size-8 shrink-0 place-items-center rounded-full bg-muted">
        <Gauge className="size-4 text-muted-foreground" />
      </span>
    );
  }
  return (
    <span
      aria-hidden
      title={team?.name}
      className="grid size-8 shrink-0 place-items-center rounded-full bg-muted text-xs font-semibold uppercase"
    >
      {team?.name.slice(0, 1) ?? "·"}
    </span>
  );
}

// How a card was settled: moved to the issue's new responsible member, settled by a member or a
// team, or by the platform (a later run, an expired approval, a new budget period).
function useSettledLine(notification: Notification) {
  const { t } = useLingui();
  const time = useTime();
  const session = useContext(ApiSessionContext);
  const members = useMembers().data ?? [];
  const team = useTeam(notification.resolved_by_team_id ?? "").data;
  if (!notification.resolved_at) return null;
  const at = time(notification.resolved_at);
  const member = (id: string) =>
    id === session?.memberId
      ? t`you`
      : (members.find((entry) => entry.id === id)?.name ?? t`a member`);
  if (notification.moved_to_member_id) {
    return t`Moved to ${member(notification.moved_to_member_id)} at ${at}, who answers it now.`;
  }
  if (notification.resolved_by_member_id) {
    return t`Settled by ${member(notification.resolved_by_member_id)} at ${at}.`;
  }
  if (notification.resolved_by_team_id) {
    return t`Settled by ${team?.name ?? t`its team`} at ${at}.`;
  }
  return t`Settled at ${at}.`;
}

function ReadToggle({ notification }: { notification: Notification }) {
  const { t } = useLingui();
  const mark = useMarkRead();
  const read = Boolean(notification.read_at);
  const label = read ? t`Mark as unread` : t`Mark as read`;
  return (
    <Button
      variant="ghost"
      size="icon"
      aria-label={label}
      title={label}
      disabled={mark.isPending}
      onClick={() =>
        mark.mutate(
          { ids: [notification.id], read: !read },
          { onError: () => toast.error(t`Could not change the read mark. Try again.`) },
        )
      }
      className="size-9 shrink-0 max-[760px]:size-11 min-[760px]:opacity-0 min-[760px]:group-hover:opacity-100 min-[760px]:group-focus-within:opacity-100 min-[760px]:focus-visible:opacity-100"
    >
      {read ? <Mail aria-hidden /> : <MailOpen aria-hidden />}
    </Button>
  );
}

// A request's card. The inbox passes the issue line of its row; the Approvals page leaves it out
// and gets a link to the request on its issue.
export function InboxItem({ request, issueLink }: { request: Request; issueLink?: ReactNode }) {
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
        issueLink !== undefined ? (
          issueLink
        ) : issue ? (
          <Link
            to="/issues"
            search={{ issue: issue.key }}
            hash={requestElementId(requestId(request))}
            className="mt-1 flex min-w-0 items-baseline gap-2 text-sm text-link underline-offset-4 hover:underline max-[760px]:min-h-11 max-[760px]:items-center"
          >
            <span className="shrink-0 font-mono text-xs">{issue.key}</span>
            <span className="line-clamp-2 min-w-0 wrap-anywhere">{issue.title}</span>
          </Link>
        ) : null
      }
    />
  );
}
