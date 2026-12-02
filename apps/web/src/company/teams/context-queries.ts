import type { components } from "@gremlet/api-client";
import { useMutation, useQueries, useQuery, useQueryClient } from "@tanstack/react-query";
import { allPages, result, useCompany } from "../queries";

type Schemas = components["schemas"];
export type Rule = Schemas["Rule"];
export type RuleVersion = Schemas["RuleVersion"];
export type RuleUpsertInput = Schemas["RuleUpsertInput"];
export type Selector = Schemas["Selector"];
export type LoadMode = Schemas["LoadMode"];
export type OwnerType = Schemas["OwnerType"];
export type MemoryEntry = Schemas["MemoryEntry"];
export type EffectiveAgent = Schemas["EffectiveAgent"];
export type Attribution = Schemas["Attribution"];

type Company = ReturnType<typeof useCompany>;
type Api = ReturnType<Company["request"]>;
type RuleQuery = {
  team_id?: string;
  project_id?: string;
  owner_type?: OwnerType;
  kind: "rule";
  include_archived?: boolean;
};

export const contextKey = (company: Company, teamId: string, ...parts: unknown[]) =>
  company.key("context", teamId, ...parts);

export function useEffectiveContext(teamId: string | undefined, labels: string[]) {
  const company = useCompany();
  return useQuery({
    queryKey: contextKey(company, teamId ?? "", "effective", labels),
    enabled: Boolean(company.scope && teamId),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return result(
        await client.GET("/v1/context/effective", {
          params: {
            header,
            query: {
              team_id: teamId as string,
              labels: labels.length > 0 ? labels.join(",") : undefined,
            },
          },
          signal,
        }),
      );
    },
  });
}

function listRules({ client, header }: Api, query: RuleQuery, signal: AbortSignal) {
  return allPages(async (cursor) =>
    result(
      await client.GET("/v1/rules", {
        params: { header, query: { ...query, cursor, limit: 200 } },
        signal,
      }),
    ),
  );
}

export function useTeamRules(teamId: string) {
  const company = useCompany();
  return useQuery({
    queryKey: contextKey(company, teamId, "rules"),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: ({ signal }) =>
      listRules(
        company.request(),
        { team_id: teamId, kind: "rule", include_archived: true },
        signal,
      ),
  });
}

// The organization's rules and the project's: what the team inherits and may replace or switch off.
export function useOrganizationRules() {
  const company = useCompany();
  return useQuery({
    queryKey: contextKey(company, "organization", "rules"),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: ({ signal }) =>
      listRules(
        company.request(),
        { owner_type: "organization", kind: "rule", include_archived: true },
        signal,
      ),
  });
}

export function useProjectRules(projectId: string) {
  const company = useCompany();
  return useQuery({
    queryKey: contextKey(company, `project:${projectId}`, "rules"),
    enabled: Boolean(company.scope && projectId),
    retry: false,
    queryFn: ({ signal }) =>
      listRules(
        company.request(),
        { owner_type: "project", project_id: projectId, kind: "rule", include_archived: true },
        signal,
      ),
  });
}

export function useBroaderRules(teamId: string, projectId: string) {
  const company = useCompany();
  return useQuery({
    queryKey: contextKey(company, teamId, "broader", projectId),
    enabled: Boolean(company.scope && projectId),
    retry: false,
    queryFn: async ({ signal }) => {
      const api = company.request();
      const [organization, project] = await Promise.all([
        listRules(api, { owner_type: "organization", kind: "rule" }, signal),
        listRules(api, { owner_type: "project", project_id: projectId, kind: "rule" }, signal),
      ]);
      return [...organization, ...project];
    },
  });
}

// Every version of a rule or a memory entry, newest first.
export function useVersions(teamId: string, rule: Rule | undefined) {
  const company = useCompany();
  const numbers = rule
    ? Array.from({ length: rule.current_version }, (_, index) => rule.current_version - index)
    : [];
  return useQueries({
    queries: numbers.map((version) => ({
      queryKey: contextKey(company, teamId, "version", rule?.id, version),
      enabled: Boolean(company.scope && rule),
      retry: false,
      staleTime: Number.POSITIVE_INFINITY,
      queryFn: async ({ signal }: { signal: AbortSignal }) => {
        const { client, header } = company.request();
        if (rule?.kind === "memory") {
          return result(
            await client.GET("/v1/memory/{key}", {
              params: { header, path: { key: rule.key }, query: { team_id: teamId, version } },
              signal,
            }),
          ).version;
        }
        return result(
          await client.GET("/v1/rules/{rule_id}", {
            params: { header, path: { rule_id: rule?.id ?? "" }, query: { version } },
            signal,
          }),
        ).version;
      },
    })),
  });
}

export function useMemory(teamId: string) {
  const company = useCompany();
  return useQuery({
    queryKey: contextKey(company, teamId, "memory"),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return allPages(async (cursor) =>
        result(
          await client.GET("/v1/memory", {
            params: {
              header,
              query: { team_id: teamId, include_archived: true, cursor, limit: 200 },
            },
            signal,
          }),
        ),
      );
    },
  });
}

export function useMemoryEntry(teamId: string, key: string | undefined) {
  const company = useCompany();
  return useQuery({
    queryKey: contextKey(company, teamId, "memory-entry", key),
    enabled: Boolean(company.scope && key),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return result(
        await client.GET("/v1/memory/{key}", {
          params: { header, path: { key: key ?? "" }, query: { team_id: teamId } },
          signal,
        }),
      );
    },
  });
}

// The rule a proposal would change, at the version it was proposed against.
export function useRuleAt(ruleId: string | undefined, version: number | undefined) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("context", "rule-at", ruleId, version),
    enabled: Boolean(company.scope && ruleId && version),
    retry: false,
    staleTime: Number.POSITIVE_INFINITY,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return result(
        await client.GET("/v1/rules/{rule_id}", {
          params: { header, path: { rule_id: ruleId ?? "" }, query: { version } },
          signal,
        }),
      );
    },
  });
}

// Any write to a team's rules or memory: the problem's detail becomes the error, and every view of
// the team's context reloads.
export function useContextWrite<Input>(
  teamId: string,
  write: (api: Api, input: Input) => Promise<{ data?: Rule; error?: unknown; response: Response }>,
) {
  const cache = useQueryClient();
  const company = useCompany();
  return useMutation({
    mutationKey: contextKey(company, teamId, "write"),
    mutationFn: async (input: Input) => {
      const { data, error, response } = await write(company.request(), input);
      if (!response.ok || !data) {
        throw new Error((error as Schemas["Problem"] | undefined)?.detail || response.statusText);
      }
      return data;
    },
    onSettled() {
      void cache.invalidateQueries({ queryKey: contextKey(company, teamId) });
    },
  });
}
