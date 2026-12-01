import { useQuery } from "@tanstack/react-query";
import { result, useCompany, useProjects, useTeams } from "../company/queries";
import { useWorkers } from "../company/workspace/queries";
import { useAllWorkerLogins, useOrganizationKeys } from "../workers/login-queries";
import { checklistSteps } from "./checklist-model";

function useAssignedIssue() {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("checklist", "issue"),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const page = result(
        await client.GET("/v1/issues", { params: { header, query: {} }, signal }),
      );
      return page.items.some((issue) => issue.assignee_team_id);
    },
  });
}

/** Where an instance stands on the way to its first working team, read from what exists. */
export function useChecklist() {
  const company = useCompany();
  const workers = useWorkers(15_000);
  const logins = useAllWorkerLogins();
  const keys = useOrganizationKeys();
  const projects = useProjects();
  const teams = useTeams();
  const issue = useAssignedIssue();
  const queries = [workers, logins, keys, projects, teams, issue];
  const loaded = queries.every((query) => !query.isPending);
  const { steps, complete } = checklistSteps({
    workerOnline:
      workers.data?.some((worker) => worker.status === "online" && !worker.revoked_at) ?? false,
    harnessReady:
      (logins.data?.some((login) => login.state === "signed_in") ?? false) ||
      (keys.data?.length ?? 0) > 0,
    repository: projects.data?.some((project) => project.repositories.length > 0) ?? false,
    team: (teams.data?.length ?? 0) > 0,
    issue: issue.data ?? false,
  });
  return {
    steps,
    complete,
    loaded,
    applies: company.role === "owner" || company.role === "admin",
  };
}
