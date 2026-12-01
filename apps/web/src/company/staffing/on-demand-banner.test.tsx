// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, expect, test, vi } from "vitest";
import { type ApiSession, ApiSessionContext } from "../../api-session";
import type { Team } from "../queries";
import { agentOf, hireOf, OnDemandBanner } from "./on-demand-banner";
import type { HireRequest } from "./staffing-api";

vi.mock("@tanstack/react-router", async (original) => ({
  ...(await original<typeof import("@tanstack/react-router")>()),
  Link: ({ children }: { children: ReactNode }) => <a href="/">{children}</a>,
}));

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const lead = { id: "agt_1", handle: "sprocket", kind: "lead", name: "Sprocket" };
const managing = { id: "team_mgmt", name: "Management", agents: [lead] } as unknown as Team;
const team = {
  id: "team_core2",
  name: "Core team 2",
  origin: "on_demand",
  parent_team_id: managing.id,
  created_at: new Date(Date.now() - 12 * 60_000).toISOString(),
  archived_at: null,
  dismissed_at: null,
  agents: [],
} as unknown as Team;
const hire = (patch: Partial<HireRequest>) =>
  ({
    id: "hire_1",
    state: "ready",
    created_team_id: team.id,
    requested_by_agent: "lead",
    requested_by_member_id: null,
    issue_id: "iss_144",
    created_at: new Date(Date.now() - 13 * 60_000).toISOString(),
    decided_at: new Date(Date.now() - 12 * 60_000).toISOString(),
    ...patch,
  }) as HireRequest;

function show(role: ApiSession["role"], shown: Team = team) {
  vi.stubGlobal(
    "fetch",
    vi.fn(async (request: Request) => {
      const path = new URL(request.url).pathname;
      if (path === `/v1/teams/${managing.id}`) return Response.json(managing);
      if (path === "/v1/hires") return Response.json({ items: [hire({})] });
      if (path === "/v1/issues/iss_144") return Response.json({ id: "iss_144", key: "GRM-144" });
      if (path === "/v1/members") return Response.json({ items: [] });
      return new Response(null, { status: 404 });
    }),
  );
  const session: ApiSession = {
    origin: window.location.origin,
    organizationId: "org_test",
    memberId: "mem_test",
    credential: { kind: "cookie" },
    role,
  };
  return render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: {} } })}>
      <QueryClientProvider client={new QueryClient()}>
        <ApiSessionContext.Provider value={session}>
          <OnDemandBanner team={shown} />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
}

test("the banner says who hired the team, when and for which issue, with Keep and Dismiss for an admin", async () => {
  show("admin");
  const banner = await screen.findByRole("status", { name: "Hired on demand" });
  await vi.waitFor(() =>
    expect(banner.textContent).toContain(
      "Hired on demand. Sprocket of Management hired this team 12 minutes ago for GRM-144.",
    ),
  );
  expect(screen.getByRole("button", { name: "Keep this team" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Dismiss" })).toBeTruthy();
});

test("a member reads the banner without buttons, and a standing or dismissed team has none", async () => {
  show("member");
  await screen.findByRole("status", { name: "Hired on demand" });
  expect(screen.queryByRole("button")).toBeNull();
  cleanup();
  for (const shown of [
    { ...team, origin: "standing" },
    { ...team, dismissed_at: "2026-12-01T10:00:00Z" },
  ] as Team[]) {
    const { container } = show("admin", shown);
    expect(container.querySelector("[data-on-demand-banner]")).toBeNull();
    cleanup();
  }
});

test("the newest ready request that made or brought back the team is the one named", () => {
  const first = hire({ id: "hire_1", decided_at: "2026-11-30T10:00:00Z" });
  const revived = hire({ id: "hire_2", decided_at: "2026-12-01T10:00:00Z" });
  const denied = hire({ id: "hire_3", state: "denied", decided_at: "2026-12-01T11:00:00Z" });
  const other = hire({ id: "hire_4", created_team_id: "team_other" });
  expect(hireOf(team, [first, revived, denied, other])?.id).toBe("hire_2");
  expect(hireOf(team, [denied, other])).toBeUndefined();
});

test("the agent that asked is found by its id, its handle or as the lead", () => {
  expect(agentOf(managing, "lead")?.name).toBe("Sprocket");
  expect(agentOf(managing, "agt_1")?.name).toBe("Sprocket");
  expect(agentOf(managing, "subagent:sprocket")?.name).toBe("Sprocket");
  expect(agentOf(managing, "someone")).toBeUndefined();
  expect(agentOf(undefined, "lead")).toBeUndefined();
});
