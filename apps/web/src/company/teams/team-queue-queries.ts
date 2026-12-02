import type { components } from "@gremlet/api-client";
import { useQuery } from "@tanstack/react-query";
import { statuses } from "../../issues/list-status";
import type { Issue } from "../../use-issue-list";
import { result, useCompany } from "../queries";

type Schemas = components["schemas"];
type CompanyRequest = ReturnType<ReturnType<typeof useCompany>["request"]>;
export type QueueIssue = Pick<Issue, "id" | "key" | "title" | "status">;
export type EndedRun = Schemas["Run"] & { issue: QueueIssue };
export const queueLimit = 50;
export const recentLimit = 200;
export const runLimit = 100;

const unavailable = (response: Response) => response.status === 403 || response.status === 404;

async function readTeamQueue(
  { client, header }: CompanyRequest,
  teamId: string,
  signal: AbortSignal,
) {
  const [queue, recent, waits, holds, runs] = await Promise.all([
    client
      .GET("/v1/teams/{team_id}/queue", {
        params: { header, path: { team_id: teamId }, query: { limit: queueLimit } },
        signal,
      })
      .then(result),
    client
      .GET("/v1/issues", {
        params: { header, query: { assignee_team_id: teamId, limit: recentLimit } },
        signal,
      })
      .then(result),
    client
      .GET("/v1/teams/{team_id}/waits", {
        params: { header, path: { team_id: teamId } },
        signal,
      })
      .then(result),
    client.GET("/v1/holds", { params: { header, query: { limit: 100 } }, signal }).then(result),
    client
      .GET("/v1/runs", {
        params: { header, query: { team_id: teamId, limit: runLimit } },
        signal,
      })
      .then(result),
  ]);
  const ended = runs.items.filter((run) => run.state === "ended");
  const visible = new Map(recent.items.map((issue) => [issue.id, issue]));
  const queueIds = new Set(queue.entries.map((entry) => entry.issue_id));
  if (queue.active_run) queueIds.add(queue.active_run.issue_id);
  const openWaits = waits.items.filter((wait) => !wait.resolved_at && !queueIds.has(wait.issue_id));
  const missing = [
    ...new Set([
      ...queueIds,
      ...openWaits.map((wait) => wait.issue_id),
      ...ended.map((run) => run.issue_id),
    ]),
  ].filter((id) => !visible.has(id));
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
  const waiting = new Map<
    string,
    { issue: QueueIssue; waits: Schemas["Wait"][]; holds: Schemas["Hold"][] }
  >();
  const waitingRow = (id: string) => {
    const issue = visible.get(id);
    if (!issue || queueIds.has(id)) return;
    let row = waiting.get(id);
    if (!row) {
      row = { issue, waits: [], holds: [] };
      waiting.set(id, row);
    }
    return row;
  };
  for (const wait of openWaits) waitingRow(wait.issue_id)?.waits.push(wait);
  for (const hold of holds.items) {
    if (hold.scope_type === "issue" && !hold.released_at)
      waitingRow(hold.scope_id)?.holds.push(hold);
  }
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
    waiting: [...waiting.values()],
    byStatus: statuses.flatMap((status) => {
      const issues = recent.items.filter((issue) => issue.status === status);
      return issues.length ? [{ status, issues }] : [];
    }),
    ended: ended.flatMap((run): EndedRun[] => {
      const issue = visible.get(run.issue_id);
      return issue ? [{ ...run, issue }] : [];
    }),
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
