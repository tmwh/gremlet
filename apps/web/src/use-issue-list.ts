import { type components, createApiClient } from "@gremlet/api-client";
import { useInfiniteQuery } from "@tanstack/react-query";
import type { ApiSession } from "./api-session";

export const issueListKey = (instance: URL, session: ApiSession) =>
  ["issues", instance.origin, session.organizationId, session.memberId] as const;

export function useIssueList(instance: URL, session: ApiSession) {
  return useInfiniteQuery({
    queryKey: issueListKey(instance, session),
    initialPageParam: undefined as string | undefined,
    retry: false,
    queryFn: async ({ pageParam, signal }): Promise<components["schemas"]["IssuePage"]> => {
      const client = createApiClient({ baseUrl: instance.origin, credential: session.credential });
      const { data, response } = await client.GET("/v1/issues", {
        params: {
          header: { "Gremlet-Organization": session.organizationId },
          query: pageParam ? { cursor: pageParam } : undefined,
        },
        signal,
      });
      if (!response.ok || !data) throw new Error(`Issue list request failed (${response.status}).`);
      return data;
    },
    getNextPageParam: (page) => page.next_cursor ?? undefined,
  });
}
