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

async function show(cause: Record<string, unknown>, onTakeOver?: () => void) {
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
        onTakeOver={onTakeOver}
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
  const away = {
    cause: "worker_offline" as const,
    text: "The worker the team is pinned to, atlas, is away; the run starts when it is back, or once the team is moved to another worker.",
    action: "relocation.start",
    actors: "owners and admins, and the member responsible for the team",
  };
  const text = await show({ ...away, may_act: true });
  expect(text).toContain("The worker the team is pinned to, atlas, is away");
  const action = document.querySelector('[data-cause-action="relocation.start"]');
  expect(action?.textContent).toBe("Move the team");
  expect(action?.getAttribute("href")).toContain("tab=settings");
  expect(document.querySelector("[data-cause-actors]")).toBeNull();
  cleanup();
  const other = await show({ ...away, may_act: false });
  expect(document.querySelector("[data-cause-action]")).toBeNull();
  expect(other).toContain(
    "owners and admins, and the member responsible for the team can clear it.",
  );
});

test("an issue held by a deactivated responsible member says so and offers the take-over", async () => {
  let taken = 0;
  const text = await show(
    {
      cause: "responsible_deactivated",
      text: "The issue is held: its responsible member is deactivated.",
      action: "issue.update with responsible_member_id",
      actors: "owners and admins",
      may_act: true,
    },
    () => {
      taken += 1;
    },
  );
  expect(text).toContain("Held: no responsible member");
  expect(text).toContain("its responsible member is deactivated");
  const button = document.querySelector('[data-cause-action="take-over"]');
  expect(button?.textContent).toBe("Take over this issue");
  (button as HTMLElement).click();
  expect(taken).toBe(1);
});

test("a held issue offers no take-over to someone who may not take it", async () => {
  await show({
    cause: "responsible_deactivated",
    text: "The issue is held: its responsible member is deactivated.",
    action: "issue.update with responsible_member_id",
    may_act: false,
  });
  expect(document.querySelector("[data-cause-action]")).toBeNull();
});
