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
import { cleanup, render, waitFor } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { messages } from "../locales/en/messages.po";
import { StatusLine } from "./composer";

afterEach(cleanup);

const i18n = setupI18n({ locale: "en", messages: { en: messages } });
i18n.activate("en");

const issue = {
  id: "iss_1",
  key: "SHOP-1",
  title: "Ship it",
  assignee_team_id: "team_1",
  project_id: "prj_1",
  status: "in_progress",
} as never;

async function show(cause: Record<string, unknown>) {
  const rootRoute = createRootRoute();
  const route = createRoute({
    getParentRoute: () => rootRoute,
    path: "/",
    component: () => (
      <StatusLine
        status={{ kind: "none" }}
        issue={issue}
        agentName={() => "Rivet"}
        cause={cause as never}
      />
    ),
  });
  const router = createRouter({
    routeTree: rootRoute.addChildren([route]),
    history: createMemoryHistory(),
  });
  render(
    <I18nProvider i18n={i18n}>
      <QueryClientProvider client={new QueryClient()}>
        <RouterProvider router={router} />
      </QueryClientProvider>
    </I18nProvider>,
  );
  await waitFor(() => expect(document.querySelector("[data-status]")).not.toBeNull());
  return document.body.textContent ?? "";
}

test("a paused team's cause is shown with the one action that resumes it", async () => {
  const text = await show({
    cause: "team_held",
    text: "The team is paused.",
    action: "hold.release",
    actors: "any member",
    may_act: true,
  });
  expect(text).toContain("The team is paused.");
  expect(document.querySelector('[data-cannot-run="team_held"]')).toBeTruthy();
  expect(document.querySelector('[data-cause-action="hold.release"]')?.textContent).toBe(
    "Resume it",
  );
});

test("an offline worker's cause is shown with the place that brings it back", async () => {
  const text = await show({
    cause: "worker_offline",
    text: "The worker the team is pinned to is away; the run starts when it is back.",
    action: null,
    may_act: false,
  });
  expect(text).toContain("The worker the team is pinned to is away");
  expect(document.querySelector("[data-cause-action]")).toBeNull();
});
