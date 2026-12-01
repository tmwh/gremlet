import { useQuery, useQueryClient } from "@tanstack/react-query";
import { type Team, useCompany } from "../queries";

// Team templates (WP-24), typed by hand from the platform's template operations until the
// generated client carries them; the request goes through the same authenticated client.

export type Harness = Team["harness"];
export type RepoAccess = Team["repo_access"];
export type TemplateSource = "builtin" | "imported" | "authored";
export type ChildProject = "inherit" | "own";

export type TemplateAgent = {
  name: string;
  handle?: string | null;
  role_description?: string | null;
  instructions?: string | null;
  model?: string | null;
  effort?: string | null;
  tools?: string[] | null;
  repo_access?: RepoAccess | null;
};
export type TemplateRule = {
  key: string;
  description: string;
  load_mode: string;
  enabled?: boolean;
  body?: string;
};
export type TemplateNode = {
  name: string;
  slug?: string;
  purpose?: string;
  harness: Harness;
  harness_version_pin?: string;
  disciplines?: string[];
  instructions?: string;
  repo_access?: RepoAccess;
  target_pool?: string;
  grants?: { capability: string; scope: string }[];
  lead: TemplateAgent;
  roster?: TemplateAgent[];
  rules?: TemplateRule[];
};
export type TemplateProject = { name: string; key: string; instructions?: string };
export type TemplateChild = {
  key: string;
  template: string;
  version: number;
  min_standing: number;
  max_total: number;
  project?: ChildProject;
};
export type ChildEntry = Required<TemplateChild> & { latest_version: number };
export type TemplateVersionInfo = {
  version: number;
  note: string;
  published_at?: string | null;
  published_by_member_id?: string | null;
  team_ids: string[];
};
export type Template = {
  slug: string;
  name: string;
  description: string;
  source: TemplateSource;
  current_version: number;
  versions: TemplateVersionInfo[];
  created_at?: string | null;
  updated_at?: string | null;
  archived_at?: string | null;
};
export type TemplateVersion = {
  version: number;
  note: string;
  node: TemplateNode;
  project?: TemplateProject | null;
  children: ChildEntry[];
};
export type TemplateDetail = Template & { version: TemplateVersion };
export type TemplateVersionInput = {
  node: TemplateNode;
  project?: TemplateProject;
  children?: TemplateChild[];
  note?: string;
};
export type AppliedDefault = { path: string; field: string; value: unknown; reason: string };
export type PreviewAgent = {
  kind: "lead" | "subagent";
  name: string;
  handle?: string;
  role_description?: string;
  model?: string | null;
  effort?: string | null;
};
export type PreviewTeam = {
  path: string;
  parent_path?: string | null;
  template: string;
  version: number;
  child_key?: string | null;
  name: string;
  slug: string;
  key: string;
  project: { id?: string | null; key: string; name: string; new: boolean };
  harness: Harness;
  repo_access: RepoAccess;
  target_worker_id?: string | null;
  target_pool?: string | null;
  responsible_member_id: string;
  reports_to_member_id?: string | null;
  parent_team_id?: string | null;
  grants: { capability: string; scope: string }[];
  agents: PreviewAgent[];
  rules: string[];
  children: TemplateChild[];
};
export type InstantiatePreview = {
  hash: string;
  template: string;
  version: number;
  teams: PreviewTeam[];
  projects: TemplateProject[];
  defaults: AppliedDefault[];
};
export type Placement = {
  template: string;
  version?: number;
  project_id: string;
  parent_team_id?: string;
  reports_to_member_id?: string;
  name?: string;
};
export type TemplateFile = {
  format: number;
  root: { template: string; version: number };
  templates: {
    slug: string;
    name: string;
    description?: string;
    versions: (TemplateVersionInput & { version: number })[];
  }[];
};
export type PreviewNode = {
  path: string;
  parent_path?: string | null;
  template: string;
  version: number;
  child_key?: string | null;
  min_standing?: number | null;
  max_total?: number | null;
  project?: TemplateProject | null;
  name: string;
  harness: Harness;
  repo_access?: RepoAccess | null;
  target_pool?: string | null;
  grants: { capability: string; scope: string }[];
  agents: PreviewAgent[];
  rules: string[];
};
export type ImportPreview = {
  hash: string;
  root: { template: string; version: number };
  versions: { template: string; version: number; action: "add" | "skip" }[];
  conflicts: { template: string; version: number; reason: string }[];
  tree: PreviewNode[];
  defaults: AppliedDefault[];
};

type Init = {
  params: { header: Record<string, string>; path?: Record<string, string>; query?: object };
  body?: unknown;
};
type Answer = { data?: unknown; error?: { detail?: string; code?: string }; response: Response };
type Raw = {
  GET: (path: string, init: Init) => Promise<Answer>;
  POST: (path: string, init: Init) => Promise<Answer>;
};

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

function useCall() {
  const company = useCompany();
  return async <T>(
    method: "GET" | "POST",
    path: string,
    {
      template,
      team,
      query,
      body,
    }: { template?: string; team?: string; query?: object; body?: unknown },
  ) => {
    const { client, header } = company.request();
    const raw = client as unknown as Raw;
    const { data, error, response } = await raw[method](path, {
      params: {
        header,
        path: { ...(template && { template }), ...(team && { team_id: team }) },
        query,
      },
      body,
    });
    if (!response.ok || data === undefined) {
      throw new TemplateRefusal(error?.detail ?? "", error?.code ?? "", response.status);
    }
    return data as T;
  };
}

export function useTemplates(includeArchived = false) {
  const company = useCompany();
  const call = useCall();
  return useQuery({
    queryKey: company.key("templates", includeArchived),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async () =>
      (
        await call<{ items: Template[] }>("GET", "/v1/templates", {
          query: { include_archived: includeArchived },
        })
      ).items,
  });
}

export function useTemplate(slug: string, version?: number) {
  const company = useCompany();
  const call = useCall();
  return useQuery({
    queryKey: company.key("template", slug, version ?? null),
    enabled: Boolean(company.scope && slug),
    retry: false,
    queryFn: () =>
      call<TemplateDetail>("GET", "/v1/templates/{template}", {
        template: slug,
        query: version ? { version } : undefined,
      }),
  });
}

export function useTemplateActions() {
  const company = useCompany();
  const cache = useQueryClient();
  const call = useCall();
  const changed = () => {
    void cache.invalidateQueries({ queryKey: company.key("templates") });
    void cache.invalidateQueries({ queryKey: company.key("template") });
  };
  const write = async <T>(promise: Promise<T>) => {
    const value = await promise;
    changed();
    return value;
  };
  return {
    archive: (slug: string) =>
      write(
        call<TemplateDetail>("POST", "/v1/templates/{template}/archive", {
          template: slug,
          body: {},
        }),
      ),
    restore: (slug: string) =>
      write(
        call<TemplateDetail>("POST", "/v1/templates/{template}/restore", {
          template: slug,
          body: {},
        }),
      ),
    publish: (slug: string, version: TemplateVersionInput) =>
      write(
        call<TemplateDetail>("POST", "/v1/templates/{template}/publish", {
          template: slug,
          body: { version },
        }),
      ),
    saveTeam: (
      teamId: string,
      body: { template: string; name?: string; description?: string; note?: string },
    ) =>
      write(
        call<TemplateDetail>("POST", "/v1/teams/{team_id}/save-as-template", {
          team: teamId,
          body,
        }),
      ),
    exportFile: (slug: string) =>
      call<{ file_name: string; file: TemplateFile }>("GET", "/v1/templates/{template}/export", {
        template: slug,
      }),
    previewHire: ({ template, ...body }: Placement) =>
      call<InstantiatePreview>("POST", "/v1/templates/{template}/instantiate-preview", {
        template,
        body,
      }),
    hire: async ({ template, ...body }: Placement & { preview_hash: string }) => {
      const result = await call<{ teams: Team[] }>("POST", "/v1/templates/{template}/instantiate", {
        template,
        body,
      });
      void cache.invalidateQueries({ queryKey: company.key("teams") });
      changed();
      return result;
    },
    previewImport: (file: TemplateFile) =>
      call<ImportPreview>("POST", "/v1/template-imports/preview", { body: { file } }),
    importFile: (file: TemplateFile, previewHash: string) =>
      write(
        call<{ templates: Template[] }>("POST", "/v1/template-imports", {
          body: { file, preview_hash: previewHash },
        }),
      ),
  };
}
