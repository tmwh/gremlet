import type { components } from "@gremlet/api-client";
import { useInfiniteQuery, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useCompany } from "../company/queries";
import type { DriveTarget } from "./drive-address";
import type { DriveFile, DriveFileContent } from "./drive-model";

type Schemas = components["schemas"];

/** What the platform refused, as it said it: a stable code and a sentence. */
export class DriveRefusal extends Error {
  constructor(
    readonly status: number,
    readonly code: string,
    detail: string,
  ) {
    super(detail);
  }
}

const query = (target: DriveTarget) => ({
  scope: target.scope,
  scope_id: target.scopeId ?? null,
});

export const driveKey = (company: ReturnType<typeof useCompany>, ...parts: unknown[]) =>
  company.key("drive", ...parts);

export function useOrganizationName() {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("organization-name"),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { data } = await client.GET("/v1/organization", { params: { header }, signal });
      return data?.name ?? null;
    },
  });
}

export function useDriveList(target: DriveTarget, prefix: string, deleted: boolean) {
  const company = useCompany();
  return useQuery({
    queryKey: driveKey(company, "list", target.scope, target.scopeId ?? null, prefix, deleted),
    enabled: Boolean(company.scope),
    retry: false,
    refetchOnWindowFocus: "always",
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { data, response } = await client.GET("/v1/drive", {
        params: { header, query: { ...query(target), prefix, include_deleted: deleted } },
        signal,
      });
      if (!data) throw new Error(`The Drive could not be listed (${response.status}).`);
      return data;
    },
  });
}

export type FileState =
  | { state: "ready"; content: DriveFileContent }
  | { state: "deleted"; file: DriveFile }
  | { state: "missing" };

export function useDriveFile(target: DriveTarget, path: string, version?: number) {
  const company = useCompany();
  return useQuery({
    queryKey: driveKey(
      company,
      "file",
      target.scope,
      target.scopeId ?? null,
      path,
      version ?? null,
    ),
    enabled: Boolean(company.scope) && path !== "",
    retry: false,
    refetchOnWindowFocus: "always",
    queryFn: async ({ signal }): Promise<FileState> => {
      const { client, header } = company.request();
      const read = await client.GET("/v1/drive/file", {
        params: { header, query: { ...query(target), path, version } },
        signal,
      });
      if (read.data) return { state: "ready", content: read.data };
      if (read.response.status !== 404)
        throw new Error(`The file could not be read (${read.response.status}).`);
      const history = await client.GET("/v1/drive/file/history", {
        params: { header, query: { ...query(target), path, limit: 1 } },
        signal,
      });
      return history.data ? { state: "deleted", file: history.data.file } : { state: "missing" };
    },
  });
}

export function useDriveHistory(target: DriveTarget, path: string, enabled: boolean) {
  const company = useCompany();
  return useInfiniteQuery({
    queryKey: driveKey(company, "history", target.scope, target.scopeId ?? null, path),
    enabled: Boolean(company.scope) && enabled,
    retry: false,
    refetchOnWindowFocus: "always",
    initialPageParam: undefined as number | undefined,
    getNextPageParam: (page: Schemas["DriveHistory"]) => page.next_before_version ?? undefined,
    queryFn: async ({ pageParam, signal }): Promise<Schemas["DriveHistory"]> => {
      const { client, header } = company.request();
      const { data, response } = await client.GET("/v1/drive/file/history", {
        params: { header, query: { ...query(target), path, before_version: pageParam } },
        signal,
      });
      if (!data) throw new Error(`The history could not be read (${response.status}).`);
      return data;
    },
  });
}

export function useDriveUsage(target: DriveTarget) {
  const company = useCompany();
  return useQuery({
    queryKey: driveKey(company, "usage", target.scope, target.scopeId ?? null),
    enabled: Boolean(company.scope),
    retry: false,
    refetchOnWindowFocus: "always",
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { data } = await client.GET("/v1/drive/usage", {
        params: { header, query: query(target) },
        signal,
      });
      return data ?? null;
    },
  });
}

/** A run named by what a person recognizes it by: the issue it was on. */
export function useRunIssue(runId: string | null | undefined) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("run-issue", runId),
    enabled: Boolean(company.scope && runId),
    retry: false,
    staleTime: Number.POSITIVE_INFINITY,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const { data } = await client.GET("/v1/runs/{run_id}", {
        params: { header, path: { run_id: runId as string } },
        signal,
      });
      return data?.issue_key ?? null;
    },
  });
}

export async function refusalOf(response: Response, error: unknown) {
  const problem = (error ?? {}) as Partial<Schemas["Problem"]>;
  return new DriveRefusal(
    response.status,
    problem.code ?? "",
    problem.detail ?? response.statusText,
  );
}

/** Restores a version of a file: the content becomes the next version. */
export function useDriveRestore(target: DriveTarget, path: string) {
  const company = useCompany();
  const cache = useQueryClient();
  return useMutation({
    mutationKey: driveKey(company, "restore", target.scope, target.scopeId ?? null, path),
    mutationFn: async (version: number) => {
      const { client, header } = company.request();
      const { data, response, error } = await client.POST("/v1/drive/file/restore", {
        params: { header },
        body: { ...query(target), path, version },
      });
      if (!data) throw await refusalOf(response, error);
      return data;
    },
    onSettled: () => cache.invalidateQueries({ queryKey: driveKey(company) }),
  });
}

/** Writes a file as its next version. A new path makes a file; expectedVersion refuses the write when the file changed since it was read. */
export function useDriveWrite(target: DriveTarget) {
  const company = useCompany();
  const cache = useQueryClient();
  return useMutation({
    mutationKey: driveKey(company, "write", target.scope, target.scopeId ?? null),
    mutationFn: async (input: {
      path: string;
      text?: string;
      contentBase64?: string;
      mediaType?: string;
      expectedVersion?: number;
    }) => {
      const { client, header } = company.request();
      const { data, response, error } = await client.POST("/v1/drive/file", {
        params: { header },
        body: {
          ...query(target),
          path: input.path,
          text: input.text,
          content_base64: input.contentBase64,
          media_type: input.mediaType,
          expected_version: input.expectedVersion,
        },
      });
      if (!data) throw await refusalOf(response, error);
      return data;
    },
    onSettled: () => cache.invalidateQueries({ queryKey: driveKey(company) }),
  });
}

/** Deletes a file; every version is kept, so it can be restored. */
export function useDriveDelete(target: DriveTarget) {
  const company = useCompany();
  const cache = useQueryClient();
  return useMutation({
    mutationKey: driveKey(company, "delete", target.scope, target.scopeId ?? null),
    mutationFn: async (path: string) => {
      const { client, header } = company.request();
      const { response, error } = await client.POST("/v1/drive/file/delete", {
        params: { header },
        body: { ...query(target), path },
      });
      if (!response.ok) throw await refusalOf(response, error);
    },
    onSettled: () => cache.invalidateQueries({ queryKey: driveKey(company) }),
  });
}
