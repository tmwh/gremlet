// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { ApiSessionContext } from "../../api-session";
import type { Team } from "../queries";
import { TeamQueue } from "./team-queue";

const team = { id: "tem_delivery" } as Team;
const timestamp = "2026-12-01T05:00:00Z";
const active = {
  id: "iss_active",
  key: "OPS-4",
  title: "Revise procurement plan",
  status: "in_progress",
};
const newer = { id: "iss_newer", key: "OPS-3", title: "Send new briefing", status: "todo" };
const older = { id: "iss_older", key: "OPS-2", title: "Send older briefing", status: "todo" };
const waiting = { id: "iss_waiting", key: "OPS-1", title: "Get supplier quote", status: "blocked" };
const hidden = {
  id: "iss_hidden",
  key: "PRIVATE-27",
  title: "Private fixture title",
  status: "todo",
};
const hold = (scope_type: string, scope_id: string, reason: string, note?: string) => ({
  id: `hold_${scope_type}`,
  scope_type,
  scope_id,
  reason,
  note,
});
const entry = (issue: typeof active, position: number) => ({
  issue_id: issue.id,
  issue_key: "RAW-STALE-KEY",
  position,
  priority: "high",
  triggers: ["comment", "timer"],
  waiting_since: timestamp,
});
const run = (issue: typeof active) => ({
  issue_id: issue.id,
  issue_key: issue.key,
  state: "queued",
  blocked_reason: "worker_offline",
});

async function showQueue(fetcher: (url: URL) => Response) {
  const fetch = vi.fn(async (input: Request) => fetcher(new URL(input.url)));
  vi.stubGlobal("fetch", fetch);
  const root = createRootRoute();
  const queueRoute = createRoute({
    getParentRoute: () => root,
    path: "/queue",
    component: () => <TeamQueue team={team} />,
  });
  const issuesRoute = createRoute({ getParentRoute: () => root, path: "/issues" });
  const router = createRouter({
    routeTree: root.addChildren([queueRoute, issuesRoute]),
    history: createMemoryHistory({ initialEntries: ["/queue"] }),
  });
  await router.load();
  render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: {} } })}>
      <QueryClientProvider client={new QueryClient()}>
        <ApiSessionContext.Provider
          value={{
            origin: window.location.origin,
            organizationId: "org_test",
            memberId: "mem_test",
            credential: { kind: "cookie" },
          }}
        >
          <RouterProvider router={router} />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
  return fetch;
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

test("US-25.5 keeps authoritative order, omits inaccessible rows and shows real run, hold and wait data", async () => {
  const fetch = await showQueue(({ pathname, searchParams }) => {
    switch (pathname) {
      case `/v1/teams/${team.id}/queue`:
        return Response.json({
          active_run: run(active),
          entries: [
            entry(older, 1),
            { ...entry(hidden, 2), issue_key: hidden.key },
            entry(newer, 3),
          ],
          holds: [
            hold("team", team.id, "paused", "Until handoff"),
            hold("project", "prj_ops", "stopped"),
            hold("organization", "org_test", "stopped"),
          ],
        });
      case "/v1/issues":
        expect(searchParams.get("assignee_team_id")).toBe(team.id);
        return Response.json({ items: [newer, active, waiting], next_cursor: "older" });
      case `/v1/issues/${older.id}`:
        return Response.json(older);
      case `/v1/issues/${hidden.id}`:
        return Response.json({ detail: hidden.title }, { status: 404 });
      case `/v1/teams/${team.id}/waits`:
        return Response.json({
          items: [
            { id: "wait_1", issue_id: waiting.id, issue_key: waiting.key, kind: "issue" },
            { id: "wait_2", issue_id: waiting.id, kind: "command", resolved_at: timestamp },
          ],
        });
      case "/v1/holds":
        expect(searchParams.get("issue")).toBeNull();
        return Response.json({
          items: [hold("issue", waiting.id, "no_progress"), hold("issue", hidden.id, "paused")],
        });
      case "/v1/runs":
        expect(searchParams.get("team_id")).toBe(team.id);
        return Response.json({
          items: [
            {
              id: "run_2",
              issue_id: waiting.id,
              state: "ended",
              outcome: "needs_you",
              note: "Approve the supplier quote",
              outcome_detail: null,
              started_at: "2026-12-01T04:57:50Z",
              ended_at: timestamp,
              compactions: 0,
            },
            {
              id: "run_1",
              issue_id: older.id,
              state: "ended",
              outcome: "failed",
              note: null,
              outcome_detail: "The harness exited with status 1",
              started_at: "2026-12-01T04:55:00Z",
              ended_at: timestamp,
              compactions: 1,
            },
            { id: "run_3", issue_id: newer.id, state: "running", outcome: null },
          ],
        });
      default:
        throw new Error(`Unexpected API path ${pathname}`);
    }
  });
  const now = within(await screen.findByRole("region", { name: "Now" }));
  expect(now.getByRole("link").getAttribute("href")).toBe("/issues?issue=OPS-4");
  expect(now.getByText("Worker offline")).toBeTruthy();
  expect(now.getByText("Team: Paused · Until handoff")).toBeTruthy();
  expect(now.getByText("Project: Stopped")).toBeTruthy();
  expect(now.getByText("Organization: Stopped")).toBeTruthy();

  const queue = within(screen.getByRole("region", { name: "Up next" }));
  expect(queue.getAllByRole("link").map((link) => link.getAttribute("href"))).toEqual([
    "/issues?issue=OPS-2",
    "/issues?issue=OPS-3",
  ]);
  expect(queue.getAllByText("High")).toHaveLength(2);
  expect(queue.getAllByText(/Oldest trigger:/)).toHaveLength(2);
  expect(queue.getAllByText("Pending triggers: Comment and Timer")).toHaveLength(2);
  expect(queue.getByText("2.")).toBeTruthy();
  expect(queue.queryByText("3.")).toBeNull();
  expect(screen.queryByText("RAW-STALE-KEY")).toBeNull();
  expect(screen.queryByText(hidden.key)).toBeNull();
  expect(screen.queryByText(hidden.title)).toBeNull();

  const others = within(screen.getByRole("region", { name: "Not holding the team" }));
  expect(await others.findByText("Waiting for: Another issue")).toBeTruthy();
  expect(others.getByText("Issue: No progress")).toBeTruthy();
  expect(others.queryByText("Issue: Paused")).toBeNull();
  expect(others.queryByText(/background command/i)).toBeNull();

  const runs = within(screen.getByRole("region", { name: "Finished runs" }));
  const runRows = runs.getAllByRole("link");
  expect(runRows.map((link) => link.getAttribute("href"))).toEqual([
    "/issues?issue=OPS-1",
    "/issues?issue=OPS-2",
  ]);
  expect(runs.getByText("Blocked")).toBeTruthy();
  expect(runs.getByText("Needs you")).toBeTruthy();
  expect(runs.getByText("Approve the supplier quote")).toBeTruthy();
  expect(runs.getByText("Failed")).toBeTruthy();
  expect(runs.getByText("The harness exited with status 1")).toBeTruthy();
  expect(runs.getAllByText(/compaction/)).toHaveLength(1);
  expect(runRows[0]?.textContent).toContain("ended");
  expect(runs.getAllByText("2m 10s")).toHaveLength(1);
  expect(runs.getAllByText("5m 0s")).toHaveLength(1);

  const status = within(screen.getByRole("region", { name: "Issues by status" }));
  expect(
    status.getAllByRole("heading", { level: 3 }).map((heading) => heading.textContent),
  ).toEqual(["To do 1", "In progress 1", "Blocked 1"]);
  expect(fetch).toHaveBeenCalledTimes(7);
});

test("a hidden active run exposes no details and one team.waits call replaces the per-issue scan", async () => {
  const issues = Array.from({ length: 12 }, (_, i) => ({
    id: `iss_${i}`,
    key: `OPS-${i}`,
    title: `Issue ${i}`,
  }));
  const fetch = await showQueue(({ pathname }) => {
    if (pathname.endsWith("/queue")) {
      return Response.json({ active_run: run(hidden), entries: [], holds: [] });
    }
    if (pathname === "/v1/issues") return Response.json({ items: issues });
    if (pathname === `/v1/issues/${hidden.id}`) return new Response(null, { status: 403 });
    if (pathname === `/v1/teams/${team.id}/waits`) {
      return Response.json({
        items: [
          { id: "wait_hidden", issue_id: hidden.id, issue_key: hidden.key, kind: "timer" },
          { id: "wait_11", issue_id: "iss_11", issue_key: "OPS-11", kind: "ask" },
        ],
      });
    }
    if (pathname === "/v1/holds") return Response.json({ items: [] });
    if (pathname === "/v1/runs") return Response.json({ items: [] });
    throw new Error(`Unexpected API path ${pathname}`);
  });
  expect(await screen.findByText("No active issue to show.")).toBeTruthy();
  const others = within(screen.getByRole("region", { name: "Not holding the team" }));
  expect(others.getByRole("link").getAttribute("href")).toBe("/issues?issue=OPS-11");
  expect(others.getByText("Waiting for: Answer")).toBeTruthy();
  expect(screen.queryByText("Worker offline")).toBeNull();
  expect(screen.queryByText(hidden.key)).toBeNull();
  expect(await screen.findByText("No run of this team has ended yet.")).toBeTruthy();
  expect(fetch).toHaveBeenCalledTimes(6);
  expect(
    fetch.mock.calls.some(
      ([request]) =>
        new URL(request.url).pathname.endsWith("/waits") &&
        !new URL(request.url).pathname.startsWith("/v1/teams/"),
    ),
  ).toBe(false);
});
