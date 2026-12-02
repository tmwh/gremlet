import type { components } from "@gremlet/api-client";
import { useQuery } from "@tanstack/react-query";
import { useCompany } from "../queries";

type Schemas = components["schemas"];
export type GitHubInstallation = Schemas["GitHubInstallation"];
export type GitHubRepository = Schemas["GitHubRepository"];

function answer<T>(value: { data?: T; error?: unknown }, reason: string): T {
  if (value.data === undefined) throw new Error(reason);
  return value.data;
}

export function useGitHubInstallations(enabled: boolean) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("github-installations", "for-a-new-project"),
    enabled: Boolean(company.scope) && enabled,
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return answer(
        await client.GET("/v1/github/installations", {
          params: { header },
          signal,
          cache: "no-store",
        }),
        "The installations could not be read.",
      ).items;
    },
  });
}

export function useInstallationRepositories(installationId?: string) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("github-installation-repositories", installationId ?? null),
    staleTime: 0,
    enabled: Boolean(company.scope) && Boolean(installationId),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return answer(
        await client.GET("/v1/github/installations/repositories", {
          params: {
            header,
            query: { installation_id: installationId ?? "" },
            signal,
            cache: "no-store",
          },
        }),
        "The repositories could not be read.",
      ).items;
    },
  });
}
