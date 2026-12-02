import { type components, resolveApiCredentials } from "@gremlet/api-client";
import { createFetchEventSource } from "@gremlet/sync";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useContext, useEffect, useEffectEvent, useState, useSyncExternalStore } from "react";
import { ApiSessionContext } from "../api-session";
import { allPages, result, useCompany } from "../company/queries";
import { blobType } from "./attachment-type";
import { type FeedSnapshot, type TranscriptEvent, TranscriptFeed } from "./transcript-feed";

type Schemas = components["schemas"];
export type Attachment = Schemas["Attachment"];

export const viewKey = (
  company: ReturnType<typeof useCompany>,
  issueId: string,
  ...parts: unknown[]
) => company.key("orchestration", "issue-view", issueId, ...parts);

export const refreshingKinds = new Set([
  "run.started",
  "run.ended",
  "steer.accepted",
  "input",
  "notice",
]);

/** The issue as the platform sees it now, with the reason its team cannot start it, if it cannot. */
export function useIssueCause(issueId: string, enabled: boolean) {
  const company = useCompany();
  return useQuery({
    queryKey: viewKey(company, issueId, "cause"),
    enabled: Boolean(company.scope) && enabled,
    retry: false,
    refetchInterval: 15_000,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return result(
        await client.GET("/v1/issues/{issue}", {
          params: { header, path: { issue: issueId }, cache: "no-store" },
          signal,
        }),
      );
    },
  });
}

export function useIssueComments(issueId: string) {
  const company = useCompany();
  return useQuery({
    queryKey: viewKey(company, issueId, "comments"),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: ({ signal }) => {
      const { client, header } = company.request();
      return allPages(async (cursor) =>
        result(
          await client.GET("/v1/issues/{issue}/comments", {
            params: { header, path: { issue: issueId }, query: { cursor, limit: 200 } },
            signal,
          }),
        ),
      );
    },
  });
}

export function useIssueAttachments(issueId: string) {
  const company = useCompany();
  return useQuery({
    queryKey: viewKey(company, issueId, "attachments"),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: ({ signal }) => {
      const { client, header } = company.request();
      return allPages(async (cursor) =>
        result(
          await client.GET("/v1/issues/{issue}/attachments", {
            params: { header, path: { issue: issueId }, query: { cursor, limit: 100 } },
            signal,
          }),
        ),
      );
    },
  });
}

export function useAttachmentContent(attachment: Attachment, enabled: boolean) {
  const company = useCompany();
  const query = useQuery({
    queryKey: company.key("attachment", attachment.id),
    enabled: Boolean(company.scope && enabled),
    retry: false,
    staleTime: Number.POSITIVE_INFINITY,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { content_base64 } = result(
        await client.GET("/v1/attachments/{attachment_id}", {
          params: { header, path: { attachment_id: attachment.id } },
          signal,
        }),
      );
      const bytes = Uint8Array.from(atob(content_base64), (char) => char.charCodeAt(0));
      return new Blob([bytes], { type: blobType(attachment.media_type) });
    },
  });
  const [url, setUrl] = useState<string>();
  useEffect(() => {
    if (!query.data) return;
    const next = URL.createObjectURL(query.data);
    setUrl(next);
    return () => URL.revokeObjectURL(next);
  }, [query.data]);
  return { ...query, url };
}

export function useLatestRun(issueId: string) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("orchestration", "run", issueId),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { items } = result(
        await client.GET("/v1/runs", {
          params: { header, query: { issue: issueId, limit: 1 } },
          signal,
        }),
      );
      return items[0] ?? null;
    },
  });
}

export function useIssueSession(issueId: string) {
  const company = useCompany();
  return useQuery({
    queryKey: viewKey(company, issueId, "session"),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return result(
        await client.GET("/v1/issues/{issue}/session", {
          params: { header, path: { issue: issueId } },
          signal,
        }),
      );
    },
  });
}

export function useIssueWaits(issueId: string) {
  const company = useCompany();
  return useQuery({
    queryKey: viewKey(company, issueId, "waits"),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { items } = result(
        await client.GET("/v1/issues/{issue}/waits", {
          params: { header, path: { issue: issueId } },
          signal,
        }),
      );
      return items.filter((wait) => !wait.resolved_at);
    },
  });
}

export function useMembers() {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("members"),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return result(await client.GET("/v1/members", { params: { header }, signal })).items;
    },
  });
}

export function useActiveHolds() {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("orchestration", "holds", "active"),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { items } = result(
        await client.GET("/v1/holds", { params: { header, query: { limit: 100 } }, signal }),
      );
      return items.filter((hold) => !hold.released_at);
    },
  });
}

export function useWorkers() {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("issue-view", "workers"),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return result(await client.GET("/v1/workers", { params: { header }, signal })).items;
    },
  });
}

export function useIssueChanges(issueId: string, runId?: string) {
  const company = useCompany();
  return useQuery({
    queryKey: viewKey(company, issueId, "changes", runId ?? "latest"),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return result(
        await client.GET("/v1/issues/{issue}/changes", {
          params: { header, path: { issue: issueId }, query: { run_id: runId } },
          signal,
        }),
      );
    },
  });
}

export type Deliverable = Schemas["Deliverable"];

export function useDeliverables(issueId: string) {
  const company = useCompany();
  return useQuery({
    queryKey: viewKey(company, issueId, "deliverables"),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { items } = result(
        await client.GET("/v1/issues/{issue}/deliverables", {
          params: { header, path: { issue: issueId } },
          signal,
        }),
      );
      return items;
    },
  });
}

export type DeliverableDetail = Schemas["DeliverableDetail"];

export function useDeliverable(issueId: string, id: string | undefined) {
  const company = useCompany();
  return useQuery({
    queryKey: viewKey(company, issueId, "deliverable", id),
    enabled: Boolean(company.scope) && Boolean(id),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return result(
        await client.GET("/v1/deliverables/{id}", {
          params: { header, path: { id: id as string } },
          signal,
        }),
      );
    },
  });
}

/** Approves a deliverable or asks for changes; returns the platform's reason when it refuses. */
export function useReviewDeliverable(issueId: string) {
  const company = useCompany();
  const cache = useQueryClient();
  return async (
    id: string,
    decision: "approve" | "request_changes",
    body: string,
  ): Promise<string | undefined> => {
    try {
      const { client, header } = company.request();
      const { response, error } = await client.POST("/v1/deliverables/{id}/reviews", {
        params: { header, path: { id } },
        body: { decision, body: body.trim() || null },
      });
      if (response.ok) return undefined;
      return (error as Schemas["Problem"] | undefined)?.detail || "";
    } catch {
      return "";
    } finally {
      void cache.invalidateQueries({ queryKey: viewKey(company, issueId) });
    }
  };
}

/** Takes back a deliverable that waits for review; returns the platform's reason when it refuses. */
export function useWithdrawDeliverable(issueId: string) {
  const company = useCompany();
  const cache = useQueryClient();
  return async (id: string): Promise<string | undefined> => {
    try {
      const { client, header } = company.request();
      const { response, error } = await client.POST("/v1/deliverables/{id}/withdraw", {
        params: { header, path: { id } },
        body: {},
      });
      if (response.ok) return undefined;
      return (error as Schemas["Problem"] | undefined)?.detail || "";
    } catch {
      return "";
    } finally {
      void cache.invalidateQueries({ queryKey: viewKey(company, issueId) });
    }
  };
}

export function useDecideLeftover(issueId: string) {
  const company = useCompany();
  const cache = useQueryClient();
  return async (checkpoint: string, take: boolean): Promise<string | undefined> => {
    try {
      const { client, header } = company.request();
      const params = { header, path: { issue: issueId, checkpoint } };
      const { response, error } = take
        ? await client.POST("/v1/issues/{issue}/leftovers/{checkpoint}/take", { params, body: {} })
        : await client.POST("/v1/issues/{issue}/leftovers/{checkpoint}/discard", {
            params,
            body: {},
          });
      if (response.ok) return undefined;
      return (error as Schemas["Problem"] | undefined)?.detail || "";
    } catch {
      return "";
    } finally {
      void cache.invalidateQueries({ queryKey: viewKey(company, issueId) });
    }
  };
}

export function useChangeDiff(issueId: string) {
  const company = useCompany();
  return async ({
    repositoryId,
    scope,
    path,
    runId,
  }: {
    repositoryId: string | null;
    scope: "committed" | "uncommitted";
    path: string;
    runId: string | null;
  }) => {
    const { client, header } = company.request();
    return result(
      await client.GET("/v1/issues/{issue}/changes/diff", {
        params: {
          header,
          path: { issue: issueId },
          query: { repository_id: repositoryId, scope, path, run_id: runId },
        },
      }),
    );
  };
}

export function useChangeDocument(issueId: string) {
  const company = useCompany();
  return async ({
    repositoryId,
    scope,
    path,
    runId,
  }: {
    repositoryId: string | null;
    scope: "committed" | "uncommitted";
    path: string;
    runId: string | null;
  }) => {
    const { client, header } = company.request();
    return result(
      await client.GET("/v1/issues/{issue}/changes/document", {
        params: {
          header,
          path: { issue: issueId },
          query: { repository_id: repositoryId, scope, path, run_id: runId },
        },
      }),
    );
  };
}

const emptyFeed: FeedSnapshot = { events: [], live: [], status: "loading" };

export function useTranscript(issueId: string) {
  const company = useCompany();
  const session = useContext(ApiSessionContext);
  const cache = useQueryClient();
  const [feed, setFeed] = useState<TranscriptFeed>();
  const active = Boolean(company.scope);
  const request = useEffectEvent(() => company.request());
  const invalidate = useEffectEvent(() => {
    void cache.invalidateQueries({ queryKey: viewKey(company, issueId) });
    void cache.invalidateQueries({ queryKey: company.key("orchestration", "run", issueId) });
  });

  useEffect(() => {
    if (!session || !active) return;
    const controller = new AbortController();
    let refreshTimer: ReturnType<typeof setTimeout> | undefined;
    const next = new TranscriptFeed({
      issueId,
      load: async (after, signal) => {
        const { client, header } = request();
        return result(
          await client.GET("/v1/issues/{issue}/transcript", {
            params: { header, path: { issue: issueId }, query: { after, limit: 1000 } },
            signal,
          }),
        );
      },
      connect: async () => {
        const auth = await resolveApiCredentials(session.credential);
        return {
          url: new URL("/v1/stream", session.origin),
          init: {
            credentials: auth.credentials,
            headers: { ...auth.headers, "Gremlet-Organization": session.organizationId },
            redirect: "error",
          },
        };
      },
      open: createFetchEventSource(),
      onDurable: (event: TranscriptEvent) => {
        if (!refreshingKinds.has(event.kind)) return;
        clearTimeout(refreshTimer);
        refreshTimer = setTimeout(invalidate, 100);
      },
    });
    setFeed(next);
    void next.run(controller.signal);
    return () => {
      clearTimeout(refreshTimer);
      controller.abort();
    };
  }, [issueId, session, active]);

  return useSyncExternalStore(
    feed?.subscribe ?? noopSubscribe,
    feed?.getSnapshot ?? emptySnapshot,
    emptySnapshot,
  );
}

const emptySnapshot = () => emptyFeed;
const noopSubscribe = () => () => {};
