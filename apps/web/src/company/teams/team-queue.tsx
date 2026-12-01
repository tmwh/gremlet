import type { components } from "@gremlet/api-client";
import { Badge } from "@gremlet/ui/components/badge";
import { Button } from "@gremlet/ui/components/button";
import { Skeleton } from "@gremlet/ui/components/skeleton";
import { msg } from "@lingui/core/macro";
import { Trans, useLingui } from "@lingui/react/macro";
import { Link } from "@tanstack/react-router";
import { Circle } from "lucide-react";
import { type ReactNode, useId } from "react";
import { ChangeProviderLink } from "../../workers/change-provider-link";
import type { Team } from "../queries";
import { type QueueIssue, queueLimit, recentLimit, useTeamQueue } from "./team-queue-queries";

type Schemas = components["schemas"];

const priorityLabels = {
  urgent: msg`Urgent`,
  high: msg`High`,
  medium: msg`Medium`,
  low: msg`Low`,
  none: msg`No priority`,
} satisfies Record<Schemas["IssuePriority"], ReturnType<typeof msg>>;

const runLabels = {
  queued: msg`Run queued`,
  starting: msg`Run starting`,
  running: msg`Run in progress`,
  ending: msg`Run ending`,
  ended: msg`Run ended`,
} satisfies Record<Schemas["RunState"], ReturnType<typeof msg>>;

const blockedLabels = {
  no_worker: msg`No eligible worker`,
  worker_offline: msg`Worker offline`,
  account_missing: msg`No eligible account`,
  account_limited: msg`Account limit reached`,
  capacity: msg`No worker capacity`,
  disk_pressure: msg`Worker is short on disk space`,
  workspace_limit: msg`Workspace limit reached`,
  checkout_busy: msg`Waiting for the shared checkout`,
  checkout_dirty: msg`Checkout has uncommitted changes`,
  checkout_unfinished: msg`Checkout has an unfinished git operation`,
  harness_missing: msg`No worker offers the team's harness`,
  host_runtime_shared: msg`Shared worker without containers · pair a personal worker`,
  container_runtime_missing: msg`No shared worker runs containers · pair a personal worker`,
  container_login_unsupported: msg`oh-my-pi needs an organization key in a container`,
  provider_key_missing: msg`The lead model’s provider needs an organization key`,
  provider_login_only: msg`The lead model’s provider works only with a worker’s login`,
  login_provider_mismatch: msg`A model’s provider is not the worker’s oh-my-pi login`,
  backoff: msg`Trying again after a failed start`,
} satisfies Record<Schemas["RunBlockedReason"], ReturnType<typeof msg>>;

const triggerLabels = {
  assignment: msg`Assignment`,
  comment: msg`Comment`,
  ask_answered: msg`Question answered`,
  approval_decided: msg`Approval decided`,
  review_decided: msg`Review decided`,
  sub_issue: msg`Sub-issue update`,
  timer: msg`Timer`,
  command_exit: msg`Command finished`,
  ci_result: msg`CI result`,
  resume: msg`Resume`,
} satisfies Record<Schemas["TriggerKind"], ReturnType<typeof msg>>;

const holdScopeLabels = {
  organization: msg`Organization`,
  project: msg`Project`,
  team: msg`Team`,
  issue: msg`Issue`,
  budget: msg`Budget`,
} satisfies Record<Schemas["HoldScope"], ReturnType<typeof msg>>;

const holdReasonLabels = {
  stopped: msg`Stopped`,
  paused: msg`Paused`,
  budget: msg`Budget limit reached`,
  no_progress: msg`No progress`,
  moving: msg`Moving to another worker`,
} satisfies Record<Schemas["HoldReason"], ReturnType<typeof msg>>;

const waitLabels = {
  timer: msg`Timer`,
  issue: msg`Another issue`,
  ask: msg`Answer`,
  approval: msg`Approval`,
  deliverable: msg`Deliverable review`,
  command: msg`Background command`,
} satisfies Record<Schemas["WaitKind"], ReturnType<typeof msg>>;

const rowClass =
  "flex min-w-0 flex-1 flex-wrap items-start justify-between gap-x-4 gap-y-2 rounded-md p-3 outline-none hover:bg-accent/50 focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring";

export function TeamQueue({ team }: { team: Team }) {
  const { i18n, t } = useLingui();
  const id = useId();
  const queue = useTeamQueue(team.id);
  const data = queue.isError ? undefined : queue.data;

  if (queue.isError) {
    return (
      <QueueError retry={() => void queue.refetch()}>{t`Couldn’t load the team queue.`}</QueueError>
    );
  }

  if (!data) {
    return (
      <div role="status" className="grid gap-3">
        <span className="sr-only">
          <Trans>Loading the team queue…</Trans>
        </span>
        <Skeleton className="h-20 w-full" />
        <Skeleton className="h-24 w-full" />
      </div>
    );
  }

  const { now, entries, holds, waiting } = data;

  return (
    <div className="grid gap-6">
      <section aria-labelledby={`${id}-now`} className="grid gap-2">
        <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
          <h2 id={`${id}-now`} className="font-semibold">
            <Trans>Now</Trans>
          </h2>
          <span className="text-sm text-muted-foreground">
            <Trans>One issue at a time</Trans>
          </span>
        </div>
        {now ? (
          <div className="flex items-start rounded-lg border border-border bg-muted/40">
            <Circle
              aria-hidden
              className={`ms-3 mt-4 size-3 shrink-0 fill-current ${now.blockedReason ? "text-status-needs-you" : "text-status-working"}`}
            />
            <IssueLink
              issue={now.issue}
              detail={
                <>
                  <span>{i18n._(runLabels[now.state])}</span>
                  {now.blockedReason && (
                    <span className="text-status-needs-you">
                      {i18n._(blockedLabels[now.blockedReason])}
                    </span>
                  )}
                </>
              }
            />
            {now.blockedReason === "login_provider_mismatch" && (
              <span className="shrink-0 px-3 py-2.5">
                <ChangeProviderLink teamId={team.id} />
              </span>
            )}
          </div>
        ) : (
          <p className="rounded-lg border border-border px-3 py-2.5 text-sm text-muted-foreground">
            <Trans>No active issue to show.</Trans>
          </p>
        )}
        {holds.length > 0 && (
          <div className="grid gap-1 rounded-lg border border-border px-3 py-2.5 text-sm">
            <p className="font-medium">
              <Trans>New runs are on hold.</Trans>
            </p>
            <ul className="grid gap-1 text-muted-foreground">
              {holds.map((hold) => (
                <li key={hold.id}>
                  <HoldDetails hold={hold} />
                </li>
              ))}
            </ul>
          </div>
        )}
      </section>

      <section aria-labelledby={`${id}-next`} className="grid gap-2">
        <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
          <h2 id={`${id}-next`} className="font-semibold">
            <Trans>Up next</Trans>
          </h2>
          <span className="text-sm text-muted-foreground">
            <Trans>By priority, then by how long the oldest trigger has waited</Trans>
          </span>
        </div>
        {entries.length ? (
          <ol className="divide-y overflow-hidden rounded-lg border border-border">
            {entries.map(({ issue, priority, waitingSince, triggers }, index) => (
              <li key={issue.id} className="flex items-baseline ps-3">
                <span className="text-xs text-muted-foreground tabular-nums" aria-hidden>
                  {i18n.number(index + 1)}.
                </span>
                <IssueLink
                  issue={issue}
                  detail={
                    <>
                      <Ago timestamp={waitingSince} />
                      {triggers.length > 0 && (
                        <span>
                          <Trans>Pending triggers:</Trans>{" "}
                          {new Intl.ListFormat(i18n.locale).format(
                            triggers.map((kind) => i18n._(triggerLabels[kind])),
                          )}
                        </span>
                      )}
                    </>
                  }
                  badge={<Badge variant="outline">{i18n._(priorityLabels[priority])}</Badge>}
                />
              </li>
            ))}
          </ol>
        ) : (
          <p className="text-sm text-muted-foreground">
            <Trans>No queued issues to show.</Trans>
          </p>
        )}
        <p className="text-xs text-muted-foreground">
          <Trans>Shows visible issues from up to the first {queueLimit} queue entries.</Trans>
        </p>
      </section>

      <section aria-labelledby={`${id}-waiting`} className="grid gap-2">
        <h2 id={`${id}-waiting`} className="font-semibold">
          <Trans>Not holding the team</Trans>
        </h2>
        <p className="text-sm text-muted-foreground">
          <Trans>
            Open waits of the team’s issues, and holds on its {recentLimit} most recent visible
            issues, outside Now and Up next.
          </Trans>
        </p>
        {waiting.length ? (
          <ul className="divide-y overflow-hidden rounded-lg border border-border">
            {waiting.map(({ issue, waits, holds: issueHolds }) => (
              <li key={issue.id}>
                <IssueLink
                  issue={issue}
                  detail={
                    <>
                      {waits.map((wait) => {
                        const what = i18n._(waitLabels[wait.kind]);
                        return (
                          <span key={wait.id}>
                            <Trans>Waiting for: {what}</Trans>
                            {wait.due_at && (
                              <>
                                {" "}
                                ·{" "}
                                <time dateTime={wait.due_at}>
                                  {i18n.date(new Date(wait.due_at), {
                                    dateStyle: "medium",
                                    timeStyle: "short",
                                  })}
                                </time>
                              </>
                            )}
                          </span>
                        );
                      })}
                      {issueHolds.map((hold) => (
                        <HoldDetails key={hold.id} hold={hold} />
                      ))}
                    </>
                  }
                />
              </li>
            ))}
          </ul>
        ) : (
          <p className="text-sm text-muted-foreground">
            <Trans>No open waits or issue holds found in this view.</Trans>
          </p>
        )}
      </section>
    </div>
  );
}

function IssueLink({
  issue,
  detail,
  badge,
}: {
  issue: QueueIssue;
  detail: ReactNode;
  badge?: ReactNode;
}) {
  return (
    <Link to="/issues" search={{ issue: issue.key }} className={rowClass}>
      <span className="min-w-0 space-y-1">
        <span className="block font-medium wrap-anywhere">{issue.title}</span>
        <span className="flex flex-wrap items-baseline gap-x-2.5 gap-y-1 text-xs text-muted-foreground">
          <span className="font-mono">{issue.key}</span>
          {detail}
        </span>
      </span>
      {badge}
    </Link>
  );
}

function HoldDetails({ hold }: { hold: Schemas["Hold"] }) {
  const { i18n } = useLingui();
  const scope = i18n._(holdScopeLabels[hold.scope_type]);
  const reason = i18n._(holdReasonLabels[hold.reason]);
  return (
    <span className="wrap-anywhere">
      <Trans>
        {scope}: {reason}
      </Trans>
      {hold.note && <> · {hold.note}</>}
    </span>
  );
}

function QueueError({ children, retry }: { children: ReactNode; retry: () => void }) {
  return (
    <p role="alert" className="text-sm text-muted-foreground">
      {children}{" "}
      <Button variant="link" size="sm" onClick={retry}>
        <Trans>Try again</Trans>
      </Button>
    </p>
  );
}

function Ago({ timestamp }: { timestamp: string }) {
  const { i18n } = useLingui();
  const date = new Date(timestamp);
  const minutes = Math.max(0, Math.floor((Date.now() - date.getTime()) / 60_000));
  const relative = new Intl.RelativeTimeFormat(i18n.locale, { numeric: "auto", style: "short" });
  const age =
    minutes < 60
      ? relative.format(-minutes, "minute")
      : minutes < 1440
        ? relative.format(-Math.floor(minutes / 60), "hour")
        : relative.format(-Math.floor(minutes / 1440), "day");
  return (
    <time dateTime={timestamp} title={i18n.date(date, { dateStyle: "medium", timeStyle: "short" })}>
      <Trans>Oldest trigger: {age}</Trans>
    </time>
  );
}
