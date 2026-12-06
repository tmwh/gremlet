import { Button, buttonVariants } from "@gremlet/ui/components/button";
import { Card, CardContent } from "@gremlet/ui/components/card";
import { Skeleton } from "@gremlet/ui/components/skeleton";
import { Trans, useLingui } from "@lingui/react/macro";
import { Link } from "@tanstack/react-router";
import { ArrowLeft } from "lucide-react";
import { type ReactNode, useContext, useEffect, useEffectEvent, useRef, useState } from "react";
import { type ApiSession, ApiSessionContext } from "./api-session";
import { RecoveryCard } from "./company/orchestration/recovery";
import { useProjects, useTeams } from "./company/queries";
import { getInstanceUrl } from "./instance-config";
import { type IssuePane, IssueView } from "./issue-view/issue-view";
import { LeftoversCard } from "./issues/leftovers";
import { IssueListFilters } from "./issues/list-filters";
import { IssueRows } from "./issues/list-rows";
import { SecretSettings } from "./secrets/secret-settings";
import { SurfaceEmptyState, SurfacePage } from "./surface-page";
import { surfaces } from "./surfaces";
import {
  type Issue,
  type IssueFilters,
  useIssue,
  useIssueList,
  useMarkIssueRead,
} from "./use-issue-list";
import { useWebAuth } from "./web-auth";

export function IssueListPage({
  reference,
  pane,
  onPane,
}: {
  reference?: string;
  pane?: IssuePane;
  onPane?: (pane?: IssuePane) => void;
}) {
  const auth = useWebAuth();
  const session = useContext(ApiSessionContext);
  const instance = getInstanceUrl();

  return (
    <SurfacePage surface={surfaces.issues} detail={Boolean(reference)}>
      {instance && session?.origin === instance.origin ? (
        <IssueResults
          key={JSON.stringify([instance.origin, session.organizationId, session.memberId])}
          instance={instance}
          session={session}
          reference={reference}
          pane={pane}
          onPane={onPane}
        />
      ) : (
        <IssueNotice>
          {auth?.state.kind === "signed-in" ? (
            <p>
              <Trans>This account does not belong to an organization yet.</Trans>
            </p>
          ) : instance ? (
            <>
              <p>
                <Trans>Sign in to view issues for your organization.</Trans>
              </p>
              <Button nativeButton={false} render={<Link to="/sign-in" />}>
                <Trans>Sign in</Trans>
              </Button>
            </>
          ) : (
            <p>
              <Trans>Connect to a Gremlet instance to view issues.</Trans>
            </p>
          )}
        </IssueNotice>
      )}
    </SurfacePage>
  );
}

function IssueResults({
  instance,
  session,
  reference,
  pane,
  onPane,
}: {
  instance: URL;
  session: ApiSession;
  reference?: string;
  pane?: IssuePane;
  onPane?: (pane?: IssuePane) => void;
}) {
  const { t } = useLingui();
  const [filters, setFilters] = useState<IssueFilters>({});
  const [activeId, setActiveId] = useState<string>();
  const [feedback, setFeedback] = useState<{ key: string; error: boolean }>();
  const list = useIssueList(instance, session, filters, !reference);
  const selected = useIssue(reference, Boolean(reference));
  const mark = useMarkIssueRead();
  const projects = useProjects();
  const teams = useTeams();
  const result = reference ? selected : list;
  const issues = reference
    ? selected.data
      ? [selected.data]
      : []
    : (list.data?.pages.flatMap((page) => page.items) ?? []);
  const resultsRef = useRef<HTMLDivElement>(null);
  const backLink = useRef<HTMLAnchorElement>(null);
  const filterRegion = useRef<HTMLDivElement>(null);
  const restoreFocus = useRef(false);
  const hasListData = Boolean(list.data);
  const rows = () =>
    Array.from(resultsRef.current?.querySelectorAll<HTMLAnchorElement>("[data-issue-row]") ?? []);

  useEffect(() => {
    if (reference) {
      backLink.current?.focus();
      restoreFocus.current = true;
    } else if (hasListData && restoreFocus.current) {
      const target = Array.from(
        resultsRef.current?.querySelectorAll<HTMLAnchorElement>("[data-issue-row]") ?? [],
      ).find((row) => row.dataset.issueRow === activeId);
      (target ?? filterRegion.current?.querySelector("select"))?.focus();
      restoreFocus.current = false;
    }
  }, [reference, hasListData, activeId]);

  async function markRead(issue: Issue) {
    if (mark.isPending || (!issue.unread_comments && !issue.unread_mentions)) return;
    const focused = document.activeElement;
    setFeedback(undefined);
    try {
      await mark.mutateAsync(issue);
      setFeedback({ key: issue.key, error: false });
      if (
        focused instanceof HTMLElement &&
        (focused.getAttribute("aria-keyshortcuts") === "E" ||
          (filters.unread && focused.dataset.issueRow === issue.id)) &&
        (document.activeElement === focused ||
          (!focused.isConnected && document.activeElement === document.body))
      ) {
        const links = rows();
        (
          links.find((row) =>
            filters.unread ? row.dataset.issueRow !== issue.id : row.dataset.issueRow === issue.id,
          ) ??
          backLink.current ??
          filterRegion.current?.querySelector("select")
        )?.focus();
      }
    } catch {
      setFeedback({ key: issue.key, error: true });
    }
  }

  const handleKey = useEffectEvent((event: KeyboardEvent) => {
    if (
      event.defaultPrevented ||
      event.isComposing ||
      event.altKey ||
      event.ctrlKey ||
      event.metaKey ||
      event.shiftKey
    )
      return;
    const target = event.target instanceof Element ? event.target : document.activeElement;
    if (
      target?.closest(
        "input, textarea, select, [contenteditable]:not([contenteditable=false]), [role=combobox], [role=textbox], [role=menu], [role=menuitem]",
      ) ||
      document.querySelector(
        'dialog[open], [role="dialog"][aria-modal="true"], [role="alertdialog"][aria-modal="true"]',
      )
    )
      return;

    const key = event.key.toLowerCase();
    if (key === "e" && !event.repeat) {
      const issue = reference ? selected.data : issues.find((entry) => entry.id === activeId);
      if (issue && (issue.unread_comments || issue.unread_mentions)) {
        event.preventDefault();
        void markRead(issue);
      }
    } else if (!reference && (key === "j" || key === "k")) {
      const links = rows();
      if (links.length === 0) return;
      const current = links.findIndex((row) => row.dataset.issueRow === activeId);
      const next =
        current < 0
          ? key === "j"
            ? 0
            : links.length - 1
          : Math.max(0, Math.min(links.length - 1, current + (key === "j" ? 1 : -1)));
      event.preventDefault();
      links[next]?.focus();
    }
  });

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => handleKey(event);
    document.addEventListener("keydown", onKeyDown);
    return () => document.removeEventListener("keydown", onKeyDown);
  }, []);

  const hasFilters = Object.values(filters).some(Boolean);
  return (
    <>
      {reference ? (
        <div className="mb-4 space-y-3 max-[760px]:hidden">
          <Link
            ref={backLink}
            to="/issues"
            search={{ issue: undefined }}
            className={buttonVariants({ variant: "outline" })}
          >
            <ArrowLeft aria-hidden />
            <Trans>Back to all issues</Trans>
          </Link>
          <p className="text-sm text-muted-foreground">
            <Trans>Selected issue:</Trans>{" "}
            <span className="font-mono">{selected.data?.key ?? reference}</span>
          </p>
        </div>
      ) : (
        <div ref={filterRegion}>
          <IssueListFilters
            filters={filters}
            projects={projects.data ?? []}
            teams={teams.data ?? []}
            memberId={session.memberId}
            issues={issues}
            onChange={(next) => {
              setFilters(next);
              setActiveId(undefined);
              setFeedback(undefined);
            }}
          />
          {projects.isError || teams.isError ? (
            <p className="mb-4 flex flex-wrap items-center gap-2 text-sm text-muted-foreground">
              <Trans>Could not load some project or team names.</Trans>
              <Button
                variant="outline"
                size="sm"
                onClick={() => {
                  if (projects.isError) void projects.refetch();
                  if (teams.isError) void teams.refetch();
                }}
              >
                <Trans>Retry loading names</Trans>
              </Button>
            </p>
          ) : null}
          <RecoveryCard onEnded={() => void (reference ? selected.refetch() : list.refetch())} />
          <LeftoversCard />
        </div>
      )}
      {!reference && issues.length > 0 && (
        <p className="mb-2 hidden text-xs text-muted-foreground sm:block">
          <Trans>
            <kbd>J</kbd> / <kbd>K</kbd> to move · <kbd>E</kbd> to mark read
          </Trans>
        </p>
      )}
      {feedback && (
        <p
          role={feedback.error ? "alert" : "status"}
          className="mb-2 text-sm text-muted-foreground"
        >
          {feedback.error
            ? t`Could not mark ${feedback.key} as read.`
            : t`Marked ${feedback.key} as read.`}
        </p>
      )}
      <div ref={resultsRef}>
        {result.data === undefined ? (
          result.isError ? (
            <IssueNotice>
              <p role="alert">
                {reference ? t`Could not load this issue.` : t`Could not load issues.`}
              </p>
              <Button variant="outline" onClick={() => void result.refetch()}>
                <Trans>Try again</Trans>
              </Button>
            </IssueNotice>
          ) : (
            <IssueLoading selected={Boolean(reference)} />
          )
        ) : reference && selected.data ? (
          <IssueView key={selected.data.id} issue={selected.data} pane={pane} onPane={onPane} />
        ) : issues.length > 0 ? (
          <Card className="gap-0 border bg-card py-0 ring-0">
            <IssueRows
              issues={issues}
              projects={new Map(projects.data?.map(({ id, name }) => [id, name]))}
              teams={new Map(teams.data?.map(({ id, name }) => [id, name]))}
              memberId={session.memberId}
              activeId={activeId}
              selected={Boolean(reference)}
              marking={mark.isPending}
              onActive={(issue) => {
                if (!reference) setActiveId(issue.id);
              }}
              onMarkRead={(issue) => void markRead(issue)}
            />
            {!reference && list.hasNextPage && (
              <div className="flex flex-wrap items-center justify-end gap-3 border-t px-4 py-3">
                {list.isFetchNextPageError && (
                  <p role="alert" className="text-sm text-muted-foreground">
                    <Trans>Could not load more issues.</Trans>
                  </p>
                )}
                <Button
                  variant="outline"
                  disabled={list.isFetchingNextPage}
                  onClick={() => void list.fetchNextPage()}
                >
                  {list.isFetchingNextPage ? t`Loading more issues` : t`Load more`}
                </Button>
              </div>
            )}
          </Card>
        ) : reference || hasFilters ? (
          <IssueNotice>
            <h2 className="font-medium">
              {reference ? t`Issue not found` : t`No issues match these filters`}
            </h2>
          </IssueNotice>
        ) : (
          <SurfaceEmptyState surface={surfaces.issues} />
        )}
      </div>
      {reference && selected.data && (
        <IssueSecrets key={selected.data.id} issueId={selected.data.id} />
      )}
    </>
  );
}

function IssueSecrets({ issueId }: { issueId: string }) {
  const [open, setOpen] = useState(false);
  return (
    <details
      className="mt-4 rounded-xl border bg-card"
      onToggle={(event) => setOpen(event.currentTarget.open)}
    >
      <summary className="cursor-pointer rounded-xl px-4 py-3 text-sm font-medium">
        <Trans>Issue secrets</Trans>
      </summary>
      {open && (
        <div className="px-4 pb-4">
          <SecretSettings scope={{ kind: "issue", id: issueId }} />
        </div>
      )}
    </details>
  );
}

function IssueLoading({ selected }: { selected: boolean }) {
  const { t } = useLingui();
  return (
    <Card role="status" className="border bg-card ring-0">
      <span className="sr-only">{selected ? t`Loading issue` : t`Loading issues`}</span>
      <CardContent aria-hidden className="space-y-3">
        <Skeleton className="h-6 w-full motion-reduce:animate-none" />
        <Skeleton className="h-6 w-3/4 motion-reduce:animate-none" />
        <Skeleton className="h-6 w-5/6 motion-reduce:animate-none" />
      </CardContent>
    </Card>
  );
}

function IssueNotice({ children }: { children: ReactNode }) {
  return (
    <Card className="border bg-card text-sm ring-0">
      <CardContent className="flex flex-wrap items-center gap-3">{children}</CardContent>
    </Card>
  );
}
