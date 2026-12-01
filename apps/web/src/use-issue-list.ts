import { type components, createApiClient, type operations } from "@gremlet/api-client";
import { useInfiniteQuery, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useContext } from "react";
import { type ApiSession, ApiSessionContext } from "./api-session";
import { getInstanceUrl } from "./instance-config";

type Schemas = components["schemas"];
export type Issue = Schemas["Issue"];
export type IssueCreateInput = Schemas["IssueCreateInput"];
export type IssueFilters = Omit<
  NonNullable<operations["issue_list"]["parameters"]["query"]>,
  "cursor" | "limit"
>;

export const issueListKey = (instance: URL, session: ApiSession) =>
  ["issues", instance.origin, session.organizationId, session.memberId] as const;

function useIssueScope() {
  const candidate = useContext(ApiSessionContext);
  const instance = getInstanceUrl();
  const session = candidate?.origin === instance?.origin ? candidate : null;
  const key = instance && session ? issueListKey(instance, session) : null;
  return { key, session };
}

function request(session: ApiSession | null | undefined) {
  if (!session || session.origin !== getInstanceUrl()?.origin) {
    throw new Error("No active issue session.");
  }
  return {
    client: createApiClient({ baseUrl: session.origin, credential: session.credential }),
    header: { "Gremlet-Organization": session.organizationId },
  };
}

function result<T>({ data, response }: { data?: T; response: Response }): T {
  if (!response.ok || data === undefined)
    throw new Error(`Issue request failed (${response.status}).`);
  return data;
}

export function useIssueList(
  instance: URL | null,
  session: ApiSession | null,
  filters: IssueFilters = {},
  enabled = true,
) {
  const active = instance && session?.origin === instance.origin;
  const scope =
    instance && session && active ? issueListKey(instance, session) : ["issues-unauthenticated"];
  return useInfiniteQuery({
    queryKey: Object.keys(filters).length > 0 ? [...scope, filters] : scope,
    enabled: Boolean(active && enabled),
    initialPageParam: undefined as string | undefined,
    retry: false,
    queryFn: async ({ pageParam, signal }): Promise<Schemas["IssuePage"]> => {
      const { client, header } = request(session);
      return result(
        await client.GET("/v1/issues", {
          params: {
            header,
            query: { ...filters, cursor: pageParam },
          },
          signal,
        }),
      );
    },
    getNextPageParam: (page) => page.next_cursor ?? undefined,
  });
}

export function useIssue(reference?: string, enabled = true) {
  const { key, session } = useIssueScope();
  return useQuery({
    queryKey: [...(key ?? ["issues-unauthenticated"]), "detail", reference],
    enabled: Boolean(key && reference && enabled),
    retry: false,
    queryFn: async ({ signal }) => {
      if (!reference) throw new Error("No issue reference.");
      const { client, header } = request(session);
      const response = await client.GET("/v1/issues/{issue}", {
        params: { header, path: { issue: reference } },
        signal,
      });
      return response.response.status === 404 ? null : result(response);
    },
  });
}

export function useCreateIssue() {
  const { key, session } = useIssueScope();
  const cache = useQueryClient();
  return useMutation({
    mutationKey: [...(key ?? ["issues-unauthenticated"]), "create"],
    mutationFn: async (body: IssueCreateInput) => {
      const { client, header } = request(session);
      return result(await client.POST("/v1/issues", { params: { header }, body }));
    },
    onSuccess() {
      if (key) void cache.invalidateQueries({ queryKey: key });
    },
  });
}

export function useMarkIssueRead() {
  const { key, session } = useIssueScope();
  const cache = useQueryClient();
  return useMutation({
    mutationKey: [...(key ?? ["issues-unauthenticated"]), "read"],
    mutationFn: async (issue: Issue) => {
      const { client, header } = request(session);
      return result(
        await client.POST("/v1/issues/{issue}/read", {
          params: { header, path: { issue: issue.id } },
          body: {},
        }),
      );
    },
    onSuccess() {
      if (key) return cache.invalidateQueries({ queryKey: key });
    },
  });
}
