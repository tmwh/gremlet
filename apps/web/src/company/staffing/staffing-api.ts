import type { components } from "@gremlet/api-client";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { type Team, useCompany } from "../queries";
import type { InstantiatePreview } from "../templates/template-api";

type S = components["schemas"];
export type HiringPolicy = S["HiringPolicy"];
export type HiringPolicyInput = Omit<S["HiringPolicySetInput"], "project_id" | "team_id">;
export type EffectiveHiringPolicy = S["EffectiveHiringPolicy"];
export type HireRequest = S["HireRequest"];
export type HireBudget = S["HireBudget"];
export type HiringScope =
  | { kind: "organization" }
  | { kind: "project"; projectId: string }
  | { kind: "team"; teamId: string };

// HireRequest.preview and .refusal are untyped in the API; these are their shapes as the
// platform writes them.
export type HireLimit = {
  name: string;
  scope: string;
  scope_id: string;
  limit: number;
  count: number;
  exceeded: boolean;
};
export type HirePreview = {
  managing_team_id: string;
  child_key: string;
  template: string;
  version: number;
  mode?: string | null;
  revives_team_id?: string | null;
  instantiation?: InstantiatePreview | null;
  payer_member_id?: string | null;
  budgets: {
    metric: HireBudget["metric"];
    period: HireBudget["period"];
    limit: number;
    carved_from_budget_id?: string | null;
  }[];
  limits: HireLimit[];
};
export type HireRefusal = { code: string; message: string; team_id?: string | null };

const record = (value: unknown) =>
  value && typeof value === "object" && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : undefined;
export const previewOf = (value: unknown) => {
  const preview = record(value);
  return preview && Array.isArray(preview.limits) && typeof preview.child_key === "string"
    ? (preview as HirePreview)
    : undefined;
};
export const refusalOf = (value: unknown) => {
  const refusal = record(value);
  return refusal && typeof refusal.code === "string" ? (refusal as HireRefusal) : undefined;
};

// A refusal carries the platform's reason as its message and its code, such as team_busy.
export class StaffingRefusal extends Error {
  constructor(
    message: string,
    readonly code = "",
  ) {
    super(message);
  }
}

function fail(error?: { detail?: string | null; code?: string | null }): never {
  throw new StaffingRefusal(error?.detail ?? "", error?.code ?? "");
}

const scopeQuery = (scope: HiringScope) =>
  scope.kind === "project"
    ? { project_id: scope.projectId }
    : scope.kind === "team"
      ? { team_id: scope.teamId }
      : {};

// Every policy in the organization: the organization's own and each project's and team's.
export function useHiringPolicies() {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("hiring-policies"),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { data, error } = await client.GET("/v1/hiring-policies", {
        params: { header, query: {} },
        signal,
      });
      return data ? data.items : fail(error);
    },
  });
}

export function useEffectiveHiringPolicy(teamId: string) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("hiring-policy-effective", teamId),
    enabled: Boolean(company.scope && teamId),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { data, error } = await client.GET("/v1/teams/{team_id}/hiring-policy", {
        params: { header, path: { team_id: teamId } },
        signal,
      });
      return data ?? fail(error);
    },
  });
}

export function useSetHiringPolicy(scope: HiringScope) {
  const company = useCompany();
  const cache = useQueryClient();
  return useMutation({
    mutationFn: async (policy: HiringPolicyInput) => {
      const { client, header } = company.request();
      const { data, error } = await client.POST("/v1/hiring-policies", {
        params: { header },
        body: { ...policy, ...scopeQuery(scope) },
      });
      return data ?? fail(error);
    },
    onSuccess() {
      void cache.invalidateQueries({ queryKey: company.key("hiring-policies") });
      void cache.invalidateQueries({ queryKey: company.key("hiring-policy-effective") });
    },
  });
}

export function useHires(teamId: string) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("hires", teamId),
    enabled: Boolean(company.scope && teamId),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { data, error } = await client.GET("/v1/hires", {
        params: { header, query: { team_id: teamId, limit: 50 } },
        signal,
      });
      return data ? data.items : fail(error);
    },
  });
}

// Dismiss, keep, and hire. Each throws the platform's reason as a StaffingRefusal. A person's
// hire is drafted and submitted at once; the request that comes back says how it ended.
export function useStaffingActions() {
  const company = useCompany();
  const cache = useQueryClient();
  const changed = () => {
    void cache.invalidateQueries({ queryKey: company.key("teams") });
    void cache.invalidateQueries({ queryKey: company.key("team") });
    void cache.invalidateQueries({ queryKey: company.key("hires") });
    void cache.invalidateQueries({ queryKey: company.key("hiring-policy-effective") });
  };
  return {
    async dismiss(team: Team) {
      const { client, header } = company.request();
      const { data, error } = await client.POST("/v1/teams/{team_id}/dismiss", {
        params: { header, path: { team_id: team.id } },
        body: {},
      });
      changed();
      return data ?? fail(error);
    },
    async keep(team: Team) {
      const { client, header } = company.request();
      const { data, error } = await client.POST("/v1/teams/{team_id}/keep", {
        params: { header, path: { team_id: team.id } },
        body: {},
      });
      changed();
      return data ?? fail(error);
    },
    async hire(teamId: string, childKey: string, budgets: HireBudget[] = []) {
      const { client, header } = company.request();
      const drafted = await client.POST("/v1/hires", {
        params: { header },
        body: { team_id: teamId, child_key: childKey, budgets },
      });
      const draft = drafted.data ?? fail(drafted.error);
      const submitted = await client.POST("/v1/hires/{hire_request_id}/submit", {
        params: { header, path: { hire_request_id: draft.id } },
        body: {},
      });
      changed();
      return submitted.data ?? fail(submitted.error);
    },
  };
}
