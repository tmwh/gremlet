import {
  type EventSourceFactory,
  type EventSourceHandlers,
  EventSourceResponseError,
  type EventSourceResult,
} from "@gremlet/sync";
import { InfiniteQueryObserver, QueryClient } from "@tanstack/react-query";
import { afterEach, expect, test, vi } from "vitest";
import type { ApiSession } from "./api-session";
import { companyKey } from "./company/scope";
import { runIssueStream } from "./issue-stream";
import { issueListKey } from "./use-issue-list";

const instance = new URL("https://gremlet.example");
const session: ApiSession = {
  origin: instance.origin,
  organizationId: "org_00000000000000000000000000000001",
  memberId: "mem_00000000000000000000000000000001",
  credential: { kind: "cookie" },
};
const key = issueListKey(instance, session);
const ready = { type: "ready", data: '{"cursors":{"org":"org:10"}}', id: "org:10" };
const issueCreated = {
  type: "change",
  data: JSON.stringify({
    topic: "org",
    entity_type: "issue",
    entity_id: "iss_00000000000000000000000000000001",
    operation: "created",
    occurred_at: "2026-11-30T22:30:00Z",
    data: {},
  }),
};

function setup() {
  const queryClient = new QueryClient();
  const controller = new AbortController();
  return {
    instance,
    session,
    queryClient,
    controller,
    signal: controller.signal,
    onUnauthorized: vi.fn(),
    cursors: {
      read: vi.fn<(key: string) => Promise<string | undefined>>().mockResolvedValue(undefined),
      write: vi
        .fn<(key: string, cursor: string | undefined) => Promise<void>>()
        .mockResolvedValue(undefined),
    },
  };
}

afterEach(() => vi.useRealTimers());

test("ready replaces an in-flight snapshot and issue changes refresh the list and orchestration", async () => {
  const options = setup();
  const queryFn = vi
    .fn<(context: { signal: AbortSignal }) => Promise<string[]>>()
    .mockImplementationOnce(
      ({ signal }) =>
        new Promise((resolve) => signal.addEventListener("abort", () => resolve(["old"]))),
    )
    .mockResolvedValueOnce(["after ready"])
    .mockResolvedValueOnce(["after change"]);
  const observer = new InfiniteQueryObserver(options.queryClient, {
    queryKey: key,
    queryFn,
    initialPageParam: undefined,
    getNextPageParam: () => undefined,
  });
  const unsubscribe = observer.subscribe(() => {});
  let connect!: (handlers: EventSourceHandlers) => void;
  const connected = new Promise<EventSourceHandlers>((resolve) => {
    connect = resolve;
  });
  const open = vi.fn<EventSourceFactory>().mockImplementation((request, handlers) => {
    connect(handlers);
    return new Promise<EventSourceResult>((stop) =>
      request.signal?.addEventListener("abort", () => stop("aborted"), { once: true }),
    );
  });
  const running = runIssueStream({ ...options, open });
  try {
    const handlers = await connected;
    const request = open.mock.calls[0]?.[0];
    if (!request) throw new Error("Expected the stream to open.");
    expect(new URL(request.url).href).toBe("https://gremlet.example/v1/stream?topics=org");
    expect(request.init).toEqual({
      credentials: "same-origin",
      headers: { "Gremlet-Organization": session.organizationId },
      redirect: "error",
    });
    expect(queryFn).toHaveBeenCalledOnce();
    await handlers.onEvent(ready);
    await vi.waitFor(() =>
      expect(observer.getCurrentResult().data?.pages).toEqual([["after ready"]]),
    );
    expect(queryFn.mock.calls[0]?.[0].signal.aborted).toBe(true);

    const invalidate = vi.spyOn(options.queryClient, "invalidateQueries");
    await handlers.onEvent({ type: "heartbeat", data: "{}" });
    await handlers.onEvent({ ...issueCreated, data: '{"topic":"org","entity_type":"team"}' });
    await handlers.onEvent({ ...issueCreated, data: "not JSON" });
    expect(invalidate).not.toHaveBeenCalled();
    await handlers.onEvent(issueCreated);
    await vi.waitFor(() =>
      expect(observer.getCurrentResult().data?.pages).toEqual([["after change"]]),
    );
    expect(invalidate).toHaveBeenCalledTimes(2);
    expect(invalidate).toHaveBeenCalledWith({ queryKey: key });
    expect(invalidate).toHaveBeenCalledWith({
      queryKey: [...companyKey(instance, session), "orchestration"],
    });
    expect(queryFn).toHaveBeenCalledTimes(3);
  } finally {
    unsubscribe();
    options.controller.abort();
    await running;
  }
});

test("reset clears the scoped cursor and refreshes before the next connection resumes after the last complete transaction", async () => {
  vi.useFakeTimers();
  const options = setup();
  const storageKey = JSON.stringify([instance.origin, session.organizationId, session.memberId]);
  const invalidate = vi.spyOn(options.queryClient, "invalidateQueries");
  options.cursors.read.mockResolvedValue("org:100");
  const open = vi
    .fn<EventSourceFactory>()
    .mockImplementationOnce(async ({ lastEventId }, { onEvent, onCursor }) => {
      expect(lastEventId).toBe("org:100");
      await onEvent({ type: "reset", data: '{"topic":"org"}' });
      expect(options.cursors.write).toHaveBeenCalledExactlyOnceWith(storageKey, undefined);
      await onEvent(ready);
      onCursor?.("org:10");
      await onEvent(issueCreated);
      await onEvent({ type: "change", data: '{"topic":"org","entity_type":"organization"}' });
      onCursor?.("org:11");
      await onEvent(issueCreated);
      return "eof";
    })
    .mockResolvedValueOnce("stopped");

  const running = runIssueStream({ ...options, open });
  await vi.advanceTimersByTimeAsync(499);
  expect(open).toHaveBeenCalledOnce();
  expect(invalidate).toHaveBeenCalled();
  expect(options.cursors.read).toHaveBeenCalledExactlyOnceWith(storageKey);
  expect(options.cursors.write.mock.calls).toEqual([
    [storageKey, undefined],
    [storageKey, "org:10"],
    [storageKey, "org:11"],
  ]);
  await vi.advanceTimersByTimeAsync(1);
  await running;
  expect(open).toHaveBeenCalledTimes(2);
  expect(open.mock.calls[1]?.[0].lastEventId).toBe("org:11");
});

test("company changes refresh only company queries in the stream session", async () => {
  const options = setup();
  const scope = companyKey(instance, session);
  const projects = [...scope, "projects"];
  const roster = [...scope, "roster", "team-1"];
  const otherScopes = [
    companyKey(new URL("https://other.example"), session),
    companyKey(instance, { ...session, organizationId: "org_other" }),
    companyKey(instance, { ...session, memberId: "mem_other" }),
  ].map((scope) => [...scope, "projects"]);
  for (const queryKey of [key, projects, roster, ...otherScopes]) {
    options.queryClient.setQueryData(queryKey, []);
  }
  const open: EventSourceFactory = async (_request, { onEvent }) => {
    for (const entity_type of [
      "project",
      "project_repository",
      "team",
      "agent",
      "workspace_policy",
      "organization",
      "worker",
    ]) {
      options.queryClient.setQueryData(projects, []);
      options.queryClient.setQueryData(roster, []);
      await onEvent({
        type: "change",
        data: JSON.stringify({
          topic: "org",
          entity_type,
          entity_id: "entity-1",
          operation: "updated",
        }),
      });
      await vi.waitFor(() => {
        expect(options.queryClient.getQueryState(projects)?.isInvalidated).toBe(true);
        expect(options.queryClient.getQueryState(roster)?.isInvalidated).toBe(true);
      });
    }
    return "stopped";
  };
  await runIssueStream({ ...options, open });
  for (const queryKey of [key, ...otherScopes]) {
    expect(options.queryClient.getQueryState(queryKey)?.isInvalidated).toBe(false);
  }
});

test("run, wait, and hold changes invalidate only session-scoped orchestration queries", async () => {
  const options = setup();
  const scope = companyKey(instance, session);
  const queue = [...scope, "orchestration", "team-queue", "team-1"];
  const projects = [...scope, "projects"];
  const otherQueue = [
    ...companyKey(instance, { ...session, memberId: "mem_other" }),
    "orchestration",
    "team-queue",
    "team-1",
  ];
  for (const queryKey of [key, queue, projects, otherQueue]) {
    options.queryClient.setQueryData(queryKey, []);
  }
  const open: EventSourceFactory = async (_request, { onEvent }) => {
    for (const entity_type of ["run", "wait", "hold"]) {
      options.queryClient.setQueryData(queue, []);
      await onEvent({
        type: "change",
        data: JSON.stringify({
          topic: "org",
          entity_type,
          entity_id: "entity-1",
          operation: "updated",
        }),
      });
      await vi.waitFor(() => {
        expect(options.queryClient.getQueryState(queue)?.isInvalidated).toBe(true);
      });
    }
    return "stopped";
  };
  await runIssueStream({ ...options, open });
  for (const queryKey of [key, projects, otherQueue]) {
    expect(options.queryClient.getQueryState(queryKey)?.isInvalidated).toBe(false);
  }
});

test("comments and the caller's read state invalidate filtered issue views", async () => {
  const options = setup();
  const scoped = [
    [...key, { unread: true }],
    [...key, "detail", "OPS-1"],
  ];
  const other = [
    ...issueListKey(instance, { ...session, memberId: "mem_other" }),
    { unread: true },
  ];
  for (const queryKey of [...scoped, other]) options.queryClient.setQueryData(queryKey, []);
  const changed = (entity_type: string, data: unknown) => ({
    type: "change",
    data: JSON.stringify({
      topic: "org",
      entity_type,
      entity_id: "entity-1",
      operation: "updated",
      data,
    }),
  });
  const open: EventSourceFactory = async (_request, { onEvent }) => {
    await onEvent(changed("issue_read_state", { member_id: "mem_other" }));
    for (const queryKey of scoped) {
      expect(options.queryClient.getQueryState(queryKey)?.isInvalidated).toBe(false);
    }
    for (const event of [
      changed("comment", {}),
      changed("issue_read_state", { member_id: session.memberId }),
    ]) {
      for (const queryKey of scoped) options.queryClient.setQueryData(queryKey, []);
      await onEvent(event);
      await vi.waitFor(() => {
        for (const queryKey of scoped) {
          expect(options.queryClient.getQueryState(queryKey)?.isInvalidated).toBe(true);
        }
      });
    }
    return "stopped";
  };
  await runIssueStream({ ...options, open });
  expect(options.queryClient.getQueryState(other)?.isInvalidated).toBe(false);
});

test("the feed writes the member's counts in, patches a changed card in every list, and refreshes on a new card", async () => {
  const options = setup();
  const scope = companyKey(instance, session);
  const count = [...scope, "notifications", "count"];
  const needs = [...scope, "notifications", "list", "action_required"];
  const all = [...scope, "notifications", "list", "all"];
  const card = {
    id: "ntf_00000000000000000000000000000001",
    kind: "ask",
    title: "Answer: which cache?",
    action_required: true,
    created_at: "2026-12-01T10:00:00Z",
    url: "/issues?issue=SHOP-1",
    read_at: null,
    resolved_at: null,
  };
  const other = { ...card, id: "ntf_00000000000000000000000000000002" };
  const page = (items: unknown[]) => ({
    pages: [{ items, next_cursor: null }],
    pageParams: [null],
  });
  options.queryClient.setQueryData(count, { unread: 1, action_required: 1 });
  options.queryClient.setQueryData(needs, page([card, other]));
  options.queryClient.setQueryData(all, page([other, card]));
  options.queryClient.setQueryData(key, []);
  const change = (entity_type: string, operation: string, data: unknown, entity_id = card.id) => ({
    type: "change",
    data: JSON.stringify({ topic: "org", entity_type, entity_id, operation, data }),
  });
  const settled = { ...card, resolved_at: "2026-12-01T10:05:00Z", read_at: "2026-12-01T10:05:00Z" };
  const open: EventSourceFactory = async (_request, { onEvent }) => {
    await onEvent(
      change("notification_count", "updated", { unread: 0, action_required: 3 }, "mem"),
    );
    expect(options.queryClient.getQueryData(count)).toEqual({ unread: 0, action_required: 3 });
    expect(options.queryClient.getQueryState(count)?.isInvalidated).toBe(false);

    await onEvent(change("notification_count", "updated", { unread: "x" }, "mem"));
    expect(options.queryClient.getQueryData(count)).toEqual({ unread: 0, action_required: 3 });

    await onEvent(change("notification", "updated", settled));
    for (const list of [needs, all]) {
      const items = (
        options.queryClient.getQueryData(list) as { pages: { items: { id: string }[] }[] }
      ).pages[0]?.items;
      expect(items?.find((item) => item.id === card.id)).toEqual(settled);
      expect(items?.find((item) => item.id === other.id)).toEqual(other);
      expect(options.queryClient.getQueryState(list)?.isInvalidated).toBe(false);
    }
    await vi.waitFor(() =>
      expect(options.queryClient.getQueryState(count)?.isInvalidated).toBe(true),
    );

    options.queryClient.setQueryData(count, { unread: 0, action_required: 3 });
    await onEvent(change("notification", "created", { ...card, id: "ntf_new" }, "ntf_new"));
    await vi.waitFor(() => {
      for (const list of [needs, all, count]) {
        expect(options.queryClient.getQueryState(list)?.isInvalidated).toBe(true);
      }
    });
    return "stopped";
  };
  await runIssueStream({ ...options, open });
  expect(options.queryClient.getQueryState(key)?.isInvalidated).toBe(false);
});

test("a project or team change, which carries the team's grants, refetches every notification query; rules and devices follow their own changes", async () => {
  const options = setup();
  const scope = companyKey(instance, session);
  const keys = {
    count: [...scope, "notifications", "count"],
    list: [...scope, "notifications", "list", "all"],
    rules: [...scope, "notification-rules"],
    devices: [...scope, "push-subscriptions"],
  };
  const reset = () => {
    for (const queryKey of Object.values(keys)) options.queryClient.setQueryData(queryKey, {});
  };
  const state = (queryKey: unknown[]) => options.queryClient.getQueryState(queryKey)?.isInvalidated;
  const change = (entity_type: string) => ({
    type: "change",
    data: JSON.stringify({
      topic: "org",
      entity_type,
      entity_id: "entity-1",
      operation: "updated",
    }),
  });
  const open: EventSourceFactory = async (_request, { onEvent }) => {
    for (const entity_type of ["project", "team"]) {
      reset();
      await onEvent(change(entity_type));
      await vi.waitFor(() => {
        expect(state(keys.list)).toBe(true);
        expect(state(keys.count)).toBe(true);
      });
    }
    reset();
    await onEvent(change("notification_rules"));
    await vi.waitFor(() => expect(state(keys.rules)).toBe(true));
    expect(state(keys.list)).toBe(false);
    reset();
    await onEvent(change("push_subscription"));
    await vi.waitFor(() => expect(state(keys.devices)).toBe(true));
    expect(state(keys.rules)).toBe(false);
    return "stopped";
  };
  await runIssueStream({ ...options, open });
});

test("repeated failures back off to a bounded interval and cancellation stops retrying", async () => {
  vi.useFakeTimers();
  const options = setup();
  options.cursors.read.mockRejectedValue(new Error("Storage is unavailable."));
  const open = vi.fn<EventSourceFactory>().mockRejectedValue(new Error("Offline."));
  const running = runIssueStream({ ...options, open });

  await vi.advanceTimersByTimeAsync(0);
  for (const [index, delay] of [
    500, 1_000, 2_000, 4_000, 8_000, 16_000, 30_000, 30_000,
  ].entries()) {
    await vi.advanceTimersByTimeAsync(delay - 1);
    expect(open).toHaveBeenCalledTimes(index + 1);
    await vi.advanceTimersByTimeAsync(1);
    expect(open).toHaveBeenCalledTimes(index + 2);
  }
  options.controller.abort();
  await running;
  expect(vi.getTimerCount()).toBe(0);
  expect(options.onUnauthorized).not.toHaveBeenCalled();
});

test("a bearer 401 notifies once and stops", async () => {
  const options = setup();
  const nativeSession: ApiSession = {
    ...session,
    credential: { kind: "bearer", getToken: async () => "fixture" },
  };
  const open = vi
    .fn<EventSourceFactory>()
    .mockRejectedValue(new EventSourceResponseError(401, "Unauthenticated."));
  await runIssueStream({ ...options, session: nativeSession, open });
  expect(open).toHaveBeenCalledOnce();
  expect(open.mock.calls[0]?.[0].init).toMatchObject({
    credentials: "omit",
    headers: { Authorization: "Bearer fixture", "Gremlet-Organization": session.organizationId },
  });
  expect(options.onUnauthorized).toHaveBeenCalledOnce();
});

test("aborting the connection ignores late events and auth failures", async () => {
  const options = setup();
  const invalidate = vi.spyOn(options.queryClient, "invalidateQueries");
  const open = vi.fn<EventSourceFactory>().mockImplementation(async (request, handlers) => {
    expect(request.signal).toBe(options.signal);
    options.controller.abort();
    await handlers.onEvent(ready);
    handlers.onCursor?.("org:10");
    throw new EventSourceResponseError(401, "Unauthenticated.");
  });
  await runIssueStream({ ...options, open });
  expect(open).toHaveBeenCalledOnce();
  expect(invalidate).not.toHaveBeenCalled();
  expect(options.cursors.write).not.toHaveBeenCalled();
  expect(options.onUnauthorized).not.toHaveBeenCalled();
});

test("a removed project leaves the caches with its teams, issues, and their views, and nothing else", async () => {
  const options = setup();
  const scope = companyKey(instance, session);
  const project = "prj_00000000000000000000000000000009";
  const team = { id: "team-1", project_id: project, name: "Quiet" };
  const hidden = { id: "iss-1", key: "SHUT-1", project_id: project, assignee_team_id: null };
  const assigned = {
    id: "iss-2",
    key: "OPEN-1",
    project_id: "prj-open",
    assignee_team_id: "team-1",
  };
  const open = { id: "iss-3", key: "OPEN-2", project_id: "prj-open", assignee_team_id: null };
  const projects = [...scope, "projects"];
  const teams = [...scope, "teams"];
  const view = [...scope, "orchestration", "issue-view", "SHUT-1", "comments"];
  const roster = [...scope, "roster", "team-1"];
  const otherView = [...scope, "orchestration", "issue-view", "OPEN-2", "comments"];
  const elsewhere = [...companyKey(instance, { ...session, memberId: "mem_other" }), "projects"];
  options.queryClient.setQueryData(key, {
    pages: [{ items: [hidden, assigned, open] }],
    pageParams: [null],
  });
  options.queryClient.setQueryData(projects, [{ id: project }, { id: "prj-open" }]);
  options.queryClient.setQueryData(teams, [team]);
  options.queryClient.setQueryData(view, [{ id: "cmt-1", issue_id: "iss-1" }]);
  options.queryClient.setQueryData(roster, [{ id: "agent-1", team_id: "team-1" }]);
  options.queryClient.setQueryData(otherView, [{ id: "cmt-2", issue_id: "iss-3" }]);
  options.queryClient.setQueryData(elsewhere, [{ id: project }]);
  const opened: EventSourceFactory = async (_request, { onEvent }) => {
    await onEvent({
      type: "change",
      data: JSON.stringify({
        topic: "org",
        entity_type: "project",
        entity_id: project,
        operation: "removed",
        occurred_at: "2026-12-01T23:00:00Z",
        data: { id: project },
      }),
    });
    await vi.waitFor(() =>
      expect(options.queryClient.getQueryState(key)?.isInvalidated).toBe(true),
    );
    return "stopped";
  };
  await runIssueStream({ ...options, open: opened });
  expect(options.queryClient.getQueryData(key)).toEqual({
    pages: [{ items: [open] }],
    pageParams: [null],
  });
  expect(options.queryClient.getQueryData(projects)).toEqual([{ id: "prj-open" }]);
  expect(options.queryClient.getQueryData(teams)).toEqual([]);
  expect(options.queryClient.getQueryData(view)).toBeUndefined();
  expect(options.queryClient.getQueryData(roster)).toBeUndefined();
  expect(options.queryClient.getQueryData(otherView)).toEqual([{ id: "cmt-2", issue_id: "iss-3" }]);
  expect(options.queryClient.getQueryData(elsewhere)).toEqual([{ id: project }]);
});
