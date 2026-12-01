import type { components } from "@gremlet/api-client";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { type Team, useCompany } from "../queries";

// Team templates (WP-24). Each type carries the name and shape of the platform's schema of the
// same name, so they become the generated client's types once it carries them; the request goes
// through the same authenticated client.

export type Harness = Team["harness"];
export type RepoAccess = Team["repo_access"];
export type TemplateSource = "builtin" | "imported" | "authored";
export type ChildProject = "inherit" | "own";
export type AgentKind = "lead" | "subagent";
export type LoadMode = "always" | "index" | "trigger";

export type TeamGrant = { capability: string; scope: string };
export type AgentSpec = {
  name: string;
  avatar_seed?: string | null;
  handle?: string | null;
  role_description?: string | null;
  instructions?: string | null;
  model?: string | null;
  effort?: string | null;
  tools?: string[] | null;
  repo_access?: RepoAccess | null;
};
export type TemplateSelector = {
  disciplines?: string[] | null;
  labels?: string[] | null;
  paths?: string[] | null;
  roles?: string[] | null;
};
export type TemplateRule = {
  key: string;
  description: string;
  load_mode: LoadMode;
  enabled: boolean;
  body: string;
  selector: TemplateSelector;
};
export type TemplateNode = {
  name: string;
  slug?: string | null;
  purpose?: string | null;
  harness: Harness;
  harness_version_pin?: string | null;
  disciplines?: string[];
  instructions?: string | null;
  repo_access?: RepoAccess | null;
  target_pool?: string | null;
  grants?: TeamGrant[] | null;
  lead: AgentSpec;
  roster?: AgentSpec[];
  rules?: TemplateRule[];
};
export type TemplateProject = { name: string; key: string; instructions?: string | null };
export type TemplateChild = {
  key: string;
  template: string;
  version: number;
  min_standing: number;
  max_total: number;
  project: ChildProject;
};
export type ChildEntry = TemplateChild & { latest_version: number };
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
export type TemplatePage = { items: Template[] };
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
  project?: TemplateProject | null;
  children?: TemplateChild[];
  note?: string;
};
export type AppliedDefault = { path: string; field: string; value: unknown; reason: string };
export type PreviewAgent = {
  kind: AgentKind;
  name: string;
  handle: string;
  role_description: string;
  model?: string | null;
  effort?: string | null;
};
export type PreviewProject = { id?: string | null; key: string; name: string; new: boolean };
export type PreviewTeam = {
  path: string;
  parent_path?: string | null;
  template: string;
  version: number;
  child_key?: string | null;
  name: string;
  slug: string;
  key: string;
  project: PreviewProject;
  harness: Harness;
  repo_access: RepoAccess;
  target_worker_id?: string | null;
  target_pool?: string | null;
  responsible_member_id: string;
  reports_to_member_id?: string | null;
  parent_team_id?: string | null;
  grants: TeamGrant[];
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
export type TemplateInstantiatePreviewInput = {
  template: string;
  version?: number | null;
  project_id?: string | null;
  parent_team_id?: string | null;
  reports_to_member_id?: string | null;
  responsible_member_id?: string | null;
  name?: string | null;
  slug?: string | null;
  target_pool?: string | null;
  target_worker_id?: string | null;
};
export type TemplateInstantiateInput = TemplateInstantiatePreviewInput & { preview_hash: string };
export type TemplateInstantiation = {
  teams: Team[];
  projects: components["schemas"]["Project"][];
  preview: InstantiatePreview;
};
export type TemplateSaveTeamInput = {
  team_id: string;
  template: string;
  name?: string | null;
  description?: string | null;
  note?: string | null;
};
export type TemplateRef = { template: string; version: number };
export type FileVersion = TemplateVersionInput & { version: number };
export type FileTemplate = {
  slug: string;
  name: string;
  description: string;
  versions: FileVersion[];
};
export type TemplateFile = { format: number; root: TemplateRef; templates: FileTemplate[] };
export type ExportedTemplate = { file_name: string; file: TemplateFile };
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
  grants: TeamGrant[];
  agents: PreviewAgent[];
  rules: string[];
};
export type ImportVersion = { template: string; version: number; action: "add" | "skip" };
export type ImportConflict = { template: string; version: number; reason: string };
export type ImportPreview = {
  hash: string;
  root: TemplateRef;
  versions: ImportVersion[];
  conflicts: ImportConflict[];
  tree: PreviewNode[];
  defaults: AppliedDefault[];
};
export type TemplateImport = { templates: Template[]; preview: ImportPreview };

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
    saveTeam: ({ team_id, ...body }: TemplateSaveTeamInput) =>
      write(
        call<TemplateDetail>("POST", "/v1/teams/{team_id}/save-as-template", {
          team: team_id,
          body,
        }),
      ),
    exportFile: (slug: string) =>
      call<ExportedTemplate>("GET", "/v1/templates/{template}/export", {
        template: slug,
      }),
    previewHire: ({ template, ...body }: TemplateInstantiatePreviewInput) =>
      call<InstantiatePreview>("POST", "/v1/templates/{template}/instantiate-preview", {
        template,
        body,
      }),
    hire: async ({ template, ...body }: TemplateInstantiateInput) => {
      const result = await call<TemplateInstantiation>(
        "POST",
        "/v1/templates/{template}/instantiate",
        {
          template,
          body,
        },
      );
      void cache.invalidateQueries({ queryKey: company.key("teams") });
      changed();
      return result;
    },
    previewImport: (file: TemplateFile) =>
      call<ImportPreview>("POST", "/v1/template-imports/preview", { body: { file } }),
    importFile: (file: TemplateFile, previewHash: string) =>
      write(
        call<TemplateImport>("POST", "/v1/template-imports", {
          body: { file, preview_hash: previewHash },
        }),
      ),
  };
}
