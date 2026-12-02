// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, expect, test, vi } from "vitest";
import { ApiSessionContext } from "../../api-session";
import type { Team } from "../queries";
import { capacityOf, HireFacts, HireRequestCard, standingOf } from "./hire-card";
import { looserOf } from "./hiring-policy";
import { type HirePreview, type HireRequest, previewOf, refusalOf } from "./staffing-api";
import { DismissTeamDialog } from "./staffing-dialogs";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const teams: Record<string, Partial<Team>> = {
  team_mgmt: { id: "team_mgmt", name: "Management", project_id: "prj_atlas", agents: [] },
  team_dev2: { id: "team_dev2", name: "Development 2", project_id: "prj_atlas", agents: [] },
};

function serve(extra?: (path: string, request: Request) => Response | undefined) {
  vi.stubGlobal(
    "fetch",
    vi.fn(async (request: Request) => {
      const path = new URL(request.url).pathname;
      const answered = extra?.(path, request);
      if (answered) return answered;
      const team = teams[path.replace("/v1/teams/", "")];
      if (team) return Response.json(team);
      if (path === "/v1/members") {
        return Response.json({ items: [{ id: "mem_mira", name: "Mira Kovač", role: "owner" }] });
      }
      return Response.json({ items: [] });
    }),
  );
}

function show(children: ReactNode) {
  const rootRoute = createRootRoute({ component: () => <>{children}</> });
  const router = createRouter({
    routeTree: rootRoute,
    history: createMemoryHistory({ initialEntries: ["/"] }),
  });
  render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: {} } })}>
      <QueryClientProvider client={new QueryClient()}>
        <ApiSessionContext.Provider
          value={{
            origin: window.location.origin,
            organizationId: "org_test",
            memberId: "mem_mira",
            credential: { kind: "cookie" },
            role: "owner",
          }}
        >
          <RouterProvider router={router} />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
}

const preview: HirePreview = {
  managing_team_id: "team_mgmt",
  child_key: "development",
  template: "development-codex",
  version: 1,
  mode: "automatic",
  revives_team_id: null,
  instantiation: null,
  payer_member_id: "mem_mira",
  budgets: [
    { metric: "run_seconds", period: "week", limit: 28800, carved_from_budget_id: "bdg_1" },
  ],
  limits: [
    {
      name: "max_total",
      scope: "entry",
      scope_id: "development",
      limit: 3,
      count: 3,
      exceeded: false,
    },
    {
      name: "max_on_demand_teams",
      scope: "organization",
      scope_id: "org_test",
      limit: 1,
      count: 2,
      exceeded: true,
    },
  ],
};

const hire = (patch: Partial<HireRequest>): HireRequest => ({
  id: "hire_1",
  state: "draft",
  managing_team_id: "team_mgmt",
  child_key: "development",
  budgets: [],
  revived: false,
  created_at: "2026-12-01T10:00:00Z",
  updated_at: "2026-12-01T10:00:00Z",
  ...patch,
});

test("reads the platform's capacity ask into what is missing", () => {
  expect(
    capacityOf(
      "staffing_capacity: the hire of development (development-codex@1) cannot run anywhere: no worker in the pool laptops has Codex. A worker in the team's pool needs codex with a login or the organization's key for it.",
    ),
  ).toEqual({
    childKey: "development",
    template: "development-codex",
    version: 1,
    missing:
      "no worker in the pool laptops has Codex. A worker in the team's pool needs codex with a login or the organization's key for it.",
  });
  expect(capacityOf("Run the migration by hand")).toBeUndefined();
});

test("reads a refusal looser than a broader scope's", () => {
  expect(
    looserOf(
      "policy_looser_than_parent: max_budget_per_hire.run_seconds 36000 is looser than 28800, set on the organization org_1; a narrower scope can only tighten",
    ),
  ).toEqual({
    row: "max_budget_per_hire",
    field: "max_budget_per_hire.run_seconds",
    theirs: "28800",
    scope: "organization",
  });
  expect(looserOf("max_depth is 1 to 16")).toBeUndefined();
});

test("types the untyped preview and refusal only when they have their shape", () => {
  expect(previewOf(preview)).toBe(preview);
  expect(previewOf({ child_key: "x" })).toBeUndefined();
  expect(previewOf(null)).toBeUndefined();
  expect(refusalOf({ code: "no_template", message: "m" })).toEqual({
    code: "no_template",
    message: "m",
  });
  expect(refusalOf("no_template")).toBeUndefined();
});

test("names where a request stands from its state and what hangs on it", () => {
  expect(standingOf(hire({ state: "pending", approval_id: "apr_1" }))).toBe("waiting_person");
  expect(standingOf(hire({ state: "pending", ask_id: "ask_1" }))).toBe("waiting_worker");
  expect(
    standingOf(hire({ state: "denied", refusal: { code: "staffing_off", message: "" } })),
  ).toBe("refused");
  expect(standingOf(hire({ state: "denied" }))).toBe("denied");
});

test("shows what a hire creates, who pays, its budget, and every limit with its count", async () => {
  serve();
  show(<HireFacts preview={preview} />);
  const facts = await screen.findByText("Mira Kovač");
  expect(facts).toBeTruthy();
  const box = document.querySelector("[data-hire-facts]");
  expect(box?.textContent).toContain("8 h of run time a week · carved from Management");
  expect(document.querySelector('[data-limit="max_total"]')?.textContent).toBe(
    "development teams under Management: 3 of 3",
  );
  const passed = document.querySelector('[data-limit="max_on_demand_teams"]');
  expect(passed?.getAttribute("data-exceeded")).toBe("true");
  expect(passed?.textContent).toBe(
    "Teams hired on demand under Management: 2 of 1 · past the limit",
  );
});

test("says a refused hire in the product's words and links the free team", async () => {
  serve();
  show(
    <HireRequestCard
      hire={hire({
        state: "denied",
        refusal: {
          code: "free_team_exists",
          message: "Development 2 (team_dev2) fills this entry and is free: file the work to it",
          team_id: "team_dev2",
        },
      })}
    />,
  );
  expect(
    (await screen.findByRole("link", { name: "Open Development 2" })).getAttribute("href"),
  ).toBe("/teams/team_dev2");
  expect(document.querySelector("[data-hire-state]")?.textContent).toBe("Refused");
  expect(document.querySelector('[data-refusal="free_team_exists"]')?.textContent).toContain(
    "Development 2 is this kind of team and is free. The work goes to it instead. Nothing was hired.",
  );
});

test("says a ready hire brought a dismissed team back", async () => {
  serve();
  show(
    <HireRequestCard
      hire={hire({ state: "ready", revived: true, created_team_id: "team_dev2" })}
    />,
  );
  expect(await screen.findByText(/Development 2 is back, with its memory/)).toBeTruthy();
  expect(screen.getByRole("link", { name: "Open Development 2" })).toBeTruthy();
});

test("says why the platform refused to dismiss a busy team, and keeps the dialog open", async () => {
  const onOpenChange = vi.fn();
  serve((path) =>
    path === "/v1/teams/team_dev2/dismiss"
      ? Response.json(
          {
            title: "Conflict",
            status: 409,
            code: "team_busy",
            detail: "Development 2 has 1 open issue; finish, move or stop it first",
          },
          { status: 409 },
        )
      : undefined,
  );
  show(<DismissTeamDialog team={teams.team_dev2 as Team} open onOpenChange={onOpenChange} />);
  fireEvent.click(await screen.findByRole("button", { name: "Dismiss Development 2" }));
  expect((await screen.findByRole("alert")).textContent).toBe(
    "Development 2 has 1 open issue; finish, move or stop it first.",
  );
  expect(onOpenChange).not.toHaveBeenCalled();
});
