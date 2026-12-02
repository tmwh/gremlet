import type { components } from "@gremlet/api-client";
import { useQuery } from "@tanstack/react-query";
import { periodStart } from "../../usage/usage-model";
import { result, type Team, useCompany } from "../queries";

type Schemas = components["schemas"];
type CompanyRequest = ReturnType<ReturnType<typeof useCompany>["request"]>;

const unavailable = (response: Response) => response.status === 403 || response.status === 404;

// Where the team last ran and what it used: the worker of the latest attempt of its most recent
// run that reached a worker, or its pinned worker before any did; and what the team used since
// `from`. Which credential a run pays with is a read of the scheduler's own decision, kept apart
// so that the header cannot describe a credential its next run would not meet.
async function readTeamStatus(
  { client, header }: CompanyRequest,
  team: Team,
  from: string,
  signal: AbortSignal,
) {
  const [runs, usage] = await Promise.all([
    client
      .GET("/v1/runs", { params: { header, query: { team_id: team.id, limit: 20 } }, signal })
      .then(result),
    client
      .GET("/v1/usage", {
        params: { header, query: { team_id: team.id, group_by: "team", from } },
        signal,
      })
      .then(result),
  ]);
  const placed = runs.items.find((run) => run.attempt > 0);
  let attempt: Schemas["RunAttempt"] | undefined;
  if (placed) {
    const response = await client.GET("/v1/issues/{issue}/session", {
      params: { header, path: { issue: placed.issue_id } },
      signal,
    });
    if (!unavailable(response.response)) {
      attempt = result(response)
        .runs.find((run) => run.id === placed.id)
        ?.attempts.at(-1);
    }
  }
  return {
    workerId: attempt?.worker_id ?? team.target_worker_id ?? null,
    ranThere: Boolean(attempt),
    usage: usage.items[0] ?? null,
  };
}

export function useTeamStatus(team: Team) {
  const company = useCompany();
  const from = periodStart("week").toISOString();
  return useQuery({
    queryKey: company.key("orchestration", "team-status", team.id, team.target_worker_id, from),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: ({ signal }) => readTeamStatus(company.request(), team, from, signal),
  });
}

// The credential the team's next run would use, the worker it would land on, and the reason it
// would wait with; null credential with a reason when nothing would serve it. It is the
// scheduler's own decision, so it cannot promise a run the scheduler refuses.
export function useTeamCredential(teamId: string) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("orchestration", "team-credential", teamId),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: ({ signal }) => {
      const { client, header } = company.request();
      return client
        .GET("/v1/teams/{team_id}/credential", {
          params: { header, path: { team_id: teamId } },
          signal,
        })
        .then(result);
    },
  });
}
