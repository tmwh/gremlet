import type { components, operations } from "@gremlet/api-client";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { allPages, result, useCompany } from "../queries";

type Schemas = components["schemas"];
export type WorkspacePolicy = Schemas["WorkspacePolicy"];
export type WorkspacePolicies = Schemas["WorkspacePolicies"];
export type ResolvedWorkspacePolicy = Schemas["ResolvedWorkspacePolicy"];
export type PolicySource = Schemas["PolicySource"];
export type FetchShape = Schemas["FetchShape"];
export type Worker = Schemas["Worker"];
export type WorkerRepository = Schemas["WorkerRepository"];

type SetBody = operations["workspace_policy_set"]["requestBody"]["content"]["application/json"];
export type PolicyFieldsInput = Omit<SetBody, "team_id" | "worker_id">;
export type PolicyTarget =
  | { team_id: string; worker_id?: never }
  | { worker_id: string; team_id?: never }
  | { team_id?: never; worker_id?: never };
type PolicyContext = { team_id?: string; worker_id?: string };

const canEditPolicy = (role: Schemas["Role"] | undefined) => role === "owner" || role === "admin";

export function useCanEditWorkspacePolicy() {
  return canEditPolicy(useCompany().role);
}

export function useWorkspacePolicy(projectId: string) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("workspace-policy", projectId),
    enabled: Boolean(company.scope && projectId),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return result(
        await client.GET("/v1/projects/{project_id}/workspace-policy", {
          params: { header, path: { project_id: projectId } },
          signal,
        }),
      );
    },
  });
}

export function useResolvedWorkspacePolicy(
  projectId: string,
  scope: PolicyContext = {},
  enabled = true,
) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("workspace-policy", projectId, "resolved", scope),
    enabled: Boolean(company.scope && projectId && enabled),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return result(
        await client.GET("/v1/projects/{project_id}/workspace-policy/resolved", {
          params: { header, path: { project_id: projectId }, query: scope },
          signal,
        }),
      );
    },
  });
}

export function useSetWorkspacePolicy(projectId: string, scope: PolicyTarget = {}) {
  const company = useCompany();
  const cache = useQueryClient();
  const queryKey = company.key("workspace-policy", projectId);
  return useMutation({
    mutationKey: [...queryKey, "set", scope],
    mutationFn: async (fields: PolicyFieldsInput) => {
      if (!canEditPolicy(company.role)) throw new Error("Workspace policy is read-only.");
      const { client, header } = company.request();
      return result(
        await client.POST("/v1/projects/{project_id}/workspace-policy", {
          params: { header, path: { project_id: projectId } },
          body: { ...fields, ...scope },
        }),
      );
    },
    onSuccess: () => cache.invalidateQueries({ queryKey }),
  });
}

export function useClearWorkspacePolicy(projectId: string, scope: PolicyTarget = {}) {
  const company = useCompany();
  const cache = useQueryClient();
  const queryKey = company.key("workspace-policy", projectId);
  return useMutation({
    mutationKey: [...queryKey, "clear", scope],
    mutationFn: async () => {
      if (!canEditPolicy(company.role)) throw new Error("Workspace policy is read-only.");
      const { client, header } = company.request();
      return result(
        await client.POST("/v1/projects/{project_id}/workspace-policy/clear", {
          params: { header, path: { project_id: projectId } },
          body: scope,
        }),
      );
    },
    onSuccess: () => cache.invalidateQueries({ queryKey }),
  });
}

export function useWorkers(refetchInterval?: number) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("workers"),
    enabled: Boolean(company.scope),
    retry: false,
    refetchInterval,
    queryFn: ({ signal }) => {
      const { client, header } = company.request();
      return allPages(async (cursor) =>
        result(
          await client.GET("/v1/workers", {
            params: { header, query: { cursor } },
            signal,
          }),
        ),
      );
    },
  });
}

export function useWorkerRepositories(projectId: string) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("worker-repositories", projectId),
    enabled: Boolean(company.scope && projectId),
    retry: false,
    refetchInterval: 15_000,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return result(
        await client.GET("/v1/projects/{project_id}/worker-repositories", {
          params: { header, path: { project_id: projectId } },
          signal,
        }),
      ).items;
    },
  });
}
