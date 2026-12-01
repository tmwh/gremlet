import type { components } from "@gremlet/api-client";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useCompany } from "../queries";

type S = components["schemas"];
export type GuardSettings = S["GuardSettings"];
export type GuardKey = keyof GuardSettings;

export const guardKeys: GuardKey[] = [
  "issue_runs_per_hour",
  "team_runs_per_hour",
  "no_progress_runs",
  "retry_initial_seconds",
  "retry_max_seconds",
  "attempt_limit",
];

export const guardDefaults: GuardSettings = {
  issue_runs_per_hour: 12,
  team_runs_per_hour: 60,
  no_progress_runs: 5,
  retry_initial_seconds: 30,
  retry_max_seconds: 1800,
  attempt_limit: 5,
};

export const guardRanges: Record<GuardKey, [number, number]> = {
  issue_runs_per_hour: [1, 1000],
  team_runs_per_hour: [1, 10_000],
  no_progress_runs: [1, 1000],
  retry_initial_seconds: [1, 3600],
  retry_max_seconds: [1, 86_400],
  attempt_limit: [1, 100],
};

export function useGuards() {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("guards"),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { data, error } = await client.GET("/v1/organization", {
        params: { header },
        signal,
        cache: "no-store",
      });
      if (!data) throw error;
      return data.guards;
    },
  });
}

/** Sets organization guard values: a number replaces the value, null goes back to the default. */
export function useSetGuards() {
  const company = useCompany();
  const cache = useQueryClient();
  return useMutation({
    mutationKey: company.key("set-guards"),
    mutationFn: async (guards: Partial<Record<GuardKey, number | null>>) => {
      const { client, header } = company.request();
      const { data, error } = await client.POST("/v1/organization/settings", {
        params: { header },
        body: { guards },
      });
      if (!data) throw error;
      return data;
    },
    onSuccess: () => cache.invalidateQueries({ queryKey: company.key("guards") }),
  });
}

/** The narrower values a team's settings hold, as stored. */
export function teamGuards(settings: unknown): Partial<Record<GuardKey, number>> {
  const stored = (settings as { guards?: Record<string, unknown> } | null)?.guards ?? {};
  const out: Partial<Record<GuardKey, number>> = {};
  for (const key of guardKeys) {
    const value = stored[key];
    if (typeof value === "number") out[key] = value;
  }
  return out;
}
