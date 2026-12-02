import type { components } from "@gremlet/api-client";
import { useInfiniteQuery, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useCompany } from "../company/queries";

type S = components["schemas"];
export type ApiToken = S["ApiToken"];
export type TokenScope = S["ApiTokenScope"];
export type Audience = S["Audience"];
export type SignIn = S["OAuthAuthorization"];

/** A refusal with the platform's stable code, for the sentence that fits it. */
export class TokenError extends Error {
  constructor(
    readonly code: S["Problem"]["code"] | undefined,
    detail: string,
  ) {
    super(detail);
  }
}

function fail(error?: Partial<S["Problem"]>): never {
  throw new TokenError(error?.code, error?.detail ?? "");
}

export function useApiTokens() {
  const company = useCompany();
  return useInfiniteQuery({
    queryKey: company.key("api-tokens"),
    enabled: Boolean(company.scope),
    retry: false,
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (page: S["ApiTokenPage"]) => page.next_cursor ?? undefined,
    queryFn: async ({ signal, pageParam }) => {
      const { client, header } = company.request();
      const { data, error } = await client.GET("/v1/api-tokens", {
        params: { header, query: { cursor: pageParam } },
        cache: "no-store",
        signal,
      });
      return data ?? fail(error);
    },
  });
}

/** Every scope a token may hold, and which of them the member's role holds. Never listed here by hand. */
export function useTokenScopes(enabled: boolean) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("api-tokens", "scopes"),
    enabled: Boolean(company.scope) && enabled,
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { data, error } = await client.GET("/v1/api-tokens/scopes", {
        params: { header },
        signal,
      });
      return (data ?? fail(error)).items;
    },
  });
}

/** The created token is returned to the caller and kept nowhere else. */
export function useCreateToken() {
  const company = useCompany();
  const cache = useQueryClient();
  return useMutation({
    mutationFn: async (input: S["ApiTokenCreateInput"]) => {
      const { client, header } = company.request();
      const { data, error } = await client.POST("/v1/api-tokens", {
        params: { header },
        body: input,
        cache: "no-store",
      });
      return data ?? fail(error);
    },
    onSuccess: () => cache.invalidateQueries({ queryKey: company.key("api-tokens") }),
  });
}

export function useRevokeToken() {
  const company = useCompany();
  const cache = useQueryClient();
  return useMutation({
    mutationFn: async (id: string) => {
      const { client, header } = company.request();
      const { data, error } = await client.POST("/v1/api-tokens/revoke", {
        params: { header },
        body: { id },
      });
      return data ?? fail(error);
    },
    onSuccess: () => cache.invalidateQueries({ queryKey: company.key("api-tokens") }),
  });
}

export function useSignIns() {
  const company = useCompany();
  return useInfiniteQuery({
    queryKey: company.key("oauth-authorizations"),
    enabled: Boolean(company.scope),
    retry: false,
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (page: S["OAuthAuthorizationPage"]) => page.next_cursor ?? undefined,
    queryFn: async ({ signal, pageParam }) => {
      const { client, header } = company.request();
      const { data, error } = await client.GET("/v1/oauth-authorizations", {
        params: { header, query: { cursor: pageParam } },
        cache: "no-store",
        signal,
      });
      return data ?? fail(error);
    },
  });
}

export function useRevokeSignIn() {
  const company = useCompany();
  const cache = useQueryClient();
  return useMutation({
    mutationFn: async (id: string) => {
      const { client, header } = company.request();
      const { data, error } = await client.POST("/v1/oauth-authorizations/revoke", {
        params: { header },
        body: { id },
      });
      return data ?? fail(error);
    },
    onSuccess: () => cache.invalidateQueries({ queryKey: company.key("oauth-authorizations") }),
  });
}
