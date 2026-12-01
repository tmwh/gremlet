import type { components } from "@gremlet/api-client";
import { useQuery } from "@tanstack/react-query";
import type { Issue } from "../../use-issue-list";
import { result, useCompany } from "../queries";

type Schemas = components["schemas"];
type CompanyRequest = ReturnType<ReturnType<typeof useCompany>["request"]>;
export type QueueIssue = Pick<Issue, "id" | "key" | "title">;
export const queueLimit = 50;
export const waitIssueLimit = 10;

const unavailable = (response: Response) => response.status === 403 || response.status === 404;

async function readTeamQueue(
  { client, header }: CompanyRequest,
  teamId: string,
  signal: AbortSignal,
) {
  const [queue, recent] = await Promise.all([
    client
      .GET("/v1/teams/{team_id}/queue", {
        params: { header, path: { team_id: teamId }, query: { limit: queueLimit } },
        signal,
      })
      .then(result),
    client
      .GET("/v1/issues", {
        params: { header, query: { assignee_team_id: teamId, limit: 200 } },
        signal,
      })
      .then(result),
  ]);
  const visible = new Map(recent.items.map((issue) => [issue.id, issue]));
  const queueIds = new Set(queue.entries.map((entry) => entry.issue_id));
  if (queue.active_run) queueIds.add(queue.active_run.issue_id);
  const missing = [...queueIds].filter((id) => !visible.has(id));
  for (let offset = 0; offset < missing.length; offset += 8) {
    await Promise.all(
      missing.slice(offset, offset + 8).map(async (id) => {
        const response = await client.GET("/v1/issues/{issue}", {
          params: { header, path: { issue: id } },
          signal,
        });
        if (unavailable(response.response)) return;
        const issue = result(response);
        if (issue.id === id) visible.set(id, issue);
      }),
    );
  }
  const activeRun = queue.active_run;
  const activeIssue = activeRun && visible.get(activeRun.issue_id);
  return {
    now:
      activeRun && activeIssue
        ? {
            issue: activeIssue,
            state: activeRun.state,
            blockedReason: activeRun.blocked_reason,
          }
        : null,
    holds: queue.holds,
    entries: queue.entries.flatMap(({ issue_id, priority, triggers, waiting_since }) => {
      const issue = visible.get(issue_id);
      return issue ? [{ issue, priority, triggers, waitingSince: waiting_since }] : [];
    }),
    waitCandidates: recent.items
      .filter((issue) => !queueIds.has(issue.id))
      .slice(0, waitIssueLimit),
  };
}

export function useTeamQueue(teamId: string) {
  const company = useCompany();
  return useQuery({
    queryKey: company.key("orchestration", "team-queue", teamId, company.role),
    enabled: Boolean(company.scope),
    retry: false,
    queryFn: ({ signal }) => readTeamQueue(company.request(), teamId, signal),
  });
}

export function useTeamQueueWaits(teamId: string, candidates: QueueIssue[]) {
  const company = useCompany();
  const ids = candidates.map(({ id }) => id);
  return useQuery({
    queryKey: company.key("orchestration", "team-queue-waits", teamId, company.role, ids),
    enabled: Boolean(company.scope && ids.length),
    retry: false,
    queryFn: async ({ signal }) => {
      const { client, header } = company.request();
      const rows = await Promise.all(
        ids.map(async (id) => {
          const [waits, holds] = await Promise.all([
            client.GET("/v1/issues/{issue}/waits", {
              params: { header, path: { issue: id } },
              signal,
            }),
            client.GET("/v1/holds", {
              params: { header, query: { issue: id } },
              signal,
            }),
          ]);
          if (unavailable(waits.response) || unavailable(holds.response)) return null;
          const openWaits = result(waits)
            .items.filter((wait) => wait.issue_id === id && !wait.resolved_at)
            .map(({ id, kind, due_at }) => ({ id, kind, due_at }));
          const activeHolds: Schemas["Hold"][] = result(holds).items.filter(
            (hold) => hold.scope_type === "issue" && hold.scope_id === id && !hold.released_at,
          );
          return openWaits.length || activeHolds.length
            ? { id, waits: openWaits, holds: activeHolds }
            : null;
        }),
      );
      return rows.filter((row) => row !== null);
    },
  });
}
