import type { components } from "@gremlet/api-client";
import { msg } from "@lingui/core/macro";
import { useInfiniteQuery, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useCompany } from "../company/queries";

type S = components["schemas"];
export type Notification = S["Notification"];
export type NotificationKind = S["NotificationKind"];
export type NotificationFilter = S["NotificationListFilter"];
export type NotificationCount = S["NotificationCount"];
export type NotificationPage = S["NotificationPage"];
export type PushSubscription = S["PushSubscription"];

type Label = ReturnType<typeof msg>;

// The word a row shows for its kind.
export const kindLabels = {
  ask: msg`Question`,
  approval: msg`Approval`,
  review_requested: msg`Review`,
  run_failed: msg`Run failed`,
  run_needs_you: msg`Needs you`,
  assignment_refused: msg`Could not start`,
  budget_exhausted: msg`Budget used up`,
  hold: msg`Held`,
  stuck: msg`Stuck`,
  review_decided: msg`Reviewed`,
  mention: msg`Mention`,
  budget_threshold: msg`Budget`,
} satisfies Record<NotificationKind, Label>;

// The rows of "What is pushed", in two groups: what asks to act, and what tells.
export const pushRules: { label: Label; kinds: [NotificationKind, Label][] }[] = [
  {
    label: msg`Asks you to act`,
    kinds: [
      ["ask", msg`A question, a secret or a step by hand`],
      ["approval", msg`An approval`],
      ["review_requested", msg`A deliverable to review`],
      ["run_failed", msg`A run failed`],
      ["run_needs_you", msg`A run ended needing you`],
      ["assignment_refused", msg`A worker refused to start a run`],
      ["budget_exhausted", msg`A budget is used up`],
      ["hold", msg`An issue is held`],
      ["stuck", msg`An issue yours waits on cannot run`],
    ],
  },
  {
    label: msg`Tells you something`,
    kinds: [
      ["mention", msg`Someone mentioned you`],
      ["review_decided", msg`Someone reviewed a deliverable on your issue`],
      ["budget_threshold", msg`A budget reached a threshold`],
    ],
  },
];

export const notificationKinds = pushRules.flatMap((group) => group.kinds.map(([kind]) => kind));

// A card in Needs you: it asks to act and is not settled, read or not.
export const needsYou = (notification: Notification) =>
  notification.action_required && !notification.resolved_at;

function fail(error?: { detail?: string | null }): never {
  throw new Error(error?.detail ?? "");
}

export const notificationsKey = (company: ReturnType<typeof useCompany>) =>
  company.key("notifications");
export const countKey = (company: ReturnType<typeof useCompany>) =>
  company.key("notifications", "count");

export function useNotifications(filter: NotificationFilter) {
  const company = useCompany();
  return useInfiniteQuery({
    queryKey: company.key("notifications", "list", filter),
    enabled: Boolean(company.scope),
    retry: false,
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (page: NotificationPage) => page.next_cursor ?? undefined,
    queryFn: async ({ signal, pageParam }) => {
      const { client, header } = company.request();
      const { data, error } = await client.GET("/v1/notifications", {
        params: { header, query: { filter, limit: 50, cursor: pageParam } },
        signal,
      });
      return data ?? fail(error);
    },
  });
}

// The counts behind the badge. The shell shows action_required, what needs the person; the
// change feed writes both in as read state changes.
export function useNotificationCount() {
  const company = useCompany();
  return useQuery({
    queryKey: countKey(company),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { data, error } = await client.GET("/v1/notifications/count", {
        params: { header },
        signal,
      });
      return data ?? fail(error);
    },
  });
}

function useChanged() {
  const company = useCompany();
  const cache = useQueryClient();
  return () => cache.invalidateQueries({ queryKey: notificationsKey(company) });
}

export function useMarkRead() {
  const company = useCompany();
  const changed = useChanged();
  return useMutation({
    mutationFn: async ({ ids, read = true }: { ids: string[]; read?: boolean }) => {
      const { client, header } = company.request();
      const { data, error } = await client.POST("/v1/notifications/read", {
        params: { header },
        body: { ids, read },
      });
      return data ?? fail(error);
    },
    onSuccess: changed,
  });
}

// Marks read what was listed when the list was drawn, never a card that arrived after it.
export function useMarkAllRead() {
  const company = useCompany();
  const changed = useChanged();
  return useMutation({
    mutationFn: async (before: string) => {
      const { client, header } = company.request();
      const { data, error } = await client.POST("/v1/notifications/read-all", {
        params: { header },
        body: { before },
      });
      return data ?? fail(error);
    },
    onSuccess: changed,
  });
}

export function useNotificationRules() {
  const company = useCompany();
  const cache = useQueryClient();
  const key = company.key("notification-rules");
  const query = useQuery({
    queryKey: key,
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { data, error } = await client.GET("/v1/notification-rules", {
        params: { header },
        signal,
      });
      return data ?? fail(error);
    },
  });
  const update = useMutation({
    mutationFn: async (pushKinds: NotificationKind[] | null) => {
      const { client, header } = company.request();
      const { data, error } = await client.POST("/v1/notification-rules", {
        params: { header },
        body: { push_kinds: pushKinds },
      });
      return data ?? fail(error);
    },
    onSuccess: (rules) => cache.setQueryData(key, rules),
  });
  return { query, update };
}

export function usePushSubscriptions() {
  const company = useCompany();
  const cache = useQueryClient();
  const key = company.key("push-subscriptions");
  const query = useQuery({
    queryKey: key,
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { data, error } = await client.GET("/v1/push-subscriptions", {
        params: { header },
        signal,
      });
      return data ? data.items : fail(error);
    },
  });
  const changed = () => cache.invalidateQueries({ queryKey: key });
  return {
    query,
    async publicKey() {
      const { client, header } = company.request();
      const { data, error } = await client.GET("/v1/push/public-key", { params: { header } });
      return data ? data.public_key : fail(error);
    },
    async register(
      subscription: { endpoint: string; keys: { p256dh: string; auth: string } },
      device: string,
    ) {
      const { client, header } = company.request();
      const { data, error } = await client.POST("/v1/push-subscriptions", {
        params: { header },
        body: { ...subscription, device: device || null },
      });
      void changed();
      return data ?? fail(error);
    },
    async remove(id: string) {
      const { client, header } = company.request();
      const { data, error } = await client.POST("/v1/push-subscriptions/delete", {
        params: { header },
        body: { id },
      });
      void changed();
      return data ?? fail(error);
    },
  };
}
