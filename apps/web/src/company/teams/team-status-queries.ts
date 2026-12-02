import type { components } from "@gremlet/api-client";
import { useQuery } from "@tanstack/react-query";
import { periodStart } from "../../usage/usage-model";
import { result, type Team, useCompany } from "../queries";

type Schemas = components["schemas"];
type CompanyRequest = ReturnType<ReturnType<typeof useCompany>["request"]>;

export type TeamCredential =
  | { kind: "login"; login: Schemas["WorkerLogin"] }
  | { kind: "key"; key: Schemas["OrganizationKey"] | undefined }
  | { kind: "hidden" }
  | { kind: "none" };

const unavailable = (response: Response) => response.status === 403 || response.status === 404;

// Where the team last ran and what paid for it: the worker and credential of the latest attempt
// of its most recent run that reached a worker, or its pinned worker before any did; and what
// the team used since `from`.
async function readTeamStatus(
  { client, header }: CompanyRequest,
  team: Team,
  from: string,
  admin: boolean,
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
  let credential: TeamCredential = { kind: "none" };
  if (attempt?.account_id) {
    const accountId = attempt.account_id;
    const logins = result(
      await client.GET("/v1/workers/logins", {
        params: { header, query: { worker_id: attempt.worker_id } },
        signal,
        cache: "no-store",
      }),
    );
    const login = logins.items.find((entry) => entry.id === accountId);
    credential = login ? { kind: "login", login } : { kind: "hidden" };
  } else if (attempt?.organization_key_id) {
    const keyId = attempt.organization_key_id;
    const keys = admin
      ? result(await client.GET("/v1/organization/keys", { params: { header }, signal })).items
      : [];
    credential = { kind: "key", key: keys.find((key) => key.id === keyId) };
  } else if (attempt) {
    credential = { kind: "hidden" };
  }
  return {
    workerId: attempt?.worker_id ?? team.target_worker_id ?? null,
    ranThere: Boolean(attempt),
    credential,
    usage: usage.items[0] ?? null,
  };
}

export function useTeamStatus(team: Team) {
  const company = useCompany();
  const admin = company.role === "owner" || company.role === "admin";
  const from = periodStart("week").toISOString();
  return useQuery({
    queryKey: company.key(
      "orchestration",
      "team-status",
      team.id,
      team.target_worker_id,
      from,
      company.role,
    ),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: ({ signal }) => readTeamStatus(company.request(), team, from, admin, signal),
  });
}
