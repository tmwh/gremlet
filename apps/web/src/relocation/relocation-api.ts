import type { components } from "@gremlet/api-client";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { result, useCompany } from "../company/queries";

type S = components["schemas"];
export type Relocation = S["Relocation"];
export type RelocationPlan = S["RelocationPlan"];
export type RelocationInput = S["RelocationInput"];
export type RelocationBlocker = S["RelocationBlocker"];
export type RelocationIssue = S["RelocationIssue"];

/** A refusal with the platform's stable code and its own sentence. */
export class MoveError extends Error {
  constructor(
    readonly code: S["Problem"]["code"] | undefined,
    detail: string,
  ) {
    super(detail);
  }
}

function fail(error?: Partial<S["Problem"]>): never {
  throw new MoveError(error?.code, error?.detail ?? "");
}

const liveStates: Relocation["state"][] = ["waiting_credential", "prefetching", "cutting"];

/** A move that has not ended: it waits, fetches, or cuts over. */
export const isLive = (move: Pick<Relocation, "state">) => liveStates.includes(move.state);

/** A move that ended with something the member should still see. */
export const leftBehind = (move: Relocation) =>
  move.state === "done" && (Boolean(move.missing) || move.issues.some((i) => i.state === "failed"));

/** Nothing but a missing credential stands in the way: the move starts and waits. */
export const startsWithoutBlocking = (plan: RelocationPlan) =>
  plan.blocking.every((blocker) => blocker.cause === "credential_missing");

/** The first row of a team's or issue's list is its newest move. */
export function useRelocations(filter: { teamId?: string; issue?: string }, enabled = true) {
  const company = useCompany();
  return useQuery<Relocation[]>({
    queryKey: company.key("relocations", "list", filter),
    enabled: Boolean(company.scope) && enabled && Boolean(filter.teamId ?? filter.issue),
    retry: false,
    refetchInterval: (query) => {
      const newest = query.state.data?.[0];
      return newest && isLive(newest) ? 4000 : false;
    },
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { items } = result(
        await client.GET("/v1/relocations", {
          params: { header, query: { team_id: filter.teamId, issue: filter.issue, limit: 20 } },
          cache: "no-store",
          signal,
        }),
      );
      return items;
    },
  });
}

export function useRelocation(id: string | undefined) {
  const company = useCompany();
  return useQuery<Relocation>({
    queryKey: company.key("relocations", "one", id),
    enabled: Boolean(company.scope) && Boolean(id),
    retry: false,
    refetchInterval: (query) => (query.state.data && !isLive(query.state.data) ? false : 3000),
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { data, error } = await client.GET("/v1/relocations/{relocation_id}", {
        params: { header, path: { relocation_id: id ?? "" } },
        cache: "no-store",
        signal,
      });
      return data ?? fail(error);
    },
  });
}

/** What the move would do now. It changes nothing, so it can be asked again. */
export function useRelocationPlan(input: RelocationInput | undefined) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("relocations", "plan", input),
    enabled: Boolean(company.scope) && Boolean(input),
    retry: false,
    gcTime: 0,
    staleTime: 0,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { data, error } = await client.POST("/v1/relocations/preflight", {
        params: { header },
        body: input ?? {},
        cache: "no-store",
        signal,
      });
      return data ?? fail(error);
    },
  });
}

export function useStartRelocation() {
  const company = useCompany();
  const cache = useQueryClient();
  return useMutation({
    mutationFn: async (input: RelocationInput) => {
      const { client, header } = company.request();
      const { data, error } = await client.POST("/v1/relocations", {
        params: { header },
        body: input,
      });
      return data ?? fail(error);
    },
    onSuccess: () => cache.invalidateQueries({ queryKey: company.key("relocations") }),
  });
}

export function useCancelRelocation() {
  const company = useCompany();
  const cache = useQueryClient();
  return useMutation({
    mutationFn: async (id: string) => {
      const { client, header } = company.request();
      const { data, error } = await client.POST("/v1/relocations/{relocation_id}/cancel", {
        params: { header, path: { relocation_id: id } },
        body: {},
      });
      return data ?? fail(error);
    },
    onSettled: () => cache.invalidateQueries({ queryKey: company.key("relocations") }),
  });
}

/** The issue that carries the ask a move waits on. */
export function useRelocationAsk(askId: string | null | undefined) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("relocations", "ask", askId),
    enabled: Boolean(company.scope) && Boolean(askId),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { data, error } = await client.GET("/v1/asks/{id}", {
        params: { header, path: { id: askId ?? "" } },
        signal,
      });
      return data ?? fail(error);
    },
  });
}

/** The open issues of a team, to name the rows of a team move. */
export function useTeamOpenIssues(teamId: string, enabled: boolean) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("relocations", "open-issues", teamId),
    enabled: Boolean(company.scope) && enabled,
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { items } = result(
        await client.GET("/v1/issues", {
          params: {
            header,
            query: { assignee_team_id: teamId, status_type: "open", limit: 200 },
          },
          signal,
        }),
      );
      return items;
    },
  });
}
