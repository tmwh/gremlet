import type { components } from "@gremlet/api-client";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useCompany } from "../queries";

// Team templates (WP-24) on the platform's template operations.

type S = components["schemas"];
export type Template = S["Template"];
export type TemplateDetail = S["TemplateDetail"];
export type TemplateChild = S["TemplateChild"];
export type ChildProject = S["ChildProject"];
export type AgentSpec = S["AgentSpec"];
export type AppliedDefault = S["AppliedDefault"];
export type PreviewAgent = S["PreviewAgent"];
export type PreviewTeam = S["PreviewTeam"];
export type InstantiatePreview = S["InstantiatePreview"];
export type ImportPreview = S["ImportPreview"];
export type TemplateFile = S["TemplateFile"];
export type TemplateVersionInput = S["TemplateVersionInput"];

// A refusal carries the platform's reason as its message and its code, such as preview_changed.
export class TemplateRefusal extends Error {
  constructor(
    message: string,
    readonly code = "",
    readonly status = 0,
  ) {
    super(message);
  }
}

function answer<T>({
  data,
  error,
  response,
}: {
  data?: T;
  error?: { detail?: string | null; code?: string | null };
  response: Response;
}): T {
  if (!response.ok || data === undefined) {
    throw new TemplateRefusal(error?.detail ?? "", error?.code ?? "", response.status);
  }
  return data;
}

export function useTemplates(includeArchived = false) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("templates", includeArchived),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return answer(
        await client.GET("/v1/templates", {
          params: { header, query: { include_archived: includeArchived } },
          signal,
        }),
      ).items;
    },
  });
}

export function useTemplate(slug: string, version?: number) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("template", slug, version ?? null),
    enabled: Boolean(company.scope && slug),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return answer(
        await client.GET("/v1/templates/{template}", {
          params: { header, path: { template: slug }, query: version ? { version } : {} },
          signal,
        }),
      );
    },
  });
}

export function useTemplateActions() {
  const company = useCompany();
  const cache = useQueryClient();
  const changed = () => {
    void cache.invalidateQueries({ queryKey: company.key("templates") });
    void cache.invalidateQueries({ queryKey: company.key("template") });
  };
  const write = async <T>(promise: Promise<T>) => {
    const value = await promise;
    changed();
    return value;
  };
  const request = () => company.request();
  return {
    archive: (template: string) => {
      const { client, header } = request();
      return write(
        client
          .POST("/v1/templates/{template}/archive", {
            params: { header, path: { template } },
            body: {},
          })
          .then(answer),
      );
    },
    restore: (template: string) => {
      const { client, header } = request();
      return write(
        client
          .POST("/v1/templates/{template}/restore", {
            params: { header, path: { template } },
            body: {},
          })
          .then(answer),
      );
    },
    publish: (template: string, version: TemplateVersionInput) => {
      const { client, header } = request();
      return write(
        client
          .POST("/v1/templates/{template}/publish", {
            params: { header, path: { template } },
            body: { version },
          })
          .then(answer),
      );
    },
    saveTeam: ({ team_id, ...body }: S["TemplateSaveTeamInput"]) => {
      const { client, header } = request();
      return write(
        client
          .POST("/v1/teams/{team_id}/save-as-template", {
            params: { header, path: { team_id } },
            body,
          })
          .then(answer),
      );
    },
    exportFile: (template: string) => {
      const { client, header } = request();
      return client
        .GET("/v1/templates/{template}/export", { params: { header, path: { template } } })
        .then(answer);
    },
    previewHire: ({ template, ...body }: S["TemplateInstantiatePreviewInput"]) => {
      const { client, header } = request();
      return client
        .POST("/v1/templates/{template}/instantiate-preview", {
          params: { header, path: { template } },
          body,
        })
        .then(answer);
    },
    hire: async ({ template, ...body }: S["TemplateInstantiateInput"]) => {
      const { client, header } = request();
      const result = answer(
        await client.POST("/v1/templates/{template}/instantiate", {
          params: { header, path: { template } },
          body,
        }),
      );
      void cache.invalidateQueries({ queryKey: company.key("teams") });
      changed();
      return result;
    },
    previewImport: (file: TemplateFile) => {
      const { client, header } = request();
      return client
        .POST("/v1/template-imports/preview", { params: { header }, body: { file } })
        .then(answer);
    },
    importFile: (file: TemplateFile, preview_hash: string) => {
      const { client, header } = request();
      return write(
        client
          .POST("/v1/template-imports", { params: { header }, body: { file, preview_hash } })
          .then(answer),
      );
    },
  };
}
