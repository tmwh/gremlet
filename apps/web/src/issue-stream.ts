import { type components, resolveApiCredentials } from "@gremlet/api-client";
import {
  createFetchEventSource,
  type EventSourceFactory,
  EventSourceResponseError,
} from "@gremlet/sync";
import { type InfiniteData, type QueryClient, useQueryClient } from "@tanstack/react-query";
import { useEffect, useEffectEvent } from "react";
import type { ApiSession } from "./api-session";
import { companyKey } from "./company/scope";
import { issueListKey } from "./use-issue-list";

type CursorStore = {
  read: (key: string) => Promise<string | undefined>;
  write: (key: string, cursor: string | undefined) => Promise<void>;
};

let database: Promise<IDBDatabase | undefined> | undefined;

function openCursorDatabase() {
  database ??= new Promise<IDBDatabase | undefined>((resolve) => {
    if (!globalThis.indexedDB) {
      resolve(undefined);
      return;
    }
    const request = indexedDB.open("gremlet-sync", 1);
    request.onupgradeneeded = () => request.result.createObjectStore("cursors");
    let blocked = false;
    request.onerror = () => resolve(undefined);
    request.onblocked = () => {
      blocked = true;
      resolve(undefined);
    };
    request.onsuccess = () => {
      const db = request.result;
      if (blocked) {
        db.close();
        database = undefined;
        return;
      }
      db.onversionchange = () => {
        db.close();
        database = undefined;
      };
      resolve(db);
    };
  });
  return database;
}

const browserCursors: CursorStore = {
  async read(key) {
    const db = await openCursorDatabase();
    if (!db) return;
    return new Promise((resolve, reject) => {
      const request = db.transaction("cursors").objectStore("cursors").get(key);
      request.onsuccess = () => resolve(isOrgCursor(request.result) ? request.result : undefined);
      request.onerror = () => reject(request.error);
    });
  },
  async write(key, cursor) {
    const db = await openCursorDatabase();
    if (!db) return;
    const transaction = db.transaction("cursors", "readwrite");
    const store = transaction.objectStore("cursors");
    if (cursor === undefined) store.delete(key);
    else store.put(cursor, key);
    return new Promise((resolve, reject) => {
      transaction.oncomplete = () => resolve();
      transaction.onabort = () => reject(transaction.error);
    });
  },
};

function isCount(value: unknown): value is Schemas["NotificationCount"] {
  return (
    typeof value === "object" &&
    value !== null &&
    typeof (value as Record<string, unknown>).unread === "number" &&
    typeof (value as Record<string, unknown>).action_required === "number"
  );
}

function isOrgCursor(cursor: unknown): cursor is string {
  return typeof cursor === "string" && cursor.startsWith("org:") && cursor.length > 4;
}

function waitToReconnect(ms: number, signal: AbortSignal) {
  return new Promise<void>((resolve) => {
    if (signal.aborted) {
      resolve();
      return;
    }
    const timer = setTimeout(finish, ms);
    signal.addEventListener("abort", finish, { once: true });
    function finish() {
      clearTimeout(timer);
      signal.removeEventListener("abort", finish);
      resolve();
    }
  });
}

type Schemas = components["schemas"];

export async function runIssueStream({
  instance,
  session,
  queryClient,
  signal,
  onUnauthorized,
  open = createFetchEventSource(),
  cursors = browserCursors,
}: {
  instance: URL;
  session: ApiSession;
  queryClient: QueryClient;
  signal: AbortSignal;
  onUnauthorized: () => void;
  open?: EventSourceFactory;
  cursors?: CursorStore;
}): Promise<void> {
  const invalidateIssues = refresh({ queryKey: issueListKey(instance, session) });
  const invalidateCompany = refresh({ queryKey: companyKey(instance, session) });
  const invalidateOrchestration = refresh({
    queryKey: [...companyKey(instance, session), "orchestration"],
  });
  const notifications = [...companyKey(instance, session), "notifications"];
  const countKey = [...notifications, "count"];
  const invalidateNotifications = refresh({ queryKey: notifications });
  const invalidateCount = refresh({ queryKey: countKey });
  const invalidateRules = refresh({
    queryKey: [...companyKey(instance, session), "notification-rules"],
  });
  const invalidateSubscriptions = refresh({
    queryKey: [...companyKey(instance, session), "push-subscriptions"],
  });
  const storageKey = JSON.stringify([instance.origin, session.organizationId, session.memberId]);
  const url = new URL("/v1/stream?topics=org", instance.origin);
  let cursor = await cursors.read(storageKey).catch(() => undefined);
  let backoff = 500;
  let stopped = false;

  function saveCursor(next: string | undefined) {
    if (next === cursor) return;
    cursor = next;
    void cursors.write(storageKey, next).catch(() => {});
  }

  function refresh(filter: Parameters<QueryClient["invalidateQueries"]>[0]) {
    let refreshing = false;
    let pending = false;
    return async () => {
      pending = true;
      if (refreshing || signal.aborted || stopped) return;
      refreshing = true;
      try {
        while (pending && !signal.aborted && !stopped) {
          await queryClient.cancelQueries({ ...filter, type: "active" });
          if (signal.aborted || stopped) return;
          pending = false;
          await queryClient.invalidateQueries(filter);
        }
      } finally {
        refreshing = false;
      }
    };
  }

  while (!signal.aborted) {
    try {
      const auth = await resolveApiCredentials(session.credential);
      if (signal.aborted) return;
      const result = await open(
        {
          url,
          init: {
            credentials: auth.credentials,
            headers: { ...auth.headers, "Gremlet-Organization": session.organizationId },
            redirect: "error",
          },
          lastEventId: cursor,
          signal,
        },
        {
          onEvent: ({ type, data }) => {
            if (signal.aborted) return;
            if (type === "heartbeat") {
              backoff = 500;
            } else if (type === "ready") {
              void invalidateIssues();
              void invalidateCompany();
            } else if (type === "reset" || type === "change") {
              let payload: Schemas["StreamReset"] | Schemas["StreamChange"] | null;
              try {
                payload = JSON.parse(data);
              } catch {
                return;
              }
              if (payload?.topic !== "org") return;
              if (type === "reset") {
                saveCursor(undefined);
                void invalidateIssues();
                void invalidateCompany();
              } else if (
                "entity_type" in payload &&
                typeof payload.entity_id === "string" &&
                ["created", "updated", "deleted"].includes(payload.operation)
              ) {
                if (
                  payload.entity_type === "issue" ||
                  payload.entity_type === "comment" ||
                  (payload.entity_type === "issue_read_state" &&
                    payload.data &&
                    typeof payload.data === "object" &&
                    "member_id" in payload.data &&
                    payload.data.member_id === session.memberId)
                ) {
                  void invalidateIssues();
                } else if (
                  [
                    "project",
                    "project_repository",
                    "team",
                    "agent",
                    "workspace_policy",
                    "organization",
                    "worker",
                    "harness_account",
                    "organization_key",
                  ].includes(payload.entity_type)
                ) {
                  void invalidateCompany();
                }
                if (payload.entity_type === "notification_rules") {
                  void invalidateRules();
                } else if (payload.entity_type === "push_subscription") {
                  void invalidateSubscriptions();
                } else if (payload.entity_type === "notification_count") {
                  if (isCount(payload.data)) queryClient.setQueryData(countKey, payload.data);
                } else if (payload.entity_type === "notification") {
                  const changed = payload.data as Schemas["Notification"] | null;
                  if (payload.operation !== "updated" || changed?.id !== payload.entity_id) {
                    void invalidateNotifications();
                  } else {
                    queryClient.setQueriesData<InfiniteData<Schemas["NotificationPage"]>>(
                      { queryKey: [...notifications, "list"] },
                      (data) =>
                        data && {
                          ...data,
                          pages: data.pages.map((page) => ({
                            ...page,
                            items: page.items.map((item) =>
                              item.id === changed.id ? changed : item,
                            ),
                          })),
                        },
                    );
                    void invalidateCount();
                  }
                }
                if (
                  [
                    "issue",
                    "comment",
                    "run",
                    "session_run",
                    "wait",
                    "hold",
                    "ask",
                    "approval",
                  ].includes(payload.entity_type)
                ) {
                  void invalidateOrchestration();
                }
              }
            }
          },
          onCursor: (id) => {
            if (signal.aborted) return;
            if (id === "") saveCursor(undefined);
            else if (isOrgCursor(id)) saveCursor(id);
          },
        },
      );
      if (result !== "eof") {
        stopped = true;
        return;
      }
    } catch (error) {
      if (signal.aborted) return;
      if (error instanceof EventSourceResponseError && error.status === 401) {
        stopped = true;
        onUnauthorized();
        return;
      }
    }
    await waitToReconnect(backoff, signal);
    backoff = Math.min(backoff * 2, 30_000);
  }
}

export function useIssueStream(
  instance: URL,
  session: ApiSession | null,
  onUnauthorized: () => void,
) {
  const queryClient = useQueryClient();
  const origin = instance.origin;
  const handleUnauthorized = useEffectEvent(onUnauthorized);
  useEffect(() => {
    if (!session) return;
    const controller = new AbortController();
    void runIssueStream({
      instance: new URL(origin),
      session,
      queryClient,
      signal: controller.signal,
      onUnauthorized: handleUnauthorized,
    });
    return () => controller.abort();
  }, [origin, session, queryClient]);
}
