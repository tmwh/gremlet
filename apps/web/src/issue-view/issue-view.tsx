import { Button } from "@gremlet/ui/components/button";
import { Card } from "@gremlet/ui/components/card";
import { Skeleton } from "@gremlet/ui/components/skeleton";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@gremlet/ui/components/tabs";
import { Trans, useLingui } from "@lingui/react/macro";
import { useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { CircleAlert, Info, ListTree, SquareTerminal, WifiOff, X } from "lucide-react";
import { useContext, useEffect, useEffectEvent, useMemo, useState } from "react";
import { ApiSessionContext } from "../api-session";
import { useCompany, useTeam } from "../company/queries";
import { statusColors, statusLabels } from "../issues/list-status";
import { LastMove, MoveBanner, MoveButton } from "../relocation/move-entry";
import type { Issue } from "../use-issue-list";
import { useAssignmentWords, useIssueAssignments, withAssignments } from "./assignment";
import { changedFileCount } from "./changes-model";
import { ChangesView } from "./changes-view";
import { Composer, PendingStrip, StatusLine } from "./composer";
import { Conversation, type Names, PersonMessage } from "./conversation";
import {
  buildConversation,
  type Comment,
  filterSession,
  isUnread,
  type SessionFilter,
  wholeSession,
} from "./conversation-model";
import { awaitingReview, DeliverablesView } from "./deliverables-view";
import { DocumentView } from "./document-view";
import { LeftoverOffer } from "./leftover-offer";
import {
  type Attachment,
  useActiveHolds,
  useChangeDiff,
  useChangeDocument,
  useDecideLeftover,
  useDeliverable,
  useDeliverables,
  useIssueAttachments,
  useIssueCause,
  useIssueChanges,
  useIssueComments,
  useIssueSession,
  useIssueWaits,
  useLatestRun,
  useMembers,
  useReviewDeliverable,
  useTranscript,
  useWithdrawDeliverable,
  useWorkers,
  viewKey,
} from "./queries";
import { Requests, requestElementId } from "./request-cards";
import { requestId, requestNote, useOpenRequests } from "./requests";
import { RunModel } from "./run-model";
import { useSetIssueRunModel } from "./run-model-queries";
import { SessionPanel } from "./session-panel";
import { runStatus } from "./status";
import { sentence, terminalAccess } from "./terminal-access";
import { TerminalPanel } from "./terminal-panel";

export type IssuePane = "terminal" | "session";

export function IssueView({
  issue,
  embedded = false,
  pane,
  onPane,
}: {
  issue: Issue;
  embedded?: boolean;
  pane?: IssuePane;
  onPane?: (pane?: IssuePane) => void;
}) {
  const { i18n, t } = useLingui();
  const session = useContext(ApiSessionContext);
  const company = useCompany();
  const cache = useQueryClient();
  const memberId = session?.memberId ?? "";
  const hasTeam = Boolean(issue.assignee_team_id);
  const team = useTeam(issue.assignee_team_id ?? "");
  const saveRunModel = useSetIssueRunModel(issue.id);
  const feed = useTranscript(issue.id);
  const run = useLatestRun(issue.id).data;
  const running = Boolean(run && run.state !== "ended");
  const comments = useIssueComments(issue.id);
  const attachments = useIssueAttachments(issue.id);
  const issueSession = useIssueSession(issue.id).data;
  const memberList = useMembers();
  const members = memberList.data ?? [];
  const newestStranger = (comments.data ?? [])
    .filter(
      (comment) =>
        comment.author_member_id && !members.some(({ id }) => id === comment.author_member_id),
    )
    .reduce((newest, comment) => Math.max(newest, Date.parse(comment.created_at)), 0);
  if (memberList.isSuccess && !memberList.isFetching && newestStranger > memberList.dataUpdatedAt)
    void memberList.refetch();
  const liveSince = running ? run?.started_at : undefined;
  const unread = (comments.data ?? []).filter((comment) => isUnread(comment, hasTeam, liveSince));
  const waits = useIssueWaits(issue.id).data ?? [];
  const holds = useActiveHolds().data ?? [];
  const workers = useWorkers().data ?? [];
  const open = useOpenRequests(issue.id);
  const firstRequest = open.requests.at(0);
  const [tab, setTab] = useState<"conversation" | "changes" | "deliverables">("conversation");
  const deliverables = useDeliverables(issue.id);
  const [reading, setReading] = useState<string>();
  const readDocument = useDeliverable(issue.id, reading);
  const reviewDeliverable = useReviewDeliverable(issue.id);
  const withdrawDeliverable = useWithdrawDeliverable(issue.id);
  const decideLeftover = useDecideLeftover(issue.id);
  const waitingForReview = awaitingReview(deliverables.data ?? []).length;
  const [changesRun, setChangesRun] = useState<string>();
  const changes = useIssueChanges(issue.id, changesRun);
  const [filter, setFilter] = useState<SessionFilter>(wholeSession);
  const loadDiff = useChangeDiff(issue.id);
  const loadDocument = useChangeDocument(issue.id);
  const changeCount = changedFileCount(changes.data);
  const [editing, setEditing] = useState<Comment>();
  const [draft, setDraft] = useState({ text: "", version: 0 });
  const [notice, setNotice] = useState<string>();

  const cause = useIssueCause(issue.id, true).data?.cannot_run;
  const assignments = useIssueAssignments(issue.id, issue.updated_at).data;
  const assignmentWords = useAssignmentWords(comments.data ?? []);
  const built = useMemo(
    () =>
      buildConversation({
        events: feed.events,
        comments: comments.data ?? [],
        live: feed.live,
        hasTeam,
      }),
    [feed.events, feed.live, comments.data, hasTeam],
  );
  const entries = withAssignments(built, assignments ?? [], assignmentWords.line);

  const roster = team.data?.agents ?? [];
  const lead = roster.find((agent) => agent.kind === "lead");
  const sessionAgents = new Map(
    (issueSession?.sessions ?? [])
      .flatMap((entry) => entry.agents)
      .map((agent) => [agent.id, agent]),
  );
  const startedHandles = new Map(
    feed.events
      .filter((event) => event.kind === "subagent.started")
      .map((event) => {
        const payload = (event.payload ?? {}) as { native_ref?: string; handle?: string };
        return [payload.native_ref ?? "", payload.handle ?? ""];
      }),
  );
  const names: Names = {
    agent(id) {
      const known = id ? sessionAgents.get(id) : undefined;
      const isLead = !id || id === "lead" || known?.kind === "lead";
      const handle = startedHandles.get((known?.native_ref ?? id ?? "").replace(/^subagent:/, ""));
      const member = known?.agent_id
        ? roster.find((agent) => agent.id === known.agent_id)
        : isLead
          ? lead
          : roster.find((agent) => agent.handle === handle || `subagent:${agent.handle}` === id);
      const named = known || Boolean(handle) || id?.startsWith("subagent:");
      const fallback = isLead
        ? t`Team lead`
        : named
          ? (known?.label ?? id?.replace(/^subagent:/, "") ?? "")
          : t`Agent`;
      return {
        name: member?.name ?? fallback,
        role: member?.role_description ?? (isLead ? t`Lead` : named ? t`Subagent` : ""),
        seed: member?.avatar_seed ?? member?.id ?? id ?? issue.id,
        lead: isLead,
      };
    },
    member(id) {
      if (!id) return t`Someone`;
      if (id === memberId) return t`You`;
      return members.find((member) => member.id === id)?.name ?? t`A member`;
    },
  };
  const leadName = lead?.name ?? t`The team`;
  const isAgent = (selected: string) => (agent: string | null) =>
    agent === selected ||
    (sessionAgents.get(selected)?.kind === "lead" && (!agent || agent === "lead"));
  const shown = filterSession(entries, filter, isAgent(filter.agent ?? ""));
  const leadAgent = (issueSession?.sessions ?? [])
    .flatMap((entry) => entry.agents)
    .findLast((agent) => agent.kind === "lead");

  const byComment = new Map<string, Attachment[]>();
  const onIssue: Attachment[] = [];
  for (const attachment of attachments.data ?? []) {
    if (!attachment.comment_id) onIssue.push(attachment);
    else
      byComment.set(attachment.comment_id, [
        ...(byComment.get(attachment.comment_id) ?? []),
        attachment,
      ]);
  }

  const currentRunSteps = entries.flatMap((entry) =>
    entry.type === "work" && entry.runId === run?.id ? entry.steps : [],
  );
  const streaming = feed.live.find((item) => item.kind === "message" && item.run_id === run?.id);
  const status = runStatus({
    issue,
    run,
    session: issueSession,
    holds,
    waits,
    workers,
    steps: currentRunSteps,
    streaming: streaming ? streaming.agent : null,
    limitNotice: entries.findLast(
      (entry): entry is Extract<(typeof entries)[number], { type: "notice" }> =>
        entry.type === "notice" && entry.code === "account_limited",
    ),
    request: firstRequest && requestNote(firstRequest),
  });
  const attempt = issueSession?.runs.find((entry) => entry.id === run?.id)?.attempts.at(-1);
  const workerId = attempt?.worker_id ?? team.data?.target_worker_id;
  const workerName = workers.find((worker) => worker.id === workerId)?.name;
  const workspaceWorkerId = issueSession?.runs
    .flatMap((entry) => entry.attempts)
    .findLast((entry) => entry.worker_id)?.worker_id;
  const workspaceWorker = workers.find((worker) => worker.id === (workspaceWorkerId ?? workerId));
  const access =
    embedded || !onPane
      ? null
      : terminalAccess({
          memberId,
          role: session?.role,
          responsibleId: issue.responsible_member_id,
          worker: workspaceWorker,
        });
  const unavailable = issue.closed_at
    ? t`The issue is closed, and so is its workspace.`
    : issueSession && !workspaceWorkerId
      ? t`This issue has no workspace on a worker yet. It gets one at its first run.`
      : workspaceWorker && workspaceWorker.status !== "online"
        ? t`${workspaceWorker.name} is not connected. A terminal opens once it is back.`
        : undefined;
  const hasPane = Boolean(onPane) && !embedded;
  const paneTab = pane === "terminal" && access ? "terminal" : "session";
  const paneOpen = hasPane && (pane === "session" || (pane === "terminal" && Boolean(access)));
  const [paneMounted, setPaneMounted] = useState(paneOpen);
  if (paneOpen && !paneMounted) setPaneMounted(true);
  const togglePane = useEffectEvent((event: KeyboardEvent) => {
    if (!access || !onPane || event.key !== "\\" || !(event.metaKey || event.ctrlKey)) return;
    event.preventDefault();
    onPane(paneOpen && paneTab === "terminal" ? undefined : "terminal");
  });
  const showCompactions = () => {
    setFilter({ ...filter, agent: leadAgent?.id });
    if (!window.matchMedia("(min-width: 80rem)").matches) onPane?.(undefined);
    requestAnimationFrame(() =>
      document.querySelector("[data-compaction]")?.scrollIntoView({ block: "center" }),
    );
  };
  useEffect(() => {
    document.addEventListener("keydown", togglePane);
    return () => document.removeEventListener("keydown", togglePane);
  }, []);

  const takeOver = async () => {
    if (!session) return;
    const { client, header } = company.request();
    await client.POST("/v1/issues/{issue}/update", {
      params: { header, path: { issue: issue.id } },
      body: { responsible_member_id: session.memberId },
    });
    void cache.invalidateQueries({ queryKey: viewKey(company, issue.id) });
  };

  const opening =
    issue.description || onIssue.length ? (
      <PersonMessage
        comment={{
          id: issue.id,
          body: issue.description,
          created_at: issue.created_at,
          edited_at: null,
        }}
        name={issue.created_by_member_id ? names.member(issue.created_by_member_id) : leadName}
        attachments={onIssue}
      />
    ) : null;

  const view = (
    <Card className="gap-0 overflow-hidden border bg-card py-0 ring-0">
      <header className="flex flex-wrap items-baseline gap-x-3 gap-y-1 border-b border-border px-3 py-3 sm:px-5">
        <span className="font-mono text-xs text-muted-foreground">{issue.key}</span>
        {embedded ? (
          <Link
            to="/issues"
            search={{ issue: issue.key }}
            className="min-w-0 flex-1 font-semibold wrap-anywhere hover:underline max-sm:order-last max-sm:basis-full"
          >
            {issue.title}
          </Link>
        ) : (
          <h2 className="min-w-0 flex-1 font-semibold wrap-anywhere max-sm:order-last max-sm:basis-full">
            {issue.title}
          </h2>
        )}
        <span className={`text-xs font-medium ${statusColors[issue.status]}`}>
          {i18n._(statusLabels[issue.status])}
        </span>
        {team.data && (
          <Link
            to="/teams/$teamId"
            params={{ teamId: team.data.id }}
            className="inline-flex items-center rounded-full border border-border px-2 py-0.5 text-xs hover:bg-accent/50 max-[760px]:min-h-11 max-[760px]:px-3"
          >
            {team.data.name}
          </Link>
        )}
        {issue.assignee_team_id && team.isPending && (
          <Skeleton
            aria-hidden
            className="inline-flex w-20 items-center rounded-full border border-transparent px-2 py-0.5 text-xs max-[760px]:min-h-11"
          >
            {"\u00a0"}
          </Skeleton>
        )}
        {issue.assigned_by && (
          <span className="text-xs text-muted-foreground" data-assigned-by>
            {assignmentWords.short(issue.assigned_by)}
          </span>
        )}
        {embedded && (
          <Link
            to="/issues"
            search={{ issue: issue.key }}
            className="text-xs text-link underline-offset-4 hover:underline"
          >
            <Trans>Open issue</Trans>
          </Link>
        )}
        <div
          data-scrolls-sideways
          className="contents max-[760px]:-mx-1 max-[760px]:flex max-[760px]:basis-full max-[760px]:gap-1 max-[760px]:overflow-x-auto max-[760px]:px-1"
        >
          <div
            role="tablist"
            aria-label={t`Show`}
            className="flex flex-wrap gap-1 max-[760px]:shrink-0 max-[760px]:flex-nowrap"
          >
            {(["conversation", "changes", "deliverables"] as const).map((id) => (
              <Button
                key={id}
                role="tab"
                variant={tab === id ? "secondary" : "ghost"}
                size="sm"
                aria-selected={tab === id}
                onClick={() => setTab(id)}
              >
                {id === "conversation"
                  ? t`Conversation`
                  : id === "changes"
                    ? t`Changes`
                    : t`Deliverables`}
                {id === "changes" && changeCount > 0 && (
                  <span className="ms-1 tabular-nums">{changeCount}</span>
                )}
                {id === "deliverables" && waitingForReview > 0 && (
                  <span className="ms-1 tabular-nums">{waitingForReview}</span>
                )}
              </Button>
            ))}
          </div>
          {hasPane && onPane && (
            <Button
              variant="ghost"
              size="sm"
              aria-pressed={paneOpen && paneTab === "session"}
              onClick={() => onPane(paneOpen && paneTab === "session" ? undefined : "session")}
            >
              <ListTree aria-hidden />
              <Trans>Session</Trans>
            </Button>
          )}
          {access && onPane && (
            <Button
              variant="ghost"
              size="sm"
              aria-pressed={paneOpen && paneTab === "terminal"}
              aria-keyshortcuts="Meta+Backslash"
              title={t`Show or hide the terminal (⌘\\)`}
              onClick={() => onPane(paneOpen && paneTab === "terminal" ? undefined : "terminal")}
            >
              <SquareTerminal aria-hidden />
              <Trans>Terminal</Trans>
            </Button>
          )}
          {team.data && <MoveButton team={team.data} issue={issue} />}
        </div>
      </header>
      {team.data && <MoveBanner team={team.data} issue={issue} />}
      <LastMove
        issueId={issue.id}
        className="border-b border-border px-3 py-1.5 text-xs text-muted-foreground empty:hidden sm:px-5"
      />
      <LeftoverOffer
        leftovers={issueSession?.leftovers ?? []}
        workerName={(id) => workers.find((worker) => worker.id === id)?.name}
        onDecide={decideLeftover}
      />
      {hasTeam && (
        <div className="px-3 pt-2 sm:px-5">
          <RunModel issue={issue} team={team.data} onSave={saveRunModel} />
        </div>
      )}
      {issue.unrouted && (
        <p
          role="status"
          className="flex items-center gap-2 border-b border-border bg-muted/60 px-3 py-2 text-sm sm:px-5"
          data-unrouted
        >
          <Info aria-hidden className="size-4 shrink-0" />
          {sentence(issue.unrouted)}
        </p>
      )}
      {(feed.status === "reconnecting" ||
        feed.status === "error" ||
        feed.status === "unauthorized") && (
        <p
          role={feed.status === "reconnecting" ? "status" : "alert"}
          className="flex items-center gap-2 border-b border-border bg-muted/60 px-3 py-2 text-sm sm:px-5"
        >
          {feed.status === "reconnecting" ? (
            <WifiOff aria-hidden className="size-4" />
          ) : (
            <CircleAlert aria-hidden className="size-4" />
          )}
          {feed.status === "reconnecting"
            ? t`Reconnecting. Nothing is lost: the conversation continues from where it stopped.`
            : feed.status === "unauthorized"
              ? t`Your session has ended. Sign in again to follow this issue live.`
              : t`This issue’s live conversation is not available to you.`}
        </p>
      )}
      {tab === "deliverables" ? (
        deliverables.isError ? (
          <p role="alert" className="px-5 py-10 text-center text-sm text-muted-foreground">
            <Trans>Could not load what was submitted for review.</Trans>
          </p>
        ) : reading ? (
          readDocument.data ? (
            <DocumentView
              detail={readDocument.data}
              items={deliverables.data ?? []}
              review={reviewDeliverable}
              onBack={() => setReading(undefined)}
              onOpen={setReading}
              memberName={names.member}
              agentName={(id) => names.agent(id).name}
            />
          ) : (
            <p
              role={readDocument.isError ? "alert" : "status"}
              className="px-5 py-10 text-center text-sm text-muted-foreground"
            >
              {readDocument.isError ? (
                <Trans>Could not load this document.</Trans>
              ) : (
                <Trans>Loading the document…</Trans>
              )}
            </p>
          )
        ) : deliverables.data ? (
          <DeliverablesView
            onRead={setReading}
            withdraw={withdrawDeliverable}
            items={deliverables.data}
            review={reviewDeliverable}
            memberName={names.member}
            agentName={(id) => names.agent(id).name}
          />
        ) : (
          <p role="status" className="px-5 py-10 text-center text-sm text-muted-foreground">
            <Trans>Loading the deliverables…</Trans>
          </p>
        )
      ) : tab === "changes" ? (
        changes.isError ? (
          <p role="alert" className="px-5 py-10 text-center text-sm text-muted-foreground">
            <Trans>Could not load what this issue changed.</Trans>
          </p>
        ) : changes.data ? (
          <ChangesView
            report={changes.data}
            load={loadDiff}
            loadDocument={loadDocument}
            workerName={workspaceWorker?.name}
            workerOffline={
              Boolean(workers.find((worker) => worker.id === changes.data.worker_id)) &&
              workers.find((worker) => worker.id === changes.data.worker_id)?.status !== "online"
            }
            onRun={setChangesRun}
            pullRequests={deliverables.data ?? []}
            onOpenDeliverable={(id) => {
              setReading(undefined);
              setTab("deliverables");
              requestAnimationFrame(() =>
                window.document
                  .getElementById(`deliverable-${id}`)
                  ?.scrollIntoView({ block: "center" }),
              );
            }}
          />
        ) : (
          <p role="status" className="px-5 py-10 text-center text-sm text-muted-foreground">
            <Trans>Loading the changes…</Trans>
          </p>
        )
      ) : feed.status === "loading" && feed.events.length === 0 ? (
        <p role="status" className="px-5 py-10 text-center text-sm text-muted-foreground">
          <Trans>Loading the conversation…</Trans>
        </p>
      ) : (
        <Conversation
          entries={shown}
          opening={opening}
          attachments={byComment}
          names={names}
          live={running}
          filter={filter}
        />
      )}
      <Requests
        issueId={issue.id}
        requests={open.requests}
        teamName={team.data?.name ?? t`The team`}
        agentName={(id) => names.agent(id).name}
        memberName={names.member}
      />
      {open.isError && (
        <p role="alert" className="px-5 pb-2 text-sm text-muted-foreground">
          <Trans>Could not load what this issue is waiting for.</Trans>
        </p>
      )}
      {comments.isError && (
        <p role="alert" className="px-5 pb-2 text-sm text-muted-foreground">
          <Trans>Could not load comments.</Trans>
        </p>
      )}
      <div className="border-t border-border bg-background/60">
        <StatusLine
          status={status}
          issue={issue}
          cause={cause}
          run={run}
          agentName={(id) => names.agent(id).name}
          onTakeOver={
            session && cause?.cause === "responsible_deactivated" && cause.may_act
              ? () => void takeOver()
              : undefined
          }
          onShow={
            firstRequest
              ? () => {
                  const card = document.getElementById(requestElementId(requestId(firstRequest)));
                  card?.scrollIntoView({ behavior: "smooth", block: "center" });
                  card?.focus({ preventScroll: true });
                }
              : undefined
          }
        />
        <PendingStrip
          comments={unread}
          memberId={memberId}
          memberName={names.member}
          leadName={leadName}
          canSendNow={status.kind === "working"}
          onEdit={(comment) => {
            setEditing(comment);
            setDraft((current) => ({ text: comment.body, version: current.version + 1 }));
          }}
          onNotice={setNotice}
        />
        {!issue.archived_at && (
          <Composer
            issue={issue}
            team={team.data}
            status={status}
            leadName={leadName}
            workerName={workerName}
            editing={editing}
            draftSeed={draft}
            onEditDone={() => setEditing(undefined)}
            notice={notice}
            onNotice={setNotice}
          />
        )}
      </div>
    </Card>
  );
  if (!hasPane || !onPane || !paneMounted) return view;
  return (
    <div
      className={
        paneOpen ? "xl:grid xl:grid-cols-[minmax(0,1fr)_400px] xl:items-start xl:gap-3" : undefined
      }
    >
      {view}
      <aside
        aria-label={t`Issue context`}
        hidden={!paneOpen}
        className="min-w-0 border bg-card p-4 max-xl:fixed max-xl:inset-y-0 max-xl:right-0 max-xl:z-40 max-xl:w-full max-xl:max-w-md max-xl:overflow-y-auto max-xl:shadow-xl max-[760px]:pb-24 xl:sticky xl:top-4 xl:rounded-xl"
      >
        <Tabs value={paneTab} onValueChange={(value) => onPane(value as IssuePane)}>
          <div className="flex items-center justify-between gap-2">
            <TabsList variant="line">
              <TabsTrigger value="session">
                <Trans>Session</Trans>
              </TabsTrigger>
              {access && (
                <TabsTrigger value="terminal">
                  <Trans>Terminal</Trans>
                </TabsTrigger>
              )}
            </TabsList>
            <Button
              variant="ghost"
              size="icon-sm"
              aria-label={t`Close the pane`}
              onClick={() => onPane(undefined)}
            >
              <X aria-hidden />
            </Button>
          </div>
          <TabsContent value="session" className="pt-2">
            <SessionPanel
              agents={(issueSession?.sessions ?? [])
                .flatMap((entry) => entry.agents)
                .map((agent) => ({ id: agent.id, ...names.agent(agent.id) }))}
              entries={entries}
              isAgent={isAgent}
              filter={filter}
              onFilter={setFilter}
              tokens={entries.reduce(
                (sum, entry) => sum + (entry.type === "run" ? entry.tokens : 0),
                0,
              )}
              compactions={(issueSession?.runs ?? []).reduce(
                (sum, run) => sum + run.compactions,
                0,
              )}
              onShowCompactions={showCompactions}
            />
          </TabsContent>
          {access && (
            <TabsContent value="terminal" keepMounted className="pt-2">
              <TerminalPanel
                issueId={issue.id}
                issueKey={issue.key}
                workerName={workspaceWorker?.name ?? workerName}
                access={access}
                unavailable={unavailable}
              />
            </TabsContent>
          )}
        </Tabs>
      </aside>
    </div>
  );
}
