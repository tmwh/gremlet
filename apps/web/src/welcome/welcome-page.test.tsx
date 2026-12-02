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
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { type ApiSession, ApiSessionContext } from "../api-session";
import { checklistSteps } from "./checklist-model";
import { WelcomePage } from "./welcome-page";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const none = {
  workerOnline: false,
  harnessReady: false,
  repository: false,
  team: false,
  issue: false,
};

test("the first step not done is the current one and the rest wait", () => {
  expect(checklistSteps(none).steps.map((step) => step.state)).toEqual([
    "current",
    "locked",
    "locked",
    "locked",
    "locked",
  ]);
  const part = checklistSteps({ ...none, workerOnline: true, harnessReady: true });
  expect(part.steps.map((step) => step.state)).toEqual([
    "done",
    "done",
    "current",
    "locked",
    "locked",
  ]);
  expect(part.complete).toBe(false);
  expect(
    checklistSteps({
      workerOnline: true,
      harnessReady: true,
      repository: true,
      team: true,
      issue: true,
    }).complete,
  ).toBe(true);
});

const session = (role: ApiSession["role"]): ApiSession => ({
  origin: window.location.origin,
  organizationId: "org_test",
  memberId: "mem_test",
  credential: { kind: "cookie" },
  role,
});

function show(role: ApiSession["role"], data: Record<string, unknown[]>) {
  vi.stubGlobal("fetch", async (input: Request) => {
    const { pathname } = new URL(input.url);
    return Response.json({ items: data[pathname] ?? [] });
  });
  const root = createRootRoute({ component: WelcomePage });
  const router = createRouter({
    routeTree: root.addChildren([createRoute({ getParentRoute: () => root, path: "/workers" })]),
    history: createMemoryHistory({ initialEntries: ["/"] }),
  });
  render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: {} } })}>
      <QueryClientProvider client={new QueryClient()}>
        <ApiSessionContext.Provider value={session(role)}>
          <RouterProvider router={router} />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
}

test("an empty instance shows five steps, the first as the one to do, each linked to where it is done", async () => {
  show("owner", {});
  const list = await screen.findByRole("list");
  const items = [...list.querySelectorAll("[data-step]")];
  expect(items.map((item) => item.getAttribute("data-step"))).toEqual([
    "worker",
    "harness",
    "repository",
    "team",
    "issue",
  ]);
  expect(items.map((item) => item.getAttribute("data-step-state"))).toEqual([
    "current",
    "locked",
    "locked",
    "locked",
    "locked",
  ]);
  expect(items.every((item) => item.querySelector("a"))).toBe(true);
  expect(items[0]?.querySelector("a")?.getAttribute("href")).toBe("/workers");
  expect(screen.getByText(/Five steps from an empty instance/)).toBeTruthy();
});

test("steps notice what already exists, and the page says when everything is done", async () => {
  show("admin", {
    "/v1/workers": [{ id: "wkr_1", hostname: "mac", status: "online", revoked_at: null }],
    "/v1/organization/keys": [{ id: "okey_1", harness: "codex" }],
    "/v1/projects": [{ id: "prj_1", name: "Shop", key: "SHOP", repositories: [{ id: "rep_1" }] }],
    "/v1/teams": [{ id: "tem_1", name: "Core team" }],
    "/v1/issues": [{ id: "iss_1", assignee_team_id: "tem_1" }],
  });
  expect(await screen.findByText("That is everything")).toBeTruthy();
  expect(document.querySelectorAll("[data-step-state=done]")).toHaveLength(5);
  expect(screen.getByRole("link", { name: "Go to the inbox" })).toBeTruthy();
});

test("a member is told the owners and admins set the instance up", async () => {
  show("member", {});
  expect(await screen.findByText("Owners and admins set this instance up.")).toBeTruthy();
});
