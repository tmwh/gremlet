import { type components, createApiClient } from "@gremlet/api-client";
import {
  type QueryClient,
  type QueryKey,
  useMutation,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import { useContext } from "react";
import { ApiSessionContext } from "../api-session";
import { getInstanceUrl } from "../instance-config";
import { companyKey } from "./scope";

type Schemas = components["schemas"];
export type Project = Schemas["Project"];
export type Team = Schemas["Team"];
export type Agent = Schemas["Agent"];
export type ProjectCreateInput = Schemas["ProjectCreateInput"];
export type TeamCreateInput = Schemas["TeamCreateInput"];
export type TeamUpdateInput = Schemas["TeamUpdateInput"];
export type AgentAddInput = Schemas["AgentAddInput"];
export type AgentUpdateInput = Schemas["AgentUpdateInput"];

export function useCompany() {
  const instance = getInstanceUrl();
  const session = useContext(ApiSessionContext);
  const scope =
    instance && session?.origin === instance.origin ? companyKey(instance, session) : null;
  return {
    scope,
    role: scope ? session?.role : undefined,
    key: (...parts: readonly unknown[]) => [...(scope ?? ["company-unauthenticated"]), ...parts],
    request() {
      if (!session || getInstanceUrl()?.origin !== session.origin) {
        throw new Error("No active company session.");
      }
      return {
        client: createApiClient({ baseUrl: session.origin, credential: session.credential }),
        header: { "Gremlet-Organization": session.organizationId },
      };
    },
  };
}

export function result<T>({ data, response }: { data?: T; response: Response }): T {
  if (!response.ok || data === undefined) {
    throw new Error(`Company request failed (${response.status}).`);
  }
  return data;
}

export async function allPages<T>(
  read: (cursor?: string) => Promise<{ items: T[]; next_cursor?: string | null }>,
) {
  const items: T[] = [];
  let cursor: string | undefined;
  do {
    const page = await read(cursor);
    items.push(...page.items);
    cursor = page.next_cursor ?? undefined;
  } while (cursor);
  return items;
}

export function useProjects() {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("projects"),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: ({ signal }) => {
      const { client, header } = company.request();
      return allPages(async (cursor) =>
        result(
          await client.GET("/v1/projects", {
            params: { header, query: { cursor } },
            signal,
          }),
        ),
      );
    },
  });
}

export function useTeams(projectId?: string, includeArchived = false) {
  const company = useCompany();
  return useQuery({
    queryKey: includeArchived
      ? company.key("teams", projectId ?? null, "include-archived")
      : company.key("teams", projectId ?? null),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: ({ signal }) => {
      const { client, header } = company.request();
      return allPages(async (cursor) =>
        result(
          await client.GET("/v1/teams", {
            params: {
              header,
              query: {
                cursor,
                project_id: projectId,
                include_archived: includeArchived || undefined,
              },
            },
            signal,
          }),
        ),
      );
    },
  });
}

export function useOpenIssues(projectId: string) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("issues", "open", projectId),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: ({ signal }) => {
      const { client, header } = company.request();
      return allPages(async (cursor) =>
        result(
          await client.GET("/v1/issues", {
            params: {
              header,
              query: { cursor, project_id: projectId, status_type: "open", limit: 200 },
            },
            signal,
          }),
        ),
      );
    },
  });
}

export function useProject(projectId: string) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("project", projectId),
    enabled: Boolean(company.scope && projectId),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return result(
        await client.GET("/v1/projects/{project_id}", {
          params: { header, path: { project_id: projectId } },
          signal,
        }),
      );
    },
  });
}

export function useTeam(teamId: string) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("team", teamId),
    enabled: Boolean(company.scope && teamId),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return result(
        await client.GET("/v1/teams/{team_id}", {
          params: { header, path: { team_id: teamId } },
          signal,
        }),
      );
    },
  });
}

export function useRoster(teamId: string) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("roster", teamId),
    enabled: Boolean(company.scope && teamId),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return result(
        await client.GET("/v1/teams/{team_id}/agents", {
          params: { header, path: { team_id: teamId } },
          signal,
        }),
      ).items;
    },
  });
}

/// What Gremlet can judge about a model for the team's harness (AGT-6): the shape of a name,
/// the providers the organization's key serves, and, said plainly, the parts no credential
/// publishes. The roster shows it beside the model field instead of offering a list of its own.
export function useModelCatalogue(harness: Team["harness"]) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("model-catalogue", harness),
    enabled: Boolean(company.scope && harness),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      return result(
        await client.GET("/v1/harnesses/{harness}/models", {
          params: { header, path: { harness } },
          signal,
        }),
      );
    },
  });
}

function patch<T>(cache: QueryClient, key: QueryKey, update: (value: T) => T) {
  const previous = cache.getQueryData<T>(key);
  if (previous === undefined) return () => {};
  const optimistic = cache.setQueryData<T>(key, update(previous));
  return () => cache.setQueryData<T>(key, (value) => (value === optimistic ? previous : value));
}

export function useCreateProject() {
  const cache = useQueryClient();
  const company = useCompany();
  return useMutation({
    mutationKey: company.key("create-project"),
    mutationFn: async (body: ProjectCreateInput) => {
      const { client, header } = company.request();
      return result(await client.POST("/v1/projects", { params: { header }, body }));
    },
    onSuccess(project) {
      if (!cache.getQueryState(company.key("projects"))) return;
      cache.setQueryData<Project[]>(company.key("projects"), (projects) =>
        projects?.some((entry) => entry.id === project.id)
          ? projects
          : [...(projects ?? []), project],
      );
      cache.setQueryData(company.key("project", project.id), project);
      void cache.invalidateQueries({ queryKey: company.key("projects") });
    },
  });
}

// Throws the platform's reason as the error's message, or an empty message when it gave none.
export function useCreateTeam() {
  const cache = useQueryClient();
  const company = useCompany();
  return useMutation({
    mutationKey: company.key("create-team"),
    mutationFn: async (body: TeamCreateInput) => {
      const { client, header } = company.request();
      const { data, error } = await client.POST("/v1/teams", { params: { header }, body });
      if (!data) throw new Error(error?.detail ?? "");
      return data;
    },
    onSuccess(team) {
      cache.setQueryData(company.key("team", team.id), team);
      void cache.invalidateQueries({ queryKey: company.key("teams") });
    },
  });
}

export function useArchivedTeams(projectId: string) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("teams", projectId, "archived"),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const teams = await allPages(async (cursor) =>
        result(
          await client.GET("/v1/teams", {
            params: { header, query: { cursor, project_id: projectId, include_archived: true } },
            signal,
          }),
        ),
      );
      return teams.filter((team) => team.archived_at);
    },
  });
}

// Both throw the platform's reason as the error's message, or an empty message when it gave none.
export function useMoveTeam(teamId: string) {
  const cache = useQueryClient();
  const company = useCompany();
  return useMutation({
    mutationKey: company.key("move-team", teamId),
    mutationFn: async (body: { parent_team_id?: string; reports_to_member_id?: string }) => {
      const { client, header } = company.request();
      const { data, error } = await client.POST("/v1/teams/{team_id}/move", {
        params: { header, path: { team_id: teamId } },
        body,
      });
      if (!data) throw new Error(error?.detail ?? "");
      return data;
    },
    onSuccess(team) {
      cache.setQueryData(company.key("team", team.id), team);
      void cache.invalidateQueries({ queryKey: company.key("teams") });
    },
  });
}

export function useArchiveTeam(teamId: string) {
  const cache = useQueryClient();
  const company = useCompany();
  return useMutation({
    mutationKey: company.key("archive-team", teamId),
    mutationFn: async () => {
      const { client, header } = company.request();
      const { data, error } = await client.POST("/v1/teams/{team_id}/archive", {
        params: { header, path: { team_id: teamId } },
        body: {},
      });
      if (!data) throw new Error(error?.detail ?? "");
      return data;
    },
    onSuccess(team) {
      cache.setQueryData(company.key("team", team.id), team);
      void cache.invalidateQueries({ queryKey: company.key("teams") });
    },
  });
}

export function useUpdateTeam(teamId: string) {
  const cache = useQueryClient();
  const company = useCompany();
  const detail = company.key("team", teamId);
  const lists = company.key("teams");
  return useMutation({
    mutationKey: company.key("update-team", teamId),
    mutationFn: async (body: Omit<TeamUpdateInput, "team_id">) => {
      const { client, header } = company.request();
      return result(
        await client.POST("/v1/teams/{team_id}/update", {
          params: { header, path: { team_id: teamId } },
          body,
        }),
      );
    },
    async onMutate(body) {
      await Promise.all([
        cache.cancelQueries({ queryKey: detail }),
        cache.cancelQueries({ queryKey: lists }),
      ]);
      const update = (team: Team): Team => ({
        ...team,
        name: body.name ?? team.name,
        purpose: body.purpose ?? team.purpose,
        harness: body.harness ?? team.harness,
        disciplines: body.disciplines ?? team.disciplines,
        instructions: body.instructions ?? team.instructions,
        repo_access: body.repo_access ?? team.repo_access,
        repositories: body.repositories ? toRepositoryLevels(body.repositories) : team.repositories,
        visibility: body.visibility ?? team.visibility,
        responsible_member_id: body.responsible_member_id ?? team.responsible_member_id,
        grants: body.grants ?? team.grants,
        settings: body.settings ?? team.settings,
        harness_version_pin:
          body.harness_version_pin === undefined
            ? team.harness_version_pin
            : body.harness_version_pin,
        target_pool: body.target_worker_id
          ? null
          : body.target_pool === undefined
            ? team.target_pool
            : body.target_pool,
        target_worker_id: body.target_pool
          ? null
          : body.target_worker_id === undefined
            ? team.target_worker_id
            : body.target_worker_id,
      });
      const rollbacks = cache
        .getQueriesData<Team[]>({ queryKey: lists })
        .map(([key]) =>
          patch<Team[]>(cache, key, (teams) =>
            teams.map((team) => (team.id === teamId ? update(team) : team)),
          ),
        );
      rollbacks.push(patch<Team>(cache, detail, update));
      return () => {
        for (const rollback of rollbacks) rollback();
      };
    },
    onError(_error, _body, rollback) {
      rollback?.();
    },
    onSuccess(team) {
      cache.setQueryData<Team>(detail, (current) => current && team);
      cache.setQueriesData<Team[]>({ queryKey: lists }, (teams) =>
        teams?.map((entry) => (entry.id === team.id ? team : entry)),
      );
    },
    onSettled() {
      void cache.invalidateQueries({ queryKey: detail });
      void cache.invalidateQueries({ queryKey: lists });
    },
  });
}

/// The per-repository levels a page just sent, as the team reports them: by repository id.
function toRepositoryLevels(
  rows: { repository_id: string; repo_access: Team["repo_access"] }[] | null,
): Team["repositories"] {
  return Object.fromEntries((rows ?? []).map((row) => [row.repository_id, row.repo_access]));
}

function useRosterMutation<Input>(
  teamId: string,
  write: (
    api: ReturnType<ReturnType<typeof useCompany>["request"]>,
    input: Input,
  ) => Promise<Agent>,
  optimistic?: (roster: Agent[], input: Input) => Agent[],
) {
  const cache = useQueryClient();
  const company = useCompany();
  const rosterKey = company.key("roster", teamId);
  return useMutation({
    mutationKey: company.key("write-roster", teamId),
    mutationFn: (input: Input) => write(company.request(), input),
    async onMutate(input) {
      if (!optimistic) return;
      await cache.cancelQueries({ queryKey: rosterKey });
      return patch<Agent[]>(cache, rosterKey, (roster) => optimistic(roster, input));
    },
    onError(_error, _input, rollback) {
      rollback?.();
    },
    onSuccess(agent) {
      cache.setQueryData<Agent[]>(rosterKey, (roster) => {
        if (!roster) return roster;
        const without = roster.filter((entry) => entry.id !== agent.id);
        if (!agent.archived_at) without.push(agent);
        return without.sort((a, b) => a.position - b.position || a.id.localeCompare(b.id));
      });
    },
    onSettled() {
      void cache.invalidateQueries({ queryKey: rosterKey });
      void cache.invalidateQueries({ queryKey: company.key("team", teamId) });
      void cache.invalidateQueries({ queryKey: company.key("teams") });
    },
  });
}

export function useAddAgent(teamId: string) {
  return useRosterMutation(
    teamId,
    async ({ client, header }, body: Omit<AgentAddInput, "team_id">) =>
      result(
        await client.POST("/v1/teams/{team_id}/agents", {
          params: { header, path: { team_id: teamId } },
          body,
        }),
      ),
  );
}

export function useUpdateAgent(teamId: string) {
  return useRosterMutation(
    teamId,
    async (
      { client, header },
      { agentId, ...body }: Omit<AgentUpdateInput, "agent_id"> & { agentId: string },
    ) =>
      result(
        await client.POST("/v1/agents/{agent_id}/update", {
          params: { header, path: { agent_id: agentId } },
          body,
        }),
      ),
    (
      roster,
      { agentId, name, role_description, instructions, position, repositories, ...options },
    ) =>
      roster.map((agent) =>
        agent.id === agentId
          ? {
              ...agent,
              ...options,
              name: name ?? agent.name,
              role_description: role_description ?? agent.role_description,
              instructions: instructions ?? agent.instructions,
              repositories: repositories ? toRepositoryLevels(repositories) : agent.repositories,
              position: position ?? agent.position,
            }
          : agent,
      ),
  );
}

export function useArchiveAgent(teamId: string) {
  return useRosterMutation(teamId, async ({ client, header }, agentId: string) =>
    result(
      await client.POST("/v1/agents/{agent_id}/archive", {
        params: { header, path: { agent_id: agentId } },
        body: {},
      }),
    ),
  );
}

// What each harness offers the platform (AGT-23): the facts a control has to follow instead of
// assuming, such as whether a team may set when its harness compacts the conversation.
export function useHarnesses() {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("harnesses"),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: ({ signal }) => {
      const { client, header } = company.request();
      return client.GET("/v1/harnesses", { params: { header }, signal }).then(result);
    },
  });
}
