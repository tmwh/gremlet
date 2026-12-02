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
import { type ApiSession, ApiSessionContext } from "../../api-session";
import { ProjectIssues } from "./project-issues";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const session: ApiSession = {
  origin: window.location.origin,
  organizationId: "org_test",
  memberId: "mem_test",
  credential: { kind: "cookie" },
  role: "owner",
};

const issue = {
  id: "iss_1",
  key: "SHOP-1",
  number: 1,
  project_id: "prj_1",
  title: "Fix the cart",
  description: "",
  status: "todo",
  status_type: "open",
  priority: "none",
  labels: [],
  relations: [],
  responsible_member_id: session.memberId,
  unread_comments: 0,
  unread_mentions: 0,
  needs_recovery: false,
  created_at: "2026-11-30T00:00:00Z",
  updated_at: "2026-11-30T00:00:00Z",
};

async function show(items: unknown[]) {
  const reads: string[] = [];
  vi.stubGlobal("fetch", async (input: Request) => {
    const url = new URL(input.url);
    reads.push(url.pathname + url.search);
    return Response.json({ items, next_cursor: null });
  });
  const root = createRootRoute();
  const route = createRoute({
    getParentRoute: () => root,
    path: "/",
    component: () => <ProjectIssues projectId="prj_1" />,
  });
  const router = createRouter({
    routeTree: root.addChildren([route]),
    history: createMemoryHistory({ initialEntries: ["/"] }),
  });
  await router.load();
  render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: {} } })}>
      <QueryClientProvider client={new QueryClient()}>
        <ApiSessionContext.Provider value={session}>
          <RouterProvider router={router} />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
  return reads;
}

test("lists the issues of the project, asking the platform for that project only", async () => {
  const reads = await show([issue]);
  expect(await screen.findByText("Fix the cart")).toBeTruthy();
  expect(
    reads.some((read) => read.startsWith("/v1/issues") && read.includes("project_id=prj_1")),
  ).toBe(true);
});

test("says so when the project has no issues", async () => {
  await show([]);
  expect(await screen.findByText("This project has no issues yet.")).toBeTruthy();
});
